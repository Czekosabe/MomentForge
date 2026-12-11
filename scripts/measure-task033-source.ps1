#requires -Version 7.0
<#
.SYNOPSIS
  Official measurements of Task 033 (Phase 06-F, common capture source model, ADR 0065): the choice of ONE of several of OUR OWN test windows is recorded
  through the common source model (candidates -> selection -> grant -> start -> session) and checked on the DECODED FILE; refusals; regression of the
  controlled 1080p60 recording. Run it from a FROZEN binary directory (scripts/freeze-measurement.ps1, generation src-gN). Only windows of OUR test processes
  (mf-capwin) are ever captured; nothing of the machine is enumerated; no monitor, no game, no audio.

.DESCRIPTION
  Criteria - registered here BEFORE the first official run (the development runs are in perf-results/task033/dev and are not official). They are not relaxed
  after an official result is seen. A criterion that cannot be evaluated is BLOCKED, never PASS. No run is repeated to reach a PASS: every official run is kept.

  Scenario `mf-cap-run select`: two test windows A and B (GDI, 1280x720, 30 Hz, recorded at 30 fps) at the same place of the screen; every picture carries
  its number plus a range of its window instance (A 0x10000000, B 0x20000000, a window that re-created itself +0x01000000, a new process with the title of
  the chosen window 0x30000000). The window NOT chosen is created last (it covers the chosen one). The worker gets both candidates and the choice. Every
  output frame of the decoded file is attributed to a window instance by its number; a picture that cannot be read is "unreadable".

  SRC-33-A  choose A (x2) and SRC-33-B choose B (x2), -SelSeconds s each. EACH run:
              model: two CANDIDATE lines, both available; SELECTED id = the chosen entry (A = 0, B = 1); AUTHORIZED by policy own-test-windows;
              occlusion: the window not chosen is above the chosen one (windows.other_above_chosen = true) and both have the same screen rectangle
                (rect_chosen == rect_other, i.e. the chosen window is completely covered); in the runs without close/minimise also at the end
                (other_above_chosen_end = true);
              only-chosen: frames > 0; every output frame is a picture of the chosen window instance (chosen == frames; other, re-created, replacement,
                foreign numbers and unreadable pictures == 0);
              recording: worker exit 0, stop reason UserRequest, finalized, complete; frames in the file == written == 30 * seconds; h264 1280x720;
              not-frozen: different picture numbers in the file >= half of the frames;
              slot: source state Ended(UserRequest), history exactly Empty -> Selected -> Authorized -> Active -> Ended(UserRequest), refusals 0, losses 0,
                and the slot agrees with the session of the recording core (same losses and resumes: agrees_with_session = true).
  SRC-33-CLOSE    choose A; A closes itself at 5000 ms of its own clock (`5000:close`; the recording starts later, after the second window, the worker and
              the arming), grace 2000 ms, recording planned 12 s: model + occlusion + only-chosen as above; worker exit 1, stop reason SourceGone,
              finalized, complete, frames in the file == written >= 60 (at least 2 s of the chosen window before it closed) and < 30 * 12; h264 1280x720;
              not-frozen as above; source state Ended(SourceGone), losses 1, resumes 0, late returns 0, agrees with the session, history ends with
              Lost -> Ended(SourceGone).
  SRC-33-RECREATE choose A; A destroys its window at 5000 ms and creates a new one of the same class and title in the same process (`5000:recreate`, a new
              handle; it exists for the whole grace period), grace 3000 ms: as SRC-33-CLOSE, and the new handle was reported and differs from the chosen
              one; 0 pictures of the re-created window.
  SRC-33-RESPAWN  choose B; B closes at 5000 ms and the driver starts a NEW process with the same title (same nonce) at the same place, grace 4000 ms:
              as SRC-33-CLOSE, and the replacement was started (its process id differs from the chosen one) and was READY at least 500 ms before the
              worker ended (replacement_ready_ms + 500 < wall_ms: a wrong implementation could have recorded it); 0 pictures of the replacement.
  SRC-33-RESUME   choose B; B minimises itself at 2000 ms and restores at 3500 ms; -SelSeconds s: model + occlusion (at the start) + only-chosen; worker
              exit 0, stop reason UserRequest, finalized, complete, frames == 30 * seconds; source state Ended(UserRequest), losses 1, resumes 1, rejected
              returns 0, late returns 0, agrees with the session.
  SRC-33-REFUSE   `mf-cap-run refuse --kind K` for every K of: other-hwnd, other-process, bad-created, zero-created, short-nonce, dead-pid, duplicate-nonce,
              foreign-class, decoy-title (identity proof, Task 027/028) and no-such-candidate, monitor-candidate, game-candidate, hidden-window (source model,
              Task 033): exit 3, the refusal names the rule under test, nothing was created (the driver's own judgement `ok`).
  REG-33-I  regression of the controlled 1080p60 (the worker now starts through the source model): -RegRuns runs of -RegSeconds s, 1920x1080 at 60 fps,
              D3D window 60 Hz, local picture-number pattern, NVENC 16000 kb/s; every run judged with the evaluator of CAP-28-I copied UNCHANGED from
              scripts/measure-task028-capture.ps1 (Test-Mf28Local: exit, frames == 60 * seconds, file, metadata probe, content, accounting, delivery identity,
              not-frozen, absent pictures <= 0.5 %, repeats <= 0.5 %, longest runs <= 2, arming <= 3000 ms, exact comparison used, no leftover process).
  Every scenario: no pipeline process (driver, worker, test window, encoder helper of the frozen folder or the pinned FFmpeg) left running 1.5 s after the
  driver ended. NOTE: the count is taken by executable path (frozen folder, pinned FFmpeg folder), not by name and start time as in Task 028; the
  copied CAP-28-I evaluator reads it unchanged from `pipeline_processes_left_running`.

  -SelfTest -SelfTestFrom <folder>: no recording; feeds the evaluators with result files of a development series (parts 1 and 2) and with copies of them
  in which ONE fact was changed (every criterion of the selection, refusal and regression evaluators is hit by at least one mutation); each mutated copy
  must FAIL. Exit 0 when the original results PASS and every mutation is caught.
#>
[CmdletBinding()]
param(
    [string]$BinDir = '',
    [string]$Generation = 'dev',
    [string]$Out = '',
    [ValidateSet('all', '1', '2')][string]$Part = 'all',
    [int]$SelSeconds = 10,
    [int]$RegSeconds = 30,
    [int]$RegRuns = 3,
    [switch]$SelfTest,
    [string]$SelfTestFrom = '',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
$verdicts = New-Object System.Collections.Generic.List[object]
function Add-MfVerdict([string]$Id, [string]$Status, [string]$Detail) { $verdicts.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }) }
function Add-MfCheck([string]$Id, [bool]$Ok, [string]$Detail) { Add-MfVerdict $Id $(if ($Ok) { 'PASS' } else { 'FAIL' }) $Detail }
function Test-MfLe($Value, [double]$Limit) { return ($null -ne $Value) -and ([double]$Value -le $Limit) }

# ------------------------------------------------------------------ evaluators of the selection scenarios
function Test-Mf33Model([string]$Id, $j, [int]$ExpectId) {
    $l = @($j.worker_lines)
    $cands = @($l | Where-Object { $_ -like 'CANDIDATE *' })
    $avail = @($cands | Where-Object { $_ -like '*availability=available*' })
    $sel = @($l | Where-Object { $_ -eq "SELECTED id=$ExpectId" })
    $auth = @($l | Where-Object { $_ -like 'AUTHORIZED policy=own-test-windows *' })
    Add-MfCheck "$Id/model" ($cands.Count -eq 2 -and $avail.Count -eq 2 -and $sel.Count -eq 1 -and $auth.Count -eq 1) "candidates $($cands.Count) (available $($avail.Count)), selected entry $ExpectId confirmed: $($sel.Count -eq 1), granted by own-test-windows: $($auth.Count -eq 1)"
    $sameRect = $null -ne $j.windows.rect_chosen -and (@($j.windows.rect_chosen) -join ',') -eq (@($j.windows.rect_other) -join ',')
    Add-MfCheck "$Id/occlusion" ($j.windows.other_above_chosen -eq $true -and $sameRect) "the window not chosen is above the chosen one: $($j.windows.other_above_chosen); rectangles chosen [$(@($j.windows.rect_chosen) -join ',')] other [$(@($j.windows.rect_other) -join ',')] (equal: $sameRect)"
    $a = $j.attribution
    $ok = $a.frames -gt 0 -and $a.chosen -eq $a.frames -and $a.other -eq 0 -and $a.chosen_recreated -eq 0 -and $a.other_recreated -eq 0 -and $a.replacement -eq 0 -and $a.foreign_number -eq 0 -and $a.unreadable -eq 0
    Add-MfCheck "$Id/only-chosen" $ok "decoded frames $($a.frames): chosen window $($a.chosen), other window $($a.other), re-created chosen $($a.chosen_recreated), re-created other $($a.other_recreated), replacement process $($a.replacement), foreign numbers $($a.foreign_number), unreadable $($a.unreadable)"
}
function Test-Mf33Select([string]$Id, $r, [int]$ExpectId, [string]$Kind, [int]$Seconds) {
    $j = $r.json
    if (-not $j -or $j.scenario -ne 'select' -or -not $j.attribution) { Add-MfVerdict "$Id/result" 'FAIL' "the driver produced no complete result (exit $($r.exit))"; return }
    Test-Mf33Model $Id $j $ExpectId
    $w = $j.worker; $f = $j.file; $s = $j.source; $fps = 30
    if (-not $w -or -not $f -or -not $s) { Add-MfVerdict "$Id/recording" 'FAIL' 'no worker report, file analysis or source state'; return }
    $hist = @($s.history) -join ' -> '
    if ($Kind -in 'normal', 'resume') {
        $exp = $fps * $Seconds
        Add-MfCheck "$Id/recording" ($j.worker_exit -eq 0 -and $w.stop_reason -eq 'UserRequest' -and $w.finalized -and $w.complete -and $f.frames -eq $exp -and $w.frames_written -eq $exp -and $f.codec -eq 'h264' -and $f.width -eq 1280 -and $f.height -eq 720) "worker exit $($j.worker_exit), stop $($w.stop_reason), finalized $($w.finalized), complete $($w.complete), frames file $($f.frames) / written $($w.frames_written) / expected $exp, $($f.codec) $($f.width)x$($f.height)"
        Add-MfCheck "$Id/not-frozen" ($null -ne $f.distinct_ids -and $f.distinct_ids -ge 0.5 * $f.frames) "different picture numbers $($f.distinct_ids) of $($f.frames) frames"
        if ($Kind -eq 'normal') {
            Add-MfCheck "$Id/occlusion-end" ($j.windows.other_above_chosen_end -eq $true) "the window not chosen still covers the chosen one at the end: $($j.windows.other_above_chosen_end)"
            Add-MfCheck "$Id/slot" ($s.state -eq 'Ended(UserRequest)' -and $hist -eq 'Empty -> Selected -> Authorized -> Active -> Ended(UserRequest)' -and $s.refusals -eq 0 -and $s.losses -eq 0 -and $s.agrees_with_session -eq $true) "state $($s.state), history $hist, refusals $($s.refusals), losses $($s.losses), agrees with the session $($s.agrees_with_session)"
        } else {
            Add-MfCheck "$Id/slot" ($s.state -eq 'Ended(UserRequest)' -and $s.losses -eq 1 -and $s.resumes -eq 1 -and $s.rejected_returns -eq 0 -and $s.late_returns -eq 0 -and $s.refusals -eq 0 -and $s.agrees_with_session -eq $true) "state $($s.state), losses $($s.losses), resumes $($s.resumes), rejected returns $($s.rejected_returns), late returns $($s.late_returns), refusals $($s.refusals), agrees with the session $($s.agrees_with_session), history $hist"
        }
    } else {
        $hs = @($s.history)
        $tailOk = $hs.Count -ge 2 -and "$($hs[-2])" -like 'Lost*' -and $hs[-1] -eq 'Ended(SourceGone)'
        Add-MfCheck "$Id/recording" ($j.worker_exit -eq 1 -and $w.stop_reason -eq 'SourceGone' -and $w.finalized -and $w.complete -and $f.frames -eq $w.frames_written -and $f.frames -ge 2 * $fps -and $f.frames -lt $fps * $Seconds -and $f.codec -eq 'h264' -and $f.width -eq 1280 -and $f.height -eq 720) "worker exit $($j.worker_exit), stop $($w.stop_reason), finalized $($w.finalized), complete $($w.complete), frames file $($f.frames) / written $($w.frames_written) (>= $(2 * $fps), < $($fps * $Seconds)), $($f.codec) $($f.width)x$($f.height)"
        Add-MfCheck "$Id/not-frozen" ($null -ne $f.distinct_ids -and $f.distinct_ids -ge 0.5 * $f.frames) "different picture numbers $($f.distinct_ids) of $($f.frames) frames"
        Add-MfCheck "$Id/slot" ($s.state -eq 'Ended(SourceGone)' -and $s.losses -eq 1 -and $s.resumes -eq 0 -and $s.late_returns -eq 0 -and $s.agrees_with_session -eq $true -and $tailOk) "state $($s.state), losses $($s.losses), resumes $($s.resumes), rejected returns $($s.rejected_returns), late returns $($s.late_returns), agrees with the session $($s.agrees_with_session), history $hist"
        if ($Kind -eq 'recreate') {
            $chosenHwnd = $j.windows.a.hwnd
            Add-MfCheck "$Id/recreated" ($null -ne $j.windows.recreated_hwnd -and $j.windows.recreated_hwnd -ne $chosenHwnd) "the chosen window re-created itself with handle $($j.windows.recreated_hwnd) (chosen handle $chosenHwnd); its pictures in the file: $($j.attribution.chosen_recreated)"
        }
        if ($Kind -eq 'respawn') {
            $chosenPid = $j.windows.b.pid
            $alive = $null -ne $j.windows.replacement_ready_ms -and ([double]$j.windows.replacement_ready_ms + 500) -lt [double]$j.wall_ms
            Add-MfCheck "$Id/replacement" ($null -ne $j.windows.replacement -and $j.windows.replacement.pid -ne $chosenPid -and $alive) "a new process with the same title was started: pid $($j.windows.replacement.pid) (chosen pid $chosenPid), ready at $($j.windows.replacement_ready_ms) ms, the worker ended at $($j.wall_ms) ms (ready >= 500 ms before: $alive); its pictures in the file: $($j.attribution.replacement)"
        }
    }
    if ($null -ne $r.left) { Add-MfCheck "$Id/no-leftover" ($r.left -eq 0) "pipeline processes still running after the driver ended: $($r.left)" }
}
function Test-Mf33Refuse([string]$Id, $r, [string]$Kind) {
    $j = $r.json
    if (-not $j -or $j.scenario -ne 'refuse') { Add-MfVerdict "$Id/result" 'FAIL' "no result (exit $($r.exit))"; return }
    Add-MfCheck "$Id/refused" ($j.kind -eq $Kind -and $j.ok -eq $true -and $j.exit -eq 3 -and $j.reason_ok -eq $true -and $j.created_something -eq $false -and $r.exit -eq 0) "kind $($j.kind): exit $($j.exit), reason as expected ($($j.expected)): $($j.reason_ok), created something: $($j.created_something); $($j.refused)"
    if ($null -ne $r.left) { Add-MfCheck "$Id/no-leftover" ($r.left -eq 0) "pipeline processes still running: $($r.left)" }
}

# ------------------------------------------------------------------ the evaluator of CAP-28-I, copied UNCHANGED from scripts/measure-task028-capture.ps1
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

# ------------------------------------------------------------------ the scenario list (shared by the measurement and the self-test)
$selRuns = @(
    @{ id = 'src33a-1'; v = 'SRC-33-A/run1'; pick = 'a'; exp = 0; kind = 'normal'; secs = $SelSeconds; more = @() },
    @{ id = 'src33b-1'; v = 'SRC-33-B/run1'; pick = 'b'; exp = 1; kind = 'normal'; secs = $SelSeconds; more = @() },
    @{ id = 'src33a-2'; v = 'SRC-33-A/run2'; pick = 'a'; exp = 0; kind = 'normal'; secs = $SelSeconds; more = @() },
    @{ id = 'src33b-2'; v = 'SRC-33-B/run2'; pick = 'b'; exp = 1; kind = 'normal'; secs = $SelSeconds; more = @() },
    @{ id = 'src33-close'; v = 'SRC-33-CLOSE'; pick = 'a'; exp = 0; kind = 'close'; secs = 12; more = @('--window-script', '5000:close', '--grace-ms', '2000') },
    @{ id = 'src33-recreate'; v = 'SRC-33-RECREATE'; pick = 'a'; exp = 0; kind = 'recreate'; secs = 12; more = @('--window-script', '5000:recreate', '--grace-ms', '3000') },
    @{ id = 'src33-respawn'; v = 'SRC-33-RESPAWN'; pick = 'b'; exp = 1; kind = 'respawn'; secs = 12; more = @('--window-script', '5000:close', '--respawn', '--grace-ms', '4000') },
    @{ id = 'src33-resume'; v = 'SRC-33-RESUME'; pick = 'b'; exp = 1; kind = 'resume'; secs = $SelSeconds; more = @('--window-script', '2000:minimize;3500:restore', '--grace-ms', '4000') }
)
$refuseKinds = 'other-hwnd', 'other-process', 'bad-created', 'zero-created', 'short-nonce', 'dead-pid', 'duplicate-nonce', 'foreign-class', 'decoy-title', 'no-such-candidate', 'monitor-candidate', 'game-candidate', 'hidden-window'

if ($SelfTest) {
    # ------------------------------------------------------------------ evaluator self-test on development results and mutated copies of them (ONE fact per copy)
    if (-not $SelfTestFrom) { throw '-SelfTest needs -SelfTestFrom <folder with <id>.json results>' }
    $load = { param($n) $p = Join-Path $SelfTestFrom "$n.json"; if (Test-Path -LiteralPath $p) { Get-Content -LiteralPath $p -Raw | ConvertFrom-Json } else { $null } }
    $mut = New-Object System.Collections.Generic.List[object]
    # runs one evaluator on one result and returns ITS verdicts only (they are removed from the shared list again)
    function Invoke-MfJudge([scriptblock]$Judge) { $n0 = $verdicts.Count; & $Judge; $res = @($verdicts | Select-Object -Skip $n0); for ($k = $verdicts.Count - 1; $k -ge $n0; $k--) { $verdicts.RemoveAt($k) }; $res }
    function Add-MfCase([string]$Case, [string]$Expected, $Verdicts) {
        $failed = @($Verdicts | Where-Object status -eq 'FAIL'); $notPass = @($Verdicts | Where-Object status -ne 'PASS')
        $got = if ($Expected -eq 'PASS') { if ($notPass.Count) { 'FAIL' } else { 'PASS' } } else { if ($failed.Count) { 'FAIL' } else { 'PASS' } }
        $detail = if ($Expected -eq 'PASS') { @($notPass | ForEach-Object { "$($_.id): $($_.detail)" }) -join ' | ' } else { @($failed | ForEach-Object id) -join ', ' }
        $mut.Add([pscustomobject]@{ case = $Case; expected = $Expected; got = $got; ok = ($got -eq $Expected); detail = $detail })
    }
    $copyOf = { param($j) $j | ConvertTo-Json -Depth 14 | ConvertFrom-Json }
    $selJudge = { param($run, $json, $left) { Test-Mf33Select 'x' ([pscustomobject]@{ exit = 0; json = $json; left = $left }) $run.exp $run.kind $run.secs }.GetNewClosure() }
    $base = @{}
    foreach ($run in $selRuns) {
        $j = & $load $run.id
        if (-not $j) { $mut.Add([pscustomobject]@{ case = "$($run.id)/original"; expected = 'PASS'; got = 'BLOCKED'; ok = $false; detail = 'result file missing' }); continue }
        $base[$run.id] = $j
        Add-MfCase "$($run.id)/original" 'PASS' (Invoke-MfJudge (& $selJudge $run $j 0))
    }
    $mutations = @(
        @{ on = 'src33a-1'; name = 'a picture of the other window'; f = { param($j) $j.attribution.other = 1; $j.attribution.chosen -= 1 } },
        @{ on = 'src33a-1'; name = 'an unreadable (foreign) picture'; f = { param($j) $j.attribution.unreadable = 1; $j.attribution.chosen -= 1 } },
        @{ on = 'src33a-1'; name = 'a picture with a foreign number'; f = { param($j) $j.attribution.foreign_number = 1; $j.attribution.chosen -= 1 } },
        @{ on = 'src33a-1'; name = 'a picture of the re-created OTHER window'; f = { param($j) $j.attribution.other_recreated = 1; $j.attribution.chosen -= 1 } },
        @{ on = 'src33a-1'; name = 'an empty file'; f = { param($j) $j.attribution.frames = 0; $j.attribution.chosen = 0 } },
        @{ on = 'src33b-1'; name = 'another entry selected'; f = { param($j) $j.worker_lines = @($j.worker_lines | ForEach-Object { $_ -replace '^SELECTED id=1$', 'SELECTED id=0' }) } },
        @{ on = 'src33b-1'; name = 'no grant by the own-test-windows policy'; f = { param($j) $j.worker_lines = @($j.worker_lines | Where-Object { $_ -notlike 'AUTHORIZED*' }) } },
        @{ on = 'src33b-1'; name = 'only one candidate'; f = { param($j) $j.worker_lines = @($j.worker_lines | Where-Object { $_ -notlike 'CANDIDATE id=0*' }) } },
        @{ on = 'src33b-1'; name = 'a candidate not available'; f = { param($j) $j.worker_lines = @($j.worker_lines | ForEach-Object { $_ -replace '^(CANDIDATE id=0 .*)availability=available', '$1availability=hidden (x)' }) } },
        @{ on = 'src33a-1'; name = 'the other window does not cover the chosen one'; f = { param($j) $j.windows.other_above_chosen = $false } },
        @{ on = 'src33a-1'; name = 'the windows do not overlap'; f = { param($j) $j.windows.rect_other = @(100, 0, 1380, 720) } },
        @{ on = 'src33a-1'; name = 'the chosen window came to the top at the end'; f = { param($j) $j.windows.other_above_chosen_end = $false } },
        @{ on = 'src33a-1'; name = 'a loss in a normal run'; f = { param($j) $j.source.losses = 1 } },
        @{ on = 'src33a-1'; name = 'another history'; f = { param($j) $j.source.history = @('Empty', 'Selected', 'Active', 'Ended(UserRequest)') } },
        @{ on = 'src33a-1'; name = 'the slot disagrees with the session'; f = { param($j) $j.source.agrees_with_session = $false } },
        @{ on = 'src33a-1'; name = 'a short file'; f = { param($j) $j.file.frames -= 1 } },
        @{ on = 'src33a-1'; name = 'another picture size'; f = { param($j) $j.file.width = 1920 } },
        @{ on = 'src33a-1'; name = 'a frozen picture'; f = { param($j) $j.file.distinct_ids = 3 } },
        @{ on = 'src33a-1'; name = 'the worker failed'; f = { param($j) $j.worker_exit = 1 } },
        @{ on = 'src33-close'; name = 'the recording went on after the close (stop reason UserRequest)'; f = { param($j) $j.worker.stop_reason = 'UserRequest' } },
        @{ on = 'src33-close'; name = 'the source did not end'; f = { param($j) $j.source.state = 'Active' } },
        @{ on = 'src33-close'; name = 'too few frames before the close'; f = { param($j) $j.file.frames = 59; $j.worker.frames_written = 59 } },
        @{ on = 'src33-close'; name = 'the whole planned length (no stop at the loss)'; f = { param($j) $j.file.frames = 360; $j.worker.frames_written = 360 } },
        @{ on = 'src33-close'; name = 'a frozen picture after the close'; f = { param($j) $j.file.distinct_ids = 2 } },
        @{ on = 'src33-close'; name = 'a late return'; f = { param($j) $j.source.late_returns = 1 } },
        @{ on = 'src33-recreate'; name = 'a picture of the re-created window'; f = { param($j) $j.attribution.chosen_recreated = 3; $j.attribution.chosen -= 3 } },
        @{ on = 'src33-recreate'; name = 'a resume after the re-creation'; f = { param($j) $j.source.resumes = 1 } },
        @{ on = 'src33-recreate'; name = 'no re-creation happened'; f = { param($j) $j.windows.recreated_hwnd = $null } },
        @{ on = 'src33-recreate'; name = 'the re-created window has the chosen handle'; f = { param($j) $j.windows.recreated_hwnd = $j.windows.a.hwnd } },
        @{ on = 'src33-respawn'; name = 'a picture of the replacement process'; f = { param($j) $j.attribution.replacement = 2; $j.attribution.chosen -= 2 } },
        @{ on = 'src33-respawn'; name = 'no replacement was started'; f = { param($j) $j.windows.replacement = $null } },
        @{ on = 'src33-respawn'; name = 'the replacement is the chosen process'; f = { param($j) $j.windows.replacement.pid = $j.windows.b.pid } },
        @{ on = 'src33-respawn'; name = 'the replacement was ready only after the worker ended'; f = { param($j) $j.windows.replacement_ready_ms = [double]$j.wall_ms + 10 } },
        @{ on = 'src33-resume'; name = 'no resume after the restore'; f = { param($j) $j.source.resumes = 0 } },
        @{ on = 'src33-resume'; name = 'a rejected return'; f = { param($j) $j.source.rejected_returns = 1 } }
    )
    foreach ($m in $mutations) {
        $run = $selRuns | Where-Object { $_.id -eq $m.on } | Select-Object -First 1
        if (-not $base.ContainsKey($m.on)) { $mut.Add([pscustomobject]@{ case = "$($m.on)/$($m.name)"; expected = 'FAIL'; got = 'BLOCKED'; ok = $false; detail = 'no original' }); continue }
        $copy = & $copyOf $base[$m.on]
        & $m.f $copy
        Add-MfCase "$($m.on)/$($m.name)" 'FAIL' (Invoke-MfJudge (& $selJudge $run $copy 0))
    }
    if ($base.ContainsKey('src33a-1')) { Add-MfCase 'src33a-1/a process left running' 'FAIL' (Invoke-MfJudge (& $selJudge ($selRuns[0]) $base['src33a-1'] 1)) }
    # refusals: the original, then one fact changed at a time
    $rk = 'monitor-candidate'; $rbase = & $load "src33-refuse-$rk"
    if ($rbase) {
        $refJudge = { param($json, $exit, $left) { Test-Mf33Refuse 'x' ([pscustomobject]@{ exit = $exit; json = $json; left = $left }) $rk }.GetNewClosure() }
        Add-MfCase "refuse/$rk/original" 'PASS' (Invoke-MfJudge (& $refJudge $rbase 0 0))
        foreach ($rm in @(
                @{ name = 'another reason'; f = { param($j) $j.reason_ok = $false } },
                @{ name = 'something was created'; f = { param($j) $j.created_something = $true } },
                @{ name = 'worker exit 1 instead of 3'; f = { param($j) $j.exit = 1 } },
                @{ name = 'the driver judged it not ok'; f = { param($j) $j.ok = $false } },
                @{ name = 'another kind'; f = { param($j) $j.kind = 'game-candidate' } })) {
            $c = & $copyOf $rbase; & $rm.f $c
            Add-MfCase "refuse/$rk/$($rm.name)" 'FAIL' (Invoke-MfJudge (& $refJudge $c 0 0))
        }
        Add-MfCase "refuse/$rk/driver exit 1" 'FAIL' (Invoke-MfJudge (& $refJudge $rbase 1 0))
        Add-MfCase "refuse/$rk/a process left running" 'FAIL' (Invoke-MfJudge (& $refJudge $rbase 0 1))
    } else { $mut.Add([pscustomobject]@{ case = "refuse/$rk/original"; expected = 'PASS'; got = 'BLOCKED'; ok = $false; detail = 'result file missing' }) }
    # regression evaluator (copied from Task 028): the original of a development run, then one fact changed per criterion
    $gbase = & $load 'reg33i-1'
    if ($gbase) {
        $regJudge = { param($json, $exit, $left) { Test-Mf28Local 'x' ([pscustomobject]@{ exit = $exit; json = $json; pipeline_processes_left_running = $left }) 60 $RegSeconds 1920 1080 }.GetNewClosure() }
        $reportedOnly = { param($v) @($v | Where-Object { $_.status -ne 'N/A' }) }
        Add-MfCase 'reg33i-1/original' 'PASS' (& $reportedOnly (Invoke-MfJudge (& $regJudge $gbase 0 0)))
        foreach ($gm in @(
                @{ name = 'stop reason SourceGone'; f = { param($j) $j.worker.stop_reason = 'SourceGone' } },
                @{ name = 'a frame missing in the file'; f = { param($j) $j.file.frames -= 1 } },
                @{ name = 'presentation spacing off by 2 ms'; f = { param($j) $j.file.pts_max_deviation_ms = 2.0 } },
                @{ name = 'metadata probe incomplete'; f = { param($j) $j.file.media_core_probe.state = 'Incomplete' } },
                @{ name = 'an unreadable picture'; f = { param($j) $j.file.unreadable_pictures = 1 } },
                @{ name = 'accounting off by one'; f = { param($j) $j.worker.frames_offered += 1 } },
                @{ name = 'delivery identity off by 50'; f = { param($j) $j.worker.feed_delivered += 50 } },
                @{ name = 'frozen picture'; f = { param($j) $j.file.distinct_ids = 10 } },
                @{ name = 'absent pictures 1 %'; f = { param($j) $j.file.distinct_after_slot0 = [double]$j.file.distinct_after_slot0 - [math]::Ceiling(0.01 * [double]$j.file.span_ids) } },
                @{ name = 'repeats 1 %'; f = { param($j) $j.file.repeated_pictures = [math]::Ceiling(0.01 * [double]$j.file.frames) } },
                @{ name = 'a run of 3 repeats'; f = { param($j) $j.file.file_longest_repeat_run = 3 } },
                @{ name = 'arming 3001 ms'; f = { param($j) $j.worker.arm_ms = 3001 } },
                @{ name = 'no exact comparison'; f = { param($j) $j.worker.dedup_collisions = 0 } })) {
            $c = & $copyOf $gbase; & $gm.f $c
            Add-MfCase "reg33i-1/$($gm.name)" 'FAIL' (Invoke-MfJudge (& $regJudge $c 0 0))
        }
        Add-MfCase 'reg33i-1/a process left running' 'FAIL' (Invoke-MfJudge (& $regJudge $gbase 0 1))
    } else { $mut.Add([pscustomobject]@{ case = 'reg33i-1/original'; expected = 'PASS'; got = 'BLOCKED'; ok = $false; detail = 'result file missing (development part 2)' }) }
    $mut | Format-Table case, expected, got, ok, detail -AutoSize -Wrap | Out-String -Width 220
    if ($Out) { $mut | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Out -Encoding utf8 }
    $wrong = @($mut | Where-Object { -not $_.ok }).Count
    "self-test: $($mut.Count) cases, $wrong not as expected"
    exit $(if ($wrong) { 1 } else { 0 })
}

# ------------------------------------------------------------------ measurement
if (-not $BinDir -or -not $Out) { throw '-BinDir and -Out are required (or -SelfTest)' }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
foreach ($need in 'mf-cap-run.exe', 'mf-rec-worker.exe', 'mf-capwin.exe') { if (-not (Test-Path -LiteralPath (Join-Path $bin $need))) { throw "missing $need in $bin" } }
$driver = Join-Path $bin 'mf-cap-run.exe'
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task033/out/$Generation-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
# pipeline processes = processes started from the frozen folder or from the pinned FFmpeg folder (nothing else of the machine is looked at by name)
$sep = [IO.Path]::DirectorySeparatorChar
$ourDirs = @($bin, $ff.DirectoryName) | ForEach-Object { $_.TrimEnd($sep) + $sep }
function Get-MfLeftCount {
    @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $p = $_.Path; $p -and @($ourDirs | Where-Object { $p.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) }).Count -gt 0 }).Count
}
function Invoke-MfRun([string]$Label, [string[]]$DriverArgs) {
    $so = Join-Path $work "$Label.out.json"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $dp = Start-Process -FilePath $driver -ArgumentList $DriverArgs -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $dp.WaitForExit()
    Start-Sleep -Milliseconds 1500
    $left = Get-MfLeftCount
    $line = Get-Content -LiteralPath $so -ErrorAction SilentlyContinue | Where-Object { $_.StartsWith('{') } | Select-Object -Last 1
    $json = if ($line) { try { $line | ConvertFrom-Json } catch { $null } } else { $null }
    if ($json) { $json | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath (Join-Path $work "$Label.json") -Encoding utf8 }
    [pscustomobject]@{ exit = $dp.ExitCode; wall_s = [math]::Round($sw.Elapsed.TotalSeconds, 1); json = $json; left = $left; pipeline_processes_left_running = $left }
}
$q = { param($s) "`"$s`"" }
$common = @('--ffmpeg', (& $q $ffmpeg), '--ffprobe', (& $q $ffprobe))
$results = [ordered]@{}
$left0 = Get-MfLeftCount
if ($left0 -ne 0) { Add-MfVerdict 'PRE/no-pipeline-process' 'BLOCKED' "$left0 pipeline processes were already running before the measurement" }

if ($Part -in 'all', '1') {
    foreach ($run in $selRuns) {
        $d = Join-Path $work $run.id
        $r = Invoke-MfRun $run.id (@('select', '--select', $run.pick, '--seconds', "$($run.secs)", '--w', '1280', '--h', '720', '--fps', '30', '--encoder', 'nvenc', '--kbps', '8000', '--out', (& $q $d)) + $common + $run.more)
        Test-Mf33Select $run.v $r $run.exp $run.kind $run.secs
        $results[$run.id] = $r
    }
    foreach ($k in $refuseKinds) {
        $id = "src33-refuse-$k"; $d = Join-Path $work $id
        $r = Invoke-MfRun $id (@('refuse', '--kind', $k, '--out', (& $q $d)) + $common)
        Test-Mf33Refuse "SRC-33-REFUSE/$k" $r $k
        $results[$id] = $r
    }
}
if ($Part -in 'all', '2') {
    foreach ($i in 1..$RegRuns) {
        $id = "reg33i-$i"; $d = Join-Path $work $id
        $r = Invoke-MfRun $id (@('record', '--out', (& $q $d), '--w', '1920', '--h', '1080', '--fps', '60', '--hz', '60', '--render', 'd3d', '--pattern', 'local', '--seconds', "$RegSeconds", '--encoder', 'nvenc', '--kbps', '16000') + $common)
        Test-Mf28Local "REG-33-I/run$i" $r 60 $RegSeconds 1920 1080
        $results[$id] = $r
    }
}
$doc = [ordered]@{
    task = 'task033'; generation = $Generation; created = (Get-Date).ToString('s'); part = $Part
    binaries_sha256 = [ordered]@{ driver = (Get-FileHash -LiteralPath $driver -Algorithm SHA256).Hash; worker = (Get-FileHash -LiteralPath (Join-Path $bin 'mf-rec-worker.exe') -Algorithm SHA256).Hash; window = (Get-FileHash -LiteralPath (Join-Path $bin 'mf-capwin.exe') -Algorithm SHA256).Hash }
    parameters = [ordered]@{ sel_seconds = $SelSeconds; reg_seconds = $RegSeconds; reg_runs = $RegRuns; work = $work }
    verdicts = $verdicts
    pass = @($verdicts | Where-Object status -eq 'PASS').Count; fail = @($verdicts | Where-Object status -eq 'FAIL').Count; blocked = @($verdicts | Where-Object status -eq 'BLOCKED').Count; not_applicable_reported_only = @($verdicts | Where-Object status -eq 'N/A').Count
    results = $results
}
$doc | ConvertTo-Json -Depth 12 | Set-Content -LiteralPath $Out -Encoding utf8
$verdicts | Format-Table id, status, detail -AutoSize -Wrap | Out-String -Width 240
"PASS=$($doc.pass) FAIL=$($doc.fail) BLOCKED=$($doc.blocked) N/A(reported only)=$($doc.not_applicable_reported_only)  result: $Out"
if ($doc.fail -gt 0) { exit 1 }
if ($doc.blocked -gt 0) { exit 2 }
