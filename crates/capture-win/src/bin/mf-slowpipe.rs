#![forbid(unsafe_code)]
//! TEST TOOL (Task 028 round 2, L-215): a stand-in for `ffmpeg` that makes the encoder helper SLOW ON PURPOSE, to reproduce and measure the back-pressure of the
//! recorder's input pipe under controlled conditions. It is never started by the product.
//!
//! Started in place of ffmpeg with ffmpeg's own arguments. When the arguments read raw frames from the pipe (`pipe:0`), it starts the real ffmpeg
//! (`MF_SLOWPIPE_REAL`) with the same arguments, reads whole frames from its own stdin and forwards them; before it takes the frame with index N it sleeps for
//! the time given in `MF_SLOWPIPE_SCHEDULE` (`index:milliseconds,...`, `;` also separates), during which it does not read - exactly what a helper that stops consuming looks like to
//! the writer. Every other invocation (the final mux, the checks that decode a file) is passed through unchanged. The frame size is taken from `-s WxH`
//! (BGRA, 4 bytes per pixel).

use std::io::{Read, Write};
use std::process::{Command, ExitCode, Stdio};
use std::time::Duration;

fn frame_bytes(args: &[String]) -> Option<usize> {
    let s = args.windows(2).find(|w| w[0] == "-s")?[1].clone();
    let (w, h) = s.split_once('x')?;
    Some(w.parse::<usize>().ok()? * h.parse::<usize>().ok()? * 4)
}

fn schedule() -> Vec<(u64, u64)> {
    std::env::var("MF_SLOWPIPE_SCHEDULE")
        .unwrap_or_default()
        .split([',', ';'])
        .filter_map(|p| {
            let (i, ms) = p.split_once(':')?;
            Some((i.trim().parse().ok()?, ms.trim().parse().ok()?))
        })
        .collect()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Ok(real) = std::env::var("MF_SLOWPIPE_REAL") else {
        eprintln!("MF_SLOWPIPE_REAL is not set");
        return ExitCode::from(2);
    };
    let from_pipe = args.windows(2).any(|w| w[0] == "-i" && w[1] == "pipe:0");
    let Some(bytes) = frame_bytes(&args).filter(|_| from_pipe) else {
        // pass-through (mux, checks): the same arguments, inherited streams
        return match Command::new(&real).args(&args).status() {
            Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
            Err(_) => ExitCode::from(2),
        };
    };
    let sched = schedule();
    let Ok(mut child) = Command::new(&real)
        .args(&args)
        .stdin(Stdio::piped())
        .spawn()
    else {
        return ExitCode::from(2);
    };
    let Some(mut out) = child.stdin.take() else {
        return ExitCode::from(2);
    };
    let mut input = std::io::stdin().lock();
    let mut buf = vec![0u8; bytes];
    let mut index = 0u64;
    loop {
        for (i, ms) in &sched {
            if *i == index {
                std::thread::sleep(Duration::from_millis(*ms));
            }
        }
        if input.read_exact(&mut buf).is_err() {
            break; // the recorder closed its end (or stopped mid-frame): the end of the stream
        }
        if out.write_all(&buf).is_err() {
            break;
        }
        index += 1;
    }
    drop(out);
    match child.wait() {
        Ok(s) => ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1)),
        Err(_) => ExitCode::from(2),
    }
}
