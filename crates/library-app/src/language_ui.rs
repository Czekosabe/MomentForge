//! "Język / Language" (Task 037, LOC-1, ADR 0069): the interface language of `mf-library` - the setting, the automatic choice and the window that
//! changes it.
//!
//! * At start the setting is read from `<settings>/language.txt` (missing or damaged -> Automatic) and the Windows user UI language is read once
//!   through the given [`UiLanguageSource`]. Choosing "Automatic" again reads the system language again.
//! * A change applies at the next frame: the application sets the rendering language of its UI thread from [`Language::lang`] at the start of every
//!   frame and every shown text is rendered then (states keep message keys, not sentences). Nothing else changes: no restart, no new choice of
//!   the source, no interruption of a recording, no re-registration of hotkeys, no change of their combinations or validation (the keyboard layout
//!   is a separate matter - L-258).
//! * The choice is saved atomically; a file that could not be read is replaced only by an explicit choice of the user.
//! * The optional event log gets `language` events (setting, effective language, basis of the automatic choice, the UI language tag); the
//!   accessibility ids `mf.lang.*` and `mf.nav.language` do not depend on the language.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use eframe::egui;
use localization::detect::{self, Basis, SystemChoice, UiLanguageSource};
use localization::settings::{self, LanguageSetting, LoadStatus};
use localization::{Lang, Msg, t};

/// Sets the accessibility id of a widget (UI Automation `AutomationId`).
fn a11y_id(ui: &egui::Ui, r: &egui::Response, id: &str) {
    ui.ctx()
        .accesskit_node_builder(r.id, |n| n.set_author_id(id.to_string()));
}

/// The interface language state and its window.
pub struct Language {
    path: PathBuf,
    setting: LanguageSetting,
    load: LoadStatus,
    system: SystemChoice,
    source: Box<dyn UiLanguageSource>,
    save_error: Option<String>,
    open: bool,
    log: Vec<(String, String)>,
    /// Applied changes (tests and the event log).
    pub changes: u32,
}

impl std::fmt::Debug for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Language")
            .field("setting", &self.setting)
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// A language tag safe for a JSON string (letters, digits and `-` only, at most 85 characters).
fn safe_tag(tag: Option<&str>) -> String {
    match tag {
        Some(t)
            if !t.is_empty()
                && t.len() <= 85
                && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') =>
        {
            t.to_string()
        }
        Some(_) => "unprintable".into(),
        None => "none".into(),
    }
}

impl Language {
    /// Reads the setting and the system language (once).
    pub fn new(settings_dir: &Path, source: Box<dyn UiLanguageSource>) -> Self {
        let path = settings_dir.join(settings::FILE_NAME);
        let (setting, load) = settings::load(&path);
        let system = detect::detect(source.as_ref());
        let mut l = Language {
            path,
            setting,
            load,
            system,
            source,
            save_error: None,
            open: false,
            log: Vec::new(),
            changes: 0,
        };
        l.push_event("start");
        l
    }

    /// The interface language now: a fixed choice wins, Automatic follows the system.
    pub fn lang(&self) -> Lang {
        self.setting.resolve(self.system.lang)
    }

    #[cfg(test)]
    pub fn setting(&self) -> LanguageSetting {
        self.setting
    }

    #[cfg(test)]
    pub fn load_status(&self) -> &LoadStatus {
        &self.load
    }

    fn push_event(&mut self, origin: &str) {
        let fields = format!(
            "\"origin\":\"{origin}\",\"setting\":\"{}\",\"lang\":\"{}\",\"basis\":\"{}\",\"system\":\"{}\",\"file\":\"{}\"",
            self.setting.key(),
            self.lang().tag(),
            self.system.basis.key(),
            safe_tag(self.system.ui_language.as_deref()),
            self.load.key()
        );
        if self.log.len() < 64 {
            self.log.push(("language".into(), fields));
        }
    }

    /// Event-log lines for the application's event log.
    pub fn take_log(&mut self) -> Vec<(String, String)> {
        std::mem::take(&mut self.log)
    }

    /// The user's choice: applied at once, saved, logged. Automatic reads the system language again.
    pub fn choose(&mut self, s: LanguageSetting) {
        if s == LanguageSetting::Auto {
            self.system = detect::detect(self.source.as_ref());
        }
        if s == self.setting && s != LanguageSetting::Auto {
            return;
        }
        self.setting = s;
        self.changes += 1;
        match settings::save(&self.path, s) {
            Ok(()) => {
                self.save_error = None;
                self.load = LoadStatus::Loaded;
            }
            Err(e) => self.save_error = Some(e.kind().to_string()),
        }
        self.push_event("user");
    }

    pub fn toggle(&mut self) {
        self.open = !self.open;
    }

    /// What the current choice is based on (shown, id `mf.lang.current`).
    pub fn current_text(&self) -> Msg {
        let lang = self.lang().native_name();
        let tag = self.system.ui_language.clone().unwrap_or_default();
        match self.setting {
            LanguageSetting::Fixed(_) => match &self.system.ui_language {
                Some(sys) => Msg::new("lang.current.fixed")
                    .text("language", lang)
                    .text("tag", sys.clone()),
                None => Msg::new("lang.current.fixed-unknown").text("language", lang),
            },
            LanguageSetting::Auto => match &self.system.basis {
                Basis::Matched => Msg::new("lang.current.auto-matched")
                    .text("language", lang)
                    .text("tag", tag),
                Basis::Unsupported => Msg::new("lang.current.auto-unsupported")
                    .text("language", lang)
                    .text("tag", tag),
                Basis::Invalid => Msg::new("lang.current.auto-invalid")
                    .text("language", lang)
                    .text("tag", tag),
                Basis::Empty => Msg::new("lang.current.auto-empty").text("language", lang),
                Basis::Failed(code) => Msg::new("lang.current.auto-failed")
                    .text("language", lang)
                    .text("code", code.clone()),
            },
        }
    }

    fn load_text(&self) -> Option<Msg> {
        match &self.load {
            LoadStatus::Missing | LoadStatus::Loaded => None,
            LoadStatus::Damaged(d) => Some(Msg::new("lang.load.damaged").text("detail", d.clone())),
            LoadStatus::Unsupported(v) => {
                Some(Msg::new("lang.load.unsupported").num("version", i64::from(*v)))
            }
            LoadStatus::Unreadable(d) => {
                Some(Msg::new("lang.load.unreadable").text("detail", d.clone()))
            }
        }
    }

    /// Draws the window (when open); a choice is applied here.
    pub fn show(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut open = true;
        let mut chosen: Option<LanguageSetting> = None;
        egui::Window::new(t("lang.title"))
            .id(egui::Id::unique("mf.lang.window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .constrain_to(crate::start_ui::below_nav(ctx))
            .max_height(crate::start_ui::below_nav(ctx).height() - 44.0)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.label(t("lang.choose"));
                ui.horizontal_wrapped(|ui| {
                    let r = ui.add(egui::Button::selectable(
                        self.setting == LanguageSetting::Auto,
                        t("lang.option.auto"),
                    ));
                    a11y_id(ui, &r, "mf.lang.option.auto");
                    if r.clicked() {
                        chosen = Some(LanguageSetting::Auto);
                    }
                    for l in Lang::all() {
                        // the name of every language in that language (never translated)
                        let r = ui.add(egui::Button::selectable(
                            self.setting == LanguageSetting::Fixed(l),
                            l.native_name(),
                        ));
                        a11y_id(ui, &r, &format!("mf.lang.option.{}", l.tag()));
                        if r.clicked() {
                            chosen = Some(LanguageSetting::Fixed(l));
                        }
                    }
                });
                let r = ui.label(egui::RichText::new(self.current_text().render()).strong());
                a11y_id(ui, &r, "mf.lang.current");
                ui.small(t("lang.note"));
                if let Some(m) = self.load_text() {
                    ui.colored_label(egui::Color32::from_rgb(240, 170, 60), m.render());
                }
                if let Some(e) = &self.save_error {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        Msg::new("lang.save-error")
                            .text("detail", e.clone())
                            .render(),
                    );
                }
            });
        if let Some(s) = chosen {
            self.choose(s);
        }
        if !open {
            self.toggle();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use localization::detect::FixedUiLanguages;

    fn dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("mf-language-ui-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).expect("dir");
        d
    }
    fn sys(list: &str) -> Box<dyn UiLanguageSource> {
        Box::new(FixedUiLanguages::from_option(list))
    }

    #[test]
    fn automatic_follows_the_injected_system_language_and_a_manual_choice_wins_and_persists() {
        let d = dir("persist");
        // English system, nothing saved: Automatic -> English
        let mut l = Language::new(&d, sys("en-GB;pl-PL"));
        assert_eq!((l.setting(), l.lang()), (LanguageSetting::Auto, Lang::EN));
        // Polish forced on an English system, saved
        l.choose(LanguageSetting::Fixed(Lang::PL));
        assert_eq!(l.lang(), Lang::PL);
        // a restart (a new state from the same folder) restores it - also when the system is Polish and English is forced
        let mut l2 = Language::new(&d, sys("en-US"));
        assert_eq!(
            (l2.setting(), l2.lang()),
            (LanguageSetting::Fixed(Lang::PL), Lang::PL)
        );
        let mut p = Language::new(&d, sys("pl-PL"));
        p.choose(LanguageSetting::Fixed(Lang::EN));
        assert_eq!(p.lang(), Lang::EN);
        assert_eq!(
            Language::new(&d, sys("pl-PL")).lang(),
            Lang::EN,
            "English forced on a Polish system survives a restart"
        );
        // back to Automatic: the system language counts again (and is read again)
        p.choose(LanguageSetting::Auto);
        assert_eq!((p.setting(), p.lang()), (LanguageSetting::Auto, Lang::PL));
        assert_eq!(
            Language::new(&d, sys("pl-PL")).setting(),
            LanguageSetting::Auto
        );
        l2.choose(LanguageSetting::Auto);
        assert_eq!(l2.lang(), Lang::EN);
        let events: Vec<String> = p.take_log().into_iter().map(|(_, f)| f).collect();
        assert!(events.iter().any(|f| f.contains("\"origin\":\"user\"")
            && f.contains("\"setting\":\"auto\"")
            && f.contains("\"system\":\"pl-PL\"")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_damaged_or_missing_file_starts_in_automatic_and_is_replaced_only_by_a_choice() {
        let d = dir("damaged");
        let f = d.join(settings::FILE_NAME);
        std::fs::write(&f, "format=1\nlanguage=klingon\n").expect("w");
        let mut l = Language::new(&d, sys("pl-PL"));
        assert_eq!((l.setting(), l.lang()), (LanguageSetting::Auto, Lang::PL));
        assert_eq!(l.load_status().key(), "damaged");
        assert!(l.load_text().is_some());
        assert_eq!(
            std::fs::read_to_string(&f).expect("r"),
            "format=1\nlanguage=klingon\n",
            "not replaced at start"
        );
        l.choose(LanguageSetting::Fixed(Lang::EN));
        assert_eq!(settings::load(&f).0, LanguageSetting::Fixed(Lang::EN));
        // failure of the system reading: English
        let e = Language::new(&dir("err"), sys("error:5"));
        assert_eq!(e.lang(), Lang::EN);
        assert_eq!(e.current_text().key, "lang.current.auto-failed");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The contents of the string literals of a Rust source (escapes kept as written; the character literal '"' is skipped).
    fn string_literals(src: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut it = src.chars().peekable();
        let mut prev = ' ';
        while let Some(c) = it.next() {
            if c == '\'' && it.peek() == Some(&'"') {
                it.next();
                prev = '"';
                continue;
            }
            if c == '"' && prev != '\'' {
                let mut lit = String::new();
                while let Some(x) = it.next() {
                    match x {
                        '\\' => {
                            lit.push('\\');
                            if let Some(y) = it.next() {
                                lit.push(y);
                            }
                        }
                        '"' => break,
                        x => lit.push(x),
                    }
                }
                out.push(lit);
                prev = '"';
                continue;
            }
            prev = c;
        }
        out
    }

    /// Every message key written in the sources of this application exists in the English base (the base must never miss a key: a missing
    /// key would show "…"); the other languages are checked against the base by the release check of the `localization` crate.
    #[test]
    fn every_key_used_by_the_application_exists_in_the_english_base() {
        const PREFIXES: &[&str] = &[
            "app.", "common.", "nav.", "lang.", "rec.", "mon.", "avail.", "hk.", "ed.",
        ];
        let base = &localization::translations().base().entries;
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut used = 0;
        let mut missing = Vec::new();
        // every source file of the crate, sub-folders (src/bin) included
        let mut files = Vec::new();
        let mut dirs = vec![dir];
        while let Some(d) = dirs.pop() {
            for entry in std::fs::read_dir(&d).expect("src") {
                let p = entry.expect("entry").path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().and_then(|e| e.to_str()) == Some("rs") {
                    files.push(p);
                }
            }
        }
        assert!(
            files.len() > 20,
            "the scan finds the sources ({})",
            files.len()
        );
        for p in files {
            let text = std::fs::read_to_string(&p).expect("source");
            for lit in string_literals(&text) {
                if PREFIXES.iter().any(|pre| lit.starts_with(pre))
                    && lit.len() < 64
                    && !lit.ends_with('.')
                    && lit.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-'
                    })
                {
                    used += 1;
                    if !base.contains_key(lit.as_str()) {
                        missing.push(format!(
                            "{}: {lit}",
                            p.file_name().and_then(|f| f.to_str()).unwrap_or("?")
                        ));
                    }
                }
            }
        }
        assert!(used > 150, "the scan finds the keys ({used})");
        assert!(missing.is_empty(), "keys missing in en.lang: {missing:?}");
    }

    #[test]
    fn the_window_shows_the_choice_and_its_basis_in_the_interface_language() {
        let d = dir("texts");
        let l = Language::new(&d, sys("pl-PL"));
        let m = l.current_text();
        localization::set_current(Lang::PL);
        let pl = m.render();
        localization::set_current(Lang::EN);
        let en = m.render();
        assert!(
            pl.contains("Polski") && pl.contains("pl-PL") && pl != en,
            "{pl} / {en}"
        );
        assert_eq!(safe_tag(Some("pl-PL")), "pl-PL");
        assert_eq!(safe_tag(Some("a\"b")), "unprintable");
        let _ = std::fs::remove_dir_all(&d);
    }
}
