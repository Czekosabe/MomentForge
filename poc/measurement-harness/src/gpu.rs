//! Per-process GPU counters through PDH (the "GPU Engine" and "GPU Process Memory" counter sets).
//!
//! Design rules (task P01-0 §8.1):
//! * counters are added with `PdhAddEnglishCounterW`, so names do not depend on the Windows display language;
//! * only instances whose name starts with `pid_<pid>_` are reported — **whole-adapter numbers are never
//!   attributed to a process**;
//! * the adapter (`luid`) and the raw engine type name are kept: with an iGPU + dGPU there are several adapters, and
//!   vendors name engines differently (NVIDIA `VideoEncode`/`VideoDecode`, AMD `Video Codec 0`/`Video Decode 1`),
//!   so no vendor-neutral "Video Encode" mapping is attempted here;
//! * an unavailable counter is an error/`Unavailable`, an available counter with no instance for the PID is
//!   `NoInstance` — neither is ever reported as `0`.

use windows_sys::Win32::System::Performance::{
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};

/// PDH success code (`ERROR_SUCCESS`).
const PDH_OK: u32 = 0;
/// `PDH_CSTATUS_VALID_DATA` / `PDH_CSTATUS_NEW_DATA` are the only statuses whose value may be used.
const CSTATUS_VALID: u32 = 0;
const CSTATUS_NEW: u32 = 1;

/// One engine-utilisation instance belonging to the monitored process.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineReading {
    /// Adapter identifier, e.g. `0x00000000_0x00011420`.
    pub luid: String,
    /// Engine index within the adapter.
    pub engine: String,
    /// Raw engine type name as reported by the driver (e.g. `3D`, `VideoEncode`, `Video Codec 0`).
    pub engtype: String,
    /// Utilisation in percent of that engine (counter semantics: may be summed across engines only per adapter).
    pub utilization_pct: f64,
}

/// One memory instance (per adapter) belonging to the monitored process.
#[derive(Debug, Clone, PartialEq)]
pub struct MemoryReading {
    /// Adapter identifier.
    pub luid: String,
    /// Dedicated GPU memory in bytes (`None` if the counter had no valid value for this instance).
    pub dedicated_bytes: Option<i64>,
    /// Shared (system) memory used by the process on this adapter, in bytes.
    pub shared_bytes: Option<i64>,
}

/// Result of one GPU reading for a PID.
#[derive(Debug, Clone, PartialEq)]
pub enum GpuReading {
    /// At least one instance exists for the PID.
    Data {
        /// Engine instances.
        engines: Vec<EngineReading>,
        /// Memory instances.
        memory: Vec<MemoryReading>,
    },
    /// The counters work but the PID has no GPU instance at this instant (not zero, not an error).
    NoInstance,
    /// The first collection only primes the rate counters; no value yet.
    Priming,
}

/// Errors of the GPU counter layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GpuError {
    /// What failed.
    pub what: String,
    /// PDH status code.
    pub status: u32,
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (PDH status 0x{:08X})", self.what, self.status)
    }
}

impl std::error::Error for GpuError {}

/// An open PDH query with the three GPU counters.
#[derive(Debug)]
pub struct GpuCounters {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    mem_dedicated: PDH_HCOUNTER,
    mem_shared: PDH_HCOUNTER,
    collections: u32,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl GpuCounters {
    /// Opens the query and adds the counters; fails (without panicking) if the counter sets are missing.
    pub fn open() -> Result<Self, GpuError> {
        Self::open_with_paths(
            r"\GPU Engine(*)\Utilization Percentage",
            r"\GPU Process Memory(*)\Dedicated Usage",
            r"\GPU Process Memory(*)\Shared Usage",
        )
    }

    /// Like [`GpuCounters::open`] but with explicit counter paths (used to test the failure path).
    pub fn open_with_paths(
        engine: &str,
        mem_dedicated: &str,
        mem_shared: &str,
    ) -> Result<Self, GpuError> {
        let mut query: PDH_HQUERY = std::ptr::null_mut();
        // SAFETY: a null data source selects real-time data; `query` is a live local that receives the handle.
        let st = unsafe { PdhOpenQueryW(std::ptr::null(), 0, &raw mut query) };
        if st != PDH_OK {
            return Err(GpuError {
                what: "PdhOpenQueryW".into(),
                status: st,
            });
        }
        let mut me = Self {
            query,
            engine: std::ptr::null_mut(),
            mem_dedicated: std::ptr::null_mut(),
            mem_shared: std::ptr::null_mut(),
            collections: 0,
        };
        // From here on `me` owns `query` (closed in Drop), so early returns do not leak it.
        me.engine = me.add(engine)?;
        me.mem_dedicated = me.add(mem_dedicated)?;
        me.mem_shared = me.add(mem_shared)?;
        Ok(me)
    }

    fn add(&self, path: &str) -> Result<PDH_HCOUNTER, GpuError> {
        let w = wide(path);
        let mut counter: PDH_HCOUNTER = std::ptr::null_mut();
        // SAFETY: `self.query` is a valid open query; `w` is a NUL-terminated UTF-16 path outliving the call;
        // `counter` is a live local receiving the handle.
        let st = unsafe { PdhAddEnglishCounterW(self.query, w.as_ptr(), 0, &raw mut counter) };
        if st == PDH_OK {
            Ok(counter)
        } else {
            Err(GpuError {
                what: format!("PdhAddEnglishCounterW({path})"),
                status: st,
            })
        }
    }

    /// Collects once and returns the readings for `pid`.
    pub fn read_for_pid(&mut self, pid: u32) -> Result<GpuReading, GpuError> {
        // SAFETY: valid open query.
        let st = unsafe { PdhCollectQueryData(self.query) };
        if st != PDH_OK {
            return Err(GpuError {
                what: "PdhCollectQueryData".into(),
                status: st,
            });
        }
        self.collections += 1;
        if self.collections < 2 {
            return Ok(GpuReading::Priming);
        }
        let prefix = format!("pid_{pid}_");
        let engines_raw = Self::array(self.engine, PDH_FMT_DOUBLE)?;
        let ded_raw = Self::array(self.mem_dedicated, PDH_FMT_LARGE)?;
        let shr_raw = Self::array(self.mem_shared, PDH_FMT_LARGE)?;

        let mut engines = Vec::new();
        for (name, status, value) in engines_raw
            .into_iter()
            .filter(|(n, _, _)| n.starts_with(&prefix))
        {
            if status != CSTATUS_VALID && status != CSTATUS_NEW {
                continue;
            }
            engines.push(EngineReading {
                luid: between(&name, "_luid_", "_phys_").unwrap_or_default(),
                engine: between(&name, "_eng_", "_engtype_").unwrap_or_default(),
                engtype: name
                    .split("_engtype_")
                    .nth(1)
                    .unwrap_or_default()
                    .to_string(),
                utilization_pct: value.double(),
            });
        }
        let mut memory: Vec<MemoryReading> = Vec::new();
        for (raw, is_dedicated) in [(ded_raw, true), (shr_raw, false)] {
            for (name, status, value) in raw.into_iter().filter(|(n, _, _)| n.starts_with(&prefix))
            {
                let luid = between(&name, "_luid_", "_phys_").unwrap_or_default();
                let v = (status == CSTATUS_VALID || status == CSTATUS_NEW).then(|| value.large());
                let slot = match memory.iter().position(|m| m.luid == luid) {
                    Some(i) => i,
                    None => {
                        memory.push(MemoryReading {
                            luid,
                            dedicated_bytes: None,
                            shared_bytes: None,
                        });
                        memory.len() - 1
                    }
                };
                if is_dedicated {
                    memory[slot].dedicated_bytes = v;
                } else {
                    memory[slot].shared_bytes = v;
                }
            }
        }
        if engines.is_empty() && memory.is_empty() {
            Ok(GpuReading::NoInstance)
        } else {
            Ok(GpuReading::Data { engines, memory })
        }
    }

    /// Reads a wildcard counter as `(instance name, status, raw value)` triples.
    fn array(counter: PDH_HCOUNTER, fmt: u32) -> Result<Vec<(String, u32, Raw)>, GpuError> {
        let (mut size, mut count) = (0u32, 0u32);
        // SAFETY: valid counter; a null item buffer with size 0 is the documented way to query the required size.
        let st = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                fmt,
                &raw mut size,
                &raw mut count,
                std::ptr::null_mut(),
            )
        };
        if st != PDH_MORE_DATA {
            return if st == PDH_OK && count == 0 {
                Ok(Vec::new())
            } else {
                Err(GpuError {
                    what: "PdhGetFormattedCounterArrayW(size)".into(),
                    status: st,
                })
            };
        }
        // 8-byte aligned backing store (the items contain pointers and 64-bit values); sized in u64 units.
        let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
        let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut size2 = (buf.len() * 8) as u32;
        // SAFETY: valid counter; `items` points to `size2` writable bytes, 8-byte aligned; `size2`/`count` are live locals.
        let st = unsafe {
            PdhGetFormattedCounterArrayW(counter, fmt, &raw mut size2, &raw mut count, items)
        };
        if st != PDH_OK {
            return Err(GpuError {
                what: "PdhGetFormattedCounterArrayW(data)".into(),
                status: st,
            });
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count as usize {
            // SAFETY: PDH filled `count` consecutive items inside `buf`; `i < count`.
            let item = unsafe { &*items.add(i) };
            // SAFETY: `szName` is a NUL-terminated UTF-16 string stored inside `buf`, which is still alive.
            let name = unsafe { read_wstr(item.szName) };
            // SAFETY: the union member read matches the format flag requested for this counter.
            let raw = unsafe {
                Raw {
                    d: item.FmtValue.Anonymous.doubleValue,
                    l: item.FmtValue.Anonymous.largeValue,
                    fmt,
                }
            };
            out.push((name, item.FmtValue.CStatus, raw));
        }
        Ok(out)
    }
}

/// Both interpretations of a formatted value are captured; only the one matching `fmt` is meaningful.
#[derive(Debug, Clone, Copy)]
struct Raw {
    d: f64,
    l: i64,
    fmt: u32,
}

impl Raw {
    fn double(&self) -> f64 {
        if self.fmt == PDH_FMT_DOUBLE {
            self.d
        } else {
            f64::NAN
        }
    }
    fn large(&self) -> i64 {
        if self.fmt == PDH_FMT_LARGE { self.l } else { 0 }
    }
}

/// # Safety
/// `p` must be null or point to a NUL-terminated UTF-16 string that stays valid for the duration of the call.
unsafe fn read_wstr(p: *const u16) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    // SAFETY: caller guarantees NUL termination, so the scan stops inside the allocation.
    while unsafe { *p.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: `len` units were just verified readable.
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, len) })
}

fn between(s: &str, start: &str, end: &str) -> Option<String> {
    let a = s.find(start)? + start.len();
    let b = s[a..].find(end)? + a;
    Some(s[a..b].to_string())
}

impl Drop for GpuCounters {
    fn drop(&mut self) {
        // SAFETY: `self.query` is the open query created in `open_with_paths`; closing it also releases the counters.
        let _ = unsafe { PdhCloseQuery(self.query) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instance_name_parsing() {
        let n = "pid_1184_luid_0x00000000_0x00011420_phys_0_eng_5_engtype_Video Decode 1";
        assert_eq!(
            between(n, "_luid_", "_phys_").as_deref(),
            Some("0x00000000_0x00011420")
        );
        assert_eq!(between(n, "_eng_", "_engtype_").as_deref(), Some("5"));
        assert_eq!(n.split("_engtype_").nth(1), Some("Video Decode 1"));
    }

    #[test]
    fn missing_counter_is_an_error_not_a_panic_or_zero() {
        let e = GpuCounters::open_with_paths(
            r"\No Such Counter Set(*)\Nothing",
            r"\GPU Process Memory(*)\Dedicated Usage",
            r"\GPU Process Memory(*)\Shared Usage",
        )
        .unwrap_err();
        assert!(e.what.contains("No Such Counter Set"), "{e}");
        assert_ne!(e.status, 0);
    }

    #[test]
    fn real_counters_for_this_process_report_no_instance_not_zero() {
        // This test process does not use the GPU, so after priming we expect NoInstance (never fabricated zeros).
        let mut g = match GpuCounters::open() {
            Ok(g) => g,
            Err(e) => {
                eprintln!("GPU counters unavailable on this machine: {e}");
                return;
            }
        };
        let pid = std::process::id();
        assert_eq!(g.read_for_pid(pid).unwrap(), GpuReading::Priming);
        std::thread::sleep(std::time::Duration::from_millis(300));
        match g.read_for_pid(pid).unwrap() {
            GpuReading::NoInstance => {}
            GpuReading::Data { .. } => {} // a driver may attribute a tiny context to any process; acceptable, but never silent zeros
            GpuReading::Priming => panic!("second collection must not be priming"),
        }
    }
}
