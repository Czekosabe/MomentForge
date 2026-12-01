//! Runtime probes of the vendor encoder libraries (Task 006, D01). EXPERIMENTAL, read-only.
//!
//! Only the two documented version-query exports are called; no encode session is opened here:
//! * `nvEncodeAPI64.dll` -> `NvEncodeAPIGetMaxSupportedVersion(uint32_t*)` (NVENC programming guide, "Version compatibility");
//! * `amfrt64.dll` -> `AMFQueryVersion(amf_uint64*)` (AMF runtime query).
//!
//! A returned version proves that the library is present and answers — NOT that an encoder can be created for a given codec.

#![allow(unsafe_code)] // LoadLibrary/GetProcAddress and two C calls; SAFETY comments below (docs/UNSAFE_INVENTORY.md)

use windows::Win32::Foundation::FreeLibrary;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{PCSTR, PCWSTR};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `(major, minor)` of the NVENC API supported by the installed driver, or the failure text.
pub fn nvenc_max_api_version() -> Result<(u32, u32), String> {
    let name = wide("nvEncodeAPI64.dll");
    // SAFETY: NUL-terminated wide string; the module handle is freed on every path.
    unsafe {
        let m = LoadLibraryW(PCWSTR(name.as_ptr()))
            .map_err(|e| format!("LoadLibrary(nvEncodeAPI64.dll): {e}"))?;
        let r = (|| {
            let f = GetProcAddress(
                m,
                PCSTR(c"NvEncodeAPIGetMaxSupportedVersion".as_ptr().cast()),
            )
            .ok_or("export NvEncodeAPIGetMaxSupportedVersion not found")?;
            // C signature: NVENCSTATUS NVENCAPI NvEncodeAPIGetMaxSupportedVersion(uint32_t* version)
            // SAFETY: the export has exactly this documented signature (NVENC programming guide); `v` outlives the call.
            let f: unsafe extern "system" fn(*mut u32) -> i32 = std::mem::transmute(f);
            let mut v = 0u32;
            let st = f(&mut v);
            if st != 0 {
                return Err(format!(
                    "NvEncodeAPIGetMaxSupportedVersion returned status {st}"
                ));
            }
            Ok((v >> 4, v & 0xF))
        })();
        let _ = FreeLibrary(m);
        r
    }
}

/// `(major, minor, release, build)` of the installed AMF runtime, or the failure text.
pub fn amf_runtime_version() -> Result<(u32, u32, u32, u32), String> {
    let name = wide("amfrt64.dll");
    // SAFETY: NUL-terminated wide string; the module handle is freed on every path.
    unsafe {
        let m = LoadLibraryW(PCWSTR(name.as_ptr()))
            .map_err(|e| format!("LoadLibrary(amfrt64.dll): {e}"))?;
        let r = (|| {
            let f = GetProcAddress(m, PCSTR(c"AMFQueryVersion".as_ptr().cast()))
                .ok_or("export AMFQueryVersion not found")?;
            // C signature: AMF_RESULT AMF_CDECL_CALL AMFQueryVersion(amf_uint64* pVersion)
            // SAFETY: the export has exactly this documented signature (AMF runtime header); `v` outlives the call.
            let f: unsafe extern "C" fn(*mut u64) -> i32 = std::mem::transmute(f);
            let mut v = 0u64;
            let st = f(&mut v);
            if st != 0 {
                return Err(format!("AMFQueryVersion returned AMF_RESULT {st}"));
            }
            Ok((
                ((v >> 48) & 0xFFFF) as u32,
                ((v >> 32) & 0xFFFF) as u32,
                ((v >> 16) & 0xFFFF) as u32,
                (v & 0xFFFF) as u32,
            ))
        })();
        let _ = FreeLibrary(m);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::wide;

    #[test]
    fn wide_strings_are_nul_terminated() {
        assert_eq!(wide("ab"), vec![97, 98, 0]);
    }
}
