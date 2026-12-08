//! Classifier contract tests on synthetic snapshots (no Windows API): launcher ≠ game ≠ helper, evidence instead of names, false-positive
//! guards, Minecraft rules, block/ignore precedence, partial identity, helper/group attribution.

use game_discovery::classify::{Candidate, Classifier, Evidence, Kind, Note};
use game_discovery::installed::{InstalledGame, InstalledIndex};
use game_discovery::model::{ProcessInfo, Rect, Snapshot, WindowInfo};
use game_discovery::rules::{Matcher, Policy, Rule, RuleSet};

const MON: Rect = Rect {
    left: 0,
    top: 0,
    right: 2560,
    bottom: 1440,
};
const WINDOWED: Rect = Rect {
    left: 200,
    top: 100,
    right: 1400,
    bottom: 800,
};

struct W {
    procs: Vec<ProcessInfo>,
    wins: Vec<WindowInfo>,
    fg: Option<u64>,
    n: u64,
}

impl W {
    fn new() -> Self {
        Self {
            procs: vec![
                ProcessInfo::new(4, 1, 0, "system", None),
                ProcessInfo::new(900, 5, 4, "explorer.exe", Some("c:\\windows\\explorer.exe")),
            ],
            wins: vec![],
            fg: None,
            n: 1,
        }
    }
    fn proc(&mut self, pid: u32, parent: u32, exe: &str, path: &str) -> u32 {
        self.n += 1;
        self.procs.push(ProcessInfo::new(
            pid,
            1000 + self.n,
            parent,
            exe,
            Some(path),
        ));
        pid
    }
    fn win(&mut self, pid: u32, class: &str, title: &str, rect: Rect) -> u64 {
        let h = 5000 + self.wins.len() as u64;
        self.wins
            .push(WindowInfo::simple(h, pid, class, title, rect, MON));
        h
    }
    fn classify(&self, rules: &RuleSet, installed: &InstalledIndex) -> Vec<Candidate> {
        let snap = Snapshot {
            processes: self.procs.clone(),
            windows: self.wins.clone(),
            foreground: self.fg,
            taken_ms: 0,
            complete: true,
            ..Snapshot::default()
        };
        Classifier::new(rules, installed).classify(&snap).candidates
    }
    fn plain(&self) -> Vec<Candidate> {
        self.classify(&RuleSet::new(), &InstalledIndex::default())
    }
}

fn find(c: &[Candidate], pid: u32) -> Option<&Candidate> {
    c.iter().find(|x| x.identity.pid == pid)
}

#[test]
fn store_library_game_with_window_is_a_game_and_its_launcher_and_helpers_are_not() {
    let mut w = W::new();
    let steam = w.proc(
        100,
        900,
        "steam.exe",
        "c:\\program files (x86)\\steam\\steam.exe",
    );
    w.win(steam, "SDL_app", "Steam", WINDOWED);
    let web = w.proc(
        101,
        steam,
        "steamwebhelper.exe",
        "c:\\program files (x86)\\steam\\bin\\cef\\steamwebhelper.exe",
    );
    w.win(web, "CefBrowserWindow", "Steam", WINDOWED);
    let game = w.proc(
        200,
        steam,
        "foo.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe",
    );
    w.win(game, "UnityWndClass", "Foo", WINDOWED);
    let crash = w.proc(
        201,
        game,
        "unitycrashhandler64.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\unitycrashhandler64.exe",
    );
    let anticheat = w.proc(
        202,
        game,
        "easyanticheat.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\easyanticheat.exe",
    );
    w.proc(
        203,
        anticheat,
        "worker.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\worker.exe",
    );
    let c = w.plain();
    let g = find(&c, game).expect("game is a candidate");
    assert_eq!(g.kind, Kind::Game);
    assert!(g.auto_eligible);
    assert!(g.evidence.contains(&Evidence::Library("steam library")));
    assert_eq!(
        g.helper_total, 3,
        "crash handler, anti-cheat and its worker are helpers of the game: {:?}",
        g.helpers
    );
    assert!(g.helpers.contains(&crash) && g.helpers.contains(&203));
    assert_eq!(
        find(&c, steam).map(|x| x.kind),
        Some(Kind::Launcher),
        "the store client is reported as a launcher, never as a game"
    );
    assert!(!find(&c, steam).is_some_and(|x| x.auto_eligible));
    assert!(
        find(&c, web).is_none() && find(&c, crash).is_none(),
        "helpers are not candidates on their own"
    );
}

#[test]
fn unknown_fullscreen_program_is_only_possible_and_never_automatic() {
    let mut w = W::new();
    let p = w.proc(300, 900, "slideshow.exe", "c:\\tools\\slideshow.exe");
    w.win(p, "Present", "Quarterly review", MON);
    let c = w.plain();
    let x = find(&c, 300).expect("reported as a possibility");
    assert_eq!(x.kind, Kind::Possible);
    assert!(
        !x.auto_eligible,
        "no evidence of a game: never selected automatically"
    );
    assert!(x.manual_eligible, "but the user may pick it by hand");
    assert!(x.evidence.contains(&Evidence::FullscreenWindow));
    assert!(x.notes.contains(&Note::ManualOnly));
}

#[test]
fn false_positive_guards_browser_player_overlay_system_and_plain_windows() {
    let mut w = W::new();
    for (pid, exe, path) in [
        (
            310,
            "chrome.exe",
            "c:\\program files\\google\\chrome\\application\\chrome.exe",
        ),
        (311, "vlc.exe", "c:\\program files\\videolan\\vlc\\vlc.exe"),
        (
            312,
            "discord.exe",
            "c:\\users\\u\\appdata\\local\\discord\\app\\discord.exe",
        ),
        (
            313,
            "applicationframehost.exe",
            "c:\\windows\\system32\\applicationframehost.exe",
        ),
        (314, "mystery.exe", "c:\\windows\\system32\\mystery.exe"),
    ] {
        w.proc(pid, 900, exe, path);
        w.win(pid, "Any", "any", MON); // all fullscreen: still not candidates
    }
    let notepadlike = w.proc(315, 900, "texteditor.exe", "c:\\tools\\texteditor.exe");
    w.win(notepadlike, "Edit", "notes", WINDOWED); // windowed, no evidence
    let c = w.plain();
    assert!(
        c.is_empty(),
        "no false positives expected, got: {:?}",
        c.iter().map(|x| (&x.exe_name, x.kind)).collect::<Vec<_>>()
    );
}

#[test]
fn capturable_window_rules_cloaked_tool_owned_tiny_minimized() {
    let mut w = W::new();
    let p = w.proc(
        400,
        900,
        "foo.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe",
    );
    let h = w.win(p, "Unity", "Foo", WINDOWED);
    // only a cloaked window → no capturable window → not eligible, and said so
    w.wins.iter_mut().find(|x| x.hwnd == h).expect("w").cloaked = true;
    // only a cloaked window (other virtual desktop): still a running game that can be HELD, but never a source to start with
    let c = w.plain();
    let g = find(&c, 400).expect("cloaked game is still listed");
    assert!(g.kind == Kind::Game && !g.auto_eligible && !g.manual_eligible && g.holdable);
    // tiny splash
    w.wins.clear();
    w.win(p, "Unity", "Foo", Rect::new(0, 0, 200, 100));
    assert!(w.plain().is_empty());
    // tool window / owned popup
    w.wins.clear();
    let h = w.win(p, "Unity", "Foo", WINDOWED);
    w.wins
        .iter_mut()
        .find(|x| x.hwnd == h)
        .expect("w")
        .tool_window = true;
    assert!(w.plain().is_empty());
    w.wins
        .iter_mut()
        .find(|x| x.hwnd == h)
        .expect("w")
        .tool_window = false;
    w.wins
        .iter_mut()
        .find(|x| x.hwnd == h)
        .expect("w")
        .has_owner = true;
    assert!(w.plain().is_empty());
    // minimized but real: Windows reports a tiny off-screen rectangle (about 160x28 at -32000,-32000); the game is still a full candidate
    let m = w.wins.iter_mut().find(|x| x.hwnd == h).expect("w");
    m.has_owner = false;
    m.minimized = true;
    m.rect = Rect::new(-32000, -32000, -31840, -31972);
    let c = w.plain();
    assert_eq!(c.len(), 1);
    assert!(c[0].notes.contains(&Note::Minimized) && c[0].auto_eligible);
}

#[test]
fn user_rule_without_a_window_is_known_but_not_a_video_source() {
    let mut w = W::new();
    w.proc(500, 900, "indie.exe", "e:\\portable\\indie\\indie.exe");
    let mut rules = RuleSet::new();
    rules
        .add(Rule {
            label: "Indie".into(),
            policy: Policy::Auto,
            matcher: Matcher {
                exe_path: Some("E:/Portable/Indie/indie.exe".into()),
                ..Matcher::default()
            },
        })
        .expect("rule");
    let c = w.classify(&rules, &InstalledIndex::default());
    let x = find(&c, 500).expect("declared by the user");
    assert_eq!(x.kind, Kind::Game);
    assert_eq!(x.display_name(), "Indie");
    assert!(!x.auto_eligible && !x.manual_eligible);
    assert!(x.notes.contains(&Note::NoCapturableWindow));
    // once it opens a window it is eligible
    w.win(500, "Wnd", "Indie", WINDOWED);
    let c = w.classify(&rules, &InstalledIndex::default());
    assert!(find(&c, 500).is_some_and(|x| x.auto_eligible));
}

#[test]
fn minecraft_needs_real_evidence_and_other_java_programs_are_not_minecraft() {
    let mut w = W::new();
    let mc = w.proc(
        600,
        900,
        "javaw.exe",
        "c:\\users\\u\\.minecraft\\runtime\\java-runtime-delta\\bin\\javaw.exe",
    );
    w.win(mc, "GLFW30", "Minecraft 1.21.1", WINDOWED);
    let ide = w.proc(
        601,
        900,
        "javaw.exe",
        "c:\\program files\\jetbrains\\idea\\jbr\\bin\\javaw.exe",
    );
    w.win(ide, "SunAwtFrame", "Project - IntelliJ IDEA", WINDOWED);
    let swing = w.proc(602, 900, "javaw.exe", "c:\\tools\\app\\jre\\bin\\javaw.exe");
    w.win(swing, "SunAwtFrame", "Minecraft Server GUI", WINDOWED); // a title alone is not evidence
    let modded = w.proc(603, 900, "javaw.exe", "d:\\mods\\pack\\jre\\bin\\javaw.exe");
    w.win(modded, "GLFW30", "My Custom Modpack", WINDOWED);
    let bedrock = w.proc(
        604,
        900,
        "minecraft.windows.exe",
        "c:\\program files\\windowsapps\\microsoft.minecraftuwp_1.0\\minecraft.windows.exe",
    );
    w.win(bedrock, "Bedrock", "Minecraft", WINDOWED);
    let fake_bedrock = w.proc(
        605,
        900,
        "minecraft.windows.exe",
        "c:\\users\\u\\downloads\\minecraft.windows.exe",
    );
    w.win(fake_bedrock, "Bedrock", "Minecraft", WINDOWED);
    let c = w.plain();
    assert_eq!(
        find(&c, mc).map(|x| (x.kind, x.auto_eligible)),
        Some((Kind::Game, true))
    );
    assert!(find(&c, mc).is_some_and(|x| x.evidence.contains(&Evidence::MinecraftJava)));
    assert!(
        find(&c, ide).is_none(),
        "IntelliJ is Java but not Minecraft"
    );
    assert!(find(&c, swing).is_none(), "title alone is not enough");
    let m = find(&c, modded).expect("possible");
    assert_eq!((m.kind, m.auto_eligible), (Kind::Possible, false));
    assert!(m.notes.contains(&Note::JavaGameWindowUnconfirmed));
    assert_eq!(find(&c, bedrock).map(|x| x.kind), Some(Kind::Game));
    assert!(
        find(&c, fake_bedrock).is_none(),
        "the executable name alone is not evidence"
    );
}

#[test]
fn user_rule_can_recognise_a_custom_minecraft_pack_and_two_instances_are_two_candidates() {
    let mut w = W::new();
    for (pid, title) in [(700u32, "My Custom Modpack"), (701, "Another Pack")] {
        let p = w.proc(pid, 900, "javaw.exe", "d:\\mods\\pack\\jre\\bin\\javaw.exe");
        w.win(p, "GLFW30", title, WINDOWED);
    }
    let mut rules = RuleSet::new();
    rules
        .add(Rule {
            label: "Modded Minecraft".into(),
            policy: Policy::Auto,
            matcher: Matcher {
                exe_name: Some("javaw.exe".into()),
                window_class: Some("GLFW30".into()),
                dir: Some("D:\\mods".into()),
                ..Matcher::default()
            },
        })
        .expect("rule");
    let c = w.classify(&rules, &InstalledIndex::default());
    assert_eq!(
        c.iter()
            .filter(|x| x.kind == Kind::Game && x.auto_eligible)
            .count(),
        2,
        "several simultaneous instances stay separate candidates"
    );
    assert_ne!(
        c[0].group, c[1].group,
        "unrelated instances are not merged into one group"
    );
}

#[test]
fn block_rule_is_absolute_even_against_installed_evidence_and_user_include() {
    let mut w = W::new();
    let g = w.proc(
        800,
        900,
        "foo.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe",
    );
    w.win(g, "Unity", "Foo", WINDOWED);
    let installed = InstalledIndex::new(vec![InstalledGame {
        store: "steam",
        id: "1".into(),
        name: "Foo".into(),
        install_dir: "d:\\steamlibrary\\steamapps\\common\\foo".into(),
        exe_path: None,
    }]);
    let mut rules = RuleSet::new();
    rules
        .add(Rule {
            label: "include".into(),
            policy: Policy::Auto,
            matcher: Matcher {
                exe_path: Some("d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe".into()),
                ..Matcher::default()
            },
        })
        .expect("a");
    rules
        .add(Rule {
            label: "no foo".into(),
            policy: Policy::Block,
            matcher: Matcher {
                exe_name: Some("foo.exe".into()),
                ..Matcher::default()
            },
        })
        .expect("b");
    let c = w.classify(&rules, &installed);
    let x = find(&c, 800).expect("listed so the UI can explain it");
    assert_eq!(x.policy, Policy::Block);
    assert!(!x.auto_eligible && !x.manual_eligible);
    assert!(
        x.notes
            .iter()
            .any(|n| matches!(n, Note::Blocked { label } if label == "no foo"))
    );
    // Ignore: still manually choosable
    let mut r2 = RuleSet::new();
    r2.add(Rule {
        label: "ignore".into(),
        policy: Policy::Ignore,
        matcher: Matcher {
            exe_name: Some("foo.exe".into()),
            ..Matcher::default()
        },
    })
    .expect("c");
    let c = w.classify(&r2, &installed);
    let x = find(&c, 800).expect("still a game");
    assert_eq!(
        (x.kind, x.auto_eligible, x.manual_eligible),
        (Kind::Game, false, true)
    );
}

#[test]
fn installed_game_evidence_works_outside_store_layouts_and_names_the_game() {
    let mut w = W::new();
    let g = w.proc(
        900 + 1,
        900,
        "launcher_bin.exe",
        "f:\\anywhere\\odd place\\bin\\game64.exe",
    );
    w.win(g, "Wnd", "x", WINDOWED);
    let installed = InstalledIndex::new(vec![InstalledGame {
        store: "epic games",
        id: "A".into(),
        name: "Odd Game".into(),
        install_dir: "f:\\anywhere\\odd place".into(),
        exe_path: Some("f:\\anywhere\\odd place\\bin\\game64.exe".into()),
    }]);
    let c = w.classify(&RuleSet::new(), &installed);
    let x = find(&c, 901).expect("candidate");
    assert_eq!(
        (x.kind, x.display_name().as_str()),
        (Kind::Game, "Odd Game")
    );
}

#[test]
fn partial_identity_and_unknown_path_are_reported_and_never_automatic() {
    let mut w = W::new();
    w.procs.push(ProcessInfo {
        identity: game_discovery::ProcessIdentity::new(1000, 0),
        parent_pid: 900,
        exe_name: "mystery.exe".into(),
        image_path: None,
    });
    w.win(1000, "Wnd", "x", MON);
    let mut rules = RuleSet::new();
    rules
        .add(Rule {
            label: "mystery".into(),
            policy: Policy::Auto,
            matcher: Matcher {
                exe_name: Some("mystery.exe".into()),
                ..Matcher::default()
            },
        })
        .expect("rule");
    let c = w.classify(&rules, &InstalledIndex::default());
    let x = find(&c, 1000).expect("declared by name");
    assert!(!x.auto_eligible, "creation time unknown → never automatic");
    assert!(x.notes.contains(&Note::IdentityPartial) && x.notes.contains(&Note::ImagePathUnknown));
}

#[test]
fn groups_merge_processes_of_one_install_but_not_unrelated_games() {
    let mut w = W::new();
    let root = w.proc(
        1100,
        900,
        "bigGame.exe",
        "d:\\steamlibrary\\steamapps\\common\\big\\biggame.exe",
    );
    w.win(root, "A", "Big", WINDOWED);
    let child = w.proc(
        1101,
        root,
        "biggame_render.exe",
        "d:\\steamlibrary\\steamapps\\common\\big\\biggame_render.exe",
    );
    w.win(child, "B", "Big (render)", WINDOWED);
    let other = w.proc(
        1200,
        900,
        "other.exe",
        "d:\\steamlibrary\\steamapps\\common\\other\\other.exe",
    );
    w.win(other, "C", "Other", WINDOWED);
    let c = w.plain();
    assert_eq!(
        find(&c, child).map(|x| x.group.pid),
        Some(root),
        "a child process of the same install belongs to its parent's group"
    );
    assert_eq!(find(&c, other).map(|x| x.group.pid), Some(other));
}

#[test]
fn parent_with_a_later_creation_time_is_not_trusted() {
    // PID reuse artefact: the "parent" PID now belongs to a process created AFTER the child
    let mut w = W::new();
    let child = w.proc(
        1300,
        1301,
        "foo.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe",
    );
    w.win(child, "U", "Foo", WINDOWED);
    let reused = w.proc(
        1301,
        900,
        "bar.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\bar.exe",
    );
    w.win(reused, "U", "Bar", WINDOWED);
    let c = w.plain();
    assert_eq!(
        find(&c, child).map(|x| x.group.pid),
        Some(child),
        "no merge through an implausible parent"
    );
}

#[test]
fn foreground_flag_and_main_window_choice() {
    let mut w = W::new();
    let p = w.proc(
        1400,
        900,
        "foo.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe",
    );
    let small = w.win(p, "U", "Foo launcher window", Rect::new(0, 0, 400, 300));
    let big = w.win(p, "U", "Foo", WINDOWED);
    let c = w.plain();
    assert_eq!(
        c[0].window.as_ref().map(|x| x.hwnd),
        Some(big),
        "the largest capturable window is the main one"
    );
    w.fg = Some(small);
    let c = w.plain();
    assert_eq!(
        c[0].window.as_ref().map(|x| (x.hwnd, x.foreground)),
        Some((small, true)),
        "the foreground window of the process wins"
    );
}

#[test]
fn output_is_deterministic_and_stats_are_consistent() {
    let mut w = W::new();
    for i in 0..30u32 {
        let p = w.proc(
            2000 + i,
            900,
            &format!("g{i}.exe"),
            &format!("d:\\steamlibrary\\steamapps\\common\\g{i}\\g{i}.exe"),
        );
        w.win(p, "U", "G", WINDOWED);
    }
    let snap = Snapshot {
        processes: w.procs.clone(),
        windows: w.wins.clone(),
        foreground: None,
        taken_ms: 0,
        complete: true,
        ..Snapshot::default()
    };
    let (r, i) = (RuleSet::new(), InstalledIndex::default());
    let a = Classifier::new(&r, &i).classify(&snap);
    let b = Classifier::new(&r, &i).classify(&snap);
    assert_eq!(a.candidates, b.candidates);
    assert_eq!(a.stats.processes, w.procs.len());
    assert_eq!(a.stats.by_kind.get("game"), Some(&30));
}

#[test]
fn a_directory_rule_does_not_promote_helpers_or_launchers_inside_it() {
    let mut w = W::new();
    let game = w.proc(600, 900, "foo.exe", "d:\\games\\foo\\foo.exe");
    w.win(game, "Unity", "Foo", WINDOWED);
    let crash = w.proc(
        601,
        game,
        "unitycrashhandler64.exe",
        "d:\\games\\foo\\unitycrashhandler64.exe",
    );
    w.win(crash, "Crash", "Crash", WINDOWED);
    let mut rules = RuleSet::new();
    rules
        .add(Rule {
            label: "Games".into(),
            policy: Policy::Auto,
            matcher: Matcher {
                dir: Some("D:\\Games".into()),
                ..Matcher::default()
            },
        })
        .expect("rule");
    let c = w.classify(&rules, &InstalledIndex::default());
    assert_eq!(find(&c, game).expect("game").kind, Kind::Game);
    assert!(
        find(&c, crash).is_none_or(|x| x.kind != Kind::Game && !x.auto_eligible),
        "a crash handler is a helper even inside a declared game directory"
    );
}

#[test]
fn engine_and_redistributable_subtrees_of_a_store_layout_are_not_games() {
    let mut w = W::new();
    let editor = w.proc(
        610,
        900,
        "unrealeditor.exe",
        "c:\\program files\\epic games\\ue_5.4\\engine\\binaries\\win64\\unrealeditor.exe",
    );
    w.win(editor, "UnrealWindow", "Editor", WINDOWED);
    let c = w.plain();
    assert!(find(&c, editor).is_none_or(|x| x.kind != Kind::Game));
}

#[test]
fn debug_output_never_contains_a_window_title() {
    let mut w = W::new();
    let p = w.proc(
        620,
        900,
        "foo.exe",
        "d:\\steamlibrary\\steamapps\\common\\foo\\foo.exe",
    );
    w.win(p, "Unity", "Secret Project Title", WINDOWED);
    let c = w.plain();
    let dump = format!("{c:?} {:?}", w.wins);
    assert!(!dump.contains("Secret Project Title"), "{dump}");
}

#[test]
fn a_rules_file_with_a_utf8_bom_is_still_read() {
    let mut rules = RuleSet::new();
    rules
        .add(Rule {
            label: "x".into(),
            policy: Policy::Block,
            matcher: Matcher {
                exe_name: Some("x.exe".into()),
                ..Matcher::default()
            },
        })
        .expect("rule");
    let text = format!("\u{feff}{}", rules.to_text());
    let back = RuleSet::from_text(&text).expect("a BOM must not make the file unreadable");
    assert_eq!(back.rules().len(), 1);
}
