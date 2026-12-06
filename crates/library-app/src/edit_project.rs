//! Autosave glue and recovery of unfinished edits in the library window (Task 017-U, REQ-EDT-06).
//!
//! * [`SessionProject`] lives in an open editor session: it offers the edit description to the [`Autosave`] writer when something changed, and holds a
//!   stored edit of the same source until the user decides about it (resume or discard) - while it is held NOTHING is autosaved, so a stored edit can
//!   never be overwritten by accident;
//! * [`Recovery`] is the list of stored edits found at start: each with the state of its source (available, changed, missing, unreachable, unknown),
//!   and the three choices "Wznów" (resume), "Odłóż" (postpone until the next start), "Odrzuć" (discard, after a second click).
//!
//! Rules: a stored edit is never applied to a source that changed (`Project::check_source`); it is never deleted because a drive is unreachable, and a
//! successful export does not discard it; resuming is one undoable step; a discard goes through the writer, which refuses older writes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use edit_core::edl::{Document, Editor};
use edit_core::project::{Project, RestoreError, Restored, ViewState};
use eframe::egui::{self, Color32};
use library::projects::{
    ClipLookup, FileFacts, ProjectInfo, ProjectStore, SourceState, judge_source,
};

use crate::autosave::Autosave;
use crate::editor_ui::ClipRef;

const WARN: Color32 = Color32::from_rgb(230, 170, 60);
const NOTE: Color32 = Color32::from_rgb(140, 190, 235);

/// What the user chose about a held edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeldChoice {
    /// Apply it.
    Resume,
    /// Throw it away.
    Discard,
}

/// A stored edit found when the editor opened its source.
#[derive(Debug, Clone)]
pub enum Held {
    /// Nothing stored (or already decided).
    None,
    /// A usable stored edit waits for a decision.
    Waiting(Box<Project>),
    /// Something is stored but cannot be applied; the text says why. Only discarding is offered.
    Unusable(String),
}

/// Autosave state of one open session.
pub struct SessionProject {
    autosave: Option<Arc<Autosave>>,
    held: Held,
    last: Option<(Document, ViewState)>,
    /// Something of this session is stored (so that emptying the edit on purpose discards it instead of leaving old ranges behind).
    active: bool,
    /// Cursor to restore once the player has the clip open.
    pub pending_cursor: Option<edit_core::time::Time>,
    /// Text shown after a resume (what was restored, what was not).
    pub resumed_note: Option<String>,
    confirm_discard: bool,
}

impl SessionProject {
    /// Looks for a stored edit of `doc`'s source. With no database the session simply does not autosave.
    #[must_use]
    pub fn open(autosave: Option<Arc<Autosave>>, db: Option<&Path>, doc: &Document) -> Self {
        let held = match db.and_then(|d| ProjectStore::open(d).ok()) {
            Some(store) => match store.load(&doc.source().identity) {
                Ok(Some(stored)) => match Project::decode(&stored.payload) {
                    Ok(p) => match p.check_source(doc) {
                        Ok(()) => Held::Waiting(Box::new(p)),
                        Err(RestoreError::SourceChanged(what)) => Held::Unusable(format!(
                            "Zachowana edycja dotyczy innej wersji pliku ({what}); zakresów nie zastosowano."
                        )),
                        Err(e) => Held::Unusable(e.to_string()),
                    },
                    Err(e) => Held::Unusable(format!(
                        "Zachowana edycja jest nieczytelna ({e}); nie zastosowano jej."
                    )),
                },
                Ok(None) => Held::None,
                Err(e) => Held::Unusable(format!("Nie można odczytać zachowanej edycji: {e}")),
            },
            None => Held::None,
        };
        Self {
            autosave,
            held,
            last: None,
            active: false,
            pending_cursor: None,
            resumed_note: None,
            confirm_discard: false,
        }
    }

    /// One line about the writer for the editor header.
    #[must_use]
    pub fn status_text(&self) -> Option<String> {
        let a = self.autosave.as_ref()?;
        let s = a.stats();
        Some(if self.is_held() {
            "autosave wstrzymany (czeka decyzja o zachowanej edycji)".to_string()
        } else if s.errors > 0 {
            format!("autosave: zapisów {}, błędów {}", s.writes, s.errors)
        } else {
            format!("autosave: zapisów {}", s.writes)
        })
    }

    /// True while a stored edit waits for a decision (autosave is paused meanwhile).
    #[must_use]
    pub fn is_held(&self) -> bool {
        !matches!(self.held, Held::None)
    }

    /// Applies the held edit to `ed` as ONE undoable step. Returns the view state to restore, or the reason it was not applied.
    ///
    /// # Errors
    /// The text to show when nothing was applied.
    pub fn resume(&mut self, ed: &mut Editor) -> Result<(Restored, ViewState), String> {
        let Held::Waiting(p) = std::mem::replace(&mut self.held, Held::None) else {
            return Err("brak zachowanej edycji do wznowienia".into());
        };
        let mut work = ed.doc().clone();
        let restored = match p.restore_into(&mut work) {
            Ok(r) => r,
            Err(e) => return Err(format!("zachowanej edycji nie zastosowano: {e}")),
        };
        // one undoable step, nothing changed when the restore was refused above
        ed.apply(|d| {
            *d = work.clone();
            Ok::<(), edit_core::edl::EditError>(())
        })
        .map_err(|e| format!("zachowanej edycji nie zastosowano: {e}"))?;
        self.pending_cursor = Some(p.view.cursor);
        self.active = true;
        self.last = None;
        Ok((restored, p.view))
    }

    /// Discards the stored edit of this source (through the writer: older writes are refused).
    pub fn discard(&mut self, clip: &ClipRef) {
        self.held = Held::None;
        self.confirm_discard = false;
        self.active = false;
        self.last = None;
        if let Some(a) = &self.autosave {
            a.discard(&clip.identity, &clip.path);
        }
    }

    /// Offers the edit to the writer when the document or the (quantized) view changed. Cheap when nothing changed.
    pub fn tick(&mut self, doc: &Document, view: ViewState, clip: &ClipRef, size: u64) {
        let Some(a) = &self.autosave else { return };
        if self.is_held() {
            return;
        }
        if self
            .last
            .as_ref()
            .is_some_and(|(d, v)| d == doc && *v == view)
        {
            return;
        }
        let project = Project::capture(doc, view);
        if project.has_content() {
            a.offer(
                &clip.identity,
                &clip.path,
                size,
                project.encode(),
                u32::try_from(project.ranges.len()).unwrap_or(u32::MAX),
            );
            self.active = true;
        } else if self.active {
            // the user emptied the edit on purpose: the old ranges must not come back
            a.discard(&clip.identity, &clip.path);
            self.active = false;
        }
        self.last = Some((doc.clone(), view));
    }

    /// Banner for a held edit. Returns the user's choice, if any.
    pub fn banner(&mut self, ui: &mut egui::Ui) -> Option<HeldChoice> {
        let mut choice = None;
        // copy what the drawing needs, so that the buttons may change `self` (the confirmation flag)
        let (waiting, unusable) = match &self.held {
            Held::None => (None, None),
            Held::Waiting(p) => (Some(p.ranges.len()), None),
            Held::Unusable(why) => (None, Some(why.clone())),
        };
        if let Some(n) = waiting {
            ui.group(|ui| {
                ui.colored_label(
                    WARN,
                    format!("Znaleziono niezakończoną edycję tego pliku: {n} zakres(ów). Autosave jest wstrzymany do czasu decyzji."),
                );
                ui.horizontal(|ui| {
                    if ui.button("Wznów edycję").clicked() {
                        choice = Some(HeldChoice::Resume);
                    }
                    choice = self.discard_buttons(ui).or(choice);
                });
            });
        } else if let Some(why) = unusable {
            ui.group(|ui| {
                ui.colored_label(
                    WARN,
                    format!("{why} Autosave jest wstrzymany do czasu decyzji."),
                );
                ui.horizontal(|ui| {
                    choice = self.discard_buttons(ui);
                });
            });
        } else if let Some(n) = &self.resumed_note {
            ui.colored_label(NOTE, n);
        }
        choice
    }

    fn discard_buttons(&mut self, ui: &mut egui::Ui) -> Option<HeldChoice> {
        if self.confirm_discard {
            let mut out = None;
            ui.colored_label(WARN, "Na pewno odrzucić zachowaną edycję?");
            if ui.button("Tak, odrzuć").clicked() {
                out = Some(HeldChoice::Discard);
            }
            if ui.button("Nie").clicked() {
                self.confirm_discard = false;
            }
            out
        } else {
            if ui.button("Odrzuć zachowaną edycję").clicked() {
                self.confirm_discard = true;
            }
            None
        }
    }
}

/// One stored edit in the recovery list.
#[derive(Debug, Clone)]
pub struct RecoveryEntry {
    /// What is stored.
    pub info: ProjectInfo,
    /// State of its source.
    pub state: SourceState,
    /// The library clip to open for a resume (when the source is available).
    pub clip: Option<ClipLookup>,
}

/// What the recovery list asks the window to do.
#[derive(Debug, Clone)]
pub enum RecoveryAction {
    /// Open this clip in the editor; the stored edit is then offered by the editor's own banner / applied.
    Resume(ClipRef),
}

/// The list of stored edits found at start (and after "Odśwież").
#[derive(Debug, Default)]
pub struct Recovery {
    entries: Vec<RecoveryEntry>,
    postponed: HashSet<String>,
    confirm: Option<String>,
    /// Identity to apply as soon as its editor session is open (set by "Wznów").
    pub auto_resume: Option<String>,
}

fn facts(path: &str) -> FileFacts {
    match std::fs::metadata(path) {
        Ok(m) if m.is_file() => FileFacts::Present(m.len()),
        Ok(_) => FileFacts::Missing,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // the file is gone only when its folder is reachable; otherwise the drive or folder is the problem
            let parent_ok = Path::new(path)
                .parent()
                .is_some_and(|p| std::fs::metadata(p).is_ok());
            if parent_ok {
                FileFacts::Missing
            } else {
                FileFacts::Unreachable
            }
        }
        Err(_) => FileFacts::Unreachable,
    }
}

impl Recovery {
    /// Reads the stored edits and judges their sources. Nothing is deleted or changed.
    pub fn refresh(&mut self, db: &Path) {
        self.entries.clear();
        let Ok(store) = ProjectStore::open(db) else {
            return;
        };
        let Ok(list) = store.list() else { return };
        for info in list {
            let by_id = store.clip_by_identity(&info.identity).ok().flatten();
            let at_path = store.clip_at_path(&info.last_path).ok().flatten();
            let file = facts(
                by_id
                    .as_ref()
                    .map_or(info.last_path.as_str(), |c| c.path.as_str()),
            );
            let state = judge_source(&info, by_id.as_ref(), at_path.as_ref(), file);
            self.entries.push(RecoveryEntry {
                info,
                state,
                clip: by_id,
            });
        }
    }

    /// Entries shown (postponed ones are hidden until the next start).
    #[must_use]
    pub fn visible(&self) -> Vec<&RecoveryEntry> {
        self.entries
            .iter()
            .filter(|e| !self.postponed.contains(&e.info.identity))
            .collect()
    }

    /// Removes an entry from the list (after a discard).
    pub fn forget(&mut self, identity: &str) {
        self.entries.retain(|e| e.info.identity != identity);
        self.postponed.remove(identity);
    }

    /// Draws the list. Returns an action for the window.
    pub fn ui(&mut self, ui: &mut egui::Ui, autosave: Option<&Autosave>) -> Option<RecoveryAction> {
        let shown: Vec<RecoveryEntry> = self.visible().into_iter().cloned().collect();
        if shown.is_empty() {
            return None;
        }
        let mut action = None;
        let mut postpone: Option<String> = None;
        let mut discard: Option<(String, PathBuf)> = None;
        ui.group(|ui| {
            ui.colored_label(WARN, format!("Niezakończone edycje: {}", shown.len()));
            for e in shown.iter().take(8) {
                ui.horizontal_wrapped(|ui| {
                    let name = Path::new(&e.info.last_path).file_name().map_or_else(
                        || e.info.last_path.clone(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    ui.label(format!(
                        "„{}” — {} zakres(ów), zapisano {}",
                        name,
                        e.info.range_count,
                        ago(e.info.updated_ms)
                    ));
                    ui.colored_label(NOTE, state_text(&e.state));
                    let can = matches!(e.state, SourceState::Available) && e.clip.is_some();
                    if ui.add_enabled(can, egui::Button::new("Wznów")).clicked()
                        && let Some(c) = &e.clip
                    {
                        action = Some((
                            e.info.identity.clone(),
                            ClipRef {
                                path: PathBuf::from(&c.path),
                                name: c.name.clone(),
                                identity: e.info.identity.clone(),
                                codec: c.codec.clone(),
                            },
                        ));
                    }
                    if ui
                        .button("Odłóż")
                        .on_hover_text(
                            "Ukryj do następnego uruchomienia; edycja zostaje zachowana.",
                        )
                        .clicked()
                    {
                        postpone = Some(e.info.identity.clone());
                    }
                    if self.confirm.as_deref() == Some(e.info.identity.as_str()) {
                        if ui.button("Tak, odrzuć").clicked() {
                            discard =
                                Some((e.info.identity.clone(), PathBuf::from(&e.info.last_path)));
                        }
                        if ui.button("Nie").clicked() {
                            self.confirm = None;
                        }
                    } else if ui
                        .button("Odrzuć")
                        .on_hover_text("Usuwa zachowany opis edycji (nie nagranie).")
                        .clicked()
                    {
                        self.confirm = Some(e.info.identity.clone());
                    }
                });
            }
        });
        if let Some(id) = postpone {
            self.postponed.insert(id);
        }
        if let Some((id, path)) = discard {
            if let Some(a) = autosave {
                a.discard(&id, &path);
            }
            self.confirm = None;
            self.forget(&id);
        }
        action.map(|(id, clip)| {
            self.auto_resume = Some(id);
            RecoveryAction::Resume(clip)
        })
    }
}

fn state_text(s: &SourceState) -> String {
    match s {
        SourceState::Available => "źródło dostępne".into(),
        SourceState::Changed(why) => format!("źródło zmienione ({why}) — zakresów nie zastosowano"),
        SourceState::Missing => {
            "plik nie został znaleziony (przeniesiony lub usunięty) — edycja zachowana".into()
        }
        SourceState::Unavailable => "folder lub dysk niedostępny — edycja zachowana".into(),
        SourceState::UnknownToLibrary => {
            "biblioteka nie zna tego pliku — odśwież bibliotekę".into()
        }
    }
}

fn ago(ms: i64) -> String {
    let s = (library::paths::now_ms() - ms).max(0) / 1000;
    match s {
        0..=59 => "przed chwilą".into(),
        60..=3599 => format!("{} min temu", s / 60),
        3600..=86_399 => format!("{} h temu", s / 3600),
        _ => format!("{} dn. temu", s / 86_400),
    }
}
