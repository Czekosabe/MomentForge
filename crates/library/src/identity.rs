//! Stable clip identity (Task 010, schema v2): what a clip IS, independent of where it currently lives.
//!
//! User data (favourites, the user's game, future tags) hangs on the identity, not on the row the scanner keeps for a path. The row may be
//! deleted (folder removed from the index, drive missing) and re-created later; the identity decides whether the user data belongs to it.
//!
//! Identities, strongest first:
//! * `fp2-<size>-<hash>`: **content fingerprint** — the file size plus a 128-bit hash of the first and the last `SAMPLE` bytes and of
//!   `MID_BLOCKS` blocks of `MID_BLOCK` bytes spread evenly over the part in between (Task 011; at most 2 x 64 KiB + 16 x 4 KiB = 192 KiB read
//!   per file, never the whole film), computed on the scanner's probe workers, never on the UI thread. Files up to 128 KiB are covered
//!   completely. A renamed or moved file keeps it; a different film that merely appears under the same path gets another one; a copy shares it.
//! * `fp1-<size>-<hash>`: the Task 010 fingerprint (head and tail only). Still stored by libraries scanned before Task 011; it is **never
//!   produced any more**. At the first scan that finds the file unchanged (same size and date) its user data moves to `fp2` (see
//!   `db::ClipStmts::upsert`); user data of an `fp1` whose row is gone (folder removed) follows a re-added file only when it is found at the very
//!   same path with the same sampled head and tail. Anything less certain is left alone: user data is never merged on a guess.
//!
//! **File instance versus content identity.** The row the scanner keeps for a path is the *file instance* (one path, one state); the identity is
//! the *content* evidence attached to it. User data hangs on the content identity, so it survives renames, moves and folder re-adds, and two
//! copies of one recording share it (documented, deliberate). The fingerprint is evidence, not a proof: two different files that agree in size
//! and in every sampled byte get the same identity (a change confined to the unsampled gaps, e.g. a few patched bytes inside the mdat, is not
//! detected). Cases that are ambiguous by construction (placeholder identities, a changed file under a known path) never carry user data over.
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
/// Number of blocks sampled between head and tail (`fp2`).
pub const MID_BLOCKS: u64 = 16;
/// Size of one such block.
pub const MID_BLOCK: u64 = 4096;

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

/// Both fingerprints of one file, computed from a single bounded read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprints {
    /// Current identity (`fp2-...`).
    pub v2: String,
    /// The Task 010 identity (`fp1-...`), only used to recognise rows written before Task 011.
    pub v1: String,
}

/// Start offsets of the middle blocks of a file of `size` bytes: `MID_BLOCKS` of them evenly spread over the part between head and tail
/// (fewer when that part is short, none when it is shorter than one block). Blocks never overlap each other, the head or the tail.
#[must_use]
pub fn mid_offsets(size: u64) -> Vec<u64> {
    let gap = size.saturating_sub(2 * SAMPLE);
    let q = gap / MID_BLOCK;
    if q == 0 {
        return Vec::new();
    }
    // spacing = (gap - MID_BLOCK) / (n + 1) is at least MID_BLOCK when n <= q - 2; a gap of one or two blocks gets a single centred block
    let n = if q >= 3 { (q - 2).min(MID_BLOCKS) } else { 1 };
    let span = u128::from(gap - MID_BLOCK);
    (1..=n)
        .map(|i| SAMPLE + u64::try_from(span * u128::from(i) / u128::from(n + 1)).unwrap_or(0))
        .collect()
}

/// Content fingerprints of the file at `path` whose size is `size` (the size the scanner saw; a file that no longer has this size is an error,
/// because the samples would then describe a different state).
///
/// # Errors
/// I/O errors, or `InvalidData` when the file changed size while it was read.
pub fn fingerprints(path: &Path, size: u64) -> std::io::Result<Fingerprints> {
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
    // v2 starts from different seeds so that equal v1 and v2 hashes would not mean anything
    let mut a2 = Fnv::new(0x9e37_79b9_7f4a_7c15);
    let mut b2 = Fnv::new(0xc2b2_ae3d_27d4_eb4f);
    let size_le = size.to_le_bytes();
    for h in [&mut a, &mut b, &mut a2, &mut b2] {
        h.write(&size_le);
    }
    let mut buf = Vec::with_capacity(SAMPLE as usize);
    let head = size.min(SAMPLE);
    read_at(&mut f, 0, head, &mut buf)?;
    for h in [&mut a, &mut b, &mut a2, &mut b2] {
        h.write(&buf);
    }
    if size > SAMPLE {
        // the tail never overlaps the head's bytes twice for small files: files up to 2 x SAMPLE are covered by head + remaining tail
        let tail = (size - SAMPLE).min(SAMPLE);
        read_at(&mut f, size - tail, tail, &mut buf)?;
        for h in [&mut a, &mut b, &mut a2, &mut b2] {
            h.write(&buf);
        }
    }
    // v2 only: blocks spread over the middle (their offsets are part of what is hashed, so a shifted layout cannot match)
    for off in mid_offsets(size) {
        read_at(&mut f, off, MID_BLOCK, &mut buf)?;
        for h in [&mut a2, &mut b2] {
            h.write(&off.to_le_bytes());
            h.write(&buf);
        }
    }
    Ok(Fingerprints {
        v2: format!("fp2-{size:x}-{:016x}{:016x}", a2.0, b2.0),
        v1: format!("fp1-{size:x}-{:016x}{:016x}", a.0, b.0),
    })
}

/// Current content fingerprint (`fp2-...`) of the file; see [`fingerprints`].
///
/// # Errors
/// As [`fingerprints`].
pub fn fingerprint(path: &Path, size: u64) -> std::io::Result<String> {
    fingerprints(path, size).map(|f| f.v2)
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
    identity.starts_with("legacy-")
        || identity.starts_with("weak-")
        || identity.starts_with("wip-")
        || identity.starts_with("fp1-")
}
