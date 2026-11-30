//! Handle census of the OWN process (Task 004, A07 leak analysis): which kernel object types do the open handles have?
//!
//! Walks the handle value space of the current process and asks `NtQueryObject(ObjectTypeInformation)` for each valid
//! value. Own-process handles only, no administrator rights, no driver, nothing is duplicated or modified. Used to compare
//! two points in time and to name the type of handles that remain after a lifecycle cycle.

#![allow(unsafe_code)] // one ntdll query on handle values of the own process; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use std::collections::BTreeMap;

use windows::Wdk::Foundation::{NtQueryObject, ObjectTypeInformation};
use windows::Win32::Foundation::HANDLE;

/// Upper bound of the scanned handle values (handle values are multiples of 4; 0x10000 covers 16 384 table slots).
const MAX_HANDLE_VALUE: usize = 0x1_0000;

/// One open handle of the own process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnHandle {
    /// Raw handle value.
    pub value: usize,
    /// Kernel object type name (`Event`, `File`, `Section`, ...).
    pub type_name: String,
}

/// Reads the object type name of one handle value; `None` if the value is not an open handle.
fn type_of(value: usize) -> Option<String> {
    // Buffer for OBJECT_TYPE_INFORMATION: a UNICODE_STRING header (16 bytes on x64) followed by the name characters
    // and further fields; 1 KiB is far above the longest object type name.
    let mut buf = [0u8; 1024];
    let mut ret = 0u32;
    // SAFETY: `buf` and `ret` are live locals of the stated size; the handle value is only queried (never closed,
    // duplicated or waited on) and an invalid value makes the call fail with an NTSTATUS error.
    let status = unsafe {
        NtQueryObject(
            Some(HANDLE(value as *mut core::ffi::c_void)),
            ObjectTypeInformation,
            Some(buf.as_mut_ptr().cast()),
            buf.len() as u32,
            Some(&raw mut ret),
        )
    };
    if status.0 < 0 {
        return None;
    }
    // UNICODE_STRING { Length: u16 (bytes), MaximumLength: u16, <padding to 8>, Buffer: *mut u16 (inside `buf`) }.
    let len_bytes = usize::from(u16::from_le_bytes([buf[0], buf[1]]));
    let ptr = u64::from_le_bytes(buf[8..16].try_into().ok()?) as usize;
    let base = buf.as_ptr() as usize;
    if len_bytes == 0 || ptr < base || ptr + len_bytes > base + buf.len() {
        return Some("?".into());
    }
    let off = ptr - base;
    let units: Vec<u16> = buf[off..off + len_bytes]
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

/// All open handles of the current process.
#[must_use]
pub fn census() -> Vec<OwnHandle> {
    (1..MAX_HANDLE_VALUE / 4)
        .map(|i| i * 4)
        .filter_map(|value| type_of(value).map(|type_name| OwnHandle { value, type_name }))
        .collect()
}

/// Number of open handles per object type.
#[must_use]
pub fn by_type(c: &[OwnHandle]) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for h in c {
        *m.entry(h.type_name.clone()).or_insert(0) += 1;
    }
    m
}

/// Per-type difference `after - before` (only types whose count changed).
#[must_use]
pub fn diff_by_type(
    before: &BTreeMap<String, usize>,
    after: &BTreeMap<String, usize>,
) -> BTreeMap<String, i64> {
    let mut keys: Vec<&String> = before.keys().chain(after.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter_map(|k| {
            let d = *after.get(k).unwrap_or(&0) as i64 - *before.get(k).unwrap_or(&0) as i64;
            (d != 0).then(|| (k.clone(), d))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn census_sees_a_new_event_handle_and_its_type() {
        use windows::Win32::System::Threading::CreateEventW;
        // SAFETY: plain call with no pointers; the handle is closed below.
        let ev = unsafe { CreateEventW(None, true, false, None) }.expect("event");
        // other tests run in parallel threads and change the handle table, so the check is made on THIS handle's value
        let v = ev.0 as usize;
        assert!(
            census()
                .iter()
                .any(|h| h.value == v && h.type_name == "Event"),
            "the new event handle must be listed with type Event"
        );
        // SAFETY: valid handle owned by this test.
        unsafe { windows::Win32::Foundation::CloseHandle(ev).expect("close") };
        assert!(
            !census()
                .iter()
                .any(|h| h.value == v && h.type_name == "Event"),
            "a closed handle must disappear from the census"
        );
    }

    #[test]
    fn invalid_values_are_not_handles() {
        assert!(type_of(0x7FFF_FFF0).is_none());
        assert!(type_of(4 * 0x3FFF).is_none());
    }

    #[test]
    fn diff_is_symmetric_and_ignores_unchanged() {
        let a: BTreeMap<String, usize> = [("File".into(), 3), ("Event".into(), 2)].into();
        let b: BTreeMap<String, usize> = [("File".into(), 3), ("Key".into(), 1)].into();
        let d = diff_by_type(&a, &b);
        assert_eq!(d.get("Event"), Some(&-2));
        assert_eq!(d.get("Key"), Some(&1));
        assert!(!d.contains_key("File"));
    }
}
