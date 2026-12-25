//! Thumbnail generator of the library window: one representative frame (about 1 s into the clip, or the first frame of a shorter clip) decoded by
//! the limited H.264 player, scaled on the GPU, letterboxed into a fixed 160x90 RGB tile. Runs on the thumbnail service's worker threads; each
//! worker lazily creates its own D3D11 device on first use (so a library that shows only cached thumbnails never creates one).
//!
//! Gate before the backend (L-41, hostile files): the pure-std container probe refuses damaged files and non-H.264 codecs; only then does
//! Media Foundation see the file. Decoding is bounded by a time limit; a clip that does not produce a frame yields an error → placeholder.

use library::thumbs::{Thumb, ThumbGenerator};
use media_core::probe::{ProbeLimits, probe_file};
use playback_poc::clock::HNS_PER_S;
use playback_poc::media::Gpu;
use playback_poc::player::{Event, VideoPlayer, new_clock};
use std::cell::RefCell;
use std::path::Path;
use std::time::{Duration, Instant};

thread_local! {
    static GPU: RefCell<Option<Result<Gpu, String>>> = const { RefCell::new(None) };
}

/// Time allowed for decoding one thumbnail.
const FRAME_TIMEOUT: Duration = Duration::from_secs(6);

/// The generator.
#[derive(Debug, Default)]
pub struct MfThumbGenerator;

fn fit(src: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let s = (f64::from(max.0) / f64::from(src.0.max(1)))
        .min(f64::from(max.1) / f64::from(src.1.max(1)));
    let even = |v: f64| (((v * s) as u32).max(2)) & !1;
    (
        even(f64::from(src.0)).min(max.0),
        even(f64::from(src.1)).min(max.1),
    )
}

/// Copies an RGBA picture centred into a `tile.0 x tile.1` RGB tile (dark letterbox).
fn compose(rgba: &[u8], size: (u32, u32), tile: (u32, u32)) -> Vec<u8> {
    let (tw, th) = (tile.0 as usize, tile.1 as usize);
    let mut out = vec![18u8; tw * th * 3];
    let (w, h) = (size.0 as usize, size.1 as usize);
    let (ox, oy) = (tw.saturating_sub(w) / 2, th.saturating_sub(h) / 2);
    for y in 0..h.min(th) {
        for x in 0..w.min(tw) {
            let s = (y * w + x) * 4;
            let d = ((oy + y) * tw + ox + x) * 3;
            if let (Some(px), Some(dst)) = (rgba.get(s..s + 3), out.get_mut(d..d + 3)) {
                dst.copy_from_slice(px);
            }
        }
    }
    out
}

impl ThumbGenerator for MfThumbGenerator {
    fn idle(&self) {
        // release this worker's D3D11 device, DXGI manager and (through them) the driver's decoder pools; the next request creates them again
        GPU.with(|cell| {
            if let Some(Ok(gpu)) = cell.borrow_mut().take() {
                gpu.flush_and_clear();
            }
        });
    }

    fn generate(&self, path: &Path, max: (u32, u32)) -> Result<Thumb, String> {
        let p = path.to_str().ok_or("ścieżka nie jest poprawnym Unicode")?;
        let meta = probe_file(path, &ProbeLimits::default(), None)
            .map_err(|e| format!("kontrola kontenera: {e}"))?;
        let video = meta.video.as_ref().ok_or("brak ścieżki wideo")?;
        if video.codec != "h264" {
            return Err(format!(
                "kodek {} nie jest dekodowany przez ograniczony backend",
                video.codec
            ));
        }
        let src = (video.width.unwrap_or(1920), video.height.unwrap_or(1080));
        let out = fit(src, max);
        let seek_hns = if meta.duration_ms.is_some_and(|d| d > 1500) {
            HNS_PER_S
        } else {
            0
        };
        GPU.with(|cell| {
            let mut slot = cell.borrow_mut();
            let gpu = slot
                .get_or_insert_with(|| Gpu::new(None))
                .as_ref()
                .map_err(Clone::clone)?;
            render(p, gpu, out, max, seek_hns)
        })
    }
}

/// Decodes one frame of `p` on `gpu` and composes the tile.
fn render(
    p: &str,
    gpu: &Gpu,
    out: (u32, u32),
    max: (u32, u32),
    seek_hns: i64,
) -> Result<Thumb, String> {
    let clock = new_clock(0);
    let mut player = VideoPlayer::open_scaled(p, gpu, true, false, clock, Some(out), true)?;
    player.seek(seek_hns, false);
    let deadline = Instant::now() + FRAME_TIMEOUT;
    let mut buf = Vec::new();
    loop {
        if Instant::now() > deadline {
            return Err("limit czasu dekodowania miniatury".into());
        }
        match player.step(Duration::from_millis(50), false)? {
            Event::Presented { .. } => break,
            Event::EndOfStream => return Err("brak klatki do miniatury".into()),
            _ => {}
        }
    }
    let (w, h) = player.read_back(&mut buf)?;
    drop(player);
    crate::sample_vram(gpu);
    Ok(Thumb {
        w: max.0,
        h: max.1,
        rgb: compose(&buf, (w, h), max),
    })
}

#[cfg(test)]
mod tests {
    use super::{MfThumbGenerator, compose, fit};
    use library::thumbs::ThumbGenerator;
    use media_core::synth::{Mp4Track, mp4};
    use playback_poc::sysinfo::handles;
    use std::path::Path;
    use std::time::{Duration, Instant};

    const PER_BATCH: u32 = 20;
    /// Before the correction of L-381 a batch of 20 left 80 handles.
    const GROWTH_LIMIT: u32 = 10;

    /// Handles of this process once their number has not changed for 600 ms (bounded).
    fn settled_handles() -> u32 {
        let start = Instant::now();
        let (mut last, mut since) = (handles(), Instant::now());
        while since.elapsed() < Duration::from_millis(600) {
            assert!(start.elapsed() < Duration::from_secs(10), "never settles");
            std::thread::sleep(Duration::from_millis(30));
            let now = handles();
            if now != last {
                (last, since) = (now, Instant::now());
            }
        }
        last
    }

    /// Asks for the thumbnails of `n` new clips that carry complete metadata and no picture. Each has to be refused by Media Foundation itself: a
    /// refusal by an earlier check would say nothing about its handles.
    fn refused_batch(dir: &Path, batch: u32, n: u32) -> u32 {
        for i in 0..n {
            let video = Mp4Track::video(1, b"avc1", 1920, 1080, 60, 600 + i);
            let clip = mp4(&[video, Mp4Track::audio(2, 2, 48_000, 11)], 10_000, i, 0);
            let path = dir.join(format!("b{batch}-{i}.mp4"));
            std::fs::write(&path, clip).expect("clip");
            let e = MfThumbGenerator.generate(&path, (160, 90)).err();
            let e = e.expect("there is no picture in the clip");
            assert!(e.contains("0xC00D36C4"), "not from Media Foundation: {e}");
        }
        MfThumbGenerator.idle();
        settled_handles()
    }

    /// What the child process says: the handles after the warm-up and after each of two equal batches.
    fn check(told: &[String]) -> Result<(), String> {
        let [line] = told else {
            return Err(format!("not exactly one measurement: {told:?}"));
        };
        let n: Vec<u32> = line.split(' ').filter_map(|w| w.parse().ok()).collect();
        match n[..] {
            [warm, first, second] if warm > 0 => {
                if first < warm + GROWTH_LIMIT && second < first + GROWTH_LIMIT {
                    Ok(())
                } else {
                    Err(format!("handles stay behind: {line}"))
                }
            }
            _ => Err(format!("incomplete: {line}")),
        }
    }

    /// L-381: a clip that Media Foundation refuses costs no handles for good. The count is process-wide, so the batches run in a child process that
    /// runs this one test only; started alone with the same arguments, the test measures directly.
    #[test]
    fn clips_refused_by_media_foundation_leave_no_handles_behind() {
        const FULL: &str = concat!(
            module_path!(),
            "::clips_refused_by_media_foundation_leave_no_handles_behind"
        );
        let name = FULL.split_once("::").expect("crate name").1;
        let alone = ["--exact", name, "--test-threads=1", "--nocapture"];
        if std::env::args().skip(1).eq(alone) {
            // an ordinary path, as the application passes it, not the verbatim form of the evidence folder
            let dir = crate::test_evidence::fresh_dir("refused-clips");
            let dir = dir.to_str().expect("path").trim_start_matches(r"\\?\");
            let dir = Path::new(dir);
            let warm = refused_batch(dir, 0, PER_BATCH / 2);
            let first = refused_batch(dir, 1, PER_BATCH);
            let second = refused_batch(dir, 2, PER_BATCH);
            let line = format!("{warm} {first} {second}");
            println!("\nMEASURED {line}");
            check(&[line]).unwrap_or_else(|e| panic!("{e}"));
            return;
        }
        let exe = std::env::current_exe().expect("exe");
        let mut spec = proc_job::HelperSpec::new(exe, proc_job::args(alone));
        spec.timeout = Some(Duration::from_secs(90));
        let (mut told, mut passed) = (Vec::new(), 0);
        let out = proc_job::run_helper(&spec, &|| false, &mut |l| {
            told.extend(l.strip_prefix("MEASURED ").map(str::to_string));
            passed += u32::from(l.starts_with("test result: ok. 1 passed; 0 failed; 0 ignored;"));
        })
        .expect("the child process");
        assert!(
            out.end == proc_job::HelperEnd::Exited(0) && passed == 1,
            "{out:?} {told:?}"
        );
        println!("handles after the warm-up and two batches: {told:?}");
        check(&told).unwrap_or_else(|e| panic!("{e}"));
    }

    /// A file that another program still holds open for writing reaches Media Foundation instead of failing with a sharing violation.
    #[test]
    fn a_clip_held_open_for_writing_is_still_opened() {
        let dir = crate::test_evidence::fresh_dir("clip-held");
        let path = dir.join("held.mp4");
        let video = Mp4Track::video(1, b"avc1", 1920, 1080, 60, 600);
        std::fs::write(&path, mp4(&[video], 10_000, 1, 0)).expect("clip");
        let writer = std::fs::OpenOptions::new().write(true).open(&path);
        let writer = writer.expect("writer");
        let e = MfThumbGenerator.generate(&path, (160, 90)).err();
        let e = e.expect("there is no picture in the clip");
        assert!(e.contains("0xC00D36C4"), "not from Media Foundation: {e}");
        drop(writer);
    }

    #[test]
    fn the_handle_check_sees_growth_and_missing_measurements() {
        let told = |s: &str| check(&[s.to_string()]);
        assert_eq!(told("278 278 279"), Ok(()));
        for wrong in [
            "589 670 750",
            "278 278 288",
            "278 288 288",
            "278 278",
            "0 0 0",
            "",
        ] {
            assert!(told(wrong).is_err(), "{wrong:?}");
        }
        assert!(check(&[]).is_err());
        assert!(check(&["1 1 1".into(), "1 1 1".into()]).is_err());
    }

    #[test]
    fn letterbox_keeps_the_tile_size_and_centres_the_picture() {
        assert_eq!(fit((1920, 1080), (160, 90)), (160, 90));
        assert_eq!(fit((1080, 1920), (160, 90)), (50, 90)); // 50.6 rounded down to even
        let rgba = vec![200u8; 50 * 90 * 4];
        let t = compose(&rgba, (50, 90), (160, 90));
        assert_eq!(t.len(), 160 * 90 * 3);
        assert_eq!(&t[0..3], &[18, 18, 18], "bar on the left");
        let mid = (45 * 160 + 80) * 3;
        assert_eq!(&t[mid..mid + 3], &[200, 200, 200], "picture in the middle");
    }
}
