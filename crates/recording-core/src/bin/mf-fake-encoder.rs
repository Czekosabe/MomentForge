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
    // Task 041: an encoder that READS its input (so the pipe never blocks) but never opens its output - the start-up that does not finish. The recorder
    // must give up after its start-up limit with a clear fault, never wait for ever and never call the session "recording".
    if args.iter().any(|a| a.contains("helper-noheader")) {
        // it ends when the recorder closes its input (as a real encoder would after the end of the stream)
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        return;
    }
    // Task 041 (session 2): the sleeper child of `helper-tree` (a controlled process below the helper)
    if args.iter().any(|a| a == "--mf-fake-sleeper") {
        sleep_for_a_while();
        return;
    }
    // Task 041 (session 2): a helper WITH a child process that never opens its output and does not end when its input ends - the start-up that has to be
    // cancelled by the recorder's Job Object. It writes its own and its child's process id to `helper.pids` next to the output file, so a test can look at
    // the real processes (id + creation time) after the recorder returned. Bounded: both end by themselves after `MF_FAKE_ENCODER_SECONDS` (default 60 s).
    if args.iter().any(|a| a.contains("helper-tree")) {
        std::process::exit(tree(&args));
    }
    // Task 041 (session 5, L-289 / L2): a helper that NEVER READS its input (a hung start-up before the first read): the recorder's write of the priming picture
    // blocks. Its own process id goes to `helper.pids` next to the output file; it ends by itself after `MF_FAKE_ENCODER_SECONDS` (default 60 s).
    if args.iter().any(|a| a.contains("helper-nonreader")) {
        if let Some(dir) = args.last().and_then(|o| {
            std::path::Path::new(o)
                .parent()
                .map(std::path::Path::to_path_buf)
        }) {
            let _ = std::fs::write(
                dir.join("helper.pids"),
                format!(
                    "{}
",
                    std::process::id()
                ),
            );
        }
        sleep_for_a_while();
        return;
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

/// Sleeps for `MF_FAKE_ENCODER_SECONDS` (default 60 s, at most 600 s): every double that must "stay alive" ends by itself, so a leak can never be permanent.
fn sleep_for_a_while() {
    let secs = std::env::var("MF_FAKE_ENCODER_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60);
    std::thread::sleep(std::time::Duration::from_secs(secs.min(600)));
}

/// `helper-tree`: one child process of its own, ids written for the test, input read (the pipe never blocks), output never opened, no exit at the end of input.
fn tree(args: &[String]) -> i32 {
    let child = std::env::current_exe().ok().and_then(|exe| {
        std::process::Command::new(exe)
            .arg("--mf-fake-sleeper")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()
    });
    // the output path is the last argument; the id file goes into the folder of the recording
    if let (Some(out), Some(c)) = (args.last(), child.as_ref())
        && let Some(dir) = std::path::Path::new(out).parent()
    {
        let _ = std::fs::write(
            dir.join("helper.pids"),
            format!(
                "{}
{}
",
                std::process::id(),
                c.id()
            ),
        );
    }
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    sleep_for_a_while();
    0
}
