//! Free space of a volume. The only `unsafe` of the crate: one documented Win32 call (same pattern as `poc/measurement-harness`).

#![allow(unsafe_code)]

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

/// Bytes available to the caller on the volume that contains `dir` (which must exist); `None` when the query fails.
#[must_use]
pub fn free_bytes(dir: &Path) -> Option<u64> {
    let wide: Vec<u16> = dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free = 0u64;
    // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call; `free` is a live local; the other two out-parameters are documented as
    // optional and passed as null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &raw mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(free)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_folder_has_space_and_a_missing_one_is_none() {
        assert!(free_bytes(&std::env::temp_dir()).unwrap() > 0);
        assert!(free_bytes(Path::new(r"Z:\definitely\not\here")).is_none());
    }
}
