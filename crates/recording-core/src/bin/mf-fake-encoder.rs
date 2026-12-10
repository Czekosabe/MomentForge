#![forbid(unsafe_code)]
//! Test double of the FFmpeg helper (Task 026): accepts any arguments and never reads its input. By default it sleeps, which lets the tests prove that a
//! stalled helper cannot hang the recorder (the watchdog terminates it). When any argument contains `helper-nospace` (the output path of the test's
//! folder), it instead reports what FFmpeg reports on a full volume and exits with an error, which lets the tests prove how the recorder reacts to a
//! helper that cannot write. When any argument contains `helper-slowstart` (Task 028, L-226), it is a CONTROLLED SLOW START of the real encoder: an
//! invocation that reads raw frames from the pipe waits [`SLOW_START_MS`] without reading (exactly what a helper that is still starting looks like to the
//! writer), then runs the pinned FFmpeg with the same arguments and the inherited streams and exits with its exit code; every other invocation (the final
//! mux) runs the pinned FFmpeg at once. Never started by the product.

/// The start-up delay of the controlled slow start (milliseconds). Far below the writer's stall limit (15 s), far above any real start-up of the helper on an
/// idle machine, and above the moments at which the slow-start tests let the source end.
const SLOW_START_MS: u64 = 1200;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a.contains("helper-nospace")) {
        eprintln!("[out#0/mp4] av_interleaved_write_frame(): No space left on device");
        std::process::exit(1);
    }
    if args.iter().any(|a| a.contains("helper-slowstart")) {
        std::process::exit(slow_start(&args));
    }
    // otherwise the arguments are ignored on purpose; the process only has to stay alive without reading stdin
    let secs = std::env::var("MF_FAKE_ENCODER_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(120);
    std::thread::sleep(std::time::Duration::from_secs(secs.min(600)));
}

/// The controlled slow start: wait (only when the frames come from the pipe), then the real encoder with the same arguments. The child inherits stdin,
/// stdout and stderr and also the Job Object of this process, so it cannot outlive the recorder.
fn slow_start(args: &[String]) -> i32 {
    let Some((ffmpeg, _)) = recording_core::verify::find_pinned_ffmpeg(std::path::Path::new(env!(
        "CARGO_MANIFEST_DIR"
    ))) else {
        eprintln!("helper-slowstart: the pinned FFmpeg is not in tools/ffmpeg-lgpl");
        return 2;
    };
    if args.windows(2).any(|w| w[0] == "-i" && w[1] == "pipe:0") {
        std::thread::sleep(std::time::Duration::from_millis(SLOW_START_MS));
    }
    match std::process::Command::new(ffmpeg).args(args).status() {
        Ok(s) => s.code().unwrap_or(1),
        Err(e) => {
            eprintln!("helper-slowstart: cannot start the pinned FFmpeg: {e}");
            2
        }
    }
}
