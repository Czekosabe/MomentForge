#requires -Version 7.0
<#
.SYNOPSIS
  MAINTAINED VERSION (Task 037 continuation, L-262 / L-273, D-263) of scripts/measure-task034-picker.ps1, which stays unchanged as the frozen historical
  script of pick-g1 / hky-g2 / mon-g2 / loc-g1. Differences, and nothing else:
    (1) controls are found ONLY by their stable ids `mf.*` (scripts/ui-id-lib.ps1): mf.rec.open, mf.rec.refresh, mf.rec.start, mf.rec.stop,
        mf.rec.status, mf.rec.selected, mf.rec.window-item.<n>; the main window by its process and a tree containing mf.nav.hotkeys. The states that
        the product shows only as text (recording state, "unavailable" entry, stale refusal) are interpreted through the translation resources of the
        language the window really uses (its own `language` event) - never through a fixed Polish or English sentence. An entry is matched by the
        untranslated technical "ID <hex>" part of its text. The script works in any supported interface language;
    (2) -UiLanguages: an optional injected Windows-language reading passed to mf-library (`--ui-languages`), used to run the functional scenarios in
        Polish and in English; empty = no option (the automatic choice of the real Windows language). Nothing in Windows is changed;
    (3) the test windows (mf-capwin, a console program) are started WITHOUT a new console (-NoNewWindow): with a new console Windows attributes the
        console window to the test process; a classic ConsoleWindowClass console window (intermittent with the historical start; ConPTY windows are
        owned tool windows and not listed) of an own, in-scope process is listed - the mechanism was reproduced deterministically with an explicit
        conhost.exe (perf-results/task037/l273/), the probable cause of the third entry of PICK-34-HIDDEN in the loc-g1 regression (L-273; that
        handle itself was not classified). The list criterion is NOT relaxed;
    (4) a new scenario PICK-37-OUT-SCOPE (negative): an own, visible, not minimised test window C, started last, NOT in the declared scope, must not
        be listed.
  Criteria of the historical script are otherwise unchanged (same ids, same thresholds); REG-34-I and REG-34-AV are unchanged (no UI).
  Version 2 (Task 037 stabilization continuation, coordinator section 2): ONLY the self-test mutation "MIN-SHORT: no pictures after the restore" builds
  its state directly (pictures 0..399 of the window clock, all before the loss at 420); the historical mutation renumbered the pictures from 100 and,
  with ~500 pictures, still reached past the restore, so it did not create the state it was meant to (loc-g2 self-test 60/61, result kept). No criterion
  changed.

  Version 3 (Task 041 session 5, ADR 0071, D-282, L-290): the contract of the recorder window now has the REQUIRED preparation state `encoder-init`
  (starting > encoder-init > recording; ui id state name `encoder-init`, text `rec.status.encoder-init`, both languages). The official regression of
  rst-g1 (v2 of this script, frozen, 18 FAIL of `*/states` = 9 PL + 9 EN) stays as it is; v3 is NOT a deletion of the state from the observed sequence:
  it adds the lifecycle contract below and the scenarios of the preparation. Criteria registered here BEFORE the first official run of the new
  generation (rst-g2); development runs: perf-results/task041/dev/picker-v3-*; not relaxed after an official result.
    PICK-41-LIFECYCLE  (every scenario that starts a worker, per session = from `start-requested` to the next one; the event log is the one clock):
      */lifecycle-transitions   only these edges, nothing else: (start)>starting|refused; starting>encoder-init|source-lost|stopping|refused|ended;
                                encoder-init>recording|source-lost|stopping|refused|ended; recording>source-lost|stopping|ended;
                                source-lost>recording|encoder-init|starting|stopping|ended; stopping>ended; refused and ended are final; every session
                                ends in `ended` or `refused`;
      */lifecycle-encoder-init-required  a session that shows `recording` shows `encoder-init` before its first `recording`, and the state right before
                                that first `recording` is `encoder-init` or `source-lost` (never `starting`: the required state is not skipped);
      */lifecycle-worker-order  the worker lines come in the order CAPTURING < ENCODER-INIT < ENCODER-READY < RECORDING (first occurrences, those that
                                exist); `encoder-init` is shown only after CAPTURING; after `source-lost` the state `recording` only after `STATE active`;
      */lifecycle-no-premature-recording  every `recording` of the UI comes after the worker's ENCODER-READY and RECORDING lines of ITS session
                                (a first picture, a started encoder or a priming picture never make the state "recording");
      the `*/ui-state` check of v2 is tightened the same way: `recording` is confirmed by the RECORDING line only (v2: by CAPTURING).
    `*/states` (exact sequences): normal start and repeat `starting>encoder-init>recording>stopping>ended`; MIN-SHORT/RESIZE
      `starting>encoder-init>recording>source-lost>recording>stopping>ended`; MIN-LONG/CLOSE/RECREATE `starting>encoder-init>recording>source-lost>ended`.
    New scenarios with the INJECTED controlled slow start of the real encoder (mf-fake-encoder helper-slowstart: 1.2 s without reading, then the real pinned
    FFmpeg; the recording folder name carries the mode; labelled `injected` in the result; natural starts are the other scenarios):
      PICK-41-CANCEL    Stop pressed (mf.rec.stop) in state `encoder-init`: `starting>encoder-init>stopping>ended`, no RECORDING line and no `recording`
                        state ever, end reason UserRequest, the end text is the "cancelled" text (not "finished by the user"), stop request -> `ended` <= 8000 ms
                        (developer criterion of Task 041), no recorder process left.
      PICK-41-CANCEL-NOREAD  the double `helper-nonreader`: an encoder that NEVER READS its input (the write of the priming picture blocks; L-289: without
                        the shortened stall limit the cancel took 15 s + 5 s). Stop pressed in `encoder-init`: `starting>encoder-init>stopping>ended`, no
                        RECORDING line and no `recording` state, stop request -> `ended` <= 8000 ms, end reason UserRequest with the "cancelled" text OR
                        Fault (the encoder was ended by the stall limit) with the "did not start" text (`rec.ended.start-failed`, review D1 of session 5: an
                        error before the time axis existed is never "Recording finished with an error") - never the text "finished (stopped by the user)"; no recorder process left (the end of the worker process is the external proof that the capture was released).
                        (Registered after a development run showed the reason Fault; the 8000 ms limit and the no-recording rule are those of PICK-41-CANCEL.)
      PICK-41-LANG-PREP the language is changed in the REAL window (mf.nav.language > mf.lang.option.<other of pl/en>) while the state is `encoder-init`
                        (injected: the double `helper-nonreader` keeps the preparation open; label `injected`, not a natural preparation of ~0.5 s): the
                        `language` event (origin user, lang = the other one) comes after the ui-state `encoder-init` and before the stop request; the status
                        text, read at once, is the `rec.status.encoder-init` text of the NEW language and not of the old one; the state sequence is unchanged
                        `starting>encoder-init>stopping>ended` (no state, no second worker, no `recording`); the stop (in the new language) -> `ended` <= 8000 ms.
      PICK-41-ENC-ERROR the encoder fails at once (helper-nospace: "No space left on device"): no `recording` state, no RECORDING line, no stop request, ends
                        in `ended` (with the "did not start" text `rec.ended.start-failed`) or `refused` with a reason other than UserRequest, no recorder process left.
      PICK-41-LOSS-PREP the own test window's process ends while the state is `encoder-init`: starts `starting>encoder-init>source-lost`, ends in `ended` with
                        reason SourceGone, never `recording`, never `stopping`, no stop request.
    Negative tests / mutants of the self-test: an omitted `encoder-init`, a premature `recording`, a wrong order (recording > encoder-init), `encoder-init`
    before CAPTURING, the worker lines out of order, a `recording` after `stopping`, a state after `ended`, a recording in the cancel / error / loss
    scenarios, a cancel that is not shown as cancelled, a too slow cancel.

  Measurements of Task 034 (Phase 06-G, window picker and manual window recording, ADR 0066). The REAL mf-library window is driven through UI Automation
  patterns of its own accessibility tree (Invoke/SelectionItem/Toggle only - never a mouse or keyboard event, never a click fallback): open "Nagrywanie
  okna", read the list, select an entry, start, stop. The recording goes UI -> UserSelectedWindowPolicy -> source model -> mf-rec-worker -> recording core,
  and every decoded frame of the file is attributed to a window instance by its picture number. Run it from a FROZEN binary directory
  (scripts/freeze-measurement.ps1, generation pick-gN).

  Scope (Task 034 section 2): the picker runs in the TEST MODE `--rec-scope own:<pid>:<created>+...` with only OUR test processes (mf-capwin) - nothing of
  any other window is read beyond its owner process id (unit test `window_list::tests::the_test_scope_reads_nothing_of_windows_outside_the_own_processes`
  and the static rule `the_window_list_never_captures_and_filters_by_scope_first`). The z-order check of this script compares only the handle VALUES of the
  windows above our test window with our own handles (GetWindow GW_HWNDPREV); nothing else of any other window is read. Only our own test windows and the
  authorised own audio generators are captured; no monitor, no desktop, no microphone, no system sound, no game, no application of the owner.

.DESCRIPTION
  Criteria - registered here BEFORE the first official run (development runs in perf-results/task034/dev are not official; the first draft was tightened
  after the independent review B, before any official run). They are not relaxed after an official result is seen. A criterion that cannot be evaluated is
  BLOCKED, a registered scenario that did not run is NOT RUN - never PASS. No run is repeated to reach a PASS: every official run is kept.

  Test windows: mf-capwin GDI 1280x720 30 Hz at the same place of the screen (0,0); A pictures carry 0x10000000 + n, B 0x20000000 + n (n = 30 x seconds since
  the window started), a re-created window of A 0x11000000 + n, the second window of the A process (`--second-window`, SAME title and class) 0x12000000 + n.
  The evaluator classifies every decoded frame from the stored picture numbers: a number is a picture of an instance only within 0x100000 of its base;
  anything else is "foreign", an unreadable picture is "unreadable". The window NOT chosen is created last (it covers the chosen one). Recorder: 30 fps,
  NVENC, grace 5000 ms (the picker's).

  Common to EVERY picker scenario (PICK-34-*):
    list       the set of listed IDs equals the set of handles of our test windows (no duplicate, none missing, nothing else);
    no-start   before a selection "Rozpocznij nagrywanie" is disabled; the selection is shown; right after it no recording worker runs; no `worker-started`
               before `start-requested` (selecting does not capture);
    ui-state   in EVERY worker session, the state "recording" is shown only after the worker's `CAPTURING` line and, after a `STATE lost`, only after a
               `STATE active` line (event log order); the UIA samples never saw "Nagrywanie" in a run without any CAPTURING line;
    privacy    no window title (neither "capwin" nor any nonce) in any text file the run produced (event log, logs and manifests of the library and of the
               recordings), the test windows' own output excepted;
    clean-exit the library closed on WM_CLOSE within 20 s with exit code 0;
    leftovers  1.5 s after the library closed no recorder pipeline process (library, worker, encoder helper of the frozen folder / pinned FFmpeg) runs.
  PICK-34-A       A and B, choose A (B covers A: B is above A in the z-order and has the same rectangle); during the recording the list is refreshed once:
                  ui-states exactly starting>recording>stopping>ended; UserRequest, worker exit 0; frames 30*(RecSeconds-2) .. 30*(RecSeconds+3), h264
                  1280x720, EVERY frame a picture of A, different pictures >= half of the frames; integrity: backwards 0, longest run of skipped numbers <= 2,
                  PTS spacing deviation <= 1 ms, MomentForge metadata probe Complete; the refresh happened between the first picture and the stop and listed
                  all own windows.
  PICK-34-B       as PICK-34-A without the refresh, choose B (A covers B).
  PICK-34-SAME    ONE process with two windows of the SAME title and class (titles compared, not stored); choose the second one by its distinguisher (ID):
                  as PICK-34-B, every frame a picture of the second window.
  PICK-34-REPEAT  choose A (B covers A); start/stop three times in one window: ui-states exactly three times starting>recording>stopping>ended; three
                  files, each as PICK-34-A; resources of the library process after the third session (2 s after it ended) vs. before the first start:
                  handles <= +32, private bytes <= +32 MiB.
  PICK-34-STALE-CLOSE     choose A; A closes itself before the start; start: ui-states exactly "refused" with "nieaktualny", event stale-selection, no
                  worker started, no recording folder.
  PICK-34-STALE-RECREATE  choose A; A re-creates its window (new handle) before the start: as STALE-CLOSE.
  PICK-34-HIDDEN  A minimised before the list: listed as "niedostępne", after selecting it the start stays disabled, no worker, no recording folder.
  PICK-37-OUT-SCOPE  A and B in the declared scope, C (own test process) started last, visible, not minimised, NOT in the scope; choose A, no start:
                  common criteria (the list equals {A, B}) and `outside-not-listed`: C's handle not listed, C visible and not minimised when the list was
                  read (otherwise the negative case proves nothing), no worker, no recording folder, no ui-state.
  PICK-34-MIN-SHORT  A minimises at 14 s of its clock and restores at 16 s (< grace): ui-states exactly starting>recording>source-lost>recording>stopping>
                  ended; UserRequest, exit 0; every frame a picture of A; pictures from before the loss (number < 30*14) and after the restore (last number
                  >= 30*(StopAt-2)); metadata probe Complete, backwards 0.
  PICK-34-RESIZE  A resizes to 800x450 at 14 s and back to 1280x720 at 16 s: as MIN-SHORT (the file stays 1280x720).
  PICK-34-MIN-LONG  A minimises at 14 s and restores at 23 s (> grace): ui-states exactly starting>recording>source-lost>ended, no stop request, end reason
                  SourceGone; every frame a picture of A, last picture number <= 30*15 (nothing after the loss, the restored window is not recorded);
                  `STATE lost` -> ended 4500 .. 9000 ms (the grace period is honoured and the recording ends); frames >= 60; probe Complete.
  PICK-34-CLOSE   A closes at 14 s (B still covers its place): as MIN-LONG.
  PICK-34-RECREATE  A re-creates its window at 14 s: as MIN-LONG; 0 pictures of the re-created window.
  NEG-34-*  the worker cannot be talked into recording by a process id and a handle (direct worker calls; A and B in the scope unless stated):
              no-confirm (no --confirmed) -> exit 3 REFUSED authorize "no explicit choice"; other-confirm (--confirmed = B's identity, candidate A) and
              forged-token (A's identity with another image token) -> exit 3 REFUSED authorize "not the window"; out-of-scope (scope = B only) and
              bad-created (creation time + 1) -> exit 3 REFUSED select "not a listed window" (the worker's own discovery does not find it); monitor (a
              stand-in entry `\\.\DISPLAY99`, never enumerated, selected with A confirmed) -> exit 3 REFUSED authorize "06-H"; no-scope -> exit 2 with
              "needs --scope"; no line AUTHORIZED/STARTED/CAPTURING and an absent or empty output folder in all of them. Control: confirmed-ok (all correct,
              3 s) -> exit 0, every frame a picture of A, frames 30..180.
  REG-34-I  regression of the controlled 1080p60 (test-window route, unchanged by Task 034 except the proof dispatch): -RegRuns x -RegSeconds s with the
              evaluator of CAP-28-I copied UNCHANGED (from scripts/measure-task033-source.ps1, itself an unchanged copy of Task 028).
  REG-34-AV official audio/video regression with the authorised own generators (no change to audio, no microphone): the FULL set AUD-30-R of Task 031
              part 1 with its parameters - abc x 3 (30 s); a-alone, b-alone, ab, child, late, stop-one, patterns (20 s); neg-not-allowed, neg-wrong-created,
              neg-wrong-hash, neg-dead, neg-same-twice, neg-uncontrolled, exit-early, fault-disk (8 s); repeat (5 s); video-lost (20 s); av at 1080p60 x 3
              (30 s); each PASS only with the driver's verdict PASS, every driver check PASS and driver exit 0 (thresholds of Tasks 029-031 unchanged).
  Not measured (reported in `not_measured`): DPI change, move to another monitor, monitor configuration change, exclusive full screen, protected windows
  of other applications, the product scope `session` on real windows (each needs changes to the owner's environment or other applications; ADR 0066,
  L-254). Covered elsewhere, not here: deterministic same-value handle reuse (unit test, L-252); cloaked / protected / unknown-process classification
  (unit tests); "the list never starts WGC" (static rule; this script only sees that no worker runs).

  -SelfTest -SelfTestFrom <result.json>: no recording; re-evaluates the stored facts and copies in which ONE fact was changed; every mutated copy must
  FAIL on the criterion it targets (its verdict id is checked). Exit 0 when the originals PASS and every mutation is caught by its criterion.
#>
[CmdletBinding()]
param(
    [string]$BinDir = '',
    [string]$Generation = 'dev',
    [string]$Out = '',
    [ValidateSet('all', 'ui', 'picker', 'neg', 'reg', 'av')][string]$Part = 'all',
    [string[]]$Only = @(),
    [int]$RecSeconds = 8,
    [int]$RegSeconds = 30,
    [int]$RegRuns = 3,
    [string]$UiLanguages = '',
    [switch]$SelfTest,
    [string]$SelfTestFrom = '',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
$verdicts = New-Object System.Collections.Generic.List[object]
function Add-MfVerdict([string]$Id, [string]$Status, [string]$Detail) { $verdicts.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }) }
function Add-MfCheck([string]$Id, [bool]$Ok, [string]$Detail) { Add-MfVerdict $Id $(if ($Ok) { 'PASS' } else { 'FAIL' }) $Detail }
function Test-MfLe($Value, [double]$Limit) { return ($null -ne $Value) -and ([double]$Value -le $Limit) }

# ------------------------------------------------------------------ the scenario list (shared by the measurement and the self-test)
$pickRuns = @(
    @{ id = 'PICK-34-A'; kind = 'record'; target = 'A'; fx = @('A', 'B'); refresh = $true; covered = $true }
    @{ id = 'PICK-34-B'; kind = 'record'; target = 'B'; fx = @('B', 'A'); covered = $true }
    @{ id = 'PICK-34-SAME'; kind = 'record'; target = 'A.second'; fx = @('A2'); sameTitles = $true }
    @{ id = 'PICK-34-REPEAT'; kind = 'repeat'; target = 'A'; fx = @('A', 'B'); covered = $true }
    @{ id = 'PICK-34-STALE-CLOSE'; kind = 'stale'; target = 'A'; fx = @('A', 'B'); script = '9000:close'; startAt = 10500 }
    @{ id = 'PICK-34-STALE-RECREATE'; kind = 'stale'; target = 'A'; fx = @('A', 'B'); script = '9000:recreate'; startAt = 10500 }
    @{ id = 'PICK-34-HIDDEN'; kind = 'hidden'; target = 'A'; fx = @('A', 'B'); script = '300:minimize' }
    @{ id = 'PICK-37-OUT-SCOPE'; kind = 'outscope'; target = 'A'; fx = @('A', 'B', 'C'); outside = @('C') }
    @{ id = 'PICK-34-MIN-SHORT'; kind = 'resume'; target = 'A'; fx = @('A', 'B'); script = '14000:minimize;16000:restore'; lossAt = 14000; stopAt = 21000 }
    @{ id = 'PICK-34-RESIZE'; kind = 'resume'; target = 'A'; fx = @('A', 'B'); script = '14000:resize:800x450;16000:resize:1280x720'; lossAt = 14000; stopAt = 21000 }
    @{ id = 'PICK-34-MIN-LONG'; kind = 'gone'; target = 'A'; fx = @('A', 'B'); script = '14000:minimize;23000:restore'; lossAt = 14000 }
    @{ id = 'PICK-34-CLOSE'; kind = 'gone'; target = 'A'; fx = @('A', 'B'); script = '14000:close'; lossAt = 14000 }
    @{ id = 'PICK-34-RECREATE'; kind = 'gone'; target = 'A'; fx = @('A', 'B'); script = '14000:recreate'; lossAt = 14000 }
    @{ id = 'PICK-41-CANCEL'; kind = 'cancel'; target = 'A'; fx = @('A'); mode = 'slowstart' }
    @{ id = 'PICK-41-CANCEL-NOREAD'; kind = 'cancelhung'; target = 'A'; fx = @('A'); mode = 'nonreader' }
    @{ id = 'PICK-41-LANG-PREP'; kind = 'langprep'; target = 'A'; fx = @('A'); mode = 'nonreader' }
    @{ id = 'PICK-41-ENC-ERROR'; kind = 'encerr'; target = 'A'; fx = @('A'); mode = 'nospace' }
    @{ id = 'PICK-41-LOSS-PREP'; kind = 'lossprep'; target = 'A'; fx = @('A'); mode = 'slowstart' }
)
$negRuns = @(
    @{ id = 'NEG-34-no-confirm'; exit = 3; stage = 'REFUSED authorize'; text = 'no explicit choice' }
    @{ id = 'NEG-34-other-confirm'; exit = 3; stage = 'REFUSED authorize'; text = 'not the window' }
    @{ id = 'NEG-34-forged-token'; exit = 3; stage = 'REFUSED authorize'; text = 'not the window' }
    @{ id = 'NEG-34-out-of-scope'; exit = 3; stage = 'REFUSED select'; text = 'not a listed window' }
    @{ id = 'NEG-34-bad-created'; exit = 3; stage = 'REFUSED select'; text = 'not a listed window' }
    @{ id = 'NEG-34-monitor'; exit = 3; stage = 'REFUSED authorize'; text = '06-H' }
    @{ id = 'NEG-34-no-scope'; exit = 2; stage = ''; text = 'needs --scope' }
    @{ id = 'NEG-34-confirmed-ok'; exit = 0; stage = ''; text = '' }
)
$avRuns = @(
    foreach ($k in 1..3) { @{ id = "R-A-abc-$k"; s = 'abc'; x = @('--seconds', '30') } }
    foreach ($s in 'a-alone', 'b-alone', 'ab', 'child', 'late', 'stop-one', 'patterns') { @{ id = "R-B-$s"; s = $s; x = @('--seconds', '20') } }
    foreach ($s in 'neg-not-allowed', 'neg-wrong-created', 'neg-wrong-hash', 'neg-dead', 'neg-same-twice', 'neg-uncontrolled', 'exit-early', 'fault-disk') { @{ id = "R-C-$s"; s = $s; x = @('--seconds', '8') } }
    @{ id = 'R-D-repeat'; s = 'repeat'; x = @('--seconds', '5') }
    @{ id = 'R-D-video-lost'; s = 'video-lost'; x = @('--seconds', '20') }
    foreach ($k in 1..3) { @{ id = "R-E-av1080p60-$k"; s = 'av'; x = @('--seconds', '30', '--w', '1920', '--h', '1080', '--fps', '60') } }
)
$notMeasured = @('DPI change', 'move to another monitor', 'monitor configuration change', 'exclusive full screen', 'protected windows of other applications', 'product scope session on real windows')
$bases = @{ A = 0x10000000; B = 0x20000000; C = 0x30000000 }

# ------------------------------------------------------------------ evaluators (pure functions of the stored facts)
function Get-Mf34Class($idx) {
    if ($null -eq $idx) { return 'unreadable' }
    $v = [int64]$idx
    foreach ($k in 'A', 'B') {
        $b = [int64]$bases[$k]
        foreach ($band in @(@(0, ''), @(0x01000000, '.recreated'), @(0x02000000, '.second'))) {
            $lo = $b + $band[0]
            if ($v -ge $lo -and $v -lt $lo + 0x100000) { return "$k$($band[1])" }
        }
    }
    'foreign'
}
# the stored picture numbers are runs [first, count] (first = null: unreadable pictures)
function Get-Mf34Pictures($run) { foreach ($r in @($run.runs)) { if ($null -eq $r[0]) { for ($i = 0; $i -lt $r[1]; $i++) { $null } } else { for ($i = 0; $i -lt $r[1]; $i++) { [int64]$r[0] + $i } } } }
function Get-Mf34Classes($run) {
    $by = [ordered]@{}
    foreach ($p in @(Get-Mf34Pictures $run)) { $k = Get-Mf34Class $p; $by[$k] = 1 + [int]$by[$k] }
    $by
}
function Test-Mf34File([string]$Id, $run, [string]$Target, [int]$MinFrames, [int]$MaxFrames, [switch]$Integrity) {
    $an = $run.analysis
    if (-not $run.file_exists -or -not $an -or $an.error) { Add-MfVerdict "$Id/file" 'FAIL' "no decodable file ($($run.file); $($an.error))"; return }
    $by = Get-Mf34Classes $run
    $frames = 0; foreach ($v in $by.Values) { $frames += $v }
    $chosen = [int]$by[$Target]
    $others = @($by.Keys | Where-Object { $_ -ne $Target } | ForEach-Object { "$_=$($by[$_])" })
    Add-MfCheck "$Id/only-chosen" ($frames -gt 0 -and $frames -eq [int]$an.frames -and $chosen -eq $frames -and $others.Count -eq 0) "frames $frames (analysis $($an.frames)): $Target $chosen, others [$($others -join ', ')]"
    Add-MfCheck "$Id/frames" ($frames -ge $MinFrames -and $frames -le $MaxFrames -and $an.codec -eq 'h264' -and $an.width -eq 1280 -and $an.height -eq 720) "frames $frames (expected $MinFrames..$MaxFrames), $($an.codec) $($an.width)x$($an.height)"
    Add-MfCheck "$Id/not-frozen" ($an.distinct_ids -ge [math]::Max(1, [math]::Floor($frames / 2))) "different pictures $($an.distinct_ids) of $frames frames"
    $mp = $an.media_core_probe
    if ($Integrity) {
        Add-MfCheck "$Id/integrity" ($an.backwards -eq 0 -and (Test-MfLe $an.file_longest_missing_run 2) -and (Test-MfLe $an.pts_max_deviation_ms 1.0) -and $mp.ok -and $mp.state -eq 'Complete') "backwards $($an.backwards), longest run of skipped numbers $($an.file_longest_missing_run), pts deviation $($an.pts_max_deviation_ms) ms, probe $($mp.ok)/$($mp.state)"
    } else {
        Add-MfCheck "$Id/integrity" ($an.backwards -eq 0 -and $mp.ok -and $mp.state -eq 'Complete') "backwards $($an.backwards), probe $($mp.ok)/$($mp.state) (gaps during a loss are expected)"
    }
}
function Get-Mf34Offsets($run, [string]$Target) {
    $base = [int64]$bases[$Target.Substring(0, 1)]
    @(Get-Mf34Pictures $run | Where-Object { $null -ne $_ -and (Get-Mf34Class $_) -eq $Target } | ForEach-Object { $_ - $base })
}
function Test-Mf34Common([string]$Id, $fa) {
    $own = @($fa.own_hwnds_hex | Sort-Object)
    $listed = @($fa.listed_ids)
    $uniq = @($listed | Sort-Object -Unique)
    Add-MfCheck "$Id/list" ($listed.Count -eq $uniq.Count -and ($uniq -join ',') -eq ($own -join ',') -and $own.Count -gt 0) "listed [$($listed -join ',')], own [$($own -join ',')]"
    $ev = @($fa.events)
    $names = @($ev | ForEach-Object { $_.event })
    $iReq = [array]::IndexOf([object[]]$names, 'start-requested')
    $iWs = [array]::IndexOf([object[]]$names, 'worker-started')
    $early = ($iWs -ge 0) -and ($iReq -lt 0 -or $iWs -lt $iReq)
    Add-MfCheck "$Id/no-start" ($fa.start_enabled_before_select -eq $false -and $fa.workers_after_select -eq 0 -and -not $early -and $fa.selected_shown -eq $true) "start enabled before a selection: $($fa.start_enabled_before_select); selection shown: $($fa.selected_shown); workers right after the selection: $($fa.workers_after_select); worker started before the start request: $early"
    $confirmed = $false; $axis = $false; $bad = @()
    for ($i = 0; $i -lt $ev.Count; $i++) {
        $e = $ev[$i]
        if ($e.event -eq 'worker-started') { $confirmed = $false; $axis = $false }
        elseif ($e.event -eq 'worker') {
            $l = "$($e.line)"
            if (($l -split ' ', 2)[0] -eq 'RECORDING') { $confirmed = $true; $axis = $true } elseif ($l -eq 'STATE lost') { $confirmed = $false } elseif ($l -eq 'STATE active') { $confirmed = $axis }
        } elseif ($e.event -eq 'ui-state' -and $e.state -eq 'recording' -and -not $confirmed) { $bad += $i }
    }
    Add-MfCheck "$Id/ui-state" ($bad.Count -eq 0 -and -not $fa.recording_sampled_without_capturing) "'recording' shown without a confirmed picture at events [$($bad -join ',')]; UIA saw 'Nagrywanie' in a run without CAPTURING: $($fa.recording_sampled_without_capturing)"
    Add-MfCheck "$Id/privacy" ($fa.titles_in_files -eq 0 -and $fa.event_lines -gt 0 -and $fa.files_scanned -gt 0) "text files scanned $($fa.files_scanned), event log lines $($fa.event_lines), files with a window title $($fa.titles_in_files)"
    Add-MfCheck "$Id/clean-exit" ($fa.library_killed -ne $true -and $fa.library_exit -eq 0) "library closed by itself: $($fa.library_killed -ne $true), exit code $($fa.library_exit)"
    Add-MfCheck "$Id/leftovers" ($fa.left_pipeline -eq 0) "recorder pipeline processes still running 1.5 s after the library closed: $($fa.left_pipeline)"
}
# ---- Task 041 v3: the lifecycle contract (pure function of the stored event log)
function Find-Mf41Index($e, [scriptblock]$p) { $e = @($e); for ($i = 0; $i -lt $e.Count; $i++) { if (& $p $e[$i]) { return $i } }; -1 }
function Get-Mf41Sessions($events) {
    $sessions = New-Object System.Collections.Generic.List[object]; $cur = $null
    foreach ($e in @($events)) {
        if ($e.event -eq 'start-requested') { $cur = New-Object System.Collections.Generic.List[object]; $sessions.Add($cur); continue }
        if ($null -eq $cur) { continue }
        if ($e.event -eq 'ui-state') { $cur.Add([pscustomobject]@{ k = 's'; v = "$($e.state)" }) }
        elseif ($e.event -eq 'worker') {
            $l = "$($e.line)"; $w = ($l -split ' ', 2)[0]
            if ($l -eq 'STATE lost' -or $l -eq 'STATE active') { $cur.Add([pscustomobject]@{ k = 'w'; v = $l }) }
            elseif ($w -in 'CAPTURING', 'ENCODER-INIT', 'ENCODER-READY', 'RECORDING') { $cur.Add([pscustomobject]@{ k = 'w'; v = $w }) }
        }
    }
    , $sessions.ToArray()
}
$script:Mf41Edges = @{
    start = @('starting', 'refused'); starting = @('encoder-init', 'source-lost', 'stopping', 'refused', 'ended')
    'encoder-init' = @('recording', 'source-lost', 'stopping', 'refused', 'ended'); recording = @('source-lost', 'stopping', 'ended')
    'source-lost' = @('recording', 'encoder-init', 'starting', 'stopping', 'ended'); stopping = @('ended'); refused = @(); ended = @()
}
function Test-Mf41Lifecycle([string]$Id, $fa) {
    $sess = Get-Mf41Sessions $fa.events
    if (@($sess).Count -eq 0) { Add-MfVerdict "$Id/lifecycle-transitions" 'FAIL' 'no session in the event log (no start request)'; return }
    $badT = @(); $badR = @(); $badO = @(); $badP = @(); $n = 0
    foreach ($items in $sess) {
        $n++; $items = @($items)
        $prev = 'start'; $first = @{}; $everInit = $false; $lost = $false; $lastState = $null
        for ($i = 0; $i -lt $items.Count; $i++) {
            $it = $items[$i]
            if ($it.k -eq 'w') {
                if (-not $first.ContainsKey($it.v)) { $first[$it.v] = $i }
                if ($it.v -eq 'STATE active') { $lost = $false }
                continue
            }
            $st = $it.v
            if (-not ($script:Mf41Edges.ContainsKey($prev) -and $script:Mf41Edges[$prev] -contains $st)) { $badT += "s$n $prev>$st" }
            if ($st -eq 'encoder-init') {
                $everInit = $true
                if (-not $first.ContainsKey('CAPTURING')) { $badO += "s$n encoder-init without a CAPTURING line" }
            }
            if ($st -eq 'source-lost') { $lost = $true }
            if ($st -eq 'recording') {
                if (-not $first.ContainsKey('__rec')) {
                    $first['__rec'] = $i
                    if (-not $everInit -or $prev -notin 'encoder-init', 'source-lost') { $badR += "s$n first recording after '$prev' (encoder-init seen: $everInit)" }
                }
                if ($lost) { $badO += "s$n recording after source-lost without STATE active" }
                if (-not $first.ContainsKey('RECORDING') -or -not $first.ContainsKey('ENCODER-READY')) { $badP += "s$n recording without ENCODER-READY/RECORDING lines before it" }
            }
            $prev = $st; $lastState = $st
        }
        if ($lastState -notin 'ended', 'refused') { $badT += "s$n ends in '$lastState'" }
        $rank = @{ 'CAPTURING' = 1; 'ENCODER-INIT' = 2; 'ENCODER-READY' = 3; 'RECORDING' = 4 }
        $present = @($rank.Keys | Where-Object { $first.ContainsKey($_) } | Sort-Object { $rank[$_] })
        for ($k = 1; $k -lt $present.Count; $k++) { if ($first[$present[$k]] -lt $first[$present[$k - 1]]) { $badO += "s$n $($present[$k]) before $($present[$k - 1])" } }
    }
    Add-MfCheck "$Id/lifecycle-transitions" ($badT.Count -eq 0) "sessions $n; illegal: [$($badT -join '; ')]"
    Add-MfCheck "$Id/lifecycle-encoder-init-required" ($badR.Count -eq 0) "sessions $n; violations: [$($badR -join '; ')]"
    Add-MfCheck "$Id/lifecycle-worker-order" ($badO.Count -eq 0) "sessions $n; violations: [$($badO -join '; ')]"
    Add-MfCheck "$Id/lifecycle-no-premature-recording" ($badP.Count -eq 0) "sessions $n; violations: [$($badP -join '; ')]"
}
function Get-Mf34UiStates($fa) { @(@($fa.events) | Where-Object { $_.event -eq 'ui-state' } | ForEach-Object { $_.state }) }
function Test-Mf34Pick([string]$Id, $fa, $sc, [int]$RecS) {
    if (-not $fa) { Add-MfVerdict "$Id/result" 'NOT RUN' 'the scenario did not run'; return }
    if ($fa.error) {
        if ("$($fa.error)".StartsWith('PRODUCT:')) { Add-MfVerdict "$Id/result" 'FAIL' "$($fa.error)" } else { Add-MfVerdict "$Id/result" 'BLOCKED' "the scenario could not be carried out: $($fa.error)" }
        return
    }
    Test-Mf34Common $Id $fa
    if ($sc.kind -in 'record', 'repeat', 'resume', 'gone', 'cancel', 'cancelhung', 'langprep', 'encerr', 'lossprep', 'stale') { Test-Mf41Lifecycle $Id $fa }
    $seq = (Get-Mf34UiStates $fa) -join '>'
    $runs = @($fa.runs)
    $names = @(@($fa.events) | ForEach-Object { $_.event })
    $lo = 30 * ($RecS - 2); $hi = 30 * ($RecS + 3)
    if ($sc.covered) { Add-MfCheck "$Id/occlusion" ($fa.other_above_target -eq $true -and $fa.rects_equal -eq $true) "the other test window above the chosen one: $($fa.other_above_target); same rectangle: $($fa.rects_equal)" }
    if ($sc.sameTitles) { Add-MfCheck "$Id/same-titles" ($fa.same_titles -eq $true -and @($fa.listed_ids).Count -eq 2) "both windows of the process listed with the same title: $($fa.same_titles)" }
    switch ($sc.kind) {
        { $_ -in 'record', 'repeat' } {
            $n = if ($sc.kind -eq 'repeat') { 3 } else { 1 }
            $one = 'starting>encoder-init>recording>stopping>ended'
            $want = (@(1..$n | ForEach-Object { $one })) -join '>'
            Add-MfCheck "$Id/states" ($seq -eq $want) "ui-states $seq"
            Add-MfCheck "$Id/sessions" ($runs.Count -eq $n -and @($runs | Where-Object { $_.end_reason -eq 'UserRequest' -and $_.worker_exit -eq 0 }).Count -eq $n) "recordings $($runs.Count) (expected $n); end reasons [$(@($runs | ForEach-Object { "$($_.end_reason)/$($_.worker_exit)" }) -join ', ')]"
            $k = 0; foreach ($r in $runs) { $k++; Test-Mf34File "$Id/rec$k" $r $sc.target $lo $hi -Integrity }
            if ($sc.refresh) {
                $iCap = -1; $iRef = -1; $iStop = [array]::IndexOf([object[]]$names, 'stop-requested'); $refList = $null
                $ev = @($fa.events)
                for ($i = 0; $i -lt $ev.Count; $i++) {
                    if ($iCap -lt 0 -and $ev[$i].event -eq 'worker' -and "$($ev[$i].line)".StartsWith('CAPTURING')) { $iCap = $i }
                    if ($ev[$i].event -eq 'refresh') { $iRef = $i }
                    if ($iRef -ge 0 -and $i -gt $iRef -and $null -eq $refList -and $ev[$i].event -eq 'list') { $refList = $ev[$i] }
                }
                Add-MfCheck "$Id/refresh-during-session" ($iCap -ge 0 -and $iRef -gt $iCap -and $iRef -lt $iStop -and $refList -and [int]$refList.entries -eq @($fa.own_hwnds_hex).Count) "first picture at event $iCap, refresh at $iRef, stop at $iStop, entries after the refresh $($refList.entries)"
            }
            if ($sc.kind -eq 'repeat') {
                $hb = $fa.res_before; $ha = $fa.res_after
                $okRes = $hb -and $ha -and ($ha.handles - $hb.handles) -le 32 -and ($ha.private_mib - $hb.private_mib) -le 32
                Add-MfCheck "$Id/resources" $okRes "library handles $($hb.handles) -> $($ha.handles) (limit +32), private $($hb.private_mib) -> $($ha.private_mib) MiB (limit +32)"
            }
        }
        'stale' {
            Add-MfCheck "$Id/refused" ($seq -eq 'refused' -and $fa.refused_text_stale -eq $true -and $names -contains 'stale-selection' -and $fa.worker_started_count -eq 0 -and $fa.rec_folders -eq 0) "ui-states '$seq'; stale text $($fa.refused_text_stale); workers started $($fa.worker_started_count); recording folders $($fa.rec_folders)"
        }
        'hidden' {
            Add-MfCheck "$Id/not-startable" ($fa.target_marked_unavailable -eq $true -and $fa.start_enabled_after_select -eq $false -and $fa.worker_started_count -eq 0 -and $fa.rec_folders -eq 0 -and $seq -eq '') "listed as unavailable $($fa.target_marked_unavailable); start enabled after the selection $($fa.start_enabled_after_select); workers started $($fa.worker_started_count); recording folders $($fa.rec_folders); ui-states '$seq'"
        }
        'outscope' {
            $outside = @($fa.outside_hwnds_hex); $listedOut = @($outside | Where-Object { $_ -in @($fa.listed_ids) })
            $ok = $outside.Count -gt 0 -and $listedOut.Count -eq 0 -and $fa.outside_visible -eq $true -and $fa.outside_minimised -eq $false -and $fa.worker_started_count -eq 0 -and $fa.rec_folders -eq 0 -and $seq -eq ''
            Add-MfCheck "$Id/outside-not-listed" $ok "outside the scope [$($outside -join ',')], of them listed [$($listedOut -join ',')]; outside window visible $($fa.outside_visible), minimised $($fa.outside_minimised); workers started $($fa.worker_started_count); recording folders $($fa.rec_folders); ui-states '$seq'"
        }
        'resume' {
            Add-MfCheck "$Id/states" ($seq -eq 'starting>encoder-init>recording>source-lost>recording>stopping>ended') "ui-states $seq"
            Add-MfCheck "$Id/session" ($runs.Count -eq 1 -and $runs[0].end_reason -eq 'UserRequest' -and $runs[0].worker_exit -eq 0) "end $($runs[0].end_reason), worker exit $($runs[0].worker_exit)"
            if ($runs.Count -ge 1) {
                Test-Mf34File "$Id/rec1" $runs[0] $sc.target 60 (30 * 40)
                $off = Get-Mf34Offsets $runs[0] $sc.target
                $first = ($off | Measure-Object -Minimum).Minimum; $last = ($off | Measure-Object -Maximum).Maximum
                $needLast = 30 * ($sc.stopAt / 1000 - 2)
                Add-MfCheck "$Id/resumed" ($null -ne $first -and $first -lt 30 * ($sc.lossAt / 1000) -and $last -ge $needLast) "pictures $first .. $last of the window's clock (before the loss < $(30 * $sc.lossAt / 1000), after the restore >= $needLast)"
            }
        }
        'cancel' {
            $ev = @($fa.events); $endEv = @($ev | Where-Object { $_.event -eq 'ended' } | Select-Object -First 1)
            $reqEv = @($ev | Where-Object { $_.event -eq 'stop-requested' } | Select-Object -First 1)
            $recLine = @($ev | Where-Object { $_.event -eq 'worker' -and (("$($_.line)" -split ' ', 2)[0] -eq 'RECORDING') }).Count
            Add-MfCheck "$Id/states" ($seq -eq 'starting>encoder-init>stopping>ended') "ui-states $seq (injected slow start; the stop is pressed in encoder-init)"
            Add-MfCheck "$Id/cancelled" ($fa.stop_invoked -eq $true -and $recLine -eq 0 -and @($fa.ui_samples | Where-Object { $_.state -eq 'recording' }).Count -eq 0 -and $endEv.Count -eq 1 -and $endEv[0].reason -eq 'UserRequest' -and $fa.ended_text_cancelled -eq $true) "stop pressed $($fa.stop_invoked); RECORDING lines $recLine; end reason $(if ($endEv.Count) { $endEv[0].reason }); end text is the cancelled text: $($fa.ended_text_cancelled)"
            $dt = if ($endEv.Count -and $reqEv.Count) { [double]$endEv[0].t_ms - [double]$reqEv[0].t_ms } else { $null }
            Add-MfCheck "$Id/bounded" (Test-MfLe $dt 8000) "stop request -> ended $dt ms (limit 8000, developer criterion of Task 041)"
        }
        'cancelhung' {
            $ev = @($fa.events); $endEv = @($ev | Where-Object { $_.event -eq 'ended' } | Select-Object -First 1)
            $reqEv = @($ev | Where-Object { $_.event -eq 'stop-requested' } | Select-Object -First 1)
            $recLine = @($ev | Where-Object { $_.event -eq 'worker' -and (("$($_.line)" -split ' ', 2)[0] -eq 'RECORDING') }).Count
            $why = if ($endEv.Count) { "$($endEv[0].reason)" } else { '' }
            $textOk = ($why -eq 'UserRequest' -and $fa.ended_text_cancelled -eq $true) -or ($why -eq 'Fault' -and $fa.ended_text_error -eq $true -and $fa.ended_text_cancelled -ne $true)
            Add-MfCheck "$Id/states" ($seq -eq 'starting>encoder-init>stopping>ended') "ui-states $seq (injected: the encoder never reads; the stop is pressed in encoder-init)"
            Add-MfCheck "$Id/cancelled" ($fa.stop_invoked -eq $true -and $recLine -eq 0 -and @($fa.ui_samples | Where-Object { $_.state -eq 'recording' }).Count -eq 0 -and $textOk -and $fa.ended_text_user -ne $true) "stop pressed $($fa.stop_invoked); RECORDING lines $recLine; end reason '$why'; text matches the reason: $textOk; text says finished by the user: $($fa.ended_text_user)"
            $dt = if ($endEv.Count -and $reqEv.Count) { [double]$endEv[0].t_ms - [double]$reqEv[0].t_ms } else { $null }
            Add-MfCheck "$Id/bounded" (Test-MfLe $dt 8000) "stop request -> ended $dt ms (limit 8000, developer criterion of Task 041)"
        }
        'langprep' {
            $ev = @($fa.events); $endEv = @($ev | Where-Object { $_.event -eq 'ended' } | Select-Object -First 1)
            $reqEv = @($ev | Where-Object { $_.event -eq 'stop-requested' } | Select-Object -First 1)
            $recLine = @($ev | Where-Object { $_.event -eq 'worker' -and (("$($_.line)" -split ' ', 2)[0] -eq 'RECORDING') }).Count
            $iInit = Find-Mf41Index $ev { param($q) $q.event -eq 'ui-state' -and $q.state -eq 'encoder-init' }
            $iLang = Find-Mf41Index $ev { param($q) $q.event -eq 'language' -and $q.origin -eq 'user' -and "$($q.lang)" -eq "$($fa.lang_to)" }
            $iStop = Find-Mf41Index $ev { param($q) $q.event -eq 'stop-requested' }
            Add-MfCheck "$Id/states" ($seq -eq 'starting>encoder-init>stopping>ended') "ui-states $seq (the language change creates no state; injected preparation)"
            Add-MfCheck "$Id/language-switch" ($iInit -ge 0 -and $iLang -gt $iInit -and $iStop -gt $iLang -and $fa.status_after_switch_key -eq 'encoder-init' -and $fa.status_matches_old_language -eq $false -and $fa.worker_started_count -eq 1 -and $recLine -eq 0) "order encoder-init $iInit < language($($fa.lang_from)->$($fa.lang_to)) $iLang < stop $iStop; status after the switch is encoder-init in the new language: $($fa.status_after_switch_key); still the old text: $($fa.status_matches_old_language); workers started $($fa.worker_started_count); RECORDING lines $recLine"
            $dt = if ($endEv.Count -and $reqEv.Count) { [double]$endEv[0].t_ms - [double]$reqEv[0].t_ms } else { $null }
            Add-MfCheck "$Id/bounded" (Test-MfLe $dt 8000) "stop request -> ended $dt ms (limit 8000, developer criterion of Task 041)"
        }
        'encerr' {
            $ev = @($fa.events); $endEv = @($ev | Where-Object { $_.event -eq 'ended' } | Select-Object -First 1)
            $recLine = @($ev | Where-Object { $_.event -eq 'worker' -and (("$($_.line)" -split ' ', 2)[0] -eq 'RECORDING') }).Count
            $last = ($seq -split '>')[-1]
            Add-MfCheck "$Id/error-ends" ($seq -notlike '*recording*' -and $recLine -eq 0 -and $names -notcontains 'stop-requested' -and $last -in 'ended', 'refused' -and -not ($endEv.Count -and $endEv[0].reason -eq 'UserRequest') -and ($last -eq 'refused' -or $fa.ended_text_error -eq $true)) "ui-states $seq; RECORDING lines $recLine; stop requested $($names -contains 'stop-requested'); end reason $(if ($endEv.Count) { $endEv[0].reason } else { '(none: refused)' })"
        }
        'lossprep' {
            $ev = @($fa.events); $endEv = @($ev | Where-Object { $_.event -eq 'ended' } | Select-Object -First 1)
            Add-MfCheck "$Id/states" ($seq -eq 'starting>encoder-init>source-lost>ended' -and $fa.target_ended_in_prep -eq $true -and $names -notcontains 'stop-requested' -and $endEv.Count -eq 1 -and $endEv[0].reason -eq 'SourceGone') "ui-states $seq; the window's process ended in encoder-init: $($fa.target_ended_in_prep); end reason $(if ($endEv.Count) { $endEv[0].reason }); stop requested $($names -contains 'stop-requested')"
        }
        'gone' {
            Add-MfCheck "$Id/states" ($seq -eq 'starting>encoder-init>recording>source-lost>ended' -and $names -notcontains 'stop-requested') "ui-states $seq; stop requested: $($names -contains 'stop-requested')"
            Add-MfCheck "$Id/session" ($runs.Count -eq 1 -and $runs[0].end_reason -eq 'SourceGone') "end $($runs[0].end_reason), worker exit $($runs[0].worker_exit)"
            if ($runs.Count -ge 1) {
                Test-Mf34File "$Id/rec1" $runs[0] $sc.target 60 (30 * 40)
                $off = Get-Mf34Offsets $runs[0] $sc.target
                $last = ($off | Measure-Object -Maximum).Maximum
                $ev = @($fa.events)
                $tLost = @($ev | Where-Object { $_.event -eq 'worker' -and $_.line -eq 'STATE lost' } | Select-Object -First 1 | ForEach-Object { [double]$_.t_ms })
                $tEnd = @($ev | Where-Object { $_.event -eq 'ended' } | Select-Object -First 1 | ForEach-Object { [double]$_.t_ms })
                $dt = if ($tLost.Count -and $tEnd.Count) { $tEnd[0] - $tLost[0] } else { $null }
                $maxLast = 30 * ($sc.lossAt / 1000 + 1)
                Add-MfCheck "$Id/nothing-after-loss" ($null -ne $last -and $last -le $maxLast -and $null -ne $dt -and $dt -ge 4500 -and $dt -le 9000) "last picture $last (limit $maxLast); loss -> end $dt ms (4500..9000: grace 5000 ms honoured, then the end)"
            }
        }
    }
}
function Test-Mf34Neg([string]$Id, $fa, $sc) {
    if (-not $fa) { Add-MfVerdict "$Id/result" 'NOT RUN' 'the scenario did not run'; return }
    if ($fa.error) { Add-MfVerdict "$Id/result" 'BLOCKED' "no facts: $($fa.error)"; return }
    $lines = @($fa.lines)
    if ($sc.exit -eq 0) {
        Add-MfCheck "$Id/recorded" ($fa.exit -eq 0 -and $fa.run -and $fa.run.file_exists) "exit $($fa.exit); file $($fa.run.file_exists)"
        if ($fa.run) { Test-Mf34File "$Id/rec" $fa.run 'A' 30 (30 * 6) }
        return
    }
    $ref = @($lines | Where-Object { $_ -like 'REFUSED *' })
    $stageOk = if ($sc.stage) { @($ref | Where-Object { $_.StartsWith($sc.stage) -and $_.Contains($sc.text) }).Count -eq 1 } else { $ref.Count -eq 0 -and "$($fa.stderr)".Contains($sc.text) }
    $started = @($lines | Where-Object { $_ -like 'STARTED *' -or $_ -like 'CAPTURING*' -or $_ -like 'AUTHORIZED *' })
    Add-MfCheck "$Id/refused" ($fa.exit -eq $sc.exit -and $stageOk -and $started.Count -eq 0 -and $fa.out_files -eq 0) "exit $($fa.exit) (expected $($sc.exit)); refusal [$($ref -join ' | ')] stderr [$("$($fa.stderr)".Trim())]; authorise/start/capture lines $($started.Count); files in the output folder $($fa.out_files)"
}
# ------------------------------------------------------------------ the evaluator of CAP-28-I, copied UNCHANGED from scripts/measure-task033-source.ps1 (itself unchanged from Task 028)
function Test-Mf28Local([string]$Id, $r, [int]$Fps, [int]$Seconds, [int]$ExpW, [int]$ExpH) {
    $j = $r.json
    if (-not $j -or -not $j.worker -or -not $j.file) { Add-MfVerdict "$Id/result" 'FAIL' "the driver produced no complete result (exit $($r.exit))"; return }
    $w = $j.worker; $f = $j.file; $exp = $Fps * $Seconds
    Add-MfCheck "$Id/exit" ($r.exit -eq 0 -and $j.worker_exit -eq 0 -and $w.finalized -and $w.complete -and $w.stop_reason -eq 'UserRequest') "driver $($r.exit), worker $($j.worker_exit), finalized=$($w.finalized), complete=$($w.complete), stop=$($w.stop_reason), fault=$($w.fault)"
    Add-MfCheck "$Id/frames" ($w.frames_written -eq $exp -and $w.frames_planned -eq $exp -and $f.frames -eq $exp) "written $($w.frames_written), planned $($w.frames_planned), in the file $($f.frames), expected $exp"
    Add-MfCheck "$Id/file" ($f.codec -eq 'h264' -and $f.width -eq $ExpW -and $f.height -eq $ExpH -and (Test-MfLe $f.pts_max_deviation_ms 1.0) -and [math]::Abs($f.duration_s - $Seconds) -le 0.05) "codec $($f.codec), $($f.width)x$($f.height), pts spacing deviation max $($f.pts_max_deviation_ms) ms, duration $($f.duration_s) s"
    $mp = $f.media_core_probe
    Add-MfCheck "$Id/media-core" ($mp.ok -and $mp.state -eq 'Complete' -and $mp.codec -eq 'h264' -and $mp.w -eq $ExpW -and $mp.h -eq $ExpH -and [math]::Abs($mp.duration_ms - $Seconds * 1000) -le 50) "metadata probe of MomentForge: ok=$($mp.ok) state=$($mp.state) $($mp.codec) $($mp.w)x$($mp.h) $($mp.duration_ms) ms"
    Add-MfCheck "$Id/content" ($f.unreadable_pictures -eq 0 -and $f.backwards -eq 0) "unreadable pictures (the local numbers could not be read back after lossy coding) $($f.unreadable_pictures), backwards $($f.backwards)"
    Add-MfCheck "$Id/accounting" (($w.frames_written - $w.frames_duplicated) -eq ($w.frames_offered - $w.frames_dropped_in_queue)) "written $($w.frames_written) - repeated $($w.frames_duplicated) = offered $($w.frames_offered) - dropped in the queue $($w.frames_dropped_in_queue)"
    $sum = $w.frames_offered + $w.frames_superseded + $w.frames_identical_merged + $w.warmup_discarded + $w.frames_pending_at_end + $w.frames_refused
    $srcSide = $w.feed_dropped_at_source + $w.feed_wrong_size + $w.feed_discarded_while_lost
    $inflight = $w.feed_delivered - $sum - $srcSide
    Add-MfCheck "$Id/delivery-identity" ($inflight -ge 0 -and $inflight -le 7) "delivered by the capture callback $($w.feed_delivered) = recorder side $sum + source side $srcSide + in flight $inflight (0..7)"
    $span = [double]$f.span_ids; $absent = $span - [double]$f.distinct_after_slot0
    $absentPct = if ($span -gt 0) { [math]::Round(100 * $absent / $span, 3) } else { $null }
    $repPct = if ($f.frames -gt 0) { [math]::Round(100 * [double]$f.repeated_pictures / [double]$f.frames, 3) } else { $null }
    Add-MfCheck "$Id/not-frozen" ($null -ne $f.distinct_ids -and $f.distinct_ids -ge (0.5 * $exp)) "different pictures in the file: $($f.distinct_ids) of $exp output frames (the old behaviour recorded 2)"
    Add-MfCheck "$Id/absent-pictures" (Test-MfLe $absentPct 0.5) "pictures of the covered span ($($f.span_ids) numbers) absent from the file: $absent ($absentPct %, limit 0.5 %)"
    Add-MfCheck "$Id/repeats" (Test-MfLe $repPct 0.5) "repeated outputs $($f.repeated_pictures) ($repPct %, limit 0.5 %)"
    Add-MfCheck "$Id/longest-runs" ((Test-MfLe $f.file_longest_repeat_run 2) -and (Test-MfLe $f.file_longest_missing_run 2)) "longest run of repeated outputs $($f.file_longest_repeat_run), of skipped picture numbers $($f.file_longest_missing_run) (limit 2)"
    Add-MfCheck "$Id/arming" (Test-MfLe $w.arm_ms 3000) "capture start -> encoder ready: $($w.arm_ms) ms (limit 3000 ms)"
    Add-MfCheck "$Id/exact-comparison-used" ($w.dedup_compares -gt 0 -and $w.dedup_collisions -gt 0) "exact comparisons $($w.dedup_compares), collisions of the sparse fingerprint (different pictures it cannot tell apart) $($w.dedup_collisions): the case the old method discarded"
    Add-MfVerdict "$Id/cost" 'N/A' "reported: comparisons $($w.dedup_compares) took $([math]::Round($w.dedup_compare_us_sum / 1000)) ms wall (max $($w.dedup_compare_us_max) us), $($w.dedup_retain_copies) copies of the taken picture $([math]::Round($w.dedup_retain_us_sum / 1000)) ms (max $($w.dedup_retain_us_max) us), retained buffer $($w.dedup_retained_bytes) bytes; merged repeats $($w.frames_identical_merged); thinned $($w.frames_superseded)"
    Add-MfCheck "$Id/no-leftover" ($r.pipeline_processes_left_running -eq 0) "worker/encoder/window processes still running after the driver ended: $($r.pipeline_processes_left_running)"
}
function Get-MfProp($o, [string]$Name) { if ($o -and $o.PSObject.Properties[$Name]) { $o.$Name } else { $null } }
function Invoke-Mf34Evaluate($doc) {
    $parts = switch ($doc.part) { 'all' { 'picker', 'neg', 'reg', 'av' } 'ui' { 'picker', 'neg', 'reg' } default { @($doc.part) } }
    $only = @($doc.parameters.only)
    $sel = { param($id) $only.Count -eq 0 -or $only -contains $id }
    $rs = [int]$doc.parameters.rec_seconds
    if ($parts -contains 'picker') { foreach ($sc in $pickRuns) { if (& $sel $sc.id) { Test-Mf34Pick $sc.id (Get-MfProp $doc.picker $sc.id) $sc $rs } } }
    if ($parts -contains 'neg') { foreach ($sc in $negRuns) { if (& $sel $sc.id) { Test-Mf34Neg $sc.id (Get-MfProp $doc.neg $sc.id) $sc } } }
    if ($parts -contains 'reg' -and $only.Count -eq 0) {
        foreach ($i in 1..([int]$doc.parameters.reg_runs)) {
            $r = Get-MfProp $doc.reg "reg34i-$i"
            if ($r) { Test-Mf28Local "REG-34-I/reg34i-$i" $r 60 ([int]$doc.parameters.reg_seconds) 1920 1080 } else { Add-MfVerdict "REG-34-I/reg34i-$i" 'NOT RUN' 'the run did not happen' }
        }
    }
    if ($parts -contains 'av' -and $only.Count -eq 0) {
        foreach ($a in $avRuns) {
            $r = Get-MfProp $doc.av $a.id
            if (-not $r) { Add-MfVerdict "REG-34-AV/$($a.id)" 'NOT RUN' 'the run did not happen'; continue }
            if (-not $r.result) { Add-MfVerdict "REG-34-AV/$($a.id)" 'BLOCKED' "no RESULT from the driver (exit $($r.exit))"; continue }
            $failed = @($r.result.checks | Where-Object { $_.status -ne 'PASS' } | ForEach-Object { "$($_.check): $($_.status) $($_.detail)" })
            $ok = $r.result.verdict -eq 'PASS' -and $failed.Count -eq 0 -and $r.exit -eq 0 -and @($r.result.checks).Count -gt 0
            $st = if ($ok) { 'PASS' } elseif ($r.result.verdict -in 'BLOCKED', 'NOT RUN') { 'BLOCKED' } else { 'FAIL' }
            Add-MfVerdict "REG-34-AV/$($a.id)" $st $(if ($failed.Count) { $failed -join '; ' } else { "verdict $($r.result.verdict), $(@($r.result.checks).Count) checks of the driver, exit $($r.exit), $($r.wall_s) s" })
        }
    }
}

# ------------------------------------------------------------------ self-test of the evaluators
if ($SelfTest) {
    $orig = Get-Content -LiteralPath $SelfTestFrom -Raw | ConvertFrom-Json -Depth 40
    $cases = New-Object System.Collections.Generic.List[object]
    function Copy-MfDoc { $orig | ConvertTo-Json -Depth 40 | ConvertFrom-Json -Depth 40 }
    function Add-MfCase([string]$Name, [string]$ExpectId, $d) {
        $verdicts.Clear(); Invoke-Mf34Evaluate $d
        $bad = @($verdicts | Where-Object { $_.status -ne 'PASS' -and $_.status -ne 'N/A' })
        if (-not $ExpectId) {
            $cases.Add([pscustomobject]@{ case = $Name; expected = 'PASS'; got = $(if ($bad.Count) { 'FAIL' } else { 'PASS' }); ok = ($bad.Count -eq 0); detail = (@($bad | Select-Object -First 3 | ForEach-Object { $_.id }) -join ', ') })
        } else {
            $hit = @($bad | Where-Object { $_.id -eq $ExpectId -and $_.status -eq 'FAIL' }).Count -gt 0
            $cases.Add([pscustomobject]@{ case = $Name; expected = "FAIL $ExpectId"; got = $(if ($hit) { 'caught' } else { 'missed' }); ok = $hit; detail = (@($bad | Select-Object -First 3 | ForEach-Object { $_.id }) -join ', ') })
        }
    }
    function Set-MfRun($x, [int64]$First, [int]$Count) { $x.runs = @(, @($First, $Count)) }
    # v3 helpers: edit the stored event log of one scenario
    function Edit-MfEvents($x, [scriptblock]$f) { $e = [System.Collections.ArrayList]@($x.events); & $f $e; $x.events = $e.ToArray() }
    function Find-MfEv($e, [scriptblock]$p) { for ($i = 0; $i -lt $e.Count; $i++) { if (& $p $e[$i]) { return $i } }; -1 }
    function Move-MfEvAfter($x, [scriptblock]$what, [scriptblock]$after) { Edit-MfEvents $x { param($e) $i = Find-MfEv $e $what; $o = $e[$i]; $e.RemoveAt($i); $j = Find-MfEv $e $after; $e.Insert($j + 1, $o) } }
    function Add-MfEvAfter($x, [scriptblock]$after, $obj) { Edit-MfEvents $x { param($e) $j = Find-MfEv $e $after; $e.Insert($j + 1, $obj) } }
    $isW = { param($w) { param($q) $q.event -eq 'worker' -and "$($q.line)".StartsWith($w) }.GetNewClosure() }
    $isS = { param($st) { param($q) $q.event -eq 'ui-state' -and $q.state -eq $st }.GetNewClosure() }
    Add-MfCase 'original' '' (Copy-MfDoc)
    $A0 = 0x10000000; $B0 = 0x20000000
    $mut = @(
        @{ n = 'A: one frame of the other window'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/only-chosen'; f = { param($x) $r = $x.runs[0]; $c = [int]$r.runs[0][1]; $r.runs = @(@([int64]$r.runs[0][0], ($c - 1)), @(($B0 + 5), 1)) } }
        @{ n = 'B: the other entry recorded'; p = 'PICK-34-B'; e = 'PICK-34-B/rec1/only-chosen'; f = { param($x) $r = $x.runs[0]; $c = 0; foreach ($q in $r.runs) { $c += [int]$q[1] }; Set-MfRun $r ($A0 + 100) $c } }
        @{ n = 'SAME: the first window of the process recorded'; p = 'PICK-34-SAME'; e = 'PICK-34-SAME/rec1/only-chosen'; f = { param($x) $r = $x.runs[0]; $c = 0; foreach ($q in $r.runs) { $c += [int]$q[1] }; Set-MfRun $r ($A0 + 100) $c } }
        @{ n = 'A: a number in a gap between bands (foreign)'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/only-chosen'; f = { param($x) $r = $x.runs[0]; $c = [int]$r.runs[0][1]; $r.runs = @(@([int64]$r.runs[0][0], ($c - 1)), @(($A0 + 0x00500000), 1)) } }
        @{ n = 'A: unreadable pictures'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/only-chosen'; f = { param($x) $r = $x.runs[0]; $c = [int]$r.runs[0][1]; $r.runs = @(@([int64]$r.runs[0][0], ($c - 2)), @($null, 2)) } }
        @{ n = 'A: recording shown before the first picture'; p = 'PICK-34-A'; e = 'PICK-34-A/ui-state'; f = { param($x) $e = [System.Collections.ArrayList]@($x.events); $i = [array]::FindIndex([object[]]$e.ToArray(), [Predicate[object]] { param($q) $q.event -eq 'worker-started' }); $e.Insert($i + 1, [pscustomobject]@{ event = 'ui-state'; state = 'recording' }); $x.events = $e.ToArray() } }
        @{ n = 'REPEAT: recording before CAPTURING in session 3'; p = 'PICK-34-REPEAT'; e = 'PICK-34-REPEAT/ui-state'; f = { param($x) $e = [System.Collections.ArrayList]@($x.events); $i = [array]::FindLastIndex([object[]]$e.ToArray(), [Predicate[object]] { param($q) $q.event -eq 'worker-started' }); $e.Insert($i + 1, [pscustomobject]@{ event = 'ui-state'; state = 'recording' }); $x.events = $e.ToArray() } }
        @{ n = 'MIN-SHORT: recording after the loss without STATE active'; p = 'PICK-34-MIN-SHORT'; e = 'PICK-34-MIN-SHORT/ui-state'; f = { param($x) $x.events = @($x.events | Where-Object { -not ($_.event -eq 'worker' -and $_.line -eq 'STATE active') }) } }
        @{ n = 'A: UIA saw Nagrywanie without CAPTURING'; p = 'PICK-34-A'; e = 'PICK-34-A/ui-state'; f = { param($x) $x.recording_sampled_without_capturing = $true } }
        @{ n = 'A: a worker ran right after the selection'; p = 'PICK-34-A'; e = 'PICK-34-A/no-start'; f = { param($x) $x.workers_after_select = 1 } }
        @{ n = 'A: start enabled without a selection'; p = 'PICK-34-A'; e = 'PICK-34-A/no-start'; f = { param($x) $x.start_enabled_before_select = $true } }
        @{ n = 'A: selection not shown'; p = 'PICK-34-A'; e = 'PICK-34-A/no-start'; f = { param($x) $x.selected_shown = $false } }
        @{ n = 'A: worker started before the start request'; p = 'PICK-34-A'; e = 'PICK-34-A/no-start'; f = { param($x) $e = [System.Collections.ArrayList]@($x.events); $e.Insert(0, [pscustomobject]@{ event = 'worker-started' }); $x.events = $e.ToArray() } }
        @{ n = 'A: a foreign window listed'; p = 'PICK-34-A'; e = 'PICK-34-A/list'; f = { param($x) $x.listed_ids = @($x.listed_ids) + 'DEAD' } }
        @{ n = 'A: an own window listed twice, another missing'; p = 'PICK-34-A'; e = 'PICK-34-A/list'; f = { param($x) $l = @($x.listed_ids); $x.listed_ids = @($l[0], $l[0]) } }
        @{ n = 'A: a title in a file'; p = 'PICK-34-A'; e = 'PICK-34-A/privacy'; f = { param($x) $x.titles_in_files = 1 } }
        @{ n = 'A: no event log'; p = 'PICK-34-A'; e = 'PICK-34-A/privacy'; f = { param($x) $x.event_lines = 0 } }
        @{ n = 'A: the library had to be killed'; p = 'PICK-34-A'; e = 'PICK-34-A/clean-exit'; f = { param($x) $x | Add-Member -Force -NotePropertyName library_killed -NotePropertyValue $true } }
        @{ n = 'A: a pipeline process left running'; p = 'PICK-34-A'; e = 'PICK-34-A/leftovers'; f = { param($x) $x.left_pipeline = 1 } }
        @{ n = 'A: the chosen window not covered'; p = 'PICK-34-A'; e = 'PICK-34-A/occlusion'; f = { param($x) $x.other_above_target = $false } }
        @{ n = 'A: frozen picture'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/not-frozen'; f = { param($x) $x.runs[0].analysis.distinct_ids = 2 } }
        @{ n = 'A: a run of 3 skipped numbers'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/integrity'; f = { param($x) $x.runs[0].analysis.file_longest_missing_run = 3 } }
        @{ n = 'A: the probe says Incomplete'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/integrity'; f = { param($x) $x.runs[0].analysis.media_core_probe.state = 'Incomplete' } }
        @{ n = 'A: too few frames'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/frames'; f = { param($x) $r = $x.runs[0]; Set-MfRun $r ([int64]$r.runs[0][0]) 100; $r.analysis.frames = 100 } }
        @{ n = 'RESIZE-like: file 800x450'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/frames'; f = { param($x) $x.runs[0].analysis.width = 800; $x.runs[0].analysis.height = 450 } }
        @{ n = 'A: the file is missing'; p = 'PICK-34-A'; e = 'PICK-34-A/rec1/file'; f = { param($x) $x.runs[0].file_exists = $false } }
        @{ n = 'A: refresh not during the session'; p = 'PICK-34-A'; e = 'PICK-34-A/refresh-during-session'; f = { param($x) $x.events = @($x.events | Where-Object { $_.event -ne 'refresh' }) } }
        @{ n = 'A: ended by the loss'; p = 'PICK-34-A'; e = 'PICK-34-A/sessions'; f = { param($x) $x.runs[0].end_reason = 'SourceGone' } }
        @{ n = 'A: a source-lost state'; p = 'PICK-34-A'; e = 'PICK-34-A/states'; f = { param($x) $e = [System.Collections.ArrayList]@($x.events); $i = [array]::FindIndex([object[]]$e.ToArray(), [Predicate[object]] { param($q) $q.event -eq 'stop-requested' }); $e.Insert($i, [pscustomobject]@{ event = 'ui-state'; state = 'source-lost' }); $x.events = $e.ToArray() } }
        @{ n = 'SAME: titles differ'; p = 'PICK-34-SAME'; e = 'PICK-34-SAME/same-titles'; f = { param($x) $x.same_titles = $false } }
        @{ n = 'REPEAT: one recording missing'; p = 'PICK-34-REPEAT'; e = 'PICK-34-REPEAT/sessions'; f = { param($x) $x.runs = @($x.runs | Select-Object -First 2) } }
        @{ n = 'REPEAT: handles grew by 100'; p = 'PICK-34-REPEAT'; e = 'PICK-34-REPEAT/resources'; f = { param($x) $x.res_after.handles = [int]$x.res_before.handles + 100 } }
        @{ n = 'STALE-CLOSE: a worker started'; p = 'PICK-34-STALE-CLOSE'; e = 'PICK-34-STALE-CLOSE/refused'; f = { param($x) $x.worker_started_count = 1 } }
        @{ n = 'STALE-CLOSE: no stale text'; p = 'PICK-34-STALE-CLOSE'; e = 'PICK-34-STALE-CLOSE/refused'; f = { param($x) $x.refused_text_stale = $false } }
        @{ n = 'STALE-RECREATE: no stale-selection event'; p = 'PICK-34-STALE-RECREATE'; e = 'PICK-34-STALE-RECREATE/refused'; f = { param($x) $x.events = @($x.events | Where-Object { $_.event -ne 'stale-selection' }) } }
        @{ n = 'HIDDEN: start enabled'; p = 'PICK-34-HIDDEN'; e = 'PICK-34-HIDDEN/not-startable'; f = { param($x) $x.start_enabled_after_select = $true } }
        @{ n = 'HIDDEN: not marked unavailable'; p = 'PICK-34-HIDDEN'; e = 'PICK-34-HIDDEN/not-startable'; f = { param($x) $x.target_marked_unavailable = $false } }
        @{ n = 'HIDDEN: an extra window of an own process listed'; p = 'PICK-34-HIDDEN'; e = 'PICK-34-HIDDEN/list'; f = { param($x) $x.listed_ids = @($x.listed_ids) + 'ABCDEF' } }
        @{ n = 'OUT-SCOPE: the window outside the scope listed'; p = 'PICK-37-OUT-SCOPE'; e = 'PICK-37-OUT-SCOPE/outside-not-listed'; f = { param($x) $x.listed_ids = @($x.listed_ids) + @($x.outside_hwnds_hex) } }
        @{ n = 'OUT-SCOPE: the window outside the scope listed (list)'; p = 'PICK-37-OUT-SCOPE'; e = 'PICK-37-OUT-SCOPE/list'; f = { param($x) $x.listed_ids = @($x.listed_ids) + @($x.outside_hwnds_hex) } }
        @{ n = 'OUT-SCOPE: the outside window was not visible (vacuous)'; p = 'PICK-37-OUT-SCOPE'; e = 'PICK-37-OUT-SCOPE/outside-not-listed'; f = { param($x) $x.outside_visible = $false } }
        @{ n = 'OUT-SCOPE: the outside window was minimised (vacuous)'; p = 'PICK-37-OUT-SCOPE'; e = 'PICK-37-OUT-SCOPE/outside-not-listed'; f = { param($x) $x.outside_minimised = $true } }
        @{ n = 'OUT-SCOPE: a worker started'; p = 'PICK-37-OUT-SCOPE'; e = 'PICK-37-OUT-SCOPE/outside-not-listed'; f = { param($x) $x.worker_started_count = 1 } }
        @{ n = 'OUT-SCOPE: a recording folder created'; p = 'PICK-37-OUT-SCOPE'; e = 'PICK-37-OUT-SCOPE/outside-not-listed'; f = { param($x) $x.rec_folders = 1 } }
        @{ n = 'OUT-SCOPE: no outside window recorded (vacuous)'; p = 'PICK-37-OUT-SCOPE'; e = 'PICK-37-OUT-SCOPE/outside-not-listed'; f = { param($x) $x.outside_hwnds_hex = @() } }
        @{ n = 'MIN-SHORT: no pictures after the restore (v2: the state is built directly - only pictures 0..399 of the window clock, all before the loss at 420)'; p = 'PICK-34-MIN-SHORT'; e = 'PICK-34-MIN-SHORT/resumed'; f = { param($x) $r = $x.runs[0]; Set-MfRun $r ($A0 + 0) 400 } }
        @{ n = 'RESIZE: ended by the loss'; p = 'PICK-34-RESIZE'; e = 'PICK-34-RESIZE/session'; f = { param($x) $x.runs[0].end_reason = 'SourceGone' } }
        @{ n = 'MIN-LONG: ended by the user'; p = 'PICK-34-MIN-LONG'; e = 'PICK-34-MIN-LONG/session'; f = { param($x) $x.runs[0].end_reason = 'UserRequest' } }
        @{ n = 'MIN-LONG: the restored window recorded'; p = 'PICK-34-MIN-LONG'; e = 'PICK-34-MIN-LONG/nothing-after-loss'; f = { param($x) $r = $x.runs[0]; $r.runs = @($r.runs) + , @(($A0 + 700), 10); $r.analysis.frames = [int]$r.analysis.frames + 10 } }
        @{ n = 'MIN-LONG: ended long after the grace'; p = 'PICK-34-MIN-LONG'; e = 'PICK-34-MIN-LONG/nothing-after-loss'; f = { param($x) foreach ($q in $x.events) { if ($q.event -eq 'ended') { $q.t_ms = [double]$q.t_ms + 20000 } } } }
        @{ n = 'CLOSE: a stop was requested'; p = 'PICK-34-CLOSE'; e = 'PICK-34-CLOSE/states'; f = { param($x) $x.events = @($x.events) + [pscustomobject]@{ event = 'stop-requested' } } }
        @{ n = 'RECREATE: a picture of the re-created window'; p = 'PICK-34-RECREATE'; e = 'PICK-34-RECREATE/rec1/only-chosen'; f = { param($x) $r = $x.runs[0]; $r.runs = @($r.runs) + , @(($A0 + 0x01000000 + 500), 1); $r.analysis.frames = [int]$r.analysis.frames + 1 } }
        @{ n = 'v3 A: encoder-init omitted (starting>recording)'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-encoder-init-required'; f = { param($x) Edit-MfEvents $x { param($e) $i = Find-MfEv $e (& $isS 'encoder-init'); $e.RemoveAt($i) } } }
        @{ n = 'v3 A: encoder-init omitted (exact sequence)'; p = 'PICK-34-A'; e = 'PICK-34-A/states'; f = { param($x) Edit-MfEvents $x { param($e) $i = Find-MfEv $e (& $isS 'encoder-init'); $e.RemoveAt($i) } } }
        @{ n = 'v3 A: recording before the RECORDING line (premature)'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-no-premature-recording'; f = { param($x) Move-MfEvAfter $x (& $isW 'RECORDING') (& $isS 'recording') } }
        @{ n = 'v3 A: recording before the RECORDING line (v2 criterion ui-state)'; p = 'PICK-34-A'; e = 'PICK-34-A/ui-state'; f = { param($x) Move-MfEvAfter $x (& $isW 'RECORDING') (& $isS 'recording') } }
        @{ n = 'v3 A: no ENCODER-READY line before recording'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-no-premature-recording'; f = { param($x) Edit-MfEvents $x { param($e) $i = Find-MfEv $e (& $isW 'ENCODER-READY'); $e.RemoveAt($i) } } }
        @{ n = 'v3 A: wrong order recording > encoder-init'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-transitions'; f = { param($x) Edit-MfEvents $x { param($e) foreach ($q in $e) { if ($q.event -eq 'ui-state') { if ($q.state -eq 'encoder-init') { $q.state = 'recording' } elseif ($q.state -eq 'recording') { $q.state = 'encoder-init' } } } } } }
        @{ n = 'v3 A: encoder-init shown before CAPTURING'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-worker-order'; f = { param($x) Move-MfEvAfter $x (& $isW 'CAPTURING') (& $isS 'encoder-init') } }
        @{ n = 'v3 A: worker lines out of order (RECORDING before ENCODER-READY)'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-worker-order'; f = { param($x) Edit-MfEvents $x { param($e) $i = Find-MfEv $e (& $isW 'ENCODER-READY'); $j = Find-MfEv $e (& $isW 'RECORDING'); $t = $e[$i].line; $e[$i].line = $e[$j].line; $e[$j].line = $t } } }
        @{ n = 'v3 A: recording after stopping'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-transitions'; f = { param($x) Add-MfEvAfter $x (& $isS 'stopping') ([pscustomobject]@{ event = 'ui-state'; state = 'recording'; t_ms = 1 }) } }
        @{ n = 'v3 A: a state after ended'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-transitions'; f = { param($x) Add-MfEvAfter $x (& $isS 'ended') ([pscustomobject]@{ event = 'ui-state'; state = 'starting'; t_ms = 1 }) } }
        @{ n = 'v3 A: the session does not end'; p = 'PICK-34-A'; e = 'PICK-34-A/lifecycle-transitions'; f = { param($x) Edit-MfEvents $x { param($e) $i = Find-MfEv $e (& $isS 'ended'); $e.RemoveAt($i) } } }
        @{ n = 'v3 MIN-SHORT: recording after the loss without STATE active (order)'; p = 'PICK-34-MIN-SHORT'; e = 'PICK-34-MIN-SHORT/lifecycle-worker-order'; f = { param($x) $x.events = @($x.events | Where-Object { -not ($_.event -eq 'worker' -and $_.line -eq 'STATE active') }) } }
        @{ n = 'v3 CANCEL: recording shown after encoder-init'; p = 'PICK-41-CANCEL'; e = 'PICK-41-CANCEL/states'; f = { param($x) Add-MfEvAfter $x (& $isS 'encoder-init') ([pscustomobject]@{ event = 'ui-state'; state = 'recording'; t_ms = 1 }) } }
        @{ n = 'v3 CANCEL: recording shown after encoder-init (premature)'; p = 'PICK-41-CANCEL'; e = 'PICK-41-CANCEL/lifecycle-no-premature-recording'; f = { param($x) Add-MfEvAfter $x (& $isS 'encoder-init') ([pscustomobject]@{ event = 'ui-state'; state = 'recording'; t_ms = 1 }) } }
        @{ n = 'v3 CANCEL: not shown as cancelled'; p = 'PICK-41-CANCEL'; e = 'PICK-41-CANCEL/cancelled'; f = { param($x) $x.ended_text_cancelled = $false } }
        @{ n = 'v3 CANCEL: a RECORDING line exists'; p = 'PICK-41-CANCEL'; e = 'PICK-41-CANCEL/cancelled'; f = { param($x) Add-MfEvAfter $x (& $isW 'ENCODER-INIT') ([pscustomobject]@{ event = 'worker'; line = 'RECORDING ms=1.0'; t_ms = 1 }) } }
        @{ n = 'v3 CANCEL: the cancel took 20 s longer'; p = 'PICK-41-CANCEL'; e = 'PICK-41-CANCEL/bounded'; f = { param($x) foreach ($q in $x.events) { if ($q.event -eq 'ended') { $q.t_ms = [double]$q.t_ms + 20000 } } } }
        @{ n = 'v3 CANCEL: the stop was never pressed'; p = 'PICK-41-CANCEL'; e = 'PICK-41-CANCEL/cancelled'; f = { param($x) $x.stop_invoked = $false } }
        @{ n = 'v3 CANCEL-NOREAD: text says finished by the user'; p = 'PICK-41-CANCEL-NOREAD'; e = 'PICK-41-CANCEL-NOREAD/cancelled'; f = { param($x) $x.ended_text_user = $true } }
        @{ n = 'v3 CANCEL-NOREAD: reason Fault with the cancelled text'; p = 'PICK-41-CANCEL-NOREAD'; e = 'PICK-41-CANCEL-NOREAD/cancelled'; f = { param($x) $x.ended_text_error = $false; $x.ended_text_cancelled = $true } }
        @{ n = 'v3 CANCEL-NOREAD: reason Fault, no error text'; p = 'PICK-41-CANCEL-NOREAD'; e = 'PICK-41-CANCEL-NOREAD/cancelled'; f = { param($x) $x.ended_text_error = $false; $x.ended_text_cancelled = $false } }
        @{ n = 'v3 CANCEL-NOREAD: recording shown'; p = 'PICK-41-CANCEL-NOREAD'; e = 'PICK-41-CANCEL-NOREAD/states'; f = { param($x) Add-MfEvAfter $x (& $isS 'encoder-init') ([pscustomobject]@{ event = 'ui-state'; state = 'recording'; t_ms = 1 }) } }
        @{ n = 'v3 CANCEL-NOREAD: the cancel took 15 s longer (15 s stall)'; p = 'PICK-41-CANCEL-NOREAD'; e = 'PICK-41-CANCEL-NOREAD/bounded'; f = { param($x) foreach ($q in $x.events) { if ($q.event -eq 'ended') { $q.t_ms = [double]$q.t_ms + 15000 } } } }
        @{ n = 'v3 LANG-PREP: no language event'; p = 'PICK-41-LANG-PREP'; e = 'PICK-41-LANG-PREP/language-switch'; f = { param($x) $x.events = @($x.events | Where-Object { $_.event -ne 'language' -or $_.origin -ne 'user' }) } }
        @{ n = 'v3 LANG-PREP: the status kept the old language'; p = 'PICK-41-LANG-PREP'; e = 'PICK-41-LANG-PREP/language-switch'; f = { param($x) $x.status_matches_old_language = $true } }
        @{ n = 'v3 LANG-PREP: the state changed with the language'; p = 'PICK-41-LANG-PREP'; e = 'PICK-41-LANG-PREP/states'; f = { param($x) Add-MfEvAfter $x (& $isS 'encoder-init') ([pscustomobject]@{ event = 'ui-state'; state = 'starting'; t_ms = 1 }) } }
        @{ n = 'v3 LANG-PREP: a second worker started'; p = 'PICK-41-LANG-PREP'; e = 'PICK-41-LANG-PREP/language-switch'; f = { param($x) $x.worker_started_count = 2 } }
        @{ n = 'v3 ENC-ERROR: ended as a user stop'; p = 'PICK-41-ENC-ERROR'; e = 'PICK-41-ENC-ERROR/error-ends'; f = { param($x) foreach ($q in $x.events) { if ($q.event -eq 'ended') { $q.reason = 'UserRequest' } } } }
        @{ n = 'v3 ENC-ERROR: shown as a finished recording with an error'; p = 'PICK-41-ENC-ERROR'; e = 'PICK-41-ENC-ERROR/error-ends'; f = { param($x) $x.ended_text_error = $false } }
        @{ n = 'v3 ENC-ERROR: recording shown'; p = 'PICK-41-ENC-ERROR'; e = 'PICK-41-ENC-ERROR/error-ends'; f = { param($x) Add-MfEvAfter $x (& $isS 'encoder-init') ([pscustomobject]@{ event = 'ui-state'; state = 'recording'; t_ms = 1 }) } }
        @{ n = 'v3 LOSS-PREP: recording shown'; p = 'PICK-41-LOSS-PREP'; e = 'PICK-41-LOSS-PREP/states'; f = { param($x) Add-MfEvAfter $x (& $isS 'source-lost') ([pscustomobject]@{ event = 'ui-state'; state = 'recording'; t_ms = 1 }) } }
        @{ n = 'v3 LOSS-PREP: recording after the loss without STATE active (order)'; p = 'PICK-41-LOSS-PREP'; e = 'PICK-41-LOSS-PREP/lifecycle-worker-order'; f = { param($x) Add-MfEvAfter $x (& $isS 'source-lost') ([pscustomobject]@{ event = 'ui-state'; state = 'recording'; t_ms = 1 }) } }
    )
    foreach ($m in $mut) {
        if (-not (Get-MfProp $orig.picker $m.p)) { $cases.Add([pscustomobject]@{ case = $m.n; expected = "FAIL $($m.e)"; got = 'BLOCKED'; ok = $false; detail = "$($m.p) not in the source" }); continue }
        $d = Copy-MfDoc; & $m.f $d.picker.($m.p); Add-MfCase $m.n $m.e $d
    }
    $negMut = @(
        @{ n = 'no-confirm: recorded (unauthorised source accepted)'; p = 'NEG-34-no-confirm'; f = { param($x) $x.exit = 0; $x.lines = @('AUTHORIZED policy=user-selected-window', 'STARTED pid=1 size=1280x720'); $x.out_files = 1 } }
        @{ n = 'other-confirm: authorised'; p = 'NEG-34-other-confirm'; f = { param($x) $x.lines = @('AUTHORIZED policy=user-selected-window scope=""', 'REFUSED start: x') } }
        @{ n = 'forged-token: exit 0'; p = 'NEG-34-forged-token'; f = { param($x) $x.exit = 0 } }
        @{ n = 'out-of-scope: a file was created'; p = 'NEG-34-out-of-scope'; f = { param($x) $x.out_files = 1 } }
        @{ n = 'bad-created: refused for another reason'; p = 'NEG-34-bad-created'; f = { param($x) $x.lines = @('REFUSED select: the identity is partial') } }
        @{ n = 'monitor: refused for another reason'; p = 'NEG-34-monitor'; f = { param($x) $x.lines = @('REFUSED authorize: something else') } }
        @{ n = 'no-scope: another error'; p = 'NEG-34-no-scope'; f = { param($x) $x.stderr = 'error: something else' } }
    )
    foreach ($m in $negMut) {
        if (-not (Get-MfProp $orig.neg $m.p)) { $cases.Add([pscustomobject]@{ case = $m.n; expected = 'FAIL'; got = 'BLOCKED'; ok = $false; detail = "$($m.p) not in the source" }); continue }
        $d = Copy-MfDoc; & $m.f $d.neg.($m.p); Add-MfCase $m.n "$($m.p)/refused" $d
    }
    if (Get-MfProp $orig.neg 'NEG-34-confirmed-ok') {
        $d = Copy-MfDoc; $r = $d.neg.'NEG-34-confirmed-ok'.run; $c = 0; foreach ($q in $r.runs) { $c += [int]$q[1] }; Set-MfRun $r ($B0 + 100) $c; Add-MfCase 'confirmed-ok: another window recorded' 'NEG-34-confirmed-ok/rec/only-chosen' $d
    }
    if (Get-MfProp $orig.reg 'reg34i-1') {
        $d = Copy-MfDoc; $d.reg.'reg34i-1'.json.file.frames = [int]$d.reg.'reg34i-1'.json.file.frames - 1; Add-MfCase 'REG: a frame missing in the file' 'REG-34-I/reg34i-1/frames' $d
        $d = Copy-MfDoc; $d.reg.'reg34i-1'.pipeline_processes_left_running = 1; Add-MfCase 'REG: a process left running' 'REG-34-I/reg34i-1/no-leftover' $d
        $d = Copy-MfDoc; $d.reg.'reg34i-1'.json.file.unreadable_pictures = 1; Add-MfCase 'REG: unreadable pictures' 'REG-34-I/reg34i-1/content' $d
        $d = Copy-MfDoc; $d.reg.'reg34i-1'.json.worker.stop_reason = 'SourceGone'; Add-MfCase 'REG: wrong stop reason' 'REG-34-I/reg34i-1/exit' $d
    }
    $avFirst = @($avRuns | Where-Object { Get-MfProp $orig.av $_.id } | Select-Object -First 1)
    if ($avFirst) {
        $aid = $avFirst[0].id
        $d = Copy-MfDoc; $d.av.$aid.result.checks[0].status = 'FAIL'; Add-MfCase 'AV: one driver check FAIL' "REG-34-AV/$aid" $d
        $d = Copy-MfDoc; $d.av.$aid.exit = 1; Add-MfCase 'AV: driver exit 1' "REG-34-AV/$aid" $d
        $d = Copy-MfDoc; $d.av.$aid.result.verdict = 'FAIL'; Add-MfCase 'AV: driver verdict FAIL' "REG-34-AV/$aid" $d
    }
    $cases | Format-Table case, expected, got, ok, detail -AutoSize -Wrap | Out-String -Width 220
    if ($Out) { $cases | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Out -Encoding utf8 }
    $wrong = @($cases | Where-Object { -not $_.ok }).Count
    "self-test: $($cases.Count) cases, $wrong not as expected"
    exit $(if ($wrong) { 1 } else { 0 })
}

# ------------------------------------------------------------------ measurement
if (-not $BinDir -or -not $Out) { throw '-BinDir and -Out are required (or -SelfTest)' }
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
. (Join-Path $PSScriptRoot 'ui-id-lib.ps1')   # controls by their stable ids only (no name lookup, no click fallback)
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfZ {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] static extern IntPtr GetWindow(IntPtr h, uint cmd);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
  // walks the windows ABOVE `target` (handle values only) and tells whether `other` is one of them
  public static bool IsAbove(long other, long target) {
    IntPtr h = new IntPtr(target);
    for (int i = 0; i < 100000; i++) { h = GetWindow(h, 3 /* GW_HWNDPREV */); if (h == IntPtr.Zero) return false; if (h.ToInt64() == other) return true; }
    return false;
  }
  public static string Rect(long h) { RECT r; return GetWindowRect(new IntPtr(h), out r) ? (r.L + "," + r.T + "," + r.R + "," + r.B) : ""; }
  [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] static extern bool IsIconic(IntPtr h);
  // only for OUR OWN test windows (the outside-scope control C of PICK-37-OUT-SCOPE)
  public static bool Visible(long h) { return IsWindowVisible(new IntPtr(h)); }
  public static bool Minimised(long h) { return IsIconic(new IntPtr(h)); }
}
'@
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$need = @('mf-library.exe', 'mf-rec-worker.exe', 'mf-capwin.exe', 'mf-cap-run.exe')
if ($Part -in 'all', 'av') { $need += 'mf-audio-drive.exe', 'mf-audio-worker.exe', 'mf-audiogen.exe' }
foreach ($n in $need) { if (-not (Test-Path -LiteralPath (Join-Path $bin $n))) { throw "missing $n in $bin" } }
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task034/out/$Generation-$Part-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$sep = [IO.Path]::DirectorySeparatorChar
$ourDirs = @($bin, $ff.DirectoryName) | ForEach-Object { $_.TrimEnd($sep) + $sep }
function Get-MfOurProcs([string]$Name = '') {
    @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $pp = try { $_.Path } catch { $null }; $pp -and ($Name -eq '' -or $_.ProcessName -eq $Name) -and @($ourDirs | Where-Object { $pp.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) }).Count -gt 0 })
}
function Get-MfLeftCount { @(Get-MfOurProcs).Count }
$q = { param($s) "`"$s`"" }

# --- test windows
function Start-MfFixture([string]$Name, [string]$Script, [string]$Dir, [int]$Seconds = 60) {
    $nonce = -join ((1..16) | ForEach-Object { '{0:x2}' -f (Get-Random -Maximum 256) })
    $real = $Name.Substring(0, 1)
    $a = @('--nonce', $nonce, '--w', '1280', '--h', '720', '--hz', '30', '--seconds', "$Seconds", '--index-base', "$($bases[$real])", '--x', '0', '--y', '0', '--icon')
    if ($Script) { $a += @('--script', (& $q $Script)) }
    if ($Name -eq 'A2') { $a += '--second-window' }
    $so = Join-Path $Dir "fixture-$Name.out.txt"
    $p = Start-Process -FilePath (Join-Path $bin 'mf-capwin.exe') -ArgumentList $a -PassThru -NoNewWindow -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $ready = $null; $ready2 = $null
    while ($sw.Elapsed.TotalSeconds -lt 15) {
        $lines = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue)
        $ready = $lines | Where-Object { $_ -like 'READY *' } | Select-Object -First 1
        $ready2 = $lines | Where-Object { $_ -like 'READY2 *' } | Select-Object -First 1
        if ($ready -and ($Name -ne 'A2' -or $ready2)) { break }
        Start-Sleep -Milliseconds 50
    }
    if (-not $ready) { throw "test window $Name did not become ready" }
    $hwnd = [uint64](($ready -split ' ' | Where-Object { $_ -like 'hwnd=*' }) -replace 'hwnd=', '')
    $hwnd2 = if ($ready2) { [uint64](($ready2 -split ' ' | Where-Object { $_ -like 'hwnd=*' }) -replace 'hwnd=', '') } else { $null }
    $gp = Get-Process -Id $p.Id
    [pscustomobject]@{ name = $Name; real = $real; pid = $p.Id; hwnd = $hwnd; hwnd2 = $hwnd2; created = [uint64]$gp.StartTime.ToFileTimeUtc(); nonce = $nonce; proc = $p; clock = $sw; path = $gp.Path }
}
function Stop-MfFixtures($fxs) { foreach ($x in $fxs) { if (-not $x.proc.HasExited) { try { $x.proc.Kill() } catch { Write-Verbose 'already ended' } } } }
function Get-MfFileFacts([string]$File) {
    if (-not (Test-Path -LiteralPath $File)) { return [pscustomobject]@{ file = $File; file_exists = $false } }
    $o = & (Join-Path $bin 'mf-cap-run.exe') inspect --file $File --ffmpeg $ffmpeg --ffprobe $ffprobe --fps 30 2>$null | Where-Object { $_.StartsWith('{') } | Select-Object -Last 1
    $j = if ($o) { try { $o | ConvertFrom-Json -Depth 20 } catch { $null } } else { $null }
    # the picture numbers as runs [first, count] (consecutive numbers, or consecutive unreadable pictures)
    $runs = New-Object System.Collections.Generic.List[object]
    foreach ($i in @($j.indices)) {
        # a plain assignment (an `if` expression would unroll the array into a copy and the counts below would be lost)
        $lastRun = $null
        if ($runs.Count) { $lastRun = $runs[$runs.Count - 1] }
        if ($null -eq $i) {
            if ($lastRun -and $null -eq $lastRun[0]) { $lastRun[1]++ } else { $runs.Add([object[]]@($null, 1)) }
        } elseif ($lastRun -and $null -ne $lastRun[0] -and ([int64]$lastRun[0] + $lastRun[1]) -eq [int64]$i) { $lastRun[1]++ }
        else { $runs.Add([object[]]@([int64]$i, 1)) }
    }
    [pscustomobject]@{ file = $File; file_exists = $true; analysis = $j.analysis; runs = $runs.ToArray() }
}
function Get-MfFnv([string]$Path) {
    $h = [System.Numerics.BigInteger]::Parse('14695981039346656037'); $m = [System.Numerics.BigInteger]::Pow(2, 64); $prime = [System.Numerics.BigInteger]1099511628211
    foreach ($b in [Text.Encoding]::UTF8.GetBytes($Path.ToLowerInvariant())) { $h = ($h -bxor $b); $h = ($h * $prime) % $m }
    'user:' + ([uint64]$h).ToString('x16')
}
function Get-MfIdentityArg($x, [uint64]$Hwnd, [string]$Token = '', [uint64]$Created = 0) {
    $classHex = -join ([Text.Encoding]::UTF8.GetBytes('MfCapWinFixture') | ForEach-Object { '{0:x2}' -f $_ })
    $tok = if ($Token) { $Token } else { Get-MfFnv $x.path }
    $c = if ($Created) { $Created } else { $x.created }
    "$($x.pid):$($Hwnd):$($c):$($classHex):$tok"
}

# --- UI Automation: patterns only (never a mouse or keyboard event); controls by their stable ids mf.* only (scripts/ui-id-lib.ps1, L-262)
# the main window of OUR process (winit also owns a hidden "Winit Thread Event Target" window, which has no accessibility tree)
function Get-MfAppRoot([int]$ProcessId) { Get-MfUiAppRoot $ProcessId }
function Invoke-MfPattern($root, [string]$Id) { Invoke-MfUiId $root $Id }
function Wait-MfUiEl($root, [string]$Id, [double]$Seconds = 10) { Wait-MfUiId $root $Id $Seconds }
function Get-MfEnabled($root, [string]$Id) { Get-MfUiIdEnabled $root $Id }
# the translation resources of the language the running window uses (its start `language` event); every text interpretation below uses them
$script:L = $null
function Set-MfUiLang([string]$EvLog) {
    $lang = Get-MfUiLanguage $EvLog 10
    if (-not $lang) { throw 'the library logged no language event' }
    Set-MfLangTables $lang
    $lang
}
function Set-MfLangTables([string]$lang) {
    $script:L = Get-MfLangTable $Repo $lang
    $script:StateLike = [ordered]@{
        idle = @(Get-MfLangLike $script:L 'rec.status.idle'); starting = @(Get-MfLangLike $script:L 'rec.status.starting')
        'encoder-init' = @(Get-MfLangLike $script:L 'rec.status.encoder-init'); recording = @(Get-MfLangLike $script:L 'rec.status.recording'); 'source-lost' = @((Get-MfLangLike $script:L 'rec.status.lost'), (Get-MfLangLike $script:L 'rec.status.lost-rejected'))
        stopping = @(Get-MfLangLike $script:L 'rec.status.stopping'); refused = @(Get-MfLangLike $script:L 'rec.status.refused'); ended = @(Get-MfLangLike $script:L 'rec.status.ended')
    }
}
function Get-MfStateKey([string]$s) {
    if (-not $script:StateLike) { return 'unknown' }
    foreach ($k in $script:StateLike.Keys) { foreach ($p in $script:StateLike[$k]) { if ($s -like $p) { return $k } } }
    'unknown'
}
function Get-MfStatus($root) { Get-MfUiIdName $root 'mf.rec.status' }
function Wait-MfState($root, [string[]]$Keys, [double]$Seconds, $samples, $t0) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
        $s = Get-MfStatus $root; $k = Get-MfStateKey $s
        $samples.Add([pscustomobject]@{ t = [math]::Round($t0.Elapsed.TotalSeconds, 2); state = $k })
        if ($Keys -contains $k) { return $s }
        Start-Sleep -Milliseconds 120
    }
    $null
}
# the list entries: the names of the elements mf.rec.window-item.<n>; an entry is matched by its untranslated "ID <hex>" part
function Get-MfEntries($root) { @(Get-MfUiIdPrefix $root 'mf.rec.window-item.' | ForEach-Object { try { "$($_.Current.Name)" } catch { '' } } | Where-Object { $_ -like '* · ID *' }) }
function Find-MfEntryId($root, [string]$Hex) {
    foreach ($e in (Get-MfUiIdPrefix $root 'mf.rec.window-item.')) { $n = try { "$($e.Current.Name)" } catch { '' }; if ($n -like "* · ID $Hex · *") { $aid = try { "$($e.Current.AutomationId)" } catch { '' }; if ($aid) { return $aid } } }
    ''
}
function Read-MfEvents([string]$Path) {
    if (-not (Test-Path -LiteralPath $Path)) { return @() }
    @(Get-Content -LiteralPath $Path | Where-Object { $_.StartsWith('{') } | ForEach-Object { try { $_ | ConvertFrom-Json } catch { $null } } | Where-Object { $_ })
}
function Get-MfRes($p) { try { $p.Refresh(); [pscustomobject]@{ handles = $p.HandleCount; private_mib = [math]::Round($p.PrivateMemorySize64 / 1MB, 1); threads = $p.Threads.Count } } catch { $null } }

function Invoke-MfPick($sc) {
    $dir = Join-Path $work $sc.id; New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $fxs = @()
    $lib = $null
    $fa = [ordered]@{ id = $sc.id; kind = $sc.kind; target = $sc.target }
    $recName = 'rec'
    try {
        # the window NOT chosen is created last (it covers the chosen one); the chosen window gets the scenario's script
        foreach ($n in $sc.fx) { $fxs += Start-MfFixture $n $(if ($n.Substring(0, 1) -eq $sc.target.Substring(0, 1)) { $sc.script } else { '' }) $dir }
        $tgtFx = $fxs | Where-Object { $_.real -eq $sc.target.Substring(0, 1) } | Select-Object -First 1
        $tgtHwnd = if ($sc.target -like '*.second') { $tgtFx.hwnd2 } else { $tgtFx.hwnd }
        # the declared scope: every test process except those of $sc.outside (PICK-37-OUT-SCOPE); the list must equal the windows of the scope
        $outsideNames = @($sc.outside | Where-Object { $_ })
        $inScope = @($fxs | Where-Object { $_.name -notin $outsideNames })
        $own = @(); foreach ($x in $inScope) { $own += $x.hwnd.ToString('X'); if ($x.hwnd2) { $own += $x.hwnd2.ToString('X') } }
        $fa.own_hwnds_hex = $own
        $fa.outside_hwnds_hex = @($fxs | Where-Object { $_.name -in $outsideNames } | ForEach-Object { $_.hwnd.ToString('X') })
        $fa.fixtures = @($fxs | ForEach-Object { [pscustomobject]@{ name = $_.name; pid = $_.pid; hwnd = $_.hwnd; hwnd2 = $_.hwnd2; created = $_.created; in_scope = ($_.name -notin $outsideNames) } })
        $scope = 'own:' + ((@($inScope | ForEach-Object { "$($_.pid):$($_.created)" })) -join '+')
        $evLog = Join-Path $dir 'events.jsonl'
        # the injected modes (v3): the encoder is the controlled double of the frozen generation, the mode is in the recording folder's name
        $recName = if ($sc.mode) { "rec-helper-$($sc.mode)" } else { 'rec' }
        $encPath = if ($sc.mode) { Join-Path $bin 'mf-fake-encoder.exe' } else { $ffmpeg }
        if ($sc.mode -and -not (Test-Path -LiteralPath $encPath)) { throw 'the controlled encoder double mf-fake-encoder.exe is not in the binary folder' }
        $fa.injected = [bool]$sc.mode
        $la = @('--data-dir', (& $q (Join-Path $dir 'data')), '--no-scan', '--no-watch', '--no-audio', '--no-thumbs', '--window-size', '1100x760',
            '--rec-scope', $scope, '--rec-ffmpeg', (& $q $encPath), '--rec-worker', (& $q (Join-Path $bin 'mf-rec-worker.exe')), '--rec-out', (& $q (Join-Path $dir $recName)),
            '--rec-event-log', (& $q $evLog), '--rec-encoder', 'nvenc', '--rec-fps', '30', '--rec-seconds', '60')
        if ($UiLanguages) { $la += @('--ui-languages', (& $q $UiLanguages)) }
        $lib = Start-Process -FilePath (Join-Path $bin 'mf-library.exe') -ArgumentList $la -PassThru
        $t0 = [Diagnostics.Stopwatch]::StartNew()
        $root = $null
        while (-not $root -and $t0.Elapsed.TotalSeconds -lt 25) { Start-Sleep -Milliseconds 300; $root = Get-MfAppRoot $lib.Id }
        if (-not $root) { throw 'the mf-library window did not appear' }
        $fa.ui_language = Set-MfUiLang $evLog
        if (-not (Wait-MfUiEl $root 'mf.rec.open' 20)) { throw 'the control mf.rec.open was not found' }
        if (-not (Invoke-MfPattern $root 'mf.rec.open')) { throw 'cannot open the picker' }
        if (-not (Wait-MfUiEl $root 'mf.rec.refresh' 10)) { throw 'PRODUCT: the picker did not open' }
        # the list is built on its own thread: wait until it is shown (or 8 s)
        $entries = @(); $sw = [Diagnostics.Stopwatch]::StartNew()
        while ($sw.Elapsed.TotalSeconds -lt 8) { $entries = Get-MfEntries $root; if ($entries.Count -ge $own.Count) { break }; Start-Sleep -Milliseconds 200 }
        Start-Sleep -Milliseconds 300; $entries = Get-MfEntries $root
        $fa.listed_ids = @($entries | ForEach-Object { if ($_ -match ' · ID ([0-9A-F]+) · ') { $Matches[1] } })
        $titles = @($entries | ForEach-Object { ($_ -split ' — ', 2)[0] })
        $fa.same_titles = ($titles.Count -ge 2) -and (@($titles | Sort-Object -Unique).Count -eq 1)
        if ($fa.outside_hwnds_hex.Count) {
            # the negative control must be meaningful: the outside window is visible and not minimised while the list is read (own window only)
            $oh = @($fxs | Where-Object { $_.name -in $outsideNames })
            $fa.outside_visible = -not @($oh | Where-Object { -not [MfZ]::Visible([int64]$_.hwnd) }).Count
            $fa.outside_minimised = [bool]@($oh | Where-Object { [MfZ]::Minimised([int64]$_.hwnd) }).Count
        }
        $fa.start_enabled_before_select = Get-MfEnabled $root 'mf.rec.start'
        $hex = $tgtHwnd.ToString('X')
        $entryName = $entries | Where-Object { $_ -like "* · ID $hex · *" } | Select-Object -First 1
        $fa.target_marked_unavailable = [bool]($entryName -and $entryName -like (Get-MfLangLike $script:L 'rec.window.row' @{ avail = (Get-MfLangLike $script:L 'rec.window.hidden') }))
        $entryId = Find-MfEntryId $root $hex
        if (-not $entryId -or -not (Invoke-MfPattern $root $entryId)) { throw "PRODUCT: cannot select the entry ID $hex" }
        $selLike = Get-MfLangLike $script:L 'rec.selected.window' @{ detail = "*ID $hex*" }
        $sw = [Diagnostics.Stopwatch]::StartNew(); $fa.selected_shown = $false
        while (-not $fa.selected_shown -and $sw.Elapsed.TotalSeconds -lt 5) { $fa.selected_shown = (Get-MfUiIdName $root 'mf.rec.selected') -like $selLike; if (-not $fa.selected_shown) { Start-Sleep -Milliseconds 150 } }
        Start-Sleep -Milliseconds 700
        $fa.workers_after_select = @(Get-MfOurProcs 'mf-rec-worker').Count
        $fa.start_enabled_after_select = Get-MfEnabled $root 'mf.rec.start'
        if ($sc.covered) {
            $other = ($fxs | Where-Object { $_.real -ne $sc.target.Substring(0, 1) } | Select-Object -First 1)
            $fa.other_above_target = [MfZ]::IsAbove([int64]$other.hwnd, [int64]$tgtHwnd)
            $fa.rects_equal = ([MfZ]::Rect([int64]$other.hwnd) -ne '') -and ([MfZ]::Rect([int64]$other.hwnd) -eq [MfZ]::Rect([int64]$tgtHwnd))
        }
        $samples = New-Object System.Collections.Generic.List[object]
        $sessions = if ($sc.kind -eq 'repeat') { 3 } else { 1 }
        if ($sc.kind -eq 'repeat') { $fa.res_before = Get-MfRes $lib }
        if ($sc.kind -eq 'stale') {
            while ($tgtFx.clock.Elapsed.TotalMilliseconds -lt $sc.startAt) { Start-Sleep -Milliseconds 100 }
            Invoke-MfPattern $root 'mf.rec.start' | Out-Null
            $s = Wait-MfState $root @('refused', 'recording', 'starting') 6 $samples $t0
            $fa.refused_text_stale = [bool]($s -like (Get-MfLangLike $script:L 'rec.status.refused' @{ why = (Get-MfLangLike $script:L 'rec.refused.stale-window') }))
            Start-Sleep -Milliseconds 1000
        } elseif ($sc.kind -eq 'hidden') {
            Invoke-MfPattern $root 'mf.rec.start' | Out-Null   # a disabled button ignores it: nothing may start
            Start-Sleep -Milliseconds 1500
        } elseif ($sc.kind -eq 'outscope') {
            Start-Sleep -Milliseconds 1000   # chosen, never started
        } elseif ($sc.kind -eq 'langprep') {
            if (-not (Invoke-MfPattern $root 'mf.rec.start')) { throw 'PRODUCT: cannot press start' }
            $s = Wait-MfState $root @('encoder-init', 'recording', 'refused', 'ended') 20 $samples $t0
            if ((Get-MfStateKey $s) -ne 'encoder-init') { throw "PRODUCT: the preparation state was not shown with the injected preparation ($(Get-MfStateKey $s))" }
            $from = "$($fa.ui_language)"; $to = if ($from -like 'pl*') { 'en' } else { 'pl' }
            $oldL = $script:L; $fa.lang_from = $from; $fa.lang_to = $to
            if (-not (Invoke-MfPattern $root 'mf.nav.language')) { throw 'PRODUCT: cannot open the language window' }
            if (-not (Wait-MfUiEl $root "mf.lang.option.$to" 10)) { throw 'PRODUCT: the language option was not found' }
            if (-not (Invoke-MfPattern $root "mf.lang.option.$to")) { throw 'PRODUCT: cannot choose the language' }
            Set-MfLangTables $to
            $sw = [Diagnostics.Stopwatch]::StartNew(); $txt = ''
            while ($sw.Elapsed.TotalSeconds -lt 5) { $txt = Get-MfStatus $root; if ((Get-MfStateKey $txt) -eq 'encoder-init') { break }; Start-Sleep -Milliseconds 100 }
            $fa.status_after_switch_key = Get-MfStateKey $txt
            $fa.status_matches_old_language = [bool]($txt -like (Get-MfLangLike $oldL 'rec.status.encoder-init'))
            $fa.stop_invoked = [bool](Invoke-MfPattern $root 'mf.rec.stop')
            if (-not (Wait-MfState $root @('ended') 25 $samples $t0)) { throw 'PRODUCT: the recording did not end after the stop' }
            Start-Sleep -Milliseconds 600
        } elseif ($sc.kind -in 'cancel', 'cancelhung', 'lossprep') {
            if (-not (Invoke-MfPattern $root 'mf.rec.start')) { throw 'PRODUCT: cannot press start' }
            $s = Wait-MfState $root @('encoder-init', 'recording', 'refused', 'ended') 20 $samples $t0
            if ((Get-MfStateKey $s) -ne 'encoder-init') { throw "PRODUCT: the preparation state was not shown with the injected slow start ($(Get-MfStateKey $s))" }
            if ($sc.kind -in 'cancel', 'cancelhung') {
                $fa.stop_invoked = [bool](Invoke-MfPattern $root 'mf.rec.stop')
                if (-not (Wait-MfState $root @('ended') 25 $samples $t0)) { throw 'PRODUCT: the recording did not end after the stop' }
                $ev0 = Get-MfStatus $root
                $fa.ended_text_cancelled = [bool]($ev0 -like (Get-MfLangLike $script:L 'rec.status.ended' @{ summary = (Get-MfLangLike $script:L 'rec.ended.cancelled') }))
                $fa.ended_text_error = [bool]($ev0 -like (Get-MfLangLike $script:L 'rec.status.ended' @{ summary = (Get-MfLangLike $script:L 'rec.ended.start-failed') }))
                $fa.ended_text_user = [bool]($ev0 -like (Get-MfLangLike $script:L 'rec.status.ended' @{ summary = (Get-MfLangLike $script:L 'rec.ended.user') }))
            } else {
                if (-not $tgtFx.proc.HasExited) { $tgtFx.proc.Kill() }
                $fa.target_ended_in_prep = $true
                if (-not (Wait-MfState $root @('ended') 40 $samples $t0)) { throw 'PRODUCT: the recording did not end after the loss' }
            }
            Start-Sleep -Milliseconds 600
        } elseif ($sc.kind -eq 'encerr') {
            if (-not (Invoke-MfPattern $root 'mf.rec.start')) { throw 'PRODUCT: cannot press start' }
            if (-not (Wait-MfState $root @('ended', 'refused') 30 $samples $t0)) { throw 'PRODUCT: the encoder error did not end the session' }
            $ev0 = Get-MfStatus $root
            $fa.ended_text_error = [bool]($ev0 -like (Get-MfLangLike $script:L 'rec.status.ended' @{ summary = (Get-MfLangLike $script:L 'rec.ended.start-failed') }))
            Start-Sleep -Milliseconds 600
        } else {
            for ($k = 1; $k -le $sessions; $k++) {
                if (-not (Invoke-MfPattern $root 'mf.rec.start')) { throw 'PRODUCT: cannot press start' }
                $s = Wait-MfState $root @('recording', 'refused', 'ended') 20 $samples $t0
                if ((Get-MfStateKey $s) -ne 'recording') { throw "PRODUCT: the recording did not start ($(Get-MfStateKey $s))" }
                switch ($sc.kind) {
                    { $_ -in 'record', 'repeat' } {
                        $rs = [Diagnostics.Stopwatch]::StartNew()
                        if ($sc.refresh) { Start-Sleep -Milliseconds ([int]($RecSeconds * 500)); Invoke-MfPattern $root 'mf.rec.refresh' | Out-Null }
                        while ($rs.Elapsed.TotalSeconds -lt $RecSeconds) { Wait-MfState $root @('none') 0.5 $samples $t0 | Out-Null }
                        Invoke-MfPattern $root 'mf.rec.stop' | Out-Null
                        if (-not (Wait-MfState $root @('ended') 25 $samples $t0)) { throw 'PRODUCT: the recording did not end after the stop' }
                    }
                    'resume' {
                        while ($tgtFx.clock.Elapsed.TotalMilliseconds -lt $sc.stopAt) { Wait-MfState $root @('none') 0.4 $samples $t0 | Out-Null }
                        Invoke-MfPattern $root 'mf.rec.stop' | Out-Null
                        if (-not (Wait-MfState $root @('ended') 25 $samples $t0)) { throw 'PRODUCT: the recording did not end after the stop' }
                    }
                    'gone' { if (-not (Wait-MfState $root @('ended') 40 $samples $t0)) { throw 'PRODUCT: the recording did not end after the loss' } }
                }
                Start-Sleep -Milliseconds 600
            }
            if ($sc.kind -eq 'repeat') { Start-Sleep -Milliseconds 1400; $fa.res_after = Get-MfRes $lib }
        }
        $fa.ui_samples = @($samples | ForEach-Object { $_ })
        # close the window (WM_CLOSE to our own process window: the recorder stops in order)
        $fa.library_killed = $false
        $null = $lib.CloseMainWindow()
        if (-not $lib.WaitForExit(20000)) { $lib.Kill(); $lib.WaitForExit(); $fa.library_killed = $true }
        $fa.library_exit = $lib.ExitCode
    } catch {
        $fa.error = $_.Exception.Message
        if ($lib -and -not $lib.HasExited) { try { $null = $lib.CloseMainWindow(); if (-not $lib.WaitForExit(15000)) { $lib.Kill() } } catch { Write-Verbose 'ended' } }
    }
    Start-Sleep -Milliseconds 1500
    $fa.left_pipeline = @(Get-MfOurProcs | Where-Object { $_.ProcessName -ne 'mf-capwin' }).Count
    Stop-MfFixtures $fxs
    $ev = Read-MfEvents (Join-Path $dir 'events.jsonl')
    $fa.events = $ev
    $fa.event_lines = @($ev).Count
    # privacy: every text file the run produced (the test windows' own output excepted) is searched for "capwin" and the nonces
    $needles = @('capwin') + @($fxs | ForEach-Object { $_.nonce })
    $files = @(Get-ChildItem -LiteralPath $dir -Recurse -File | Where-Object { $_.Name -notlike 'fixture-*' -and $_.Extension -in '.jsonl', '.json', '.txt', '.log', '.csv', '.ini', '.toml' })
    $fa.files_scanned = $files.Count
    $fa.titles_in_files = @($files | Where-Object { $raw = Get-Content -LiteralPath $_.FullName -Raw -ErrorAction SilentlyContinue; $raw -and @($needles | Where-Object { $raw.Contains($_) }).Count -gt 0 }).Count
    $fa.worker_started_count = @($ev | Where-Object { $_.event -eq 'worker-started' }).Count
    $capLines = @($ev | Where-Object { $_.event -eq 'worker' -and (("$($_.line)" -split ' ', 2)[0] -eq 'RECORDING') }).Count   # v3: the RECORDING line (v2: CAPTURING), review D3
    $fa.recording_sampled_without_capturing = (@($fa.ui_samples | Where-Object { $_.state -eq 'recording' }).Count -gt 0) -and $capLines -eq 0
    $ends = @($ev | Where-Object { $_.event -eq 'ended' })
    $exits = @($ev | Where-Object { $_.event -eq 'worker-exited' })
    $recDirs = @(Get-ChildItem -LiteralPath (Join-Path $dir $recName) -Directory -ErrorAction SilentlyContinue | Sort-Object { [int]($_.Name -split '-')[-1] })
    $fa.rec_folders = $recDirs.Count
    $runsOut = @()
    for ($i = 0; $i -lt $recDirs.Count; $i++) {
        $ffacts = Get-MfFileFacts (Join-Path $recDirs[$i].FullName 'seg-000000.mp4')
        $ffacts | Add-Member -NotePropertyName end_reason -NotePropertyValue $(if ($i -lt $ends.Count) { $ends[$i].reason } else { $null })
        $ffacts | Add-Member -NotePropertyName worker_exit -NotePropertyValue $(if ($i -lt $exits.Count) { $exits[$i].code } else { $null })
        $runsOut += $ffacts
    }
    $fa.runs = $runsOut
    [pscustomobject]$fa
}

function Invoke-MfNeg($sc, $fxA, $fxB, [string]$dir) {
    $sub = Join-Path $dir $sc.id
    $scopeAB = "own:$($fxA.pid):$($fxA.created)+$($fxB.pid):$($fxB.created)"
    $cand = "user-window:$($fxA.pid):$($fxA.hwnd):$($fxA.created)"
    $confA = Get-MfIdentityArg $fxA $fxA.hwnd
    $a = @('--ffmpeg', $ffmpeg, '--out', $sub, '--fps', '30', '--seconds', '3', '--grace-ms', '5000', '--encoder', 'nvenc')
    switch ($sc.id) {
        'NEG-34-no-confirm' { $a += @('--candidate', $cand, '--scope', $scopeAB) }
        'NEG-34-other-confirm' { $a += @('--candidate', $cand, '--scope', $scopeAB, '--confirmed', (Get-MfIdentityArg $fxB $fxB.hwnd)) }
        'NEG-34-forged-token' { $a += @('--candidate', $cand, '--scope', $scopeAB, '--confirmed', (Get-MfIdentityArg $fxA $fxA.hwnd 'user:0123456789abcdef')) }
        'NEG-34-out-of-scope' { $a += @('--candidate', $cand, '--scope', "own:$($fxB.pid):$($fxB.created)", '--confirmed', $confA) }
        'NEG-34-bad-created' { $a += @('--candidate', "user-window:$($fxA.pid):$($fxA.hwnd):$($fxA.created + 1)", '--scope', $scopeAB, '--confirmed', (Get-MfIdentityArg $fxA $fxA.hwnd '' ($fxA.created + 1))) }
        'NEG-34-monitor' { $a += @('--candidate', $cand, '--candidate', 'monitor:\\.\DISPLAY99:1:0', '--select', '1', '--scope', $scopeAB, '--confirmed', $confA) }
        'NEG-34-no-scope' { $a += @('--candidate', $cand, '--confirmed', $confA) }
        'NEG-34-confirmed-ok' { $a += @('--candidate', $cand, '--scope', $scopeAB, '--confirmed', $confA) }
    }
    $so = Join-Path $dir "$($sc.id).out.txt"
    # the input stays OPEN until the worker ends by itself (an ended input means STOP); the refusals end at once, the control after 3 s
    $psi = [Diagnostics.ProcessStartInfo]::new((Join-Path $bin 'mf-rec-worker.exe'))
    foreach ($x in $a) { $psi.ArgumentList.Add($x) }
    $psi.RedirectStandardInput = $true; $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.UseShellExecute = $false; $psi.CreateNoWindow = $true
    $p = [Diagnostics.Process]::Start($psi)
    $outTask = $p.StandardOutput.ReadToEndAsync(); $errTask = $p.StandardError.ReadToEndAsync()
    if (-not $p.WaitForExit(30000)) { $p.Kill(); $p.WaitForExit() }
    try { $p.StandardInput.Close() } catch { Write-Verbose 'closed' }
    Set-Content -LiteralPath $so -Value $outTask.Result; Set-Content -LiteralPath "$so.err" -Value $errTask.Result
    $fa = [ordered]@{ id = $sc.id; exit = $p.ExitCode; lines = @($outTask.Result -split "`r?`n" | Where-Object { $_ }); stderr = $errTask.Result
        out_files = @(Get-ChildItem -LiteralPath $sub -Recurse -File -ErrorAction SilentlyContinue).Count }
    if ($sc.exit -eq 0) { $fa.run = Get-MfFileFacts (Join-Path $sub 'seg-000000.mp4') }
    [pscustomobject]$fa
}

function Invoke-MfRun([string]$Label, [string[]]$DriverArgs) {
    $so = Join-Path $work "$Label.out.json"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $dp = Start-Process -FilePath (Join-Path $bin 'mf-cap-run.exe') -ArgumentList $DriverArgs -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $dp.WaitForExit()
    Start-Sleep -Milliseconds 1500
    $left = Get-MfLeftCount
    $line = Get-Content -LiteralPath $so -ErrorAction SilentlyContinue | Where-Object { $_.StartsWith('{') } | Select-Object -Last 1
    $json = if ($line) { try { $line | ConvertFrom-Json -Depth 20 } catch { $null } } else { $null }
    [pscustomobject]@{ exit = $dp.ExitCode; wall_s = [math]::Round($sw.Elapsed.TotalSeconds, 1); json = $json; left = $left; pipeline_processes_left_running = $left }
}
function Invoke-MfAv([string]$Label, [string]$Scenario, [string[]]$Extra) {
    $so = Join-Path $work "$Label.stdout.txt"
    $argList = @($Scenario, '--ffmpeg', $ffmpeg, '--ffprobe', $ffprobe, '--out', (Join-Path $work $Label)) + $Extra
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath (Join-Path $bin 'mf-audio-drive.exe') -ArgumentList $argList -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    if (-not $p.WaitForExit(600000)) { $p.Kill($true); $p.WaitForExit() }
    $line = Get-Content -LiteralPath $so -ErrorAction SilentlyContinue | Where-Object { $_.StartsWith('RESULT ') } | Select-Object -Last 1
    $r = if ($line) { try { $line.Substring(7) | ConvertFrom-Json -Depth 30 } catch { $null } } else { $null }
    [pscustomobject]@{ exit = $p.ExitCode; wall_s = [math]::Round($sw.Elapsed.TotalSeconds, 1); result = $r }
}

$left0 = Get-MfLeftCount
$doc = [ordered]@{
    task = 'task037-ui-picker'; generation = $Generation; created = (Get-Date).ToString('s'); part = $Part
    binaries_sha256 = [ordered]@{}
    parameters = [ordered]@{ ui_languages = $UiLanguages; rec_seconds = $RecSeconds; reg_seconds = $RegSeconds; reg_runs = $RegRuns; work = $work; only = $Only; processes_before = $left0 }
    not_measured = $notMeasured
    picker = [ordered]@{}; neg = [ordered]@{}; reg = [ordered]@{}; av = [ordered]@{}
}
foreach ($n in $need) { $doc.binaries_sha256[$n] = (Get-FileHash -LiteralPath (Join-Path $bin $n) -Algorithm SHA256).Hash }
if ($left0 -ne 0) { Add-MfVerdict 'PRE/no-pipeline-process' 'BLOCKED' "$left0 pipeline processes were already running before the measurement" }

if ($Part -in 'all', 'ui', 'picker') {
    foreach ($sc in $pickRuns) {
        if ($Only.Count -and $Only -notcontains $sc.id) { continue }
        Write-Host "== $($sc.id)"
        $doc.picker[$sc.id] = Invoke-MfPick $sc
    }
}
if ($Part -in 'all', 'ui', 'neg') {
    $nd = Join-Path $work 'neg'; New-Item -ItemType Directory -Force -Path $nd | Out-Null
    $fxs = @()
    try {
        $fxs += Start-MfFixture 'A' '' $nd 120; $fxs += Start-MfFixture 'B' '' $nd 120
        foreach ($sc in $negRuns) { if ($Only.Count -and $Only -notcontains $sc.id) { continue }; Write-Host "== $($sc.id)"; $doc.neg[$sc.id] = Invoke-MfNeg $sc $fxs[0] $fxs[1] $nd }
    } finally { Stop-MfFixtures $fxs }
}
if ($Part -in 'all', 'ui', 'reg' -and $Only.Count -eq 0) {
    $common = @('--ffmpeg', (& $q $ffmpeg), '--ffprobe', (& $q $ffprobe))
    foreach ($i in 1..$RegRuns) {
        $rid = "reg34i-$i"; Write-Host "== $rid"
        $doc.reg[$rid] = Invoke-MfRun $rid (@('record', '--out', (& $q (Join-Path $work $rid)), '--w', '1920', '--h', '1080', '--fps', '60', '--hz', '60', '--render', 'd3d', '--pattern', 'local', '--seconds', "$RegSeconds", '--encoder', 'nvenc', '--kbps', '16000') + $common)
    }
}
if ($Part -in 'all', 'av' -and $Only.Count -eq 0) {
    foreach ($a in $avRuns) { Write-Host "== av $($a.id)"; $doc.av[$a.id] = Invoke-MfAv "av-$($a.id)" $a.s $a.x }
}
$docObj = $doc | ConvertTo-Json -Depth 40 | ConvertFrom-Json -Depth 40
Invoke-Mf34Evaluate $docObj
$doc.verdicts = $verdicts
$doc.pass = @($verdicts | Where-Object status -eq 'PASS').Count; $doc.fail = @($verdicts | Where-Object status -eq 'FAIL').Count
$doc.blocked = @($verdicts | Where-Object status -eq 'BLOCKED').Count; $doc.not_run = @($verdicts | Where-Object status -eq 'NOT RUN').Count
$doc.not_applicable_reported_only = @($verdicts | Where-Object status -eq 'N/A').Count
$doc | ConvertTo-Json -Depth 40 | Set-Content -LiteralPath $Out -Encoding utf8
$verdicts | Format-Table id, status, detail -AutoSize -Wrap | Out-String -Width 240
"PASS=$($doc.pass) FAIL=$($doc.fail) BLOCKED=$($doc.blocked) NOT RUN=$($doc.not_run) N/A(reported only)=$($doc.not_applicable_reported_only)  result: $Out"
if ($doc.fail -gt 0) { exit 1 }
if ($doc.blocked -gt 0 -or $doc.not_run -gt 0) { exit 2 }
