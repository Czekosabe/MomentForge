//! MomentForge localization foundation (Task 037, LOC-1, ADR 0069; requirements REQ-LANG-01…06).
//!
//! One interface for the whole application, resources kept apart from the code, stable keys, English as the base and fallback language:
//!
//! * [`LANGUAGES`] - the registry of interface languages. Adding a language = one resource file in `locales/` and one entry here (tag, own name,
//!   plural rule, resource); no other logic of the application changes (the language setting, the automatic choice and the selector iterate the
//!   registry).
//! * [`detect`] - the automatic choice from the Windows user UI language (the FIRST entry of the user's preferred UI languages - ADR 0069 §2), kept
//!   apart from how the list is read (a [`detect::UiLanguageSource`]; the Windows reader lives in the application, tests inject lists).
//! * [`catalog`] - the resource format (`key = text`, `{param}`, plural variants `key[one]`…), its parser with every problem reported, the
//!   completeness check of a language against the English base (missing/extra keys, parameters, plural categories) and the runtime lookup with
//!   English fallback (an entry whose parameters or variants do not match English is never used at run time).
//! * [`Msg`] - a message as a key with arguments, rendered in the language current at the moment it is SHOWN: a state kept for minutes changes its
//!   language with the interface, without being rebuilt.
//! * [`settings`] - the persisted setting `Automatic / a fixed language` (`<settings>/language.txt`; missing or damaged -> Automatic).
//!
//! The current language is a property of the THREAD that renders (the UI thread sets it once per frame with [`set_current`]): tests running in
//! parallel never see each other's language. Nothing here reads the network or changes a setting of Windows.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod detect;
pub mod settings;

use std::cell::Cell;
use std::sync::LazyLock;

pub use catalog::PluralCategory;

/// One interface language of the registry.
#[derive(Debug)]
pub struct LanguageDef {
    /// The BCP 47 primary language subtag (lower case), also the value in the settings file.
    pub tag: &'static str,
    /// The name of the language in that language (shown in the selector, never translated).
    pub native_name: &'static str,
    /// The CLDR cardinal plural categories this language uses for integers (all must be present in a plural message; `other` always).
    pub categories: &'static [PluralCategory],
    /// The CLDR cardinal rule for a non-negative integer (operands n = i, v = 0).
    pub plural: fn(u64) -> PluralCategory,
    /// The decimal separator of numbers shown with decimals (`Arg::Fixed2`).
    pub decimal_separator: char,
    /// The resource text (UTF-8, embedded at build time: the application works offline and never misses a resource file at run time).
    pub source: &'static str,
}

/// English: CLDR `one: i = 1 and v = 0`, `other` otherwise.
fn plural_en(n: u64) -> PluralCategory {
    if n == 1 {
        PluralCategory::One
    } else {
        PluralCategory::Other
    }
}

/// Polish (CLDR plurals.xml, integers, v = 0): `one: i = 1`; `few: i % 10 = 2..4 and i % 100 != 12..14`; `many`: every other integer
/// (`i != 1 and i % 10 = 0..1`, `i % 10 = 5..9`, `i % 100 = 12..14`); `other` only for fractions (not used by this interface).
fn plural_pl(n: u64) -> PluralCategory {
    if n == 1 {
        return PluralCategory::One;
    }
    let (d10, d100) = (n % 10, n % 100);
    if (2..=4).contains(&d10) && !(12..=14).contains(&d100) {
        PluralCategory::Few
    } else {
        PluralCategory::Many
    }
}

/// The registry. Index 0 is the base and fallback language (English).
pub const LANGUAGES: &[LanguageDef] = &[
    LanguageDef {
        tag: "en",
        native_name: "English",
        categories: &[PluralCategory::One, PluralCategory::Other],
        plural: plural_en,
        decimal_separator: '.',
        source: include_str!("../locales/en.lang"),
    },
    LanguageDef {
        tag: "pl",
        native_name: "Polski",
        categories: &[
            PluralCategory::One,
            PluralCategory::Few,
            PluralCategory::Many,
            PluralCategory::Other,
        ],
        plural: plural_pl,
        decimal_separator: ',',
        source: include_str!("../locales/pl.lang"),
    },
];

/// An interface language: an index into [`LANGUAGES`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lang(u8);

impl Lang {
    /// The base and fallback language.
    pub const EN: Lang = Lang(0);
    pub const PL: Lang = Lang(1);

    pub fn def(self) -> &'static LanguageDef {
        &LANGUAGES[usize::from(self.0)]
    }
    pub fn tag(self) -> &'static str {
        self.def().tag
    }
    pub fn native_name(self) -> &'static str {
        self.def().native_name
    }
    /// Every registered language, in registry order.
    pub fn all() -> impl Iterator<Item = Lang> {
        (0..LANGUAGES.len()).filter_map(|i| u8::try_from(i).ok().map(Lang))
    }
    /// The registered language with this primary subtag (ASCII case-insensitive), if any.
    pub fn from_tag(tag: &str) -> Option<Lang> {
        Lang::all().find(|l| l.tag().eq_ignore_ascii_case(tag))
    }
    pub fn plural(self, n: u64) -> PluralCategory {
        (self.def().plural)(n)
    }
}

thread_local! {
    static CURRENT: Cell<Lang> = const { Cell::new(Lang::EN) };
}

/// Sets the language this thread renders in (the UI thread: once per frame, before anything is drawn).
pub fn set_current(lang: Lang) {
    CURRENT.with(|c| c.set(lang));
}

/// The language this thread renders in (English until [`set_current`] is called on this thread).
pub fn current() -> Lang {
    CURRENT.with(Cell::get)
}

static TRANSLATIONS: LazyLock<catalog::Translations> = LazyLock::new(catalog::Translations::load);

/// The loaded translations (parsed once from the embedded resources).
pub fn translations() -> &'static catalog::Translations {
    &TRANSLATIONS
}

/// An argument of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// Shown as it is, never translated: titles, names of applications, files and devices, codes, diagnostic identifiers.
    Text(String),
    /// A number (also selects the plural variant when the parameter is `n`).
    Int(i64),
    /// A number with two decimals, given in hundredths; its decimal separator is the one of the language it is RENDERED in.
    Fixed2(i64),
    /// Another message, rendered in the same language.
    Msg(Box<Msg>),
}

/// A message: a stable key and its arguments. Rendered when shown, in the language current then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Msg {
    pub key: &'static str,
    pub args: Vec<(&'static str, Arg)>,
}

impl Msg {
    pub fn new(key: &'static str) -> Msg {
        Msg {
            key,
            args: Vec::new(),
        }
    }
    /// A verbatim argument (never translated).
    #[must_use]
    pub fn text(mut self, name: &'static str, value: impl Into<String>) -> Msg {
        self.args.push((name, Arg::Text(value.into())));
        self
    }
    /// A number argument.
    #[must_use]
    pub fn num(mut self, name: &'static str, value: i64) -> Msg {
        self.args.push((name, Arg::Int(value)));
        self
    }
    /// A number with two decimals (`hundredths` = value x 100), formatted when the message is rendered.
    #[must_use]
    pub fn fixed2(mut self, name: &'static str, hundredths: i64) -> Msg {
        self.args.push((name, Arg::Fixed2(hundredths)));
        self
    }
    /// A nested message argument.
    #[must_use]
    pub fn sub(mut self, name: &'static str, value: Msg) -> Msg {
        self.args.push((name, Arg::Msg(Box::new(value))));
        self
    }
    /// The text in `lang` (English fallback per key; never empty).
    pub fn render_in(&self, lang: Lang) -> String {
        translations().render(lang, self.key, &self.args)
    }
    /// The text in the current language of this thread.
    pub fn render(&self) -> String {
        self.render_in(current())
    }
}

impl std::fmt::Display for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.render())
    }
}

/// The text of a key without arguments, in the current language.
pub fn t(key: &'static str) -> String {
    Msg::new(key).render()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_rules_follow_cldr_for_integers() {
        use PluralCategory::{Few, Many, One, Other};
        for (n, want) in [
            (0, Other),
            (1, One),
            (2, Other),
            (5, Other),
            (21, Other),
            (101, Other),
        ] {
            assert_eq!(Lang::EN.plural(n), want, "en {n}");
        }
        // pl: the CLDR examples of plurals.xml - few 2~4, 22~24, 32~34, 42~44, 52~54, 62, 102, 1002; many 0, 5~19, 100, 1000, …
        for n in [2, 3, 4, 22, 23, 24, 32, 34, 42, 44, 52, 54, 62, 102, 1002] {
            assert_eq!(Lang::PL.plural(n), Few, "pl {n}");
        }
        for n in [
            0, 5, 6, 9, 10, 11, 12, 13, 14, 15, 19, 20, 21, 25, 100, 101, 111, 112, 1000, 10_000,
        ] {
            assert_eq!(Lang::PL.plural(n), Many, "pl {n}");
        }
        assert_eq!(Lang::PL.plural(1), One);
    }

    #[test]
    fn the_registry_starts_with_english_and_finds_tags_case_insensitively() {
        assert_eq!(LANGUAGES[0].tag, "en");
        assert_eq!(Lang::from_tag("PL"), Some(Lang::PL));
        assert_eq!(Lang::from_tag("En"), Some(Lang::EN));
        assert_eq!(Lang::from_tag("de"), None);
        assert_eq!(Lang::all().count(), LANGUAGES.len());
        for l in Lang::all() {
            assert!(l.def().categories.contains(&PluralCategory::Other));
        }
    }

    /// The release check of the shipped resources (ADR 0069 §5): no syntax problem, no duplicate, every key of English translated by every other
    /// language with the same parameters and every plural category of that language. (The run time would fall back to English for a gap; this
    /// test makes a gap a failure before publication.)
    #[test]
    fn the_shipped_resources_are_complete_and_consistent() {
        let tr = translations();
        for (i, issues) in tr.issues.iter().enumerate() {
            assert!(issues.is_empty(), "{}.lang: {issues:?}", LANGUAGES[i].tag);
        }
        for (i, gaps) in tr.gaps.iter().enumerate() {
            assert!(
                gaps.is_empty(),
                "{}.lang differs from en.lang: {gaps:?}",
                LANGUAGES[i].tag
            );
        }
        assert!(tr.base().entries.len() > 100, "the base catalog is loaded");
        for l in Lang::all() {
            for k in tr.base().entries.keys() {
                assert!(tr.has_own(l, k), "{k} is missing in {}", l.tag());
            }
        }
    }

    #[test]
    fn polish_characters_plurals_and_longer_texts_render_from_the_shipped_resources() {
        let m = |n: i64| Msg::new("rec.windows.count").num("n", n);
        assert_eq!(m(1).render_in(Lang::PL), "1 okno na liście:");
        assert_eq!(m(3).render_in(Lang::PL), "3 okna na liście:");
        assert_eq!(m(5).render_in(Lang::PL), "5 okien na liście:");
        assert_eq!(m(22).render_in(Lang::PL), "22 okna na liście:");
        assert_eq!(m(1).render_in(Lang::EN), "1 window on the list:");
        assert_eq!(m(2).render_in(Lang::EN), "2 windows on the list:");
        let pl = t_in(Lang::PL, "rec.status.idle");
        assert!(pl.contains("Gotowe"));
        assert_eq!(t_in(Lang::PL, "nav.sort.resolution"), "Rozdzielczość");
        // a parameter with Polish characters and a long title is passed through unchanged
        let title = "Zażółć gęślą jaźń — bardzo długi tytuł okna testowego ".repeat(4);
        let r = Msg::new("rec.target.window")
            .text("title", title.clone())
            .text("app", "mf-test.exe")
            .render_in(Lang::EN);
        assert!(r.starts_with(&title) && r.ends_with("mf-test.exe"));
        // texts of different lengths in the two languages, never empty
        for k in tr_keys() {
            for l in Lang::all() {
                let s = Msg::new(k).render_in(l);
                assert!(!s.trim().is_empty() && s != k, "{k} in {}", l.tag());
            }
        }
    }

    fn t_in(l: Lang, key: &'static str) -> String {
        Msg::new(key).render_in(l)
    }

    fn tr_keys() -> Vec<&'static str> {
        translations()
            .base()
            .entries
            .keys()
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn the_current_language_belongs_to_the_thread() {
        set_current(Lang::PL);
        assert_eq!(current(), Lang::PL);
        let other = std::thread::spawn(current).join().expect("thread");
        assert_eq!(other, Lang::EN, "another thread starts in English");
        set_current(Lang::EN);
    }
}
