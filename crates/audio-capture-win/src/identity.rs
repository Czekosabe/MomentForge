//! Proof of the identity of an audio source, and its continuous watch (Task 029, order §5).
//!
//! A process is accepted as the source of a track only when ALL of these hold:
//! * a process with the given id is running and was created at the given time (a recycled id is never mistaken for it);
//! * its executable is exactly the expected file (full image path), and the SHA-256 of that file equals the expected hash, which is on the allow-list of
//!   authorised test executables (Task 029 authorises only MomentForge's own test generator);
//! * its origin is controlled: its parent is the process that started the recording worker (the test driver), alive and older than the source;
//! * it is not the recording worker itself and not one of its ancestors (process loopback of a tree that contains the recorder would record the recorder);
//! * every process of its tree runs an allow-listed executable. The tree is taken CONSERVATIVELY (independent review, Task 029): every process of one
//!   snapshot whose recorded parent id is a member, whatever its creation time and also when its creation time cannot be read - how the audio engine
//!   decides membership of the "process tree" is not documented, so a process that only carries a recycled parent id is treated as a member too (a rare
//!   false refusal costs one restarted generator; a missed member could put a foreign process's sound on the track).
//!
//! Capture uses `PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE` only; the tree rule above is why that is safe here. [`check`] is called before the
//! activation, after it, before the first samples are read, and every 250 ms while capturing; any failure ends the capture of that track (never another
//! process is selected).
#![allow(unsafe_code)] // thin FFI calls over windows-sys; every block has a SAFETY comment (docs/UNSAFE_INVENTORY.md)

use proc_job::ProcessIdentity;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};

/// What the driver tells the worker about one source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioTarget {
    pub pid: u32,
    /// Process creation time (FILETIME). Zero (unknown) is refused.
    pub created: u64,
    /// The full path of the expected executable.
    pub exe: PathBuf,
    /// SHA-256 (lower-case hex) of the expected executable.
    pub sha256: String,
}

/// The executables that may run in a captured process tree (SHA-256, lower-case hex).
#[derive(Debug, Clone, Default)]
pub struct Allowlist {
    hashes: HashSet<String>,
}

impl Allowlist {
    #[must_use]
    pub fn new<I: IntoIterator<Item = String>>(hashes: I) -> Allowlist {
        Allowlist {
            hashes: hashes.into_iter().map(|h| h.to_ascii_lowercase()).collect(),
        }
    }
    #[must_use]
    pub fn contains(&self, hash: &str) -> bool {
        self.hashes.contains(&hash.to_ascii_lowercase())
    }
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }
}

/// One process of a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
}

/// The processes running now (one Toolhelp snapshot).
pub fn snapshot() -> Result<Vec<Proc>, String> {
    // SAFETY: plain flags; the returned handle is checked and closed below.
    let snap: HANDLE = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap.is_null() {
        return Err("the process snapshot could not be taken".into());
    }
    let mut out = Vec::new();
    // SAFETY: PROCESSENTRY32W is plain data; zero is a valid bit pattern; dwSize is set as the API requires.
    let mut e: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
    e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
    // SAFETY: `snap` is a valid snapshot handle; `e` is a live local of the right size.
    let mut ok = unsafe { Process32FirstW(snap, &raw mut e) } != 0;
    while ok && out.len() < 100_000 {
        out.push(Proc {
            pid: e.th32ProcessID,
            ppid: e.th32ParentProcessID,
        });
        // SAFETY: as above.
        ok = unsafe { Process32NextW(snap, &raw mut e) } != 0;
    }
    // SAFETY: `snap` was opened above and is closed exactly once.
    unsafe {
        let _ = CloseHandle(snap);
    }
    Ok(out)
}

/// The full image path of a running process.
pub fn image_path(pid: u32) -> Option<PathBuf> {
    // SAFETY: plain integer arguments; returns a process handle or null.
    let h: HANDLE = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if h.is_null() {
        return None;
    }
    let mut buf = vec![0u16; 32_768];
    let mut len = buf.len() as u32;
    // SAFETY: `h` is a valid process handle with query rights; `buf` holds `len` UTF-16 units and the call writes at most that many.
    let ok = unsafe {
        QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &raw mut len)
    };
    // SAFETY: `h` was opened above and is closed exactly once.
    unsafe {
        let _ = CloseHandle(h);
    }
    (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

fn same_path(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    n(a) == n(b)
}

/// SHA-256 of files, cached by (path, length, modification time) so the 250 ms watch does not hash the same executable again and again.
#[derive(Debug, Default)]
pub struct HashCache {
    known: HashMap<PathBuf, (u64, std::time::SystemTime, String)>,
}

impl HashCache {
    pub fn hash(&mut self, p: &Path) -> Result<String, String> {
        let m = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
        let modified = m.modified().map_err(|e| e.to_string())?;
        if let Some((len, t, h)) = self.known.get(p)
            && *len == m.len()
            && *t == modified
        {
            return Ok(h.clone());
        }
        let h =
            player_ffmpeg::sha256::sha256_file(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if self.known.len() > 64 {
            self.known.clear();
        }
        self.known
            .insert(p.to_path_buf(), (m.len(), modified, h.clone()));
        Ok(h)
    }
}

/// What a successful check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeInfo {
    /// Processes of the captured tree, the source included.
    pub members: Vec<u32>,
}

/// Why a check failed (the text is for reports; it never names a private path).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Gone,
    Recycled,
    WrongExecutable,
    WrongHash,
    NotAllowed,
    Uncontrolled,
    IsRecorder,
    ForeignInTree(u32),
    Unknown(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Gone => write!(f, "the source process is not running"),
            Refusal::Recycled => write!(
                f,
                "the process id now belongs to a different process (creation time differs)"
            ),
            Refusal::WrongExecutable => {
                write!(f, "the source runs a different executable than expected")
            }
            Refusal::WrongHash => write!(
                f,
                "the executable of the source does not have the expected SHA-256"
            ),
            Refusal::NotAllowed => write!(
                f,
                "the executable of the source is not on the allow-list of test executables"
            ),
            Refusal::Uncontrolled => {
                write!(f, "the source was not started by the controlling process")
            }
            Refusal::IsRecorder => write!(f, "the source is the recorder or one of its ancestors"),
            Refusal::ForeignInTree(pid) => write!(
                f,
                "process {pid} in the tree of the source runs an executable that is not allowed"
            ),
            Refusal::Unknown(why) => write!(f, "{why}"),
        }
    }
}

/// The processes of the tree of `root` in one snapshot, taken conservatively: every process whose recorded parent id is a member is a member, whatever its
/// creation time (a process that only carries a recycled parent id is included, so it must be allow-listed too).
pub fn tree_of(root: ProcessIdentity, procs: &[Proc]) -> Vec<u32> {
    let mut members = vec![root.pid];
    let mut seen: HashSet<u32> = HashSet::from([root.pid]);
    let mut i = 0;
    while i < members.len() && members.len() < 4096 {
        let parent = members[i];
        for p in procs {
            if p.ppid == parent && p.pid != parent && seen.insert(p.pid) {
                members.push(p.pid);
            }
        }
        i += 1;
    }
    members
}

/// The whole check of the module documentation. `controller`: the process that must be the parent of the source (the test driver).
pub fn check(
    t: &AudioTarget,
    allow: &Allowlist,
    controller: ProcessIdentity,
    cache: &mut HashCache,
) -> Result<TreeInfo, Refusal> {
    if t.created == 0 {
        return Err(Refusal::Unknown(
            "the creation time of the source is unknown".into(),
        ));
    }
    let me = ProcessIdentity::current();
    if t.pid == me.pid {
        return Err(Refusal::IsRecorder);
    }
    let Some(now) = ProcessIdentity::of(t.pid) else {
        return Err(Refusal::Gone);
    };
    if now.start != t.created {
        return Err(Refusal::Recycled);
    }
    let Some(img) = image_path(t.pid) else {
        return Err(Refusal::Gone);
    };
    if !same_path(&img, &t.exe) {
        return Err(Refusal::WrongExecutable);
    }
    let h = cache.hash(&img).map_err(Refusal::Unknown)?;
    if !h.eq_ignore_ascii_case(&t.sha256) {
        return Err(Refusal::WrongHash);
    }
    if !allow.contains(&h) {
        return Err(Refusal::NotAllowed);
    }
    let procs = snapshot().map_err(Refusal::Unknown)?;
    // controlled origin: the parent of the source is the controller, which is still the same process and older than the source
    let parent = procs.iter().find(|p| p.pid == t.pid).map(|p| p.ppid);
    if parent != Some(controller.pid) || !controller.is_alive() || controller.start > t.created {
        return Err(Refusal::Uncontrolled);
    }
    // the recorder and its ancestors are never in the captured tree
    let mut ancestors = HashSet::from([me.pid]);
    let mut cur = me.pid;
    for _ in 0..64 {
        match procs.iter().find(|p| p.pid == cur) {
            Some(p) if p.ppid != 0 && ancestors.insert(p.ppid) => cur = p.ppid,
            _ => break,
        }
    }
    let members = tree_of(now, &procs);
    for m in &members {
        if ancestors.contains(m) {
            return Err(Refusal::IsRecorder);
        }
        if *m == t.pid {
            continue;
        }
        let ok = image_path(*m)
            .and_then(|p| cache.hash(&p).ok())
            .is_some_and(|h| allow.contains(&h));
        if !ok {
            // a child that ended between the snapshot and this look is not a foreign process - but one that is still listed (and only cannot be opened,
            // e.g. access denied) is refused: never fail open
            let still_listed = snapshot().map_or(true, |v| v.iter().any(|p| p.pid == *m));
            if !still_listed {
                continue;
            }
            return Err(Refusal::ForeignInTree(*m));
        }
    }
    Ok(TreeInfo { members })
}

/// The parent of this process, as an identity (the controller of a worker started by the driver).
pub fn parent_of_current() -> Option<ProcessIdentity> {
    let me = std::process::id();
    let procs = snapshot().ok()?;
    let ppid = procs.iter().find(|p| p.pid == me)?.ppid;
    let parent = ProcessIdentity::of(ppid)?;
    // a parent younger than this process is a recycled id, not the parent
    (parent.start <= ProcessIdentity::current().start).then_some(parent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_follows_parent_links_and_includes_a_process_that_only_carries_a_recycled_parent_id()
    {
        let procs = [
            Proc { pid: 10, ppid: 1 },
            Proc { pid: 11, ppid: 10 },
            Proc { pid: 12, ppid: 11 },
            // a process whose parent id 10 was recycled (it is older than the current process 10): conservatively a member, so it must be allowed
            Proc { pid: 13, ppid: 10 },
            Proc { pid: 14, ppid: 99 },
            Proc { pid: 15, ppid: 13 },
        ];
        let t = tree_of(
            ProcessIdentity {
                pid: 10,
                start: 1000,
            },
            &procs,
        );
        assert_eq!(t, vec![10, 11, 13, 12, 15]);
    }

    #[test]
    fn a_target_without_a_creation_time_or_naming_this_process_is_refused_before_anything_is_looked_up()
     {
        let me = ProcessIdentity::current();
        let allow = Allowlist::new(["00".to_string()]);
        let mut cache = HashCache::default();
        let t = AudioTarget {
            pid: me.pid,
            created: 0,
            exe: PathBuf::from("x.exe"),
            sha256: "00".into(),
        };
        assert!(matches!(
            check(&t, &allow, me, &mut cache),
            Err(Refusal::Unknown(_))
        ));
        let t = AudioTarget {
            created: me.start,
            ..t
        };
        assert_eq!(check(&t, &allow, me, &mut cache), Err(Refusal::IsRecorder));
    }

    #[test]
    fn a_running_process_that_is_not_the_expected_executable_or_not_allowed_is_refused() {
        // this test process itself: alive, known creation time, but it is the recorder -> refused; its parent (cargo) is not allowed either
        let me = ProcessIdentity::current();
        let parent = parent_of_current().expect("parent");
        let img = image_path(parent.pid).expect("image");
        let mut cache = HashCache::default();
        let h = cache.hash(&img).expect("hash");
        let t = AudioTarget {
            pid: parent.pid,
            created: parent.start,
            exe: img.clone(),
            sha256: h.clone(),
        };
        // not on the allow-list
        assert_eq!(
            check(&t, &Allowlist::new(["ab".to_string()]), me, &mut cache),
            Err(Refusal::NotAllowed)
        );
        // wrong hash
        let wrong = AudioTarget {
            sha256: "ff".repeat(32),
            ..t.clone()
        };
        assert_eq!(
            check(&wrong, &Allowlist::new([h.clone()]), me, &mut cache),
            Err(Refusal::WrongHash)
        );
        // wrong executable path
        let other = AudioTarget {
            exe: PathBuf::from("C:\\nowhere\\x.exe"),
            ..t.clone()
        };
        assert_eq!(
            check(&other, &Allowlist::new([h.clone()]), me, &mut cache),
            Err(Refusal::WrongExecutable)
        );
        // a recycled id: same pid, different creation time
        let recycled = AudioTarget {
            created: t.created + 1,
            ..t.clone()
        };
        assert_eq!(
            check(&recycled, &Allowlist::new([h.clone()]), me, &mut cache),
            Err(Refusal::Recycled)
        );
        // allowed and correct, but it is an ancestor of the recorder (and not started by the controller): refused
        let r = check(&t, &Allowlist::new([h]), me, &mut cache);
        assert!(
            matches!(r, Err(Refusal::Uncontrolled | Refusal::IsRecorder)),
            "{r:?}"
        );
    }
}
