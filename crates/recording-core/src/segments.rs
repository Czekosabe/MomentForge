//! Ledger of recording segments: the model of the replay buffer and of long recordings split into files.
//!
//! * at most one OPEN segment at a time (the one being written); it is never evicted;
//! * closed segments are evicted oldest-first while the byte or duration limit is exceeded, but a PINNED segment (a clip being saved) is never evicted;
//! * if pins alone keep the ledger over its limits, nothing is deleted and [`SegmentLedger::over_budget`] says so (the caller reports it);
//! * the ledger never touches the disk: it returns the segments to delete and the caller decides (no silent removal of user data).
//!
//! The manifest is a small text file written atomically (temp file + flush + rename).

use crate::RecError;
use std::collections::VecDeque;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MANIFEST_FORMAT: &str = "mf-recording-manifest/1";
const MAX_SEGMENTS: usize = 100_000;
const MAX_MANIFEST_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SegmentId(pub u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub id: SegmentId,
    /// A plain file name (no directory part).
    pub file: String,
    pub bytes: u64,
    pub duration_ms: u64,
    pub pinned: bool,
    pub closed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerLimits {
    pub max_bytes: u64,
    pub max_duration_ms: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Totals {
    pub bytes: u64,
    pub duration_ms: u64,
    pub segments: usize,
    pub pinned: usize,
}

/// A file name that is safe to join to the recording folder: no separators, no `..`, no drive or stream syntax, a conservative character set.
pub fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name != "."
        && !name.contains("..")
        && !name.ends_with('.')
        && !is_windows_device_name(name)
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

/// Windows reserved device names (`NUL`, `CON`, `COM1`, ... also with an extension such as `CON.mp4`): a path built from one is not a file.
fn is_windows_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

/// How far a session got (Task 041, L-291). It decides what the material on disk is: only a session that reached `Recording` has a recording; what a session
/// that ended earlier left behind is warm-up material for the encoder (a priming picture), never a clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    /// The session is being prepared: the encoder has not proven itself ready and the time axis does not exist.
    Preparing,
    /// The time axis exists. Also the state of every manifest written before this field existed (and of non-live sessions): the material is kept, so
    /// an old or unknown manifest never makes anything look disposable. Written as NO line.
    #[default]
    Recording,
    /// The session ended in the preparation: nothing was recorded.
    NeverRecorded,
}

impl Phase {
    fn word(self) -> Option<&'static str> {
        match self {
            Phase::Preparing => Some("preparing"),
            Phase::Recording => None,
            Phase::NeverRecorded => Some("never-recorded"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SegmentLedger {
    limits: LedgerLimits,
    segments: VecDeque<Segment>,
    next_id: u64,
    phase: Phase,
}

impl SegmentLedger {
    pub fn new(limits: LedgerLimits) -> Self {
        SegmentLedger {
            limits,
            segments: VecDeque::new(),
            next_id: 0,
            phase: Phase::Recording,
        }
    }

    /// How far the session got (see [`Phase`]); [`Phase::Recording`] for a ledger that was never told otherwise.
    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn set_phase(&mut self, phase: Phase) {
        self.phase = phase;
    }

    pub fn segments(&self) -> impl Iterator<Item = &Segment> {
        self.segments.iter()
    }

    pub fn totals(&self) -> Totals {
        let mut t = Totals::default();
        for s in &self.segments {
            t.bytes = t.bytes.saturating_add(s.bytes);
            t.duration_ms = t.duration_ms.saturating_add(s.duration_ms);
            t.segments += 1;
            t.pinned += usize::from(s.pinned);
        }
        t
    }

    fn open_index(&self) -> Option<usize> {
        self.segments.iter().position(|s| !s.closed)
    }

    /// Starts a new segment. Refused while another one is still open, for a bad file name or a duplicate name.
    pub fn open_segment(&mut self, file: &str) -> Result<SegmentId, RecError> {
        if !is_plain_file_name(file) {
            return Err(RecError(format!(
                "segment file name {file:?} is not a plain file name"
            )));
        }
        if self.open_index().is_some() {
            return Err(RecError("a segment is already open".into()));
        }
        if self.segments.iter().any(|s| s.file == file) {
            return Err(RecError(format!(
                "segment file {file} is already in the ledger"
            )));
        }
        if self.segments.len() >= MAX_SEGMENTS {
            return Err(RecError("too many segments in the ledger".into()));
        }
        let id = SegmentId(self.next_id);
        self.next_id += 1;
        self.segments.push_back(Segment {
            id,
            file: file.to_string(),
            bytes: 0,
            duration_ms: 0,
            pinned: false,
            closed: false,
        });
        Ok(id)
    }

    /// Updates the running size of the open segment (for the status display and the budget check).
    pub fn update_open(&mut self, bytes: u64, duration_ms: u64) {
        if let Some(i) = self.open_index() {
            self.segments[i].bytes = bytes;
            self.segments[i].duration_ms = duration_ms;
        }
    }

    pub fn close_segment(
        &mut self,
        id: SegmentId,
        bytes: u64,
        duration_ms: u64,
    ) -> Result<(), RecError> {
        match self.segments.iter_mut().find(|s| s.id == id) {
            Some(s) if !s.closed => {
                s.closed = true;
                s.bytes = bytes;
                s.duration_ms = duration_ms;
                Ok(())
            }
            Some(_) => Err(RecError("segment is already closed".into())),
            None => Err(RecError("unknown segment".into())),
        }
    }

    pub fn set_pinned(&mut self, id: SegmentId, pinned: bool) -> Result<(), RecError> {
        match self.segments.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.pinned = pinned;
                Ok(())
            }
            None => Err(RecError("unknown segment".into())),
        }
    }

    fn over(&self) -> bool {
        let t = self.totals();
        t.bytes > self.limits.max_bytes || t.duration_ms > self.limits.max_duration_ms
    }

    /// True when the limits are exceeded and nothing more can be evicted (everything left is pinned or open).
    pub fn over_budget(&self) -> bool {
        self.over()
    }

    /// Removes the oldest closed, unpinned segments until the ledger fits its limits; returns what was removed (oldest first).
    pub fn enforce(&mut self) -> Vec<Segment> {
        let mut out = Vec::new();
        while self.over() {
            match self.segments.iter().position(|s| s.closed && !s.pinned) {
                Some(i) => {
                    if let Some(s) = self.segments.remove(i) {
                        out.push(s);
                    }
                }
                None => break,
            }
        }
        out
    }

    // ---- manifest ----

    pub fn to_manifest(&self, session: &str) -> String {
        let mut s = format!("format={MANIFEST_FORMAT}\nsession={session}\n");
        if let Some(w) = self.phase.word() {
            s.push_str(&format!("phase={w}\n"));
        }
        for g in &self.segments {
            s.push_str(&format!(
                "segment id={} file={} bytes={} duration_ms={} closed={} pinned={}\n",
                g.id.0,
                g.file,
                g.bytes,
                g.duration_ms,
                u8::from(g.closed),
                u8::from(g.pinned)
            ));
        }
        s
    }

    /// Strict parser: any unknown or malformed line is an error (a damaged manifest must not be half-trusted).
    pub fn from_manifest(text: &str, limits: LedgerLimits) -> Result<(Self, String), RecError> {
        let mut lines = text.lines();
        match lines.next() {
            Some(l) if l == format!("format={MANIFEST_FORMAT}") => {}
            _ => return Err(RecError("unknown or missing manifest format".into())),
        }
        let session = match lines.next().and_then(|l| l.strip_prefix("session=")) {
            Some(s) if is_plain_file_name(s) => s.to_string(),
            _ => return Err(RecError("missing or invalid session line".into())),
        };
        let mut ledger = SegmentLedger::new(limits);
        let mut phase_seen = false;
        for l in lines {
            if let Some(w) = l.strip_prefix("phase=") {
                // optional, once, before the first segment; an unknown word is an error (never guessed into "recording")
                if phase_seen || !ledger.segments.is_empty() {
                    return Err(RecError("misplaced or repeated phase line".into()));
                }
                phase_seen = true;
                ledger.phase = match w {
                    "preparing" => Phase::Preparing,
                    "never-recorded" => Phase::NeverRecorded,
                    _ => return Err(RecError(format!("unknown phase {w:?}"))),
                };
                continue;
            }
            let rest = l
                .strip_prefix("segment ")
                .ok_or_else(|| RecError(format!("unknown manifest line: {l:?}")))?;
            let (mut id, mut file, mut bytes, mut dur, mut closed, mut pinned) =
                (None, None, None, None, None, None);
            let mut seen: Vec<&str> = Vec::new();
            for part in rest.split(' ') {
                let (k, v) = part
                    .split_once('=')
                    .ok_or_else(|| RecError(format!("malformed field {part:?}")))?;
                if seen.contains(&k) {
                    return Err(RecError(format!("duplicate field {k:?}")));
                }
                seen.push(k);
                match k {
                    "id" => id = v.parse::<u64>().ok(),
                    "file" => file = Some(v.to_string()),
                    "bytes" => bytes = v.parse::<u64>().ok(),
                    "duration_ms" => dur = v.parse::<u64>().ok(),
                    "closed" => closed = parse_flag(v),
                    "pinned" => pinned = parse_flag(v),
                    other => return Err(RecError(format!("unknown field {other:?}"))),
                }
            }
            let (Some(id), Some(file), Some(bytes), Some(duration_ms), Some(closed), Some(pinned)) =
                (id, file, bytes, dur, closed, pinned)
            else {
                return Err(RecError(format!("incomplete segment line: {l:?}")));
            };
            if !is_plain_file_name(&file) {
                return Err(RecError(format!(
                    "segment file name {file:?} is not a plain file name"
                )));
            }
            if ledger.segments.len() >= MAX_SEGMENTS {
                return Err(RecError("too many segments in the manifest".into()));
            }
            if ledger
                .segments
                .iter()
                .any(|s| s.id.0 == id || s.file == file)
            {
                return Err(RecError(
                    "duplicate segment id or file in the manifest".into(),
                ));
            }
            if !closed && ledger.segments.iter().any(|s| !s.closed) {
                return Err(RecError(
                    "more than one open segment in the manifest".into(),
                ));
            }
            let next = id
                .checked_add(1)
                .ok_or_else(|| RecError("segment id out of range".into()))?;
            ledger.next_id = ledger.next_id.max(next);
            ledger.segments.push_back(Segment {
                id: SegmentId(id),
                file,
                bytes,
                duration_ms,
                pinned,
                closed,
            });
        }
        Ok((ledger, session))
    }

    /// Writes the manifest atomically: a temp file next to the target, flushed to disk, then renamed over it.
    pub fn save_manifest(&self, path: &Path, session: &str) -> Result<(), RecError> {
        self.prepare_manifest(path, session)?.commit()
    }

    /// The slow half of [`SegmentLedger::save_manifest`]: the new manifest is written next to `path` and flushed to the disk; `path` itself is untouched
    /// until [`PreparedManifest::commit`]. One that is never committed is replaced by the next manifest saved for the same `path`.
    pub fn prepare_manifest(
        &self,
        path: &Path,
        session: &str,
    ) -> Result<PreparedManifest, RecError> {
        if !is_plain_file_name(session) {
            return Err(RecError("the session name must be a plain name".into()));
        }
        let tmp = writing_path(path)?;
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(self.to_manifest(session).as_bytes())?;
            f.sync_all()?;
        }
        Ok(PreparedManifest {
            tmp,
            path: path.to_path_buf(),
        })
    }

    pub fn load_manifest(path: &Path, limits: LedgerLimits) -> Result<(Self, String), RecError> {
        let meta = fs::metadata(path)?;
        if meta.len() > MAX_MANIFEST_BYTES {
            return Err(RecError("manifest is too large".into()));
        }
        let text = fs::read_to_string(path)?;
        Self::from_manifest(&text, limits)
    }
}

/// The file a new manifest for `path` is written to before it replaces the real one.
pub fn writing_path(path: &Path) -> Result<PathBuf, RecError> {
    let name = path
        .file_name()
        .ok_or_else(|| RecError("the manifest path has no file name".into()))?
        .to_string_lossy()
        .into_owned();
    Ok(path.with_file_name(format!("{name}.writing")))
}

/// A manifest that is on the disk under its temporary name ([`SegmentLedger::prepare_manifest`]).
#[derive(Debug)]
#[must_use = "a prepared manifest changes nothing until it is committed"]
pub struct PreparedManifest {
    tmp: PathBuf,
    path: PathBuf,
}

impl PreparedManifest {
    /// Renames it over the real manifest: from here on it is what a recovery reads.
    pub fn commit(self) -> Result<(), RecError> {
        fs::rename(&self.tmp, &self.path)?;
        Ok(())
    }
}

fn parse_flag(v: &str) -> Option<bool> {
    match v {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_names_and_trailing_dots_are_not_plain_file_names() {
        for bad in [
            "NUL", "nul.mp4", "CON", "con.part", "AUX", "PRN.x", "COM1", "lpt9.mp4", "seg.",
        ] {
            assert!(!is_plain_file_name(bad), "{bad}");
        }
        for good in ["seg-000000.mp4", "COM", "COM10.mp4", "console.mp4", "a.b"] {
            assert!(is_plain_file_name(good), "{good}");
        }
    }

    #[test]
    fn a_damaged_manifest_with_an_extreme_id_or_a_repeated_key_is_an_error_not_a_panic() {
        let head = "format=mf-recording-manifest/1
session=s
";
        let lim = LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        };
        let max = format!(
            "{head}segment id={} file=a.mp4 bytes=1 duration_ms=1 closed=1 pinned=0
",
            u64::MAX
        );
        assert!(SegmentLedger::from_manifest(&max, lim).is_err());
        let twice = format!(
            "{head}segment id=1 id=2 file=a.mp4 bytes=1 duration_ms=1 closed=1 pinned=0
"
        );
        assert!(SegmentLedger::from_manifest(&twice, lim).is_err());
    }

    #[test]
    fn saving_refuses_a_session_name_that_would_inject_lines() {
        let l = SegmentLedger::new(LedgerLimits {
            max_bytes: 1,
            max_duration_ms: 1,
        });
        let dir = std::env::temp_dir().join("mf-seg-session-name");
        let _ = fs::create_dir_all(&dir);
        assert!(
            l.save_manifest(
                &dir.join("m.txt"),
                "a
b"
            )
            .is_err()
        );
        assert!(l.save_manifest(&dir.join("m.txt"), "a b").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    const L: LedgerLimits = LedgerLimits {
        max_bytes: 100,
        max_duration_ms: 10_000,
    };

    fn add(l: &mut SegmentLedger, name: &str, bytes: u64, ms: u64) -> SegmentId {
        let id = l.open_segment(name).unwrap_or_else(|e| unreachable!("{e}"));
        let _ = l.close_segment(id, bytes, ms);
        id
    }

    #[test]
    fn evicts_oldest_closed_until_within_both_limits() {
        let mut l = SegmentLedger::new(L);
        add(&mut l, "a.mp4", 40, 4000);
        add(&mut l, "b.mp4", 40, 4000);
        assert!(l.enforce().is_empty());
        add(&mut l, "c.mp4", 40, 4000); // 120 B, 12 s: both limits exceeded
        let gone = l.enforce();
        assert_eq!(
            gone.iter().map(|s| s.file.as_str()).collect::<Vec<_>>(),
            vec!["a.mp4"]
        );
        assert!(!l.over_budget());
        assert_eq!(l.totals().segments, 2);
    }

    #[test]
    fn duration_limit_alone_evicts() {
        let mut l = SegmentLedger::new(L);
        add(&mut l, "a.mp4", 1, 6000);
        add(&mut l, "b.mp4", 1, 6000);
        assert_eq!(l.enforce().len(), 1);
    }

    #[test]
    fn pinned_segments_are_never_evicted_and_over_budget_is_reported() {
        let mut l = SegmentLedger::new(L);
        let a = add(&mut l, "a.mp4", 60, 1000);
        let b = add(&mut l, "b.mp4", 60, 1000);
        let _ = l.set_pinned(a, true);
        let _ = l.set_pinned(b, true);
        assert!(l.enforce().is_empty());
        assert!(
            l.over_budget(),
            "pins keep the ledger over its limit; nothing may be deleted"
        );
        let _ = l.set_pinned(a, false);
        assert_eq!(l.enforce().len(), 1);
        assert!(!l.over_budget());
    }

    #[test]
    fn the_open_segment_is_never_evicted() {
        let mut l = SegmentLedger::new(L);
        let _ = l.open_segment("live.mp4");
        l.update_open(500, 50_000);
        assert!(l.enforce().is_empty());
        assert!(l.over_budget());
    }

    #[test]
    fn one_open_segment_unique_plain_names_and_known_ids() {
        let mut l = SegmentLedger::new(L);
        let id = l
            .open_segment("a.mp4")
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(l.open_segment("b.mp4").is_err(), "second open segment");
        assert!(l.close_segment(SegmentId(99), 1, 1).is_err());
        assert!(l.close_segment(id, 1, 1).is_ok());
        assert!(l.close_segment(id, 1, 1).is_err(), "double close");
        assert!(l.open_segment("a.mp4").is_err(), "duplicate name");
        for bad in [
            "",
            "..",
            "a/b.mp4",
            "a\\b.mp4",
            "C:evil",
            "a..b",
            "x:y",
            "a b",
            &"x".repeat(129),
        ] {
            assert!(l.open_segment(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn manifest_round_trips_and_ids_continue() {
        let mut l = SegmentLedger::new(L);
        let a = add(&mut l, "seg-000000.mp4", 40, 4000);
        let _ = l.set_pinned(a, true);
        let _ = l.open_segment("seg-000001.mp4.part");
        let text = l.to_manifest("s-1");
        let (r, session) =
            SegmentLedger::from_manifest(&text, L).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(session, "s-1");
        assert_eq!(
            r.segments().cloned().collect::<Vec<_>>(),
            l.segments().cloned().collect::<Vec<_>>()
        );
        let mut r = r;
        let _ = r.close_segment(SegmentId(1), 5, 5);
        assert_eq!(r.open_segment("seg-000002.mp4").map(|i| i.0), Ok(2));
    }

    #[test]
    fn damaged_manifests_are_rejected() {
        let ok = "format=mf-recording-manifest/1\nsession=s\nsegment id=0 file=a.mp4 bytes=1 duration_ms=1 closed=1 pinned=0\n";
        assert!(SegmentLedger::from_manifest(ok, L).is_ok());
        let cases = [
            "".to_string(),
            "format=other/1\nsession=s\n".to_string(),
            "format=mf-recording-manifest/1\n".to_string(),
            format!("{ok}garbage\n"),
            format!("{ok}segment id=0 file=b.mp4 bytes=1 duration_ms=1 closed=1 pinned=0\n"),
            format!("{ok}segment id=1 file=a.mp4 bytes=1 duration_ms=1 closed=1 pinned=0\n"),
            format!("{ok}segment id=1 file=../x.mp4 bytes=1 duration_ms=1 closed=1 pinned=0\n"),
            format!("{ok}segment id=1 file=b.mp4 bytes=x duration_ms=1 closed=1 pinned=0\n"),
            format!("{ok}segment id=1 file=b.mp4 bytes=1 duration_ms=1 closed=2 pinned=0\n"),
            format!("{ok}segment id=1 file=b.mp4 bytes=1 closed=1 pinned=0\n"),
            format!(
                "{ok}segment id=1 file=b.mp4 bytes=1 duration_ms=1 closed=1 pinned=0 extra=1\n"
            ),
            format!(
                "{ok}segment id=1 file=b.mp4 bytes=1 duration_ms=1 closed=0 pinned=0\nsegment id=2 file=c.mp4 bytes=1 duration_ms=1 closed=0 pinned=0\n"
            ),
        ];
        for (i, c) in cases.iter().enumerate() {
            assert!(
                SegmentLedger::from_manifest(c, L).is_err(),
                "case {i} was accepted: {c:?}"
            );
        }
    }

    #[test]
    fn atomic_save_replaces_the_file_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("mf-seg-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let p = dir.join("manifest.txt");
        let mut l = SegmentLedger::new(L);
        add(&mut l, "a.mp4", 1, 1);
        assert!(l.save_manifest(&p, "s").is_ok());
        add(&mut l, "b.mp4", 2, 2);
        assert!(l.save_manifest(&p, "s").is_ok());
        let (r, _) = SegmentLedger::load_manifest(&p, L).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(r.totals().segments, 2);
        assert!(!p.with_extension("tmp").exists());
        // only the directory this test created is removed
        if dir.starts_with(std::env::temp_dir()) {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
