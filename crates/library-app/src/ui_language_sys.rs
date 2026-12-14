//! Reading the Windows user UI language (Task 037, LOC-1, ADR 0069 §2): the only unsafe part of the localization.
//!
//! `GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, …)` returns the user's preferred UI languages as an ordered, null-delimited list of BCP 47
//! names ending with two nulls; Microsoft: "the user UI language is the first language in the user preferred UI languages list". The size is
//! queried first (buffer NULL, size 0), then the list is read into an owned buffer of exactly that size (bounded by [`MAX_CHARS`]). A list that
//! grew between the two calls (`ERROR_INSUFFICIENT_BUFFER`) is read again, at most [`ATTEMPTS`] times. Only the list is read: nothing is set or
//! changed (an application cannot change the user UI language), and region, locale, keyboard layout and formats are never read. The choice of the
//! interface language from the list is the safe, tested `localization::detect`.

#![allow(unsafe_code)]

use localization::detect::UiLanguageSource;
use windows::Win32::Globalization::{GetUserPreferredUILanguages, MUI_LANGUAGE_NAME};
use windows::core::PWSTR;

/// The longest list read (characters including the terminating nulls); a longer one is a failure, not a truncation.
pub const MAX_CHARS: u32 = 4096;
/// Readings of a list that changed between the size query and the read.
pub const ATTEMPTS: usize = 3;

/// The Windows reader.
#[derive(Debug, Clone, Copy, Default)]
pub struct WindowsUiLanguages;

/// Splits a `MUI_LANGUAGE_NAME` multi-string (null-delimited, ending with two nulls) into names.
pub fn split_multi_string(buf: &[u16]) -> Vec<String> {
    buf.split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

impl UiLanguageSource for WindowsUiLanguages {
    fn preferred_ui_languages(&self) -> Result<Vec<String>, String> {
        let mut last = String::from("not-read");
        for _ in 0..ATTEMPTS {
            let mut count = 0u32;
            let mut chars = 0u32;
            // SAFETY: both out-pointers point to live local u32 values for the duration of the call; the buffer is NULL with size 0, the
            // documented way to query the required size (nothing is written through it).
            let size = unsafe {
                GetUserPreferredUILanguages(MUI_LANGUAGE_NAME, &raw mut count, None, &raw mut chars)
            };
            if let Err(e) = size {
                return Err(format!("size-query-failed: {:#x}", e.code().0));
            }
            if chars == 0 {
                return Ok(Vec::new());
            }
            if chars > MAX_CHARS {
                return Err(format!("list-too-long: {chars}"));
            }
            let mut buf = vec![0u16; chars as usize];
            let mut len = chars;
            // SAFETY: `buf` is an owned, writable buffer of exactly `len` u16 elements that outlives the call, and `len` (in/out) tells the function
            // its size in characters; the function writes at most that many and reports the written size in `len`. The out-pointers point to live
            // local u32 values.
            let read = unsafe {
                GetUserPreferredUILanguages(
                    MUI_LANGUAGE_NAME,
                    &raw mut count,
                    Some(PWSTR(buf.as_mut_ptr())),
                    &raw mut len,
                )
            };
            match read {
                Ok(()) => {
                    let used = (len as usize).min(buf.len());
                    return Ok(split_multi_string(&buf[..used]));
                }
                // ERROR_INSUFFICIENT_BUFFER (0x8007007A as HRESULT): the list changed between the calls; read again
                Err(e) if e.code().0 as u32 == 0x8007_007A => last = "list-changed".into(),
                Err(e) => return Err(format!("read-failed: {:#x}", e.code().0)),
            }
        }
        Err(last)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_multi_string_is_split_at_nulls_and_ends_at_the_double_null() {
        let w = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        let mut buf = w("pl-PL");
        buf.push(0);
        buf.extend(w("en-US"));
        buf.extend([0, 0]);
        assert_eq!(
            split_multi_string(&buf),
            vec!["pl-PL".to_string(), "en-US".to_string()]
        );
        assert!(split_multi_string(&[0, 0]).is_empty());
        assert!(split_multi_string(&[]).is_empty());
        // without the terminating nulls (a truncated list) the names read so far are kept
        assert_eq!(split_multi_string(&w("de-DE")), vec!["de-DE".to_string()]);
    }

    /// The real reading on this machine (nothing is changed): it succeeds and gives well-formed names. Which language it is depends on the machine
    /// and is not asserted.
    #[test]
    fn the_real_reading_gives_well_formed_names() {
        let r = WindowsUiLanguages.preferred_ui_languages();
        let list = r.expect("GetUserPreferredUILanguages");
        assert!(!list.is_empty(), "a user UI language exists");
        for n in &list {
            assert!(localization::detect::primary_subtag(n).is_some(), "{n:?}");
        }
    }
}
