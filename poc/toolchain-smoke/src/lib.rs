//! Toolchain smoke test (P01-0). EXPERIMENTAL — this is not MomentForge, only a probe of the build chain.
//!
//! It proves, without any `unsafe` code, that a binary built by this workspace
//! * compiled and linked with the MSVC toolchain,
//! * runs as a native Windows x64 process,
//! * propagates exit codes,
//! * is a PE image whose COFF machine field is x64 (read from the executable file itself).

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::Path;

/// COFF machine value for x86-64 (`IMAGE_FILE_MACHINE_AMD64`).
pub const MACHINE_AMD64: u16 = 0x8664;

/// Errors produced while inspecting a PE image.
#[derive(Debug, PartialEq, Eq)]
pub enum PeError {
    /// The buffer is too short to contain the structure being read.
    Truncated,
    /// The `MZ` DOS signature is missing.
    BadDosSignature,
    /// The `PE\0\0` signature is missing at the offset given by `e_lfanew`.
    BadPeSignature,
}

impl std::fmt::Display for PeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PeError::Truncated => write!(f, "buffer too short for PE headers"),
            PeError::BadDosSignature => write!(f, "missing MZ signature"),
            PeError::BadPeSignature => write!(f, "missing PE signature"),
        }
    }
}

impl std::error::Error for PeError {}

/// Reads the COFF `Machine` field from the beginning of a PE file image.
pub fn pe_machine(bytes: &[u8]) -> Result<u16, PeError> {
    let dos = bytes.get(..0x40).ok_or(PeError::Truncated)?;
    if &dos[..2] != b"MZ" {
        return Err(PeError::BadDosSignature);
    }
    let e_lfanew = u32::from_le_bytes([dos[0x3c], dos[0x3d], dos[0x3e], dos[0x3f]]) as usize;
    let sig_end = e_lfanew.checked_add(6).ok_or(PeError::Truncated)?;
    let hdr = bytes.get(e_lfanew..sig_end).ok_or(PeError::Truncated)?;
    if &hdr[..4] != b"PE\0\0" {
        return Err(PeError::BadPeSignature);
    }
    Ok(u16::from_le_bytes([hdr[4], hdr[5]]))
}

/// Reads the machine type of an executable on disk (only the first 4 KiB are read).
pub fn pe_machine_of_file(path: &Path) -> Result<u16, Box<dyn std::error::Error>> {
    use std::io::Read;
    let mut buf = Vec::with_capacity(4096);
    std::fs::File::open(path)?
        .take(4096)
        .read_to_end(&mut buf)?;
    Ok(pe_machine(&buf)?)
}

/// One verified fact about the running binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    /// Short key.
    pub key: &'static str,
    /// Observed value.
    pub value: String,
}

/// Collects facts about the compiled and running binary.
pub fn collect_facts() -> Vec<Fact> {
    let mut v = vec![
        Fact {
            key: "build_profile",
            value: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            }
            .into(),
        },
        Fact {
            key: "target_arch",
            value: std::env::consts::ARCH.into(),
        },
        Fact {
            key: "target_os",
            value: std::env::consts::OS.into(),
        },
        Fact {
            key: "target_env_msvc",
            value: cfg!(target_env = "msvc").to_string(),
        },
        Fact {
            key: "pointer_width_bits",
            value: (usize::BITS).to_string(),
        },
        Fact {
            key: "logical_cpus",
            value: std::thread::available_parallelism()
                .map_or(0, usize::from)
                .to_string(),
        },
        Fact {
            key: "pid",
            value: std::process::id().to_string(),
        },
    ];
    let machine = std::env::current_exe()
        .map_err(|e| e.to_string())
        .and_then(|p| pe_machine_of_file(&p).map_err(|e| e.to_string()));
    match machine {
        Ok(m) => {
            let mut s = String::new();
            let _ = write!(s, "0x{m:04X}");
            v.push(Fact {
                key: "pe_machine",
                value: s,
            });
            v.push(Fact {
                key: "pe_machine_is_amd64",
                value: (m == MACHINE_AMD64).to_string(),
            });
        }
        Err(e) => v.push(Fact {
            key: "pe_machine_error",
            value: e,
        }),
    }
    v
}

/// True when every fact required for the smoke test holds.
pub fn facts_ok(facts: &[Fact]) -> bool {
    let get = |k: &str| facts.iter().find(|f| f.key == k).map(|f| f.value.as_str());
    get("target_arch") == Some("x86_64")
        && get("target_os") == Some("windows")
        && get("target_env_msvc") == Some("true")
        && get("pointer_width_bits") == Some("64")
        && get("pe_machine_is_amd64") == Some("true")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_pe(machine: u16, e_lfanew: usize) -> Vec<u8> {
        let mut b = vec![0u8; e_lfanew + 6];
        b[0] = b'M';
        b[1] = b'Z';
        b[0x3c..0x40].copy_from_slice(&(e_lfanew as u32).to_le_bytes());
        b[e_lfanew..e_lfanew + 4].copy_from_slice(b"PE\0\0");
        b[e_lfanew + 4..e_lfanew + 6].copy_from_slice(&machine.to_le_bytes());
        b
    }

    #[test]
    fn parses_amd64_machine() {
        assert_eq!(pe_machine(&synthetic_pe(MACHINE_AMD64, 0x80)), Ok(0x8664));
    }

    #[test]
    fn parses_other_machine() {
        assert_eq!(pe_machine(&synthetic_pe(0x014c, 0x40)), Ok(0x014c));
    }

    #[test]
    fn rejects_truncated_and_bad_signatures() {
        assert_eq!(pe_machine(&[]), Err(PeError::Truncated));
        assert_eq!(pe_machine(&[0u8; 0x40]), Err(PeError::BadDosSignature));
        let mut b = synthetic_pe(MACHINE_AMD64, 0x80);
        b[0x80] = b'X';
        assert_eq!(pe_machine(&b), Err(PeError::BadPeSignature));
        let mut t = synthetic_pe(MACHINE_AMD64, 0x80);
        t.truncate(0x82);
        assert_eq!(pe_machine(&t), Err(PeError::Truncated));
    }

    #[test]
    fn huge_e_lfanew_does_not_overflow() {
        let mut b = vec![0u8; 0x40];
        b[0] = b'M';
        b[1] = b'Z';
        b[0x3c..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(pe_machine(&b), Err(PeError::Truncated));
    }

    #[test]
    fn this_test_binary_is_x64_windows_msvc() {
        let facts = collect_facts();
        assert!(facts_ok(&facts), "facts: {facts:?}");
    }
}
