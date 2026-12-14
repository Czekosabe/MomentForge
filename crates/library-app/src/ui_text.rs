//! Shown texts of the capture sources in the interface language (Task 037, LOC-1, ADR 0069 §6): the reason codes of `capture_win::reasons`, the
//! description of a monitor (mode, orientation, connection, position) and of a window (its ordinal among the windows of the same application).
//! Names of applications, titles of windows, names and GDI names of devices, handles and diagnostic details are passed as they are (never
//! translated).

#![forbid(unsafe_code)]

use capture_win::monitor_list::MonitorEntry;
use capture_win::reasons;
use capture_win::window_list::WindowEntry;
use localization::Msg;

/// The message key of every reason code (each needs a translation; the tests check the table against `reasons::ALL`).
pub const REASON_KEYS: &[(&str, &str)] = &[
    (
        reasons::PROCESS_IDENTITY_UNKNOWN,
        "avail.process-identity-unknown",
    ),
    (reasons::CAPTURE_PROTECTED, "avail.capture-protected"),
    (reasons::MINIMISED, "avail.minimised"),
    (reasons::CLOAKED, "avail.cloaked"),
    (reasons::NO_TOPOLOGY_DATA, "avail.no-topology-data"),
    (reasons::NO_PHYSICAL_MONITOR, "avail.no-physical-monitor"),
    (reasons::DISCONNECTED, "avail.disconnected"),
    (reasons::NO_DISPLAY_MODE, "avail.no-display-mode"),
    (reasons::CLONE_MODE, "avail.clone-mode"),
    (
        reasons::AMBIGUOUS_DEVICE_NAME,
        "avail.ambiguous-device-name",
    ),
    (reasons::AMBIGUOUS_IDENTITY, "avail.ambiguous-identity"),
    (reasons::TOPOLOGY_UNREADABLE, "avail.topology-unreadable"),
    (reasons::LIST_TRUNCATED, "avail.list-truncated"),
    (reasons::TOPOLOGY_CHANGING, "avail.topology-changing"),
    (reasons::TOO_MANY_PATHS, "avail.too-many-paths"),
    (reasons::TOPOLOGY_READ_FAILED, "avail.topology-read-failed"),
];

/// The codes whose message shows a detail (`{detail}`).
const WITH_DETAIL: &[&str] = &[
    reasons::TOPOLOGY_UNREADABLE,
    reasons::LIST_TRUNCATED,
    reasons::TOO_MANY_PATHS,
    reasons::TOPOLOGY_READ_FAILED,
];

/// The message of a reason (`code` or `code: detail`). A nested known code in the detail is translated too; an unknown code is shown as it is
/// (a diagnostic identifier, inside a translated sentence).
pub fn reason(r: &str) -> Msg {
    let (code, detail) = reasons::split(r);
    let Some((_, key)) = REASON_KEYS.iter().find(|(c, _)| *c == code) else {
        return Msg::new("avail.unknown").text("code", r);
    };
    let m = Msg::new(key);
    if !WITH_DETAIL.contains(&code) {
        return m;
    }
    match detail {
        Some(d) if REASON_KEYS.iter().any(|(c, _)| *c == reasons::split(d).0) => {
            m.sub("detail", reason(d))
        }
        Some(d) => m.text("detail", d),
        None => m.text("detail", "?"),
    }
}

/// The connection of a monitor: a product name as it is, a code translated.
pub fn connection(c: &str) -> Msg {
    match c {
        reasons::CONNECTION_INTERNAL => Msg::new("mon.connection.internal"),
        reasons::CONNECTION_INDIRECT => Msg::new("mon.connection.indirect"),
        reasons::CONNECTION_OTHER => Msg::new("mon.connection.other"),
        reasons::CONNECTION_UNKNOWN => Msg::new("mon.connection.unknown"),
        name => Msg::new("common.verbatim").text("text", name),
    }
}

/// The name of a monitor (a translated stand-in when the system gives none).
pub fn monitor_name(e: &MonitorEntry) -> Msg {
    if e.name.trim().is_empty() {
        Msg::new("mon.unnamed")
    } else {
        Msg::new("common.verbatim").text("text", e.name.clone())
    }
}

/// Resolution, refresh rate, orientation and DPI.
pub fn monitor_mode(e: &MonitorEntry) -> Msg {
    let orient = match e.rotation {
        0 => Msg::new("mon.landscape"),
        d => Msg::new("mon.rotated").num("deg", i64::from(d)),
    };
    let m = match e.dpi {
        Some(d) => Msg::new("mon.mode-dpi").num("dpi", i64::from(d)),
        None => Msg::new("mon.mode"),
    };
    let m = m.num("w", i64::from(e.width)).num("h", i64::from(e.height));
    // the refresh rate in hundredths of a hertz; its decimal separator follows the language the message is RENDERED in
    let m = if e.refresh_mhz == 0 {
        m.text("hz", "?")
    } else {
        m.fixed2("hz", i64::from(e.refresh_mhz.saturating_add(5) / 10))
    };
    m.sub("orientation", orient)
}

/// What tells this monitor apart from another with the same name (screen only, never logged).
pub fn monitor_distinguisher(e: &MonitorEntry) -> Msg {
    Msg::new("mon.distinguisher")
        .text("device", e.identity.device.clone())
        .sub("connection", connection(e.connection))
        .num("x", i64::from(e.x))
        .num("y", i64::from(e.y))
}

/// What tells this window apart from others with the same title: its ordinal among the windows of the application, size, position, handle.
pub fn window_distinguisher(e: &WindowEntry) -> Msg {
    Msg::new("rec.window.distinguisher")
        .num("nth", i64::try_from(e.nth_of_app.0).unwrap_or(i64::MAX))
        .num("total", i64::try_from(e.nth_of_app.1).unwrap_or(i64::MAX))
        .text("rest", e.distinguisher())
}

#[cfg(test)]
mod tests {
    use super::*;
    use localization::Lang;

    #[test]
    fn every_reason_code_and_connection_code_has_a_message_in_every_language() {
        for c in reasons::ALL {
            assert!(
                REASON_KEYS.iter().any(|(k, _)| k == c),
                "no key for the reason code {c}"
            );
        }
        let tr = localization::translations();
        for (_, key) in REASON_KEYS {
            for l in Lang::all() {
                assert!(tr.has_own(l, key), "{key} is not translated to {}", l.tag());
            }
        }
        for c in reasons::CONNECTION_CODES {
            let m = connection(c);
            assert_ne!(m.key, "common.verbatim", "{c} is a code, not a name");
        }
    }

    #[test]
    fn reasons_render_with_details_nested_codes_and_unknown_codes() {
        let r = reason(&reasons::with_detail(
            reasons::TOPOLOGY_UNREADABLE,
            reasons::with_detail(reasons::TOPOLOGY_READ_FAILED, 31),
        ));
        let pl = r.render_in(Lang::PL);
        let en = r.render_in(Lang::EN);
        assert!(
            pl.contains("31") && en.contains("31") && pl != en,
            "{pl} / {en}"
        );
        assert!(
            !pl.contains("topology-read-failed") && !en.contains("topology-read-failed"),
            "the nested code is translated"
        );
        let u = reason("some-new-code: 7");
        assert!(u.render_in(Lang::EN).contains("some-new-code: 7"));
        // the separator is chosen when the message is rendered, not when it is built
        let mode = Msg::new("mon.mode")
            .num("w", 1920)
            .num("h", 1080)
            .fixed2("hz", 5994)
            .sub("orientation", Msg::new("mon.landscape"));
        assert!(
            mode.render_in(Lang::PL).contains("59,94"),
            "{}",
            mode.render_in(Lang::PL)
        );
        assert!(
            mode.render_in(Lang::EN).contains("59.94"),
            "{}",
            mode.render_in(Lang::EN)
        );
    }
}
