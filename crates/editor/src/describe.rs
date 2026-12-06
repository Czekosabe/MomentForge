//! Plain-language (Polish, the language of the interface) text of plans, blockers and errors. A button must never hide an approximate cut: this is
//! what the dialog shows before anything is written.

use edit_core::edl::EditError;
use edit_core::exact::{ExactBlocker, ExactSavePlan};
use edit_core::fastcut::{FastCutError, SnapPolicy};
use edit_core::plan::{Blocker, FastSavePlan, Note, SegmentPlan};
use edit_core::savesafe::SaveError;
use edit_core::time::Time;

fn secs(t: Time) -> String {
    t.to_string()
}

fn frames(n: i64) -> String {
    let a = n.unsigned_abs();
    let word = match a {
        1 => "klatka",
        2..=4 => "klatki",
        _ => "klatek",
    };
    format!("{a} {word}")
}

/// One line per boundary that differs from the selection; empty when the segment is exact.
fn segment_lines(i: usize, s: &SegmentPlan) -> Vec<String> {
    let c = &s.cut;
    let mut out = Vec::new();
    let label = format!("Zakres {}", i + 1);
    if c.start_delta != Time::ZERO {
        let (dir, why) = if c.lead_in_frames > 0 {
            (
                "wcześniej",
                "klip musi zacząć się od klatki kluczowej, więc zaczyna się wcześniej niż wybrano",
            )
        } else {
            (
                "później",
                "pierwsza klatka kluczowa po wybranym początku jest później niż wybrany początek",
            )
        };
        let d = c.start_delta.abs().unwrap_or(c.start_delta);
        out.push(format!(
            "{label}: początek zapisanego klipu: {} (wybrano {}), czyli {} {dir} ({}); {why}.",
            secs(c.video.first_pts),
            secs(c.wanted_first),
            secs(d),
            frames(c.lead_in_frames)
        ));
    }
    if c.end_delta != Time::ZERO {
        let (dir, why) = if c.tail_frames > 0 {
            (
                "później",
                "koniec musi wypaść na granicy, od której można kopiować bez ponownego kodowania",
            )
        } else {
            (
                "wcześniej",
                "ostatnie klatki zależą od klatek poza wybranym zakresem",
            )
        };
        let d = c.end_delta.abs().unwrap_or(c.end_delta);
        out.push(format!(
            "{label}: koniec zapisanego klipu: {} (wybrano {}), czyli {} {dir} ({}); {why}.",
            secs(c.video.end),
            secs(c.wanted_end),
            secs(d),
            frames(c.tail_frames)
        ));
    }
    for a in &s.audio {
        if let Some(g) = a.start_gap
            && g > Time::ZERO
        {
            out.push(format!("{label}: ścieżka {}: dźwięk zaczyna się {} po początku obrazu (pakiety audio nie są cięte).", a.id, secs(g)));
        }
        if let Some(o) = a.end_overshoot
            && o > Time::ZERO
        {
            out.push(format!("{label}: ścieżka {}: dźwięk kończy się {} po końcu obrazu (pakiety audio nie są cięte).", a.id, secs(o)));
        }
    }
    for n in &s.notes {
        match n {
            Note::AudioDiscontinuity { track, at, length } => {
                let what = if *length > Time::ZERO {
                    "przerwa"
                } else {
                    "nakładanie"
                };
                out.push(format!("{label}: ścieżka {track}: w źródle jest {what} {} przy {} (kopiowane bez zmian).", secs(length.abs().unwrap_or(*length)), secs(*at)));
            }
            Note::AudioEmpty { track } => out.push(format!(
                "{label}: ścieżka {track} nie ma w tym zakresie żadnego pakietu."
            )),
        }
    }
    out
}

/// What a fast save will really produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanText {
    /// True when every boundary equals the selection (no confirmation needed).
    pub exact: bool,
    /// Headline.
    pub title: String,
    /// Lines to show; boundary differences first.
    pub lines: Vec<String>,
}

/// Text of a plan.
#[must_use]
pub fn plan_text(plan: &FastSavePlan) -> PlanText {
    let mut lines = Vec::new();
    for (i, s) in plan.segments().enumerate() {
        lines.extend(segment_lines(i, s));
    }
    let policy = match plan.policy {
        SnapPolicy::Cover => "obejmij wybrany zakres (klip może być dłuższy)",
        SnapPolicy::Inside => "zostań wewnątrz wybranego zakresu (klip może być krótszy)",
    };
    let total: Time = plan
        .files
        .iter()
        .map(|f| f.video_duration)
        .fold(Time::ZERO, |a, b| a.checked_add(b).unwrap_or(a));
    let title = if plan.exact {
        format!(
            "Szybkie cięcie jest dokładne: granice zapisanego klipu równają się wybranym. Łączny czas obrazu: {}.",
            secs(total)
        )
    } else {
        format!(
            "Szybkie cięcie NIE jest dokładne (tryb: {policy}). Łączny czas obrazu: {}. Granice poniżej różnią się od wybranych:",
            secs(total)
        )
    };
    PlanText {
        exact: plan.exact,
        title,
        lines,
    }
}

/// Text of an exact (re-encoding) save: the real frame boundaries, what is written, and what is NOT preserved.
#[must_use]
pub fn exact_plan_text(
    plan: &ExactSavePlan,
    fmt: &crate::exact::PlannedFormat,
    _s: &crate::exact::ExactSettings,
) -> PlanText {
    let mut lines = Vec::new();
    let mut n = 0usize;
    for f in &plan.files {
        for seg in &f.segments {
            n += 1;
            let label = format!("Zakres {n}");
            lines.push(format!(
                "{label}: klatki {}–{} ({}), obraz {} → {}{}.",
                seg.first_frame.rank,
                seg.last_frame.rank,
                frames(i64::try_from(seg.frames).unwrap_or(i64::MAX)),
                secs(seg.start),
                secs(seg.end),
                if f.segments.len() > 1 {
                    format!(", w pliku od {}", secs(seg.out_start))
                } else {
                    String::new()
                }
            ));
            if seg.start_delta != Time::ZERO {
                lines.push(format!(
                    "{label}: wybrany początek {} wypada między klatkami; zapis zaczyna się od najbliższej następnej klatki, {} później.",
                    secs(seg.requested.start()),
                    secs(seg.start_delta)
                ));
            }
            if seg.end_delta != Time::ZERO {
                let (later, d) = if seg.end_delta > Time::ZERO {
                    (true, seg.end_delta)
                } else {
                    (false, seg.end_delta.abs().unwrap_or(seg.end_delta))
                };
                lines.push(format!(
                    "{label}: koniec ostatniej klatki wypada {} {} względem wybranego końca {} (granica klatki).",
                    secs(d),
                    if later { "później" } else { "wcześniej" },
                    secs(seg.requested.end())
                ));
            }
        }
    }
    let total: Time = plan
        .files
        .iter()
        .map(|f| f.duration)
        .fold(Time::ZERO, |a, b| a.checked_add(b).unwrap_or(a));
    lines.push(format!(
        "Format: kontener {} (bez zmiany), obraz {} kodowany ponownie koderem {}, {} ścieżek audio {} (każda osobno, z zachowaniem przesunięć).",
        fmt.container, fmt.video_codec, fmt.encoder, fmt.audio_tracks, fmt.audio_codec
    ));
    lines.push(format!("Sterowanie jakością: {}.", fmt.rate_control));
    for t in plan
        .tracks
        .iter()
        .filter(|t| (t.gain - 1.0).abs() > f32::EPSILON)
    {
        lines.push(format!(
            "Ścieżka {}: głośność ×{:.2} zostanie wpisana na stałe w zapisany plik.",
            t.id, t.gain
        ));
    }
    lines.push(
        "Obraz i dźwięk są kodowane ponownie: jakość jest zbliżona, ale nie identyczna z oryginałem. Zmienna liczba klatek na sekundę jest zachowana (czasy klatek nie są zaokrąglane do stałej)."
            .to_string(),
    );
    lines.push(
        "Rozmiar pliku nie jest ograniczany; dysk jest sprawdzany przed zapisem.".to_string(),
    );
    PlanText {
        exact: true,
        title: format!(
            "Dokładny zapis: obraz jest wycięty do klatki. Łączny czas obrazu: {}.",
            secs(total)
        ),
        lines,
    }
}

/// Polish text of an exact-save blocker.
#[must_use]
pub fn exact_blocker_text(b: &ExactBlocker) -> String {
    match b {
        ExactBlocker::NoRanges => "Nie wybrano żadnego zakresu.".into(),
        ExactBlocker::NoFrameInRange { id } => format!(
            "Zakres {} nie zawiera żadnej klatki obrazu (jest krótszy niż jedna klatka).",
            id.0
        ),
        ExactBlocker::TrackMissingInSource { track } => {
            format!("Ścieżki audio {track} nie ma w pliku źródłowym.")
        }
        ExactBlocker::Arithmetic { id } => format!("Zakres {}: czas poza zakresem obliczeń.", id.0),
    }
}

/// Polish text of a blocker.
#[must_use]
pub fn blocker_text(b: &Blocker) -> String {
    match b {
        Blocker::NoRanges => "Nie wybrano żadnego zakresu.".into(),
        Blocker::UnknownAudioOffset { track, why } => format!(
            "Nie można ustalić położenia ścieżki {track} względem obrazu ({why}). Wyłącz tę ścieżkę z zapisu albo użyj zapisu dokładnego (w przygotowaniu)."
        ),
        Blocker::BakedGain { track } => format!(
            "Ścieżka {track}: wtopienie głośności w plik wymaga ponownego kodowania (zapis dokładny, w przygotowaniu). Wyłącz wtopienie albo ścieżkę."
        ),
        Blocker::TrackMissingInSource { track } => {
            format!("Ścieżki {track} nie ma w pliku źródłowym.")
        }
        Blocker::Range { id, error } => format!("Zakres #{}: {}", id.0, fast_cut_error_text(error)),
    }
}

fn fast_cut_error_text(e: &FastCutError) -> String {
    match e {
        FastCutError::NoFrameInRange => "w wybranym zakresie nie ma żadnej klatki.".into(),
        FastCutError::NoCleanStart => "nie ma klatki, od której można zacząć kopiowanie bez błędów obrazu (strumień z otwartymi GOP). Potrzebny zapis dokładny (w przygotowaniu).".into(),
        FastCutError::NothingLeftAfterSnap => "po dopasowaniu do klatek kluczowych nic nie zostaje; wybierz tryb obejmujący zakres albo dłuższy zakres.".into(),
        FastCutError::Time(t) => format!("błąd czasu: {t}"),
    }
}

/// Polish text of a refused edit.
#[must_use]
pub fn edit_error_text(e: &EditError) -> String {
    match e {
        EditError::NotPositive => "zakres musi kończyć się po swoim początku.".into(),
        EditError::OutOfBounds { .. } => "zakres musi mieścić się w nagraniu.".into(),
        EditError::Overlaps(id) => format!(
            "zakres nakładałby się na zakres #{}. Zakresy nie mogą się nakładać — zostało bez zmian.",
            id.0
        ),
        EditError::Duplicate(id) => format!("ten zakres jest już wybrany (#{}).", id.0),
        EditError::UnknownRange(id) => format!("nie ma zakresu #{}.", id.0),
        EditError::TooMany => "za dużo zakresów.".into(),
        EditError::UnknownTrack(t) => format!("nie ma ścieżki audio „{t}”."),
        EditError::NotAdjacent => "zakresy nie przylegają do siebie.".into(),
        EditError::SplitOutside => "punkt podziału musi leżeć wewnątrz zakresu.".into(),
        EditError::BadGain => "głośność musi być liczbą od 0 do 200%.".into(),
    }
}

/// Polish text of a save error.
#[must_use]
pub fn save_error_text(e: &SaveError) -> String {
    match e {
        SaveError::SourceChanged(w) => format!(
            "Plik źródłowy zmienił się od otwarcia ({w}). Nic nie zapisano. Otwórz klip ponownie."
        ),
        SaveError::Collision(p) => format!(
            "Plik {} już istnieje — nie został nadpisany. Zmień nazwę.",
            p.display()
        ),
        SaveError::BadName(w) => format!("Niedozwolona nazwa pliku: {w}"),
        SaveError::NoSpace { needed, free } => format!(
            "Za mało miejsca na dysku docelowym: potrzeba ok. {} MiB, wolne {} MiB.",
            needed / (1 << 20),
            free / (1 << 20)
        ),
        SaveError::Io(m) => format!("Błąd pliku: {m}"),
        SaveError::Cancelled => {
            "Anulowano. Niedokończony plik tymczasowy usunięto; oryginał nie został zmieniony."
                .into()
        }
        SaveError::WriteFailed(m) => {
            format!("Zapis nie powiódł się: {m}. Niedokończony plik tymczasowy usunięto.")
        }
        SaveError::VerifyFailed(m) => {
            format!("Zapisany plik nie przeszedł weryfikacji i nie został zachowany: {m}")
        }
        SaveError::Panicked => {
            "Zapis zakończył się nieoczekiwanym błędem; nic nie opublikowano.".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use edit_core::edl::{Document, SourceRef};
    use edit_core::index::{AudioIndex, VideoIndex};
    use edit_core::plan::{SourceFacts, plan_fast_save};
    use edit_core::testkit::{StreamShape, audio_packets, video_packets};
    use edit_core::time::TimeBase;

    fn facts() -> SourceFacts {
        let tb = TimeBase::new(1, 15360).unwrap();
        let rate = TimeBase::new(1, 48_000).unwrap();
        SourceFacts {
            video: VideoIndex::new(tb, video_packets(&StreamShape::cfr(3000))).unwrap(),
            audio: vec![
                AudioIndex::new("track:2", rate, audio_packets(0, 1024, 5000), None, None).unwrap(),
            ],
            unindexed: vec![],
        }
    }

    fn doc(f: &SourceFacts, a: i64, b: i64) -> Document {
        let mut d = Document::new(
            SourceRef {
                identity: "x".into(),
                size: 1,
                start: f.video.first_pts(),
                end: f.video.end_time(),
            },
            ["track:2".to_string()],
        );
        d.add(Time::from_millis(a), Time::from_millis(b)).unwrap();
        d
    }

    #[test]
    fn exact_plan_says_exact_and_lists_nothing_to_confirm() {
        let f = facts();
        let p = plan_fast_save(&doc(&f, 0, 10_000), &f, SnapPolicy::Cover).unwrap();
        let t = plan_text(&p);
        assert!(
            t.exact && t.title.contains("dokładne") && !t.title.contains("NIE"),
            "{}",
            t.title
        );
    }

    #[test]
    fn inexact_plan_states_real_boundaries_and_differences() {
        let f = facts();
        let p = plan_fast_save(&doc(&f, 1500, 4500), &f, SnapPolicy::Cover).unwrap();
        let t = plan_text(&p);
        assert!(!t.exact && t.title.contains("NIE jest dokładne"));
        let start = t
            .lines
            .iter()
            .find(|l| l.contains("początek"))
            .expect("a start line");
        assert!(
            start.contains("0:00:01.000")
                && start.contains("0:00:01.500")
                && start.contains("0:00:00.500")
                && start.contains("15 klatek")
                && start.contains("wcześniej"),
            "{start}"
        );
        let p = plan_fast_save(&doc(&f, 1500, 4500), &f, SnapPolicy::Inside).unwrap();
        let t = plan_text(&p);
        assert!(
            t.lines
                .iter()
                .any(|l| l.contains("później") && l.contains("początek")),
            "{:?}",
            t.lines
        );
    }

    #[test]
    fn every_blocker_and_error_has_text() {
        use edit_core::edl::RangeId;
        let b = [
            Blocker::NoRanges,
            Blocker::UnknownAudioOffset {
                track: "t".into(),
                why: "x",
            },
            Blocker::BakedGain { track: "t".into() },
            Blocker::TrackMissingInSource { track: "t".into() },
            Blocker::Range {
                id: RangeId(1),
                error: FastCutError::NoCleanStart,
            },
        ];
        assert!(b.iter().all(|b| !blocker_text(b).is_empty()));
        assert!(blocker_text(&b[4]).contains("otwartymi GOP"));
        for e in [
            SaveError::Cancelled,
            SaveError::Panicked,
            SaveError::Io("x".into()),
            SaveError::NoSpace {
                needed: 5 << 20,
                free: 1 << 20,
            },
        ] {
            assert!(!save_error_text(&e).is_empty());
        }
    }
}
