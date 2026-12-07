//! Typed filter rules of smart collections (Task 023, REQ-LIB-26 / FILTER-LOGIC-01).
//!
//! A [`Rule`] is a small tree: `All` (AND), `Any` (OR), `Not` and typed leaf conditions ([`Cond`]). There is **no raw SQL anywhere**: a rule is
//! validated against fixed limits and compiled into a parameterised `WHERE` fragment over the existing index (`clips c`, `user_data u`); every value
//! travels as a bound parameter, every column name comes from a closed enum.
//!
//! # Semantics (the contract the tests pin down)
//! * Every leaf is **two-valued**: `COALESCE(<comparison>, 0)`. A comparison against an unknown property (SQL `NULL`) is simply *false*, and therefore
//!   `Not(<comparison>)` over an unknown property is *true* (e.g. `NOT game = X` matches clips without game information). Use the explicit
//!   presence conditions ([`Cond::Present`]) to ask "has / has no value". Zero is a value: `duration = 0` is not "missing".
//! * `All([])` (empty AND) is true and matches every clip; `Any([])` (empty OR) is false and matches no clip. The UI says so out loud.
//! * Text comparison is case-insensitive through [`fold`] (Rust `to_lowercase`, full Unicode; SQLite `NOCASE` would only fold ASCII).
//! * Sizes are stored in **bytes**. The UI offers MB (10^6) and MiB (2^20) as separate units and converts when the value is entered.
//! * Dates compare Unix milliseconds. Absolute dates are civil dates (`YYYY-MM-DD`) resolved at query time to the local midnight using the UTC offset of
//!   the machine at that moment (around a daylight-saving change a boundary can be off by that hour; documented). "Last N days" is **relative**: it is
//!   stored as N and resolved on every evaluation (N calendar days ending today, i.e. from the local midnight of today − (N−1) days), never frozen into
//!   a fixed interval.
//! * Tags and collections are referenced by their stable numeric id, so renaming does not change a rule. A rule that refers to a tag or collection that
//!   no longer exists is **invalid** ([`RuleError::Dangling`], found with `Reader::rule_problems`): it shows no clips and the UI explains why; the
//!   condition is never dropped, so the result can never silently grow.
//! * Limits: depth ≤ [`MAX_DEPTH`], conditions ≤ [`MAX_CONDS`], encoded size ≤ [`MAX_ENCODED`] bytes, text ≤ [`MAX_TEXT`] characters, ≤ [`MAX_IDS`]
//!   ids per tag condition.
//!
//! The stored text form is a compact, versioned, escape-safe grammar (`all(game:is:Foo,not(fav:is:1))`); a text that does not parse is an error, never a
//! partial rule.

use rusqlite::types::Value;
use std::fmt::Write as _;

/// Deepest nesting of groups.
pub const MAX_DEPTH: usize = 4;
/// Most leaf conditions in one rule.
pub const MAX_CONDS: usize = 32;
/// Longest encoded rule in bytes.
pub const MAX_ENCODED: usize = 4096;
/// Longest text value in characters.
pub const MAX_TEXT: usize = 200;
/// Most ids in one tag condition.
pub const MAX_IDS: usize = 32;
/// Most days in a relative period.
pub const MAX_DAYS: u32 = 3650;

const DAY_MS: i64 = 86_400_000;

/// Case folding used for every text comparison (Unicode aware).
#[must_use]
pub fn fold(s: &str) -> String {
    s.to_lowercase()
}

/// Everything wrong with a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleError {
    /// The text does not follow the grammar (position, reason).
    Syntax(usize, String),
    /// A limit was exceeded.
    Limit(String),
    /// A value is not acceptable (empty text, bad date, number out of range, ...).
    Value(String),
    /// The rule refers to a tag or collection that does not exist (kind, id).
    Dangling(&'static str, i64),
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax(p, m) => write!(f, "niepoprawny zapis reguły (pozycja {p}): {m}"),
            Self::Limit(m) | Self::Value(m) => f.write_str(m),
            Self::Dangling(k, id) => write!(
                f,
                "reguła odwołuje się do nieistniejącego elementu ({k} #{id}); popraw regułę"
            ),
        }
    }
}

impl std::error::Error for RuleError {}

/// Text properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextProp {
    /// Game.
    Game,
    /// File name.
    Name,
    /// The user's note.
    Note,
    /// Video codec.
    Codec,
    /// Container.
    Container,
}

/// Text comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextOp {
    /// Equal (case-insensitive).
    Is,
    /// Contains (case-insensitive).
    Has,
}

/// Properties whose presence can be asked for explicitly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentProp {
    /// A game is known.
    Game,
    /// The user wrote a note.
    Note,
    /// Video codec known.
    Codec,
    /// Container known.
    Container,
    /// The recorder wrote a recording date.
    RecordedDate,
    /// Duration known.
    Duration,
    /// Width and height known.
    Resolution,
    /// Frame rate known.
    Fps,
}

/// Numeric properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumProp {
    /// File size in bytes.
    Size,
    /// Duration in milliseconds.
    Duration,
    /// Width in pixels.
    Width,
    /// Height in pixels.
    Height,
    /// Frame rate × 1000.
    Fps,
}

/// Numeric comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmpOp {
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `=`
    Eq,
    /// `>=`
    Ge,
    /// `>`
    Gt,
}

/// Date properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateProp {
    /// Recording date written by the recorder (may be unknown).
    Recorded,
    /// File modification date.
    File,
    /// When the library first saw the file.
    Added,
}

/// A calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Civil {
    /// Year.
    pub y: i32,
    /// Month 1..=12.
    pub m: u8,
    /// Day 1..=31.
    pub d: u8,
}

impl Civil {
    /// Days since 1970-01-01 (proleptic Gregorian).
    #[must_use]
    pub fn days(self) -> i64 {
        let y = i64::from(self.y) - i64::from(self.m <= 2);
        let era = y.div_euclid(400);
        let yoe = y.rem_euclid(400);
        let mp = (i64::from(self.m) + 9) % 12;
        let doy = (153 * mp + 2) / 5 + i64::from(self.d) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    /// The date of a day number (inverse of [`Civil::days`]).
    #[must_use]
    pub fn from_days(z: i64) -> Self {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + i64::from(m <= 2);
        Self {
            y: i32::try_from(y).unwrap_or(0),
            m: u8::try_from(m).unwrap_or(1),
            d: u8::try_from(d).unwrap_or(1),
        }
    }

    /// Parses `YYYY-MM-DD` (a real calendar date, years 1970..=2200).
    ///
    /// # Errors
    /// `Value` for anything else.
    pub fn parse(s: &str) -> Result<Self, RuleError> {
        let bad = || RuleError::Value(format!("niepoprawna data „{s}” (oczekiwano RRRR-MM-DD)"));
        let mut it = s.split('-');
        let (Some(y), Some(m), Some(d), None) = (it.next(), it.next(), it.next(), it.next()) else {
            return Err(bad());
        };
        if y.len() != 4 || m.len() != 2 || d.len() != 2 {
            return Err(bad());
        }
        let c = Self {
            y: y.parse().map_err(|_| bad())?,
            m: m.parse().map_err(|_| bad())?,
            d: d.parse().map_err(|_| bad())?,
        };
        if !(1970..=2200).contains(&c.y) || Self::from_days(c.days()) != c {
            return Err(bad());
        }
        Ok(c)
    }
}

impl std::fmt::Display for Civil {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }
}

/// When a date condition is true.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateSpec {
    /// Strictly before the local midnight that starts this day.
    Before(Civil),
    /// From the local midnight that starts this day (inclusive).
    From(Civil),
    /// During this local day.
    On(Civil),
    /// During the last N calendar days including today (relative, resolved at every evaluation).
    LastDays(u32),
}

/// How a tag condition combines its ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagMode {
    /// The clip carries ALL of these tags.
    All,
    /// The clip carries ANY of these tags.
    Any,
    /// The clip carries no tag at all (ids ignored).
    None,
    /// The clip carries at least one tag, whichever (ids ignored).
    Some,
}

/// A leaf condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cond {
    /// Text comparison.
    Text(TextProp, TextOp, String),
    /// Explicit presence (`true`) or absence (`false`) of a value.
    Present(PresentProp, bool),
    /// Numeric comparison.
    Num(NumProp, CmpOp, i64),
    /// Date condition.
    Date(DateProp, DateSpec),
    /// Favourite or not.
    Favorite(bool),
    /// Tags (ids).
    Tags(TagMode, Vec<i64>),
    /// Member of a manual collection (id).
    InCollection(i64),
    /// Source file available (`true`) or missing/unavailable (`false`).
    Available(bool),
    /// An unfinished edit description exists (`true`) or not (`false`).
    HasProject(bool),
}

/// A rule tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rule {
    /// All children (AND).
    All(Vec<Rule>),
    /// Any child (OR).
    Any(Vec<Rule>),
    /// Negation.
    Not(Box<Rule>),
    /// A leaf.
    Cond(Cond),
}

/// What the compiler needs to know about "now".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleEnv {
    /// Current time, Unix ms.
    pub now_ms: i64,
    /// Offset of local time from UTC in minutes (positive east of Greenwich).
    pub utc_offset_min: i32,
}

impl RuleEnv {
    /// Unix ms of the local midnight that starts `day` (days since the epoch, local calendar).
    #[must_use]
    pub fn midnight_ms(&self, day: i64) -> i64 {
        day * DAY_MS - i64::from(self.utc_offset_min) * 60_000
    }
    /// Day number (local calendar) of `now`.
    #[must_use]
    pub fn today(&self) -> i64 {
        (self.now_ms + i64::from(self.utc_offset_min) * 60_000).div_euclid(DAY_MS)
    }
}

/// A compiled rule: a `WHERE` fragment (boolean expression) and its parameters.
#[derive(Debug, Clone, PartialEq)]
pub struct Compiled {
    /// SQL boolean expression over aliases `c` (clips) and `u` (user_data, LEFT JOINed by the caller).
    pub sql: String,
    /// Bound parameters in order of the `?` marks.
    pub params: Vec<Value>,
    /// The expression reads `u.*` (the caller must join `user_data`).
    pub uses_user: bool,
}

impl Rule {
    /// The neutral rule: matches every clip.
    #[must_use]
    pub fn everything() -> Self {
        Self::All(Vec::new())
    }

    /// Number of leaf conditions.
    #[must_use]
    pub fn cond_count(&self) -> usize {
        match self {
            Self::All(v) | Self::Any(v) => v.iter().map(Self::cond_count).sum(),
            Self::Not(r) => r.cond_count(),
            Self::Cond(_) => 1,
        }
    }

    fn depth(&self) -> usize {
        match self {
            Self::All(v) | Self::Any(v) => 1 + v.iter().map(Self::depth).max().unwrap_or(0),
            Self::Not(r) => 1 + r.depth(),
            Self::Cond(_) => 0,
        }
    }

    /// Tag ids the rule refers to.
    #[must_use]
    pub fn tag_ids(&self) -> Vec<i64> {
        let mut out = Vec::new();
        self.walk(&mut |c| {
            if let Cond::Tags(_, ids) = c {
                out.extend(ids.iter().copied());
            }
        });
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Collection ids the rule refers to.
    #[must_use]
    pub fn collection_ids(&self) -> Vec<i64> {
        let mut out = Vec::new();
        self.walk(&mut |c| {
            if let Cond::InCollection(id) = c {
                out.push(*id);
            }
        });
        out.sort_unstable();
        out.dedup();
        out
    }

    fn walk(&self, f: &mut dyn FnMut(&Cond)) {
        match self {
            Self::All(v) | Self::Any(v) => v.iter().for_each(|r| r.walk(f)),
            Self::Not(r) => r.walk(f),
            Self::Cond(c) => f(c),
        }
    }

    /// Checks limits and values.
    ///
    /// # Errors
    /// `Limit` / `Value`.
    pub fn validate(&self) -> Result<(), RuleError> {
        if self.depth() > MAX_DEPTH {
            return Err(RuleError::Limit(format!(
                "reguła jest zbyt zagnieżdżona (najwyżej {MAX_DEPTH} poziomów grup)"
            )));
        }
        if self.cond_count() > MAX_CONDS {
            return Err(RuleError::Limit(format!(
                "reguła ma zbyt wiele warunków (najwyżej {MAX_CONDS})"
            )));
        }
        let mut first: Option<RuleError> = None;
        self.walk(&mut |c| {
            if first.is_none()
                && let Err(e) = c.validate()
            {
                first = Some(e);
            }
        });
        if let Some(e) = first {
            return Err(e);
        }
        if self.encode().len() > MAX_ENCODED {
            return Err(RuleError::Limit(format!(
                "zapis reguły jest zbyt długi (najwyżej {MAX_ENCODED} bajtów)"
            )));
        }
        Ok(())
    }

    /// Validates and compiles the rule to a parameterised boolean expression.
    ///
    /// # Errors
    /// Anything [`Rule::validate`] reports.
    pub fn compile(&self, env: &RuleEnv) -> Result<Compiled, RuleError> {
        self.validate()?;
        let mut out = Compiled {
            sql: String::new(),
            params: Vec::new(),
            uses_user: false,
        };
        self.emit(env, &mut out);
        Ok(out)
    }

    fn emit(&self, env: &RuleEnv, out: &mut Compiled) {
        match self {
            Self::All(v) | Self::Any(v) => {
                let (join, empty) = if matches!(self, Self::All(_)) {
                    (" AND ", "1")
                } else {
                    (" OR ", "0")
                };
                if v.is_empty() {
                    out.sql.push_str(empty);
                } else {
                    out.sql.push('(');
                    for (i, r) in v.iter().enumerate() {
                        if i > 0 {
                            out.sql.push_str(join);
                        }
                        r.emit(env, out);
                    }
                    out.sql.push(')');
                }
            }
            Self::Not(r) => {
                out.sql.push_str("(NOT ");
                r.emit(env, out);
                out.sql.push(')');
            }
            Self::Cond(c) => c.emit(env, out),
        }
    }

    /// Compact text form (stable, versioned by the view format; see the module documentation).
    #[must_use]
    pub fn encode(&self) -> String {
        let mut s = String::new();
        self.write(&mut s);
        s
    }

    fn write(&self, s: &mut String) {
        match self {
            Self::All(v) | Self::Any(v) => {
                s.push_str(if matches!(self, Self::All(_)) {
                    "all("
                } else {
                    "any("
                });
                for (i, r) in v.iter().enumerate() {
                    if i > 0 {
                        s.push(',');
                    }
                    r.write(s);
                }
                s.push(')');
            }
            Self::Not(r) => {
                s.push_str("not(");
                r.write(s);
                s.push(')');
            }
            Self::Cond(c) => c.write(s),
        }
    }

    /// Parses the text form (any failure is an error; nothing is guessed).
    ///
    /// # Errors
    /// `Syntax`, `Limit`, `Value`.
    pub fn decode(text: &str) -> Result<Self, RuleError> {
        if text.len() > MAX_ENCODED {
            return Err(RuleError::Limit("zapis reguły jest zbyt długi".into()));
        }
        let mut p = Parser {
            b: text.as_bytes(),
            i: 0,
            text,
        };
        let r = p.rule(0)?;
        if p.i != p.b.len() {
            return Err(RuleError::Syntax(p.i, "nadmiarowe znaki na końcu".into()));
        }
        r.validate()?;
        Ok(r)
    }
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '%' | ',' | '(' | ')' | ':' | '|' | '\n' | '\r' | ';' => {
                let _ = write!(o, "%{:02X}", u32::from(ch));
            }
            c => o.push(c),
        }
    }
    o
}

fn unesc(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn cmp_id(o: CmpOp) -> &'static str {
    match o {
        CmpOp::Lt => "lt",
        CmpOp::Le => "le",
        CmpOp::Eq => "eq",
        CmpOp::Ge => "ge",
        CmpOp::Gt => "gt",
    }
}

fn cmp_sql(o: CmpOp) -> &'static str {
    match o {
        CmpOp::Lt => "<",
        CmpOp::Le => "<=",
        CmpOp::Eq => "=",
        CmpOp::Ge => ">=",
        CmpOp::Gt => ">",
    }
}

fn cmp_from(s: &str) -> Option<CmpOp> {
    Some(match s {
        "lt" => CmpOp::Lt,
        "le" => CmpOp::Le,
        "eq" => CmpOp::Eq,
        "ge" => CmpOp::Ge,
        "gt" => CmpOp::Gt,
        _ => return None,
    })
}

fn text_key(p: TextProp) -> &'static str {
    match p {
        TextProp::Game => "game",
        TextProp::Name => "name",
        TextProp::Note => "note",
        TextProp::Codec => "codec",
        TextProp::Container => "container",
    }
}

fn text_col(p: TextProp) -> &'static str {
    match p {
        TextProp::Game => "c.game",
        TextProp::Name => "c.file_name",
        TextProp::Note => "u.note",
        TextProp::Codec => "c.video_codec",
        TextProp::Container => "c.container",
    }
}

fn present_key(p: PresentProp) -> &'static str {
    match p {
        PresentProp::Game => "game",
        PresentProp::Note => "note",
        PresentProp::Codec => "codec",
        PresentProp::Container => "container",
        PresentProp::RecordedDate => "rec",
        PresentProp::Duration => "dur",
        PresentProp::Resolution => "res",
        PresentProp::Fps => "fps",
    }
}

fn present_sql(p: PresentProp) -> &'static str {
    match p {
        PresentProp::Game => "(c.game IS NOT NULL AND c.game <> '')",
        PresentProp::Note => "(u.note IS NOT NULL AND u.note <> '')",
        PresentProp::Codec => "c.video_codec IS NOT NULL",
        PresentProp::Container => "c.container IS NOT NULL",
        PresentProp::RecordedDate => "c.recorded_ms IS NOT NULL",
        PresentProp::Duration => "c.duration_ms IS NOT NULL",
        PresentProp::Resolution => "(c.width IS NOT NULL AND c.height IS NOT NULL)",
        PresentProp::Fps => "c.fps_milli IS NOT NULL",
    }
}

fn present_from(k: &str) -> Option<PresentProp> {
    Some(match k {
        "game" => PresentProp::Game,
        "note" => PresentProp::Note,
        "codec" => PresentProp::Codec,
        "container" => PresentProp::Container,
        "rec" => PresentProp::RecordedDate,
        "dur" => PresentProp::Duration,
        "res" => PresentProp::Resolution,
        "fps" => PresentProp::Fps,
        _ => return None,
    })
}

fn num_key(p: NumProp) -> &'static str {
    match p {
        NumProp::Size => "size",
        NumProp::Duration => "dur",
        NumProp::Width => "width",
        NumProp::Height => "height",
        NumProp::Fps => "fps",
    }
}

fn num_col(p: NumProp) -> &'static str {
    match p {
        NumProp::Size => "c.size_bytes",
        NumProp::Duration => "c.duration_ms",
        NumProp::Width => "c.width",
        NumProp::Height => "c.height",
        NumProp::Fps => "c.fps_milli",
    }
}

fn num_from(k: &str) -> Option<NumProp> {
    Some(match k {
        "size" => NumProp::Size,
        "dur" => NumProp::Duration,
        "width" => NumProp::Width,
        "height" => NumProp::Height,
        "fps" => NumProp::Fps,
        _ => return None,
    })
}

fn date_key(p: DateProp) -> &'static str {
    match p {
        DateProp::Recorded => "rec",
        DateProp::File => "file",
        DateProp::Added => "added",
    }
}

fn date_col(p: DateProp) -> &'static str {
    match p {
        DateProp::Recorded => "c.recorded_ms",
        DateProp::File => "c.modified_ms",
        DateProp::Added => "c.first_seen_ms",
    }
}

fn bool_arg(b: bool) -> &'static str {
    if b { "1" } else { "0" }
}

fn ids_text(ids: &[i64]) -> String {
    ids.iter().map(i64::to_string).collect::<Vec<_>>().join("|")
}

impl Cond {
    fn validate(&self) -> Result<(), RuleError> {
        match self {
            Self::Text(_, _, v) => {
                if v.trim().is_empty() {
                    return Err(RuleError::Value(
                        "wartość tekstowa warunku nie może być pusta".into(),
                    ));
                }
                if v.chars().count() > MAX_TEXT {
                    return Err(RuleError::Limit(format!(
                        "wartość tekstowa jest zbyt długa (najwyżej {MAX_TEXT} znaków)"
                    )));
                }
            }
            Self::Num(p, _, v) => {
                if *v < 0 {
                    return Err(RuleError::Value(
                        "wartość liczbowa nie może być ujemna".into(),
                    ));
                }
                let _ = p;
            }
            Self::Date(_, DateSpec::LastDays(n)) if !(1..=MAX_DAYS).contains(n) => {
                return Err(RuleError::Value(format!(
                    "liczba dni musi mieścić się w zakresie 1..{MAX_DAYS}"
                )));
            }
            Self::Tags(mode, ids) => {
                if matches!(mode, TagMode::All | TagMode::Any) && ids.is_empty() {
                    return Err(RuleError::Value("wybierz co najmniej jeden tag".into()));
                }
                if ids.len() > MAX_IDS {
                    return Err(RuleError::Limit(format!(
                        "zbyt wiele tagów w jednym warunku (najwyżej {MAX_IDS})"
                    )));
                }
                if ids.iter().any(|i| *i <= 0) {
                    return Err(RuleError::Value("niepoprawny identyfikator tagu".into()));
                }
            }
            Self::InCollection(id) if *id <= 0 => {
                return Err(RuleError::Value(
                    "niepoprawny identyfikator kolekcji".into(),
                ));
            }
            _ => {}
        }
        Ok(())
    }

    fn emit(&self, env: &RuleEnv, out: &mut Compiled) {
        match self {
            Self::Text(p, op, v) => {
                if *p == TextProp::Note {
                    out.uses_user = true;
                }
                let col = text_col(*p);
                match op {
                    TextOp::Is => {
                        let _ = write!(out.sql, "COALESCE(mf_fold({col}) = ?, 0)");
                        out.params.push(Value::Text(fold(v.trim())));
                    }
                    TextOp::Has => {
                        let _ = write!(out.sql, "COALESCE(mf_fold({col}) LIKE ? ESCAPE '\\', 0)");
                        out.params
                            .push(Value::Text(format!("%{}%", like_escape(&fold(v.trim())))));
                    }
                }
            }
            Self::Present(p, yes) => {
                if *p == PresentProp::Note {
                    out.uses_user = true;
                }
                let e = present_sql(*p);
                if *yes {
                    let _ = write!(out.sql, "({e})");
                } else {
                    let _ = write!(out.sql, "(NOT {e})");
                }
            }
            Self::Num(p, op, v) => {
                let _ = write!(out.sql, "COALESCE({} {} ?, 0)", num_col(*p), cmp_sql(*op));
                out.params.push(Value::Integer(*v));
            }
            Self::Date(p, spec) => {
                let col = date_col(*p);
                let today = env.today();
                match spec {
                    DateSpec::Before(c) => {
                        let _ = write!(out.sql, "COALESCE({col} < ?, 0)");
                        out.params.push(Value::Integer(env.midnight_ms(c.days())));
                    }
                    DateSpec::From(c) => {
                        let _ = write!(out.sql, "COALESCE({col} >= ?, 0)");
                        out.params.push(Value::Integer(env.midnight_ms(c.days())));
                    }
                    DateSpec::On(c) => {
                        let _ = write!(out.sql, "COALESCE({col} >= ? AND {col} < ?, 0)");
                        out.params.push(Value::Integer(env.midnight_ms(c.days())));
                        out.params
                            .push(Value::Integer(env.midnight_ms(c.days() + 1)));
                    }
                    DateSpec::LastDays(n) => {
                        let _ = write!(out.sql, "COALESCE({col} >= ?, 0)");
                        out.params
                            .push(Value::Integer(env.midnight_ms(today - i64::from(*n) + 1)));
                    }
                }
            }
            Self::Favorite(yes) => {
                out.uses_user = true;
                let _ = write!(out.sql, "(COALESCE(u.favorite, 0) = {})", i64::from(*yes));
            }
            Self::Tags(mode, ids) => match mode {
                TagMode::None => out.sql.push_str(
                    "(NOT EXISTS (SELECT 1 FROM clip_tags t WHERE t.identity = c.identity))",
                ),
                TagMode::Some => out
                    .sql
                    .push_str("EXISTS (SELECT 1 FROM clip_tags t WHERE t.identity = c.identity)"),
                TagMode::Any => {
                    let marks = vec!["?"; ids.len()].join(",");
                    let _ = write!(
                        out.sql,
                        "EXISTS (SELECT 1 FROM clip_tags t WHERE t.identity = c.identity AND t.tag_id IN ({marks}))"
                    );
                    out.params.extend(ids.iter().map(|i| Value::Integer(*i)));
                }
                TagMode::All => {
                    out.sql.push('(');
                    for (i, id) in ids.iter().enumerate() {
                        if i > 0 {
                            out.sql.push_str(" AND ");
                        }
                        out.sql.push_str(
                            "EXISTS (SELECT 1 FROM clip_tags t WHERE t.identity = c.identity AND t.tag_id = ?)",
                        );
                        out.params.push(Value::Integer(*id));
                    }
                    out.sql.push(')');
                }
            },
            Self::InCollection(id) => {
                out.sql.push_str(
                    "EXISTS (SELECT 1 FROM collection_clips m WHERE m.identity = c.identity AND m.collection_id = ?)",
                );
                out.params.push(Value::Integer(*id));
            }
            Self::Available(yes) => {
                let _ = write!(
                    out.sql,
                    "(c.availability {} 1)",
                    if *yes { "=" } else { "<>" }
                );
            }
            Self::HasProject(yes) => {
                let e = "EXISTS (SELECT 1 FROM edit_projects e WHERE e.identity = c.identity AND e.state = 0)";
                if *yes {
                    out.sql.push_str(e);
                } else {
                    let _ = write!(out.sql, "(NOT {e})");
                }
            }
        }
    }

    fn write(&self, s: &mut String) {
        match self {
            Self::Text(p, op, v) => {
                let _ = write!(
                    s,
                    "{}:{}:{}",
                    text_key(*p),
                    if *op == TextOp::Is { "is" } else { "has" },
                    esc(v)
                );
            }
            Self::Present(p, yes) => {
                let _ = write!(s, "{}:set:{}", present_key(*p), bool_arg(*yes));
            }
            Self::Num(p, op, v) => {
                let _ = write!(s, "{}:{}:{v}", num_key(*p), cmp_id(*op));
            }
            Self::Date(p, spec) => {
                let k = date_key(*p);
                match spec {
                    DateSpec::Before(c) => {
                        let _ = write!(s, "{k}:before:{c}");
                    }
                    DateSpec::From(c) => {
                        let _ = write!(s, "{k}:from:{c}");
                    }
                    DateSpec::On(c) => {
                        let _ = write!(s, "{k}:on:{c}");
                    }
                    DateSpec::LastDays(n) => {
                        let _ = write!(s, "{k}:last:{n}");
                    }
                }
            }
            Self::Favorite(b) => {
                let _ = write!(s, "fav:is:{}", bool_arg(*b));
            }
            Self::Tags(mode, ids) => {
                let m = match mode {
                    TagMode::All => "all",
                    TagMode::Any => "any",
                    TagMode::None => "none",
                    TagMode::Some => "some",
                };
                let _ = write!(s, "tag:{m}:{}", ids_text(ids));
            }
            Self::InCollection(id) => {
                let _ = write!(s, "col:in:{id}");
            }
            Self::Available(b) => {
                let _ = write!(s, "avail:is:{}", bool_arg(*b));
            }
            Self::HasProject(b) => {
                let _ = write!(s, "proj:is:{}", bool_arg(*b));
            }
        }
    }
}

fn like_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for ch in s.chars() {
        if matches!(ch, '%' | '_' | '\\') {
            o.push('\\');
        }
        o.push(ch);
    }
    o
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    text: &'a str,
}

impl Parser<'_> {
    fn err<T>(&self, m: &str) -> Result<T, RuleError> {
        Err(RuleError::Syntax(self.i, m.into()))
    }

    fn eat(&mut self, lit: &str) -> bool {
        if self.text[self.i..].starts_with(lit) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn rule(&mut self, depth: usize) -> Result<Rule, RuleError> {
        if depth > MAX_DEPTH + 1 {
            return Err(RuleError::Limit("reguła jest zbyt zagnieżdżona".into()));
        }
        if self.eat("all(") {
            return Ok(Rule::All(self.list(depth)?));
        }
        if self.eat("any(") {
            return Ok(Rule::Any(self.list(depth)?));
        }
        if self.eat("not(") {
            let r = self.rule(depth + 1)?;
            if !self.eat(")") {
                return self.err("oczekiwano )");
            }
            return Ok(Rule::Not(Box::new(r)));
        }
        self.cond()
    }

    fn list(&mut self, depth: usize) -> Result<Vec<Rule>, RuleError> {
        let mut v = Vec::new();
        if self.eat(")") {
            return Ok(v);
        }
        loop {
            v.push(self.rule(depth + 1)?);
            if self.eat(",") {
                continue;
            }
            if self.eat(")") {
                return Ok(v);
            }
            return self.err("oczekiwano , lub )");
        }
    }

    fn token(&mut self) -> &str {
        let start = self.i;
        while self.i < self.b.len() && !matches!(self.b[self.i], b':' | b',' | b'(' | b')') {
            self.i += 1;
        }
        &self.text[start..self.i]
    }

    fn cond(&mut self) -> Result<Rule, RuleError> {
        let key = self.token().to_string();
        if !self.eat(":") {
            return self.err("oczekiwano :");
        }
        let op = self.token().to_string();
        if !self.eat(":") {
            return self.err("oczekiwano :");
        }
        let arg = self.token().to_string();
        let c = build_cond(&key, &op, &arg).map_err(|m| RuleError::Syntax(self.i, m))?;
        Ok(Rule::Cond(c))
    }
}

fn parse_bool(a: &str) -> Result<bool, String> {
    match a {
        "1" => Ok(true),
        "0" => Ok(false),
        _ => Err(format!("oczekiwano 1 lub 0, jest „{a}”")),
    }
}

fn parse_i64(a: &str) -> Result<i64, String> {
    a.parse::<i64>()
        .map_err(|_| format!("niepoprawna liczba „{a}”"))
}

fn build_cond(key: &str, op: &str, arg: &str) -> Result<Cond, String> {
    let text_prop = match key {
        "game" => Some(TextProp::Game),
        "name" => Some(TextProp::Name),
        "note" => Some(TextProp::Note),
        "codec" => Some(TextProp::Codec),
        "container" => Some(TextProp::Container),
        _ => None,
    };
    if op == "set" {
        let p = present_from(key).ok_or_else(|| format!("nieznana właściwość „{key}”"))?;
        return Ok(Cond::Present(p, parse_bool(arg)?));
    }
    if let Some(p) = text_prop {
        let o = match op {
            "is" => TextOp::Is,
            "has" => TextOp::Has,
            _ => return Err(format!("niedozwolony operator „{op}” dla „{key}”")),
        };
        return Ok(Cond::Text(p, o, unesc(arg)));
    }
    if let Some(p) = num_from(key) {
        let o = cmp_from(op).ok_or_else(|| format!("niedozwolony operator „{op}” dla „{key}”"))?;
        return Ok(Cond::Num(p, o, parse_i64(arg)?));
    }
    let date_prop = match key {
        "rec" => Some(DateProp::Recorded),
        "file" => Some(DateProp::File),
        "added" => Some(DateProp::Added),
        _ => None,
    };
    if let Some(p) = date_prop {
        let spec = match op {
            "before" => DateSpec::Before(Civil::parse(arg).map_err(|e| e.to_string())?),
            "from" => DateSpec::From(Civil::parse(arg).map_err(|e| e.to_string())?),
            "on" => DateSpec::On(Civil::parse(arg).map_err(|e| e.to_string())?),
            "last" => DateSpec::LastDays(
                arg.parse::<u32>()
                    .map_err(|_| format!("niepoprawna liczba dni „{arg}”"))?,
            ),
            _ => return Err(format!("niedozwolony operator „{op}” dla „{key}”")),
        };
        return Ok(Cond::Date(p, spec));
    }
    match (key, op) {
        ("fav", "is") => Ok(Cond::Favorite(parse_bool(arg)?)),
        ("avail", "is") => Ok(Cond::Available(parse_bool(arg)?)),
        ("proj", "is") => Ok(Cond::HasProject(parse_bool(arg)?)),
        ("col", "in") => Ok(Cond::InCollection(parse_i64(arg)?)),
        ("tag", m @ ("all" | "any" | "none" | "some")) => {
            let ids = if arg.is_empty() {
                Vec::new()
            } else {
                arg.split('|')
                    .map(parse_i64)
                    .collect::<Result<Vec<_>, _>>()?
            };
            let mode = match m {
                "all" => TagMode::All,
                "any" => TagMode::Any,
                "none" => TagMode::None,
                _ => TagMode::Some,
            };
            Ok(Cond::Tags(mode, ids))
        }
        _ => Err(format!("nieznany warunek „{key}:{op}”")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> RuleEnv {
        RuleEnv {
            now_ms: 1_700_000_000_000,
            utc_offset_min: 60,
        }
    }

    fn sample() -> Rule {
        Rule::All(vec![
            Rule::Cond(Cond::Text(TextProp::Game, TextOp::Is, "Delta Force".into())),
            Rule::Cond(Cond::Num(NumProp::Size, CmpOp::Le, 100_000_000)),
            Rule::Any(vec![
                Rule::Cond(Cond::Favorite(true)),
                Rule::Cond(Cond::Tags(TagMode::Any, vec![3, 9])),
            ]),
            Rule::Not(Box::new(Rule::Cond(Cond::Present(
                PresentProp::Note,
                false,
            )))),
        ])
    }

    #[test]
    fn encode_decode_round_trip_keeps_every_condition() {
        let r = sample();
        let t = r.encode();
        assert_eq!(Rule::decode(&t).unwrap(), r);
        let tricky = Rule::Cond(Cond::Text(
            TextProp::Name,
            TextOp::Has,
            "a:b,c(d)e|f%g;h\ni Łódź".into(),
        ));
        assert_eq!(Rule::decode(&tricky.encode()).unwrap(), tricky);
    }

    #[test]
    fn every_condition_kind_round_trips() {
        let c = Civil::parse("2026-12-07").unwrap();
        let all = Rule::All(vec![
            Rule::Cond(Cond::Present(PresentProp::RecordedDate, true)),
            Rule::Cond(Cond::Num(NumProp::Duration, CmpOp::Gt, 0)),
            Rule::Cond(Cond::Num(NumProp::Fps, CmpOp::Eq, 60_000)),
            Rule::Cond(Cond::Date(DateProp::Recorded, DateSpec::Before(c))),
            Rule::Cond(Cond::Date(DateProp::File, DateSpec::From(c))),
            Rule::Cond(Cond::Date(DateProp::Added, DateSpec::On(c))),
            Rule::Cond(Cond::Date(DateProp::File, DateSpec::LastDays(7))),
            Rule::Cond(Cond::Tags(TagMode::All, vec![1, 2])),
            Rule::Cond(Cond::Tags(TagMode::None, vec![])),
            Rule::Cond(Cond::Tags(TagMode::Some, vec![])),
            Rule::Cond(Cond::InCollection(4)),
            Rule::Cond(Cond::Available(false)),
            Rule::Cond(Cond::HasProject(true)),
            Rule::Cond(Cond::Text(TextProp::Codec, TextOp::Is, "h264".into())),
        ]);
        assert_eq!(Rule::decode(&all.encode()).unwrap(), all);
    }

    #[test]
    fn malformed_text_is_an_error_never_a_partial_rule() {
        for bad in [
            "",
            "all(",
            "all(game:is:x",
            "all(game:is:x))",
            "game:is",
            "game:lt:5",
            "size:has:5",
            "size:le:abc",
            "fav:is:2",
            "unknown:is:1",
            "rec:on:2026-02-30",
            "rec:last:0",
            "tag:any:",
            "tag:any:1|x",
            "not()",
            "all(game:is:x,)",
            "raw:SELECT 1",
        ] {
            assert!(Rule::decode(bad).is_err(), "must reject {bad:?}");
        }
    }

    #[test]
    fn limits_depth_conditions_text_and_size() {
        let mut deep = Rule::Cond(Cond::Favorite(true));
        for _ in 0..(MAX_DEPTH + 1) {
            deep = Rule::All(vec![deep]);
        }
        assert!(matches!(deep.validate(), Err(RuleError::Limit(_))));
        assert!(Rule::decode(&deep.encode()).is_err());
        let ok_depth = Rule::All(vec![Rule::Any(vec![Rule::Not(Box::new(Rule::Cond(
            Cond::Favorite(true),
        )))])]);
        assert!(ok_depth.validate().is_ok());
        let many = Rule::All(vec![Rule::Cond(Cond::Favorite(true)); MAX_CONDS + 1]);
        assert!(matches!(many.validate(), Err(RuleError::Limit(_))));
        let long = Rule::Cond(Cond::Text(
            TextProp::Name,
            TextOp::Has,
            "x".repeat(MAX_TEXT + 1),
        ));
        assert!(matches!(long.validate(), Err(RuleError::Limit(_))));
        let empty_text = Rule::Cond(Cond::Text(TextProp::Name, TextOp::Has, "  ".into()));
        assert!(matches!(empty_text.validate(), Err(RuleError::Value(_))));
        let too_many_ids = Rule::Cond(Cond::Tags(TagMode::Any, (1..=33).collect()));
        assert!(matches!(too_many_ids.validate(), Err(RuleError::Limit(_))));
        let neg = Rule::Cond(Cond::Num(NumProp::Size, CmpOp::Le, -1));
        assert!(neg.validate().is_err());
        let huge = "x".repeat(MAX_ENCODED + 1);
        assert!(matches!(Rule::decode(&huge), Err(RuleError::Limit(_))));
    }

    #[test]
    fn compiled_sql_has_no_user_text_and_one_parameter_per_value() {
        let c = sample().compile(&env()).unwrap();
        assert!(
            !c.sql.contains("Delta"),
            "values travel as parameters: {}",
            c.sql
        );
        assert_eq!(c.sql.matches('?').count(), c.params.len());
        assert!(c.uses_user);
        let injection = Rule::Cond(Cond::Text(
            TextProp::Game,
            TextOp::Is,
            "x'); DROP TABLE clips; --".into(),
        ));
        let c = injection.compile(&env()).unwrap();
        assert!(!c.sql.contains("DROP"));
        assert_eq!(c.params.len(), 1);
    }

    #[test]
    fn empty_groups_have_defined_values() {
        assert_eq!(Rule::everything().compile(&env()).unwrap().sql, "1");
        assert_eq!(Rule::Any(vec![]).compile(&env()).unwrap().sql, "0");
    }

    #[test]
    fn civil_dates_are_exact() {
        assert_eq!(Civil::parse("1970-01-01").unwrap().days(), 0);
        assert_eq!(Civil::parse("2000-03-01").unwrap().days(), 11_017);
        assert_eq!(
            Civil::from_days(11_017),
            Civil {
                y: 2000,
                m: 3,
                d: 1
            }
        );
        assert!(Civil::parse("2023-02-29").is_err());
        assert!(Civil::parse("2024-02-29").is_ok());
        assert!(Civil::parse("26-1-1").is_err());
        for d in [0, 1, 365, 10_000, 20_000, 23_000] {
            assert_eq!(Civil::from_days(d).days(), d);
        }
    }

    #[test]
    fn local_day_boundaries_follow_the_utc_offset() {
        let e = RuleEnv {
            now_ms: 1_700_000_000_000, // 2023-11-14 22:13:20 UTC
            utc_offset_min: 120,       // 00:13 on the 15th locally
        };
        assert_eq!(
            Civil::from_days(e.today()),
            Civil {
                y: 2023,
                m: 11,
                d: 15
            }
        );
        let west = RuleEnv {
            utc_offset_min: -300,
            ..e
        };
        assert_eq!(
            Civil::from_days(west.today()),
            Civil {
                y: 2023,
                m: 11,
                d: 14
            }
        );
        // the local midnight of a day is earlier (in UTC) for an eastern offset
        assert_eq!(e.midnight_ms(0), -7_200_000);
        assert_eq!(west.midnight_ms(0), 18_000_000);
    }

    #[test]
    fn relative_period_is_resolved_at_every_evaluation_not_frozen() {
        let r = Rule::Cond(Cond::Date(DateProp::File, DateSpec::LastDays(7)));
        let a = r.compile(&env()).unwrap();
        let later = RuleEnv {
            now_ms: env().now_ms + 3 * DAY_MS,
            ..env()
        };
        let b = r.compile(&later).unwrap();
        assert_ne!(a.params, b.params, "the boundary moves with the clock");
        assert_eq!(
            Rule::decode(&r.encode()).unwrap(),
            r,
            "the stored form keeps N, not a date"
        );
        assert!(r.encode().contains("last:7"));
    }

    #[test]
    fn references_are_listed_for_dangling_checks() {
        let r = Rule::All(vec![
            Rule::Cond(Cond::Tags(TagMode::Any, vec![9, 3, 3])),
            Rule::Not(Box::new(Rule::Cond(Cond::InCollection(5)))),
        ]);
        assert_eq!(r.tag_ids(), vec![3, 9]);
        assert_eq!(r.collection_ids(), vec![5]);
    }
}
