//! Folder selection, folder tree and saved views of the library window (Task 017, LIB-24…27).
//!
//! The state here decides WHICH clips the list shows; the list itself is still produced by the query thread from the index (`ClipQuery`), so
//! switching a view never rescans a disk, never copies a file and never decodes a thumbnail that is not on screen.
//!
//! * Two modes that are never confused: "Wszystkie foldery" and "Wybrane foldery". In the second mode nothing ticked means an EMPTY list, said so
//!   in words (it is never silently turned into "all").
//! * The folder tree is built lazily from the index (`Reader::subdirs`) on its own thread: expanding a node asks for that node only.
//! * Saved views keep a configuration (see `library::views`); the last used state is restored at the next start.

use eframe::egui;
use egui::collapsing_header::CollapsingState;
use library::db::FolderInfo;
use library::query::{ClipQuery, DirFilter, FolderScope, Reader, SubDir};
use library::views::{StoredView, ViewSpec, ViewStore};
use localization::{Msg, t};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

type TreeResult = Result<(Vec<SubDir>, i64), String>;

enum Node {
    Loading,
    Ready(Vec<SubDir>),
    Failed(String),
}

/// How many tree requests may be in flight at once (an expansion storm cannot queue without bound).
const MAX_TREE_INFLIGHT: usize = 8;
/// The last used view is written at most this often.
const PERSIST_EVERY: Duration = Duration::from_millis(500);

/// State of the folder selection, the tree and the saved views.
pub struct ViewsUi {
    /// Explicit "all folders".
    pub all: bool,
    /// Ticked folders (meaningful when `all` is false).
    pub checked: BTreeSet<i64>,
    /// Sub-folders of the ticked folders / of the chosen directory count.
    pub subfolders: bool,
    /// Chosen tree directory: (path key, name shown).
    pub dir: Option<(String, String)>,
    /// Only favourites.
    pub fav_only: bool,
    store: Option<ViewStore>,
    /// Saved views.
    pub saved: Vec<StoredView>,
    name_input: String,
    new_view_open: bool,
    rename_input: String,
    selected_view: Option<i64>,
    confirm_delete: Option<i64>,
    message: Option<String>,
    pending_restore: Option<ViewSpec>,
    /// Folders of the last applied view that are not in the library any more.
    pub missing: usize,
    tree: HashMap<(i64, String), Node>,
    tree_tx: Option<Sender<(i64, String)>>,
    tree_rx: Option<Receiver<(i64, String, TreeResult)>>,
    inflight: usize,
    last_sig: Option<(u64, bool)>,
    dirty: Option<(ViewSpec, Instant)>,
}

impl ViewsUi {
    /// Opens the store, loads the saved views and the last used state (restored when the folders are known), starts the tree thread.
    pub fn new(db_path: &Path, wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> Self {
        let store = ViewStore::open(db_path).ok();
        let (saved, pending_restore) = match &store {
            Some(s) => (s.list().unwrap_or_default(), s.load_last().ok().flatten()),
            None => (Vec::new(), None),
        };
        let (rq_tx, rq_rx) = channel::<(i64, String)>();
        let (rs_tx, rs_rx) = channel::<(i64, String, TreeResult)>();
        let path: PathBuf = db_path.to_path_buf();
        let spawned = std::thread::Builder::new()
            .name("mf-folder-tree".into())
            .spawn(move || {
                let Ok(reader) = Reader::open(&path) else {
                    return;
                };
                while let Ok((fid, key)) = rq_rx.recv() {
                    let r = reader
                        .subdirs(fid, (!key.is_empty()).then_some(key.as_str()))
                        .map_err(|e| e.to_string());
                    if rs_tx.send((fid, key, r)).is_err() {
                        break;
                    }
                    wake();
                }
            })
            .is_ok();
        Self {
            all: true,
            checked: BTreeSet::new(),
            subfolders: true,
            dir: None,
            fav_only: false,
            store,
            saved,
            name_input: String::new(),
            new_view_open: false,
            rename_input: String::new(),
            selected_view: None,
            confirm_delete: None,
            message: None,
            pending_restore,
            missing: 0,
            tree: HashMap::new(),
            tree_tx: spawned.then_some(rq_tx),
            tree_rx: spawned.then_some(rs_rx),
            inflight: 0,
            last_sig: None,
            dirty: None,
        }
    }

    /// The folder scope of the query.
    pub fn scope(&self) -> FolderScope {
        if self.all {
            FolderScope::All
        } else {
            FolderScope::selected(self.checked.iter().copied(), self.subfolders)
        }
    }

    /// The directory filter of the query.
    pub fn dir_filter(&self) -> Option<DirFilter> {
        self.dir.as_ref().map(|(k, _)| DirFilter {
            key: k.clone(),
            subfolders: self.subfolders,
        })
    }

    /// Takes the state of a query (a loaded view or a restored state) over.
    pub fn adopt(&mut self, q: &ClipQuery, dir_name: Option<String>) {
        match &q.scope {
            FolderScope::All => {
                self.all = true;
                self.checked.clear();
            }
            FolderScope::Selected { ids, subfolders } => {
                self.all = false;
                self.checked = ids.iter().copied().collect();
                self.subfolders = *subfolders;
            }
        }
        if let Some(d) = &q.dir {
            self.subfolders = d.subfolders;
            let name =
                dir_name.unwrap_or_else(|| d.key.rsplit('\\').next().unwrap_or("").to_string());
            self.dir = Some((d.key.clone(), name));
        } else {
            self.dir = None;
        }
        self.fav_only = q.favorites_only;
    }

    /// Forgets a folder that left the library.
    pub fn folder_removed(&mut self, id: i64) {
        self.checked.remove(&id);
        self.tree.retain(|(f, _), _| *f != id);
        if !self.all && self.checked.is_empty() {
            self.dir = None;
        }
    }

    /// The index changed (a scan finished): the tree is read again when a node is next opened.
    pub fn index_changed(&mut self) {
        self.tree.clear();
    }

    /// The view saved as "last used" at the previous run, once, when the folders are known.
    pub fn take_restore(&mut self) -> Option<ViewSpec> {
        self.pending_restore.take()
    }

    /// One line that says what the list shows (an empty selection is named, not hidden).
    pub fn describe(&self, folders: &[FolderInfo]) -> String {
        let n = |v: usize| i64::try_from(v).unwrap_or(i64::MAX);
        let mut s = if self.all {
            Msg::new("desc.all").num("n", n(folders.len())).render()
        } else if self.checked.is_empty() {
            t("desc.none")
        } else {
            let chosen = folders
                .iter()
                .filter(|f| self.checked.contains(&f.id))
                .count();
            Msg::new("desc.some")
                .num("n", n(chosen))
                .num("total", n(folders.len()))
                .render()
        };
        if let Some((_, name)) = &self.dir {
            s.push_str(&Msg::new("desc.dir").text("name", name.clone()).render());
        }
        if !self.all && !self.checked.is_empty() {
            s.push_str(&t(if self.subfolders {
                "desc.sub"
            } else {
                "desc.nosub"
            }));
        }

        if self.fav_only {
            s.push_str(", tylko ulubione");
        }
        s
    }

    fn poll_tree(&mut self) {
        let Some(rx) = &self.tree_rx else { return };
        while let Ok((fid, key, r)) = rx.try_recv() {
            self.inflight = self.inflight.saturating_sub(1);
            let node = match r {
                Ok((dirs, _direct)) => Node::Ready(dirs),
                Err(e) => Node::Failed(e),
            };
            self.tree.insert((fid, key), node);
        }
    }

    fn request(&mut self, fid: i64, key: &str) {
        if self.inflight >= MAX_TREE_INFLIGHT {
            return; // asked again on a later frame; nothing queues without bound
        }
        if let Some(tx) = &self.tree_tx
            && tx.send((fid, key.to_string())).is_ok()
        {
            self.inflight += 1;
            self.tree.insert((fid, key.to_string()), Node::Loading);
        }
    }

    /// Draws the children of a tree node (lazily: only an OPEN node is ever asked for). Returns true when the choice changed.
    fn tree_children(&mut self, ui: &mut egui::Ui, fid: i64, key: &str) -> bool {
        let mut changed = false;
        if !self.tree.contains_key(&(fid, key.to_string())) {
            self.request(fid, key);
        }
        let dirs = match self.tree.get(&(fid, key.to_string())) {
            Some(Node::Ready(d)) => d.clone(),
            Some(Node::Failed(e)) => {
                ui.colored_label(
                    crate::theme::ERROR,
                    Msg::new("sb.tree.failed").text("why", e.clone()).render(),
                );
                return false;
            }
            _ => {
                ui.weak(t("sb.tree.loading"));
                return false;
            }
        };
        if dirs.is_empty() {
            ui.weak(t("sb.tree.empty"));
            return false;
        }
        for d in dirs {
            let id = ui.make_persistent_id(("mf-dir", fid, d.key.clone()));
            let state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
            let selected = self.dir.as_ref().is_some_and(|(k, _)| *k == d.key);
            let k = d.key.clone();
            let mut inner = false;
            let (_toggle, head, _body) = state
                .show_header(ui, |ui| {
                    let label = format!("{} ({})", crate::app::clip_chars(&d.name, 22), d.clips);
                    ui.selectable_label(selected, label).on_hover_text(&d.key)
                })
                .body(|ui| inner = self.tree_children(ui, fid, &k));
            if head.inner.clicked() {
                self.all = false;
                self.checked = BTreeSet::from([fid]);
                self.dir = Some((d.key.clone(), d.name.clone()));
                changed = true;
            }
            changed |= inner;
        }
        changed
    }

    /// The folder list with ticks and the lazy tree. `row_extra` draws the line under each folder name (the "only" button it is told about, the state and the
    /// folder's menu) and returns whether "only" was clicked.
    /// Returns true when the folder selection changed.
    pub fn folder_list(
        &mut self,
        ui: &mut egui::Ui,
        folders: &[FolderInfo],
        mut row_extra: impl FnMut(&mut egui::Ui, &FolderInfo, bool) -> bool,
    ) -> bool {
        self.poll_tree();
        let mut changed = false;
        ui.horizontal(|ui| {
            if ui
                .selectable_label(self.all, t("sb.all-folders"))
                .on_hover_text(t("sb.all-folders.hint"))
                .clicked()
                && !self.all
            {
                self.all = true;
                self.dir = None;
                changed = true;
            }
            if ui
                .selectable_label(!self.all, t("sb.chosen"))
                .on_hover_text(t("sb.chosen.hint"))
                .clicked()
                && self.all
            {
                self.all = false;
                if self.checked.is_empty() {
                    self.checked = folders.iter().map(|f| f.id).collect();
                }
                changed = true;
            }
        });
        if !self.all {
            ui.horizontal(|ui| {
                if ui.small_button(t("sb.tick-all")).clicked() {
                    self.checked = folders.iter().map(|f| f.id).collect();
                    changed = true;
                }
                if ui.small_button(t("sb.untick-all")).clicked() {
                    self.checked.clear();
                    self.dir = None;
                    changed = true;
                }
            });
            if ui
                .checkbox(&mut self.subfolders, t("sb.subfolders"))
                .on_hover_text(t("sb.subfolders.hint"))
                .changed()
            {
                changed = true;
            }
        }
        if !self.all && self.checked.is_empty() {
            ui.colored_label(crate::theme::WARNING, t("sb.none-ticked"));
        }
        ui.separator();
        for f in folders {
            let mut on = !self.all && self.checked.contains(&f.id);
            let title = format!(
                "{} ({})",
                crate::app::clip_chars(&f.display_name, 20),
                f.clip_count
            );
            let id = ui.make_persistent_id(("mf-folder", f.id));
            let state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
            let header = state.show_header(ui, |ui| {
                // the checkbox carries the folder name, so a screen reader and UI automation can name it
                if ui.checkbox(&mut on, &title).changed() {
                    if self.all {
                        self.all = false;
                        self.checked.clear();
                    }
                    if on {
                        self.checked.insert(f.id);
                    } else {
                        self.checked.remove(&f.id);
                    }
                    self.dir = None;
                    changed = true;
                }
            });
            header.body(|ui| {
                if self.tree_children(ui, f.id, "") {
                    changed = true;
                }
            });
            let only = !self.all
                && self.checked.len() == 1
                && self.checked.contains(&f.id)
                && self.dir.is_none();
            if row_extra(ui, f, only) {
                self.all = false;
                self.checked = BTreeSet::from([f.id]);
                self.dir = None;
                changed = true;
            }
            ui.add_space(2.0);
        }
        changed
    }

    // ---- saved views ---------------------------------------------------------------------------------------------------------------------------

    /// The saved-views section. `current` is the view the window shows now (saved on request). Returns a view to apply, if one was chosen.
    pub fn views_section(
        &mut self,
        ui: &mut egui::Ui,
        current: impl Fn() -> ViewSpec,
    ) -> Option<ViewSpec> {
        let mut apply = None;
        if self.store.is_none() {
            ui.weak(t("sb.views.busy"));
            return None;
        }
        if self.saved.is_empty() {
            ui.weak(t("sb.views.none"));
        }
        let mut refresh = false;
        let saved = self.saved.clone();
        for v in &saved {
            ui.horizontal(|ui| {
                let sel = self.selected_view == Some(v.id);
                if ui
                    .selectable_label(
                        sel,
                        format!(
                            "{}{}",
                            if v.spec.smart { "• " } else { "" },
                            crate::app::clip_chars(&v.spec.name, 24)
                        ),
                    )
                    .on_hover_text(if v.spec.smart {
                        "Inteligentna kolekcja: reguła, która sama aktualizuje listę z indeksu"
                    } else {
                        "Zastosuj ten widok (folder, filtry, sortowanie, układ)"
                    })
                    .clicked()
                {
                    self.selected_view = Some(v.id);
                    self.rename_input = v.spec.name.clone();
                    self.confirm_delete = None;
                    apply = Some(v.spec.clone());
                }
            });
        }
        if ui
            .selectable_label(self.new_view_open, t("sb.views.new"))
            .clicked()
        {
            self.new_view_open = !self.new_view_open;
        }
        if !self.new_view_open {
            self.name_input.clear();
        }
        if self.new_view_open {
            ui.add(
                egui::TextEdit::singleline(&mut self.name_input)
                    .hint_text(t("sb.views.name"))
                    .desired_width(f32::INFINITY),
            );
        }
        if self.new_view_open
            && ui
                .add_enabled(
                    !self.name_input.trim().is_empty(),
                    egui::Button::new(t("sb.views.save")),
                )
                .on_hover_text(t("sb.views.save.hint"))
                .clicked()
            && let Some(s) = &self.store
        {
            let mut spec = current();
            spec.name = self.name_input.trim().to_string();
            match s.save(&spec) {
                Ok(id) => {
                    self.selected_view = Some(id);
                    self.message = Some(format!("Zapisano widok „{}”.", spec.name));
                    self.name_input.clear();
                    refresh = true;
                }
                Err(e) => self.message = Some(format!("Nie zapisano widoku: {e}")),
            }
        }
        if let Some(id) = self.selected_view
            && let Some(v) = saved.iter().find(|v| v.id == id)
        {
            ui.separator();
            ui.label(format!(
                "Wybrany: {}",
                crate::app::clip_chars(&v.spec.name, 24)
            ));
            ui.add(egui::TextEdit::singleline(&mut self.rename_input).desired_width(f32::INFINITY));
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Zmień nazwę").clicked()
                    && let Some(s) = &self.store
                {
                    match s.rename(id, &self.rename_input) {
                        Ok(()) => {
                            self.message = Some("Zmieniono nazwę widoku.".into());
                            refresh = true;
                        }
                        Err(e) => self.message = Some(format!("Nie zmieniono nazwy: {e}")),
                    }
                }
                if ui
                    .small_button("Nadpisz bieżącym")
                    .on_hover_text("Zapisuje bieżące ustawienia pod nazwą wybranego widoku")
                    .clicked()
                    && let Some(s) = &self.store
                {
                    let mut spec = current();
                    spec.name = v.spec.name.clone();
                    match s.save(&spec) {
                        Ok(_) => {
                            self.message = Some("Zaktualizowano widok.".into());
                            refresh = true;
                        }
                        Err(e) => self.message = Some(format!("Nie zapisano widoku: {e}")),
                    }
                }
                if self.confirm_delete == Some(id) {
                    if ui.small_button("Potwierdź usunięcie widoku").clicked()
                        && let Some(s) = &self.store
                    {
                        match s.delete(id) {
                            Ok(_) => {
                                self.message = Some("Usunięto widok (nagrania nietknięte).".into());
                                self.selected_view = None;
                                refresh = true;
                            }
                            Err(e) => self.message = Some(format!("Nie usunięto widoku: {e}")),
                        }
                        self.confirm_delete = None;
                    }
                } else if ui
                    .small_button("Usuń widok")
                    .on_hover_text("Usuwa tylko zapisaną konfigurację; nagrania i ich dane zostają")
                    .clicked()
                {
                    self.confirm_delete = Some(id);
                }
            });
        }
        if self.missing > 0 {
            ui.colored_label(
                crate::theme::WARNING,
                format!(
                    "W zastosowanym widoku brakuje folderów: {} (usunięte z biblioteki).",
                    self.missing
                ),
            );
        }
        if let Some(m) = &self.message {
            ui.weak(m);
        }
        if refresh && let Some(s) = &self.store {
            self.saved = s.list().unwrap_or_default();
        }
        apply
    }

    /// Saves a smart collection (new, or the stored one `id` with a new name and rule). Returns the id of the stored view.
    ///
    /// # Errors
    /// Text for the user (name taken, store busy, …).
    pub fn save_smart(&mut self, id: Option<i64>, spec: &ViewSpec) -> Result<i64, String> {
        let Some(s) = &self.store else {
            return Err("Zapisane widoki są niedostępne (baza zajęta).".into());
        };
        if let Some(id) = id
            && let Some(old) = self.saved.iter().find(|v| v.id == id)
            && old.spec.name != spec.name
        {
            s.rename(id, &spec.name).map_err(|e| e.to_string())?;
        }
        let new_id = s.save(spec).map_err(|e| e.to_string())?;
        self.saved = s.list().unwrap_or_default();
        self.selected_view = Some(new_id);
        Ok(new_id)
    }

    /// Deletes a stored view or smart collection (only its configuration).
    pub fn delete_view(&mut self, id: i64) {
        if let Some(s) = &self.store {
            match s.delete(id) {
                Ok(_) => self.message = Some("Usunięto kolekcję (nagrania nietknięte).".into()),
                Err(e) => self.message = Some(format!("Nie usunięto: {e}")),
            }
            self.saved = s.list().unwrap_or_default();
        }
        if self.selected_view == Some(id) {
            self.selected_view = None;
        }
    }

    /// Records the unsaved current state as "last used" (debounced). `sig` changes whenever the query or the layout changed;
    /// `spec` is built only then.
    pub fn track_last(&mut self, sig: (u64, bool), spec: impl FnOnce() -> ViewSpec) {
        if self.last_sig != Some(sig) {
            self.last_sig = Some(sig);
            self.dirty = Some((spec(), Instant::now()));
        }
        if let Some((s, t)) = &self.dirty
            && t.elapsed() >= PERSIST_EVERY
        {
            if let Some(store) = &self.store {
                let _ = store.store_last(s);
            }
            self.dirty = None;
        }
    }

    /// Writes a pending last-used state now (the window is closing).
    pub fn flush(&mut self) {
        if let Some((s, _)) = self.dirty.take()
            && let Some(store) = &self.store
        {
            let _ = store.store_last(&s);
        }
    }

    /// Time until a pending write is due (so the window wakes up for it).
    pub fn persist_due(&self) -> Option<Duration> {
        self.dirty
            .as_ref()
            .map(|(_, t)| PERSIST_EVERY.saturating_sub(t.elapsed()))
    }
}
