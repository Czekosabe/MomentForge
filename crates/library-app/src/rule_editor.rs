//! Rule editor of smart collections (Task 023, UI requirement G).
//!
//! The user never types SQL or a rule text: every condition is a row of three controls (property, operator, value), conditions are combined by
//! "wszystkie" (AND) / "dowolny" (OR), a row can be negated ("NIE") and one level of groups is available for nesting. The draft is converted to a
//! typed [`library::rules::Rule`] and validated with the same limits as the engine (`Rule::validate`) before it can be saved; a rule that was
//! stored with a deeper nesting is shown read-only instead of being flattened (that would change its meaning).

use eframe::egui;
use library::organize::{CollectionInfo, TagInfo};
use library::rules::{
    Civil, CmpOp, Cond, DateProp, DateSpec, NumProp, PresentProp, Rule, TagMode, TextOp, TextProp,
};

/// What a condition row talks about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    /// Game.
    Game,
    /// File name.
    Name,
    /// Note.
    Note,
    /// Video codec.
    Codec,
    /// Container.
    Container,
    /// Size in MiB.
    Size,
    /// Duration in seconds.
    Duration,
    /// Width in pixels.
    Width,
    /// Height in pixels.
    Height,
    /// Frames per second.
    Fps,
    /// Recording date.
    Recorded,
    /// File date.
    FileDate,
    /// Date the library first saw the file.
    Added,
    /// Favourite.
    Favorite,
    /// Tags.
    Tags,
    /// Member of a manual collection.
    Collection,
    /// Source file available.
    Available,
    /// Unfinished edit.
    Project,
    /// A value is known / written.
    Has(PresentProp),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Num,
    Date,
    Flag,
    TagSet,
    CollPick,
}

/// Every property offered by the editor, with its label.
pub const FIELDS: [(Field, &str); 26] = [
    (Field::Game, "Gra"),
    (Field::Name, "Nazwa pliku"),
    (Field::Note, "Notatka"),
    (Field::Codec, "Kodek wideo"),
    (Field::Container, "Kontener"),
    (Field::Size, "Rozmiar (MiB)"),
    (Field::Duration, "Czas trwania (s)"),
    (Field::Width, "Szerokość (px)"),
    (Field::Height, "Wysokość (px)"),
    (Field::Fps, "Klatki na sekundę"),
    (Field::Recorded, "Data nagrania"),
    (Field::FileDate, "Data pliku"),
    (Field::Added, "Data dodania do biblioteki"),
    (Field::Favorite, "Ulubiony"),
    (Field::Tags, "Tagi"),
    (Field::Collection, "Kolekcja ręczna"),
    (Field::Available, "Plik dostępny"),
    (Field::Project, "Nieukończona edycja"),
    (Field::Has(PresentProp::Game), "Znana gra"),
    (Field::Has(PresentProp::Note), "Ma notatkę"),
    (Field::Has(PresentProp::Codec), "Znany kodek"),
    (Field::Has(PresentProp::Container), "Znany kontener"),
    (
        Field::Has(PresentProp::RecordedDate),
        "Zapisana data nagrania",
    ),
    (Field::Has(PresentProp::Duration), "Znany czas trwania"),
    (Field::Has(PresentProp::Resolution), "Znana rozdzielczość"),
    (Field::Has(PresentProp::Fps), "Znane klatki na sekundę"),
];

fn kind(f: Field) -> Kind {
    match f {
        Field::Game | Field::Name | Field::Note | Field::Codec | Field::Container => Kind::Text,
        Field::Size | Field::Duration | Field::Width | Field::Height | Field::Fps => Kind::Num,
        Field::Recorded | Field::FileDate | Field::Added => Kind::Date,
        Field::Favorite | Field::Available | Field::Project | Field::Has(_) => Kind::Flag,
        Field::Tags => Kind::TagSet,
        Field::Collection => Kind::CollPick,
    }
}

fn label(f: Field) -> &'static str {
    FIELDS
        .iter()
        .find(|(x, _)| *x == f)
        .map_or("?", |(_, l)| *l)
}

fn ops(f: Field) -> &'static [&'static str] {
    match (kind(f), f) {
        (Kind::Text, _) => &["jest", "zawiera"],
        (Kind::Num, _) => &["<", "≤", "=", "≥", ">"],
        (Kind::Date, _) => &["przed dniem", "od dnia", "w dniu", "w ostatnich N dniach"],
        (Kind::Flag, Field::Available) => &["tak", "nie (brak lub niedostępny)"],
        (Kind::Flag, _) => &["tak", "nie"],
        (Kind::TagSet, _) => &["wszystkie z", "dowolny z", "brak tagów", "ma jakiś tag"],
        (Kind::CollPick, _) => &["należy do"],
    }
}

/// One condition row.
#[derive(Clone, Debug, PartialEq)]
pub struct CondDraft {
    /// "NIE" in front of the condition.
    pub negate: bool,
    /// Property.
    pub field: Field,
    /// Operator index (see `ops`).
    pub op: usize,
    /// Value text (text, number, date or N).
    pub text: String,
    /// Chosen tag ids / the collection id.
    pub ids: Vec<i64>,
    /// L-166(b): the EXACT stored number of a numeric condition loaded from a saved rule, with the property and the text the editor showed for it. The
    /// editor shows a size in MiB with three decimals (`10 000 000 B` is `9.537`), so re-reading the shown text would silently change the meaning of a
    /// rule that is opened and saved again without a change; while property and text are untouched the exact number is kept.
    orig: ExactValue,
}

/// The bookkeeping of [CondDraft::orig]; it is NOT part of what a draft is equal to (two drafts that look the same are the same draft).
#[derive(Clone, Debug, Default)]
struct ExactValue(Option<(Field, String, i64)>);
impl PartialEq for ExactValue {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl CondDraft {
    fn new(field: Field) -> Self {
        Self {
            negate: false,
            field,
            op: usize::from(matches!(field, Field::Name | Field::Note)),
            text: String::new(),
            ids: Vec::new(),
            orig: ExactValue(None),
        }
    }

    fn num(&self) -> Result<i64, String> {
        if let Some((f, shown, exact)) = &self.orig.0
            && *f == self.field
            && *shown == self.text
        {
            return Ok(*exact);
        }
        let t = self.text.trim().replace(',', ".");
        let v: f64 = t
            .parse()
            .map_err(|_| format!("„{}”: oczekiwano liczby", self.text.trim()))?;
        if !v.is_finite() || v < 0.0 {
            return Err("liczba musi być nieujemna".into());
        }
        let scaled = match self.field {
            Field::Size => v * 1_048_576.0,
            Field::Duration | Field::Fps => v * 1000.0,
            _ => v,
        };
        if scaled > 9.0e15 {
            return Err("liczba jest za duża".into());
        }
        #[allow(clippy::cast_possible_truncation)]
        Ok(scaled.round() as i64)
    }

    fn to_rule(&self) -> Result<Rule, String> {
        let name = label(self.field);
        let c = match self.field {
            Field::Game | Field::Name | Field::Note | Field::Codec | Field::Container => {
                let p = match self.field {
                    Field::Game => TextProp::Game,
                    Field::Name => TextProp::Name,
                    Field::Note => TextProp::Note,
                    Field::Codec => TextProp::Codec,
                    _ => TextProp::Container,
                };
                let t = self.text.trim();
                if t.is_empty() {
                    return Err(format!("{name}: wpisz tekst do porównania"));
                }
                Cond::Text(
                    p,
                    if self.op == 0 {
                        TextOp::Is
                    } else {
                        TextOp::Has
                    },
                    t.to_string(),
                )
            }
            Field::Size | Field::Duration | Field::Width | Field::Height | Field::Fps => {
                let p = match self.field {
                    Field::Size => NumProp::Size,
                    Field::Duration => NumProp::Duration,
                    Field::Width => NumProp::Width,
                    Field::Height => NumProp::Height,
                    _ => NumProp::Fps,
                };
                let op = [CmpOp::Lt, CmpOp::Le, CmpOp::Eq, CmpOp::Ge, CmpOp::Gt][self.op.min(4)];
                Cond::Num(p, op, self.num().map_err(|e| format!("{name}: {e}"))?)
            }
            Field::Recorded | Field::FileDate | Field::Added => {
                let p = match self.field {
                    Field::Recorded => DateProp::Recorded,
                    Field::FileDate => DateProp::File,
                    _ => DateProp::Added,
                };
                let t = self.text.trim();
                let spec = if self.op == 3 {
                    DateSpec::LastDays(
                        t.parse::<u32>()
                            .map_err(|_| format!("{name}: N to liczba dni (np. 7)"))?,
                    )
                } else {
                    let d = Civil::parse(t).map_err(|e| format!("{name}: {e}"))?;
                    match self.op {
                        0 => DateSpec::Before(d),
                        1 => DateSpec::From(d),
                        _ => DateSpec::On(d),
                    }
                };
                Cond::Date(p, spec)
            }
            Field::Favorite => Cond::Favorite(self.op == 0),
            Field::Available => Cond::Available(self.op == 0),
            Field::Project => Cond::HasProject(self.op == 0),
            Field::Has(p) => Cond::Present(p, self.op == 0),
            Field::Tags => {
                let mode =
                    [TagMode::All, TagMode::Any, TagMode::None, TagMode::Some][self.op.min(3)];
                if matches!(mode, TagMode::All | TagMode::Any) && self.ids.is_empty() {
                    return Err("Tagi: zaznacz co najmniej jeden tag".into());
                }
                let ids = if matches!(mode, TagMode::All | TagMode::Any) {
                    self.ids.clone()
                } else {
                    Vec::new()
                };
                Cond::Tags(mode, ids)
            }
            Field::Collection => match self.ids.first() {
                Some(id) => Cond::InCollection(*id),
                None => return Err("Kolekcja: wybierz kolekcję".into()),
            },
        };
        let r = Rule::Cond(c);
        Ok(if self.negate {
            Rule::Not(Box::new(r))
        } else {
            r
        })
    }

    fn from_cond(c: &Cond, negate: bool) -> Self {
        let mut d = Self::new(Field::Game);
        d.negate = negate;
        match c {
            Cond::Text(p, o, t) => {
                d.field = match p {
                    TextProp::Game => Field::Game,
                    TextProp::Name => Field::Name,
                    TextProp::Note => Field::Note,
                    TextProp::Codec => Field::Codec,
                    TextProp::Container => Field::Container,
                };
                d.op = usize::from(*o == TextOp::Has);
                d.text.clone_from(t);
            }
            Cond::Present(p, v) => {
                d.field = Field::Has(*p);
                d.op = usize::from(!*v);
            }
            Cond::Num(p, o, v) => {
                d.field = match p {
                    NumProp::Size => Field::Size,
                    NumProp::Duration => Field::Duration,
                    NumProp::Width => Field::Width,
                    NumProp::Height => Field::Height,
                    NumProp::Fps => Field::Fps,
                };
                d.op = match o {
                    CmpOp::Lt => 0,
                    CmpOp::Le => 1,
                    CmpOp::Eq => 2,
                    CmpOp::Ge => 3,
                    CmpOp::Gt => 4,
                };
                #[allow(clippy::cast_precision_loss)]
                let shown = match p {
                    NumProp::Size => *v as f64 / 1_048_576.0,
                    NumProp::Duration | NumProp::Fps => *v as f64 / 1000.0,
                    _ => *v as f64,
                };
                d.text = trim_num(shown);
                d.orig = ExactValue(Some((d.field, d.text.clone(), *v)));
            }
            Cond::Date(p, s) => {
                d.field = match p {
                    DateProp::Recorded => Field::Recorded,
                    DateProp::File => Field::FileDate,
                    DateProp::Added => Field::Added,
                };
                match s {
                    DateSpec::Before(c) => {
                        d.op = 0;
                        d.text = c.to_string();
                    }
                    DateSpec::From(c) => {
                        d.op = 1;
                        d.text = c.to_string();
                    }
                    DateSpec::On(c) => {
                        d.op = 2;
                        d.text = c.to_string();
                    }
                    DateSpec::LastDays(n) => {
                        d.op = 3;
                        d.text = n.to_string();
                    }
                }
            }
            Cond::Favorite(v) => {
                d.field = Field::Favorite;
                d.op = usize::from(!*v);
            }
            Cond::Tags(m, ids) => {
                d.field = Field::Tags;
                d.op = match m {
                    TagMode::All => 0,
                    TagMode::Any => 1,
                    TagMode::None => 2,
                    TagMode::Some => 3,
                };
                d.ids.clone_from(ids);
            }
            Cond::InCollection(id) => {
                d.field = Field::Collection;
                d.ids = vec![*id];
            }
            Cond::Available(v) => {
                d.field = Field::Available;
                d.op = usize::from(!*v);
            }
            Cond::HasProject(v) => {
                d.field = Field::Project;
                d.op = usize::from(!*v);
            }
        }
        d
    }
}

fn trim_num(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// An item of the top level: one condition or a group of conditions.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    /// A condition.
    Leaf(CondDraft),
    /// A group (one level of nesting).
    Group {
        /// "NIE" in front of the whole group.
        negate: bool,
        /// Any (OR) instead of all (AND).
        any: bool,
        /// Conditions of the group.
        leaves: Vec<CondDraft>,
    },
}

/// The editable form of a rule.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Draft {
    /// Top level: any (OR) instead of all (AND).
    pub any: bool,
    /// Items.
    pub items: Vec<Item>,
}

fn leaf_of(r: &Rule) -> Option<CondDraft> {
    match r {
        Rule::Cond(c) => Some(CondDraft::from_cond(c, false)),
        Rule::Not(inner) => match &**inner {
            Rule::Cond(c) => Some(CondDraft::from_cond(c, true)),
            _ => None,
        },
        _ => None,
    }
}

fn group_of(r: &Rule, negate: bool) -> Option<Item> {
    let (any, v) = match r {
        Rule::All(v) => (false, v),
        Rule::Any(v) => (true, v),
        _ => return None,
    };
    let leaves: Option<Vec<CondDraft>> = v.iter().map(leaf_of).collect();
    Some(Item::Group {
        negate,
        any,
        leaves: leaves?,
    })
}

impl Draft {
    /// The draft of a stored rule, or why the editor cannot show it (it then stays untouched).
    ///
    /// # Errors
    /// The rule is nested deeper than the editor offers.
    pub fn from_rule(r: &Rule) -> Result<Self, String> {
        let (any, children): (bool, Vec<&Rule>) = match r {
            Rule::All(v) => (false, v.iter().collect()),
            Rule::Any(v) => (true, v.iter().collect()),
            other => (false, vec![other]),
        };
        let mut items = Vec::new();
        for c in children {
            if let Some(l) = leaf_of(c) {
                items.push(Item::Leaf(l));
            } else if let Some(g) = group_of(c, false) {
                items.push(g);
            } else if let Rule::Not(inner) = c
                && let Some(g) = group_of(inner, true)
            {
                items.push(g);
            } else {
                return Err("Reguła jest zagnieżdżona głębiej, niż pokazuje edytor. Działa bez zmian, ale nie można jej tu edytować.".into());
            }
        }
        Ok(Self { any, items })
    }

    /// The typed rule, or the first problem in words.
    ///
    /// # Errors
    /// A value is missing or malformed, or a limit of the engine is exceeded.
    pub fn to_rule(&self) -> Result<Rule, String> {
        let mut out = Vec::new();
        for it in &self.items {
            match it {
                Item::Leaf(l) => out.push(l.to_rule()?),
                Item::Group {
                    negate,
                    any,
                    leaves,
                } => {
                    if leaves.is_empty() {
                        return Err("Pusta grupa warunków: dodaj warunek albo usuń grupę".into());
                    }
                    let v = leaves
                        .iter()
                        .map(CondDraft::to_rule)
                        .collect::<Result<Vec<_>, _>>()?;
                    let g = if *any { Rule::Any(v) } else { Rule::All(v) };
                    out.push(if *negate { Rule::Not(Box::new(g)) } else { g });
                }
            }
        }
        let rule = if self.any {
            Rule::Any(out)
        } else {
            Rule::All(out)
        };
        rule.validate().map_err(|e| e.to_string())?;
        Ok(rule)
    }

    fn cond_total(&self) -> usize {
        self.items
            .iter()
            .map(|i| match i {
                Item::Leaf(_) => 1,
                Item::Group { leaves, .. } => leaves.len(),
            })
            .sum()
    }
}

/// What the editor window asks the application to do.
#[derive(Default)]
pub struct EditorOut {
    /// Save: `(existing view id, name, rule)`.
    pub save: Option<(Option<i64>, String, Rule)>,
    /// Count the clips this rule matches (a controlled, bounded query).
    pub count: Option<Rule>,
    /// The window was closed without saving.
    pub close: bool,
}

/// The editor window state.
pub struct RuleEditor {
    /// Name of the smart collection.
    pub name: String,
    /// The stored view being edited (`None` = new).
    pub existing: Option<i64>,
    /// The draft.
    pub draft: Draft,
    /// Why the stored rule cannot be edited here.
    pub unsupported: Option<String>,
    /// The last problem found (shown in red).
    pub error: Option<String>,
    /// Result of the last count (`None` = not counted since the last change).
    pub count: Option<i64>,
    /// A count is being computed.
    pub count_pending: bool,
}

impl RuleEditor {
    /// A new, empty smart collection.
    #[must_use]
    pub fn new_empty() -> Self {
        Self {
            name: String::new(),
            existing: None,
            draft: Draft {
                any: false,
                items: vec![Item::Leaf(CondDraft::new(Field::Favorite))],
            },
            unsupported: None,
            error: None,
            count: None,
            count_pending: false,
        }
    }

    /// Edits a stored smart collection.
    #[must_use]
    pub fn edit(id: i64, name: &str, rule: Option<&Rule>) -> Self {
        let (draft, unsupported) = match rule {
            None => (Draft::default(), None),
            Some(r) => match Draft::from_rule(r) {
                Ok(d) => (d, None),
                Err(e) => (Draft::default(), Some(e)),
            },
        };
        Self {
            name: name.to_string(),
            existing: Some(id),
            draft,
            unsupported,
            error: None,
            count: None,
            count_pending: false,
        }
    }

    /// Draws the window. `tags` and `collections` are the current lists (a deleted one simply cannot be chosen again).
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        tags: &[TagInfo],
        collections: &[CollectionInfo],
    ) -> EditorOut {
        let mut out = EditorOut::default();
        let mut open = true;
        let w = (ctx.content_rect().width() - 40.0).clamp(300.0, 620.0);
        let h = (ctx.content_rect().height() - 80.0).max(200.0);
        let before = self.draft.clone();
        egui::Window::new(if self.existing.is_some() {
            "Edytuj inteligentną kolekcję"
        } else {
            "Nowa inteligentna kolekcja"
        })
        .open(&mut open)
        .collapsible(false)
        .constrain(true)
        .default_width(w)
        .max_height(h)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .max_height((h - 70.0).max(120.0))
                .auto_shrink([false, true])
                .show(ui, |ui| self.body(ui, tags, collections));
            ui.separator();
            if let Some(e) = &self.error {
                ui.colored_label(crate::theme::ERROR, e);
            }
            ui.horizontal_wrapped(|ui| {
                let can = self.unsupported.is_none();
                if ui
                    .add_enabled(can && !self.count_pending, egui::Button::new("Policz pasujące"))
                    .on_hover_text("Liczy klipy z całej biblioteki, które spełniają tę regułę (nic nie jest skanowane ani zmieniane)")
                    .clicked()
                {
                    match self.draft.to_rule() {
                        Ok(r) => {
                            self.error = None;
                            self.count = None;
                            self.count_pending = true;
                            out.count = Some(r);
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                if self.count_pending {
                    ui.weak("liczenie…");
                } else if let Some(n) = self.count {
                    ui.label(format!("Pasuje klipów: {n}"));
                }
                if ui
                    .add_enabled(
                        can && !self.name.trim().is_empty(),
                        crate::theme::primary_button("Zapisz"),
                    )
                    .clicked()
                {
                    match self.draft.to_rule() {
                        Ok(r) => out.save = Some((self.existing, self.name.trim().to_string(), r)),
                        Err(e) => self.error = Some(e),
                    }
                }
                if ui.button("Anuluj").clicked() {
                    out.close = true;
                }
            });
        });
        if !open {
            out.close = true;
        }
        if self.draft != before {
            self.count = None;
            self.error = None;
        }
        out
    }

    fn body(&mut self, ui: &mut egui::Ui, tags: &[TagInfo], collections: &[CollectionInfo]) {
        ui.label("Nazwa:");
        ui.add(
            egui::TextEdit::singleline(&mut self.name)
                .char_limit(library::organize::MAX_NAME)
                .hint_text("np. Duże klipy z Delta Force")
                .desired_width(f32::INFINITY),
        );
        if let Some(u) = &self.unsupported {
            ui.add_space(6.0);
            ui.colored_label(crate::theme::WARNING, u);
            return;
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Klip pasuje, gdy spełnia");
            egui::ComboBox::from_id_salt("rule-top")
                .selected_text(if self.draft.any {
                    "dowolny z warunków"
                } else {
                    "wszystkie warunki"
                })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.draft.any, false, "wszystkie warunki (I)");
                    ui.selectable_value(&mut self.draft.any, true, "dowolny z warunków (LUB)");
                });
        });
        ui.weak("Wartości nieznane (brak daty, gry, czasu…) nigdy nie spełniają porównania; użyj „Znana …” lub „NIE”, aby je wybrać jawnie.");
        ui.add_space(4.0);
        let mut remove: Option<usize> = None;
        let n_items = self.draft.items.len();
        for (i, it) in self.draft.items.iter_mut().enumerate() {
            ui.push_id(("item", i), |ui| match it {
                Item::Leaf(l) => {
                    ui.horizontal_wrapped(|ui| {
                        if cond_row(ui, l, tags, collections) {
                            remove = Some(i);
                        }
                    });
                }
                Item::Group {
                    negate,
                    any,
                    leaves,
                } => {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(negate, "NIE");
                            ui.label("Grupa: spełnia");
                            egui::ComboBox::from_id_salt("grp")
                                .selected_text(if *any { "dowolny" } else { "wszystkie" })
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(any, false, "wszystkie (I)");
                                    ui.selectable_value(any, true, "dowolny (LUB)");
                                });
                            if ui.small_button("Usuń grupę").clicked() {
                                remove = Some(i);
                            }
                        });
                        let mut rm: Option<usize> = None;
                        for (j, l) in leaves.iter_mut().enumerate() {
                            ui.push_id(("leaf", j), |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    if cond_row(ui, l, tags, collections) {
                                        rm = Some(j);
                                    }
                                });
                            });
                        }
                        if let Some(j) = rm {
                            leaves.remove(j);
                        }
                        if ui.small_button("+ warunek w grupie").clicked() {
                            leaves.push(CondDraft::new(Field::Favorite));
                        }
                    });
                }
            });
            if i + 1 < n_items {
                ui.weak(if self.draft.any { "LUB" } else { "I" });
            }
        }
        if let Some(i) = remove {
            self.draft.items.remove(i);
        }
        ui.add_space(4.0);
        let total = self.draft.cond_total();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    total < library::rules::MAX_CONDS,
                    egui::Button::new("+ warunek"),
                )
                .clicked()
            {
                self.draft
                    .items
                    .push(Item::Leaf(CondDraft::new(Field::Favorite)));
            }
            if ui
                .add_enabled(
                    total < library::rules::MAX_CONDS,
                    egui::Button::new("+ grupa"),
                )
                .clicked()
            {
                self.draft.items.push(Item::Group {
                    negate: false,
                    any: true,
                    leaves: vec![CondDraft::new(Field::Favorite)],
                });
            }
            ui.weak(format!("{total}/{} warunków", library::rules::MAX_CONDS));
        });
        if self.draft.items.is_empty() {
            ui.colored_label(
                crate::theme::INFO,
                "Bez warunków kolekcja zawiera wszystkie klipy.",
            );
        }
    }
}

/// One condition row; returns `true` when its "Usuń" was pressed.
fn cond_row(
    ui: &mut egui::Ui,
    l: &mut CondDraft,
    tags: &[TagInfo],
    collections: &[CollectionInfo],
) -> bool {
    ui.checkbox(&mut l.negate, "NIE");
    let before = l.field;
    egui::ComboBox::from_id_salt("field")
        .width(190.0)
        .selected_text(label(l.field))
        .show_ui(ui, |ui| {
            for (f, name) in FIELDS {
                ui.selectable_value(&mut l.field, f, name);
            }
        });
    if l.field != before {
        *l = CondDraft {
            negate: l.negate,
            ..CondDraft::new(l.field)
        };
    }
    let o = ops(l.field);
    l.op = l.op.min(o.len() - 1);
    if o.len() > 1 {
        egui::ComboBox::from_id_salt("op")
            .width(120.0)
            .selected_text(o[l.op])
            .show_ui(ui, |ui| {
                for (k, name) in o.iter().enumerate() {
                    ui.selectable_value(&mut l.op, k, *name);
                }
            });
    } else {
        ui.label(o[0]);
    }
    match kind(l.field) {
        Kind::Text => {
            ui.add(
                egui::TextEdit::singleline(&mut l.text)
                    .char_limit(library::rules::MAX_TEXT)
                    .desired_width(150.0),
            );
        }
        Kind::Num => {
            ui.add(egui::TextEdit::singleline(&mut l.text).desired_width(80.0));
        }
        Kind::Date => {
            ui.add(
                egui::TextEdit::singleline(&mut l.text)
                    .hint_text(if l.op == 3 { "np. 7" } else { "RRRR-MM-DD" })
                    .desired_width(110.0),
            );
        }
        Kind::Flag => {}
        Kind::TagSet => {
            if l.op < 2 {
                if tags.is_empty() {
                    ui.weak("(brak tagów)");
                }
                for t in tags.iter().take(200) {
                    let mut on = l.ids.contains(&t.id);
                    if ui
                        .checkbox(&mut on, crate::app::clip_chars(&t.name, 20))
                        .changed()
                    {
                        if on {
                            if l.ids.len() < library::rules::MAX_IDS {
                                l.ids.push(t.id);
                            }
                        } else {
                            l.ids.retain(|x| *x != t.id);
                        }
                    }
                }
                // a chosen tag that was deleted meanwhile stays visible so that the rule can be corrected (it never silently widens)
                for id in l.ids.clone() {
                    if !tags.iter().any(|t| t.id == id) {
                        ui.colored_label(crate::theme::WARNING, format!("(usunięty tag #{id})"));
                        if ui.small_button("odznacz").clicked() {
                            l.ids.retain(|x| *x != id);
                        }
                    }
                }
            }
        }
        Kind::CollPick => {
            let cur = l
                .ids
                .first()
                .and_then(|id| collections.iter().find(|c| c.id == *id))
                .map_or("(wybierz)".to_string(), |c| c.name.clone());
            egui::ComboBox::from_id_salt("coll")
                .width(160.0)
                .selected_text(crate::app::clip_chars(&cur, 22))
                .show_ui(ui, |ui| {
                    for c in collections {
                        if ui
                            .selectable_label(l.ids.first() == Some(&c.id), &c.name)
                            .clicked()
                        {
                            l.ids = vec![c.id];
                        }
                    }
                });
        }
    }
    ui.small_button("Usuń").clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_round_trips_through_the_typed_rule() {
        let mut size = CondDraft::new(Field::Size);
        size.op = 3;
        size.text = "100".into();
        let mut game = CondDraft::new(Field::Game);
        game.text = "Delta Force".into();
        let mut fav = CondDraft::new(Field::Favorite);
        fav.negate = true;
        let d = Draft {
            any: false,
            items: vec![
                Item::Leaf(size),
                Item::Group {
                    negate: true,
                    any: true,
                    leaves: vec![game, fav],
                },
            ],
        };
        let r = d.to_rule().expect("rule");
        assert_eq!(Draft::from_rule(&r).expect("back"), d);
    }

    /// ORG-RULE-ROUNDTRIP-R (L-166b): a saved numeric rule that is opened and saved again WITHOUT being edited keeps its exact stored number, whatever unit
    /// it was written in (bytes, decimal MB, MiB); an edit replaces it by the typed value.
    #[test]
    fn an_untouched_numeric_rule_keeps_its_exact_value_in_bytes_mb_and_mib() {
        let mib = 1_048_576_i64;
        let values: [i64; 12] = [
            0,
            1,
            1_048_575,   // one byte below 1 MiB
            mib,         // 1 MiB
            1_048_577,   // one byte above
            10_000_000,  // 10 MB written in bytes: 9.5367... MiB, shown as 9.537
            25_000_000,  // 25 MB
            26_214_400,  // 25 MiB exactly
            100_000_000, // 100 MB
            100 * mib,
            4_294_967_296,  // 4 GiB
            10_000_000_000, // 10 GB
        ];
        for v in values {
            for op in [CmpOp::Lt, CmpOp::Le, CmpOp::Eq, CmpOp::Ge, CmpOp::Gt] {
                let rule = Rule::All(vec![Rule::Cond(Cond::Num(NumProp::Size, op, v))]); // the editor's canonical top level is an AND list
                let draft = Draft::from_rule(&rule).expect("opens in the editor");
                assert_eq!(
                    draft.to_rule().expect("saves"),
                    rule,
                    "size {op:?} {v} B must survive open + save unchanged"
                );
            }
        }
        // durations (ms) and frame rates (milli-fps) are scaled the same way and are protected the same way
        for rule in [
            Rule::Cond(Cond::Num(NumProp::Duration, CmpOp::Ge, 1_234)),
            Rule::Cond(Cond::Num(NumProp::Duration, CmpOp::Le, 59_999)),
            Rule::Cond(Cond::Num(NumProp::Fps, CmpOp::Eq, 29_970)),
            Rule::Cond(Cond::Num(NumProp::Fps, CmpOp::Ge, 59_940)),
            Rule::Cond(Cond::Num(NumProp::Width, CmpOp::Ge, 1_920)),
        ] {
            let rule = Rule::All(vec![rule]);
            assert_eq!(
                Draft::from_rule(&rule)
                    .expect("opens")
                    .to_rule()
                    .expect("saves"),
                rule
            );
        }
        // an edit REPLACES the stored number: typing the shown text again with another value, or changing the property, never resurrects the old one
        let rule = Rule::All(vec![Rule::Cond(Cond::Num(
            NumProp::Size,
            CmpOp::Le,
            10_000_000,
        ))]);
        let mut draft = Draft::from_rule(&rule).expect("opens");
        let Item::Leaf(leaf) = &mut draft.items[0] else {
            panic!("one condition")
        };
        assert_eq!(
            leaf.text, "9.537",
            "the editor shows MiB with three decimals"
        );
        leaf.text = "10".into();
        assert_eq!(
            draft.to_rule().expect("saves"),
            Rule::All(vec![Rule::Cond(Cond::Num(
                NumProp::Size,
                CmpOp::Le,
                10 * mib
            ))])
        );
        let mut draft = Draft::from_rule(&rule).expect("opens");
        let Item::Leaf(leaf) = &mut draft.items[0] else {
            panic!("one condition")
        };
        leaf.field = Field::Duration; // the same text now means seconds, not MiB
        assert_eq!(
            draft.to_rule().expect("saves"),
            Rule::All(vec![Rule::Cond(Cond::Num(
                NumProp::Duration,
                CmpOp::Le,
                9_537
            ))])
        );
        // and the boundary that motivated the fix: the rounded value would have admitted a file of 10 000 269 B
        let rounded = 9.537_f64 * 1_048_576.0;
        assert!(
            rounded.round() as i64 > 10_000_000,
            "the old behaviour widened the rule"
        );
    }

    #[test]
    fn missing_values_are_reported_in_words_and_the_limits_apply() {
        let mut d = Draft {
            any: false,
            items: vec![Item::Leaf(CondDraft::new(Field::Game))],
        };
        assert!(d.to_rule().expect_err("empty text").contains("Gra"));
        d.items = (0..library::rules::MAX_CONDS + 1)
            .map(|_| Item::Leaf(CondDraft::new(Field::Favorite)))
            .collect();
        assert!(
            d.to_rule().is_err(),
            "more conditions than the engine allows"
        );
        d.items = vec![Item::Group {
            negate: false,
            any: true,
            leaves: vec![],
        }];
        assert!(
            d.to_rule().is_err(),
            "an empty group is not silently dropped"
        );
    }

    #[test]
    fn a_rule_nested_deeper_than_the_editor_is_not_flattened() {
        let deep = Rule::All(vec![Rule::Any(vec![Rule::All(vec![Rule::Cond(
            Cond::Favorite(true),
        )])])]);
        assert!(Draft::from_rule(&deep).is_err());
    }

    #[test]
    fn dates_numbers_and_tag_modes_convert_exactly() {
        let mut d = CondDraft::new(Field::Added);
        d.op = 3;
        d.text = "7".into();
        assert_eq!(
            d.to_rule().expect("rule"),
            Rule::Cond(Cond::Date(DateProp::Added, DateSpec::LastDays(7)))
        );
        d.text = "-1".into();
        assert!(d.to_rule().is_err());
        let mut s = CondDraft::new(Field::Size);
        s.op = 4;
        s.text = "1,5".into();
        assert_eq!(
            s.to_rule().expect("rule"),
            Rule::Cond(Cond::Num(NumProp::Size, CmpOp::Gt, 1_572_864))
        );
        let mut t = CondDraft::new(Field::Tags);
        t.op = 2;
        assert_eq!(
            t.to_rule().expect("rule"),
            Rule::Cond(Cond::Tags(TagMode::None, vec![]))
        );
        t.op = 0;
        assert!(t.to_rule().is_err(), "all-of with no tag chosen is refused");
    }
}
