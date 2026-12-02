//! Stable clip identity (Task 010, schema v2): what a clip IS, independent of where it currently lives.
//!
//! User data (favourites, the user's game, future tags) hangs on the identity, not on the row the scanner keeps for a path. The row may be
//! deleted (folder removed from the index, drive missing) and re-created later; the identity decides whether the user data belongs to it.
//!
//! Identities, strongest first:
//! * `fp1-<size>-<hash>`: **content fingerprint** — the file size plus a 128-bit hash of the first and the last `SAMPLE` bytes. Bounded cost
//!   (at most 2 × 64 KiB read per file, never the whole film), computed on the scanner's probe workers, never on the UI thread. A renamed or
//!   moved file keeps it; a different film that merely appears under the same path gets another one; a copy shares it (same content).
//!   This is evidence, not a proof: two different files with equal size, head and tail would collide (not expected for recordings, and the
//!   consequence is that two clips show the same favourite flag).
//! * `weak-<path key>-<size>-<modified>`: used when the fingerprint cannot be read (file locked, I/O error) or the file is still being written.
//!   It binds user data to *this path in this state* only; any change of size or date makes it a different identity, so nothing is carried over
//!   by accident. It is replaced by a fingerprint at a later scan.
//! * `wip-<path key>`: a file modified moments ago (still being written or copied). It is the identity of "whatever is being recorded at this
//!   path"; when the file settles at the same path the user data moves to its fingerprint. Only used inside the scanner's settle window
//!   (default 2 s), so a recording the user marked while it was still growing is not lost, and a file replaced long afterwards is not mistaken for it.
//! * `legacy-<uid>`: rows migrated from schema v1, upgraded to a fingerprint at the first scan that can read the file.
//!
//! Not promised: recognising a file that was *edited* (changed size or content) as the same clip, or proving that two identical fingerprints are
//! the very same recording across drives.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Bytes sampled from the start and from the end of the file.
pub const SAMPLE: u64 = 64 * 1024;

const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

struct Fnv(u64);

impl Fnv {
    fn new(seed: u64) -> Self {
        Self(seed)
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= u64::from(*b);
            self.0 = self.0.wrapping_mul(FNV_PRIME);
        }
    }
}

/// Reads up to `SAMPLE` bytes at `pos` into `buf`.
fn read_at(f: &mut File, pos: u64, len: u64, buf: &mut Vec<u8>) -> std::io::Result<()> {
    buf.clear();
    f.seek(SeekFrom::Start(pos))?;
    f.take(len).read_to_end(buf)?;
    Ok(())
}

/// Content fingerprint of the file at `path` whose size is `size` (the size the scanner saw; a file that no longer has this size is an error,
/// because head and tail would then describe a different state).
///
/// # Errors
/// I/O errors, or `InvalidData` when the file changed size while it was read.
pub fn fingerprint(path: &Path, size: u64) -> std::io::Result<String> {
    let mut f = File::open(path)?;
    let now = f.metadata()?.len();
    if now != size {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "file size changed while fingerprinting",
        ));
    }
    let mut a = Fnv::new(0xcbf2_9ce4_8422_2325);
    let mut b = Fnv::new(0x84222325_cbf29ce4);
    let size_le = size.to_le_bytes();
    a.write(&size_le);
    b.write(&size_le);
    let mut buf = Vec::with_capacity(SAMPLE as usize);
    let head = size.min(SAMPLE);
    read_at(&mut f, 0, head, &mut buf)?;
    a.write(&buf);
    b.write(&buf);
    if size > SAMPLE {
        // the tail never overlaps the head's bytes twice for small files: files up to 2 × SAMPLE are covered by head + remaining tail
        let tail = (size - SAMPLE).min(SAMPLE);
        read_at(&mut f, size - tail, tail, &mut buf)?;
        a.write(&buf);
        b.write(&buf);
    }
    Ok(format!("fp1-{size:x}-{:016x}{:016x}", a.0, b.0))
}

/// Identity used while no fingerprint is available (see the module documentation).
#[must_use]
pub fn weak(path_key: &str, size: i64, modified_ms: Option<i64>) -> String {
    format!("weak-{path_key}-{size}-{}", modified_ms.unwrap_or(0))
}

/// Identity of a file that is still being written (see the module documentation).
#[must_use]
pub fn wip(path_key: &str) -> String {
    format!("wip-{path_key}")
}

/// Identity of a row migrated from schema v1.
#[must_use]
pub fn legacy(uid: &str) -> String {
    format!("legacy-{uid}")
}

/// True for identities that are only placeholders and should be replaced by a fingerprint when the file can be read.
#[must_use]
pub fn needs_upgrade(identity: &str) -> bool {
    identity.starts_with("legacy-") || identity.starts_with("weak-") || identity.starts_with("wip-")
}
