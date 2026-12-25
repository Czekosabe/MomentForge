//! Plain-language text of plans, blockers and errors, in Polish (the plain names) or in the language the caller names (`*_in`). A button must never hide an
//! approximate cut: this is what the dialog shows before anything is written.

use edit_core::edl::EditError;
use edit_core::exact::{ExactBlocker, ExactSavePlan};
use edit_core::fastcut::{FastCutError, SnapPolicy};
use edit_core::plan::{Blocker, FastSavePlan, Note, SegmentPlan};
use edit_core::savesafe::SaveError;
use edit_core::time::Time;
use export_core::lang::MsgLang;

fn secs(t: Time) -> String {
    t.to_string()
}

/// `pl` or `en`, by the language.
fn w(lang: MsgLang, pl: &'static str, en: &'static str) -> &'static str {
    match lang {
        MsgLang::Pl => pl,
        MsgLang::En => en,
    }
}

fn frames(n: i64, lang: MsgLang) -> String {
    let a = n.unsigned_abs();
    if lang == MsgLang::En {
        return format!("{a} {}", if a == 1 { "frame" } else { "frames" });
    }
    let word = match a {
        1 => "klatka",
        2..=4 => "klatki",
        _ => "klatek",
    };
    format!("{a} {word}")
}

/// One line per boundary that differs from the selection; empty when the segment is exact.
fn segment_lines(i: usize, s: &SegmentPlan, lang: MsgLang) -> Vec<String> {
    let en = lang == MsgLang::En;
    let c = &s.cut;
    let mut out = Vec::new();
    let label = format!("{} {}", w(lang, "Zakres", "Range"), i + 1);
    if c.start_delta != Time::ZERO {
        let (dir, why) = if c.lead_in_frames > 0 {
            (
                w(lang, "wcześniej", "earlier"),
                w(
                    lang,
                    "klip musi zacząć się od klatki kluczowej, więc zaczyna się wcześniej niż wybrano",
                    "the clip has to start at a key frame, so it starts earlier than chosen",
                ),
            )
        } else {
            (
                w(lang, "później", "later"),
                w(
                    lang,
                    "pierwsza klatka kluczowa po wybranym początku jest później niż wybrany początek",
                    "the first key frame after the chosen start is later than the chosen start",
                ),
            )
        };
        let d = c.start_delta.abs().unwrap_or(c.start_delta);
        out.push(format!(
            "{label}: {}: {} ({} {}), {} {} {dir} ({}); {why}.",
            w(lang, "początek zapisanego klipu", "start of the saved clip"),
            secs(c.video.first_pts),
            w(lang, "wybrano", "chosen"),
            secs(c.wanted_first),
            w(lang, "czyli", "that is"),
            secs(d),
            frames(c.lead_in_frames, lang)
        ));
    }
    if c.end_delta != Time::ZERO {
        let (dir, why) = if c.tail_frames > 0 {
            (
                w(lang, "później", "later"),
                w(
                    lang,
                    "koniec musi wypaść na granicy, od której można kopiować bez ponownego kodowania",
                    "the end has to fall on a boundary that can be copied without re-encoding",
                ),
            )
        } else {
            (
                w(lang, "wcześniej", "earlier"),
                w(
                    lang,
                    "ostatnie klatki zależą od klatek poza wybranym zakresem",
                    "the last frames depend on frames outside the chosen range",
                ),
            )
        };
        let d = c.end_delta.abs().unwrap_or(c.end_delta);
        out.push(format!(
            "{label}: {}: {} ({} {}), {} {} {dir} ({}); {why}.",
            w(lang, "koniec zapisanego klipu", "end of the saved clip"),
            secs(c.video.end),
            w(lang, "wybrano", "chosen"),
            secs(c.wanted_end),
            w(lang, "czyli", "that is"),
            secs(d),
            frames(c.tail_frames, lang)
        ));
    }
    for a in &s.audio {
        if let Some(g) = a.start_gap
            && g > Time::ZERO
        {
            out.push(if en {
                format!("{label}: track {}: the sound starts {} after the start of the picture (audio packets are not cut).", a.id, secs(g))
            } else {
                format!("{label}: ścieżka {}: dźwięk zaczyna się {} po początku obrazu (pakiety audio nie są cięte).", a.id, secs(g))
            });
        }
        if let Some(o) = a.end_overshoot
            && o > Time::ZERO
        {
            out.push(if en {
                format!("{label}: track {}: the sound ends {} after the end of the picture (audio packets are not cut).", a.id, secs(o))
            } else {
                format!("{label}: ścieżka {}: dźwięk kończy się {} po końcu obrazu (pakiety audio nie są cięte).", a.id, secs(o))
            });
        }
    }
    for n in &s.notes {
        match n {
            Note::AudioDiscontinuity { track, at, length } => {
                let what = if *length > Time::ZERO {
                    w(lang, "przerwa", "a gap")
                } else {
                    w(lang, "nakładanie", "an overlap")
                };
                let size = secs(length.abs().unwrap_or(*length));
                out.push(if en {
                    format!("{label}: track {track}: the source has {what} of {size} at {} (copied unchanged).", secs(*at))
                } else {
                    format!("{label}: ścieżka {track}: w źródle jest {what} {size} przy {} (kopiowane bez zmian).", secs(*at))
                });
            }
            Note::AudioEmpty { track } => out.push(if en {
                format!("{label}: track {track} has no packet in this range.")
            } else {
                format!("{label}: ścieżka {track} nie ma w tym zakresie żadnego pakietu.")
            }),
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

/// Text of a plan, in Polish.
#[must_use]
pub fn plan_text(plan: &FastSavePlan) -> PlanText {
    plan_text_in(plan, MsgLang::Pl)
}

/// [`plan_text`] in the language the caller names.
#[must_use]
pub fn plan_text_in(plan: &FastSavePlan, lang: MsgLang) -> PlanText {
    let en = lang == MsgLang::En;
    let mut lines = Vec::new();
    for (i, s) in plan.segments().enumerate() {
        lines.extend(segment_lines(i, s, lang));
    }
    let policy = match plan.policy {
        SnapPolicy::Cover => w(
            lang,
            "obejmij wybrany zakres (klip może być dłuższy)",
            "cover the chosen range (the clip may be longer)",
        ),
        SnapPolicy::Inside => w(
            lang,
            "zostań wewnątrz wybranego zakresu (klip może być krótszy)",
            "stay inside the chosen range (the clip may be shorter)",
        ),
    };
    let total: Time = plan
        .files
        .iter()
        .map(|f| f.video_duration)
        .fold(Time::ZERO, |a, b| a.checked_add(b).unwrap_or(a));
    let title = if en && plan.exact {
        format!(
            "The fast cut is exact: the boundaries of the saved clip equal the chosen ones. Total picture time: {}.",
            secs(total)
        )
    } else if en {
        format!(
            "The fast cut is NOT exact (mode: {policy}). Total picture time: {}. The boundaries below differ from the chosen ones:",
            secs(total)
        )
    } else if plan.exact {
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
    s: &crate::exact::ExactSettings,
) -> PlanText {
    exact_plan_text_in(plan, fmt, s, MsgLang::Pl)
}

/// [`exact_plan_text`] in the language the caller names.
#[must_use]
pub fn exact_plan_text_in(
    plan: &ExactSavePlan,
    fmt: &crate::exact::PlannedFormat,
    _s: &crate::exact::ExactSettings,
    lang: MsgLang,
) -> PlanText {
    let en = lang == MsgLang::En;
    let mut lines = Vec::new();
    let mut n = 0usize;
    for f in &plan.files {
        for seg in &f.segments {
            n += 1;
            let label = format!("{} {n}", w(lang, "Zakres", "Range"));
            lines.push(format!(
                "{label}: {} {}–{} ({}), {} {} → {}{}.",
                w(lang, "klatki", "frames"),
                seg.first_frame.rank,
                seg.last_frame.rank,
                frames(i64::try_from(seg.frames).unwrap_or(i64::MAX), lang),
                w(lang, "obraz", "picture"),
                secs(seg.start),
                secs(seg.end),
                if f.segments.len() > 1 {
                    format!(
                        ", {} {}",
                        w(lang, "w pliku od", "in the file from"),
                        secs(seg.out_start)
                    )
                } else {
                    String::new()
                }
            ));
            if seg.start_delta != Time::ZERO {
                let (start, delta) = (secs(seg.requested.start()), secs(seg.start_delta));
                lines.push(if en {
                    format!("{label}: the chosen start {start} falls between frames; the save starts at the next frame, {delta} later.")
                } else {
                    format!("{label}: wybrany początek {start} wypada między klatkami; zapis zaczyna się od najbliższej następnej klatki, {delta} później.")
                });
            }
            if seg.end_delta != Time::ZERO {
                let (later, d) = if seg.end_delta > Time::ZERO {
                    (true, seg.end_delta)
                } else {
                    (false, seg.end_delta.abs().unwrap_or(seg.end_delta))
                };
                let (by, end) = (secs(d), secs(seg.requested.end()));
                lines.push(if en {
                    let dir = if later { "later" } else { "earlier" };
                    format!("{label}: the last frame ends {by} {dir} than the chosen end {end} (frame boundary).")
                } else {
                    let dir = if later { "później" } else { "wcześniej" };
                    format!("{label}: koniec ostatniej klatki wypada {by} {dir} względem wybranego końca {end} (granica klatki).")
                });
            }
        }
    }
    let total: Time = plan
        .files
        .iter()
        .map(|f| f.duration)
        .fold(Time::ZERO, |a, b| a.checked_add(b).unwrap_or(a));
    lines.push(if en {
        format!(
            "Format: {} container (unchanged), {} picture re-encoded with {}, {} {} audio tracks (each on its own, offsets kept).",
            fmt.container, fmt.video_codec, fmt.encoder, fmt.audio_tracks, fmt.audio_codec
        )
    } else {
        format!(
            "Format: kontener {} (bez zmiany), obraz {} kodowany ponownie koderem {}, {} ścieżek audio {} (każda osobno, z zachowaniem przesunięć).",
            fmt.container, fmt.video_codec, fmt.encoder, fmt.audio_tracks, fmt.audio_codec
        )
    });
    lines.push(format!(
        "{}: {}.",
        w(lang, "Sterowanie jakością", "Quality control"),
        fmt.rate_control
    ));
    for t in plan
        .tracks
        .iter()
        .filter(|t| (t.gain - 1.0).abs() > f32::EPSILON)
    {
        lines.push(if en {
            format!(
                "Track {}: volume ×{:.2} will be written permanently into the saved file.",
                t.id, t.gain
            )
        } else {
            format!(
                "Ścieżka {}: głośność ×{:.2} zostanie wpisana na stałe w zapisany plik.",
                t.id, t.gain
            )
        });
    }
    lines.push(
        w(
            lang,
            "Obraz i dźwięk są kodowane ponownie: jakość jest zbliżona, ale nie identyczna z oryginałem. Zmienna liczba klatek na sekundę jest zachowana (czasy klatek nie są zaokrąglane do stałej).",
            "Picture and sound are re-encoded: the quality is close to the original but not identical. A variable frame rate is kept (frame times are not rounded to a constant one).",
        )
        .to_string(),
    );
    lines.push(
        w(
            lang,
            "Rozmiar pliku nie jest ograniczany; dysk jest sprawdzany przed zapisem.",
            "The file size is not limited; the disk is checked before saving.",
        )
        .to_string(),
    );
    PlanText {
        exact: true,
        title: format!(
            "{}: {}.",
            w(
                lang,
                "Dokładny zapis: obraz jest wycięty do klatki. Łączny czas obrazu",
                "Exact save: the picture is cut to the frame. Total picture time"
            ),
            secs(total)
        ),
        lines,
    }
}

/// Polish text of an exact-save blocker.
#[must_use]
pub fn exact_blocker_text(b: &ExactBlocker) -> String {
    exact_blocker_text_in(b, MsgLang::Pl)
}

/// [`exact_blocker_text`] in the language the caller names.
#[must_use]
pub fn exact_blocker_text_in(b: &ExactBlocker, lang: MsgLang) -> String {
    if lang == MsgLang::En {
        return match b {
            ExactBlocker::NoRanges => "No range is chosen.".into(),
            ExactBlocker::NoFrameInRange { id } => format!(
                "Range {} holds no picture frame (it is shorter than one frame).",
                id.0
            ),
            ExactBlocker::TrackMissingInSource { track } => {
                format!("The source file has no audio track {track}.")
            }
            ExactBlocker::Arithmetic { id } => {
                format!("Range {}: time outside the range of the calculation.", id.0)
            }
        };
    }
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
    blocker_text_in(b, MsgLang::Pl)
}

/// [`blocker_text`] in the language the caller names.
#[must_use]
pub fn blocker_text_in(b: &Blocker, lang: MsgLang) -> String {
    if lang == MsgLang::En {
        return match b {
            Blocker::NoRanges => "No range is chosen.".into(),
            Blocker::UnknownAudioOffset { track, why } => format!(
                "The position of track {track} against the picture cannot be established ({why}). Leave this track out of the file or use exact save."
            ),
            Blocker::BakedGain { track } => format!(
                "Track {track}: writing the volume into the file needs re-encoding (use exact save or export). Turn the permanent volume off or leave the track out."
            ),
            Blocker::TrackMissingInSource { track } => {
                format!("The source file has no track {track}.")
            }
            Blocker::Range { id, error } => {
                format!("Range #{}: {}", id.0, fast_cut_error_text(error, lang))
            }
        };
    }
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
        Blocker::Range { id, error } => {
            format!("Zakres #{}: {}", id.0, fast_cut_error_text(error, lang))
        }
    }
}

fn fast_cut_error_text(e: &FastCutError, lang: MsgLang) -> String {
    if lang == MsgLang::En {
        return match e {
            FastCutError::NoFrameInRange => "there is no frame in the chosen range.".into(),
            FastCutError::NoCleanStart => "there is no frame copying can start from without picture errors (a stream with open GOPs). Exact save is needed.".into(),
            FastCutError::NothingLeftAfterSnap => "nothing is left after moving to key frames; choose the mode that covers the range, or a longer range.".into(),
            FastCutError::Time(t) => format!("time error: {t}"),
        };
    }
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
    edit_error_text_in(e, MsgLang::Pl)
}

/// [`edit_error_text`] in the language the caller names.
#[must_use]
pub fn edit_error_text_in(e: &EditError, lang: MsgLang) -> String {
    if lang == MsgLang::En {
        return match e {
            EditError::NotPositive => "a range has to end after its start.".into(),
            EditError::OutOfBounds { .. } => "a range has to lie inside the recording.".into(),
            EditError::Overlaps(id) => format!(
                "the range would overlap range #{}. Ranges cannot overlap — nothing was changed.",
                id.0
            ),
            EditError::Duplicate(id) => format!("this range is already chosen (#{}).", id.0),
            EditError::UnknownRange(id) => format!("there is no range #{}.", id.0),
            EditError::TooMany => "too many ranges.".into(),
            EditError::UnknownTrack(t) => format!("there is no audio track “{t}”."),
            EditError::NotAdjacent => "the ranges do not adjoin.".into(),
            EditError::SplitOutside => "the split point has to lie inside the range.".into(),
            EditError::BadGain => "the volume has to be a number from 0 to 200%.".into(),
        };
    }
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
    save_error_text_in(e, MsgLang::Pl)
}

/// [`save_error_text`] in the language the caller names. The detail inside (from the system or from FFmpeg) is passed through unchanged.
#[must_use]
pub fn save_error_text_in(e: &SaveError, lang: MsgLang) -> String {
    if lang == MsgLang::En {
        return match e {
            SaveError::SourceChanged(w) => format!(
                "The source file changed since it was opened ({w}). Nothing was saved. Open the clip again."
            ),
            SaveError::Collision(p) => format!(
                "The file {} already exists — it was not overwritten. Change the name.",
                p.display()
            ),
            SaveError::BadName(w) => format!("File name not allowed: {w}"),
            SaveError::NoSpace { needed, free } => format!(
                "Not enough space on the destination disk: about {} MiB needed, {} MiB free.",
                needed / (1 << 20),
                free / (1 << 20)
            ),
            SaveError::Io(m) => format!("File error: {m}"),
            SaveError::Cancelled => {
                "Cancelled. The unfinished temporary file was removed; the original was not changed."
                    .into()
            }
            SaveError::WriteFailed(m) => {
                format!("The save failed: {m}. The unfinished temporary file was removed.")
            }
            SaveError::VerifyFailed(m) => {
                format!("The saved file did not pass verification and was not kept: {m}")
            }
            SaveError::Panicked => {
                "The save ended with an unexpected error; nothing was published.".into()
            }
        };
    }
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

    /// The English interface shows none of the Polish wording, and the same numbers.
    #[test]
    fn the_english_texts_are_english_and_keep_the_numbers() {
        use edit_core::edl::{EditError, RangeId};
        let polish = |t: &str| t.chars().any(|c| "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ".contains(c));
        let f = facts();
        for policy in [SnapPolicy::Cover, SnapPolicy::Inside] {
            let p = plan_fast_save(&doc(&f, 1500, 4500), &f, policy).unwrap();
            let (pl, en) = (plan_text(&p), plan_text_in(&p, MsgLang::En));
            assert_eq!(pl.lines.len(), en.lines.len());
            assert!(
                !polish(&en.title) && !en.lines.iter().any(|l| polish(l)),
                "{en:?}"
            );
            assert!(en.title.contains("NOT exact"), "{}", en.title);
            let digits = |l: &str| l.chars().filter(char::is_ascii_digit).collect::<String>();
            for (a, b) in pl.lines.iter().zip(&en.lines) {
                assert_eq!(digits(a), digits(b), "{a} / {b}");
            }
        }
        let id = RangeId(7);
        for b in [
            Blocker::NoRanges,
            Blocker::UnknownAudioOffset {
                track: "t".into(),
                why: "x",
            },
            Blocker::BakedGain { track: "t".into() },
            Blocker::TrackMissingInSource { track: "t".into() },
            Blocker::Range {
                id,
                error: FastCutError::NoFrameInRange,
            },
            Blocker::Range {
                id,
                error: FastCutError::NoCleanStart,
            },
            Blocker::Range {
                id,
                error: FastCutError::NothingLeftAfterSnap,
            },
        ] {
            let t = blocker_text_in(&b, MsgLang::En);
            assert!(!polish(&t) && t != blocker_text(&b), "{t}");
        }
        for b in [
            ExactBlocker::NoRanges,
            ExactBlocker::NoFrameInRange { id },
            ExactBlocker::TrackMissingInSource { track: "t".into() },
            ExactBlocker::Arithmetic { id },
        ] {
            let t = exact_blocker_text_in(&b, MsgLang::En);
            assert!(!polish(&t) && t != exact_blocker_text(&b), "{t}");
        }
        for e in [
            EditError::NotPositive,
            EditError::Overlaps(id),
            EditError::Duplicate(id),
            EditError::UnknownRange(id),
            EditError::TooMany,
            EditError::UnknownTrack("t".into()),
            EditError::NotAdjacent,
            EditError::SplitOutside,
            EditError::BadGain,
        ] {
            let t = edit_error_text_in(&e, MsgLang::En);
            assert!(!polish(&t) && t != edit_error_text(&e), "{t}");
        }
        for e in [
            SaveError::SourceChanged("x".into()),
            SaveError::Collision("a.mp4".into()),
            SaveError::BadName("x".into()),
            SaveError::NoSpace {
                needed: 5 << 20,
                free: 1 << 20,
            },
            SaveError::Io("x".into()),
            SaveError::Cancelled,
            SaveError::WriteFailed("x".into()),
            SaveError::VerifyFailed("x".into()),
            SaveError::Panicked,
        ] {
            let t = save_error_text_in(&e, MsgLang::En);
            assert!(!polish(&t) && t != save_error_text(&e), "{t}");
        }
    }
}
