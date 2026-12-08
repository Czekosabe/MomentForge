//! User rules and application profiles (REQ-PRF-01/02, REQ-SRC-03, REQ-GDI-02/08).
//!
//! A rule says "applications that look like THIS get THAT policy". Rules are matched against a process (and, optionally, its window and its parent);
//! the **absolute block list wins**: if any matching rule is [`Policy::Block`], the result is `Block` whatever other rules, built-in knowledge or
//! manual choices say, until the user changes that rule (REQ-PRF-02). Among non-block rules the most specific matcher wins; ties go to the safer
//! (stricter) policy, so the outcome never depends on the order of the rules.
//!
//! Persistence is a small, versioned, escape-safe text file (`format=mf-game-rules/1`). A file that does not parse is an **error** — rules are never
//! silently dropped. Saving is atomic (temporary file in the same folder, then replace).

use crate::model::{ProcessInfo, WindowInfo};
use crate::paths;
use std::fmt::Write as _;
use std::path::Path;

pub const FORMAT: &str = "mf-game-rules/1";
pub const MAX_RULES: usize = 4096;
pub const MAX_FIELD: usize = 1024;
pub const MAX_FILE_BYTES: u64 = 1 << 20;

/// Policy of an application profile (REQ-PRF-01). Capture rules for video and audio are distinguished by the last two.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Policy {
    /// Record automatically when detected.
    Auto,
    /// Record only after the user selects it by hand.
    ManualOnly,
    /// Skip during automatic detection (manual selection still possible).
    Ignore,
    /// Never a source: absolute, beats automatic and manual choice.
    Block,
    VideoOnly,
    AudioOnly,
}

impl Policy {
    pub fn as_str(self) -> &'static str {
        match self {
            Policy::Auto => "auto",
            Policy::ManualOnly => "manual-only",
            Policy::Ignore => "ignore",
            Policy::Block => "block",
            Policy::VideoOnly => "video-only",
            Policy::AudioOnly => "audio-only",
        }
    }
    pub fn parse(s: &str) -> Option<Policy> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Policy::Auto,
            "manual-only" => Policy::ManualOnly,
            "ignore" => Policy::Ignore,
            "block" => Policy::Block,
            "video-only" => Policy::VideoOnly,
            "audio-only" => Policy::AudioOnly,
            _ => return None,
        })
    }
    /// Strictness used to break ties between equally specific rules: higher = safer = wins.
    fn strictness(self) -> u8 {
        match self {
            Policy::Block => 5,
            Policy::Ignore => 4,
            Policy::ManualOnly => 3,
            Policy::VideoOnly | Policy::AudioOnly => 2,
            Policy::Auto => 1,
        }
    }
    /// May this policy let the application be chosen *without* the user's hand (automatic detection)?
    pub fn allows_auto(self) -> bool {
        matches!(self, Policy::Auto | Policy::VideoOnly | Policy::AudioOnly)
    }
    /// Is the application a user-declared recording subject (as opposed to ignored/blocked)?
    pub fn declares_app(self) -> bool {
        matches!(
            self,
            Policy::Auto | Policy::ManualOnly | Policy::VideoOnly | Policy::AudioOnly
        )
    }
}

/// All set fields must match (AND). At least one of `exe_path`, `dir`, `exe_name` is required: a rule on window text alone would be both fragile and
/// privacy-hostile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Matcher {
    /// Full image path (normalised) — the most specific identity.
    pub exe_path: Option<String>,
    /// Install directory (normalised): everything under it.
    pub dir: Option<String>,
    /// Lower-case file name only (weak: many unrelated programs share names such as `javaw.exe`).
    pub exe_name: Option<String>,
    /// Exact window class (case-insensitive), e.g. `GLFW30`.
    pub window_class: Option<String>,
    /// The window title starts with this text (case-insensitive).
    pub title_prefix: Option<String>,
    /// File name of the parent process (lower-case), for apps started by a mediating process.
    pub parent_exe: Option<String>,
}

impl Matcher {
    fn specificity(&self) -> u32 {
        let mut s = 0;
        if self.exe_path.is_some() {
            s += 8;
        }
        if self.dir.is_some() {
            s += 6;
        }
        if self.exe_name.is_some() {
            s += 2;
        }
        s + self.window_class.is_some() as u32
            + self.title_prefix.is_some() as u32
            + self.parent_exe.is_some() as u32
    }

    pub fn needs_window(&self) -> bool {
        self.window_class.is_some() || self.title_prefix.is_some()
    }

    /// `windows` are the process's own top-level windows; `parent_exe` the lower-case name of its (verified) parent process.
    pub fn matches(
        &self,
        p: &ProcessInfo,
        windows: &[&WindowInfo],
        parent_exe: Option<&str>,
    ) -> bool {
        if let Some(path) = &self.exe_path
            && p.image_path.as_deref() != Some(path.as_str())
        {
            return false;
        }
        if let Some(dir) = &self.dir {
            match &p.image_path {
                Some(ip) if paths::is_under(ip, dir) => {}
                _ => return false,
            }
        }
        if let Some(n) = &self.exe_name
            && &p.exe_name != n
        {
            return false;
        }
        if let Some(pe) = &self.parent_exe
            && parent_exe != Some(pe.as_str())
        {
            return false;
        }
        if self.needs_window() {
            let ok = windows.iter().any(|w| {
                self.window_class
                    .as_ref()
                    .is_none_or(|c| w.class.eq_ignore_ascii_case(c))
                    && self
                        .title_prefix
                        .as_ref()
                        .is_none_or(|t| w.title.to_lowercase().starts_with(&t.to_lowercase()))
            });
            if !ok {
                return false;
            }
        }
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub label: String,
    pub policy: Policy,
    pub matcher: Matcher,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleError {
    /// No `exe_path`/`dir`/`exe_name`.
    NoProcessIdentity,
    FieldTooLong(&'static str),
    TooMany,
    Parse {
        line: usize,
        message: String,
    },
    Io(String),
    TooLarge,
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RuleError::NoProcessIdentity => write!(f, "a rule needs exe_path, dir or exe_name"),
            RuleError::FieldTooLong(n) => {
                write!(f, "field '{n}' is longer than {MAX_FIELD} characters")
            }
            RuleError::TooMany => write!(f, "more than {MAX_RULES} rules"),
            RuleError::Parse { line, message } => write!(f, "rules file, line {line}: {message}"),
            RuleError::Io(m) => write!(f, "{m}"),
            RuleError::TooLarge => write!(f, "rules file larger than {MAX_FILE_BYTES} bytes"),
        }
    }
}
impl std::error::Error for RuleError {}

impl Rule {
    pub fn validate(&self) -> Result<(), RuleError> {
        let m = &self.matcher;
        if m.exe_path.is_none() && m.dir.is_none() && m.exe_name.is_none() {
            return Err(RuleError::NoProcessIdentity);
        }
        for (name, v) in [
            ("label", Some(&self.label)),
            ("exe_path", m.exe_path.as_ref()),
            ("dir", m.dir.as_ref()),
            ("exe_name", m.exe_name.as_ref()),
            ("window_class", m.window_class.as_ref()),
            ("title_prefix", m.title_prefix.as_ref()),
            ("parent_exe", m.parent_exe.as_ref()),
        ] {
            if v.is_some_and(|s| s.chars().count() > MAX_FIELD) {
                return Err(RuleError::FieldTooLong(name));
            }
        }
        Ok(())
    }
}

/// The outcome of matching a process against all rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    pub policy: Policy,
    /// Index of the deciding rule.
    pub rule: usize,
    /// How many other rules matched too (diagnostics: > 0 means overlapping rules).
    pub also_matched: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleSet {
    rules: Vec<Rule>,
}

impl RuleSet {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }
    pub fn len(&self) -> usize {
        self.rules.len()
    }
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn add(&mut self, mut rule: Rule) -> Result<usize, RuleError> {
        rule.validate()?;
        if self.rules.len() >= MAX_RULES {
            return Err(RuleError::TooMany);
        }
        rule.matcher.exe_path = rule.matcher.exe_path.take().map(|p| paths::normalize(&p));
        rule.matcher.dir = rule.matcher.dir.take().map(|p| paths::normalize(&p));
        rule.matcher.exe_name = rule.matcher.exe_name.take().map(|n| n.to_lowercase());
        rule.matcher.parent_exe = rule.matcher.parent_exe.take().map(|n| n.to_lowercase());
        self.rules.push(rule);
        Ok(self.rules.len() - 1)
    }

    pub fn remove(&mut self, index: usize) -> Option<Rule> {
        (index < self.rules.len()).then(|| self.rules.remove(index))
    }

    /// Decide the policy of `p`. `Block` wins; otherwise the most specific rule; ties → stricter policy; remaining ties → earlier rule.
    pub fn resolve(
        &self,
        p: &ProcessInfo,
        windows: &[&WindowInfo],
        parent_exe: Option<&str>,
    ) -> Option<Resolution> {
        let matched: Vec<usize> = (0..self.rules.len())
            .filter(|&i| self.rules[i].matcher.matches(p, windows, parent_exe))
            .collect();
        if matched.is_empty() {
            return None;
        }
        let pick = matched
            .iter()
            .copied()
            .find(|&i| self.rules[i].policy == Policy::Block)
            .or_else(|| {
                matched.iter().copied().max_by(|&a, &b| {
                    let (ra, rb) = (&self.rules[a], &self.rules[b]);
                    ra.matcher
                        .specificity()
                        .cmp(&rb.matcher.specificity())
                        .then(ra.policy.strictness().cmp(&rb.policy.strictness()))
                        .then(b.cmp(&a)) // earlier index wins the final tie (max_by keeps the greater → reverse)
                })
            })?;
        Some(Resolution {
            policy: self.rules[pick].policy,
            rule: pick,
            also_matched: matched.len() - 1,
        })
    }

    // ---- persistence ------------------------------------------------------------------------------------------------------------

    pub fn to_text(&self) -> String {
        let mut s = String::new();
        let _ = writeln!(
            s,
            "# MomentForge game rules — edit with `mf-gamedisc rules`, or by hand (one `key=value` per line)"
        );
        let _ = writeln!(s, "format={FORMAT}");
        for r in &self.rules {
            let _ = writeln!(s, "[rule]");
            let _ = writeln!(s, "label={}", escape(&r.label));
            let _ = writeln!(s, "policy={}", r.policy.as_str());
            let m = &r.matcher;
            for (k, v) in [
                ("exe_path", &m.exe_path),
                ("dir", &m.dir),
                ("exe_name", &m.exe_name),
                ("window_class", &m.window_class),
                ("title_prefix", &m.title_prefix),
                ("parent_exe", &m.parent_exe),
            ] {
                if let Some(v) = v {
                    let _ = writeln!(s, "{k}={}", escape(v));
                }
            }
        }
        s
    }

    pub fn from_text(text: &str) -> Result<RuleSet, RuleError> {
        let mut set = RuleSet::new();
        let mut format_seen = false;
        let mut cur: Option<(usize, Rule, bool)> = None; // (line of [rule], rule, policy seen)
        let perr = |line: usize, m: &str| RuleError::Parse {
            line,
            message: m.to_string(),
        };
        let finish =
            |set: &mut RuleSet, cur: &mut Option<(usize, Rule, bool)>| -> Result<(), RuleError> {
                if let Some((line, rule, has_policy)) = cur.take() {
                    if !has_policy {
                        return Err(perr(line, "rule without policy"));
                    }
                    set.add(rule).map_err(|e| perr(line, &e.to_string()))?;
                }
                Ok(())
            };
        // Windows editors (Notepad, `Set-Content -Encoding UTF8`) may prepend a BOM: it must not make the whole file, Block rules included, unreadable
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for (i, raw) in text.lines().enumerate() {
            let n = i + 1;
            let line = raw.trim_end_matches('\r');
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') {
                continue;
            }
            if t == "[rule]" {
                if !format_seen {
                    return Err(perr(n, "missing 'format=' line before the first rule"));
                }
                finish(&mut set, &mut cur)?;
                cur = Some((
                    n,
                    Rule {
                        label: String::new(),
                        policy: Policy::ManualOnly,
                        matcher: Matcher::default(),
                    },
                    false,
                ));
                continue;
            }
            let (k, v) = t
                .split_once('=')
                .ok_or_else(|| perr(n, "expected key=value"))?;
            let (k, v) = (k.trim(), v.trim_start());
            match &mut cur {
                None => {
                    if k == "format" {
                        if v.trim() != FORMAT {
                            return Err(perr(
                                n,
                                &format!(
                                    "unsupported format '{}' (this build reads {FORMAT})",
                                    v.trim()
                                ),
                            ));
                        }
                        format_seen = true;
                    } else {
                        return Err(perr(n, &format!("unknown header key '{k}'")));
                    }
                }
                Some((_, rule, has_policy)) => {
                    let val = unescape(v).map_err(|m| perr(n, &m))?;
                    match k {
                        "label" => rule.label = val,
                        "policy" => {
                            rule.policy = Policy::parse(&val)
                                .ok_or_else(|| perr(n, &format!("unknown policy '{val}'")))?;
                            *has_policy = true;
                        }
                        "exe_path" => rule.matcher.exe_path = Some(val),
                        "dir" => rule.matcher.dir = Some(val),
                        "exe_name" => rule.matcher.exe_name = Some(val),
                        "window_class" => rule.matcher.window_class = Some(val),
                        "title_prefix" => rule.matcher.title_prefix = Some(val),
                        "parent_exe" => rule.matcher.parent_exe = Some(val),
                        _ => return Err(perr(n, &format!("unknown key '{k}'"))),
                    }
                }
            }
        }
        if !format_seen {
            return Err(RuleError::Parse {
                line: 0,
                message: "missing 'format=' line".into(),
            });
        }
        finish(&mut set, &mut cur)?;
        Ok(set)
    }

    /// Missing file = empty set (first start); an unreadable or malformed file is an error, never an empty set.
    pub fn load(path: &Path) -> Result<RuleSet, RuleError> {
        match std::fs::metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(RuleSet::new()),
            Err(e) => return Err(RuleError::Io(format!("{}: {e}", path.display()))),
            Ok(md) if md.len() > MAX_FILE_BYTES => return Err(RuleError::TooLarge),
            Ok(_) => {}
        }
        let text = std::fs::read_to_string(path)
            .map_err(|e| RuleError::Io(format!("{}: {e}", path.display())))?;
        RuleSet::from_text(&text)
    }

    /// Atomic save: write `<file>.tmp` in the same folder, flush to disk, then replace the target.
    pub fn save(&self, path: &Path) -> Result<(), RuleError> {
        use std::io::Write;
        let io = |e: std::io::Error| RuleError::Io(format!("{}: {e}", path.display()));
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = std::path::PathBuf::from(tmp);
        let written = (|| -> std::io::Result<()> {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(self.to_text().as_bytes())?;
            f.sync_all()
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&tmp);
            return Err(io(e));
        }
        std::fs::rename(&tmp, path).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            io(e)
        })
    }
}

fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o
}

fn unescape(s: &str) -> Result<String, String> {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('\\') => o.push('\\'),
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some(x) => return Err(format!("bad escape '\\{x}'")),
            None => return Err("dangling backslash".into()),
        }
    }
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Rect;

    fn proc(name: &str, path: &str) -> ProcessInfo {
        ProcessInfo::new(10, 100, 1, name, Some(path))
    }
    fn win(class: &str, title: &str) -> WindowInfo {
        WindowInfo::simple(
            1,
            10,
            class,
            title,
            Rect::new(0, 0, 800, 600),
            Rect::new(0, 0, 1920, 1080),
        )
    }
    fn rule(label: &str, policy: Policy, m: Matcher) -> Rule {
        Rule {
            label: label.into(),
            policy,
            matcher: m,
        }
    }
    fn exe(n: &str) -> Matcher {
        Matcher {
            exe_name: Some(n.into()),
            ..Matcher::default()
        }
    }

    #[test]
    fn block_beats_everything_regardless_of_order() {
        for block_first in [true, false] {
            let mut s = RuleSet::new();
            let b = rule("b", Policy::Block, exe("game.exe"));
            let a = rule(
                "a",
                Policy::Auto,
                Matcher {
                    exe_path: Some("C:\\G\\game.exe".into()),
                    ..Matcher::default()
                },
            );
            if block_first {
                s.add(b).expect("b");
                s.add(a).expect("a");
            } else {
                s.add(a).expect("a");
                s.add(b).expect("b");
            }
            let r = s
                .resolve(&proc("game.exe", "c:\\g\\game.exe"), &[], None)
                .expect("matched");
            assert_eq!(
                r.policy,
                Policy::Block,
                "more specific Auto must not beat Block"
            );
            assert_eq!(r.also_matched, 1);
        }
    }

    #[test]
    fn specific_beats_generic_and_ties_take_the_stricter_policy() {
        let mut s = RuleSet::new();
        s.add(rule("generic", Policy::Auto, exe("javaw.exe")))
            .expect("generic");
        s.add(rule(
            "specific",
            Policy::Ignore,
            Matcher {
                exe_name: Some("javaw.exe".into()),
                window_class: Some("SunAwtFrame".into()),
                ..Matcher::default()
            },
        ))
        .expect("specific");
        let w = win("SunAwtFrame", "Some IDE");
        let r = s
            .resolve(&proc("javaw.exe", "c:\\jdk\\bin\\javaw.exe"), &[&w], None)
            .expect("matched");
        assert_eq!((r.policy, r.rule), (Policy::Ignore, 1));
        let w2 = win("GLFW30", "Minecraft 1.21");
        let r2 = s
            .resolve(&proc("javaw.exe", "c:\\jdk\\bin\\javaw.exe"), &[&w2], None)
            .expect("matched");
        assert_eq!((r2.policy, r2.rule), (Policy::Auto, 0));
        // equal specificity → stricter wins, independent of order
        let mut t = RuleSet::new();
        t.add(rule("auto", Policy::Auto, exe("x.exe")))
            .expect("auto");
        t.add(rule("manual", Policy::ManualOnly, exe("x.exe")))
            .expect("manual");
        assert_eq!(
            t.resolve(&proc("x.exe", "c:\\x.exe"), &[], None)
                .expect("m")
                .policy,
            Policy::ManualOnly
        );
    }

    #[test]
    fn dir_matching_respects_boundaries_and_window_fields_need_a_window() {
        let mut s = RuleSet::new();
        s.add(rule(
            "d",
            Policy::Auto,
            Matcher {
                dir: Some("D:/Games/Foo".into()),
                ..Matcher::default()
            },
        ))
        .expect("d");
        assert!(
            s.resolve(&proc("a.exe", "d:\\games\\foo\\bin\\a.exe"), &[], None)
                .is_some()
        );
        assert!(
            s.resolve(&proc("a.exe", "d:\\games\\foobar\\a.exe"), &[], None)
                .is_none()
        );
        let mut t = RuleSet::new();
        t.add(rule(
            "w",
            Policy::Auto,
            Matcher {
                exe_name: Some("a.exe".into()),
                title_prefix: Some("minecraft".into()),
                ..Matcher::default()
            },
        ))
        .expect("w");
        assert!(
            t.resolve(&proc("a.exe", "c:\\a.exe"), &[], None).is_none(),
            "no window → a window rule cannot match"
        );
        let w = win("c", "Minecraft 1.20.4");
        assert!(
            t.resolve(&proc("a.exe", "c:\\a.exe"), &[&w], None)
                .is_some()
        );
    }

    #[test]
    fn parent_rule_and_unknown_path() {
        let mut s = RuleSet::new();
        s.add(rule(
            "p",
            Policy::Auto,
            Matcher {
                exe_name: Some("game.exe".into()),
                parent_exe: Some("Bootstrap.EXE".into()),
                ..Matcher::default()
            },
        ))
        .expect("p");
        let p = ProcessInfo::new(5, 5, 1, "game.exe", None);
        assert!(s.resolve(&p, &[], Some("bootstrap.exe")).is_some());
        assert!(s.resolve(&p, &[], Some("explorer.exe")).is_none());
        assert!(s.resolve(&p, &[], None).is_none());
    }

    #[test]
    fn rule_without_process_identity_is_rejected() {
        let mut s = RuleSet::new();
        let e = s.add(rule(
            "t",
            Policy::Block,
            Matcher {
                title_prefix: Some("secret".into()),
                ..Matcher::default()
            },
        ));
        assert_eq!(e, Err(RuleError::NoProcessIdentity));
        let long = "x".repeat(MAX_FIELD + 1);
        assert_eq!(
            s.add(rule(&long, Policy::Auto, exe("a.exe"))),
            Err(RuleError::FieldTooLong("label"))
        );
    }

    #[test]
    fn text_roundtrip_with_hostile_characters() {
        let mut s = RuleSet::new();
        s.add(rule(
            "line1\nline2 \\ back=slash",
            Policy::VideoOnly,
            Matcher {
                dir: Some("D:\\My Games\\ä ö".into()),
                title_prefix: Some("a=b\r\nc".into()),
                ..Matcher::default()
            },
        ))
        .expect("a");
        s.add(rule("x", Policy::Block, exe("evil.exe"))).expect("b");
        let text = s.to_text();
        let back = RuleSet::from_text(&text).expect("parse");
        assert_eq!(back, s);
        assert_eq!(back.to_text(), text);
    }

    #[test]
    fn malformed_files_are_errors_not_empty_sets() {
        for (text, needle) in [
            ("[rule]\npolicy=auto\nexe_name=a.exe\n", "format"),
            ("format=mf-game-rules/9\n", "unsupported format"),
            (
                "format=mf-game-rules/1\n[rule]\nexe_name=a.exe\n",
                "without policy",
            ),
            (
                "format=mf-game-rules/1\n[rule]\npolicy=maybe\nexe_name=a.exe\n",
                "unknown policy",
            ),
            (
                "format=mf-game-rules/1\n[rule]\npolicy=auto\n",
                "needs exe_path",
            ),
            (
                "format=mf-game-rules/1\n[rule]\npolicy=auto\nexe_name=a.exe\nbogus=1\n",
                "unknown key",
            ),
            (
                "format=mf-game-rules/1\n[rule]\npolicy=auto\nexe_name=a\\q\n",
                "bad escape",
            ),
            ("garbage\n", "key=value"),
        ] {
            let e = RuleSet::from_text(text).expect_err(text).to_string();
            assert!(
                e.contains(needle),
                "'{text}' → '{e}' should mention '{needle}'"
            );
        }
    }

    #[test]
    fn save_is_atomic_and_load_of_missing_file_is_empty() {
        let dir = std::env::temp_dir().join(format!("mf-rules-test-{}", std::process::id()));
        let file = dir.join("sub").join("rules.mfr");
        assert!(RuleSet::load(&file).expect("missing = empty").is_empty());
        let mut s = RuleSet::new();
        s.add(rule("g", Policy::Auto, exe("g.exe"))).expect("g");
        s.save(&file).expect("save");
        assert!(
            !dir.join("sub").join("rules.mfr.tmp").exists(),
            "temporary file replaced"
        );
        assert_eq!(RuleSet::load(&file).expect("load"), s);
        std::fs::write(
            &file,
            "format=mf-game-rules/1\n[rule]\npolicy=zzz\nexe_name=a\n",
        )
        .expect("corrupt");
        assert!(
            RuleSet::load(&file).is_err(),
            "a corrupt file must not load as an empty set"
        );
        // cleanup: only the directory this test created (checked by prefix)
        assert!(dir.starts_with(std::env::temp_dir()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
