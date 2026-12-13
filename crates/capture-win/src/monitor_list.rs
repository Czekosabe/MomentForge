//! The list of monitors the user can choose from, and the identity model of a monitor source (Task 036, Phase 06-H, ADR 0068). No `unsafe`.
//!
//! * The facts come from a [`MonitorSys`]: the real one ([`RealMonitors`], `monitor_sys`) reads the display topology and monitor METADATA only - CCD paths
//!   and names, the HMONITOR list, DPI. Nothing here (or there) reads a picture of a monitor: no device context, no capture item, no thumbnail.
//! * One entry per logical source Windows composes (an HMONITOR whose GDI view name has exactly one active CCD source). The identity joins the logical
//!   source (GDI name + CCD adapter LUID + CCD source id), the HMONITOR, a token of the PHYSICAL target and fingerprints - see
//!   [`recording_core::source::MonitorIdentity`]. A name, a number or a handle alone never identifies a monitor.
//! * Entries that cannot be identified without doubt are listed but not selectable: a source shown on several physical monitors (clone), a source without a
//!   monitor, an HMONITOR without its CCD source (e.g. an invisible mirroring pseudo-monitor, or no CCD access), a disconnected target, and every entry
//!   whose source, handle, target or fingerprint repeats in the topology (ambiguous). A topology that changed while it was read is retried, then refused.
//! * Hardware data stay in memory: the device path and the EDID ids are only hashed (salted with the [`IdSalt`] of the application session) into the
//!   target token. Nothing of them is printed or logged; `Debug` of the raw facts hides them.
#![forbid(unsafe_code)]

use recording_core::source::{Availability, MonitorIdentity};
use std::hash::{BuildHasher, Hash, Hasher};

/// The longest list (a bound for the UI and the worker; more monitors are cut and the list says so).
pub const MAX_MONITORS: usize = 16;

/// One physical target (monitor) of a CCD path, as read. `device_path` and `edid` are hashed, never shown.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct RawTarget {
    pub adapter_luid: u64,
    pub id: u32,
    /// `targetAvailable` of the path: false = the monitor is not connected any more.
    pub available: bool,
    /// `DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY`.
    pub technology: i32,
    /// `DISPLAYCONFIG_ROTATION` (1 = none, 2 = 90°, 3 = 180°, 4 = 270°, clockwise).
    pub rotation: i32,
    /// Refresh rate as a fraction (numerator, denominator).
    pub refresh: (u32, u32),
    /// The friendly name (EDID or forced); display only.
    pub friendly: String,
    /// `monitorDevicePath` (format not documented): hashed only.
    pub device_path: String,
    /// EDID manufacturer and product code, when valid: hashed only.
    pub edid: Option<(u16, u16)>,
    pub connector: u32,
}

impl std::fmt::Debug for RawTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawTarget")
            .field("adapter_luid", &self.adapter_luid)
            .field("id", &self.id)
            .field("available", &self.available)
            .finish_non_exhaustive()
    }
}

/// One active logical source (CCD) with its mode and its targets.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawSource {
    pub adapter_luid: u64,
    pub id: u32,
    /// `viewGdiDeviceName` (`\\.\DISPLAYn`).
    pub gdi_name: String,
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
    pub targets: Vec<RawTarget>,
}

/// One HMONITOR of the desktop (EnumDisplayMonitors + GetMonitorInfo).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawGdiMonitor {
    pub hmonitor: u64,
    /// `szDevice` - the GDI name that pairs it with its CCD source.
    pub gdi_name: String,
    pub primary: bool,
    pub dpi: Option<u32>,
}

/// The facts of one reading of the topology.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawTopology {
    pub sources: Vec<RawSource>,
    pub monitors: Vec<RawGdiMonitor>,
    /// Why the reading is not usable (no CCD access, a topology that kept changing ...): every entry is then refused.
    pub problem: Option<String>,
}

/// Reads the topology. Implementations never read pictures.
pub trait MonitorSys: Send + Sync {
    fn read(&self) -> RawTopology;
}

/// The real topology of this desktop (`monitor_sys`: CCD + HMONITOR metadata).
#[derive(Debug, Clone, Copy, Default)]
pub struct RealMonitors;

impl MonitorSys for RealMonitors {
    fn read(&self) -> RawTopology {
        crate::monitor_sys::read_topology()
    }
}

/// The salt of the identity hashes of one application session (random; passed by the UI to the worker it starts). Tokens of two sessions never compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdSalt(u64);

impl IdSalt {
    /// A new random salt (std's randomly keyed hasher; no extra dependency).
    pub fn fresh() -> IdSalt {
        let s = std::hash::RandomState::new();
        let mut h = s.build_hasher();
        std::process::id().hash(&mut h);
        std::time::SystemTime::now().hash(&mut h);
        IdSalt(h.finish() | 1)
    }
    pub fn to_arg(self) -> String {
        format!("{:016x}", self.0)
    }
    pub fn parse(s: &str) -> Result<IdSalt, String> {
        if s.len() != 16 {
            return Err("the identity salt is 16 hex digits".into());
        }
        let v = u64::from_str_radix(s, 16).map_err(|_| "the identity salt is not hex")?;
        if v == 0 {
            return Err("the identity salt must not be 0".into());
        }
        Ok(IdSalt(v))
    }
    #[cfg(test)]
    pub(crate) fn fixed(v: u64) -> IdSalt {
        IdSalt(v)
    }
}

/// A salted 64-bit hash, never 0. A pseudonymising token for comparisons inside one application session (SipHash of std with the salt as the first input);
/// not a cryptographic guarantee.
fn salted(salt: IdSalt, what: &str, parts: impl FnOnce(&mut std::hash::DefaultHasher)) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    salt.0.hash(&mut h);
    what.hash(&mut h);
    parts(&mut h);
    h.finish().max(1)
}

/// One monitor of the list (what the user sees, and the identity behind it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorEntry {
    pub identity: MonitorIdentity,
    /// The friendly name, or a neutral one when the monitor has none.
    pub name: String,
    pub primary: bool,
    /// The mode of the source in physical pixels (the size of every picture).
    pub width: u32,
    pub height: u32,
    /// Refresh rate in millihertz (0 = unknown).
    pub refresh_mhz: u32,
    /// Clockwise rotation in degrees.
    pub rotation: u32,
    /// Position on the virtual screen.
    pub x: i32,
    pub y: i32,
    pub dpi: Option<u32>,
    /// The kind of connection (display text).
    pub connection: &'static str,
    pub availability: Availability,
}

impl MonitorEntry {
    /// What tells this monitor apart from another with the same name (screen only, never logged).
    pub fn distinguisher(&self) -> String {
        format!(
            "{} · {} · pozycja ({}, {})",
            self.identity.device, self.connection, self.x, self.y
        )
    }

    /// Resolution, refresh rate and orientation (screen only).
    pub fn mode_text(&self) -> String {
        let hz = if self.refresh_mhz == 0 {
            "? Hz".to_string()
        } else {
            format!("{:.2} Hz", f64::from(self.refresh_mhz) / 1000.0)
        };
        let orient = match self.rotation {
            0 => "poziomo".to_string(),
            r => format!("obrót {r}°"),
        };
        let dpi = self.dpi.map_or(String::new(), |d| format!(" · {d} DPI"));
        format!("{}×{} · {hz} · {orient}{dpi}", self.width, self.height)
    }
}

/// The list of one reading.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MonitorList {
    pub entries: Vec<MonitorEntry>,
    /// The fingerprint of the whole topology (every identity of this list carries it).
    pub topology: u64,
    /// Why the list is incomplete or nothing can be chosen (shown to the user).
    pub problem: Option<String>,
}

fn connection(technology: i32) -> &'static str {
    match technology {
        0 => "VGA",
        4 => "DVI",
        5 => "HDMI",
        6 | 11 | 13 => "ekran wbudowany",
        i32::MIN => "ekran wbudowany",
        10 => "DisplayPort",
        12 => "UDI",
        15 => "Miracast",
        16 | 17 => "wyświetlacz pośredni",
        _ => "inne złącze",
    }
}

fn degrees(rotation: i32) -> u32 {
    match rotation {
        2 => 90,
        3 => 180,
        4 => 270,
        _ => 0,
    }
}

/// Builds the list from one reading. Pure: the same facts and salt give the same list.
pub fn build_list(raw: &RawTopology, salt: IdSalt) -> MonitorList {
    let mut entries = Vec::new();
    let mut problem = raw.problem.clone();
    for m in raw.monitors.iter().take(MAX_MONITORS) {
        let sources: Vec<&RawSource> = raw
            .sources
            .iter()
            .filter(|s| s.gdi_name == m.gdi_name)
            .collect();
        let mut identity = MonitorIdentity {
            device: m.gdi_name.clone(),
            adapter_luid: 0,
            output: 0,
            hmonitor: m.hmonitor,
            target: 0,
            fingerprint: 0,
            topology: 0,
        };
        let mut e = MonitorEntry {
            identity: identity.clone(),
            name: "Monitor (nazwa niedostępna)".into(),
            primary: m.primary,
            width: 0,
            height: 0,
            refresh_mhz: 0,
            rotation: 0,
            x: 0,
            y: 0,
            dpi: m.dpi,
            connection: "nieznane złącze",
            availability: Availability::Available,
        };
        let unsupported = |why: &str| Availability::Unsupported(why.to_string());
        match sources.as_slice() {
            [] => {
                e.availability = unsupported(
                    "niepełna identyfikacja: brak danych topologii (CCD) dla tego obszaru pulpitu",
                );
            }
            [s] => {
                identity.adapter_luid = s.adapter_luid;
                identity.output = s.id;
                e.width = s.width;
                e.height = s.height;
                e.x = s.x;
                e.y = s.y;
                match s.targets.as_slice() {
                    [] => e.availability = unsupported("źródło obrazu bez monitora fizycznego"),
                    [t] => {
                        if !t.friendly.trim().is_empty() {
                            e.name = t.friendly.trim().chars().take(64).collect();
                        }
                        e.connection = connection(t.technology);
                        e.rotation = degrees(t.rotation);
                        e.refresh_mhz = if t.refresh.1 == 0 {
                            0
                        } else {
                            u32::try_from(u64::from(t.refresh.0) * 1000 / u64::from(t.refresh.1))
                                .unwrap_or(0)
                        };
                        identity.target = salted(salt, "target", |h| {
                            t.adapter_luid.hash(h);
                            t.id.hash(h);
                            t.device_path.hash(h);
                            t.edid.hash(h);
                            t.connector.hash(h);
                            t.technology.hash(h);
                        });
                        if !t.available {
                            e.availability = Availability::Gone("monitor jest odłączony".into());
                        } else if s.width == 0 || s.height == 0 {
                            e.availability = unsupported("monitor nie ma trybu obrazu");
                        }
                    }
                    _ => {
                        e.availability = unsupported(
                            "tryb klonowania: ten sam obraz pokazuje kilka monitorów fizycznych (tożsamość niejednoznaczna)",
                        );
                    }
                }
            }
            _ => e.availability = unsupported("niejednoznaczna nazwa urządzenia w topologii"),
        }
        if identity.target != 0 {
            identity.fingerprint = salted(salt, "monitor", |h| {
                identity.device.hash(h);
                identity.adapter_luid.hash(h);
                identity.output.hash(h);
                identity.hmonitor.hash(h);
                identity.target.hash(h);
                (e.x, e.y, e.width, e.height, e.rotation, e.refresh_mhz).hash(h);
            });
        }
        e.identity = identity;
        entries.push(e);
    }
    if raw.monitors.len() > MAX_MONITORS {
        problem.get_or_insert_with(|| format!("pokazano tylko {MAX_MONITORS} monitorów"));
    }
    // ambiguity: a repeated source, handle, target or fingerprint makes every entry involved unselectable (never "the first one")
    let n = entries.len();
    for i in 0..n {
        let a = &entries[i].identity;
        let repeated = (0..n).filter(|&j| j != i).any(|j| {
            let b = &entries[j].identity;
            a.hmonitor == b.hmonitor
                || (a.adapter_luid != 0 && a.adapter_luid == b.adapter_luid && a.output == b.output)
                || (a.target != 0 && a.target == b.target)
                || (a.fingerprint != 0 && a.fingerprint == b.fingerprint)
        });
        if repeated {
            entries[i].availability = Availability::Unsupported(
                "niejednoznaczna tożsamość: te same identyfikatory ma inny wpis topologii".into(),
            );
        }
    }
    if let Some(p) = &problem
        && raw.problem.is_some()
    {
        for e in &mut entries {
            e.availability = Availability::Unsupported(format!("topologia nieczytelna: {p}"));
        }
    }
    let mut prints: Vec<u64> = entries.iter().map(|e| e.identity.fingerprint).collect();
    prints.sort_unstable();
    let topology = salted(salt, "topology", |h| {
        prints.hash(h);
        raw.sources.len().hash(h);
        raw.monitors.len().hash(h);
        raw.problem.is_some().hash(h);
    });
    for e in &mut entries {
        e.identity.topology = topology;
    }
    MonitorList {
        entries,
        topology,
        problem,
    }
}

/// Reads and builds the list.
pub fn list_monitors(sys: &dyn MonitorSys, salt: IdSalt) -> MonitorList {
    build_list(&sys.read(), salt)
}

/// Why a monitor identity no longer holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stale {
    /// No monitor with this source and target exists any more.
    Gone,
    /// The same source and target, but something of the identity changed (mode, position, rotation, handle, topology).
    Changed,
    /// The monitor is there with the same identity but cannot be captured now.
    Unavailable(String),
}

impl std::fmt::Display for Stale {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stale::Gone => write!(
                f,
                "the monitor is no longer connected or has another identity"
            ),
            Stale::Changed => write!(
                f,
                "the monitor or the display topology changed (mode, position, rotation, handle or another monitor)"
            ),
            Stale::Unavailable(w) => write!(f, "the monitor cannot be captured now: {w}"),
        }
    }
}

/// Verifies NOW (a fresh reading) that `id` still names exactly the same monitor in exactly the same topology, and that it can be captured.
pub fn verify(
    sys: &dyn MonitorSys,
    salt: IdSalt,
    id: &MonitorIdentity,
) -> Result<MonitorEntry, Stale> {
    let list = list_monitors(sys, salt);
    if let Some(e) = list.entries.iter().find(|e| e.identity == *id) {
        return match &e.availability {
            Availability::Available => Ok(e.clone()),
            Availability::Hidden(w) | Availability::Gone(w) | Availability::Unsupported(w) => {
                Err(Stale::Unavailable(w.clone()))
            }
        };
    }
    let same_device = list.entries.iter().any(|e| {
        e.identity.adapter_luid == id.adapter_luid
            && e.identity.output == id.output
            && e.identity.target == id.target
    });
    Err(if same_device {
        Stale::Changed
    } else {
        Stale::Gone
    })
}

/// The identity of a monitor as one command-line value (UI -> worker). Only salted hashes, the GDI name and a handle; no hardware data.
pub fn identity_arg(m: &MonitorIdentity) -> String {
    format!(
        "m1:{}:{:x}:{}:{:x}:{:x}:{:x}:{:x}",
        m.device, m.adapter_luid, m.output, m.hmonitor, m.target, m.fingerprint, m.topology
    )
}

/// Parses [`identity_arg`]; refuses anything else (a partial identity included).
pub fn parse_identity_arg(s: &str) -> Result<MonitorIdentity, String> {
    let p: Vec<&str> = s.split(':').collect();
    if p.len() != 8 || p[0] != "m1" {
        return Err(
            "a monitor identity is m1:device:luid:source:hmonitor:target:fingerprint:topology"
                .into(),
        );
    }
    let hex = |i: usize, what: &str| {
        u64::from_str_radix(p[i], 16).map_err(|_| format!("monitor identity: invalid {what}"))
    };
    let m = MonitorIdentity {
        device: p[1].to_string(),
        adapter_luid: hex(2, "adapter")?,
        output: p[3]
            .parse()
            .map_err(|_| "monitor identity: invalid source id")?,
        hmonitor: hex(4, "handle")?,
        target: hex(5, "target")?,
        fingerprint: hex(6, "fingerprint")?,
        topology: hex(7, "topology")?,
    };
    if !recording_core::source::SourceIdentity::Monitor(m.clone()).is_complete() {
        return Err("monitor identity: partial".into());
    }
    Ok(m)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn target(luid: u64, id: u32, path: &str, connector: u32) -> RawTarget {
        RawTarget {
            adapter_luid: luid,
            id,
            available: true,
            technology: 5,
            rotation: 1,
            refresh: (60000, 1000),
            friendly: "Generic 24".into(),
            device_path: path.into(),
            edid: Some((0x1234, 0x5678)),
            connector,
        }
    }
    pub(crate) fn source(luid: u64, id: u32, n: u32, x: i32, targets: Vec<RawTarget>) -> RawSource {
        RawSource {
            adapter_luid: luid,
            id,
            gdi_name: format!(r"\\.\DISPLAY{n}"),
            width: 1920,
            height: 1080,
            x,
            y: 0,
            targets,
        }
    }
    pub(crate) fn gdi(h: u64, n: u32, primary: bool) -> RawGdiMonitor {
        RawGdiMonitor {
            hmonitor: h,
            gdi_name: format!(r"\\.\DISPLAY{n}"),
            primary,
            dpi: Some(96),
        }
    }
    /// Two identical monitor models (same friendly name, same EDID ids) on two connectors.
    pub(crate) fn two_identical() -> RawTopology {
        RawTopology {
            sources: vec![
                source(7, 0, 1, 0, vec![target(7, 100, "p-a", 1)]),
                source(7, 1, 2, 1920, vec![target(7, 101, "p-b", 2)]),
            ],
            monitors: vec![gdi(0x10, 1, true), gdi(0x20, 2, false)],
            problem: None,
        }
    }
    const SALT: u64 = 0x5eed;

    #[test]
    fn identical_names_are_told_apart_and_every_identity_is_complete() {
        let l = build_list(&two_identical(), IdSalt::fixed(SALT));
        assert_eq!(l.entries.len(), 2);
        let (a, b) = (&l.entries[0], &l.entries[1]);
        assert_eq!(a.name, b.name, "the same friendly name");
        assert_ne!(a.identity, b.identity);
        assert_ne!(a.identity.target, b.identity.target);
        assert_ne!(a.distinguisher(), b.distinguisher());
        for e in &l.entries {
            assert_eq!(e.availability, Availability::Available);
            assert!(
                recording_core::source::SourceIdentity::Monitor(e.identity.clone()).is_complete()
            );
            assert_eq!(e.identity.topology, l.topology);
        }
        assert!(a.primary && !b.primary);
        assert_eq!(a.mode_text(), "1920×1080 · 60.00 Hz · poziomo · 96 DPI");
    }

    #[test]
    fn the_salt_changes_every_token_and_hardware_data_never_appear() {
        let a = build_list(&two_identical(), IdSalt::fixed(1));
        let b = build_list(&two_identical(), IdSalt::fixed(2));
        assert_ne!(a.entries[0].identity.target, b.entries[0].identity.target);
        assert_ne!(
            a.entries[0].identity.fingerprint,
            b.entries[0].identity.fingerprint
        );
        let shown = format!(
            "{a:?} {} {}",
            identity_arg(&a.entries[0].identity),
            a.entries[0].distinguisher()
        );
        for secret in ["p-a", "p-b", "1234", "5678", "4660", "22136"] {
            assert!(!shown.contains(secret), "{secret} leaked: {shown}");
        }
    }

    #[test]
    fn clone_mode_missing_ccd_disconnected_and_repeated_ids_are_not_selectable() {
        let mut t = two_identical();
        t.sources[0].targets.push(target(7, 102, "p-c", 3)); // clone
        t.sources[1].targets[0].available = false; // disconnected
        t.monitors.push(gdi(0x30, 9, false)); // an HMONITOR without CCD source (pseudo-monitor / no access)
        let l = build_list(&t, IdSalt::fixed(SALT));
        assert!(
            matches!(&l.entries[0].availability, Availability::Unsupported(w) if w.contains("klonowania"))
        );
        assert!(matches!(&l.entries[1].availability, Availability::Gone(_)));
        assert!(
            matches!(&l.entries[2].availability, Availability::Unsupported(w) if w.contains("niepełna"))
        );
        assert!(
            !recording_core::source::SourceIdentity::Monitor(l.entries[2].identity.clone())
                .is_complete()
        );
        // the same handle reported twice (inconsistent reading): both refused, never "the first one"
        let mut t = two_identical();
        t.monitors[1].hmonitor = 0x10;
        let l = build_list(&t, IdSalt::fixed(SALT));
        assert!(l.entries.iter().all(|e| matches!(&e.availability, Availability::Unsupported(w) if w.contains("niejednoznaczna"))));
        // a reading with a problem refuses everything
        let mut t = two_identical();
        t.problem = Some("brak dostępu".into());
        let l = build_list(&t, IdSalt::fixed(SALT));
        assert!(
            l.entries
                .iter()
                .all(|e| e.availability != Availability::Available)
        );
        assert!(l.problem.is_some());
    }

    struct Fixed(std::sync::Mutex<RawTopology>);
    impl MonitorSys for Fixed {
        fn read(&self) -> RawTopology {
            self.0.lock().map(|t| t.clone()).unwrap_or_default()
        }
    }

    #[test]
    fn verification_detects_disconnect_mode_change_handle_reuse_and_any_topology_change() {
        let salt = IdSalt::fixed(SALT);
        let sys = Fixed(std::sync::Mutex::new(two_identical()));
        let chosen = list_monitors(&sys, salt).entries[1].identity.clone();
        assert!(verify(&sys, salt, &chosen).is_ok());
        let set = |f: &dyn Fn(&mut RawTopology)| {
            let mut t = two_identical();
            f(&mut t);
            *sys.0.lock().unwrap() = t;
        };
        // a resolution change of the chosen monitor
        set(&|t| t.sources[1].width = 2560);
        assert_eq!(verify(&sys, salt, &chosen), Err(Stale::Changed));
        // a change of ANOTHER monitor (the topology changed): conservative, the choice is stale
        set(&|t| t.sources[0].x = -1920);
        assert_eq!(verify(&sys, salt, &chosen), Err(Stale::Changed));
        // the chosen monitor disconnected (its source and target are gone)
        set(&|t| {
            t.sources.truncate(1);
            t.monitors.truncate(1);
        });
        assert_eq!(verify(&sys, salt, &chosen), Err(Stale::Gone));
        // its handle is now used by another monitor (handle reuse): not the same identity
        set(&|t| {
            t.sources[1].targets[0] = target(7, 105, "p-other", 4);
        });
        assert_eq!(verify(&sys, salt, &chosen), Err(Stale::Gone));
        // the primary changed (positions move): stale
        set(&|t| {
            t.sources[0].x = -1920;
            t.sources[1].x = 0;
            t.monitors[0].primary = false;
            t.monitors[1].primary = true;
        });
        assert!(verify(&sys, salt, &chosen).is_err());
        // a new handle for the same monitor (re-plug): stale
        set(&|t| t.monitors[1].hmonitor = 0x99);
        assert!(verify(&sys, salt, &chosen).is_err());
        // a rotation
        set(&|t| t.sources[1].targets[0].rotation = 2);
        assert_eq!(verify(&sys, salt, &chosen), Err(Stale::Changed));
        // back to the same topology: valid again (same salt, same facts)
        set(&|_| {});
        assert!(verify(&sys, salt, &chosen).is_ok());
        // a DPI change alone does not change the identity (pictures are in physical pixels)
        set(&|t| t.monitors[1].dpi = Some(144));
        assert!(verify(&sys, salt, &chosen).is_ok());
    }

    #[test]
    fn the_identity_argument_round_trips_and_partial_ones_are_refused() {
        let l = build_list(&two_identical(), IdSalt::fixed(SALT));
        let id = &l.entries[0].identity;
        assert_eq!(parse_identity_arg(&identity_arg(id)).as_ref(), Ok(id));
        assert!(parse_identity_arg("m1:x:1:0:0:1:1:1").is_err(), "handle 0");
        assert!(parse_identity_arg("m1:x:1:0:1:1:1").is_err(), "too short");
        assert!(parse_identity_arg("window:1:2:3").is_err());
        assert!(IdSalt::parse("0000000000000000").is_err());
        assert!(IdSalt::parse("12").is_err());
        let s = IdSalt::fresh();
        assert_eq!(IdSalt::parse(&s.to_arg()), Ok(s));
    }
}
