//! Description of an unfinished edit (Task 017-U, REQ-EDT-06): what autosave stores and what recovery restores.
//!
//! A project is a DESCRIPTION, never a copy of the media: the source identity (content fingerprint `fp2-…`, size, media span), the exact ranges as
//! rational times, the per-track settings and a little view state (cursor, timeline zoom and scroll). It is a small line-oriented text with a
//! version number; the whole text is bounded ([`MAX_BYTES`]) and every count is bounded, so a corrupt or hostile record can neither exhaust memory
//! nor be applied half-way.
//!
//! Rules (they are what the tests check):
//! * times are exact `num/den` integers, floats are only used for the view (zoom/scroll) and are stored bit-exactly;
//! * restoring is refused when the source no longer matches (identity, size or media span differ): stale ranges are never applied;
//! * a restore is all-or-nothing: the document is changed only when every range is valid;
//! * an unknown format version is reported as such and never guessed at;
//! * a track that no longer exists is reported (`missing_tracks`), the other tracks are still restored.
//!
//! Pure `std`.

use crate::edl::{Document, EditError, MAX_RANGES, SaveMode};
use crate::range::TimeRange;
use crate::time::Time;

/// First line of every project text; the number is the format version.
pub const MAGIC: &str = "mf-edit-project v1";
/// Largest project text accepted or produced.
pub const MAX_BYTES: usize = 128 * 1024;
/// Most tracks in one project.
pub const MAX_TRACKS: usize = 256;

/// View state kept with the edit (nothing here changes the result of an export).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewState {
    /// Playback cursor on the source timeline.
    pub cursor: Time,
    /// Timeline zoom factor (`1.0` = whole clip); finite, positive.
    pub zoom: f64,
    /// Timeline scroll as a fraction of the clip (`0.0..=1.0`).
    pub scroll: f64,
}

impl Default for ViewState {
    fn default() -> Self {
        ViewState {
            cursor: Time::ZERO,
            zoom: 1.0,
            scroll: 0.0,
        }
    }
}

/// One track as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredTrack {
    /// Stable track id.
    pub id: String,
    /// Preview mute.
    pub preview_muted: bool,
    /// Preview gain.
    pub preview_gain: f32,
    /// Part of the saved clip.
    pub include_in_output: bool,
    /// Gain baked into the saved track.
    pub bake_gain: bool,
}

/// A decoded project.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// Source identity (library fingerprint).
    pub identity: String,
    /// Source size in bytes when the edit was made.
    pub size: u64,
    /// Start of the media timeline.
    pub start: Time,
    /// End of the media timeline.
    pub end: Time,
    /// Save mode.
    pub mode: SaveMode,
    /// The selected ranges, chronological as in the document.
    pub ranges: Vec<TimeRange>,
    /// The audio tracks.
    pub tracks: Vec<StoredTrack>,
    /// View state.
    pub view: ViewState,
}

/// Why a project text was not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectError {
    /// Larger than [`MAX_BYTES`].
    TooLarge,
    /// First line is not a known project header (`found` is what was there, truncated).
    UnknownFormat(String),
    /// A line is malformed (1-based line number).
    Malformed(usize),
    /// A required line is missing.
    Missing(&'static str),
    /// More ranges or tracks than allowed.
    TooMany,
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectError::TooLarge => write!(f, "project text is too large"),
            ProjectError::UnknownFormat(s) => write!(f, "unknown project format: {s}"),
            ProjectError::Malformed(n) => write!(f, "malformed project line {n}"),
            ProjectError::Missing(w) => write!(f, "project is missing `{w}`"),
            ProjectError::TooMany => write!(f, "project has too many entries"),
        }
    }
}

impl std::error::Error for ProjectError {}

/// Why a project was not restored into a document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreError {
    /// The source file is not the one the edit was made on.
    SourceChanged(&'static str),
    /// A stored range is not valid for this document.
    Range(EditError),
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RestoreError::SourceChanged(what) => write!(f, "source changed ({what})"),
            RestoreError::Range(e) => write!(f, "stored range refused: {e}"),
        }
    }
}

impl std::error::Error for RestoreError {}

/// What a restore did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Restored {
    /// Ranges added.
    pub ranges: usize,
    /// Stored tracks that no longer exist in the document (their settings were dropped).
    pub missing_tracks: Vec<String>,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn unesc(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let h = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(h, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn t_enc(t: Time) -> String {
    format!("{}/{}", t.numer(), t.denom())
}

fn t_dec(s: &str) -> Option<Time> {
    let (n, d) = s.split_once('/')?;
    Time::new(n.parse().ok()?, d.parse().ok()?).ok()
}

fn flag(s: &str) -> Option<bool> {
    match s {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

impl Project {
    /// Captures a document and its view state.
    #[must_use]
    pub fn capture(doc: &Document, view: ViewState) -> Self {
        Project {
            identity: doc.source().identity.clone(),
            size: doc.source().size,
            start: doc.source().start,
            end: doc.source().end,
            mode: doc.mode(),
            ranges: doc.ranges().iter().map(|r| r.range).collect(),
            tracks: doc
                .tracks()
                .iter()
                .map(|t| StoredTrack {
                    id: t.id.clone(),
                    preview_muted: t.preview_muted,
                    preview_gain: t.preview_gain,
                    include_in_output: t.include_in_output,
                    bake_gain: t.bake_gain,
                })
                .collect(),
            view,
        }
    }

    /// The text form (deterministic: the same project always gives the same text).
    #[must_use]
    pub fn encode(&self) -> String {
        let mut s = String::with_capacity(256 + self.ranges.len() * 48);
        s.push_str(MAGIC);
        s.push('\n');
        s.push_str(&format!("source {}\n", esc(&self.identity)));
        s.push_str(&format!("size {}\n", self.size));
        s.push_str(&format!("span {} {}\n", t_enc(self.start), t_enc(self.end)));
        s.push_str(match self.mode {
            SaveMode::Joined => "mode joined\n",
            SaveMode::Separate => "mode separate\n",
        });
        s.push_str(&format!(
            "view {} {:016x} {:016x}\n",
            t_enc(self.view.cursor),
            self.view.zoom.to_bits(),
            self.view.scroll.to_bits()
        ));
        for r in &self.ranges {
            s.push_str(&format!("range {} {}\n", t_enc(r.start()), t_enc(r.end())));
        }
        for t in &self.tracks {
            s.push_str(&format!(
                "track {} {} {:08x} {} {}\n",
                esc(&t.id),
                u8::from(t.preview_muted),
                t.preview_gain.to_bits(),
                u8::from(t.include_in_output),
                u8::from(t.bake_gain)
            ));
        }
        s
    }

    /// Parses a project text.
    ///
    /// # Errors
    /// [`ProjectError`]: the text is too large, has an unknown header, a malformed line, a missing required line or too many entries.
    pub fn decode(text: &str) -> Result<Self, ProjectError> {
        if text.len() > MAX_BYTES {
            return Err(ProjectError::TooLarge);
        }
        let mut lines = text.lines().enumerate();
        match lines.next() {
            Some((_, l)) if l == MAGIC => {}
            Some((_, l)) => {
                return Err(ProjectError::UnknownFormat(l.chars().take(40).collect()));
            }
            None => return Err(ProjectError::UnknownFormat(String::new())),
        }
        let (mut identity, mut size, mut span, mut mode, mut view) = (None, None, None, None, None);
        let mut ranges = Vec::new();
        let mut tracks: Vec<StoredTrack> = Vec::new();
        for (i, line) in lines {
            let bad = ProjectError::Malformed(i + 1);
            let p: Vec<&str> = line.split(' ').collect();
            match p.as_slice() {
                ["source", id] => identity = Some(unesc(id).ok_or(bad)?),
                ["size", n] => size = Some(n.parse::<u64>().map_err(|_| bad)?),
                ["span", a, b] => {
                    span = Some((
                        t_dec(a).ok_or(ProjectError::Malformed(i + 1))?,
                        t_dec(b).ok_or(bad)?,
                    ));
                }
                ["mode", m] => {
                    mode = Some(match *m {
                        "joined" => SaveMode::Joined,
                        "separate" => SaveMode::Separate,
                        _ => return Err(bad),
                    });
                }
                ["view", c, z, sc] => {
                    let zoom = f64::from_bits(
                        u64::from_str_radix(z, 16).map_err(|_| ProjectError::Malformed(i + 1))?,
                    );
                    let scroll = f64::from_bits(
                        u64::from_str_radix(sc, 16).map_err(|_| ProjectError::Malformed(i + 1))?,
                    );
                    if !(zoom.is_finite() && zoom > 0.0 && scroll.is_finite()) {
                        return Err(bad);
                    }
                    view = Some(ViewState {
                        cursor: t_dec(c).ok_or(ProjectError::Malformed(i + 1))?,
                        zoom,
                        scroll: scroll.clamp(0.0, 1.0),
                    });
                }
                ["range", a, b] => {
                    if ranges.len() >= MAX_RANGES {
                        return Err(ProjectError::TooMany);
                    }
                    let a = t_dec(a).ok_or(ProjectError::Malformed(i + 1))?;
                    let b = t_dec(b).ok_or(ProjectError::Malformed(i + 1))?;
                    ranges.push(TimeRange::new(a, b).map_err(|_| bad)?);
                }
                ["track", id, m, g, inc, bake] => {
                    if tracks.len() >= MAX_TRACKS {
                        return Err(ProjectError::TooMany);
                    }
                    let gain = f32::from_bits(
                        u32::from_str_radix(g, 16).map_err(|_| ProjectError::Malformed(i + 1))?,
                    );
                    if !gain.is_finite() {
                        return Err(bad);
                    }
                    tracks.push(StoredTrack {
                        id: unesc(id).ok_or(ProjectError::Malformed(i + 1))?,
                        preview_muted: flag(m).ok_or(ProjectError::Malformed(i + 1))?,
                        preview_gain: gain,
                        include_in_output: flag(inc).ok_or(ProjectError::Malformed(i + 1))?,
                        bake_gain: flag(bake).ok_or(bad)?,
                    });
                }
                // unknown lines of the same version are an error, not silently ignored: a project is applied whole or not at all
                _ => return Err(bad),
            }
        }
        let (start, end) = span.ok_or(ProjectError::Missing("span"))?;
        Ok(Project {
            identity: identity.ok_or(ProjectError::Missing("source"))?,
            size: size.ok_or(ProjectError::Missing("size"))?,
            start,
            end,
            mode: mode.ok_or(ProjectError::Missing("mode"))?,
            ranges,
            tracks,
            view: view.ok_or(ProjectError::Missing("view"))?,
        })
    }

    /// Whether the project holds anything worth recovering (a range, or a track setting that differs from the defaults).
    #[must_use]
    pub fn has_content(&self) -> bool {
        !self.ranges.is_empty()
            || self.tracks.iter().any(|t| {
                t.preview_muted
                    || t.preview_gain.to_bits() != 1.0_f32.to_bits()
                    || !t.include_in_output
                    || t.bake_gain
            })
    }

    /// Checks that `doc` is made on the same source as this project.
    ///
    /// # Errors
    /// [`RestoreError::SourceChanged`] naming what differs.
    pub fn check_source(&self, doc: &Document) -> Result<(), RestoreError> {
        let s = doc.source();
        if s.identity != self.identity {
            return Err(RestoreError::SourceChanged("identity"));
        }
        if s.size != self.size {
            return Err(RestoreError::SourceChanged("size"));
        }
        if s.start != self.start || s.end != self.end {
            return Err(RestoreError::SourceChanged("media span"));
        }
        Ok(())
    }

    /// Restores ranges, mode and track settings into `doc` (which must be empty of ranges). All-or-nothing: on error `doc` is unchanged.
    ///
    /// # Errors
    /// [`RestoreError`]: the source differs, or a stored range is not valid for the document.
    pub fn restore_into(&self, doc: &mut Document) -> Result<Restored, RestoreError> {
        self.check_source(doc)?;
        let mut work = doc.clone();
        work.clear_ranges();
        for r in &self.ranges {
            work.add_range(*r).map_err(RestoreError::Range)?;
        }
        work.set_mode(self.mode);
        let mut out = Restored {
            ranges: self.ranges.len(),
            missing_tracks: Vec::new(),
        };
        for t in &self.tracks {
            let ok = work.set_preview_gain(&t.id, t.preview_gain).is_ok()
                && work.set_preview_muted(&t.id, t.preview_muted).is_ok()
                && work
                    .set_include_in_output(&t.id, t.include_in_output)
                    .is_ok()
                && work.set_bake_gain(&t.id, t.bake_gain).is_ok();
            if !ok {
                out.missing_tracks.push(t.id.clone());
            }
        }
        *doc = work;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edl::SourceRef;

    fn doc() -> Document {
        let src = SourceRef {
            identity: "fp2-abc def".into(),
            size: 123_456,
            start: Time::ZERO,
            end: Time::from_secs(60),
        };
        Document::new(src, vec!["a:0".to_string(), "b 1".to_string()])
    }

    fn edited() -> Document {
        let mut d = doc();
        d.add(Time::new(1001, 30000).unwrap(), Time::from_secs(5))
            .unwrap();
        d.add(Time::from_secs(10), Time::from_millis(12_345))
            .unwrap();
        d.set_preview_gain("a:0", 0.5).unwrap();
        d.set_preview_muted("b 1", true).unwrap();
        d.set_include_in_output("b 1", false).unwrap();
        d.set_mode(SaveMode::Separate);
        d
    }

    #[test]
    fn roundtrip_is_exact() {
        let view = ViewState {
            cursor: Time::new(7, 3).unwrap(),
            zoom: 2.5,
            scroll: 0.125,
        };
        let p = Project::capture(&edited(), view);
        let text = p.encode();
        assert_eq!(Project::decode(&text).unwrap(), p);
        assert_eq!(
            Project::decode(&text).unwrap().encode(),
            text,
            "deterministic"
        );
        let mut d = doc();
        let r = p.restore_into(&mut d).unwrap();
        assert_eq!(r.ranges, 2);
        assert_eq!(d, edited(), "restored document equals the edited one");
    }

    #[test]
    fn changed_source_is_refused_and_doc_untouched() {
        let p = Project::capture(&edited(), ViewState::default());
        for (what, mut d) in [
            ("identity", {
                let mut s = doc().source().clone();
                s.identity = "fp2-other".into();
                Document::new(s, vec!["a:0".into(), "b 1".into()])
            }),
            ("size", {
                let mut s = doc().source().clone();
                s.size += 1;
                Document::new(s, vec!["a:0".into(), "b 1".into()])
            }),
            ("media span", {
                let mut s = doc().source().clone();
                s.end = Time::from_secs(61);
                Document::new(s, vec!["a:0".into(), "b 1".into()])
            }),
        ] {
            let before = d.clone();
            assert_eq!(
                p.restore_into(&mut d),
                Err(RestoreError::SourceChanged(what))
            );
            assert_eq!(d, before);
        }
    }

    #[test]
    fn missing_track_is_reported_others_restored() {
        let p = Project::capture(&edited(), ViewState::default());
        let mut d = Document::new(doc().source().clone(), vec!["a:0".to_string()]);
        let r = p.restore_into(&mut d).unwrap();
        assert_eq!(r.missing_tracks, vec!["b 1".to_string()]);
        assert!((d.tracks()[0].preview_gain - 0.5).abs() < f32::EPSILON);
    }

    #[test]
    fn invalid_range_leaves_document_unchanged() {
        let mut p = Project::capture(&edited(), ViewState::default());
        p.ranges
            .push(TimeRange::new(Time::from_secs(50), Time::from_secs(90)).unwrap());
        let mut d = doc();
        let before = d.clone();
        assert!(matches!(
            p.restore_into(&mut d),
            Err(RestoreError::Range(_))
        ));
        assert_eq!(d, before);
    }

    #[test]
    fn rejects_garbage_unknown_versions_and_bounds() {
        let good = Project::capture(&edited(), ViewState::default()).encode();
        assert!(matches!(
            Project::decode("mf-edit-project v2\n"),
            Err(ProjectError::UnknownFormat(_))
        ));
        assert!(matches!(
            Project::decode(""),
            Err(ProjectError::UnknownFormat(_))
        ));
        assert!(matches!(
            Project::decode(&good.replace("range 1001/30000", "range x")),
            Err(ProjectError::Malformed(_))
        ));
        assert!(matches!(
            Project::decode(&format!("{good}bogus line\n")),
            Err(ProjectError::Malformed(_))
        ));
        assert_eq!(
            Project::decode(&"x".repeat(MAX_BYTES + 1)),
            Err(ProjectError::TooLarge)
        );
        let no_span: String = good
            .lines()
            .filter(|l| !l.starts_with("span"))
            .map(|l| format!("{l}\n"))
            .collect();
        assert_eq!(
            Project::decode(&no_span),
            Err(ProjectError::Missing("span"))
        );
        let zero_den = good.replace("view 0/1", "view 1/0");
        assert!(Project::decode(&zero_den).is_err());
        // NaN zoom and gain are refused
        let nan = good.replace(
            &format!("{:016x}", 1.0_f64.to_bits()),
            &format!("{:016x}", f64::NAN.to_bits()),
        );
        assert!(matches!(
            Project::decode(&nan),
            Err(ProjectError::Malformed(_))
        ));
        let mut many = String::from(&good);
        for i in 0..=MAX_RANGES {
            many.push_str(&format!("range {}/1 {}/1\n", i * 2, i * 2 + 1));
        }
        assert!(Project::decode(&many).is_err());
    }

    #[test]
    fn has_content_ignores_pure_defaults() {
        assert!(!Project::capture(&doc(), ViewState::default()).has_content());
        assert!(Project::capture(&edited(), ViewState::default()).has_content());
        let mut d = doc();
        d.set_preview_gain("a:0", 2.0).unwrap();
        assert!(Project::capture(&d, ViewState::default()).has_content());
    }
}
