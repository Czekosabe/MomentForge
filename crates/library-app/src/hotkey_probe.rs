//! `mf-library --hotkey-probe` (Task 035, ADR 0067 §8): a TEST TOOL that drives the production hotkey registrar (`hotkey_sys::HotkeyService` +
//! the configuration model) in its own process, without a window, so that scripts can check real registrations between two own processes.
//!
//! Safety of the tool: it accepts ONLY combinations whose key is F13–F24 (keys that keyboards practically never send), so it can never take a
//! default or everyday combination of the owner; it never sends input, never installs hooks and reads no keys. On end of input it releases
//! everything and ends; `exit-hard` ends the process WITHOUT releasing (to check that the end of the process frees the registration).
//!
//! Commands (one per line on stdin): `set <settings line>` (e.g. `set master=on`, `set toggle-recording.binding=Ctrl+Alt+Shift+F23`),
//! `apply`, `post-current`, `post <id> <binding>`, `tid`, `exit-hard`, `quit`. Answers: one or more lines on stdout (`OK`, `ERR …`,
//! `APPLIED …`, `REG …`, `UNRELEASED …`, `STOPPED …`, `TRIGGER …`, `NO-TRIGGER …`, `TID …`), then `END` after every command.
//!
//! `post-current` and `post` reach ONLY the probe's own registrar thread (`HotkeyService::post_hotkey`). L-260: the former mode
//! `mf-library --hotkey-post <thread> ...`, which posted `WM_HOTKEY` to ANY thread id given on the command line, was removed from the product
//! executable; a test that drives another `mf-library` process uses the separate test tool `mf-hotkey-post` (`src/bin/mf-hotkey-post.rs`), which
//! verifies that its target is an own process and thread before it posts.

#![forbid(unsafe_code)]

use std::io::{BufRead, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::hotkey_sys::{HotkeyService, StopResult};
use crate::hotkeys::{Binding, HotkeyConfig, RegOutcome, hotkey_lparam};

/// F13..=F24.
fn is_test_key(b: Binding) -> bool {
    (0x7C..=0x87).contains(&b.vk)
}

fn out(line: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{line}");
    let _ = o.flush();
}

/// Applies one settings line to the configuration through the parser of the settings file (the same validation as a file).
fn set_line(cfg: &HotkeyConfig, line: &str) -> Result<HotkeyConfig, String> {
    let (k, _) = line.split_once('=').ok_or("expected key=value")?;
    let k = k.trim();
    let mut text = String::new();
    let mut found = false;
    for l in cfg.encode().lines() {
        if l.split_once('=').is_some_and(|(lk, _)| lk.trim() == k) {
            text.push_str(line.trim());
            found = true;
        } else {
            text.push_str(l);
        }
        text.push('\n');
    }
    if !found {
        return Err(format!("unknown key {k}"));
    }
    HotkeyConfig::decode(&text).map_err(|e| format!("{e:?}"))
}

pub fn run() -> i32 {
    out(&format!("PROBE pid={}", std::process::id()));
    let mut cfg = HotkeyConfig::default();
    let mut svc: Option<HotkeyService> = None;
    let mut generation = 0u64;
    let mut last_ids: Vec<(String, u16, Binding)> = Vec::new();
    let stop = |s: HotkeyService| match s.stop(Duration::from_secs(2)) {
        StopResult::Stopped(left) => {
            for u in &left {
                out(&format!(
                    "UNRELEASED {} {} id={} code={}",
                    u.action.key(),
                    u.binding,
                    u.id,
                    u.code
                ));
            }
            out(&format!(
                "STOPPED released={} unreleased={}",
                left.is_empty(),
                left.len()
            ));
        }
        StopResult::NotConfirmed => out("STOPPED not-confirmed"),
    };
    let stdin = std::io::stdin();
    'lines: for line in stdin.lock().lines() {
        let Ok(line) = line else { break 'lines };
        let line = line.trim().to_string();
        let (cmd, rest) = line.split_once(' ').unwrap_or((line.as_str(), ""));
        'cmd: {
            match cmd {
                "" => {}
                "set" => match set_line(&cfg, rest) {
                    Ok(c) => {
                        cfg = c;
                        out("OK");
                    }
                    Err(e) => out(&format!("ERR {e}")),
                },
                "apply" => {
                    let wanted = cfg.wanted();
                    if wanted.iter().any(|(_, b)| !is_test_key(*b)) {
                        out("ERR the probe registers only F13-F24 test combinations");
                        break 'cmd;
                    }
                    if wanted.is_empty() {
                        last_ids.clear();
                        match svc.take() {
                            Some(s) => stop(s),
                            None => out("IDLE"),
                        }
                        break 'cmd;
                    }
                    if svc.is_none() {
                        match HotkeyService::start(Arc::new(|| {})) {
                            Ok(s) => svc = Some(s),
                            Err(e) => {
                                out(&format!(
                                    "ERR {}",
                                    e.msg().render_in(localization::Lang::EN)
                                ));
                                break 'cmd;
                            }
                        }
                    }
                    let Some(s) = &svc else { break 'cmd };
                    generation += 1;
                    if let Err(e) = s.apply(generation, wanted) {
                        out(&format!(
                            "ERR {}",
                            e.msg().render_in(localization::Lang::EN)
                        ));
                        break 'cmd;
                    }
                    let end = Instant::now() + Duration::from_secs(3);
                    let st = loop {
                        let st = s.status();
                        if st.generation == generation || Instant::now() > end {
                            break st;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    };
                    if st.generation != generation {
                        out("ERR no report from the registrar within 3 s");
                        break 'cmd;
                    }
                    out(&format!(
                        "APPLIED gen={generation} thread={}",
                        s.thread_id()
                    ));
                    last_ids.clear();
                    for (a, b, o) in &st.report.results {
                        match o {
                            RegOutcome::Registered { id } => {
                                last_ids.push((a.key().to_string(), *id, *b));
                                out(&format!("REG {} {b} registered id={id}", a.key()));
                            }
                            RegOutcome::Failed { code } => {
                                out(&format!("REG {} {b} failed code={code}", a.key()))
                            }
                            RegOutcome::ChangeFailed { code, kept } => out(&format!(
                                "REG {} {b} change-failed code={code} kept={kept}",
                                a.key()
                            )),
                        }
                    }
                    for u in &st.report.unreleased {
                        out(&format!(
                            "UNRELEASED {} {} id={} code={}",
                            u.action.key(),
                            u.binding,
                            u.id,
                            u.code
                        ));
                    }
                }
                "tid" => match &svc {
                    Some(s) => out(&format!("TID {}", s.thread_id())),
                    None => out("TID none"),
                },
                "post-current" | "post" => {
                    let Some(s) = &svc else {
                        out("ERR no registrar running");
                        break 'cmd;
                    };
                    let target = if cmd == "post-current" {
                        last_ids.first().map(|(_, id, b)| (*id, *b))
                    } else {
                        let mut it = rest.split_whitespace();
                        match (
                            it.next().and_then(|v| v.parse::<u16>().ok()),
                            it.next().and_then(Binding::parse),
                        ) {
                            (Some(id), Some(b)) => Some((id, b)),
                            _ => None,
                        }
                    };
                    let Some((id, b)) = target else {
                        out("ERR nothing to post");
                        break 'cmd;
                    };
                    if let Err(c) = s.post_hotkey(usize::from(id), hotkey_lparam(b)) {
                        out(&format!("ERR post failed code={c}"));
                        break 'cmd;
                    }
                    let end = Instant::now() + Duration::from_millis(1000);
                    let mut got = Vec::new();
                    while Instant::now() < end {
                        got.extend(s.take_triggers().unwrap_or_default());
                        if !got.is_empty() {
                            std::thread::sleep(Duration::from_millis(100));
                            got.extend(s.take_triggers().unwrap_or_default());
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    if got.is_empty() {
                        out(&format!(
                            "NO-TRIGGER stale={}",
                            s.counters()
                                .stale
                                .load(std::sync::atomic::Ordering::Relaxed)
                        ));
                    } else {
                        for t in got {
                            out(&format!("TRIGGER {} {}", t.action.key(), t.binding));
                        }
                    }
                }
                "exit-hard" => {
                    out("EXIT-HARD");
                    std::process::exit(3);
                }
                "quit" => break 'lines,
                other => out(&format!("ERR unknown command {other}")),
            }
        }
        out("END");
    }
    match svc.take() {
        Some(s) => stop(s),
        None => out("STOPPED released=true unreleased=0"),
    }
    out("END");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_lines_use_the_file_parser_and_the_probe_accepts_only_test_keys() {
        let c = HotkeyConfig::default();
        let on = set_line(&c, "master=on").expect("on");
        assert!(on.master);
        let x = set_line(&on, "toggle-recording.binding=Ctrl+Alt+Shift+F23").expect("b");
        assert_eq!(x.wanted().len(), 1);
        assert!(is_test_key(x.wanted()[0].1));
        assert!(
            !is_test_key(
                HotkeyConfig {
                    master: true,
                    ..HotkeyConfig::default()
                }
                .wanted()[0]
                    .1
            ),
            "the default Ctrl+Shift+F9 is refused by the probe"
        );
        assert!(set_line(&on, "toggle-recording.binding=Win+F23").is_err());
        assert!(set_line(&on, "nothing=1").is_err());
        assert!(set_line(&on, "master").is_err());
    }
}
