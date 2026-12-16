//! Planning of the recovery after a crash or a power loss. [`scan`] only READS the folder: nothing is deleted, renamed or rewritten here, and a file the
//! manifest does not know is reported, never touched (the owner's clips are not removed without consent).
//!
//! Files written while recording are `*.part` (fragmented MP4, playable up to the last fragment) and `*.pcm` (raw audio tracks, readable at any length).

use crate::segments::{Phase, SegmentLedger, is_plain_file_name};
use std::fs;
use std::io;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileClass {
    /// Listed in the manifest as closed, and present.
    Finalized,
    /// A `.part` file (or an open segment of the manifest): the recording was interrupted.
    Unfinished,
    /// Raw audio of an interrupted recording; needed to rebuild the audio of the unfinished file.
    Sidecar,
    /// A media file the manifest does not know. Left alone.
    Untracked,
    /// The manifest lists a closed segment but the file is gone.
    Missing,
    /// An unfinished file of a session whose manifest says it never reached `Recording` (Task 041, L-291): warm-up material of the encoder (a priming
    /// picture), not a recording. Never rebuilt into a clip, never deleted here.
    PreparationOnly,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub file: String,
    pub class: FileClass,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Nothing to do.
    None,
    /// Rebuild a normal MP4 from the unfinished file (and the audio sidecars), writing a NEW file; the `.part` stays until the owner confirms.
    RemuxPart,
    /// Only tell the user.
    ReportOnly,
}

pub fn action(item: &Item) -> Action {
    match item.class {
        FileClass::Unfinished if item.bytes > 0 => Action::RemuxPart,
        FileClass::Unfinished
        | FileClass::Untracked
        | FileClass::Missing
        | FileClass::PreparationOnly => Action::ReportOnly,
        FileClass::Finalized | FileClass::Sidecar => Action::None,
    }
}

/// Lists what is in `dir` and what the manifest says. At most 100 000 directory entries are examined.
pub fn scan(dir: &Path, ledger: Option<&SegmentLedger>) -> io::Result<Vec<Item>> {
    let mut items = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (n, entry) in fs::read_dir(dir)?.enumerate() {
        if n >= 100_000 {
            break;
        }
        let entry = entry?;
        let meta = entry.metadata()?;
        if !meta.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if !is_plain_file_name(&name) {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        // the manifest says the session never recorded: what it left is preparation material (the segment of a manifest without a phase line is a recording)
        let preparing = ledger.is_some_and(|l| l.phase() != Phase::Recording);
        let class = if lower.ends_with(".part") {
            if preparing {
                FileClass::PreparationOnly
            } else {
                FileClass::Unfinished
            }
        } else if lower.ends_with(".pcm") {
            FileClass::Sidecar
        } else if lower.ends_with(".mp4") || lower.ends_with(".mkv") {
            match ledger.and_then(|l| l.segments().find(|s| s.file == name)) {
                Some(s) if s.closed => FileClass::Finalized,
                Some(_) if preparing => FileClass::PreparationOnly,
                Some(_) => FileClass::Unfinished,
                None => FileClass::Untracked,
            }
        } else {
            continue; // manifest, logs, temp files: not media
        };
        seen.insert(name.clone());
        items.push(Item {
            file: name,
            class,
            bytes: meta.len(),
        });
    }
    if let Some(l) = ledger {
        for s in l.segments().filter(|s| s.closed && !seen.contains(&s.file)) {
            items.push(Item {
                file: s.file.clone(),
                class: FileClass::Missing,
                bytes: 0,
            });
        }
    }
    items.sort_by(|a, b| a.file.cmp(&b.file));
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::segments::LedgerLimits;

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mf-rec-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let _ = fs::create_dir_all(&d);
        d
    }

    fn cleanup(d: &Path) {
        // only the folder this test created under the temp directory
        if d.starts_with(std::env::temp_dir()) {
            let _ = fs::remove_dir_all(d);
        }
    }

    fn snapshot(d: &Path) -> Vec<(String, Vec<u8>)> {
        let mut v: Vec<_> = fs::read_dir(d)
            .map(|r| {
                r.flatten()
                    .map(|e| {
                        (
                            e.file_name().to_string_lossy().into_owned(),
                            fs::read(e.path()).unwrap_or_default(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort();
        v
    }

    #[test]
    fn classifies_every_kind_and_never_modifies_the_folder() {
        let d = tmp("classify");
        for (n, bytes) in [
            ("seg-000000.mp4", 10usize),
            ("seg-000001.mp4.part", 20),
            ("seg-000002.mp4.part", 0),
            ("a0.pcm", 5),
            ("stranger.mp4", 7),
            ("manifest.txt", 3),
            ("notes.log", 2),
        ] {
            let _ = fs::write(d.join(n), vec![1u8; bytes]);
        }
        let mut l = SegmentLedger::new(LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        });
        for name in ["seg-000000.mp4", "seg-000009.mp4"] {
            if let Ok(id) = l.open_segment(name) {
                let _ = l.close_segment(id, 1, 1);
            }
        }
        let before = snapshot(&d);
        let items = scan(&d, Some(&l)).unwrap_or_else(|e| unreachable!("{e}"));
        let after = snapshot(&d);
        assert_eq!(before, after, "scan must not change anything");
        let got: Vec<(String, FileClass, Action)> = items
            .iter()
            .map(|i| (i.file.clone(), i.class, action(i)))
            .collect();
        assert_eq!(
            got,
            vec![
                ("a0.pcm".into(), FileClass::Sidecar, Action::None),
                ("seg-000000.mp4".into(), FileClass::Finalized, Action::None),
                (
                    "seg-000001.mp4.part".into(),
                    FileClass::Unfinished,
                    Action::RemuxPart
                ),
                (
                    "seg-000002.mp4.part".into(),
                    FileClass::Unfinished,
                    Action::ReportOnly
                ),
                (
                    "seg-000009.mp4".into(),
                    FileClass::Missing,
                    Action::ReportOnly
                ),
                (
                    "stranger.mp4".into(),
                    FileClass::Untracked,
                    Action::ReportOnly
                ),
            ]
        );
        cleanup(&d);
    }

    #[test]
    fn works_without_a_manifest() {
        let d = tmp("nomanifest");
        let _ = fs::write(d.join("x.mp4"), b"1");
        let _ = fs::write(d.join("y.mp4.part"), b"22");
        let items = scan(&d, None).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(
            items.iter().map(|i| i.class).collect::<Vec<_>>(),
            vec![FileClass::Untracked, FileClass::Unfinished]
        );
        cleanup(&d);
    }

    #[test]
    fn an_open_manifest_segment_with_its_final_name_is_unfinished() {
        let d = tmp("open");
        let _ = fs::write(d.join("seg-000000.mp4"), b"1234");
        let mut l = SegmentLedger::new(LedgerLimits {
            max_bytes: u64::MAX,
            max_duration_ms: u64::MAX,
        });
        let _ = l.open_segment("seg-000000.mp4");
        let items = scan(&d, Some(&l)).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(items[0].class, FileClass::Unfinished);
        cleanup(&d);
    }

    #[test]
    fn a_missing_folder_is_an_error_not_an_empty_result() {
        assert!(scan(Path::new("Z:/definitely/not/here"), None).is_err());
    }
}
