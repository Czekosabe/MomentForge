//! The automatic choice of the interface language from the Windows user UI language (ADR 0069 §2; REQ-LANG-02).
//!
//! Contract: Polish user UI language (any variant: `pl`, `pl-PL`) -> Polish; any English variant (`en`, `en-US`, `en-GB`, `en-CA`, …) -> English; any
//! other language -> English; no language, an invalid identifier or a failure of the reading -> English. Generally: a registered language of
//! [`crate::LANGUAGES`] is used, anything else gives the base language.
//!
//! The basis is ONLY the user UI language: the FIRST entry of the user's preferred UI languages list (`GetUserPreferredUILanguages`,
//! `MUI_LANGUAGE_NAME`; Microsoft: "the user UI language is the first language in the user preferred UI languages list"). Later entries are
//! fallbacks of the resource loader and never choose the interface (Polish at position 2 does not make the interface Polish). Region, time zone,
//! location, keyboard layout and date/number formats are never read. How the list is read is behind [`UiLanguageSource`]: the application gives
//! the Windows reader, tests give fixed lists or failures (nothing of the system is changed).

use crate::Lang;

/// Where the preferred UI languages come from.
pub trait UiLanguageSource {
    /// The ordered list of BCP 47 names (first = the user UI language), or a short diagnostic code of the failure.
    fn preferred_ui_languages(&self) -> Result<Vec<String>, String>;
}

/// A fixed answer (tests and the documented test option `--ui-languages` of the application).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedUiLanguages(pub Result<Vec<String>, String>);

impl UiLanguageSource for FixedUiLanguages {
    fn preferred_ui_languages(&self) -> Result<Vec<String>, String> {
        self.0.clone()
    }
}

impl FixedUiLanguages {
    /// Parses the test option: `pl-PL;en-US` (ordered, `;` separated), `none` (an empty list) or `error:<code>` (a failed reading).
    pub fn from_option(v: &str) -> FixedUiLanguages {
        if let Some(code) = v.strip_prefix("error:") {
            return FixedUiLanguages(Err(code.to_string()));
        }
        if v == "none" {
            return FixedUiLanguages(Ok(Vec::new()));
        }
        FixedUiLanguages(Ok(v
            .split(';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()))
    }
}

/// Why the automatic choice gave its language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Basis {
    /// The user UI language is a registered language.
    Matched,
    /// A valid identifier of a language without an interface translation.
    Unsupported,
    /// The first entry is not a valid language identifier.
    Invalid,
    /// The list is empty.
    Empty,
    /// The reading failed (the diagnostic code).
    Failed(String),
}

impl Basis {
    /// Stable key (event log, tests).
    pub fn key(&self) -> &'static str {
        match self {
            Basis::Matched => "matched",
            Basis::Unsupported => "unsupported",
            Basis::Invalid => "invalid",
            Basis::Empty => "empty",
            Basis::Failed(_) => "failed",
        }
    }
}

/// The result of the automatic choice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemChoice {
    pub lang: Lang,
    /// The user UI language as Windows named it (the first entry), if any.
    pub ui_language: Option<String>,
    pub basis: Basis,
}

/// The primary language subtag of a BCP 47 tag, lower case, or `None` when the tag is not well formed (RFC 5646: subtags separated by `-` only,
/// primary 2–3 letters, other subtags 1–8 letters or digits; case-insensitive). Private-use (`x-…`) and grandfathered tags are not interface
/// languages and give `None`.
pub fn primary_subtag(tag: &str) -> Option<String> {
    let tag = tag.trim();
    let mut parts = tag.split('-');
    let primary = parts.next()?;
    if !(2..=3).contains(&primary.len()) || !primary.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    for p in parts {
        if p.is_empty() || p.len() > 8 || !p.chars().all(|c| c.is_ascii_alphanumeric()) {
            return None;
        }
    }
    Some(primary.to_ascii_lowercase())
}

/// The automatic choice for the given reading.
pub fn choose(reading: &Result<Vec<String>, String>) -> SystemChoice {
    let first = match reading {
        Err(code) => {
            return SystemChoice {
                lang: Lang::EN,
                ui_language: None,
                basis: Basis::Failed(code.clone()),
            };
        }
        Ok(list) => match list.first() {
            None => {
                return SystemChoice {
                    lang: Lang::EN,
                    ui_language: None,
                    basis: Basis::Empty,
                };
            }
            Some(f) => f.trim().to_string(),
        },
    };
    let (lang, basis) = match primary_subtag(&first) {
        None => (Lang::EN, Basis::Invalid),
        Some(p) => match Lang::from_tag(&p) {
            Some(l) => (l, Basis::Matched),
            None => (Lang::EN, Basis::Unsupported),
        },
    };
    SystemChoice {
        lang,
        ui_language: Some(first.chars().take(85).collect()),
        basis,
    }
}

/// Reads `source` once and chooses.
pub fn detect(source: &dyn UiLanguageSource) -> SystemChoice {
    choose(&source.preferred_ui_languages())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(list: &[&str]) -> SystemChoice {
        choose(&Ok(list.iter().map(|s| s.to_string()).collect()))
    }

    #[test]
    fn polish_in_any_variant_gives_polish() {
        for t in ["pl", "pl-PL", "PL-pl", "pl-Latn-PL", " pl-PL "] {
            let c = pick(&[t]);
            assert_eq!((c.lang, &c.basis), (Lang::PL, &Basis::Matched), "{t}");
        }
    }

    #[test]
    fn every_english_variant_gives_english() {
        for t in [
            "en", "en-US", "en-GB", "en-CA", "en-AU", "en-IE", "en-NZ", "en-IN", "en-029", "EN-us",
        ] {
            let c = pick(&[t]);
            assert_eq!((c.lang, &c.basis), (Lang::EN, &Basis::Matched), "{t}");
        }
    }

    #[test]
    fn other_languages_give_english() {
        for t in [
            "de-DE",
            "fr-FR",
            "uk-UA",
            "cs-CZ",
            "ja-JP",
            "zh-Hans-CN",
            "es-419",
            "fil-PH",
        ] {
            let c = pick(&[t]);
            assert_eq!((c.lang, &c.basis), (Lang::EN, &Basis::Unsupported), "{t}");
        }
    }

    #[test]
    fn only_the_first_entry_the_user_ui_language_decides() {
        // Polish further down the preference list does not make the interface Polish
        assert_eq!(pick(&["de-DE", "pl-PL"]).lang, Lang::EN);
        assert_eq!(pick(&["en-GB", "pl-PL"]).lang, Lang::EN);
        assert_eq!(pick(&["pl-PL", "en-US"]).lang, Lang::PL);
        assert_eq!(
            pick(&["pl-PL", "en-US"]).ui_language.as_deref(),
            Some("pl-PL")
        );
    }

    #[test]
    fn missing_invalid_and_failed_readings_give_english() {
        assert_eq!(pick(&[]).basis, Basis::Empty);
        for t in [
            "",
            "p",
            "polish",
            "pl_PL",
            "pl--PL",
            "-pl",
            "pl-",
            "x-klingon",
            "1234",
            "pl-toolongsubtag",
            "ął",
        ] {
            let c = pick(&[t]);
            assert_eq!((c.lang, &c.basis), (Lang::EN, &Basis::Invalid), "{t:?}");
        }
        let f = choose(&Err("size-query-failed:87".into()));
        assert_eq!(f.lang, Lang::EN);
        assert_eq!(f.basis, Basis::Failed("size-query-failed:87".into()));
        assert_eq!(f.basis.key(), "failed");
        // the reading itself through a source
        assert_eq!(detect(&FixedUiLanguages(Err("x".into()))).lang, Lang::EN);
        assert_eq!(
            detect(&FixedUiLanguages::from_option("pl-PL;en-US")).lang,
            Lang::PL
        );
        assert_eq!(
            detect(&FixedUiLanguages::from_option("none")).basis,
            Basis::Empty
        );
        assert_eq!(
            detect(&FixedUiLanguages::from_option("error:5")).basis,
            Basis::Failed("5".into())
        );
    }
}
