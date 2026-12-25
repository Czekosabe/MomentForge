//! Organisation of clips in the library window (Task 023): tags, notes, manual collections, smart collections, grouping and bulk actions.
//!
//! This module holds STATE and drawing only. Nothing here touches the database: user intentions are collected as [`Act`] values and the window
//! sends them to the single writer thread (`library::service::OrgOp`), and the lists come back from the query thread. A clip is always addressed
//! by its row id for the operation and by its content identity inside the database, so tags, notes and collections follow the recording through
//! a rename, a move or a re-scan (see `library::organize`).

use crate::editor_ui::{tr_ed, trf_ed};
use crate::rule_editor::RuleEditor;
use eframe::egui;
use library::organize::{CollectionInfo, MAX_BULK, MAX_NOTE, TagInfo};
use library::query::{ClipRow, GroupBy, GroupCount};
use library::rules::{
    CmpOp, Cond, DateProp, DateSpec, NumProp, PresentProp, Rule, RuleEnv, RuleError,
};
use library::service::OrgOp;
use library::views::StoredView;
use localization::t;
use std::collections::BTreeSet;
use std::time::{Duration, Instant};

/// Idle time after the last keystroke before a note is written.
pub const NOTE_DEBOUNCE: Duration = Duration::from_millis(900);
/// Default size above which a clip counts as "large" (MiB).
pub const DEFAULT_LARGE_MIB: u32 = 500;
/// Default size limit for the "fits the limit" view (MiB). It is a user setting, not a statement about any platform.
pub const DEFAULT_LIMIT_MIB: u32 = 10;

/// A ready-made view of the library, expressed as a typed rule (nothing special-cased in the query code).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    /// Every clip.
    All,
    /// Favourites.
    Favorites,
    /// First seen by the library in the last 7 days.
    RecentlyAdded,
    /// Recorded (or, without a recording date, modified) in the last 7 days.
    Last7Days,
    /// Large files.
    Large,
    /// Clips with an unfinished edit.
    UnfinishedEdits,
    /// Clips whose file is not larger than the chosen limit.
    WithinLimit,
}

impl Preset {
    /// All presets in sidebar order.
    pub const ALL: [Preset; 7] = [
        Preset::All,
        Preset::Favorites,
        Preset::RecentlyAdded,
        Preset::Last7Days,
        Preset::Large,
        Preset::UnfinishedEdits,
        Preset::WithinLimit,
    ];

    /// Name shown in the sidebar.
    #[must_use]
    pub fn label(self, s: &OrgSettings) -> String {
        let with =
            |key: &'static str, n: u32| localization::Msg::new(key).num("n", i64::from(n)).render();
        match self {
            Preset::All => t("sb.preset.all"),
            Preset::Favorites => t("sb.preset.fav"),
            Preset::RecentlyAdded => t("sb.preset.recent"),
            Preset::Last7Days => t("sb.preset.week"),
            Preset::Large => with("sb.preset.large", s.large_mib),
            Preset::UnfinishedEdits => t("sb.preset.unfinished"),
            Preset::WithinLimit => with("sb.preset.limit", s.limit_mib),
        }
    }

    /// Explanation shown on hover (plain wording about what the view really tests).
    #[must_use]
    pub fn hint(self) -> String {
        match self {
            Preset::All => tr_ed("ed.every-clip-of-the"),
            Preset::Favorites => tr_ed("ed.clips-marked-with-a"),
            Preset::RecentlyAdded => tr_ed("ed.clips-the-library-saw"),
            Preset::Last7Days => tr_ed("ed.clips-with-a-recording"),
            Preset::Large => tr_ed("ed.files-larger-than-the"),
            Preset::UnfinishedEdits => tr_ed("ed.clips-with-a-saved"),
            Preset::WithinLimit => tr_ed("ed.only-file-size-limit"),
        }
    }
}

/// User settings of the presets (UI preferences; stored beside the library, never in a recording).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct OrgSettings {
    /// Threshold of "Duże pliki" in MiB.
    pub large_mib: u32,
    /// Size limit of "W limicie rozmiaru" in MiB.
    pub limit_mib: u32,
}

impl Default for OrgSettings {
    fn default() -> Self {
        Self {
            large_mib: DEFAULT_LARGE_MIB,
            limit_mib: DEFAULT_LIMIT_MIB,
        }
    }
}

impl OrgSettings {
    /// Parses the small settings file; unknown or invalid lines are ignored (the defaults stay).
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=')
                && let Ok(n) = v.trim().parse::<u32>()
                && (1..=1_000_000).contains(&n)
            {
                match k.trim() {
                    "large_mib" => s.large_mib = n,
                    "limit_mib" => s.limit_mib = n,
                    _ => {}
                }
            }
        }
        s
    }

    /// The file text.
    #[must_use]
    pub fn encode(&self) -> String {
        format!(
            "large_mib={}\nlimit_mib={}\n",
            self.large_mib, self.limit_mib
        )
    }
}

/// The typed rule of a preset (`None` = no rule: everything).
#[must_use]
pub fn preset_rule(p: Preset, s: &OrgSettings) -> Option<Rule> {
    let mib = |m: u32| i64::from(m) * 1_048_576;
    match p {
        Preset::All => None,
        Preset::Favorites => Some(Rule::Cond(Cond::Favorite(true))),
        Preset::RecentlyAdded => Some(Rule::Cond(Cond::Date(
            DateProp::Added,
            DateSpec::LastDays(7),
        ))),
        Preset::Last7Days => Some(Rule::Any(vec![
            Rule::Cond(Cond::Date(DateProp::Recorded, DateSpec::LastDays(7))),
            Rule::All(vec![
                Rule::Cond(Cond::Present(PresentProp::RecordedDate, false)),
                Rule::Cond(Cond::Date(DateProp::File, DateSpec::LastDays(7))),
            ]),
        ])),
        Preset::Large => Some(Rule::Cond(Cond::Num(
            NumProp::Size,
            CmpOp::Gt,
            mib(s.large_mib),
        ))),
        Preset::UnfinishedEdits => Some(Rule::Cond(Cond::HasProject(true))),
        Preset::WithinLimit => Some(Rule::Cond(Cond::Num(
            NumProp::Size,
            CmpOp::Le,
            mib(s.limit_mib),
        ))),
    }
}

/// What defines the list besides folders, search and filters.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Source {
    /// A ready-made view.
    Preset(Preset),
    /// One tag.
    Tag(i64),
    /// One manual collection.
    Collection(i64),
    /// A stored smart collection (view id).
    Smart(i64),
    /// Something restored that matches none of the above (a saved view with its own rule or tag).
    Custom,
}

/// What the window must do after drawing (collected in `OrgUi::acts`).
pub enum Act {
    /// Switch to a ready-made view.
    Preset(Preset),
    /// Show one tag.
    Tag(i64),
    /// Show one manual collection.
    Collection(i64),
    /// A writer operation.
    Op(OrgOp),
    /// Save a smart collection `(existing id, name, rule)`.
    SaveSmart(Option<i64>, String, Rule),
    /// Count the clips of a rule for the editor.
    CountRule(Rule),
    /// The preset settings changed (write the settings file, re-apply the view).
    SettingsChanged,
    /// Delete a stored smart collection.
    DeleteSmart(i64),
}

/// Tags and collections as the list needs them.
#[derive(Default)]
pub struct Lists {
    /// Tags with counts.
    pub tags: Vec<TagInfo>,
    /// Manual collections with counts.
    pub collections: Vec<CollectionInfo>,
    /// The lists were loaded at least once.
    pub loaded: bool,
}

#[derive(Clone, PartialEq, Eq)]
enum Manage {
    Tag(i64),
    Collection(i64),
}

/// The note of the selected clip.
#[derive(Default)]
pub struct NoteState {
    /// Content identity of the clip the note belongs to.
    pub identity: String,
    /// Row id of that clip (the writer resolves it to the identity again).
    pub clip_id: i64,
    /// The text being edited.
    pub text: String,
    /// The text known to be stored.
    pub saved: String,
    /// The stored text has arrived.
    pub loaded: bool,
    /// Time of the last edit that is not stored yet.
    pub changed_at: Option<Instant>,
}

/// State of the organisation UI.
pub struct OrgUi {
    /// Tags and collections.
    pub lists: Lists,
    /// What defines the list.
    pub source: Source,
    /// The rule that applies (a preset's, a smart collection's or a restored one).
    pub rule: Option<Rule>,
    /// The rule could not be read: the list stays empty and says why.
    pub rule_error: Option<String>,
    /// Tag filter.
    pub tag: Option<i64>,
    /// Manual collection filter.
    pub collection: Option<i64>,
    /// The search text also looks into notes.
    pub search_notes: bool,
    /// Grouping.
    pub group_by: Option<GroupBy>,
    /// Groups of the list shown (in list order).
    pub groups: Vec<GroupCount>,
    /// Collapsed groups: `(grouping, key)`.
    pub collapsed: BTreeSet<(u8, String)>,
    /// Clips ticked with Ctrl/Shift (row ids; at most [`MAX_BULK`]).
    pub multi: BTreeSet<i64>,
    /// List index of the last clicked clip (anchor of Shift ranges).
    pub anchor: Option<i64>,
    /// The clip that stood at `anchor` when it was set (a refreshed list can shift the indexes).
    pub anchor_id: Option<i64>,
    /// Offset of local time from UTC in minutes.
    pub utc: i32,
    /// Preset settings.
    pub settings: OrgSettings,
    /// Tags of the selected clip.
    pub sel_tags: Vec<TagInfo>,
    /// Note of the selected clip.
    pub note: NoteState,
    /// The open rule editor.
    pub editor: Option<RuleEditor>,
    /// Things to do after the frame.
    pub acts: Vec<Act>,
    /// Message for the user.
    pub message: Option<String>,
    manage: Option<Manage>,
    manage_name: String,
    confirm_delete: Option<Manage>,
    confirm_smart: Option<i64>,
    new_tag: String,
    new_collection: String,
    new_collection_open: bool,
    new_tag_open: bool,
    bulk_game: String,
    day_seen: i64,
}

impl OrgUi {
    /// Fresh state with the given settings and local offset.
    #[must_use]
    pub fn new(settings: OrgSettings, utc: i32) -> Self {
        Self {
            lists: Lists::default(),
            source: Source::Preset(Preset::All),
            rule: None,
            rule_error: None,
            tag: None,
            collection: None,
            search_notes: false,
            group_by: None,
            groups: Vec::new(),
            collapsed: BTreeSet::new(),
            multi: BTreeSet::new(),
            anchor: None,
            anchor_id: None,
            utc,
            settings,
            sel_tags: Vec::new(),
            note: NoteState::default(),
            editor: None,
            acts: Vec::new(),
            message: None,
            manage: None,
            manage_name: String::new(),
            confirm_delete: None,
            confirm_smart: None,
            new_tag: String::new(),
            new_collection: String::new(),
            new_collection_open: false,
            new_tag_open: false,
            bulk_game: String::new(),
            day_seen: RuleEnv {
                now_ms: library::paths::now_ms(),
                utc_offset_min: utc,
            }
            .today(),
        }
    }

    /// The environment for compiling relative dates NOW.
    #[must_use]
    pub fn env(&self) -> RuleEnv {
        RuleEnv {
            now_ms: library::paths::now_ms(),
            utc_offset_min: self.utc,
        }
    }

    /// `true` once when the local calendar day changed since the last call and a rule uses relative dates (the list must be asked again).
    pub fn day_changed(&mut self) -> bool {
        let today = self.env().today();
        if today == self.day_seen {
            return false;
        }
        self.day_seen = today;
        self.rule.as_ref().is_some_and(rule_is_relative)
    }

    /// True while the tag/collection lists have not arrived and the rule mentions tags or collections.
    #[must_use]
    pub fn refs_pending(&self) -> bool {
        !self.lists.loaded
            && self
                .rule
                .as_ref()
                .is_some_and(|r| !r.tag_ids().is_empty() || !r.collection_ids().is_empty())
    }

    /// The dangling reference of the current rule, tag or collection, if any (never silently ignored: the list shows nothing and says so).
    #[must_use]
    pub fn dangling(&self) -> Option<RuleError> {
        if !self.lists.loaded {
            return None;
        }
        if let Some(r) = &self.rule {
            for id in r.tag_ids() {
                if !self.lists.tags.iter().any(|t| t.id == id) {
                    return Some(RuleError::Dangling("tag", id));
                }
            }
            for id in r.collection_ids() {
                if !self.lists.collections.iter().any(|c| c.id == id) {
                    return Some(RuleError::Dangling("kolekcja", id));
                }
            }
        }
        None
    }

    /// Ticks or unticks one clip (refused beyond the bulk limit).
    pub fn toggle(&mut self, id: i64) {
        if !self.multi.remove(&id) {
            if self.multi.len() >= MAX_BULK {
                self.message = Some(trf_ed("ed.a-selection-can-have", &[&MAX_BULK]));
            } else {
                self.multi.insert(id);
            }
        }
    }

    /// Ticks rows (ids), up to the bulk limit.
    pub fn add_range(&mut self, ids: impl IntoIterator<Item = i64>) {
        for id in ids {
            if self.multi.len() >= MAX_BULK {
                self.message = Some(trf_ed("ed.a-selection-can-have", &[&MAX_BULK]));
                break;
            }
            self.multi.insert(id);
        }
    }

    /// Clears the multi-selection.
    pub fn clear_selection(&mut self) {
        self.multi.clear();
        self.anchor = None;
        self.anchor_id = None;
    }

    // ---- sidebar: the library -----------------------------------------------------------------------------------------------------------------

    /// "Biblioteka": ready-made views and their two settings.
    pub fn library_section(&mut self, ui: &mut egui::Ui) {
        for p in Preset::ALL {
            let sel = self.source == Source::Preset(p);
            if ui
                .selectable_label(sel, p.label(&self.settings))
                .on_hover_text(p.hint())
                .clicked()
            {
                self.acts.push(Act::Preset(p));
            }
        }
    }

    /// The two size thresholds of the ready-made views; they live in the filter row.
    pub fn thresholds(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(t("sb.large-from"));
            let mut v = self.settings.large_mib;
            if ui
                .add(
                    egui::DragValue::new(&mut v)
                        .range(1..=1_000_000)
                        .suffix(" MiB"),
                )
                .changed()
            {
                self.settings.large_mib = v;
                self.acts.push(Act::SettingsChanged);
            }
        });
        ui.horizontal(|ui| {
            ui.label(t("sb.size-limit"));
            let mut v = self.settings.limit_mib;
            if ui
                .add(
                    egui::DragValue::new(&mut v)
                        .range(1..=1_000_000)
                        .suffix(" MiB"),
                )
                .on_hover_text(t("sb.size-limit.hint"))
                .changed()
            {
                self.settings.limit_mib = v;
                self.acts.push(Act::SettingsChanged);
            }
        });
    }

    // ---- sidebar: smart collections ------------------------------------------------------------------------------------------------------------

    /// Buttons of the smart-collection part of "Zapisane widoki i inteligentne kolekcje".
    pub fn smart_section(&mut self, ui: &mut egui::Ui, saved: &[StoredView]) {
        if ui
            .button(t("sb.smart.new"))
            .on_hover_text(t("sb.smart.new.hint"))
            .clicked()
        {
            self.editor = Some(RuleEditor::new_empty());
        }
        if let Source::Smart(id) = self.source
            && let Some(v) = saved.iter().find(|v| v.id == id)
        {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button(tr_ed("ed.edit-rule")).clicked() {
                    self.editor = Some(RuleEditor::edit(id, &v.spec.name, v.spec.rule.as_ref()));
                }
                if self.confirm_smart == Some(id) {
                    if ui
                        .small_button(tr_ed("ed.confirm-removing-the-collection"))
                        .clicked()
                    {
                        self.acts.push(Act::DeleteSmart(id));
                        self.confirm_smart = None;
                    }
                } else if ui
                    .small_button(tr_ed("ed.remove-collection"))
                    .on_hover_text(tr_ed("ed.removes-only-the-rule"))
                    .clicked()
                {
                    self.confirm_smart = Some(id);
                }
            });
        }
    }

    // ---- sidebar: manual collections -----------------------------------------------------------------------------------------------------------

    /// "Kolekcje ręczne".
    pub fn collections_section(&mut self, ui: &mut egui::Ui) {
        if self.lists.collections.is_empty() {
            ui.weak(t("sb.coll.none"));
        }
        let cols = self.lists.collections.clone();
        for c in &cols {
            let sel = self.source == Source::Collection(c.id);
            let r = ui
                .selectable_label(
                    sel,
                    format!("{} ({})", crate::app::clip_chars(&c.name, 22), c.clips),
                )
                .on_hover_text(tr_ed("ed.a-list-of-chosen"));
            if r.clicked() {
                self.acts.push(Act::Collection(c.id));
            }
            r.context_menu(|ui| {
                if ui.button(tr_ed("ed.rename-remove")).clicked() {
                    self.manage = Some(Manage::Collection(c.id));
                    self.manage_name.clone_from(&c.name);
                    self.confirm_delete = None;
                    ui.close();
                }
            });
        }
        if let Source::Collection(id) = self.source
            && let Some(c) = cols.iter().find(|c| c.id == id)
            && ui
                .small_button(tr_ed("ed.rename-remove-the-chosen"))
                .on_hover_text(tr_ed("ed.renaming-or-removing-the"))
                .clicked()
        {
            self.manage = Some(Manage::Collection(id));
            self.manage_name.clone_from(&c.name);
            self.confirm_delete = None;
        }
        if ui
            .selectable_label(self.new_collection_open, t("sb.coll.open"))
            .clicked()
        {
            self.new_collection_open = !self.new_collection_open;
        }
        if self.new_collection_open {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_collection)
                        .char_limit(library::organize::MAX_NAME)
                        .hint_text(t("sb.coll.name"))
                        .desired_width(130.0),
                );
                if ui
                    .add_enabled(
                        !self.new_collection.trim().is_empty(),
                        egui::Button::new(t("sb.coll.create")),
                    )
                    .clicked()
                {
                    self.acts.push(Act::Op(OrgOp::CreateCollection {
                        name: std::mem::take(&mut self.new_collection),
                        add: Vec::new(),
                    }));
                }
            });
        }
        self.manage_panel(ui, false, &[]);
    }

    // ---- sidebar: tags ------------------------------------------------------------------------------------------------------------------------

    /// "Tagi". `saved` lets the delete confirmation name the smart collections that use the tag.
    pub fn tags_section(&mut self, ui: &mut egui::Ui, saved: &[StoredView]) {
        if self.lists.tags.is_empty() {
            ui.weak(t("sb.tags.none"));
        }
        let tags = self.lists.tags.clone();
        for t in &tags {
            let sel = self.source == Source::Tag(t.id);
            let r = ui
                .selectable_label(
                    sel,
                    format!("{} ({})", crate::app::clip_chars(&t.name, 22), t.clips),
                )
                .on_hover_text(tr_ed("ed.show-clips-with-this"));
            if r.clicked() {
                self.acts.push(Act::Tag(t.id));
            }
            r.context_menu(|ui| {
                if ui.button(tr_ed("ed.rename-remove")).clicked() {
                    self.manage = Some(Manage::Tag(t.id));
                    self.manage_name.clone_from(&t.name);
                    self.confirm_delete = None;
                    ui.close();
                }
            });
        }
        if let Source::Tag(id) = self.source
            && let Some(t) = tags.iter().find(|t| t.id == id)
            && ui
                .small_button(tr_ed("ed.rename-remove-the-chosen-2"))
                .on_hover_text(tr_ed("ed.renaming-or-removing-the-2"))
                .clicked()
        {
            self.manage = Some(Manage::Tag(id));
            self.manage_name.clone_from(&t.name);
            self.confirm_delete = None;
        }
        if ui
            .selectable_label(self.new_tag_open, t("sb.tags.open"))
            .clicked()
        {
            self.new_tag_open = !self.new_tag_open;
        }
        if self.new_tag_open {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_tag)
                        .char_limit(library::organize::MAX_NAME)
                        .hint_text(t("sb.tags.name"))
                        .desired_width(130.0),
                );
                if ui
                    .add_enabled(
                        !self.new_tag.trim().is_empty(),
                        egui::Button::new(t("sb.tags.create")),
                    )
                    .clicked()
                {
                    self.acts.push(Act::Op(OrgOp::CreateTag {
                        name: std::mem::take(&mut self.new_tag),
                        assign_to: Vec::new(),
                    }));
                }
            });
        }
        self.manage_panel(ui, true, saved);
    }

    fn manage_panel(&mut self, ui: &mut egui::Ui, tags: bool, saved: &[StoredView]) {
        let Some(m) = self.manage.clone() else {
            return;
        };
        // a panel opened from the other section belongs to that section
        if matches!(m, Manage::Tag(_)) != tags {
            return;
        }
        let (kind, exists) = match &m {
            Manage::Tag(id) => ("tag", self.lists.tags.iter().any(|t| t.id == *id)),
            Manage::Collection(id) => (
                "kolekcja",
                self.lists.collections.iter().any(|c| c.id == *id),
            ),
        };
        if !exists {
            self.manage = None;
            return;
        }
        ui.separator();
        ui.label(trf_ed("ed.editing", &[&kind]));
        ui.add(
            egui::TextEdit::singleline(&mut self.manage_name)
                .char_limit(library::organize::MAX_NAME)
                .desired_width(f32::INFINITY),
        );
        ui.horizontal_wrapped(|ui| {
            if ui.small_button(tr_ed("ed.rename")).clicked() {
                let name = self.manage_name.clone();
                self.acts.push(Act::Op(match &m {
                    Manage::Tag(id) => OrgOp::RenameTag(*id, name),
                    Manage::Collection(id) => OrgOp::RenameCollection(*id, name),
                }));
            }
            if self.confirm_delete.as_ref() == Some(&m) {
                if ui.small_button(tr_ed("ed.confirm-removal")).clicked() {
                    self.acts.push(Act::Op(match &m {
                        Manage::Tag(id) => OrgOp::DeleteTag(*id),
                        Manage::Collection(id) => OrgOp::DeleteCollection(*id),
                    }));
                    self.confirm_delete = None;
                    self.manage = None;
                }
            } else if ui.small_button(tr_ed("ed.remove")).clicked() {
                self.confirm_delete = Some(m.clone());
            }
            if ui.small_button(tr_ed("ed.close")).clicked() {
                self.manage = None;
                self.confirm_delete = None;
            }
        });
        if self.confirm_delete.as_ref() == Some(&m) {
            match &m {
                Manage::Tag(id) => {
                    let users: Vec<String> = saved
                        .iter()
                        .filter(|v| {
                            v.spec.tag == Some(*id)
                                || v.spec
                                    .rule
                                    .as_ref()
                                    .is_some_and(|r| r.tag_ids().contains(id))
                        })
                        .map(|v| v.spec.name.clone())
                        .collect();
                    ui.colored_label(crate::theme::WARNING, tr_ed("ed.removing-a-tag-takes"));
                    if !users.is_empty() {
                        ui.colored_label(
                            crate::theme::WARNING,
                            trf_ed("ed.saved-views-use-it", &[&users.join(", ")]),
                        );
                    }
                }
                Manage::Collection(_) => {
                    ui.colored_label(
                        crate::theme::WARNING,
                        tr_ed("ed.removing-a-collection-removes"),
                    );
                }
            }
        }
    }

    // ---- actions on clips (bulk bar and details) ------------------------------------------------------------------------------------------------

    /// Tag, collection and favourite actions for exactly `ids` (the ticked clips or the selected one).
    pub fn actions(&mut self, ui: &mut egui::Ui, ids: &[i64], favorite_now: Option<bool>) {
        if ids.is_empty() {
            return;
        }
        let n = ids.len();
        // A click inside these menus must not close them: they hold text fields (a click into the field would otherwise close the menu before
        // anything can be typed). Every action button closes the menu itself.
        let keep_open = || {
            egui::containers::menu::MenuConfig::new()
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        };
        egui::containers::menu::MenuButton::new(tr_ed("ed.tag"))
            .config(keep_open())
            .ui(ui, |ui| {
                ui.set_max_width(260.0);
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        if self.lists.tags.is_empty() {
                            ui.weak(tr_ed("ed.no-tags-yet-create"));
                        }
                        for t in &self.lists.tags {
                            ui.horizontal(|ui| {
                                if ui
                                    .button(format!("+ {}", crate::app::clip_chars(&t.name, 18)))
                                    .on_hover_text(trf_ed("ed.add-this-tag-to", &[&n]))
                                    .clicked()
                                {
                                    self.acts.push(Act::Op(OrgOp::AssignTag {
                                        clips: ids.to_vec(),
                                        tag: t.id,
                                        assign: true,
                                    }));
                                    ui.close();
                                }
                                if ui
                                    .small_button("zdejmij")
                                    .on_hover_text(trf_ed("ed.take-this-tag-off", &[&n]))
                                    .clicked()
                                {
                                    self.acts.push(Act::Op(OrgOp::AssignTag {
                                        clips: ids.to_vec(),
                                        tag: t.id,
                                        assign: false,
                                    }));
                                    ui.close();
                                }
                            });
                        }
                    });
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_tag)
                        .char_limit(library::organize::MAX_NAME)
                        .hint_text(t("sb.tags.name"))
                        .desired_width(140.0),
                );
                if ui
                    .add_enabled(
                        !self.new_tag.trim().is_empty(),
                        egui::Button::new(tr_ed("ed.create-and-add")),
                    )
                    .clicked()
                {
                    self.acts.push(Act::Op(OrgOp::CreateTag {
                        name: std::mem::take(&mut self.new_tag),
                        assign_to: ids.to_vec(),
                    }));
                    ui.close();
                }
            });
        egui::containers::menu::MenuButton::new(tr_ed("ed.collection"))
            .config(keep_open())
            .ui(ui, |ui| {
                ui.set_max_width(260.0);
                egui::ScrollArea::vertical()
                    .max_height(260.0)
                    .show(ui, |ui| {
                        if self.lists.collections.is_empty() {
                            ui.weak(tr_ed("ed.no-collections-yet-create"));
                        }
                        for c in &self.lists.collections {
                            ui.horizontal(|ui| {
                                if ui
                                    .button(format!("+ {}", crate::app::clip_chars(&c.name, 18)))
                                    .on_hover_text(trf_ed("ed.add-clips-to-the", &[&n]))
                                    .clicked()
                                {
                                    self.acts.push(Act::Op(OrgOp::CollectionMembers {
                                        collection: c.id,
                                        clips: ids.to_vec(),
                                        add: true,
                                    }));
                                    ui.close();
                                }
                                if ui
                                    .small_button(tr_ed("ed.remove-from"))
                                    .on_hover_text(tr_ed("ed.removes-from-the-collection"))
                                    .clicked()
                                {
                                    self.acts.push(Act::Op(OrgOp::CollectionMembers {
                                        collection: c.id,
                                        clips: ids.to_vec(),
                                        add: false,
                                    }));
                                    ui.close();
                                }
                            });
                        }
                    });
                ui.separator();
                ui.add(
                    egui::TextEdit::singleline(&mut self.new_collection)
                        .char_limit(library::organize::MAX_NAME)
                        .hint_text("nowa kolekcja")
                        .desired_width(140.0),
                );
                if ui
                    .add_enabled(
                        !self.new_collection.trim().is_empty(),
                        egui::Button::new(tr_ed("ed.create-and-add")),
                    )
                    .clicked()
                {
                    self.acts.push(Act::Op(OrgOp::CreateCollection {
                        name: std::mem::take(&mut self.new_collection),
                        add: ids.to_vec(),
                    }));
                    ui.close();
                }
            });
        let fav = favorite_now.unwrap_or(false);
        if ui
            .button(if n > 1 || !fav {
                tr_ed("ed.add-to-favourites")
            } else {
                tr_ed("ed.remove-from-favourites")
            })
            .on_hover_text(if n > 1 {
                tr_ed("ed.marks-all-selected-clips")
            } else {
                tr_ed("ed.toggles-the-favourite-mark")
            })
            .clicked()
        {
            self.acts.push(Act::Op(OrgOp::SetFavorites {
                clips: ids.to_vec(),
                favorite: n > 1 || !fav,
            }));
        }
        if n > 1
            && ui
                .button(tr_ed("ed.remove-from-favourites"))
                .on_hover_text(tr_ed("ed.removes-the-favourite-mark"))
                .clicked()
        {
            self.acts.push(Act::Op(OrgOp::SetFavorites {
                clips: ids.to_vec(),
                favorite: false,
            }));
        }
    }

    /// The bar above the list while clips are ticked. Returns the game to set on exactly the ticked clips when the user asks for it.
    pub fn bulk_bar(&mut self, ui: &mut egui::Ui) -> Option<(Vec<i64>, String)> {
        if self.multi.is_empty() {
            return None;
        }
        let ids: Vec<i64> = self.multi.iter().copied().collect();
        let mut game = None;
        egui::Frame::new()
            .fill(crate::theme::BG_PANEL)
            .inner_margin(egui::Margin::same(6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(trf_ed("ed.selected", &[&ids.len()]));
                    self.actions(ui, &ids, None);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.bulk_game)
                            .hint_text("gra dla zaznaczonych")
                            .desired_width(130.0),
                    );
                    if ui
                        .add_enabled(
                            !self.bulk_game.trim().is_empty(),
                            egui::Button::new(tr_ed("ed.set-game")),
                        )
                        .on_hover_text(tr_ed("ed.sets-the-game-only"))
                        .clicked()
                    {
                        game = Some((ids.clone(), self.bulk_game.trim().to_string()));
                    }
                    if ui.button(tr_ed("ed.clear-selection")).clicked() {
                        self.clear_selection();
                    }
                });
            });
        game
    }

    // ---- details of the selected clip -------------------------------------------------------------------------------------------------------

    /// A new clip was selected: the note of the previous one is written first (never lost, never written to the new clip).
    pub fn on_select(&mut self, row: &ClipRow) {
        if self.note.clip_id == row.id && self.note.identity == row.identity {
            return;
        }
        self.flush_note();
        self.note = NoteState {
            identity: row.identity.clone(),
            clip_id: row.id,
            ..NoteState::default()
        };
        self.sel_tags.clear();
    }

    /// Writes the pending note now.
    pub fn flush_note(&mut self) {
        // control characters (a paste can bring them) are not stored; dropping them here keeps the text and the stored note equal
        if self
            .note
            .text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t' | '\r'))
        {
            self.note
                .text
                .retain(|c| !c.is_control() || matches!(c, '\n' | '\t' | '\r'));
        }
        if self.note.loaded && self.note.text != self.note.saved && self.note.clip_id != 0 {
            self.acts.push(Act::Op(OrgOp::SetNote {
                clip: self.note.clip_id,
                text: self.note.text.clone(),
            }));
            self.note.saved.clone_from(&self.note.text);
        }
        self.note.changed_at = None;
    }

    /// The stored note arrived (ignored when the selection moved on or the user already typed).
    pub fn note_arrived(&mut self, identity: &str, text: Option<String>) {
        if self.note.identity == identity && !self.note.loaded {
            let t = text.unwrap_or_default();
            self.note.text.clone_from(&t);
            self.note.saved = t;
            self.note.loaded = true;
        }
    }

    /// Tags and note of the selected clip, below the buttons of the preview panel.
    pub fn details(&mut self, ui: &mut egui::Ui, row: &ClipRow) {
        ui.separator();
        ui.strong(tr_ed("ed.tags-and-note"));
        ui.horizontal_wrapped(|ui| {
            if self.sel_tags.is_empty() {
                ui.weak(tr_ed("ed.no-tags"));
            }
            let tags = self.sel_tags.clone();
            for t in &tags {
                let r = ui
                    .add(
                        egui::Button::new(format!("{} ×", crate::app::clip_chars(&t.name, 18)))
                            .small(),
                    )
                    .on_hover_text(tr_ed("ed.take-this-tag-off-2"));
                if r.clicked() {
                    self.acts.push(Act::Op(OrgOp::AssignTag {
                        clips: vec![row.id],
                        tag: t.id,
                        assign: false,
                    }));
                }
            }
        });
        if self.multi.is_empty() {
            ui.horizontal_wrapped(|ui| {
                self.actions(ui, &[row.id], Some(row.favorite));
            });
        } else {
            // with ticked clips the actions belong to the bar above the list (they apply to exactly the ticked clips); two sets of buttons with
            // different targets would be easy to confuse
            ui.weak(trf_ed("ed.clips-selected-set-tags", &[&self.multi.len()]));
        }
        if row.identity.is_empty() {
            ui.weak(tr_ed("ed.this-clip-has-no"));
            return;
        }
        if !self.note.loaded {
            ui.weak(tr_ed("ed.loading-the-note"));
            return;
        }
        let before = self.note.text.clone();
        let r = ui.add(
            egui::TextEdit::multiline(&mut self.note.text)
                .char_limit(MAX_NOTE)
                .desired_rows(3)
                .hint_text(tr_ed("ed.note-plain-text-saves"))
                .desired_width(f32::INFINITY),
        );
        if self.note.text != before {
            self.note.changed_at = Some(Instant::now());
        }
        if r.lost_focus() {
            self.flush_note();
        }
        if let Some(t) = self.note.changed_at {
            let left = NOTE_DEBOUNCE.saturating_sub(t.elapsed());
            if left.is_zero() {
                self.flush_note();
            } else {
                ui.ctx().request_repaint_after(left);
            }
        }
        ui.weak(trf_ed(
            "ed.characters",
            &[
                &self.note.text.chars().count(),
                &MAX_NOTE,
                &if self.note.changed_at.is_some() {
                    " · zapisywanie…"
                } else {
                    ""
                },
            ],
        ));
    }

    /// Short text for the empty list when the source is the reason.
    #[must_use]
    pub fn source_name(&self, saved: &[StoredView]) -> Option<String> {
        match &self.source {
            Source::Preset(Preset::All) | Source::Custom => None,
            Source::Preset(p) => Some(p.label(&self.settings)),
            Source::Tag(id) => self
                .lists
                .tags
                .iter()
                .find(|t| t.id == *id)
                .map(|t| format!("tag „{}”", t.name)),
            Source::Collection(id) => self
                .lists
                .collections
                .iter()
                .find(|c| c.id == *id)
                .map(|c| format!("kolekcja „{}”", c.name)),
            Source::Smart(id) => saved
                .iter()
                .find(|v| v.id == *id)
                .map(|v| format!("kolekcja inteligentna „{}”", v.spec.name)),
        }
    }
}

/// `true` when a rule depends on today's date (it must be compiled again at midnight).
fn rule_is_relative(r: &Rule) -> bool {
    match r {
        Rule::All(v) | Rule::Any(v) => v.iter().any(rule_is_relative),
        Rule::Not(i) => rule_is_relative(i),
        Rule::Cond(Cond::Date(_, DateSpec::LastDays(_))) => true,
        Rule::Cond(_) => false,
    }
}

/// Position of every group in the virtual list: `(group index, top y, first list index, count, item rows)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupSlot {
    /// Index into [`OrgUi::groups`].
    pub group: usize,
    /// Top of the header.
    pub y: f32,
    /// List index of the first clip of the group.
    pub start: i64,
    /// Clips in the group.
    pub count: i64,
    /// Rows of cards below the header (0 when collapsed).
    pub rows: usize,
}

/// Lays out the groups: a header of `header_h`, then `rows` rows of `item_h`. A collapsed group keeps its header only; the clips of a
/// collapsed group still count in `start` (they are in the list order, just not drawn).
#[must_use]
pub fn layout_groups(
    groups: &[GroupCount],
    collapsed: impl Fn(&str) -> bool,
    cols: usize,
    header_h: f32,
    item_h: f32,
) -> (Vec<GroupSlot>, f32) {
    let cols = cols.max(1);
    let mut y = 0.0_f32;
    let mut start = 0_i64;
    let mut out = Vec::with_capacity(groups.len());
    for (i, g) in groups.iter().enumerate() {
        let count = g.clips.max(0);
        let rows = if collapsed(&g.key) {
            0
        } else {
            usize::try_from(count).unwrap_or(0).div_ceil(cols)
        };
        out.push(GroupSlot {
            group: i,
            y,
            start,
            count,
            rows,
        });
        y += header_h + rows as f32 * item_h;
        start += count;
    }
    (out, y)
}

/// Index of the first slot that can be visible at `y` (binary search on the tops).
#[must_use]
pub fn first_visible_slot(slots: &[GroupSlot], y: f32) -> usize {
    slots.partition_point(|s| s.y <= y).saturating_sub(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(key: &str, n: i64) -> GroupCount {
        GroupCount {
            key: key.into(),
            label: key.into(),
            clips: n,
        }
    }

    #[test]
    fn group_layout_counts_every_clip_once_and_skips_collapsed_rows() {
        let groups = [g("a", 5), g("b", 3), g("c", 1)];
        let (slots, h) = layout_groups(&groups, |k| k == "b", 2, 30.0, 100.0);
        assert_eq!(slots[0].start, 0);
        assert_eq!(
            slots[1].start, 5,
            "the collapsed group still owns its list indexes"
        );
        assert_eq!(slots[2].start, 8);
        assert_eq!(slots.iter().map(|s| s.count).sum::<i64>(), 9);
        assert_eq!(slots[0].rows, 3);
        assert_eq!(slots[1].rows, 0);
        assert_eq!(slots[2].rows, 1);
        assert!((h - (30.0 * 3.0 + 400.0)).abs() < 0.01);
        assert_eq!(first_visible_slot(&slots, 0.0), 0);
        assert_eq!(first_visible_slot(&slots, slots[1].y + 1.0), 1);
        assert_eq!(first_visible_slot(&slots, h), 2);
    }

    #[test]
    fn presets_are_typed_rules_and_the_settings_survive_garbage() {
        let s = OrgSettings::parse("large_mib=250\nlimit_mib=abc\nfoo=1\nlimit_mib=0\n");
        assert_eq!(
            s,
            OrgSettings {
                large_mib: 250,
                limit_mib: DEFAULT_LIMIT_MIB
            }
        );
        assert_eq!(OrgSettings::parse(&s.encode()), s);
        assert!(preset_rule(Preset::All, &s).is_none());
        assert_eq!(
            preset_rule(Preset::WithinLimit, &OrgSettings::default()),
            Some(Rule::Cond(Cond::Num(
                NumProp::Size,
                CmpOp::Le,
                10 * 1_048_576
            )))
        );
        assert!(rule_is_relative(
            &preset_rule(Preset::Last7Days, &s).expect("rule")
        ));
        assert!(!rule_is_relative(
            &preset_rule(Preset::Large, &s).expect("rule")
        ));
    }

    #[test]
    fn a_note_is_flushed_for_the_old_clip_before_the_new_one_is_selected() {
        let mut o = OrgUi::new(OrgSettings::default(), 0);
        o.note = NoteState {
            identity: "fp2-a".into(),
            clip_id: 7,
            text: "nowa treść".into(),
            saved: "stara".into(),
            loaded: true,
            changed_at: Some(Instant::now()),
        };
        let row = ClipRow {
            id: 8,
            uid: "u".into(),
            path: "p".into(),
            file_name: "f".into(),
            folder_id: 1,
            size_bytes: 1,
            created_ms: None,
            modified_ms: None,
            recorded_ms: None,
            sort_date_ms: 0,
            duration_ms: None,
            container: None,
            video_codec: None,
            width: None,
            height: None,
            fps_milli: None,
            audio_tracks: None,
            game: None,
            meta_state: media_core::model::MetaState::Complete,
            meta_error: None,
            state: library::db::ClipState::Available,
            favorite: false,
            identity: "fp2-b".into(),
            has_note: false,
        };
        o.on_select(&row);
        let Some(Act::Op(OrgOp::SetNote { clip, text })) = o.acts.pop() else {
            panic!("the pending note must be written");
        };
        assert_eq!((clip, text.as_str()), (7, "nowa treść"));
        assert_eq!(o.note.identity, "fp2-b");
        assert!(!o.note.loaded);
        // a late answer for the previous clip is ignored
        o.note_arrived("fp2-a", Some("zła".into()));
        assert!(!o.note.loaded);
        o.note_arrived("fp2-b", Some("dobra".into()));
        assert_eq!(o.note.text, "dobra");
    }
}
