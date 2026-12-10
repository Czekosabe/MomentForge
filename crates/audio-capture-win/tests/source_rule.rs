//! The static source rule of Phase 06-C (Task 029, order §3): the audio capture code can reach ONE kind of source - the process tree of a verified test
//! process, through process loopback in INCLUDE mode - and nothing that could record a microphone or another input, the whole system output (device
//! loopback), the other processes (EXCLUDE mode), or change a device, a volume or the routing. Checked on the source text, so a change that adds such a
//! route fails the tests (and the quality gate) before anything runs.

use std::path::{Path, PathBuf};

/// Every `.rs` file below `src/` (found by walking the folder, so a NEW file is covered) except the test-tone generator, which only PLAYS through the
/// existing render output. Comment lines are dropped: the rule is about code (the documentation names the forbidden APIs on purpose).
fn capture_sources() -> Vec<(String, String)> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, String)>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .filter_map(Result::ok)
            .collect();
        entries.sort_by_key(std::fs::DirEntry::path);
        for e in entries {
            let path = e.path();
            if path.is_dir() {
                walk(&path, base, out);
            } else if path.extension().is_some_and(|x| x == "rs") {
                let rel = path
                    .strip_prefix(base)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if rel == "bin/mf-audiogen.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                let code: String = text
                    .lines()
                    .filter(|l| !l.trim_start().starts_with("//"))
                    .collect::<Vec<_>>()
                    .join("\n");
                // whitespace is removed, so that the formatting of the code (rustfmt) cannot hide or break a match
                out.push((rel, squash(&code)));
            }
        }
    }
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    walk(&base, &base, &mut out);
    assert!(
        out.len() >= 6,
        "the source walk found too few files: {out:?}"
    );
    out
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn no_route_to_any_other_audio_source_or_setting_exists() {
    let forbidden = [
        "PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE",
        "IMMDeviceEnumerator",
        "MMDeviceEnumerator",
        "GetDefaultAudioEndpoint",
        "eCapture",
        "eRender",
        "DEVINTERFACE_AUDIO_CAPTURE",
        "DEVINTERFACE_AUDIO_RENDER",
        "waveIn",
        "IAudioEndpointVolume",
        "ISimpleAudioVolume",
        "IChannelAudioVolume",
        "SetMasterVolume",
        "SetMute",
        "IPolicyConfig",
        "SetDefaultEndpoint",
        "AUDIOCLIENT_ACTIVATION_TYPE_DEFAULT",
    ];
    for (file, code) in capture_sources() {
        for f in forbidden {
            assert!(
                !code.contains(f),
                "{file} uses {f}: not authorised in Phase 06-C"
            );
        }
    }
}

#[test]
fn the_only_capture_is_process_loopback_in_include_mode_of_the_verified_target() {
    let all = capture_sources();
    let count = |needle: &str| {
        all.iter()
            .map(|(_, c)| c.matches(&squash(needle)).count())
            .sum::<usize>()
    };
    // exactly one activation, of the process-loopback virtual device, of type PROCESS_LOOPBACK, in INCLUDE mode
    assert_eq!(count("ActivateAudioInterfaceAsync("), 1);
    assert_eq!(
        count(
            "ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID,"
        ),
        1
    );
    assert_eq!(
        count("ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE"),
        1
    );
    assert_eq!(
        count("ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK"),
        1
    );
    // the activation happens only in the capture thread, after the identity check (Task 030: the checks share one cache with the watcher, so the
    // call is `check("...")`)
    let (_, lb) = all
        .iter()
        .find(|(f, _)| f == "loopback.rs")
        .expect("loopback.rs");
    let check = lb
        .find(&squash("check(\"before the activation\")"))
        .expect("identity check before the activation");
    let act = lb
        .find(&squash("activate(cfg.target.pid"))
        .expect("activation call");
    assert!(check < act, "the identity is checked before the activation");
    assert!(
        lb.contains(&squash("check(\"after the activation\")"))
            && lb.contains(&squash("check(\"before the first samples\")"))
            && lb.contains(&squash("check(\"at the stop\")"))
    );
}

/// Task 030 (independent review): the generator's render output (`crates/audio-win`) now READS the volume of its own stream and session for the L-232
/// diagnosis; nothing in it, nor in the generator, may ever SET a volume, a mute or a device default.
#[test]
fn the_render_output_and_the_generator_only_read_volumes() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let files = [
        root.join("../audio-win/src/lib.rs"),
        root.join("src/bin/mf-audiogen.rs"),
    ];
    let forbidden = [
        "SetMasterVolume",
        "SetMute",
        "SetChannelVolume",
        "SetAllVolumes",
        "SetMasterVolumeLevel",
        "SetMasterVolumeLevelScalar",
        "IAudioEndpointVolume",
        "IChannelAudioVolume",
        "SetDefaultEndpoint",
        "IPolicyConfig",
    ];
    for f in files {
        let text = std::fs::read_to_string(&f).unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        let code: String = text
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let code = squash(&code);
        for word in forbidden {
            assert!(!code.contains(word), "{} uses {word}", f.display());
        }
        // the reads that exist are the ones documented in docs/UNSAFE_INVENTORY.md (a sanity check that the scan sees the code)
        if f.ends_with("lib.rs") {
            assert!(
                code.contains("GetMasterVolume") && code.contains("GetAllVolumes"),
                "{}",
                f.display()
            );
        }
    }
}
