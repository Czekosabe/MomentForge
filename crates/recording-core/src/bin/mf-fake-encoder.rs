#![forbid(unsafe_code)]
//! Test double of the FFmpeg helper (Task 026): accepts any arguments and never reads its input. By default it sleeps, which lets the tests prove that a
//! stalled helper cannot hang the recorder (the watchdog terminates it). When any argument contains `helper-nospace` (the output path of the test's
//! folder), it instead reports what FFmpeg reports on a full volume and exits with an error, which lets the tests prove how the recorder reacts to a
//! helper that cannot write. Never started by the product.

fn main() {
    if std::env::args()
        .skip(1)
        .any(|a| a.contains("helper-nospace"))
    {
        eprintln!("[out#0/mp4] av_interleaved_write_frame(): No space left on device");
        std::process::exit(1);
    }
    // otherwise the arguments are ignored on purpose; the process only has to stay alive without reading stdin
    let secs = std::env::var("MF_FAKE_ENCODER_SECONDS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(120);
    std::thread::sleep(std::time::Duration::from_secs(secs.min(600)));
}
