//! The resource format, its parser, the completeness check and the runtime lookup with English fallback (ADR 0069 §3–§5).
//!
//! Format (UTF-8, one message per line; an optional byte-order mark is ignored):
//!
//! ```text
//! # a comment
//! rec.title = Recording
//! rec.selected = Selected: {title} — {app}
//! rec.windows[one] = {n} window
//! rec.windows[other] = {n} windows
//! ```
//!
//! * a key is `[a-z][a-z0-9.-]*`, optionally followed by a plural category `[zero|one|two|few|many|other]`; the variant is chosen by the CLDR
//!   rule of the language from the integer argument named `n`;
//! * `{name}` is a parameter (`[a-z0-9_-]+`); `{{` and `}}` are literal braces; `\n` is a line break and `\\` a backslash; the text is trimmed;
//! * whole sentences are kept as one message with parameters - never assembled from translated fragments, so each language orders its words.
//!
//! Two different mechanisms (ADR 0069 §5):
//! * run time - [`Translations::render`]: the message of the requested language, else the English one; a non-base entry whose parameters or
//!   plural categories differ from English is dropped when loading (so a translation error never shows a broken text); a key missing even in
//!   English renders as "…" (never an empty text, never the key) - the tests make that unreachable for keys used by the application;
//! * before publication - [`check`] and [`parse`]: every syntax problem, duplicate, missing or extra key, parameter difference and missing plural
//!   category is reported; the tests of the application fail on any of them.

use std::collections::{BTreeMap, BTreeSet};

use crate::{LANGUAGES, Lang};

/// CLDR plural categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    pub fn name(self) -> &'static str {
        match self {
            PluralCategory::Zero => "zero",
            PluralCategory::One => "one",
            PluralCategory::Two => "two",
            PluralCategory::Few => "few",
            PluralCategory::Many => "many",
            PluralCategory::Other => "other",
        }
    }
    fn parse(s: &str) -> Option<PluralCategory> {
        [
            PluralCategory::Zero,
            PluralCategory::One,
            PluralCategory::Two,
            PluralCategory::Few,
            PluralCategory::Many,
            PluralCategory::Other,
        ]
        .into_iter()
        .find(|c| c.name() == s)
    }
}

/// A piece of a message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Piece {
    Lit(String),
    Param(String),
}

/// One message of a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Simple(Vec<Piece>),
    Plural(BTreeMap<PluralCategory, Vec<Piece>>),
}

impl Entry {
    /// Every parameter name used by any variant.
    pub fn params(&self) -> BTreeSet<String> {
        let one = |p: &Vec<Piece>| -> Vec<String> {
            p.iter()
                .filter_map(|x| match x {
                    Piece::Param(n) => Some(n.clone()),
                    Piece::Lit(_) => None,
                })
                .collect()
        };
        match self {
            Entry::Simple(p) => one(p).into_iter().collect(),
            Entry::Plural(m) => m.values().flat_map(one).collect(),
        }
    }
}

/// A parsed resource: key -> message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    pub entries: BTreeMap<String, Entry>,
}

/// A problem found while parsing a resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// 1-based line number (0 = the whole message).
    pub line: usize,
    pub key: String,
    pub kind: IssueKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueKind {
    /// A line that is not `key = text`, or a key with characters outside `[a-z0-9.-]`.
    Syntax,
    /// The same key (and variant) defined again (the first definition is kept).
    Duplicate,
    /// A message without text.
    EmptyText,
    /// An escape other than `\n` and `\\`.
    BadEscape,
    /// An unclosed `{`, a lone `}` or a parameter name outside `[a-z0-9_-]`.
    BadPlaceholder,
    /// A plural category that CLDR does not define.
    UnknownCategory,
    /// A plural message without `other`.
    MissingOther,
    /// The same key defined both as a plain and as a plural message.
    MixedShape,
}

fn key_ok(k: &str) -> bool {
    let mut c = k.chars();
    c.next().is_some_and(|f| f.is_ascii_lowercase())
        && c.all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || x == '.' || x == '-')
        && !k.ends_with('.')
        && !k.contains("..")
}

/// Parses one message text into pieces.
fn pieces(text: &str) -> Result<Vec<Piece>, IssueKind> {
    let mut out = Vec::new();
    let mut lit = String::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' => match it.next() {
                Some('n') => lit.push('\n'),
                Some('\\') => lit.push('\\'),
                _ => return Err(IssueKind::BadEscape),
            },
            '{' if it.peek() == Some(&'{') => {
                it.next();
                lit.push('{');
            }
            '}' if it.peek() == Some(&'}') => {
                it.next();
                lit.push('}');
            }
            '}' => return Err(IssueKind::BadPlaceholder),
            '{' => {
                let mut name = String::new();
                loop {
                    match it.next() {
                        Some('}') => break,
                        Some(x)
                            if x.is_ascii_lowercase()
                                || x.is_ascii_digit()
                                || x == '_'
                                || x == '-' =>
                        {
                            name.push(x)
                        }
                        _ => return Err(IssueKind::BadPlaceholder),
                    }
                }
                if name.is_empty() {
                    return Err(IssueKind::BadPlaceholder);
                }
                if !lit.is_empty() {
                    out.push(Piece::Lit(std::mem::take(&mut lit)));
                }
                out.push(Piece::Param(name));
            }
            c => lit.push(c),
        }
    }
    if !lit.is_empty() {
        out.push(Piece::Lit(lit));
    }
    Ok(out)
}

/// Parses a resource. Never fails: every problem is reported and the offending line is skipped.
pub fn parse(source: &str) -> (Catalog, Vec<Issue>) {
    let mut cat = Catalog::default();
    let mut issues = Vec::new();
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    for (i, raw) in source.lines().enumerate() {
        let line_no = i + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let issue = |key: &str, kind| Issue {
            line: line_no,
            key: key.to_string(),
            kind,
        };
        let Some((k, v)) = line.split_once('=') else {
            issues.push(issue("", IssueKind::Syntax));
            continue;
        };
        let (k, v) = (k.trim(), v.trim());
        let (key, cat_name) = match k.split_once('[') {
            Some((key, rest)) => match rest.strip_suffix(']') {
                Some(c) => (key.trim(), Some(c.trim())),
                None => {
                    issues.push(issue(k, IssueKind::Syntax));
                    continue;
                }
            },
            None => (k, None),
        };
        if !key_ok(key) {
            issues.push(issue(key, IssueKind::Syntax));
            continue;
        }
        if v.is_empty() {
            issues.push(issue(key, IssueKind::EmptyText));
            continue;
        }
        let p = match pieces(v) {
            Ok(p) => p,
            Err(kind) => {
                issues.push(issue(key, kind));
                continue;
            }
        };
        match cat_name {
            None => {
                if cat.entries.contains_key(key) {
                    let kind = if matches!(cat.entries.get(key), Some(Entry::Plural(_))) {
                        IssueKind::MixedShape
                    } else {
                        IssueKind::Duplicate
                    };
                    issues.push(issue(key, kind));
                    continue;
                }
                cat.entries.insert(key.to_string(), Entry::Simple(p));
            }
            Some(c) => {
                let Some(pc) = PluralCategory::parse(c) else {
                    issues.push(issue(key, IssueKind::UnknownCategory));
                    continue;
                };
                match cat
                    .entries
                    .entry(key.to_string())
                    .or_insert_with(|| Entry::Plural(BTreeMap::new()))
                {
                    Entry::Simple(_) => issues.push(issue(key, IssueKind::MixedShape)),
                    Entry::Plural(m) => match m.entry(pc) {
                        std::collections::btree_map::Entry::Vacant(v) => {
                            v.insert(p);
                        }
                        std::collections::btree_map::Entry::Occupied(_) => {
                            issues.push(issue(key, IssueKind::Duplicate));
                        }
                    },
                }
            }
        }
    }
    for (k, e) in &cat.entries {
        if let Entry::Plural(m) = e
            && !m.contains_key(&PluralCategory::Other)
        {
            issues.push(Issue {
                line: 0,
                key: k.clone(),
                kind: IssueKind::MissingOther,
            });
        }
    }
    (cat, issues)
}

/// A difference between a language and the English base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gap {
    /// A base key the language does not translate (runtime: English is shown).
    Missing(String),
    /// A key the base does not define (unused text or a typo of a key).
    Extra(String),
    /// Different parameters (runtime: the translation is not used).
    Params {
        key: String,
        base: Vec<String>,
        other: Vec<String>,
    },
    /// Plain in one, plural in the other (runtime: the translation is not used).
    Shape(String),
    /// A plural category the language needs for integers is missing (runtime: the translation is not used).
    MissingCategory { key: String, category: &'static str },
}

/// Compares `other` (in language `lang`) with the base catalog.
pub fn check(base: &Catalog, other: &Catalog, lang: Lang) -> Vec<Gap> {
    let mut gaps = Vec::new();
    for (k, be) in &base.entries {
        let Some(oe) = other.entries.get(k) else {
            gaps.push(Gap::Missing(k.clone()));
            continue;
        };
        gaps.extend(entry_gaps(k, be, oe, lang));
    }
    for k in other.entries.keys() {
        if !base.entries.contains_key(k) {
            gaps.push(Gap::Extra(k.clone()));
        }
    }
    gaps
}

fn entry_gaps(k: &str, be: &Entry, oe: &Entry, lang: Lang) -> Vec<Gap> {
    let mut gaps = Vec::new();
    match (be, oe) {
        (Entry::Simple(_), Entry::Plural(_)) | (Entry::Plural(_), Entry::Simple(_)) => {
            gaps.push(Gap::Shape(k.to_string()))
        }
        (_, Entry::Plural(m)) => {
            for c in lang.def().categories {
                if !m.contains_key(c) {
                    gaps.push(Gap::MissingCategory {
                        key: k.to_string(),
                        category: c.name(),
                    });
                }
            }
        }
        _ => {}
    }
    let (bp, op) = (be.params(), oe.params());
    if bp != op {
        gaps.push(Gap::Params {
            key: k.to_string(),
            base: bp.into_iter().collect(),
            other: op.into_iter().collect(),
        });
    }
    gaps
}

/// A number given in hundredths with two decimals and the separator of the language.
fn fixed2(hundredths: i64, sep: char) -> String {
    let sign = if hundredths < 0 { "-" } else { "" };
    let a = hundredths.unsigned_abs();
    format!("{sign}{}{sep}{:02}", a / 100, a % 100)
}

/// Plural messages of the BASE language that miss a category its own rule needs (the base has no fallback: a missing category would show
/// the `other` text for a number that needs another form).
pub fn check_base(base: &Catalog) -> Vec<Gap> {
    let mut gaps = Vec::new();
    for (k, e) in &base.entries {
        if let Entry::Plural(m) = e {
            for c in Lang::EN.def().categories {
                if !m.contains_key(c) {
                    gaps.push(Gap::MissingCategory {
                        key: k.to_string(),
                        category: c.name(),
                    });
                }
            }
        }
    }
    gaps
}

/// The loaded translations of every registered language.
#[derive(Debug)]
pub struct Translations {
    catalogs: Vec<Catalog>,
    /// Parse problems per language (registry order).
    pub issues: Vec<Vec<Issue>>,
    /// Differences of every non-base language from the base (registry order); for the base: plural categories its own rule needs.
    pub gaps: Vec<Vec<Gap>>,
}

impl Translations {
    /// Parses the embedded resources of [`LANGUAGES`]. Entries of non-base languages that do not match English (parameters, shape, plural
    /// categories) are dropped, so the run time falls back to English for them.
    pub fn load() -> Translations {
        Translations::from_sources(&LANGUAGES.iter().map(|l| l.source).collect::<Vec<_>>())
    }

    /// The same from given sources (index 0 = base; the plural categories of registry language `i` apply to source `i`). Tests use it with
    /// damaged resources.
    pub fn from_sources(sources: &[&str]) -> Translations {
        let mut catalogs = Vec::new();
        let mut issues = Vec::new();
        let mut gaps = Vec::new();
        for (i, src) in sources.iter().enumerate() {
            let (mut cat, iss) = parse(src);
            issues.push(iss);
            if i == 0 {
                gaps.push(check_base(&cat));
            } else {
                let lang = Lang::all().nth(i).unwrap_or(Lang::EN);
                let g = check(&catalogs[0], &cat, lang);
                for gap in &g {
                    if let Gap::Params { key, .. }
                    | Gap::Shape(key)
                    | Gap::MissingCategory { key, .. } = gap
                    {
                        cat.entries.remove(key);
                    }
                }
                gaps.push(g);
            }
            catalogs.push(cat);
        }
        Translations {
            catalogs,
            issues,
            gaps,
        }
    }

    /// The base (English) catalog.
    pub fn base(&self) -> &Catalog {
        &self.catalogs[0]
    }

    /// The message of `key` in `lang`, else in English: the entry and the language it is written in.
    pub fn lookup(&self, lang: Lang, key: &str) -> Option<(Lang, &Entry)> {
        let idx = Lang::all().position(|l| l == lang).unwrap_or(0);
        if let Some(e) = self.catalogs.get(idx).and_then(|c| c.entries.get(key)) {
            return Some((lang, e));
        }
        self.catalogs[0].entries.get(key).map(|e| (Lang::EN, e))
    }

    /// Whether `lang` itself translates `key` (no fallback).
    pub fn has_own(&self, lang: Lang, key: &str) -> bool {
        let idx = Lang::all().position(|l| l == lang).unwrap_or(0);
        self.catalogs
            .get(idx)
            .is_some_and(|c| c.entries.contains_key(key))
    }

    /// Renders `key` with `args` in `lang` (English fallback; a missing parameter renders as "…"; never empty).
    pub fn render(&self, lang: Lang, key: &str, args: &[(&'static str, crate::Arg)]) -> String {
        let Some((written, entry)) = self.lookup(lang, key) else {
            return "…".to_string();
        };
        let parts = match entry {
            Entry::Simple(p) => p,
            Entry::Plural(m) => {
                let n = args.iter().find_map(|(name, a)| match a {
                    crate::Arg::Int(v) if *name == "n" => Some(v.unsigned_abs()),
                    _ => None,
                });
                let cat = n.map_or(PluralCategory::Other, |n| written.plural(n));
                match m.get(&cat).or_else(|| m.get(&PluralCategory::Other)) {
                    Some(p) => p,
                    None => return "…".to_string(),
                }
            }
        };
        let mut out = String::new();
        for p in parts {
            match p {
                Piece::Lit(s) => out.push_str(s),
                Piece::Param(name) => match args.iter().find(|(n, _)| n == name).map(|(_, a)| a) {
                    Some(crate::Arg::Text(s)) => out.push_str(s),
                    Some(crate::Arg::Int(v)) => out.push_str(&v.to_string()),
                    Some(crate::Arg::Fixed2(v)) => {
                        out.push_str(&fixed2(*v, lang.def().decimal_separator))
                    }
                    Some(crate::Arg::Msg(m)) => out.push_str(&m.render_in(lang)),
                    None => out.push('…'),
                },
            }
        }
        if out.trim().is_empty() {
            "…".to_string()
        } else {
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arg, Msg};

    #[test]
    fn the_format_parses_text_parameters_plurals_escapes_and_unicode() {
        let (c, issues) = parse(
            "\u{feff}# comment\n\na.b = Zażółć gęślą jaźń {x}\nc[one] = {n} plik\nc[few] = {n} pliki\nc[many] = {n} plików\nc[other] = {n} pliku\n\
             d = {{literal}} line\\nnext \\\\ end\n",
        );
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(
            c.entries.get("a.b"),
            Some(&Entry::Simple(vec![
                Piece::Lit("Zażółć gęślą jaźń ".into()),
                Piece::Param("x".into())
            ]))
        );
        assert_eq!(
            c.entries.get("d"),
            Some(&Entry::Simple(vec![Piece::Lit(
                "{literal} line\nnext \\ end".into()
            )]))
        );
        let Some(Entry::Plural(m)) = c.entries.get("c") else {
            panic!("plural")
        };
        assert_eq!(m.len(), 4);
    }

    #[test]
    fn every_kind_of_resource_problem_is_reported() {
        let (_, issues) = parse(
            "no equals sign\nBad.Key = x\nk = \nk2 = a {x\nk3 = a }\nk4 = bad \\t\nk5[seven] = x\nk6[one] = x\nk7 = one\nk7 = two\nk8 = x\nk8[one] = y\nk9 = {X}\n",
        );
        let kinds: Vec<(&str, IssueKind)> = issues
            .iter()
            .map(|i| (i.key.as_str(), i.kind.clone()))
            .collect();
        for want in [
            ("", IssueKind::Syntax),
            ("Bad.Key", IssueKind::Syntax),
            ("k", IssueKind::EmptyText),
            ("k2", IssueKind::BadPlaceholder),
            ("k3", IssueKind::BadPlaceholder),
            ("k4", IssueKind::BadEscape),
            ("k5", IssueKind::UnknownCategory),
            ("k6", IssueKind::MissingOther),
            ("k7", IssueKind::Duplicate),
            ("k8", IssueKind::MixedShape),
            ("k9", IssueKind::BadPlaceholder),
        ] {
            assert!(
                kinds.contains(&(want.0, want.1.clone())),
                "{want:?} not reported in {kinds:?}"
            );
        }
    }

    #[test]
    fn the_check_finds_missing_extra_keys_parameters_shapes_and_categories() {
        let (base, _) = parse("a = A {x}\nb = B\nc[one] = {n} C\nc[other] = {n} Cs\nd = D\n");
        let (pl, _) =
            parse("a = A {y}\nc[one] = {n} c\nc[other] = {n} c\nd[one] = x\nd[other] = y\nz = Z\n");
        let gaps = check(&base, &pl, Lang::PL);
        assert!(gaps.contains(&Gap::Missing("b".into())));
        assert!(gaps.contains(&Gap::Extra("z".into())));
        assert!(
            gaps.iter()
                .any(|g| matches!(g, Gap::Params { key, .. } if key == "a"))
        );
        assert!(gaps.contains(&Gap::Shape("d".into())));
        assert!(gaps.contains(&Gap::MissingCategory {
            key: "c".into(),
            category: "few"
        }));
        assert!(gaps.contains(&Gap::MissingCategory {
            key: "c".into(),
            category: "many"
        }));
    }

    #[test]
    fn the_runtime_falls_back_to_english_and_never_shows_a_key_or_an_empty_text() {
        let t = Translations::from_sources(&[
            "a = Hello {name}\nb = Only English\nc[one] = {n} file\nc[other] = {n} files\nbroken = Count {n}\n",
            "a = Cześć {name}\nc[one] = {n} plik\nc[few] = {n} pliki\nc[many] = {n} plików\nc[other] = {n} pliku\nbroken = Liczba {m}\n",
        ]);
        let arg = |s: &str| vec![("name", Arg::Text(s.into()))];
        assert_eq!(t.render(Lang::PL, "a", &arg("Ala")), "Cześć Ala");
        assert_eq!(t.render(Lang::EN, "a", &arg("Ala")), "Hello Ala");
        // missing in Polish -> English
        assert_eq!(t.render(Lang::PL, "b", &[]), "Only English");
        // a Polish entry with other parameters than English is never used
        assert_eq!(
            t.render(Lang::PL, "broken", &[("n", Arg::Int(3))]),
            "Count 3"
        );
        assert!(!t.has_own(Lang::PL, "broken"));
        // plural by the rule of the language the text is written in
        let n = |v: i64| vec![("n", Arg::Int(v))];
        assert_eq!(t.render(Lang::PL, "c", &n(1)), "1 plik");
        assert_eq!(t.render(Lang::PL, "c", &n(3)), "3 pliki");
        assert_eq!(t.render(Lang::PL, "c", &n(5)), "5 plików");
        assert_eq!(t.render(Lang::PL, "c", &n(22)), "22 pliki");
        assert_eq!(t.render(Lang::EN, "c", &n(1)), "1 file");
        assert_eq!(t.render(Lang::EN, "c", &n(0)), "0 files");
        // unknown key and missing argument: a visible placeholder, never the key, never empty
        let unknown = t.render(Lang::PL, "no.such.key", &[]);
        assert_eq!(unknown, "…");
        assert!(!unknown.contains("no.such"));
        assert_eq!(t.render(Lang::EN, "a", &[]), "Hello …");
    }

    #[test]
    fn nested_messages_render_in_the_same_language() {
        // the nested message is rendered through the shipped translations in the language of the outer one
        let m = Msg::new("rec.stage.authorize");
        let t = Translations::from_sources(&["outer = Why: {why}\n", "outer = Dlaczego: {why}\n"]);
        let args = vec![("why", Arg::Msg(Box::new(m)))];
        assert_eq!(t.render(Lang::PL, "outer", &args), "Dlaczego: autoryzacja");
        assert_eq!(t.render(Lang::EN, "outer", &args), "Why: authorisation");
    }

    #[test]
    fn a_base_plural_missing_a_category_of_its_own_rule_is_reported() {
        let ok = Translations::from_sources(&["x[one] = {n} file\nx[other] = {n} files\n"]);
        assert!(ok.gaps[0].is_empty(), "{:?}", ok.gaps[0]);
        let t = Translations::from_sources(&["x[other] = {n} files\n"]);
        assert!(
            matches!(t.gaps[0].as_slice(), [Gap::MissingCategory { key, category }] if key == "x" && *category == "one"),
            "{:?}",
            t.gaps[0]
        );
    }

    #[test]
    fn decimals_take_the_separator_of_the_language_they_are_rendered_in() {
        let t = Translations::from_sources(&["d = {v} Hz\n", "d = {v} Hz\n"]);
        assert_eq!(
            t.render(Lang::EN, "d", &[("v", Arg::Fixed2(14400))]),
            "144.00 Hz"
        );
        assert_eq!(
            t.render(Lang::PL, "d", &[("v", Arg::Fixed2(5994))]),
            "59,94 Hz"
        );
        assert_eq!(
            t.render(Lang::PL, "d", &[("v", Arg::Fixed2(-5))]),
            "-0,05 Hz"
        );
    }
}
