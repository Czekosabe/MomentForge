//! Built-in knowledge: closed, reviewed tables (no network, no heuristics learned at run time). Everything here can be overridden by a user rule
//! except the absolute block list, which only users write.
//!
//! The tables are deliberately conservative: an unknown program is **never** a game by name alone. Names are lower-case file names.

use crate::paths;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// A game launcher / store client. Never a game source on its own.
    Launcher,
    /// Crash handlers, anti-cheat services, web helpers, redistributables, VR runtime parts: processes *of* a game, not the game.
    Helper,
    Browser,
    Media,
    /// Overlays and capture tools (including other recorders).
    Overlay,
    /// Windows shell and system components.
    System,
}

/// Launchers and store clients (verified names; REQ-GDI-04 list). A *name* match is enough to keep them out of the game list.
const LAUNCHERS: &[&str] = &[
    "steam.exe",
    "epicgameslauncher.exe",
    "galaxyclient.exe",
    "eadesktop.exe",
    "origin.exe",
    "upc.exe",
    "ubisoftconnect.exe",
    "ubisoftgamelauncher.exe",
    "battle.net.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "riotclientuxrender.exe",
    "amazon games.exe",
    "minecraftlauncher.exe",
    "prismlauncher.exe",
    "modrinth app.exe",
    "curseforge.exe",
    "playnite.desktopapp.exe",
    "playnite.fullscreenapp.exe",
    "xboxpcapp.exe",
    "gamingservicesui.exe",
    "hoyoplay.exe",
    "launcher.exe", // generic: Rockstar and others; a game install dir rule or an Include rule overrides it
];

const HELPERS: &[&str] = &[
    "steamwebhelper.exe",
    "steamservice.exe",
    "steamerrorreporter.exe",
    "gameoverlayui.exe",
    "epicwebhelper.exe",
    "crashreportclient.exe",
    "unitycrashhandler32.exe",
    "unitycrashhandler64.exe",
    "crashpad_handler.exe",
    "crashhandler.exe",
    "bugsplatrc.exe",
    "easyanticheat.exe",
    "easyanticheat_eos.exe",
    "easyanticheat_launcher.exe",
    "beservice.exe",
    "beservice_x64.exe",
    "bedaisy.exe",
    "vgc.exe",
    "vgtray.exe",
    "dxsetup.exe",
    "dxwebsetup.exe",
    "vc_redist.x64.exe",
    "vc_redist.x86.exe",
    "vrserver.exe",
    "vrmonitor.exe",
    "vrcompositor.exe",
    "vrdashboard.exe",
    "vrwebhelper.exe",
    "cefsharp.browsersubprocess.exe",
    "conhost.exe",
    "crashsender.exe",
];

const BROWSERS: &[&str] = &[
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "opera_gx.exe",
    "vivaldi.exe",
    "iexplore.exe",
    "arc.exe",
];

const MEDIA: &[&str] = &[
    "vlc.exe",
    "mpv.exe",
    "potplayermini64.exe",
    "potplayermini.exe",
    "wmplayer.exe",
    "mpc-hc64.exe",
    "mpc-be64.exe",
    "spotify.exe",
    "microsoft.media.player.exe",
    "video.ui.exe",
];

const OVERLAYS: &[&str] = &[
    "obs64.exe",
    "obs32.exe",
    "streamlabs desktop.exe",
    "nvidia overlay.exe",
    "nvcontainer.exe",
    "nvsphelper64.exe",
    "gamebar.exe",
    "gamebarftserver.exe",
    "gamebarpresencewriter.exe",
    "discord.exe",
    "medal.exe",
    "radeonsoftware.exe",
    "amdrsserv.exe",
    "steelseriesgg.exe",
    "steelseriesggclient.exe",
    "steelseriesengine.exe",
    "msiafterburner.exe",
    "rtss.exe",
    "rtsshooksloader64.exe",
];

const SYSTEM: &[&str] = &[
    "explorer.exe",
    "dwm.exe",
    "applicationframehost.exe",
    "shellexperiencehost.exe",
    "startmenuexperiencehost.exe",
    "searchhost.exe",
    "searchapp.exe",
    "textinputhost.exe",
    "lockapp.exe",
    "systemsettings.exe",
    "taskmgr.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "openconsole.exe",
    "mmc.exe",
    "regedit.exe",
    "notepad.exe",
    "mspaint.exe",
    "winword.exe",
    "excel.exe",
    "powerpnt.exe",
    "outlook.exe",
    "code.exe",
    "devenv.exe",
    "idea64.exe",
];

/// Directory fragments below which an executable is part of Windows or an application install, not a game: normalised, with boundaries.
const SYSTEM_DIRS: &[&str] = &[
    "\\windows\\system32\\",
    "\\windows\\syswow64\\",
    "\\windows\\systemapps\\",
    "\\windows\\explorer.exe\\",
];

/// Library layouts of the stores: a program below one of these is "installed through a store", which is evidence (not proof) of a game.
/// Each entry: (component sequence, store label).
pub const LIBRARY_LAYOUTS: &[(&str, &str)] = &[
    ("\\steamapps\\common\\", "steam library"),
    ("\\epic games\\", "epic games library"),
    ("\\gog galaxy\\games\\", "gog galaxy library"),
    ("\\gog games\\", "gog library"),
    ("\\xboxgames\\", "xbox library"),
    ("\\riot games\\", "riot library"),
    ("\\ubisoft game launcher\\games\\", "ubisoft library"),
    ("\\ea games\\", "ea library"),
    ("\\battle.net\\games\\", "battle.net library"),
    ("\\amazon games\\library\\", "amazon library"),
    ("\\rockstar games\\", "rockstar library"),
];

pub fn tool_kind(exe_name: &str, image_path: Option<&str>) -> Option<(ToolKind, &'static str)> {
    let n = exe_name;
    if HELPERS.contains(&n) {
        return Some((
            ToolKind::Helper,
            "known helper / crash handler / anti-cheat service",
        ));
    }
    if n.starts_with("unins") && n.ends_with(".exe")
        || n.starts_with("setup") && n.ends_with(".exe")
        || n.contains("redist")
        || n.contains("crashhandler")
    {
        return Some((
            ToolKind::Helper,
            "installer / uninstaller / redistributable / crash handler",
        ));
    }
    if LAUNCHERS.contains(&n) {
        return Some((ToolKind::Launcher, "known game launcher or store client"));
    }
    if BROWSERS.contains(&n) {
        return Some((ToolKind::Browser, "web browser"));
    }
    if MEDIA.contains(&n) {
        return Some((ToolKind::Media, "media player"));
    }
    if OVERLAYS.contains(&n) {
        return Some((ToolKind::Overlay, "overlay / capture / chat tool"));
    }
    if SYSTEM.contains(&n) {
        return Some((ToolKind::System, "Windows shell or common desktop tool"));
    }
    if let Some(p) = image_path
        && SYSTEM_DIRS
            .iter()
            .any(|d| paths::contains_component_seq(p, d))
    {
        return Some((ToolKind::System, "located in a Windows system folder"));
    }
    None
}

/// Sub-trees inside store layouts that hold tools, engines and redistributables, not games (an editor under `...\epic games\ue_5.x\engine\binaries\`).
const NON_GAME_SUBTREES: &[&str] = &[
    "\\engine\\binaries\\",
    "\\launcher\\",
    "\\_commonredist\\",
    "\\redist\\",
    "\\directx\\",
    "\\prerequisites\\",
];

/// The store whose library layout contains `image_path`, if any (tool/engine/redistributable sub-trees excluded).
pub fn library_layout(image_path: &str) -> Option<&'static str> {
    if NON_GAME_SUBTREES
        .iter()
        .any(|s| paths::contains_component_seq(image_path, s))
    {
        return None;
    }
    LIBRARY_LAYOUTS
        .iter()
        .find(|(seq, _)| paths::contains_component_seq(image_path, seq))
        .map(|(_, l)| *l)
}

/// What kind of Minecraft evidence do these facts give? Never "any Java program" (REQ-GDI-08).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Minecraft {
    /// Java Edition: a Java runtime **and** a window whose class is the LWJGL/GLFW class **and** whose title starts with "Minecraft".
    Java,
    /// Bedrock Edition: `minecraft.windows.exe` located in the Microsoft Store / Xbox app install layout.
    Bedrock,
    /// A Java program with a game-style window class but another title: possibly a mod/modpack with a custom title → not decided here.
    JavaGameWindowOnly,
}

pub fn minecraft(
    exe_name: &str,
    image_path: Option<&str>,
    windows: &[(&str, &str)],
) -> Option<Minecraft> {
    let java = matches!(exe_name, "javaw.exe" | "java.exe");
    if java {
        let mut class_only = false;
        for (class, title) in windows {
            let game_class =
                class.eq_ignore_ascii_case("GLFW30") || class.eq_ignore_ascii_case("LWJGL");
            if game_class && title.to_lowercase().starts_with("minecraft") {
                return Some(Minecraft::Java);
            }
            class_only |= game_class;
        }
        return class_only.then_some(Minecraft::JavaGameWindowOnly);
    }
    if exe_name == "minecraft.windows.exe"
        && let Some(p) = image_path
        && (paths::contains_component_seq(p, "\\windowsapps\\")
            || paths::contains_component_seq(p, "\\xboxgames\\"))
    {
        return Some(Minecraft::Bedrock);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_lower_case_and_unique() {
        for t in [LAUNCHERS, HELPERS, BROWSERS, MEDIA, OVERLAYS, SYSTEM] {
            for n in t {
                assert_eq!(*n, n.to_lowercase(), "{n}");
            }
        }
        let mut all: Vec<&&str> = [LAUNCHERS, HELPERS, BROWSERS, MEDIA, OVERLAYS, SYSTEM]
            .iter()
            .flat_map(|t| t.iter())
            .collect();
        let n = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), n, "a name appears in two tables");
    }

    #[test]
    fn launcher_vs_helper_vs_unknown() {
        assert_eq!(
            tool_kind("steam.exe", None).map(|x| x.0),
            Some(ToolKind::Launcher)
        );
        assert_eq!(
            tool_kind("steamwebhelper.exe", None).map(|x| x.0),
            Some(ToolKind::Helper)
        );
        assert_eq!(
            tool_kind("unins000.exe", None).map(|x| x.0),
            Some(ToolKind::Helper)
        );
        assert_eq!(
            tool_kind("chrome.exe", None).map(|x| x.0),
            Some(ToolKind::Browser)
        );
        assert_eq!(
            tool_kind("foo.exe", Some("c:\\windows\\system32\\foo.exe")).map(|x| x.0),
            Some(ToolKind::System)
        );
        assert_eq!(tool_kind("mygame.exe", Some("d:\\games\\mygame.exe")), None);
    }

    #[test]
    fn minecraft_needs_both_class_and_title() {
        assert_eq!(
            minecraft("javaw.exe", None, &[("GLFW30", "Minecraft 1.21.1")]),
            Some(Minecraft::Java)
        );
        assert_eq!(
            minecraft("javaw.exe", None, &[("LWJGL", "Minecraft* 1.8.9")]),
            Some(Minecraft::Java)
        );
        assert_eq!(
            minecraft(
                "javaw.exe",
                None,
                &[("SunAwtFrame", "Minecraft modding notes")]
            ),
            None,
            "title alone is not evidence"
        );
        assert_eq!(
            minecraft("javaw.exe", None, &[("GLFW30", "My Cool Pack")]),
            Some(Minecraft::JavaGameWindowOnly)
        );
        assert_eq!(
            minecraft("javaw.exe", None, &[("SunAwtFrame", "IntelliJ IDEA")]),
            None,
            "any other Java app is not Minecraft"
        );
        assert_eq!(
            minecraft("notjava.exe", None, &[("GLFW30", "Minecraft")]),
            None
        );
        assert_eq!(
            minecraft(
                "minecraft.windows.exe",
                Some("c:\\program files\\windowsapps\\x\\minecraft.windows.exe"),
                &[]
            ),
            Some(Minecraft::Bedrock)
        );
        assert_eq!(
            minecraft(
                "minecraft.windows.exe",
                Some("c:\\temp\\minecraft.windows.exe"),
                &[]
            ),
            None
        );
    }

    #[test]
    fn library_layouts() {
        assert_eq!(
            library_layout("d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe"),
            Some("steam library")
        );
        assert_eq!(
            library_layout("c:\\program files\\epic games\\foo\\foo.exe"),
            Some("epic games library")
        );
        assert_eq!(library_layout("c:\\tools\\foo.exe"), None);
    }
}
