#requires -Version 7.0
<#
.SYNOPSIS
  MAINTAINED VERSION (Task 037 continuation, L-262 / L-273, D-263) of scripts/measure-task035-hotkeys.ps1, which stays unchanged as the frozen historical
  script of hky-g1 / hky-g2 / loc-g1. Differences, and nothing else:
    (1) controls are found ONLY by their stable ids `mf.*` (scripts/ui-id-lib.ps1): mf.nav.hotkeys, mf.hk.master, mf.hk.edit.toggle-recording,
        mf.hk.enabled.toggle-recording, mf.hk.restore, mf.rec.refresh, mf.rec.start, mf.rec.stop, mf.rec.status, mf.rec.selected,
        mf.rec.window-item.<n>; texts the product shows only as text (the refusal of NOSEL, the damaged-file notice of DAMAGED) are interpreted through
        the translation resources of the language the window really uses (its `language` event);
    (2) -UiLanguages: optional injected Windows-language reading for mf-library (`--ui-languages`); empty = the real automatic choice;
    (3) the test window is started WITHOUT a new console (-NoNewWindow; L-273);
    (4) HKY-35-F-PRIVACY knows the event `language` of LOC-1 (ADR 0069) ONLY with its exact schema: fields t_ms, event, origin (start|user), setting
        (auto|pl|en), lang (pl|en), basis (matched|unsupported|invalid|empty|failed), system (an ASCII language tag [A-Za-z0-9-]{1,85}, or
        unprintable|none), file (missing|loaded|damaged|unsupported|unreadable); any other field or value, and any other unknown event kind, is a FAIL.
  Version 2 (Task 037 stabilization continuation, coordinator section 2; first official use in the generation after loc-g2):
    (5) HKY-35-F-DAMAGED finds the damaged-settings notice ONLY by its id `mf.hk.load.damaged` (added to the product, L-262) and still requires that its
        text matches the resource pattern of the key `hk.load.damaged` in the window's language (stricter than version 1: id AND content);
    (6) L-264 (3): HKY-35-F-DISABLE has its own end-of-thread condition - the registrar thread of the switched-off registration no longer exists
        (`dis_thread_gone`), as MASTER-OFF already had (`off_thread_gone`); the "0 hotkey commands" sub-checks stay (low value: the test tool refuses
        a thread that is not in the target, so nothing is posted - recorded, not counted as evidence on their own).
  All other criteria, thresholds and ids are unchanged.

  Measurements of Task 035 (Phase 06-I, configurable global hotkeys, ADR 0067). Two parts:
    reg  REAL RegisterHotKey/UnregisterHotKey between OWN processes: `mf-library --hotkey-probe` (the production registrar and configuration model in a
         process without a window; it accepts ONLY combinations with F13-F24, keys that keyboards practically never send).
    app  the REAL mf-library window driven through UI Automation patterns of its own accessibility tree (Invoke/SelectionItem/Toggle/WindowPattern only,
         never a mouse or keyboard event): hotkeys from a persisted settings file, the picker (test scope `own:` with our own mf-capwin window), the
         hotkey action triggered through the HANDLING path (generation hky-g2 onwards: the TEST TOOL `mf-hotkey-post`, next to mf-library.exe in the frozen
         directory, posts WM_HOTKEY to the registrar thread of the library under test after verifying that the target is an own mf-library; hky-g1 used the
         former mode `mf-library --hotkey-post`, removed for L-260: this proves the handling of the message and everything after it, NOT a physical key
         press), recording, stop, decoded file.
    tool (hky-g2 onwards, L-260) the product executable no longer carries the posting mode, and the test tool refuses every target that is not an own
         mf-library thread.
  Nothing else is touched: no SendInput, no keyboard hook, no focus change of any other window, no setting of Windows, no default combination of the
  owner is registered (test combinations Ctrl+Alt+Shift+F21..F24 only; the default Ctrl+Shift+F9 appears only in a settings file while the master switch
  is OFF). Only our own test window is captured. Run it from a FROZEN binary directory (scripts/freeze-measurement.ps1, generation hky-gN).

.DESCRIPTION
  Criteria - registered here BEFORE the first official run (development runs are not official). They are not relaxed after an official result is seen. A
  criterion that cannot be evaluated is BLOCKED, a registered scenario that did not run is NOT RUN - never PASS. No run is repeated to reach a PASS.

  Part reg (probes A, B, C; binding X = Ctrl+Alt+Shift+F23, Y = ...+F22, Z = ...+F21):
    HKY-35-R-REG       A registers X: `registered` with an id.
    HKY-35-R-HANDLING  A: WM_HOTKEY posted to its own registrar thread with the current id and keys -> exactly one TRIGGER toggle-recording X
                       (handling path only).
    HKY-35-R-CONFLICT  B asks for X while A holds it: `failed code=1409` (the system refuses; nothing replaced).
    HKY-35-R-DISABLE   A switches the action off: `STOPPED released=true`; B then registers X: `registered`.
    HKY-35-R-MASTER    A on again: registered; B refused (1409); A master switch off: `STOPPED released=true`; B then registers X.
    HKY-35-R-REBIND    A X -> Y: registered with an id different from X's; a WM_HOTKEY of the OLD id and keys -> NO-TRIGGER; of the new -> TRIGGER Y;
                       B then registers X (the old combination is really free).
    HKY-35-R-CHANGE-FAIL  B holds Z; A Y -> Z: `change-failed code=1409 kept=Y`; a WM_HOTKEY of Y's id -> TRIGGER Y; B asking for Y is refused with 1409
                       (the old combination is REALLY still registered by A, not only remembered - added after the code mutation `order`, before the first
                       official run).
    HKY-35-R-EXIT      A holds Y and ends WITHOUT releasing (exit-hard, exit code 3); B then registers Y: `registered` (the end of the process frees it).
    HKY-35-R-QUIT      B quits normally: `STOPPED released=true`; C then registers Y.
    HKY-35-R-GUARD     the probe refuses Win+F22 (settings validation) and the default Ctrl+Shift+F9 (only F13-F24) - nothing registered.
    HKY-35-R-LEFT      no probe process runs after the part.
  Part app (one mf-capwin window A; library 1: settings file master=on, toggle-recording = Ctrl+Alt+Shift+F24 (= W), enabled):
    HKY-35-F-STARTUP   the event log shows W `registered` (id, thread) from the persisted settings; probe B asking for W is refused (1409).
    HKY-35-F-STALE     with W registered: WM_HOTKEY to the live registrar thread with a wrong id (id+7) and with the right id but other keys
                       (Ctrl+Alt+Shift+F23) - both POSTED; no hotkey command and no hotkey-trigger (stale events are rejected by the registrar).
    HKY-35-F-EDIT      panel opened (toolbar button), "Zmień kombinację: ..." invoked: a `hotkey-edit start` event; the library window has the keyboard focus
                       at that moment (recorded; without it editing ends at once by design and the case is BLOCKED); a WM_HOTKEY of W during editing
                       -> `hotkey-dropped` (why editing), no hotkey command, the registration is NOT stopped (no hotkey-service stopped event); closing the
                       panel with the toolbar button -> `hotkey-edit cancel`; the binding in the settings file is still W.
    HKY-35-F-NOSEL     before any window is chosen (and after editing was cancelled): a posted hotkey gives command toggle/hotkey `refused`; the status shows "Odmowa" with "Skrót klawiszowy"
                       and "wybierz okno"; the picker window is open; no worker started; no recording folder.
    HKY-35-F-REC       library window MINIMISED (WindowPattern of our own window); hotkey -> exactly one `started` (hotkey) and one worker; a burst of 5 more
                       posts right after it -> no further start, each `ignored-burst` (the 500 ms rule itself; revised after the review: `ignored-transition`
                       would hide a missing burst rule); "recording" shown only after the worker's CAPTURING; after RecSeconds a
                       hotkey -> `stop-requested`; ended UserRequest, worker exit 0; the window was minimised at the start and at the stop.
    HKY-35-F-FILE1     file 1: every frame a picture of A; frames between 30*D - 90 and 30*D + 30, where D = seconds from the worker's CAPTURING line to the
                       stop request of that session in the event log (the 90 frames = 3 s allow the start of the encoder pipeline; a dev run saw one start gap
                       of 2.6 s - reported, not limited, a pre-existing pipeline behaviour); after the second run of consecutive picture numbers every further
                       gap <= 2 pictures; the analysis' longest missing run <= 2; h264 1280x720; different pictures >= half; backwards 0;
                       metadata probe Complete. (Revised after development runs dev2/dev3, BEFORE the first official run: the fixed window 30*(RecSeconds-2)
                       did not fit the recording length of the UI case, which depends on the script's own steps.)
    HKY-35-F-MASTER-OFF   master switch off through the panel (UIA Toggle): `hotkey-service stopped released=true`; probe B then registers W; the registrar
                       thread no longer exists in the library process; a WM_HOTKEY to the old thread cannot be delivered and starts nothing (no hotkey
                       command, no worker). hky-g1: POST-FAILED code=1444 (no queue: the thread really ended). hky-g2 onwards: the test tool refuses it
                       with `REFUSED thread-not-in-target` (the thread id is no longer a thread of the library process; the tool never posts to a thread
                       it cannot verify, so the system's 1444 is not reached - revised for L-260 BEFORE the first hky-g2 run).
    HKY-35-F-UI        with hotkeys off, "Rozpocznij nagrywanie" / "Zatrzymaj nagrywanie" (button commands) record file 2: started, UserRequest, exit 0; file 2
                       as FILE1 with D of the second session (REQ-HKY-06).
    HKY-35-F-MASTER-DURING-REC  during that recording the master switch goes on (W registered) and off (released): no `ended` and no ui-state change
                       between them (the recording is not interrupted).
    HKY-35-F-DISABLE   master on: W registered; B refused (1409); the action's own switch off: released; B then registers W; a WM_HOTKEY to the thread
                       of that registration cannot be delivered (hky-g1: code 1444; hky-g2 onwards: `REFUSED thread-not-in-target`, as MASTER-OFF) and
                       starts nothing.
    HKY-35-F-RESTORE   master off, then "Przywróć domyślne przypisania": the settings file holds Ctrl+Shift+F9, enabled on, master OFF; no registration
                       after the restore; Ctrl+Shift+F9 never registered in any run.
    HKY-35-F-IDLE      with W registered and the library idle for 5 s: CPU time of the library <= 0.5 s; the registrar thread exists while registered.
    HKY-35-F-EXIT      library 2 (fresh settings W, master on): W registered at start; closed by WM_CLOSE with exit 0; its event log ends with
                       `hotkey-service stopped released=true` written at the program end (an orderly release, not only the process end); probe B then
                       registers W.
    HKY-35-F-DAMAGED   library 3 with a damaged settings file (master=on, W, plus an unknown key): no registration and no registrar start within 4 s; the
                       panel shows "uszkodzony"; the master switch is shown OFF; the file is unchanged after closing (exit 0). (The defaults it falls back to
                       contain Ctrl+Shift+F9, so the master switch is NOT toggled.)
    HKY-35-F-MISSING   library 4 without a settings file (first run): no registration and no registrar start within 4 s; the master switch is shown OFF;
                       no settings file is created by merely opening the panel; exit 0.
    HKY-35-F-PRIVACY   no window title ("capwin" or a nonce) in any text file of the runs; every event kind in the log is from the known list (no key or text
                       events exist).
    (STALE, EDIT, DAMAGED, MISSING, the 1444 conditions, ignored-burst and the release at the program end were added after the independent review
    of 2026-12-12, BEFORE the first official run.)
    HKY-35-F-CLEAN     library 1 closed by WM_CLOSE with exit code 0; 1.5 s after each library closed no recorder pipeline process and no probe runs.
  Part tool (hky-g2 onwards; registered for L-260 BEFORE the first hky-g2 run; the tool is `mf-hotkey-post <pid> <thread> <id> <lparam>`; F22 test key):
    HKY-35-T-PRODUCT   the product executable mf-library.exe of the generation does not contain the text `--hotkey-post` (the former posting mode is gone;
                       the executable is scanned, never started with that argument).
    HKY-35-T-ACCEPT    probe A (an own mf-library started by this script) registers Ctrl+Alt+Shift+F22; the tool posts to A's registrar thread: `POSTED`, exit 0
                       (positive control; the effect of a post is shown by the app part).
    HKY-35-T-FOREIGN   target = this script's own pwsh process and one of its threads (not mf-library): `REFUSED image`, exit 3.
    HKY-35-T-THREAD    target = probe A's process id with a thread of another process (this script's pwsh): `REFUSED thread-not-in-target`, exit 3.
    HKY-35-T-OTHER-DIR an mf-library.exe COPIED into the run folder and started by this script as a probe (same parent, other directory):
                       `REFUSED image`, exit 3 (BLOCKED when the copy does not start).
    HKY-35-T-NOT-SIBLING  the frozen mf-library.exe started as a probe through cmd.exe (a grandchild of this script, not a sibling of the tool):
                       `REFUSED not-sibling`, exit 3 (BLOCKED when it does not start).
    HKY-35-T-LEFT      no probe of the part and no cmd.exe started by it runs after the part.
  Not measured (reported in `not_measured`, REQ-HKY-08): a PHYSICAL key press (needs SendInput or a person), the press while another application or a
  full-screen game has the focus, the operating system's suppression of auto-repeat (MOD_NOREPEAT) on a real held key, AltGr on a real Polish keyboard.

  -SelfTest -SelfTestFrom <result.json>: no measurement; re-evaluates the stored facts and copies in which ONE fact was changed; every mutated copy must FAIL
  on the criterion it targets. Exit 0 when the originals PASS and every mutation is caught.
#>
[CmdletBinding()]
param(
    [string]$BinDir = '',
    [string]$Generation = 'dev',
    [string]$Out = '',
    [ValidateSet('all', 'reg', 'app', 'tool')][string]$Part = 'all',
    [int]$RecSeconds = 6,
    [string]$UiLanguages = '',
    [switch]$SelfTest,
    [string]$SelfTestFrom = '',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
$verdicts = New-Object System.Collections.Generic.List[object]
function Add-MfVerdict([string]$Id, [string]$Status, [string]$Detail) { $verdicts.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }) }
function Add-MfCheck([string]$Id, [bool]$Ok, [string]$Detail) { Add-MfVerdict $Id $(if ($Ok) { 'PASS' } else { 'FAIL' }) $Detail }
function Get-MfProp($o, [string]$Name) { if ($o -and $o.PSObject.Properties[$Name]) { $o.$Name } else { $null } }
$bases = @{ A = 0x10000000 }
$knownEvents = @('window', 'ui-state', 'list', 'select', 'selection-dropped', 'refresh', 'start-requested', 'stale-selection', 'worker-started', 'worker', 'stop-requested',
    'worker-exited', 'ended', 'command', 'hotkey-panel', 'hotkey-service', 'hotkey-registration', 'hotkey-trigger', 'hotkey-dropped', 'hotkey-edit', 'hotkey-config')
. (Join-Path $PSScriptRoot 'ui-id-lib.ps1')   # stable-id lookups and the translation resources (also used by the evaluator: NOSEL)
# the event `language` of LOC-1 (ADR 0069): accepted ONLY with exactly these fields and values (no title, path, typed character or device identifier)
$langEventFields = @('basis', 'event', 'file', 'lang', 'origin', 'setting', 'system', 't_ms')
function Test-MfLanguageEvent($e) {
    if (-not $e) { return $false }
    $names = (@($e.PSObject.Properties.Name | Sort-Object)) -join ','
    if ($names -cne ($langEventFields -join ',')) { return $false }
    ($e.t_ms -is [int] -or $e.t_ms -is [long] -or $e.t_ms -is [double]) -and "$($e.event)" -ceq 'language' -and "$($e.origin)" -cin @('start', 'user') -and
    "$($e.setting)" -cin @('auto', 'pl', 'en') -and "$($e.lang)" -cin @('pl', 'en') -and "$($e.basis)" -cin @('matched', 'unsupported', 'invalid', 'empty', 'failed') -and
    "$($e.file)" -cin @('missing', 'loaded', 'damaged', 'unsupported', 'unreadable') -and ("$($e.system)" -cmatch '\A[A-Za-z]{2,8}(?:-[A-Za-z0-9]{1,8}){0,8}\z' -or "$($e.system)" -cin @('unprintable', 'none'))
}

# ------------------------------------------------------------------ evaluators (pure functions of the stored facts)
function Test-MfReg($r) {
    if (-not $r) { foreach ($i in 'REG', 'HANDLING', 'CONFLICT', 'DISABLE', 'MASTER', 'REBIND', 'CHANGE-FAIL', 'EXIT', 'QUIT', 'GUARD', 'LEFT') { Add-MfVerdict "HKY-35-R-$i" 'NOT RUN' 'part reg did not run' }; return }
    if ($r.error) { Add-MfVerdict 'HKY-35-R-RUN' 'FAIL' "the part stopped: $($r.error)" }
    $reg = { param($s) $s -and $s.state -eq 'registered' -and $s.id -gt 0 }
    $refused = { param($s) $s -and $s.state -eq 'failed' -and $s.code -eq 1409 }
    $released = { param($s) $s -and $s.stopped -eq $true -and $s.released -eq $true }
    Add-MfCheck 'HKY-35-R-REG' (& $reg $r.a_reg) "A X: $($r.a_reg | ConvertTo-Json -Compress)"
    Add-MfCheck 'HKY-35-R-HANDLING' (@($r.a_post_current1.triggers).Count -eq 1 -and $r.a_post_current1.triggers[0] -eq 'toggle-recording Ctrl+Alt+Shift+F23') "triggers [$(@($r.a_post_current1.triggers) -join '; ')] (handling path, not a physical key press)"
    Add-MfCheck 'HKY-35-R-CONFLICT' (& $refused $r.b_conflict) "B X while A holds it: $($r.b_conflict | ConvertTo-Json -Compress)"
    Add-MfCheck 'HKY-35-R-DISABLE' ((& $released $r.a_disable) -and (& $reg $r.b_after_disable)) "A off: $($r.a_disable | ConvertTo-Json -Compress); B then: $($r.b_after_disable | ConvertTo-Json -Compress)"
    Add-MfCheck 'HKY-35-R-MASTER' ((& $reg $r.a_master_on) -and (& $refused $r.b_conflict2) -and (& $released $r.a_master_off) -and (& $reg $r.b_after_master)) "A on $($r.a_master_on.state); B $($r.b_conflict2.state)/$($r.b_conflict2.code); A master off released=$($r.a_master_off.released); B then $($r.b_after_master.state)"
    $rebindOk = (& $reg $r.a_rebind_before) -and (& $reg $r.a_rebind) -and $r.a_rebind.id -ne $r.a_rebind_before.id -and @($r.a_post_old.triggers).Count -eq 0 -and
        @($r.a_post_new.triggers).Count -eq 1 -and $r.a_post_new.triggers[0] -eq 'toggle-recording Ctrl+Alt+Shift+F22' -and (& $reg $r.b_old_free)
    Add-MfCheck 'HKY-35-R-REBIND' $rebindOk "ids $($r.a_rebind_before.id) -> $($r.a_rebind.id); old event triggers [$(@($r.a_post_old.triggers) -join ';')]; new [$(@($r.a_post_new.triggers) -join ';')]; B X after: $($r.b_old_free.state)"
    $cf = $r.a_change_fail
    Add-MfCheck 'HKY-35-R-CHANGE-FAIL' ((& $reg $r.b_hold_z) -and $cf -and $cf.state -eq 'change-failed' -and $cf.code -eq 1409 -and $cf.kept -eq 'Ctrl+Alt+Shift+F22' -and @($r.a_post_kept.triggers).Count -eq 1 -and $r.a_post_kept.triggers[0] -eq 'toggle-recording Ctrl+Alt+Shift+F22' -and $r.b_kept_conflict -and $r.b_kept_conflict.code -eq 1409) "B Z $($r.b_hold_z.state); A Y->Z $($cf | ConvertTo-Json -Compress); kept triggers [$(@($r.a_post_kept.triggers) -join ';')]; B asking for Y: $($r.b_kept_conflict.state)/$($r.b_kept_conflict.code)"
    Add-MfCheck 'HKY-35-R-EXIT' ($r.a_exit_code -eq 3 -and (& $reg $r.b_after_exit)) "A exit code $($r.a_exit_code) (exit-hard, nothing released by A); B Y then: $($r.b_after_exit.state)"
    Add-MfCheck 'HKY-35-R-QUIT' ((& $released $r.b_quit) -and (& $reg $r.c_after_quit)) "B quit released=$($r.b_quit.released); C Y then: $($r.c_after_quit.state)"
    Add-MfCheck 'HKY-35-R-GUARD' ($r.c_win -like 'ERR*' -and $r.c_default -like 'ERR*only F13-F24*' -and -not $r.c_default_registered) "Win+F22: '$($r.c_win)'; Ctrl+Shift+F9: '$($r.c_default)'; registered: $($r.c_default_registered)"
    Add-MfCheck 'HKY-35-R-LEFT' ($r.left_probes -eq 0) "probe processes left: $($r.left_probes)"
}
function Get-MfEv($fa, [string]$Kind) { @(@($fa.events) | Where-Object { $_.event -eq $Kind }) }
# seconds from the k-th CAPTURING line to the k-th stop request (event log of library 1)
function Get-MfSessionSeconds($fa, [int]$K) {
    $caps = @(@($fa.events) | Where-Object { $_.event -eq 'worker' -and "$($_.line)".StartsWith('CAPTURING') })
    $stops = @(@($fa.events) | Where-Object { $_.event -eq 'stop-requested' })
    if ($caps.Count -le $K -or $stops.Count -le $K) { return $null }
    ([double]$stops[$K].t_ms - [double]$caps[$K].t_ms) / 1000.0
}
function Test-MfFile([string]$Id, $run, $Seconds) {
    if ($null -eq $Seconds -or $Seconds -le 0) { Add-MfVerdict $Id 'BLOCKED' 'the session length (CAPTURING -> stop request) is not in the event log'; return }
    $MinFrames = [int][math]::Floor(30 * $Seconds - 90); $MaxFrames = [int][math]::Ceiling(30 * $Seconds + 30)
    $an = Get-MfProp $run 'analysis'
    if (-not $run -or -not $run.file_exists -or -not $an -or $an.error) { Add-MfVerdict $Id 'FAIL' "no decodable file ($($run.file))"; return }
    $frames = 0; $ofA = 0; $other = 0
    foreach ($x in @($run.runs)) {
        $n = [int]$x[1]; $frames += $n
        if ($null -ne $x[0] -and [int64]$x[0] -ge $bases.A -and [int64]$x[0] + $n - 1 -lt $bases.A + 0x100000) { $ofA += $n } else { $other += $n }
    }
    $mp = $an.media_core_probe
    $r0 = @($run.runs)
    $startGap = if ($r0.Count -ge 2 -and $null -ne $r0[0][0] -and $null -ne $r0[1][0]) { [int64]$r0[1][0] - ([int64]$r0[0][0] + [int64]$r0[0][1]) } else { 0 }
    # skipped picture numbers between consecutive runs after the second run started (the start gap is reported, not limited)
    $laterGap = 0
    for ($i = 2; $i -lt $r0.Count; $i++) {
        if ($null -eq $r0[$i][0] -or $null -eq $r0[$i - 1][0]) { $laterGap = [math]::Max($laterGap, 999); continue }
        $laterGap = [math]::Max($laterGap, [int64]$r0[$i][0] - ([int64]$r0[$i - 1][0] + [int64]$r0[$i - 1][1]))
    }
    $ok = $frames -gt 0 -and $frames -eq [int]$an.frames -and $ofA -eq $frames -and $frames -ge $MinFrames -and $frames -le $MaxFrames -and $an.codec -eq 'h264' -and
        $an.width -eq 1280 -and $an.height -eq 720 -and $an.distinct_ids -ge [math]::Max(1, [math]::Floor($frames / 2)) -and $an.backwards -eq 0 -and
        $laterGap -le 2 -and $null -ne $an.file_longest_missing_run -and [int]$an.file_longest_missing_run -le 2 -and $mp.ok -and $mp.state -eq 'Complete'
    Add-MfCheck $Id $ok "frames $frames (session $([math]::Round($Seconds, 2)) s -> expected $MinFrames..$MaxFrames, analysis $($an.frames)), of A $ofA, other $other, start gap $startGap pictures, largest later gap $laterGap pictures, longest missing file run $($an.file_longest_missing_run), $($an.codec) $($an.width)x$($an.height), different $($an.distinct_ids), backwards $($an.backwards), probe $($mp.ok)/$($mp.state)"
}
function Test-MfUiOrder($fa) {
    # "recording" only after a CAPTURING line of the current worker session (and after STATE active once lost)
    $confirmed = $false; $bad = 0
    foreach ($e in @($fa.events)) {
        if ($e.event -eq 'worker-started') { $confirmed = $false }
        elseif ($e.event -eq 'worker') { $l = "$($e.line)"; if ($l.StartsWith('CAPTURING')) { $confirmed = $true } elseif ($l -eq 'STATE lost') { $confirmed = $false } elseif ($l -eq 'STATE active') { $confirmed = $true } }
        elseif ($e.event -eq 'ui-state' -and $e.state -eq 'recording' -and -not $confirmed) { $bad++ }
    }
    $bad
}
function Test-MfApp($fa, [int]$RecS) {
    $ids = 'STARTUP', 'STALE', 'EDIT', 'NOSEL', 'REC', 'FILE1', 'MASTER-OFF', 'UI', 'MASTER-DURING-REC', 'DISABLE', 'RESTORE', 'IDLE', 'EXIT', 'DAMAGED', 'MISSING', 'PRIVACY', 'CLEAN'
    if (-not $fa) { foreach ($i in $ids) { Add-MfVerdict "HKY-35-F-$i" 'NOT RUN' 'part app did not run' }; return }
    if ($fa.error) { Add-MfVerdict 'HKY-35-F-RUN' 'FAIL' "the part stopped: $($fa.error)" }
    $s = $fa.steps
    Add-MfCheck 'HKY-35-F-STARTUP' ($s.startup_registered -eq $true -and $s.startup_id -gt 0 -and $s.startup_thread -gt 0 -and $s.startup_binding -eq 'Ctrl+Alt+Shift+F24' -and $s.b_startup.state -eq 'failed' -and $s.b_startup.code -eq 1409) "registered $($s.startup_registered) $($s.startup_binding) id $($s.startup_id) thread $($s.startup_thread); B: $($s.b_startup | ConvertTo-Json -Compress)"
    Add-MfCheck 'HKY-35-F-STALE' ("$($s.stale_post_wrong_id)" -like 'POSTED*' -and "$($s.stale_post_wrong_keys)" -like 'POSTED*' -and $s.stale_commands -eq 0 -and $s.stale_triggers -eq 0) "wrong id: '$($s.stale_post_wrong_id)'; wrong keys: '$($s.stale_post_wrong_keys)'; hotkey commands $($s.stale_commands), triggers $($s.stale_triggers)"
    if ($s.edit_focused -ne $true -and $s.edit_started -eq $true) { Add-MfVerdict 'HKY-35-F-EDIT' 'BLOCKED' "the library window did not have the keyboard focus (editing ends at once by design); focus is not taken from other applications" }
    else { Add-MfCheck 'HKY-35-F-EDIT' ($s.edit_started -eq $true -and $s.edit_dropped -eq $true -and $s.edit_commands -eq 0 -and $s.edit_stopped -eq 0 -and $s.edit_cancelled -eq $true -and $s.edit_binding_after -eq 'Ctrl+Alt+Shift+F24') "started $($s.edit_started) (focused $($s.edit_focused)); dropped while editing $($s.edit_dropped); hotkey commands $($s.edit_commands); registrar stops $($s.edit_stopped); cancelled by closing the panel $($s.edit_cancelled); binding in the file $($s.edit_binding_after)" }
    $noselLike = "$($s.nosel_like)"   # stored at measurement time (resources of the window's language)
    Add-MfCheck 'HKY-35-F-NOSEL' ($s.nosel_outcome -eq 'refused' -and $noselLike.Length -gt 20 -and $s.nosel_status -like $noselLike -and $s.nosel_picker_open -eq $true -and $s.nosel_workers -eq 0 -and $s.nosel_rec_folders -eq 0) "outcome $($s.nosel_outcome); status '$($s.nosel_status)'; picker open $($s.nosel_picker_open); workers $($s.nosel_workers); folders $($s.nosel_rec_folders)"
    $burst = @($s.rec_burst_outcomes)
    $recOk = $s.rec_minimized_at_start -eq $true -and $s.rec_minimized_at_stop -eq $true -and $s.rec_start_outcome -eq 'started' -and $burst.Count -eq 5 -and
        @($burst | Where-Object { $_ -ne 'ignored-burst' }).Count -eq 0 -and $s.rec_workers_session1 -eq 1 -and $s.rec_stop_outcome -eq 'stop-requested' -and
        $s.rec_end_reason -eq 'UserRequest' -and $s.rec_worker_exit -eq 0 -and $s.rec_ui_order_bad -eq 0 -and $s.rec_capturing -eq $true
    Add-MfCheck 'HKY-35-F-REC' $recOk "minimised at start/stop $($s.rec_minimized_at_start)/$($s.rec_minimized_at_stop); start $($s.rec_start_outcome); burst [$($burst -join ',')]; workers $($s.rec_workers_session1); stop $($s.rec_stop_outcome); end $($s.rec_end_reason) exit $($s.rec_worker_exit); CAPTURING $($s.rec_capturing); 'recording' before a picture: $($s.rec_ui_order_bad)"
    Test-MfFile 'HKY-35-F-FILE1' $fa.file1 (Get-MfSessionSeconds $fa 0)
    Add-MfCheck 'HKY-35-F-MASTER-OFF' ($s.off_released -eq $true -and $s.b_after_off.state -eq 'registered' -and $s.off_thread_gone -eq $true -and "$($s.off_post_result)" -like 'REFUSED thread-not-in-target*' -and $s.off_post_commands -eq 0 -and $s.off_post_workers -eq 0) "released $($s.off_released); B then $($s.b_after_off.state); registrar thread gone $($s.off_thread_gone); post to the old thread '$($s.off_post_result)'; hotkey commands after a post to the old thread $($s.off_post_commands), workers $($s.off_post_workers)"
    $uiOk = $s.ui_start_outcome -eq 'started' -and $s.ui_stop_outcome -eq 'stop-requested' -and $s.ui_end_reason -eq 'UserRequest' -and $s.ui_worker_exit -eq 0
    Add-MfCheck 'HKY-35-F-UI' $uiOk "button start $($s.ui_start_outcome), stop $($s.ui_stop_outcome), end $($s.ui_end_reason), exit $($s.ui_worker_exit)"
    Test-MfFile 'HKY-35-F-UI/file2' $fa.file2 (Get-MfSessionSeconds $fa 1)
    Add-MfCheck 'HKY-35-F-MASTER-DURING-REC' ($s.during_registered -eq $true -and $s.during_released -eq $true -and $s.during_ended_between -eq 0 -and $s.during_state_changes -eq 0) "registered $($s.during_registered), released $($s.during_released); ended between $($s.during_ended_between); ui-state changes between $($s.during_state_changes)"
    Add-MfCheck 'HKY-35-F-DISABLE' ($s.dis_registered -eq $true -and $s.b_dis_conflict.state -eq 'failed' -and $s.b_dis_conflict.code -eq 1409 -and $s.dis_released -eq $true -and $s.b_after_dis.state -eq 'registered' -and "$($s.dis_post_result)" -like 'REFUSED thread-not-in-target*' -and $s.dis_post_commands -eq 0 -and $s.dis_thread_gone -eq $true) "post '$($s.dis_post_result)'; registrar thread of the switched-off registration gone $($s.dis_thread_gone); registered $($s.dis_registered); B $($s.b_dis_conflict.state)/$($s.b_dis_conflict.code); released $($s.dis_released); B then $($s.b_after_dis.state); hotkey commands after a post $($s.dis_post_commands)"
    Add-MfCheck 'HKY-35-F-RESTORE' ($s.restore_binding -eq 'Ctrl+Shift+F9' -and $s.restore_enabled -eq 'on' -and $s.restore_master -eq 'off' -and $s.restore_registrations_after -eq 0 -and $s.default_ever_registered -eq 0) "file: binding $($s.restore_binding), enabled $($s.restore_enabled), master $($s.restore_master); registrations after the restore $($s.restore_registrations_after); Ctrl+Shift+F9 registered in any run: $($s.default_ever_registered)"
    Add-MfCheck 'HKY-35-F-IDLE' ($null -ne $s.idle_cpu_s -and [double]$s.idle_cpu_s -le 0.5 -and $s.idle_thread_present -eq $true) "CPU of the library in 5 s idle with W registered: $($s.idle_cpu_s) s; registrar thread present $($s.idle_thread_present); threads $($s.idle_threads_on) (on) / $($s.idle_threads_off) (off)"
    Add-MfCheck 'HKY-35-F-EXIT' ($s.exit_registered -eq $true -and $s.exit_lib_exit -eq 0 -and $s.exit_release_logged -eq $true -and $s.b_after_exit.state -eq 'registered') "library 2: registered $($s.exit_registered), exit $($s.exit_lib_exit), release logged at the program end $($s.exit_release_logged); B W after its end: $($s.b_after_exit.state)"
    Add-MfCheck 'HKY-35-F-DAMAGED' ($s.dmg_exit -eq 0 -and $s.dmg_registrations -eq 0 -and $s.dmg_service_starts -eq 0 -and $s.dmg_notice_id_found -eq $true -and $s.dmg_text_shown -eq $true -and $s.dmg_master_state -eq 'Off' -and $s.dmg_file_unchanged -eq $true) "registrations $($s.dmg_registrations), registrar starts $($s.dmg_service_starts); notice mf.hk.load.damaged found $($s.dmg_notice_id_found), its text matches hk.load.damaged $($s.dmg_text_shown); master shown $($s.dmg_master_state); file unchanged $($s.dmg_file_unchanged); exit $($s.dmg_exit)"
    Add-MfCheck 'HKY-35-F-MISSING' ($s.mis_exit -eq 0 -and $s.mis_registrations -eq 0 -and $s.mis_service_starts -eq 0 -and $s.mis_master_state -eq 'Off' -and $s.mis_file_created -eq $false) "registrations $($s.mis_registrations), registrar starts $($s.mis_service_starts); master shown $($s.mis_master_state); settings file created $($s.mis_file_created); exit $($s.mis_exit)"
    $allEv = @(@($fa.events) + @($fa.events2) + @($fa.events3) + @($fa.events4) | Where-Object { $_ })
    $unknown = @($allEv | Where-Object { $knownEvents -notcontains $_.event -and $_.event -ne 'language' } | ForEach-Object { $_.event } | Sort-Object -Unique)
    $langEv = @($allEv | Where-Object { $_.event -eq 'language' })
    $badLang = @($langEv | Where-Object { -not (Test-MfLanguageEvent $_) })
    Add-MfCheck 'HKY-35-F-PRIVACY' ($fa.titles_in_files -eq 0 -and $fa.files_scanned -gt 0 -and $unknown.Count -eq 0 -and @($fa.events).Count -gt 0 -and $langEv.Count -gt 0 -and $badLang.Count -eq 0) "text files $($fa.files_scanned), with a window title $($fa.titles_in_files); unknown event kinds [$($unknown -join ',')]; language events $($langEv.Count), outside their schema $($badLang.Count) [$((@($badLang | ForEach-Object { $_ | ConvertTo-Json -Compress })) -join ' ')]"
    Add-MfCheck 'HKY-35-F-CLEAN' ($fa.library_exit -eq 0 -and $fa.library_killed -ne $true -and $fa.left_pipeline -eq 0 -and $fa.left_probes -eq 0) "library 1 exit $($fa.library_exit) (killed $($fa.library_killed)); pipeline processes left $($fa.left_pipeline); probes left $($fa.left_probes)"
}
function Test-MfTool($t) {
    if (-not $t) { foreach ($i in 'PRODUCT', 'ACCEPT', 'FOREIGN', 'THREAD', 'OTHER-DIR', 'NOT-SIBLING', 'LEFT') { Add-MfVerdict "HKY-35-T-$i" 'NOT RUN' 'part tool did not run' }; return }
    if ($t.error) { Add-MfVerdict 'HKY-35-T-RUN' 'FAIL' "the part stopped: $($t.error)" }
    $refused = { param($c, [string]$Key) $c -and "$($c.out)" -like "REFUSED $Key *" -and $c.exit -eq 3 }
    $show = { param($c) if ($c) { "'$($c.out)' exit $($c.exit)" } else { 'not run' } }
    Add-MfCheck 'HKY-35-T-PRODUCT' ($t.product_scanned -eq $true -and $t.product_bytes -gt 1000000 -and $t.product_hits -eq 0) "mf-library.exe scanned $($t.product_scanned) ($($t.product_bytes) bytes); occurrences of the former posting argument: $($t.product_hits)"
    Add-MfCheck 'HKY-35-T-ACCEPT' ($t.a_reg.state -eq 'registered' -and $t.accept -and "$($t.accept.out)" -eq 'POSTED' -and $t.accept.exit -eq 0) "probe A $($t.a_reg.state); post $(& $show $t.accept)"
    Add-MfCheck 'HKY-35-T-FOREIGN' (& $refused $t.foreign 'image') "own pwsh: $(& $show $t.foreign)"
    Add-MfCheck 'HKY-35-T-THREAD' (& $refused $t.thread 'thread-not-in-target') "probe A with a pwsh thread: $(& $show $t.thread)"
    if (-not $t.copy_started) { Add-MfVerdict 'HKY-35-T-OTHER-DIR' 'BLOCKED' "the copied mf-library.exe did not start: $($t.copy_first)" }
    else { Add-MfCheck 'HKY-35-T-OTHER-DIR' (& $refused $t.other_dir 'image') "copy in the run folder: $(& $show $t.other_dir)" }
    if (-not $t.grand_started) { Add-MfVerdict 'HKY-35-T-NOT-SIBLING' 'BLOCKED' "the probe through cmd.exe did not start: $($t.grand_first)" }
    else { Add-MfCheck 'HKY-35-T-NOT-SIBLING' (& $refused $t.not_sibling 'not-sibling') "probe through cmd.exe: $(& $show $t.not_sibling)" }
    Add-MfCheck 'HKY-35-T-LEFT' ($t.left -eq 0) "processes of the part still running: $($t.left)"
}
function Invoke-MfEvaluate($doc) {
    if ($doc.part -in 'all', 'reg') { Test-MfReg $doc.reg }
    if ($doc.part -in 'all', 'tool') { Test-MfTool $doc.tool }
    if ($doc.part -in 'all', 'app') { Test-MfApp $doc.app ([int]$doc.parameters.rec_seconds) }
}

# ------------------------------------------------------------------ self-test of the evaluators
if ($SelfTest) {
    $orig = Get-Content -LiteralPath $SelfTestFrom -Raw | ConvertFrom-Json -Depth 40
    $cases = New-Object System.Collections.Generic.List[object]
    function Copy-MfDoc { $orig | ConvertTo-Json -Depth 40 | ConvertFrom-Json -Depth 40 }
    function Add-MfCase([string]$Name, [string]$ExpectId, $d) {
        $verdicts.Clear(); Invoke-MfEvaluate $d
        $bad = @($verdicts | Where-Object { $_.status -ne 'PASS' })
        if (-not $ExpectId) { $cases.Add([pscustomobject]@{ case = $Name; expected = 'PASS'; ok = ($bad.Count -eq 0); detail = (@($bad | ForEach-Object { $_.id }) -join ', ') }) }
        else { $hit = @($bad | Where-Object { $_.id -eq $ExpectId -and $_.status -eq 'FAIL' }).Count -gt 0; $cases.Add([pscustomobject]@{ case = $Name; expected = "FAIL $ExpectId"; ok = $hit; detail = (@($bad | ForEach-Object { $_.id }) -join ', ') }) }
    }
    Add-MfCase 'original' '' (Copy-MfDoc)
    $m = @(
        @('R-REG', { param($d) $d.reg.a_reg.state = 'failed' }, 'HKY-35-R-REG'),
        @('R-HANDLING none', { param($d) $d.reg.a_post_current1.triggers = @() }, 'HKY-35-R-HANDLING'),
        @('R-HANDLING twice', { param($d) $d.reg.a_post_current1.triggers = @('toggle-recording Ctrl+Alt+Shift+F23', 'toggle-recording Ctrl+Alt+Shift+F23') }, 'HKY-35-R-HANDLING'),
        @('R-CONFLICT replaced', { param($d) $d.reg.b_conflict.state = 'registered' }, 'HKY-35-R-CONFLICT'),
        @('R-CONFLICT other code', { param($d) $d.reg.b_conflict.code = 5 }, 'HKY-35-R-CONFLICT'),
        @('R-DISABLE not released', { param($d) $d.reg.a_disable.released = $false }, 'HKY-35-R-DISABLE'),
        @('R-DISABLE B refused', { param($d) $d.reg.b_after_disable.state = 'failed' }, 'HKY-35-R-DISABLE'),
        @('R-MASTER B after', { param($d) $d.reg.b_after_master.state = 'failed' }, 'HKY-35-R-MASTER'),
        @('R-MASTER no conflict', { param($d) $d.reg.b_conflict2.state = 'registered' }, 'HKY-35-R-MASTER'),
        @('R-REBIND same id', { param($d) $d.reg.a_rebind.id = $d.reg.a_rebind_before.id }, 'HKY-35-R-REBIND'),
        @('R-REBIND old triggers', { param($d) $d.reg.a_post_old.triggers = @('toggle-recording Ctrl+Alt+Shift+F23') }, 'HKY-35-R-REBIND'),
        @('R-REBIND old not free', { param($d) $d.reg.b_old_free.state = 'failed' }, 'HKY-35-R-REBIND'),
        @('R-CHANGE-FAIL silent', { param($d) $d.reg.a_change_fail.state = 'registered' }, 'HKY-35-R-CHANGE-FAIL'),
        @('R-CHANGE-FAIL old lost', { param($d) $d.reg.a_post_kept.triggers = @() }, 'HKY-35-R-CHANGE-FAIL'),
        @('R-CHANGE-FAIL old released', { param($d) $d.reg.b_kept_conflict.state = 'registered'; $d.reg.b_kept_conflict.code = $null }, 'HKY-35-R-CHANGE-FAIL'),
        @('R-EXIT not freed', { param($d) $d.reg.b_after_exit.state = 'failed' }, 'HKY-35-R-EXIT'),
        @('R-QUIT not released', { param($d) $d.reg.b_quit.released = $false }, 'HKY-35-R-QUIT'),
        @('R-GUARD default taken', { param($d) $d.reg.c_default = 'OK'; $d.reg.c_default_registered = $true }, 'HKY-35-R-GUARD'),
        @('R-LEFT', { param($d) $d.reg.left_probes = 1 }, 'HKY-35-R-LEFT'),
        @('F-STARTUP not registered', { param($d) $d.app.steps.startup_registered = $false }, 'HKY-35-F-STARTUP'),
        @('F-STARTUP no conflict', { param($d) $d.app.steps.b_startup.state = 'registered' }, 'HKY-35-F-STARTUP'),
        @('F-STALE accepted', { param($d) $d.app.steps.stale_commands = 1 }, 'HKY-35-F-STALE'),
        @('F-STALE not posted', { param($d) $d.app.steps.stale_post_wrong_id = 'POST-FAILED code=1444' }, 'HKY-35-F-STALE'),
        @('F-EDIT triggers', { param($d) $d.app.steps.edit_commands = 1; $d.app.steps.edit_dropped = $false }, 'HKY-35-F-EDIT'),
        @('F-EDIT suspends', { param($d) $d.app.steps.edit_stopped = 1 }, 'HKY-35-F-EDIT'),
        @('F-EDIT not cancelled', { param($d) $d.app.steps.edit_cancelled = $false }, 'HKY-35-F-EDIT'),
        @('F-NOSEL started', { param($d) $d.app.steps.nosel_outcome = 'started'; $d.app.steps.nosel_workers = 1 }, 'HKY-35-F-NOSEL'),
        @('F-NOSEL no reason', { param($d) $d.app.steps.nosel_status = 'Stan nagrywania: Gotowe' }, 'HKY-35-F-NOSEL'),
        @('F-REC burst by transition only', { param($d) $d.app.steps.rec_burst_outcomes = @('ignored-transition', 'ignored-transition', 'ignored-transition', 'ignored-transition', 'ignored-transition') }, 'HKY-35-F-REC'),
        @('F-REC two workers', { param($d) $d.app.steps.rec_workers_session1 = 2 }, 'HKY-35-F-REC'),
        @('F-REC burst toggled', { param($d) $d.app.steps.rec_burst_outcomes = @('stop-requested', 'ignored-burst', 'ignored-burst', 'ignored-burst', 'ignored-burst') }, 'HKY-35-F-REC'),
        @('F-REC not minimised', { param($d) $d.app.steps.rec_minimized_at_start = $false }, 'HKY-35-F-REC'),
        @('F-REC recording early', { param($d) $d.app.steps.rec_ui_order_bad = 1 }, 'HKY-35-F-REC'),
        @('F-FILE1 foreign frames', { param($d) $d.app.file1.runs = @(, @(0x20000000, [int]$d.app.file1.analysis.frames)) }, 'HKY-35-F-FILE1'),
        @('F-FILE1 missing', { param($d) $d.app.file1.file_exists = $false }, 'HKY-35-F-FILE1'),
        @('F-FILE1 too short', { param($d) $d.app.file1.analysis.frames = 20; $d.app.file1.runs = @(, @([int64]$d.app.file1.runs[0][0], 20)) }, 'HKY-35-F-FILE1'),
        @('F-FILE1 missing run', { param($d) $d.app.file1.analysis.file_longest_missing_run = 9 }, 'HKY-35-F-FILE1'),
        @('F-FILE1 later gap', { param($d) $r = [System.Collections.Generic.List[object]]::new(); foreach ($x in @($d.app.file1.runs)) { $r.Add($x) }; $l = $r[$r.Count - 1]; $r.Add(@(([int64]$l[0] + [int64]$l[1] + 9), 5)); $d.app.file1.runs = $r.ToArray(); $d.app.file1.analysis.frames = [int]$d.app.file1.analysis.frames + 5 }, 'HKY-35-F-FILE1'),
        @('F-FILE2 foreign', { param($d) $d.app.file2.runs = @(, @(0x20000000, [int]$d.app.file2.analysis.frames)) }, 'HKY-35-F-UI/file2'),
        @('F-MASTER-OFF not released', { param($d) $d.app.steps.off_released = $false }, 'HKY-35-F-MASTER-OFF'),
        @('F-MASTER-OFF still triggers', { param($d) $d.app.steps.off_post_commands = 1 }, 'HKY-35-F-MASTER-OFF'),
        @('F-MASTER-OFF post delivered', { param($d) $d.app.steps.off_post_result = 'POSTED' }, 'HKY-35-F-MASTER-OFF'),
        @('F-MASTER-OFF thread alive', { param($d) $d.app.steps.off_thread_gone = $false }, 'HKY-35-F-MASTER-OFF'),
        @('F-UI button blocked', { param($d) $d.app.steps.ui_start_outcome = 'refused' }, 'HKY-35-F-UI'),
        @('F-DURING interrupted', { param($d) $d.app.steps.during_ended_between = 1 }, 'HKY-35-F-MASTER-DURING-REC'),
        @('F-DISABLE still triggers', { param($d) $d.app.steps.dis_post_commands = 1 }, 'HKY-35-F-DISABLE'),
        @('F-DISABLE post delivered', { param($d) $d.app.steps.dis_post_result = 'POSTED' }, 'HKY-35-F-DISABLE'),
        @('F-DISABLE thread alive (v2, L-264)', { param($d) $d.app.steps.dis_thread_gone = $false }, 'HKY-35-F-DISABLE'),
        @('F-DAMAGED notice without its id (v2, L-262)', { param($d) $d.app.steps.dmg_notice_id_found = $false; $d.app.steps.dmg_text_shown = $false }, 'HKY-35-F-DAMAGED'),
        @('F-DAMAGED id found, other text (v2)', { param($d) $d.app.steps.dmg_text_shown = $false }, 'HKY-35-F-DAMAGED'),
        @('F-DAMAGED text matches, id missing (v2)', { param($d) $d.app.steps.dmg_notice_id_found = $false }, 'HKY-35-F-DAMAGED'),
        @('T-PRODUCT mode present', { param($d) $d.tool.product_hits = 1 }, 'HKY-35-T-PRODUCT'),
        @('T-PRODUCT not scanned', { param($d) $d.tool.product_scanned = $false }, 'HKY-35-T-PRODUCT'),
        @('T-ACCEPT refused', { param($d) $d.tool.accept.out = 'REFUSED image x'; $d.tool.accept.exit = 3 }, 'HKY-35-T-ACCEPT'),
        @('T-FOREIGN posted', { param($d) $d.tool.foreign.out = 'POSTED'; $d.tool.foreign.exit = 0 }, 'HKY-35-T-FOREIGN'),
        @('T-FOREIGN other reason', { param($d) $d.tool.foreign.out = 'REFUSED parent x' }, 'HKY-35-T-FOREIGN'),
        @('T-THREAD posted', { param($d) $d.tool.thread.out = 'POSTED'; $d.tool.thread.exit = 0 }, 'HKY-35-T-THREAD'),
        @('T-OTHER-DIR posted', { param($d) $d.tool.other_dir.out = 'POSTED'; $d.tool.other_dir.exit = 0 }, 'HKY-35-T-OTHER-DIR'),
        @('T-NOT-SIBLING posted', { param($d) $d.tool.not_sibling.out = 'POSTED'; $d.tool.not_sibling.exit = 0 }, 'HKY-35-T-NOT-SIBLING'),
        @('T-NOT-SIBLING exit 0', { param($d) $d.tool.not_sibling.exit = 0 }, 'HKY-35-T-NOT-SIBLING'),
        @('T-LEFT', { param($d) $d.tool.left = 1 }, 'HKY-35-T-LEFT'),
        @('F-DISABLE B after', { param($d) $d.app.steps.b_after_dis.state = 'failed' }, 'HKY-35-F-DISABLE'),
        @('F-RESTORE master on', { param($d) $d.app.steps.restore_master = 'on' }, 'HKY-35-F-RESTORE'),
        @('F-RESTORE default registered', { param($d) $d.app.steps.default_ever_registered = 1 }, 'HKY-35-F-RESTORE'),
        @('F-IDLE busy', { param($d) $d.app.steps.idle_cpu_s = 2.0 }, 'HKY-35-F-IDLE'),
        @('F-EXIT no orderly release', { param($d) $d.app.steps.exit_release_logged = $false }, 'HKY-35-F-EXIT'),
        @('F-DAMAGED registered', { param($d) $d.app.steps.dmg_registrations = 1 }, 'HKY-35-F-DAMAGED'),
        @('F-DAMAGED master on', { param($d) $d.app.steps.dmg_master_state = 'On' }, 'HKY-35-F-DAMAGED'),
        @('F-DAMAGED overwritten', { param($d) $d.app.steps.dmg_file_unchanged = $false }, 'HKY-35-F-DAMAGED'),
        @('F-MISSING registered', { param($d) $d.app.steps.mis_registrations = 1 }, 'HKY-35-F-MISSING'),
        @('F-MISSING master on', { param($d) $d.app.steps.mis_master_state = 'On' }, 'HKY-35-F-MISSING'),
        @('F-EXIT not freed', { param($d) $d.app.steps.b_after_exit.state = 'failed' }, 'HKY-35-F-EXIT'),
        @('F-PRIVACY title', { param($d) $d.app.titles_in_files = 1 }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY key event', { param($d) $d.app.events += [pscustomobject]@{ event = 'key-pressed' } }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with a window title field', { param($d) @($d.app.events | Where-Object event -eq 'language')[0] | Add-Member -NotePropertyName title -NotePropertyValue 'capwin' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with typed characters', { param($d) @($d.app.events | Where-Object event -eq 'language')[0] | Add-Member -NotePropertyName text -NotePropertyValue 'abc' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with a user path as system', { param($d) @($d.app.events | Where-Object event -eq 'language')[0].system = 'C:\Users\someone' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with a device identifier', { param($d) @($d.app.events | Where-Object event -eq 'language')[0] | Add-Member -NotePropertyName device -NotePropertyValue 'USB\VID_046D' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with an unknown setting value', { param($d) @($d.app.events | Where-Object event -eq 'language')[0].setting = 'de' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with an unknown origin', { param($d) @($d.app.events | Where-Object event -eq 'language')[0].origin = 'remote' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with an unknown file state', { param($d) @($d.app.events | Where-Object event -eq 'language')[0].file = 'C:\x\language.txt' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with a field missing', { param($d) @($d.app.events | Where-Object event -eq 'language')[0].PSObject.Properties.Remove('basis') }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with a text time', { param($d) @($d.app.events | Where-Object event -eq 'language')[0].t_ms = 'x' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY language event with a non-tag system value', { param($d) @($d.app.events | Where-Object event -eq 'language')[0].system = 'DESKTOP-USERNAME01' }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY another new event kind', { param($d) $d.app.events += [pscustomobject]@{ event = 'language-text'; text = 'x' } }, 'HKY-35-F-PRIVACY'),
        @('F-PRIVACY no language event at all', { param($d) foreach ($k in 'events', 'events2', 'events3', 'events4') { if ($d.app.PSObject.Properties[$k]) { $d.app.$k = @($d.app.$k | Where-Object event -ne 'language') } } }, 'HKY-35-F-PRIVACY'),
        @('F-CLEAN leftovers', { param($d) $d.app.left_pipeline = 1 }, 'HKY-35-F-CLEAN')
    )
    foreach ($x in $m) {
        $d = Copy-MfDoc
        if (($x[2] -like 'HKY-35-R-*' -and -not $d.reg) -or ($x[2] -like 'HKY-35-F-*' -and -not $d.app) -or ($x[2] -like 'HKY-35-T-*' -and -not $d.tool)) { continue }
        & $x[1] $d; Add-MfCase $x[0] $x[2] $d
    }
    $cases | Format-Table -AutoSize | Out-String -Width 220 | Write-Host
    $okAll = @($cases | Where-Object { -not $_.ok }).Count -eq 0
    if ($Out) { [pscustomobject]@{ from = $SelfTestFrom; cases = $cases; ok = $okAll } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8 }
    Write-Host "SELFTEST: $(@($cases | Where-Object { $_.ok }).Count)/$($cases.Count) as expected"
    exit $(if ($okAll) { 0 } else { 1 })
}

# ------------------------------------------------------------------ measurement
if (-not $BinDir -or -not $Out) { throw '-BinDir and -Out are required (or -SelfTest)' }
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
# (scripts/ui-id-lib.ps1 is dot-sourced at the top; no name lookup, no click fallback)
$bin = (Resolve-Path -LiteralPath $BinDir).Path
foreach ($n in 'mf-library.exe', 'mf-rec-worker.exe', 'mf-capwin.exe', 'mf-cap-run.exe', 'mf-hotkey-post.exe') { if (-not (Test-Path -LiteralPath (Join-Path $bin $n))) { throw "missing $n in $bin" } }
$libExe = Join-Path $bin 'mf-library.exe'
$postExe = Join-Path $bin 'mf-hotkey-post.exe'
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task035/out/$Generation-$Part-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$sep = [IO.Path]::DirectorySeparatorChar
$ourDirs = @($bin, $ff.DirectoryName) | ForEach-Object { $_.TrimEnd($sep) + $sep }
function Get-MfOurProcs([string]$Name = '') {
    @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $pp = try { $_.Path } catch { $null }; $pp -and ($Name -eq '' -or $_.ProcessName -eq $Name) -and @($ourDirs | Where-Object { $pp.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) }).Count -gt 0 })
}
$probes = New-Object System.Collections.Generic.List[object]
$transcript = New-Object System.Collections.Generic.List[string]

# --- probes: the production registrar in an own process (stdin/stdout line protocol, "END" after every command)
function Start-MfProbe([string]$Name) {
    $psi = [Diagnostics.ProcessStartInfo]::new($libExe, '--hotkey-probe')
    $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
    $p = [Diagnostics.Process]::Start($psi)
    $first = $p.StandardOutput.ReadLine()
    $transcript.Add("[$Name] < $first")
    $o = [pscustomobject]@{ name = $Name; proc = $p }
    $probes.Add($o)
    $o
}
function Send-MfProbe($pr, [string]$Cmd) {
    $transcript.Add("[$($pr.name)] > $Cmd")
    $pr.proc.StandardInput.WriteLine($Cmd); $pr.proc.StandardInput.Flush()
    $lines = @()
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 10) {
        $task = $pr.proc.StandardOutput.ReadLineAsync()
        if (-not $task.Wait(10000)) { break }
        $l = $task.Result
        if ($null -eq $l) { break }
        $transcript.Add("[$($pr.name)] < $l")
        if ($l -eq 'END' -or $l -eq 'EXIT-HARD') { if ($l -eq 'EXIT-HARD') { $lines += $l }; break }
        $lines += $l
    }
    $lines
}
# the state of the toggle-recording registration (or of a stop) from the answer lines
function ConvertFrom-MfProbe([string[]]$Lines) {
    $o = [ordered]@{ state = 'none'; id = 0; code = $null; kept = $null; stopped = $false; released = $null; triggers = @(); lines = $Lines }
    foreach ($l in $Lines) {
        if ($l -match '^REG toggle-recording (\S+) registered id=(\d+)') { $o.state = 'registered'; $o.id = [int]$Matches[2] }
        elseif ($l -match '^REG toggle-recording (\S+) failed code=(\d+)') { $o.state = 'failed'; $o.code = [int]$Matches[2] }
        elseif ($l -match '^REG toggle-recording (\S+) change-failed code=(\d+) kept=(\S+)') { $o.state = 'change-failed'; $o.code = [int]$Matches[2]; $o.kept = $Matches[3] }
        elseif ($l -match '^STOPPED released=(\w+)') { $o.stopped = $true; $o.released = ($Matches[1] -eq 'true') }
        elseif ($l -match '^TRIGGER (.+)$') { $o.triggers += $Matches[1] }
        elseif ($l -like 'ERR*') { $o.state = 'error' }
    }
    [pscustomobject]$o
}
function Invoke-MfProbeSet($pr, [string[]]$Lines) { foreach ($l in $Lines) { $null = Send-MfProbe $pr "set $l" }; ConvertFrom-MfProbe (Send-MfProbe $pr 'apply') }
function Stop-MfProbes { foreach ($x in $probes) { try { if (-not $x.proc.HasExited) { $x.proc.StandardInput.WriteLine('quit'); $null = $x.proc.WaitForExit(3000); if (-not $x.proc.HasExited) { $x.proc.Kill() } } } catch { Write-Verbose 'probe ended' } } }

$doc = [ordered]@{ task = 'task037-ui-hotkeys'; generation = $Generation; part = $Part; created = (Get-Date).ToString('s'); bin = $bin
    parameters = [ordered]@{ ui_languages = $UiLanguages; rec_seconds = $RecSeconds }
    not_measured = @('physical key press (needs SendInput or a person; not authorised)', 'press while another application or a full-screen game has the focus (REQ-HKY-08)',
        'operating-system suppression of auto-repeat (MOD_NOREPEAT) on a really held key', 'AltGr on a real Polish keyboard (model rule and unit tests only)') }

# ================================================================== part reg
if ($Part -in 'all', 'reg') {
    $r = [ordered]@{}
    $bindX = 'Ctrl+Alt+Shift+F23'; $bindY = 'Ctrl+Alt+Shift+F22'; $bindZ = 'Ctrl+Alt+Shift+F21'
    try {
        $pa = Start-MfProbe 'A'; $pb = Start-MfProbe 'B'
        $r.a_reg = Invoke-MfProbeSet $pa @('master=on', "toggle-recording.binding=$bindX")
        $r.a_post_current1 = ConvertFrom-MfProbe (Send-MfProbe $pa 'post-current')
        $r.b_conflict = Invoke-MfProbeSet $pb @('master=on', "toggle-recording.binding=$bindX")
        $r.a_disable = Invoke-MfProbeSet $pa @('toggle-recording.enabled=off')
        $r.b_after_disable = ConvertFrom-MfProbe (Send-MfProbe $pb 'apply')
        $r.b_off1 = Invoke-MfProbeSet $pb @('toggle-recording.enabled=off')
        $r.a_master_on = Invoke-MfProbeSet $pa @('toggle-recording.enabled=on')
        $r.b_conflict2 = Invoke-MfProbeSet $pb @('toggle-recording.enabled=on')
        $r.a_master_off = Invoke-MfProbeSet $pa @('master=off')
        $r.b_after_master = ConvertFrom-MfProbe (Send-MfProbe $pb 'apply')
        $r.b_off2 = Invoke-MfProbeSet $pb @('master=off')
        $r.a_rebind_before = Invoke-MfProbeSet $pa @('master=on')
        $r.a_rebind = Invoke-MfProbeSet $pa @("toggle-recording.binding=$bindY")
        $r.a_post_old = ConvertFrom-MfProbe (Send-MfProbe $pa "post $($r.a_rebind_before.id) $bindX")
        $r.a_post_new = ConvertFrom-MfProbe (Send-MfProbe $pa 'post-current')
        $r.b_old_free = Invoke-MfProbeSet $pb @('master=on')
        $r.b_hold_z = Invoke-MfProbeSet $pb @("toggle-recording.binding=$bindZ")
        $r.a_change_fail = Invoke-MfProbeSet $pa @("toggle-recording.binding=$bindZ")
        $r.a_post_kept = ConvertFrom-MfProbe (Send-MfProbe $pa "post $($r.a_rebind.id) $bindY")
        $r.b_kept_conflict = Invoke-MfProbeSet $pb @("toggle-recording.binding=$bindY")
        $r.b_release_z = Invoke-MfProbeSet $pb @('master=off')
        $null = Send-MfProbe $pa 'exit-hard'
        $null = $pa.proc.WaitForExit(5000)
        $r.a_exit_code = if ($pa.proc.HasExited) { $pa.proc.ExitCode } else { $null }
        $r.b_after_exit = Invoke-MfProbeSet $pb @('master=on', "toggle-recording.binding=$bindY")
        $r.b_quit = ConvertFrom-MfProbe (Send-MfProbe $pb 'quit')
        $null = $pb.proc.WaitForExit(5000)
        $pc = Start-MfProbe 'C'
        $r.c_after_quit = Invoke-MfProbeSet $pc @('master=on', "toggle-recording.binding=$bindY")
        $r.c_win = (Send-MfProbe $pc 'set toggle-recording.binding=Win+F22') -join ' '
        $null = Send-MfProbe $pc 'set toggle-recording.binding=Ctrl+Shift+F9'
        $cd = Send-MfProbe $pc 'apply'
        $r.c_default = ($cd | Where-Object { $_ -like 'ERR*' } | Select-Object -First 1)
        $r.c_default_registered = [bool]($cd | Where-Object { $_ -like 'REG *Ctrl+Shift+F9 registered*' })
        $null = Send-MfProbe $pc 'quit'
        $null = $pc.proc.WaitForExit(5000)
    } catch { $r.error = $_.Exception.Message }
    Stop-MfProbes
    Start-Sleep -Milliseconds 500
    $r.left_probes = @($probes | Where-Object { -not $_.proc.HasExited }).Count
    $doc.reg = [pscustomobject]$r
}

# ================================================================== part tool (L-260)
if ($Part -in 'all', 'tool') {
    $t = [ordered]@{}
    $extra = New-Object System.Collections.Generic.List[object]
    function Invoke-MfPostTool([int]$TargetPid, [int64]$Tid, [int]$Id, [int64]$Lp) { $o = & $postExe $TargetPid $Tid $Id $Lp 2>&1; $c = $LASTEXITCODE; $transcript.Add("tool $TargetPid $Tid $Id $Lp -> $o (exit $c)"); [pscustomobject]@{ out = "$o"; exit = $c } }
    function Start-MfExtraProbe([string]$Name, [string]$File, [string]$Arguments) {
        $psi = [Diagnostics.ProcessStartInfo]::new($File, $Arguments)
        $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
        $p = [Diagnostics.Process]::Start($psi)
        $task = $p.StandardOutput.ReadLineAsync()
        $first = if ($task.Wait(10000)) { "$($task.Result)" } else { '' }
        $transcript.Add("[$Name] < $first")
        $o = [pscustomobject]@{ name = $Name; proc = $p; first = $first; pid = $(if ($first -match '^PROBE pid=(\d+)') { [int]$Matches[1] } else { 0 }) }
        $extra.Add($o)
        $o
    }
    function Get-MfAnyThread([int]$ProcId) { $pp = Get-Process -Id $ProcId -ErrorAction SilentlyContinue; if ($pp) { [int64]@($pp.Threads)[0].Id } else { 0 } }
    try {
        $bytes = [IO.File]::ReadAllBytes($libExe)
        $t.product_bytes = $bytes.Length
        $t.product_hits = ([regex]::Matches([Text.Encoding]::Latin1.GetString($bytes), [regex]::Escape('--hotkey-post'))).Count
        $t.product_scanned = $true
        $bytes = $null
        $pa = Start-MfProbe 'TA'
        $t.a_reg = Invoke-MfProbeSet $pa @('master=on', 'toggle-recording.binding=Ctrl+Alt+Shift+F22')
        $aTid = [int64](@(Send-MfProbe $pa 'tid') | Where-Object { $_ -match '^TID (\d+)' } | ForEach-Object { $Matches[1] } | Select-Object -First 1)
        $lpF22 = (0x85 -shl 16) -bor 7
        $t.accept = Invoke-MfPostTool $pa.proc.Id $aTid $t.a_reg.id $lpF22
        $me = [Diagnostics.Process]::GetCurrentProcess()
        $t.foreign = Invoke-MfPostTool $me.Id ([int64]@($me.Threads)[0].Id) 1 $lpF22
        $t.thread = Invoke-MfPostTool $pa.proc.Id ([int64]@($me.Threads)[0].Id) $t.a_reg.id $lpF22
        $copyDir = Join-Path $work 'tool-copy'; New-Item -ItemType Directory -Force -Path $copyDir | Out-Null
        $copyExe = Join-Path $copyDir 'mf-library.exe'; Copy-Item -LiteralPath $libExe -Destination $copyExe
        $cp = Start-MfExtraProbe 'COPY' $copyExe '--hotkey-probe'
        $t.copy_first = $cp.first; $t.copy_started = $cp.pid -gt 0
        if ($t.copy_started) { $t.other_dir = Invoke-MfPostTool $cp.pid (Get-MfAnyThread $cp.pid) 1 $lpF22 }
        $cmdExe = Join-Path $env:SystemRoot 'System32\cmd.exe'
        $gp = Start-MfExtraProbe 'GRAND' $cmdExe ('/d /c ""' + $libExe + '" --hotkey-probe"')
        $t.grand_first = $gp.first; $t.grand_started = $gp.pid -gt 0
        if ($t.grand_started) { $t.not_sibling = Invoke-MfPostTool $gp.pid (Get-MfAnyThread $gp.pid) 1 $lpF22 }
    } catch { $t.error = $_.Exception.Message }
    Stop-MfProbes
    foreach ($x in $extra) {
        try {
            if (-not $x.proc.HasExited) { $x.proc.StandardInput.WriteLine('quit'); $x.proc.StandardInput.Close(); $null = $x.proc.WaitForExit(5000) }
            if ($x.pid -gt 0) { $g = Get-Process -Id $x.pid -ErrorAction SilentlyContinue; if ($g -and $g.Path -and $g.Path.EndsWith('mf-library.exe', [StringComparison]::OrdinalIgnoreCase)) { $null = $g.WaitForExit(3000); if (-not $g.HasExited) { $g.Kill() } } }
            if (-not $x.proc.HasExited) { $x.proc.Kill() }
        } catch { Write-Verbose 'extra probe ended' }
    }
    Start-Sleep -Milliseconds 500
    $t.left = @($probes | Where-Object { -not $_.proc.HasExited }).Count + @($extra | Where-Object { -not $_.proc.HasExited }).Count + @($extra | Where-Object { $_.pid -gt 0 -and (Get-Process -Id $_.pid -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.EndsWith('mf-library.exe', [StringComparison]::OrdinalIgnoreCase) }) }).Count
    $doc.tool = [pscustomobject]$t
}

# ================================================================== part app
function Start-MfFixture([string]$Dir, [int]$Seconds = 240) {
    $nonce = -join ((1..16) | ForEach-Object { '{0:x2}' -f (Get-Random -Maximum 256) })
    $a = @('--nonce', $nonce, '--w', '1280', '--h', '720', '--hz', '30', '--seconds', "$Seconds", '--index-base', "$($bases.A)", '--x', '0', '--y', '0', '--icon')
    $so = Join-Path $Dir 'fixture-A.out.txt'
    $p = Start-Process -FilePath (Join-Path $bin 'mf-capwin.exe') -ArgumentList $a -PassThru -NoNewWindow -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $sw = [Diagnostics.Stopwatch]::StartNew(); $ready = $null
    while ($sw.Elapsed.TotalSeconds -lt 15 -and -not $ready) { $ready = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue) | Where-Object { $_ -like 'READY *' } | Select-Object -First 1; Start-Sleep -Milliseconds 50 }
    if (-not $ready) { throw 'the test window did not become ready' }
    $hwnd = [uint64](($ready -split ' ' | Where-Object { $_ -like 'hwnd=*' }) -replace 'hwnd=', '')
    $gp = Get-Process -Id $p.Id
    [pscustomobject]@{ pid = $p.Id; hwnd = $hwnd; created = [uint64]$gp.StartTime.ToFileTimeUtc(); nonce = $nonce; proc = $p }
}
function Get-MfFileFacts([string]$File) {
    if (-not (Test-Path -LiteralPath $File)) { return [pscustomobject]@{ file = $File; file_exists = $false } }
    $o = & (Join-Path $bin 'mf-cap-run.exe') inspect --file $File --ffmpeg $ffmpeg --ffprobe $ffprobe --fps 30 2>$null | Where-Object { $_.StartsWith('{') } | Select-Object -Last 1
    $j = if ($o) { try { $o | ConvertFrom-Json -Depth 20 } catch { $null } } else { $null }
    $runs = New-Object System.Collections.Generic.List[object]
    foreach ($i in @($j.indices)) {
        $lastRun = $null
        if ($runs.Count) { $lastRun = $runs[$runs.Count - 1] }
        if ($null -eq $i) { if ($lastRun -and $null -eq $lastRun[0]) { $lastRun[1]++ } else { $runs.Add([object[]]@($null, 1)) } }
        elseif ($lastRun -and $null -ne $lastRun[0] -and ([int64]$lastRun[0] + $lastRun[1]) -eq [int64]$i) { $lastRun[1]++ }
        else { $runs.Add([object[]]@([int64]$i, 1)) }
    }
    [pscustomobject]@{ file = $File; file_exists = $true; analysis = $j.analysis; runs = $runs.ToArray() }
}
# UI Automation: patterns only, controls by their stable ids mf.* only (scripts/ui-id-lib.ps1, L-262)
function Get-MfAppRoot([int]$ProcessId) { Get-MfUiAppRoot $ProcessId }
function Invoke-MfPattern($root, [string]$Id) { Invoke-MfUiId $root $Id }
function Wait-MfUiEl($root, [string]$Id, [double]$Seconds = 10) { Wait-MfUiId $root $Id $Seconds }
function Get-MfStatus($root) { Get-MfUiIdName $root 'mf.rec.status' }
function Find-MfEntryId($root, [string]$Hex) {
    foreach ($e in (Get-MfUiIdPrefix $root 'mf.rec.window-item.')) { $n = try { "$($e.Current.Name)" } catch { '' }; if ($n -like "* · ID $Hex · *") { $aid = try { "$($e.Current.AutomationId)" } catch { '' }; if ($aid) { return $aid } } }
    ''
}
function Set-MfWindowState($root, [string]$State) {
    $pat = $null
    if ($root.TryGetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern, [ref]$pat)) { $pat.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::$State); return $true }
    $false
}
function Get-MfWindowState($root) { $pat = $null; if ($root.TryGetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern, [ref]$pat)) { "$($pat.Current.WindowVisualState)" } else { '' } }
function Read-MfEvents([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return @() }
    @(Get-Content -LiteralPath $Path | Where-Object { $_.StartsWith('{') } | ForEach-Object { try { $_ | ConvertFrom-Json } catch { $null } } | Where-Object { $_ })
}
# waits until the event log has more than $After events of a kind matching the filter; returns the new one (or $null)
function Wait-MfEvent([string]$Log, [scriptblock]$Filter, [int]$After, [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
        $hits = @(Read-MfEvents $Log | Where-Object $Filter)
        if ($hits.Count -gt $After) { return $hits[$After] }
        Start-Sleep -Milliseconds 100
    }
    $null
}
function Get-MfCount([string]$Log, [scriptblock]$Filter) { @(Read-MfEvents $Log | Where-Object $Filter).Count }
$isReg = { $_.event -eq 'hotkey-registration' -and $_.state -eq 'registered' }
$isStopped = { $_.event -eq 'hotkey-service' -and $_.state -eq 'stopped' }
$isHotkeyCmd = { $_.event -eq 'command' -and $_.origin -eq 'hotkey' }
$isButtonCmd = { $_.event -eq 'command' -and $_.origin -eq 'button' }
$isWorker = { $_.event -eq 'worker-started' }
$isEnded = { $_.event -eq 'ended' }
function Send-MfHotkey([int]$TargetPid, [int64]$Tid, [int]$Id, [int64]$Lp) { $o = & $postExe $TargetPid $Tid $Id $Lp 2>&1; $transcript.Add("post $TargetPid $Tid $Id $Lp -> $o (exit $LASTEXITCODE)"); "$o" }
$lpW = (0x87 -shl 16) -bor 7   # Ctrl+Alt+Shift (MOD_CONTROL|MOD_ALT|MOD_SHIFT) + F24 (0x87)
function Write-MfSettings([string]$Dir, [string]$Binding, [string]$Master, [string]$Enabled) {
    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    "format=1`nmaster=$Master`ntoggle-recording.binding=$Binding`ntoggle-recording.enabled=$Enabled`n" | Set-Content -LiteralPath (Join-Path $Dir 'hotkeys.txt') -NoNewline -Encoding utf8NoBOM
}
function Get-MfSetting([string]$File, [string]$Key) { $l = @(Get-Content -LiteralPath $File -ErrorAction SilentlyContinue) | Where-Object { $_ -like "$Key=*" } | Select-Object -First 1; if ($l) { $l.Substring($Key.Length + 1) } else { $null } }
function Start-MfLibrary([string]$Dir, [string]$Scope, [string]$EvLog) {
    $la = @('--data-dir', "`"$(Join-Path $Dir 'data')`"", '--no-scan', '--no-watch', '--no-audio', '--no-thumbs', '--window-size', '1100x760',
        '--rec-scope', $Scope, '--rec-ffmpeg', "`"$ffmpeg`"", '--rec-worker', "`"$(Join-Path $bin 'mf-rec-worker.exe')`"", '--rec-out', "`"$(Join-Path $Dir 'rec')`"",
        '--rec-event-log', "`"$EvLog`"", '--rec-encoder', 'nvenc', '--rec-fps', '30', '--rec-seconds', '60')
    if ($UiLanguages) { $la += @('--ui-languages', "`"$UiLanguages`"") }
    Start-Process -FilePath $libExe -ArgumentList $la -PassThru
}
function Close-MfLibrary($lib) {
    $null = $lib.CloseMainWindow()
    $killed = $false
    if (-not $lib.WaitForExit(20000)) { $lib.Kill(); $lib.WaitForExit(); $killed = $true }
    [pscustomobject]@{ exit = $lib.ExitCode; killed = $killed }
}

if ($Part -in 'all', 'app') {
    $fa = [ordered]@{}; $s = [ordered]@{}
    $dir = Join-Path $work 'app'; New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $evLog = Join-Path $dir 'events.jsonl'
    $fx = $null; $lib = $null
    try {
        $fx = Start-MfFixture $dir
        $scope = "own:$($fx.pid):$($fx.created)"
        Write-MfSettings (Join-Path $dir 'data/settings') 'Ctrl+Alt+Shift+F24' 'on' 'on'
        $lib = Start-MfLibrary $dir $scope $evLog
        $t0 = [Diagnostics.Stopwatch]::StartNew(); $root = $null
        while (-not $root -and $t0.Elapsed.TotalSeconds -lt 25) { Start-Sleep -Milliseconds 300; $root = Get-MfAppRoot $lib.Id }
        if (-not $root) { throw 'the mf-library window did not appear' }
        # the interface language the window really uses (its own language event); the texts of NOSEL and DAMAGED are interpreted in it
        $fa.ui_language = Get-MfUiLanguage $evLog 10
        if (-not $fa.ui_language) { throw 'the library logged no language event' }
        $script:L = Get-MfLangTable $Repo $fa.ui_language
        # STARTUP
        $e = Wait-MfEvent $evLog $isReg 0 15
        $s.startup_registered = [bool]$e; $s.startup_id = [int]$e.id; $s.startup_thread = [int64]$e.thread; $s.startup_binding = "$($e.binding)"
        $pb = Start-MfProbe 'B'
        $s.b_startup = Invoke-MfProbeSet $pb @('master=on', 'toggle-recording.binding=Ctrl+Alt+Shift+F24')
        $null = Invoke-MfProbeSet $pb @('master=off')
        # IDLE (W registered, nothing else happens)
        Start-Sleep -Milliseconds 1500
        $lib.Refresh(); $cpu0 = $lib.TotalProcessorTime.TotalSeconds; Start-Sleep -Seconds 5; $lib.Refresh()
        $s.idle_cpu_s = [math]::Round($lib.TotalProcessorTime.TotalSeconds - $cpu0, 3)
        $s.idle_thread_present = @($lib.Threads | Where-Object { $_.Id -eq $s.startup_thread }).Count -eq 1
        $s.idle_threads_on = $lib.Threads.Count
        # STALE: WM_HOTKEY to the live registrar with a wrong id and with wrong keys
        $n0 = Get-MfCount $evLog $isHotkeyCmd; $tr0 = Get-MfCount $evLog { $_.event -eq 'hotkey-trigger' }
        $s.stale_post_wrong_id = Send-MfHotkey $lib.Id $s.startup_thread ($s.startup_id + 7) $lpW
        $s.stale_post_wrong_keys = Send-MfHotkey $lib.Id $s.startup_thread $s.startup_id ((0x86 -shl 16) -bor 7)
        Start-Sleep -Milliseconds 1200
        $s.stale_commands = (Get-MfCount $evLog $isHotkeyCmd) - $n0
        $s.stale_triggers = (Get-MfCount $evLog { $_.event -eq 'hotkey-trigger' }) - $tr0
        # EDIT: editing never triggers, keeps the registration, and ends when the panel is closed
        if (-not (Invoke-MfPattern $root 'mf.nav.hotkeys')) { throw 'PRODUCT: cannot open the hotkey panel' }
        if (-not (Wait-MfUiEl $root 'mf.hk.master' 8)) { throw 'PRODUCT: the hotkey panel did not open' }
        $st0 = Get-MfCount $evLog $isStopped; $n0 = Get-MfCount $evLog $isHotkeyCmd
        $isEdit = { $_.event -eq 'hotkey-edit' }
        $ed0 = Get-MfCount $evLog $isEdit
        $s.edit_focused = try { [bool]$root.Current.HasKeyboardFocus -or ([System.Windows.Automation.AutomationElement]::FocusedElement.Current.ProcessId -eq $lib.Id) } catch { $false }
        $null = Invoke-MfPattern $root 'mf.hk.edit.toggle-recording'
        $ev = Wait-MfEvent $evLog $isEdit $ed0 5
        $s.edit_started = ($ev -and $ev.state -eq 'start')
        Start-Sleep -Milliseconds 300
        $null = Send-MfHotkey $lib.Id $s.startup_thread $s.startup_id $lpW
        $s.edit_dropped = [bool](Wait-MfEvent $evLog { $_.event -eq 'hotkey-dropped' -and $_.why -eq 'editing' } 0 5)
        Start-Sleep -Milliseconds 300
        $s.edit_commands = (Get-MfCount $evLog $isHotkeyCmd) - $n0
        $s.edit_stopped = (Get-MfCount $evLog $isStopped) - $st0
        $null = Invoke-MfPattern $root 'mf.nav.hotkeys'
        $ev = Wait-MfEvent $evLog { $_.event -eq 'hotkey-edit' -and $_.state -eq 'cancel' } 0 5
        $s.edit_cancelled = [bool]$ev
        $s.edit_binding_after = Get-MfSetting (Join-Path $dir 'data/settings/hotkeys.txt') 'toggle-recording.binding'
        Start-Sleep -Milliseconds 700   # past the burst interval
        # NOSEL: a hotkey before any choice
        $n0 = Get-MfCount $evLog $isHotkeyCmd
        $null = Send-MfHotkey $lib.Id $s.startup_thread $s.startup_id $lpW
        $c = Wait-MfEvent $evLog $isHotkeyCmd $n0 8
        $s.nosel_outcome = "$($c.outcome)"
        $s.nosel_picker_open = [bool](Wait-MfUiEl $root 'mf.rec.refresh' 8)
        Start-Sleep -Milliseconds 400
        $s.nosel_status = Get-MfStatus $root
        $s.nosel_like = Get-MfLangLike $script:L 'rec.status.refused' @{ why = (Get-MfLangLike $script:L 'rec.refused.hotkey' @{ why = (Get-MfLangLike $script:L 'rec.blocker.choose-window') }) }
        $s.nosel_workers = @(Get-MfOurProcs 'mf-rec-worker').Count + (Get-MfCount $evLog $isWorker)
        $s.nosel_rec_folders = @(Get-ChildItem -LiteralPath (Join-Path $dir 'rec') -Directory -ErrorAction SilentlyContinue).Count
        # choose A in the picker
        $hex = $fx.hwnd.ToString('X')
        $sw = [Diagnostics.Stopwatch]::StartNew(); $entry = $null
        while (-not $entry -and $sw.Elapsed.TotalSeconds -lt 10) { $entry = Find-MfEntryId $root $hex; if (-not $entry) { Start-Sleep -Milliseconds 200 } }
        if (-not $entry -or -not (Invoke-MfPattern $root $entry)) { throw "PRODUCT: cannot select the entry ID $hex" }
        $selLike = Get-MfLangLike $script:L 'rec.selected.window' @{ detail = "*ID $hex*" }
        $sw = [Diagnostics.Stopwatch]::StartNew(); $shown = $false
        while (-not $shown -and $sw.Elapsed.TotalSeconds -lt 5) { $shown = (Get-MfUiIdName $root 'mf.rec.selected') -like $selLike; if (-not $shown) { Start-Sleep -Milliseconds 150 } }
        if (-not $shown) { throw 'PRODUCT: the selection is not shown' }
        Start-Sleep -Milliseconds 700   # past the burst interval of the refused press
        # REC: minimised library, start by hotkey, a burst right after it, stop by hotkey
        $null = Set-MfWindowState $root 'Minimized'; Start-Sleep -Milliseconds 800
        $s.rec_minimized_at_start = (Get-MfWindowState $root) -eq 'Minimized'
        $n0 = Get-MfCount $evLog $isHotkeyCmd; $w0 = Get-MfCount $evLog $isWorker
        $null = Send-MfHotkey $lib.Id $s.startup_thread $s.startup_id $lpW
        for ($k = 0; $k -lt 5; $k++) { $null = Send-MfHotkey $lib.Id $s.startup_thread $s.startup_id $lpW }
        $last = Wait-MfEvent $evLog $isHotkeyCmd ($n0 + 5) 10
        $cmds = @(Read-MfEvents $evLog | Where-Object $isHotkeyCmd | Select-Object -Skip $n0)
        $s.rec_start_outcome = "$($cmds[0].outcome)"
        $s.rec_burst_outcomes = @($cmds | Select-Object -Skip 1 -First 5 | ForEach-Object { "$($_.outcome)" })
        $cap = Wait-MfEvent $evLog { $_.event -eq 'worker' -and "$($_.line)".StartsWith('CAPTURING') } 0 20
        $s.rec_capturing = [bool]$cap
        Start-Sleep -Seconds $RecSeconds
        $s.rec_workers_session1 = (Get-MfCount $evLog $isWorker) - $w0
        $n1 = Get-MfCount $evLog $isHotkeyCmd
        $s.rec_minimized_at_stop = (Get-MfWindowState $root) -eq 'Minimized'
        $null = Send-MfHotkey $lib.Id $s.startup_thread $s.startup_id $lpW
        $c = Wait-MfEvent $evLog $isHotkeyCmd $n1 8
        $s.rec_stop_outcome = "$($c.outcome)"
        $end = Wait-MfEvent $evLog $isEnded 0 25
        $s.rec_end_reason = "$($end.reason)"
        $ex = Wait-MfEvent $evLog { $_.event -eq 'worker-exited' } 0 5
        $s.rec_worker_exit = $ex.code
        $null = Set-MfWindowState $root 'Normal'; Start-Sleep -Milliseconds 800
        # MASTER-OFF through the panel
        if (-not (Invoke-MfPattern $root 'mf.nav.hotkeys')) { throw 'PRODUCT: cannot open the hotkey panel' }
        if (-not (Wait-MfUiEl $root 'mf.hk.master' 8)) { throw 'PRODUCT: the hotkey panel did not open' }
        $st0 = Get-MfCount $evLog $isStopped
        if (-not (Invoke-MfPattern $root 'mf.hk.master')) { throw 'PRODUCT: cannot toggle the master switch' }
        $stp = Wait-MfEvent $evLog $isStopped $st0 8
        $s.off_released = ($stp -and $stp.released -eq $true)
        $s.b_after_off = Invoke-MfProbeSet $pb @('master=on')
        $null = Invoke-MfProbeSet $pb @('master=off')
        $lib.Refresh()
        $s.off_thread_gone = @($lib.Threads | Where-Object { $_.Id -eq $s.startup_thread }).Count -eq 0
        $s.idle_threads_off = $lib.Threads.Count
        $n0 = Get-MfCount $evLog $isHotkeyCmd; $w0 = Get-MfCount $evLog $isWorker
        $s.off_post_result = Send-MfHotkey $lib.Id $s.startup_thread $s.startup_id $lpW
        Start-Sleep -Milliseconds 1500
        $s.off_post_commands = (Get-MfCount $evLog $isHotkeyCmd) - $n0
        $s.off_post_workers = (Get-MfCount $evLog $isWorker) - $w0
        # UI buttons with hotkeys off, and the master switch on/off during that recording
        $b0 = Get-MfCount $evLog $isButtonCmd; $e0 = Get-MfCount $evLog $isEnded
        if (-not (Invoke-MfPattern $root 'mf.rec.start')) { throw 'PRODUCT: cannot press start' }
        $c = Wait-MfEvent $evLog $isButtonCmd $b0 8
        $s.ui_start_outcome = "$($c.outcome)"
        $null = Wait-MfEvent $evLog { $_.event -eq 'worker' -and "$($_.line)".StartsWith('CAPTURING') } 1 20
        Start-Sleep -Seconds 2
        $evBefore = @(Read-MfEvents $evLog).Count
        $r0 = Get-MfCount $evLog $isReg; $st0 = Get-MfCount $evLog $isStopped
        $null = Invoke-MfPattern $root 'mf.hk.master'
        $s.during_registered = [bool](Wait-MfEvent $evLog $isReg $r0 8)
        $null = Invoke-MfPattern $root 'mf.hk.master'
        $stp = Wait-MfEvent $evLog $isStopped $st0 8
        $s.during_released = ($stp -and $stp.released -eq $true)
        $between = @(Read-MfEvents $evLog | Select-Object -Skip $evBefore)
        $s.during_ended_between = @($between | Where-Object { $_.event -eq 'ended' }).Count
        $s.during_state_changes = @($between | Where-Object { $_.event -eq 'ui-state' }).Count
        Start-Sleep -Seconds ([math]::Max(1, $RecSeconds - 4))
        $b1 = Get-MfCount $evLog $isButtonCmd
        if (-not (Invoke-MfPattern $root 'mf.rec.stop')) { throw 'PRODUCT: cannot press stop' }
        $c = Wait-MfEvent $evLog $isButtonCmd $b1 8
        $s.ui_stop_outcome = "$($c.outcome)"
        $end = Wait-MfEvent $evLog $isEnded $e0 25
        $s.ui_end_reason = "$($end.reason)"
        Start-Sleep -Milliseconds 500
        $s.ui_worker_exit = (@(Read-MfEvents $evLog | Where-Object { $_.event -eq 'worker-exited' }) | Select-Object -Last 1).code
        # DISABLE: master on, the action's own switch off
        $r0 = Get-MfCount $evLog $isReg; $st0 = Get-MfCount $evLog $isStopped
        $null = Invoke-MfPattern $root 'mf.hk.master'
        $e = Wait-MfEvent $evLog $isReg $r0 8
        $s.dis_registered = [bool]$e
        $s.b_dis_conflict = Invoke-MfProbeSet $pb @('master=on')
        $null = Invoke-MfProbeSet $pb @('master=off')
        if (-not (Invoke-MfPattern $root 'mf.hk.enabled.toggle-recording')) { throw 'PRODUCT: cannot toggle the action switch' }
        $stp = Wait-MfEvent $evLog $isStopped $st0 8
        $s.dis_released = ($stp -and $stp.released -eq $true)
        $lib.Refresh()
        $s.dis_thread_gone = ($e -and @($lib.Threads | Where-Object { $_.Id -eq [int64]$e.thread }).Count -eq 0)
        $s.b_after_dis = Invoke-MfProbeSet $pb @('master=on')
        $null = Invoke-MfProbeSet $pb @('master=off')
        $n0 = Get-MfCount $evLog $isHotkeyCmd
        if ($e) { $s.dis_post_result = Send-MfHotkey $lib.Id ([int64]$e.thread) ([int]$e.id) $lpW }
        Start-Sleep -Milliseconds 1500
        $s.dis_post_commands = (Get-MfCount $evLog $isHotkeyCmd) - $n0
        # RESTORE with the master switch OFF (the default combination is never registered)
        $null = Invoke-MfPattern $root 'mf.hk.master'
        Start-Sleep -Milliseconds 800
        $r0 = Get-MfCount $evLog $isReg
        if (-not (Invoke-MfPattern $root 'mf.hk.restore')) { throw 'PRODUCT: cannot restore the defaults' }
        Start-Sleep -Milliseconds 1500
        $sf = Join-Path $dir 'data/settings/hotkeys.txt'
        $s.restore_binding = Get-MfSetting $sf 'toggle-recording.binding'; $s.restore_enabled = Get-MfSetting $sf 'toggle-recording.enabled'; $s.restore_master = Get-MfSetting $sf 'master'
        $s.restore_registrations_after = (Get-MfCount $evLog $isReg) - $r0
        # close library 1
        $cl = Close-MfLibrary $lib; $fa.library_exit = $cl.exit; $fa.library_killed = $cl.killed
        Start-Sleep -Milliseconds 1500
        $fa.left_pipeline = @(Get-MfOurProcs | Where-Object { $_.ProcessName -notin 'mf-capwin', 'mf-library' }).Count + @(Get-MfOurProcs 'mf-library' | Where-Object { $_.Id -eq $lib.Id }).Count
        # EXIT: library 2 with a fresh settings file
        $dir2 = Join-Path $work 'app-exit'; New-Item -ItemType Directory -Force -Path $dir2 | Out-Null
        $evLog2 = Join-Path $dir2 'events.jsonl'
        Write-MfSettings (Join-Path $dir2 'data/settings') 'Ctrl+Alt+Shift+F24' 'on' 'on'
        $lib2 = Start-MfLibrary $dir2 $scope $evLog2
        $e = Wait-MfEvent $evLog2 $isReg 0 25
        $s.exit_registered = [bool]$e
        Start-Sleep -Milliseconds 1500
        $cl2 = Close-MfLibrary $lib2; $s.exit_lib_exit = $cl2.exit
        $s.b_after_exit = Invoke-MfProbeSet $pb @('master=on')
        $null = Invoke-MfProbeSet $pb @('master=off')
        $fa.events2 = Read-MfEvents $evLog2
        $regAt = -1; $relAt = -1; $k = 0
        foreach ($x in @($fa.events2)) { if ($x.event -eq 'hotkey-registration' -and $x.state -eq 'registered') { $regAt = $k }; if ($x.event -eq 'hotkey-service' -and $x.state -eq 'stopped' -and $x.released -eq $true) { $relAt = $k }; $k++ }
        $s.exit_release_logged = $regAt -ge 0 -and $relAt -gt $regAt
        # DAMAGED (library 3) and MISSING (library 4): never enabled implicitly; the master switch is not touched (defaults = Ctrl+Shift+F9)
        foreach ($case in 'dmg', 'mis') {
            $dirN = Join-Path $work "app-$case"; New-Item -ItemType Directory -Force -Path $dirN | Out-Null
            $evN = Join-Path $dirN 'events.jsonl'
            $sfN = Join-Path $dirN 'data/settings/hotkeys.txt'
            $hash0 = $null
            if ($case -eq 'dmg') {
                New-Item -ItemType Directory -Force -Path (Split-Path -Parent $sfN) | Out-Null
                "format=1`nmaster=on`ntoggle-recording.binding=Ctrl+Alt+Shift+F24`ntoggle-recording.enabled=on`nunknown-key=1`n" | Set-Content -LiteralPath $sfN -NoNewline -Encoding utf8NoBOM
                $hash0 = (Get-FileHash -LiteralPath $sfN).Hash
            }
            $libN = Start-MfLibrary $dirN $scope $evN
            $rootN = $null; $tw = [Diagnostics.Stopwatch]::StartNew()
            while (-not $rootN -and $tw.Elapsed.TotalSeconds -lt 25) { Start-Sleep -Milliseconds 300; $rootN = Get-MfAppRoot $libN.Id }
            if (-not $rootN) { throw "the mf-library window ($case) did not appear" }
            Start-Sleep -Seconds 4
            if (-not (Invoke-MfPattern $rootN 'mf.nav.hotkeys')) { throw "PRODUCT: cannot open the hotkey panel ($case)" }
            $mEl = Wait-MfUiEl $rootN 'mf.hk.master' 8
            $pat = $null; $mState = ''
            if ($mEl -and $mEl.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $mState = "$($pat.Current.ToggleState)" }
            $s."${case}_master_state" = $mState
            if ($case -eq 'dmg') {
                # version 2: the notice is found ONLY by its id mf.hk.load.damaged (hotkey_ui.rs, L-262); its text must match the pattern of the key
                # hk.load.damaged in the language of THIS window (its own language event) - never a fixed sentence
                $tN = Get-MfLangTable $Repo (Get-MfUiLanguage $evN 10)
                $dmgLike = Get-MfLangLike $tN 'hk.load.damaged'
                $dmgName = Get-MfUiIdName $rootN 'mf.hk.load.damaged'
                $s.dmg_notice_id_found = $null -ne (Find-MfUiId $rootN 'mf.hk.load.damaged')
                $s.dmg_text_shown = [bool]$dmgName -and $dmgName -like $dmgLike
            }
            Start-Sleep -Milliseconds 500
            $clN = Close-MfLibrary $libN
            $s."${case}_exit" = $clN.exit
            $evs = Read-MfEvents $evN
            $s."${case}_registrations" = @($evs | Where-Object { $_.event -eq 'hotkey-registration' }).Count
            $s."${case}_service_starts" = @($evs | Where-Object { $_.event -eq 'hotkey-service' -and $_.state -eq 'started' }).Count
            if ($case -eq 'dmg') { $s.dmg_file_unchanged = (Test-Path -LiteralPath $sfN) -and (Get-FileHash -LiteralPath $sfN).Hash -eq $hash0; $fa.events3 = $evs }
            else { $s.mis_file_created = Test-Path -LiteralPath $sfN; $fa.events4 = $evs }
        }
    } catch {
        $fa.error = $_.Exception.Message
        if ($lib -and -not $lib.HasExited) { try { $null = $lib.CloseMainWindow(); if (-not $lib.WaitForExit(15000)) { $lib.Kill() } } catch { Write-Verbose 'ended' } }
    }
    Stop-MfProbes
    if ($fx -and -not $fx.proc.HasExited) { try { $fx.proc.Kill() } catch { Write-Verbose 'ended' } }
    Start-Sleep -Milliseconds 1500
    $fa.left_probes = @($probes | Where-Object { -not $_.proc.HasExited }).Count
    if ($null -eq $fa.left_pipeline) { $fa.left_pipeline = @(Get-MfOurProcs | Where-Object { $_.ProcessName -ne 'mf-capwin' }).Count }
    $fa.events = Read-MfEvents $evLog
    $s.rec_ui_order_bad = Test-MfUiOrder ([pscustomobject]@{ events = $fa.events })
    $s.default_ever_registered = @(@($fa.events) + @($fa.events2) + @($fa.events3) + @($fa.events4) | Where-Object { $_.event -eq 'hotkey-registration' -and "$($_.binding)" -eq 'Ctrl+Shift+F9' -and $_.state -eq 'registered' }).Count
    $recDirs = @(Get-ChildItem -LiteralPath (Join-Path $dir 'rec') -Directory -ErrorAction SilentlyContinue | Sort-Object { [int]($_.Name -split '-')[-1] })
    $fa.rec_folders = $recDirs.Count
    $fa.file1 = if ($recDirs.Count -ge 1) { Get-MfFileFacts (Join-Path $recDirs[0].FullName 'seg-000000.mp4') } else { $null }
    $fa.file2 = if ($recDirs.Count -ge 2) { Get-MfFileFacts (Join-Path $recDirs[1].FullName 'seg-000000.mp4') } else { $null }
    $needles = @('capwin') + @($fx | Where-Object { $_ } | ForEach-Object { $_.nonce })
    $files = @(Get-ChildItem -LiteralPath $work -Recurse -File | Where-Object { $_.Name -notlike 'fixture-*' -and $_.Extension -in '.jsonl', '.json', '.txt', '.log', '.csv', '.ini', '.toml' })
    $fa.files_scanned = $files.Count
    $fa.titles_in_files = @($files | Where-Object { $raw = Get-Content -LiteralPath $_.FullName -Raw -ErrorAction SilentlyContinue; $raw -and @($needles | Where-Object { $raw.Contains($_) }).Count -gt 0 }).Count
    $fa.steps = [pscustomobject]$s
    $doc.app = [pscustomobject]$fa
}

$doc["transcript"] = $transcript.ToArray()
$json = [pscustomobject]$doc | ConvertTo-Json -Depth 40
$verdicts.Clear()
Invoke-MfEvaluate ($json | ConvertFrom-Json -Depth 40)
$doc["verdicts"] = $verdicts.ToArray()
$doc.summary = [ordered]@{ pass = @($verdicts | Where-Object { $_.status -eq 'PASS' }).Count; fail = @($verdicts | Where-Object { $_.status -eq 'FAIL' }).Count
    blocked = @($verdicts | Where-Object { $_.status -eq 'BLOCKED' }).Count; not_run = @($verdicts | Where-Object { $_.status -eq 'NOT RUN' }).Count }
[pscustomobject]$doc | ConvertTo-Json -Depth 40 | Set-Content -LiteralPath $Out -Encoding utf8
$verdicts | Format-Table -AutoSize | Out-String -Width 260 | Write-Host
Write-Host ("RESULT: {0} PASS / {1} FAIL / {2} BLOCKED / {3} NOT RUN -> {4}" -f $doc.summary.pass, $doc.summary.fail, $doc.summary.blocked, $doc.summary.not_run, $Out)
exit $(if ($doc.summary.fail -eq 0 -and $doc.summary.blocked -eq 0 -and $doc.summary.not_run -eq 0) { 0 } else { 1 })
