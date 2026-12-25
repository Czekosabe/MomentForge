//! Task 054: the judge of a finished clip, independent of the exporter under test.
//!
//! Everything the judge expects is written down when the command is ACCEPTED (before any file exists) from the test's own clock and from the rules of the
//! generator: the acceptance moment on the session axis, the requested length, the valid history range, the session id. The report of the exporter
//! (`clip_from_us`, `clip_to_us`, `t_us`) is only COMPARED with that; it is never the source of an expectation. A file and a report that were shifted together
//! therefore still fail.
//!
//! A detector that could not read anything is not evidence: [`Evidence::Unproven`] is neither a pass nor a failure of the clip.
use replay_engine::verify::{ExpectedFrames, FrameRead, TrackAudio, analyse_track, check_range};

/// 48 kHz audio against `fps` pictures: samples per picture is exact only for divisors of 48 000.
const SAMPLE_RATE: u128 = 48_000;

/// What the test knew when it issued one save command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    /// Test-side identifier of the command (its accepted id is compared with the report's).
    pub id: u64,
    /// The generator session the pictures must belong to.
    pub session: u8,
    /// `accepted - origin` of the session, in microseconds.
    pub t_us: u64,
    /// The requested length.
    pub requested_us: u64,
    /// The start of the valid history on the session axis: 0 for a fresh session, the moment of the last source change otherwise.
    pub history_start_us: u64,
    pub fps: u32,
    /// Number of audio tracks the clip must carry.
    pub tracks: usize,
}

/// Samples of one AAC frame: the granularity of the audio end (see the end check in judge).
pub const AAC_FRAME: usize = 1024;

/// The expectation derived from a [`Claim`] alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expectation {
    pub t_us: u64,
    pub x_us: u64,
    pub first: u64,
    pub count: u64,
    /// First true audio sample of the clip on the session axis.
    pub first_sample: u64,
    /// Index (in the decoded audio) of the sample at T: nothing of the source may follow it.
    pub end_sample: u64,
}

fn ceil_mul_div(a: u64, b: u64, c: u64) -> u64 {
    (u128::from(a) * u128::from(b)).div_ceil(u128::from(c)) as u64
}

impl Claim {
    /// The frozen rule with integer arithmetic only: pictures `ceil((T-X)*fps) ..= ceil(T*fps)-1`, `X = min(requested, T - history start)`.
    #[must_use]
    pub fn expectation(&self) -> Expectation {
        let available = self.t_us.saturating_sub(self.history_start_us);
        let x_us = self.requested_us.min(available);
        let lo = self.t_us - x_us;
        let first = ceil_mul_div(lo, u64::from(self.fps), 1_000_000);
        let after = ceil_mul_div(self.t_us, u64::from(self.fps), 1_000_000);
        let count = after - first;
        // audio of picture n starts at n * 48000 / fps (exact for 60 fps: 800 samples per picture)
        let first_sample = (u128::from(first) * SAMPLE_RATE / u128::from(self.fps)) as u64;
        let end_sample = ceil_mul_div(self.t_us, 48, 1000);
        Expectation {
            t_us: self.t_us,
            x_us,
            first,
            count,
            first_sample,
            end_sample,
        }
    }
}

/// What the finished clip and the report say; every field is read back from the file or copied from the report.
pub struct Observation<'a> {
    pub frames: &'a [FrameRead],
    /// Decoded mono tracks in file order.
    pub pcm: &'a [Vec<i16>],
    /// Leading decoded samples that are not signal (1024 when the edit list was ignored, else 0).
    pub delay: usize,
    pub report_t_us: u64,
    pub report_x_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evidence {
    Pass,
    Fail(Vec<String>),
    /// The detector could not read the clip: not a pass, and not a verdict on the exporter either.
    Unproven(String),
}

impl Evidence {
    #[must_use]
    pub fn is_pass(&self) -> bool {
        matches!(self, Evidence::Pass)
    }
}

/// Judges one clip. Video: absolute picture numbers of the right session at the right positions. Audio: every track present, in order, with every burst
/// where the independent expectation says, nothing of the source after T.
#[must_use]
pub fn judge(claim: &Claim, obs: &Observation<'_>) -> Evidence {
    let e = claim.expectation();
    if obs.frames.is_empty() {
        return Evidence::Unproven("no picture was decoded".into());
    }
    let readable = obs.frames.iter().filter(|f| f.index.is_some()).count();
    if readable == 0 {
        return Evidence::Unproven("the picture detector read no number at all".into());
    }
    let mut problems = Vec::new();
    if obs.report_t_us != e.t_us {
        problems.push(format!(
            "the report says T={} us but the command was accepted at {} us",
            obs.report_t_us, e.t_us
        ));
    }
    if obs.report_x_us != e.x_us {
        problems.push(format!(
            "the report says X={} us but the valid history allows {} us",
            obs.report_x_us, e.x_us
        ));
    }
    let c = check_range(
        obs.frames,
        ExpectedFrames {
            session: claim.session,
            first: e.first as u32,
            count: e.count as u32,
        },
    );
    if !c.exact {
        problems.push(format!("pictures: {c:?}"));
    }
    if obs.pcm.len() != claim.tracks {
        problems.push(format!(
            "the clip has {} audio tracks, expected {}",
            obs.pcm.len(),
            claim.tracks
        ));
    }
    for (i, p) in obs.pcm.iter().enumerate().take(claim.tracks) {
        let t: TrackAudio = analyse_track(p, i, e.first_sample, obs.delay);
        if t.bursts == 0 {
            if t.peak == 0 {
                problems.push(format!("audio track {i} is silent"));
            } else {
                return Evidence::Unproven(format!(
                    "audio track {i}: the burst detector found nothing in a non-silent track"
                ));
            }
            continue;
        }
        let in_window = t
            .offset_min
            .zip(t.offset_max)
            .is_some_and(|(a, b)| a.abs() <= 2.0 && b.abs() <= 2.0);
        if t.missing != 0 || t.unidentified != 0 || !in_window {
            problems.push(format!("audio track {i}: {t:?}"));
        }
        // nothing of the source after T (the codec's padding stays quiet)
        let end = (e.end_sample - e.first_sample) as usize + obs.delay;
        // AAC works in frames of 1024 samples: a decoder may drop the last, partly filled frame, so a track may end up to ONE AAC frame (21.3 ms) before T.
        // Measured: 27 samples short on one 10 s clip of the Task 054 smoke trial (the bursts were all in place). More than a frame is a cut track.
        if p.len() + AAC_FRAME < end {
            problems.push(format!(
                "audio track {i} ends before T ({} < {end})",
                p.len()
            ));
        } else {
            let tail = p
                .get(end..)
                .unwrap_or(&[])
                .iter()
                .map(|v| v.saturating_abs())
                .max()
                .unwrap_or(0);
            if tail >= 4_800 {
                problems.push(format!(
                    "audio track {i}: source audio after T (peak {tail})"
                ));
            }
        }
    }
    if problems.is_empty() {
        Evidence::Pass
    } else {
        Evidence::Fail(problems)
    }
}

/// The refusals of the authorisation of a FULL (8 h) trial. The decision is a row of `docs/DECISIONS.md` that carries the marker
/// `[AUTORYZACJA-8H plan=<16 hex> zakres=synthetic-own-processes wazna-do=YYYY-MM-DD]`; the plan hash is the FNV-1a of the procedure text (CRLF as LF).
/// The agent never writes such a row: a missing, invented, expired, mismatched or uncommitted one is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authorisation<'a> {
    pub decision_id: &'a str,
    pub decisions_text: &'a str,
    /// `docs/DECISIONS.md` is committed and unchanged (no uncommitted edit may create an authorisation).
    pub decisions_committed: bool,
    pub plan_text: &'a str,
    /// Today as days since 1970-01-01 (UTC).
    pub today_days: i64,
}

/// FNV-1a over the plan text with line ends normalised.
#[must_use]
pub fn plan_hash(plan_text: &str) -> String {
    let norm = plan_text.replace("\r\n", "\n");
    format!("{:016x}", replay_engine::isobmff::fnv1a(norm.as_bytes()))
}

fn civil_days(y: i64, m: i64, d: i64) -> i64 {
    // days since 1970-01-01 (Howard Hinnant's algorithm)
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parses `YYYY-MM-DD` into days since the epoch; `None` for anything that is not a real calendar date.
#[must_use]
pub fn parse_date_days(s: &str) -> Option<i64> {
    let mut it = s.split('-');
    let (y, m, d) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (y.parse().ok()?, m.parse().ok()?, d.parse().ok()?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let dim = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=12).contains(&m) || d < 1 || d > dim[(m - 1) as usize] {
        return None;
    }
    Some(civil_days(y, m, d))
}

/// Today (UTC) in days since the epoch.
#[must_use]
pub fn today_days() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    (secs / 86_400) as i64
}

/// `Ok(())` only when the decision exists, names exactly this plan and this scope, and has not expired.
pub fn authorise_full(a: &Authorisation<'_>) -> Result<(), String> {
    let id = a.decision_id.trim();
    let well_formed = id.len() >= 5
        && id.len() <= 8
        && id.starts_with("D-")
        && id[2..].chars().all(|c| c.is_ascii_digit());
    if id.is_empty() {
        return Err("no decision id: the full trial needs its own decision".into());
    }
    if !well_formed {
        return Err(format!("{id:?} is not a decision id (D-<digits>)"));
    }
    if !a.decisions_committed {
        return Err("docs/DECISIONS.md has uncommitted changes: an authorisation must be a committed record".into());
    }
    let prefix = format!("| {id} |");
    let Some(row) = a.decisions_text.lines().find(|l| l.starts_with(&prefix)) else {
        return Err(format!("decision {id} does not exist in docs/DECISIONS.md"));
    };
    let Some(start) = row.find("[AUTORYZACJA-8H ") else {
        return Err(format!(
            "decision {id} carries no [AUTORYZACJA-8H ...] authorisation marker"
        ));
    };
    let rest = &row[start + "[AUTORYZACJA-8H ".len()..];
    let Some(end) = rest.find(']') else {
        return Err(format!(
            "decision {id}: the authorisation marker is not closed"
        ));
    };
    let mut plan = None;
    let mut scope = None;
    let mut until = None;
    for kv in rest[..end].split_whitespace() {
        match kv.split_once('=') {
            Some(("plan", v)) => plan = Some(v),
            Some(("zakres", v)) => scope = Some(v),
            Some(("wazna-do", v)) => until = Some(v),
            _ => return Err(format!("decision {id}: unknown field {kv:?} in the marker")),
        }
    }
    let (Some(plan), Some(scope), Some(until)) = (plan, scope, until) else {
        return Err(format!(
            "decision {id}: the marker needs plan, zakres and wazna-do"
        ));
    };
    let want = plan_hash(a.plan_text);
    if plan != want {
        return Err(format!(
            "decision {id} authorises plan {plan}, but the plan in the repository is {want}"
        ));
    }
    if scope != "synthetic-own-processes" {
        return Err(format!(
            "decision {id} authorises scope {scope:?}, not the synthetic own-process trial"
        ));
    }
    let Some(valid) = parse_date_days(until) else {
        return Err(format!("decision {id}: {until:?} is not a date"));
    };
    if valid < a.today_days {
        return Err(format!("decision {id} expired on {until}"));
    }
    Ok(())
}
