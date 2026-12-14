#requires -Version 7.0
<#
.SYNOPSIS
  MAINTAINED VERSION (Task 037 continuation, L-262, D-263) of scripts/measure-task036-monitor.ps1, which stays unchanged as the frozen historical
  script of mon-g1 / mon-g2 / loc-g1. Differences, and nothing else: (1) in the ui part controls are found ONLY by their stable ids `mf.*`
  (scripts/ui-id-lib.ps1; the fallback to the button name "Nagrywanie okna" is removed); the texts the product shows only as text (monitor rows: mode,
  position, primary, available; the selected-monitor and selected-window labels; the label of the window-list refresh) are interpreted through the
  translation resources of the language the window really uses (its `language` event); (2) -UiLanguages: optional injected Windows-language reading
  for mf-library (`--ui-languages`); empty = the real automatic choice. Criteria, thresholds and ids are unchanged; LIVE_MONITOR_CAPTURE_RELEASED
  stays false and no monitor picture is ever taken (worker and ui parts are metadata and refusals only).

  Measurements of Task 036 (Phase 06-H, monitor chosen by the user, ADR 0068). Evidence categories are kept apart and never substitute each other:
    sim     category 3 - the COMMON recording engine with a SYNTHETIC monitor topology and a SYNTHETIC picture source (test tool mf-monitor-sim; it never
            reads the real topology and never creates a capture item), decoded file checked.
    worker  category 1 - the PRODUCT worker mf-rec-worker with the REAL display topology, METADATA ONLY (`--list-monitors`: CCD + HMONITOR facts, no
            picture), the user-selected monitor policy and the BLOCKED live monitor backend: every start is refused before any capture item.
    ui      category 2 - the REAL mf-library window (own instance, own data folder, own event log) driven through UI Automation patterns of its own
            accessibility tree (Invoke/SelectionItem only, no mouse, no keyboard): source mode, monitor list, choice, refresh, hotkey refusal (WM_HOTKEY
            posted to its own registrar thread by the test tool mf-hotkey-post, test combination Ctrl+Alt+Shift+F24 only).
  Category 4 - real capture of a monitor - is NOT RUN: not authorised. Nothing here takes a screenshot, a thumbnail or a picture of a monitor; no window
  of any other application is read; no setting of Windows is changed. Run it from a FROZEN binary directory (scripts/freeze-measurement.ps1, mon-gN).

.DESCRIPTION
  Criteria - registered here BEFORE the first official run (development runs are not official). They are not relaxed after an official result is seen. A
  criterion that cannot be evaluated is BLOCKED, a registered scenario that did not run is NOT RUN - never PASS. No run is repeated to reach a PASS.

  Part sim (mf-monitor-sim, 4 s at 30 fps, 640x360, two monitors with the same name on two connectors):
    MON-36-S-RECORD      record: finalised and complete, stop UserRequest, 640x360, every decoded picture readable, numbers never go back, no picture of
                         another monitor, no loss, exactly one synthetic feed released.
    MON-36-S-LOSS-SAME   loss-same (the chosen monitor changes its mode at picture 45 and is back 400 ms later): complete; exactly 1 loss and 1 resume,
                         0 rejected returns; numbers past 45 recorded (the same monitor resumed); readable, monotonic, no other monitor; feed released.
    MON-36-S-NO-SWITCH   loss-other (at picture 45 the chosen monitor is unplugged and ANOTHER monitor gets its handle and reports itself): finalised, stop
                         SourceGone, 0 resumes, >= 1 rejected return in the session AND in the source slot, no picture of the other monitor, every number
                         below 45; feed released.
    MON-36-S-NEG-CONTROL loss-other with `--mutate accept-other` (the synthetic source records the other monitor anyway): the tool's verdict is FAIL and the
                         file holds > 0 pictures of the other monitor - the file check detects a switch to another monitor.
    MON-36-S-STALE-GRANT stale-grant (another monitor moves between the grant and the start): refused at the start as an identity change; no recording
                         folder.
    MON-36-S-INIT-ERROR  init-error (the synthetic backend fails to initialise): the recording reports a fault, 0 frames written, the feed was released.
    MON-36-S-AMBIGUOUS   ambiguous (the chosen source is shown on two physical monitors - clone): refused at the selection, nothing selected.
    MON-36-S-DISCONNECT  disconnect-before-start: refused at the authorisation, no grant.
    MON-36-S-ID-REUSE    id-reuse (the handle of the choice now names another monitor): refused at the authorisation as another identity, no grant.
  Part worker (product mf-rec-worker; a fresh random salt per run; revision 2: the real topology is only LISTED (metadata, its own process) and no
  worker start ever names a real monitor - see REVISION 2 below):
    MON-36-W-LIST        `--list-monitors` exit 0; `MONITORS entries=N` equals the number of MONITOR lines; N >= 1 (else BLOCKED: no monitor to test);
                         the header reports `released=false` (the compiled live-capture block); no line holds a device path (`\\?\`, `#{`, `DISPLAY#`).
    SAFETY PRECONDITION  (independent review, MEDIUM; added before any official run; kept in revision 2 for every worker start) the worker runs and the whole ui part run ONLY
                         when the listing binary reports `released=false`; otherwise they are not started (their criteria FAIL: "precondition"). Every
                         worker run is read line by line and KILLED at the first `STARTED` or `CAPTURING` line (recorded as `killed`, criterion FAIL).
                         This limits - it does not replace - the code block; the static rules in the gates run before freezing the generation.
    REVISION 2 (2026-12-13, coordinator follow-up of Task 036 §3; registered before its first run): no worker run is EVER given an identity of a REAL
    monitor. Revision 1 (generation mon-g1) gave the product worker the exact identity of every available real monitor (MON-36-W-BLOCKED) and real
    handles/names to the other refusals, so a regression of the block could have captured a real monitor before the kill at STARTED/CAPTURING. Retired
    from this script (their mon-g1 results stay as recorded; they are never run again) and replaced by deterministic tests on SYNTHETIC identities and
    controlled inputs that never reach a real backend (run in every quality gate):
      MON-36-W-BLOCKED, MON-36-W-FORGED    -> capture-win source_monitor::tests::the_block_is_a_constant_and_the_backend_refuses_even_a_valid_grant...,
                                              ...::the_block_precedes_every_later_check_of_the_backend_for_synthetic_inputs,
                                              ...::a_grant_built_outside_the_policy_never_opens..., wgc::tests::open_monitor_refuses_a_synthetic_identity...
      MON-36-W-NO-CONFIRM, -OTHER-CONFIRM,  -> source_monitor::tests::the_policy_grants_only_the_confirmed_identical_available_monitor (no choice, another
      -OTHER-SALT                              monitor, another salt, stale topology, disconnect, unavailable)
      (reachability)                       -> tests/source_rule.rs the_live_monitor_path_is_reachable_only_through_the_blocked_backend and
                                              the_only_monitor_item_is_behind_the_block_and_the_identity_checks (static, nothing executed)
      MON-36-U-HOTKEY                      -> library-app recorder_ui::tests::a_monitor_choice_starts_nothing_and_the_blocked_backend_refuses_button_and_hotkey_alike
                                              (synthetic topology; button, hotkey and the start path refused, mode and choice unchanged)
    The worker runs below use ONE synthetic identity `m1:MF-SYNTHETIC-NO-SUCH-DISPLAY:5157:7:1ffff:7e57:f1f1:70b0` (an invented GDI name that no display
    has, an invented handle, invented tokens). The script refuses to start a worker whose arguments contain any identity of the real listing (counted).
    MON-36-W2-SYNTH-SELECT  the synthetic identity, its confirmation and the salt: exit 3, `REFUSED select:` (not in the topology); no STARTED, no folder,
                         not killed.
    MON-36-W-STANDIN     a stand-in monitor under the window policies: exit 3, `REFUSED authorize:` with "Phase 06-H"; no folder.   (unchanged, synthetic)
    MON-36-W2-NO-SALT    the synthetic user-monitor entry without `--id-salt`: exit 2 (bad command line), nothing selected (no SELECTED line); no folder.
    MON-36-W2-MIXED      a user-window and the synthetic user-monitor entry in one run: refused before any authorisation - exit 2 (mixing rule) or exit 3
                         `REFUSED select:` - no AUTHORIZED line, no folder, not killed. (Development run dev-r2, before any official run: the worker checks
                         "not both" only AFTER a successful selection, and a synthetic identity is refused at the selection, so the mixing rule itself is
                         not reached without a real identity; revision 1 / mon-g1 reached it. Recorded, not hidden.)
    MON-36-W2-SYNTHETIC-ONLY  every user-monitor value and every `--confirmed` value given to a worker names the synthetic device (>= 3 values) and no
                         worker start was refused by the script for holding an identity of the real listing (count 0).
    MON-36-W-NO-ITEM     across all worker runs: no `MONITOR-ITEMS attempted=` value other than 0, no STARTED line, no worker left running.   (unchanged)
  Part ui (mf-library, window scope own:<a process that does not exist> = no window listed; revision 2: no hotkey settings, nothing is started):
    MON-36-U-MODE        the recorder window opens (control id mf.rec.open, else the button "Nagrywanie okna"); invoking mf.rec.mode.monitor gives a `mode`
                         event "monitor" and a `monitor-list` event; its entries/available equal the worker's MON-36-W-LIST counts (same topology).
    MON-36-U-LIST        the list shows exactly `entries` items with ids mf.rec.monitor-item.<i>; every item shows the mode (" Hz · ") and the position
                         ("pozycja ("); when the worker listed a primary monitor, one item is marked "(główny)". Item texts are not stored, only counts.
    MON-36-U-SELECT      selecting the first AVAILABLE item (none -> BLOCKED) gives a `select` event (mode monitor); 1.5 s later the status is still "Gotowe",
                         no worker process and no worker-started event, the start control (mf.rec.start) is disabled, the selection label (mf.rec.selected)
                         starts with "Wybrany monitor:" and is not "brak".
    (MON-36-U-HOTKEY     retired in revision 2: it tried a start with a REAL monitor selected; see the replacement above. No hotkey is registered.)
    MON-36-U-REFRESH     invoking mf.rec.refresh -> one more `monitor-list` event with the same counts; no `selection-dropped`; the selection label unchanged.
    MON-36-U-BACK        invoking mf.rec.mode.window -> `mode` event "window"; the control "Odśwież listę okien" is shown; the window choice is "Wybrane: brak".
    MON-36-U-LOG         the event log holds no GDI name (`DISPLAY`), no backslash path, no `name` field; worker-started events: 0 in the whole part.
    MON-36-U-EXIT        the library closes on WM_CLOSE with exit 0 and no process of the generation is left.

  Self-test: `-SelfTest -SelfTestFrom <result json>` re-evaluates a recorded run with mutated facts; every mutation must turn its criterion into FAIL.
#>
param(
    [string]$BinDir = '',
    [string]$Generation = 'dev',
    [string]$Out = '',
    [ValidateSet('all', 'sim', 'worker', 'ui')][string]$Part = 'all',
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
function ConvertTo-MfJsonLine($o) { $o | ConvertTo-Json -Compress -Depth 8 }

# ------------------------------------------------------------------ evaluation (pure: the recorded facts -> verdicts)
function Test-MfSim($s) {
    $g = { param($n) Get-MfProp $s $n }
    $r = & $g 'record'
    Add-MfCheck 'MON-36-S-RECORD' ($r -and $r.ok -and $r.finalized -and $r.complete -and $r.stop_reason -eq 'Some(UserRequest)' -and $r.w -eq 640 -and $r.h -eq 360 -and $r.unreadable -eq 0 -and $r.monotonic -and $r.other_frames -eq 0 -and $r.losses -eq 0 -and $r.feeds_dropped -eq 1 -and $r.decoded -ge 1) (ConvertTo-MfJsonLine $r)
    $r = & $g 'loss_same'
    Add-MfCheck 'MON-36-S-LOSS-SAME' ($r -and $r.ok -and $r.complete -and $r.losses -eq 1 -and $r.resumes -eq 1 -and $r.rejected_rebinds -eq 0 -and $r.max_index -gt 45 -and $r.unreadable -eq 0 -and $r.monotonic -and $r.other_frames -eq 0 -and $r.feeds_dropped -eq 1) (ConvertTo-MfJsonLine $r)
    $r = & $g 'loss_other'
    Add-MfCheck 'MON-36-S-NO-SWITCH' ($r -and $r.ok -and $r.finalized -and $r.stop_reason -eq 'Some(SourceGone)' -and $r.resumes -eq 0 -and $r.rejected_rebinds -ge 1 -and $r.slot_rejected_returns -ge 1 -and $r.other_frames -eq 0 -and $r.max_index -lt 45 -and $r.feeds_dropped -eq 1) (ConvertTo-MfJsonLine $r)
    $r = & $g 'loss_other_mutated'
    Add-MfCheck 'MON-36-S-NEG-CONTROL' ($r -and $r.mutate -eq $true -and $r.ok -eq $false -and $r.other_frames -gt 0) (ConvertTo-MfJsonLine $r)
    $r = & $g 'stale_grant'
    Add-MfCheck 'MON-36-S-STALE-GRANT' ($r -and $r.ok -and $r.stage -eq 'start' -and "$($r.refused)" -like '*changed*' -and $r.created_something -eq $false) (ConvertTo-MfJsonLine $r)
    $r = & $g 'init_error'
    Add-MfCheck 'MON-36-S-INIT-ERROR' ($r -and $r.ok -and ("$($r.fault)" -ne '' -or "$($r.error)" -ne '') -and [int]$r.frames_written -eq 0 -and $r.feeds_dropped -eq 1) (ConvertTo-MfJsonLine $r)
    $r = & $g 'ambiguous'
    Add-MfCheck 'MON-36-S-AMBIGUOUS' ($r -and $r.ok -and $r.stage -eq 'select' -and "$($r.refused)" -like 'Err(*') (ConvertTo-MfJsonLine $r)
    $r = & $g 'disconnect'
    Add-MfCheck 'MON-36-S-DISCONNECT' ($r -and $r.ok -and $r.stage -eq 'authorize' -and "$($r.refused)" -like 'Err(*') (ConvertTo-MfJsonLine $r)
    $r = & $g 'id_reuse'
    Add-MfCheck 'MON-36-S-ID-REUSE' ($r -and $r.ok -and $r.stage -eq 'authorize' -and "$($r.refused)" -like '*IdentityChanged*') (ConvertTo-MfJsonLine $r)
}
function Test-MfRun($r, [int]$Exit, [string]$Refused, [string]$Like) {
    $r -and $r.exit -eq $Exit -and "$($r.refused)" -like "$Refused*" -and "$($r.refused)" -like "*$Like*" -and -not $r.started -and -not $r.folder -and -not $r.killed
}
function Test-MfWorker($w) {
    $l = Get-MfProp $w 'list'
    if (-not $l -or $l.exit -ne 0) { Add-MfCheck 'MON-36-W-LIST' $false (ConvertTo-MfJsonLine $l) }
    elseif ($l.entries -lt 1) { Add-MfVerdict 'MON-36-W-LIST' 'BLOCKED' 'no monitor listed' }
    else { Add-MfCheck 'MON-36-W-LIST' ($l.entries -eq $l.lines -and -not $l.device_path_seen -and $l.released -eq 'false') "entries $($l.entries), lines $($l.lines), available $($l.available), primary $($l.primary), released $($l.released), device path seen $($l.device_path_seen)" }
    if ($l -and $l.released -ne 'false') { foreach ($id in 'MON-36-W2-SYNTH-SELECT', 'MON-36-W-STANDIN', 'MON-36-W2-NO-SALT', 'MON-36-W2-MIXED') { Add-MfVerdict $id 'FAIL' "precondition: the binary reports released=$($l.released); no worker start was attempted" }; return }
    $one = { param($id, $key, $exit, $ref, $like) $r = Get-MfProp $w $key; if (-not $r) { Add-MfVerdict $id 'NOT RUN' 'not executed' } else { Add-MfCheck $id (Test-MfRun $r $exit $ref $like) (ConvertTo-MfJsonLine $r) } }
    & $one 'MON-36-W2-SYNTH-SELECT' 'synth_select' 3 'REFUSED select:' ''
    & $one 'MON-36-W-STANDIN' 'standin' 3 'REFUSED authorize:' 'Phase 06-H'
    $r = Get-MfProp $w 'no_salt'
    if (-not $r) { Add-MfVerdict 'MON-36-W2-NO-SALT' 'NOT RUN' 'not executed' } else { Add-MfCheck 'MON-36-W2-NO-SALT' ($r.exit -eq 2 -and -not $r.selected -and -not $r.folder -and -not $r.killed) (ConvertTo-MfJsonLine $r) }
    $r = Get-MfProp $w 'mixed'
    if (-not $r) { Add-MfVerdict 'MON-36-W2-MIXED' 'NOT RUN' 'not executed' } else { Add-MfCheck 'MON-36-W2-MIXED' (($r.exit -eq 2 -or ($r.exit -eq 3 -and "$($r.refused)" -like 'REFUSED select:*')) -and -not $r.authorized -and -not $r.folder -and -not $r.killed) (ConvertTo-MfJsonLine $r) }
    $dev = @(Get-MfProp $w 'start_devices'); $realPassed = [int](Get-MfProp $w 'real_ids_refused')
    Add-MfCheck 'MON-36-W2-SYNTHETIC-ONLY' ($dev.Count -ge 3 -and @($dev | Where-Object { $_ -cne 'MF-SYNTHETIC-NO-SUCH-DISPLAY' }).Count -eq 0 -and $realPassed -eq 0) "monitor identity values given to workers: $($dev.Count), devices: $(@($dev | Select-Object -Unique) -join ','); starts refused for a real identity: $realPassed"
    $all = @(Get-MfProp $w 'all_items')
    Add-MfCheck 'MON-36-W-NO-ITEM' (@($all | Where-Object { $_ -ne '0' }).Count -eq 0 -and [int](Get-MfProp $w 'any_started') -eq 0 -and [int](Get-MfProp $w 'left') -eq 0) "MONITOR-ITEMS values: $($all -join ','); STARTED lines $(Get-MfProp $w 'any_started'); workers left $(Get-MfProp $w 'left')"
}
function Test-MfUi($u, $w) {
    if (-not $u -or (Get-MfProp $u 'error')) { foreach ($id in 'MON-36-U-MODE', 'MON-36-U-LIST', 'MON-36-U-SELECT', 'MON-36-U-REFRESH', 'MON-36-U-BACK', 'MON-36-U-LOG', 'MON-36-U-EXIT') { Add-MfVerdict $id 'FAIL' "the part did not complete: $(Get-MfProp $u 'error')" }; return }
    $l = Get-MfProp $w 'list'
    $eqList = $l -and $u.list_entries -eq $l.entries -and $u.list_available -eq $l.available
    Add-MfCheck 'MON-36-U-MODE' ($u.opened -and $u.mode_monitor_event -and $u.list_event -and $eqList) "opened $($u.opened) (by id $($u.opened_by_id)); mode event $($u.mode_monitor_event); list event $($u.list_event) $($u.list_entries)/$($u.list_available) vs worker $($l.entries)/$($l.available)"
    $primaryOk = (-not $l -or [int]$l.primary -eq 0) -or [int]$u.items_primary -eq 1
    Add-MfCheck 'MON-36-U-LIST' ($u.items -eq $u.list_entries -and $u.items_with_mode -eq $u.items -and $u.items_with_position -eq $u.items -and $primaryOk) "items $($u.items) (with mode $($u.items_with_mode), with position $($u.items_with_position), primary-marked $($u.items_primary))"
    if (-not $u.select_tried) { Add-MfVerdict 'MON-36-U-SELECT' 'BLOCKED' 'no available monitor item'; Add-MfVerdict 'MON-36-U-REFRESH' 'BLOCKED' 'no selection' }
    else {
        # the idle state in the language the window used (its own language event), from the translation resources
        $idleLike = "$($u.idle_like)"   # stored at measurement time (resources of the window's language)
        Add-MfCheck 'MON-36-U-SELECT' ($u.select_event -and $idleLike.Length -gt 5 -and $u.select_status -like $idleLike -and $u.select_workers -eq 0 -and $u.start_enabled -eq $false -and "$($u.selected_label)" -like 'Wybrany monitor:*' -and "$($u.selected_label)" -notlike 'Wybrany monitor: brak*') "select event $($u.select_event); status '$($u.select_status)'; workers $($u.select_workers); start enabled $($u.start_enabled); label starts '$("$($u.selected_label)".Split(':')[0])', none $("$($u.selected_label)" -like 'Wybrany monitor: brak*')"
        Add-MfCheck 'MON-36-U-REFRESH' ($u.refresh_event -and $u.refresh_same_counts -and $u.refresh_dropped -eq 0 -and $u.refresh_label_same) "event $($u.refresh_event); same counts $($u.refresh_same_counts); dropped $($u.refresh_dropped); label same $($u.refresh_label_same)"
    }
    Add-MfCheck 'MON-36-U-BACK' ($u.back_event -and $u.back_window_refresh -and "$($u.back_window_label)" -like 'Wybrane: brak*') "mode event $($u.back_event); window refresh shown $($u.back_window_refresh); label '$($u.back_window_label)'"
    Add-MfCheck 'MON-36-U-LOG' (-not $u.log_display -and -not $u.log_backslash -and -not $u.log_name -and $u.log_worker_started -eq 0) "DISPLAY $($u.log_display); backslash path $($u.log_backslash); name field $($u.log_name); worker-started $($u.log_worker_started)"
    Add-MfCheck 'MON-36-U-EXIT' ($u.exit_code -eq 0 -and -not $u.exit_killed -and $u.left -eq 0) "exit $($u.exit_code) killed $($u.exit_killed); left $($u.left)"
}
function Invoke-MfEvaluate($doc) {
    $verdicts.Clear()
    if (Get-MfProp $doc 'sim') { Test-MfSim $doc.sim }
    if (Get-MfProp $doc 'worker') { Test-MfWorker $doc.worker }
    if (Get-MfProp $doc 'ui') { Test-MfUi $doc.ui (Get-MfProp $doc 'worker') }
    ,$verdicts.ToArray()
}

# ------------------------------------------------------------------ self-test (criteria must detect errors)
. (Join-Path $PSScriptRoot 'ui-id-lib.ps1')   # controls by their stable ids only (no name lookup, no click fallback); resources also used by the evaluator
if ($SelfTest) {
    $base = Get-Content -LiteralPath $SelfTestFrom -Raw | ConvertFrom-Json -Depth 40
    $clone = { $base | ConvertTo-Json -Depth 40 | ConvertFrom-Json -Depth 40 }
    $muts = @(
        @('S record other monitor', { param($d) $d.sim.record.other_frames = 3 }, 'MON-36-S-RECORD'),
        @('S record unreadable', { param($d) $d.sim.record.unreadable = 1 }, 'MON-36-S-RECORD'),
        @('S loss-same no resume', { param($d) $d.sim.loss_same.resumes = 0 }, 'MON-36-S-LOSS-SAME'),
        @('S no-switch resumed on other', { param($d) $d.sim.loss_other.resumes = 1 }, 'MON-36-S-NO-SWITCH'),
        @('S no-switch other pictures', { param($d) $d.sim.loss_other.other_frames = 5 }, 'MON-36-S-NO-SWITCH'),
        @('S neg-control blind', { param($d) $d.sim.loss_other_mutated.other_frames = 0 }, 'MON-36-S-NEG-CONTROL'),
        @('S stale started', { param($d) $d.sim.stale_grant.created_something = $true }, 'MON-36-S-STALE-GRANT'),
        @('S init leak', { param($d) $d.sim.init_error.feeds_dropped = 0 }, 'MON-36-S-INIT-ERROR'),
        @('S ambiguous accepted', { param($d) $d.sim.ambiguous.ok = $false }, 'MON-36-S-AMBIGUOUS'),
        @('W list device path', { param($d) $d.worker.list.device_path_seen = $true }, 'MON-36-W-LIST'),
        @('W released binary', { param($d) $d.worker.list.released = 'true' }, 'MON-36-W-LIST'),
        @('W released no start', { param($d) $d.worker.list.released = 'true' }, 'MON-36-W2-SYNTH-SELECT'),
        @('W2 synth selected', { param($d) $d.worker.synth_select.refused = 'REFUSED authorize: x' }, 'MON-36-W2-SYNTH-SELECT'),
        @('W2 synth started', { param($d) $d.worker.synth_select.started = $true }, 'MON-36-W2-SYNTH-SELECT'),
        @('W2 synth killed', { param($d) $d.worker.synth_select.killed = $true }, 'MON-36-W2-SYNTH-SELECT'),
        @('W2 synth folder', { param($d) $d.worker.synth_select.folder = $true }, 'MON-36-W2-SYNTH-SELECT'),
        @('W standin granted', { param($d) $d.worker.standin.refused = 'REFUSED start: x' }, 'MON-36-W-STANDIN'),
        @('W2 no-salt selected', { param($d) $d.worker.no_salt.selected = $true }, 'MON-36-W2-NO-SALT'),
        @('W2 mixed authorized', { param($d) $d.worker.mixed.authorized = $true }, 'MON-36-W2-MIXED'),
        @('W2 mixed other refusal', { param($d) $d.worker.mixed.exit = 3; $d.worker.mixed.refused = 'REFUSED start: x' }, 'MON-36-W2-MIXED'),
        @('W2 real identity offered', { param($d) $d.worker.real_ids_refused = 1 }, 'MON-36-W2-SYNTHETIC-ONLY'),
        @('W2 real device given', { param($d) $d.worker.start_devices = @('MF-SYNTHETIC-NO-SUCH-DISPLAY', 'DISPLAY1', 'MF-SYNTHETIC-NO-SUCH-DISPLAY') }, 'MON-36-W2-SYNTHETIC-ONLY'),
        @('W2 too few values', { param($d) $d.worker.start_devices = @('MF-SYNTHETIC-NO-SUCH-DISPLAY') }, 'MON-36-W2-SYNTHETIC-ONLY'),
        @('W item attempted', { param($d) $d.worker.all_items = @('0', '1') }, 'MON-36-W-NO-ITEM'),
        @('U list count differs', { param($d) $d.ui.list_entries = [int]$d.ui.list_entries + 1 }, 'MON-36-U-MODE'),
        @('U item without mode', { param($d) $d.ui.items_with_mode = [int]$d.ui.items - 1 }, 'MON-36-U-LIST'),
        @('U select started', { param($d) $d.ui.select_workers = 1 }, 'MON-36-U-SELECT'),
        @('U start enabled', { param($d) $d.ui.start_enabled = $true }, 'MON-36-U-SELECT'),
        @('U refresh dropped', { param($d) $d.ui.refresh_dropped = 1 }, 'MON-36-U-REFRESH'),
        @('U back not window', { param($d) $d.ui.back_window_refresh = $false }, 'MON-36-U-BACK'),
        @('U log name', { param($d) $d.ui.log_display = $true }, 'MON-36-U-LOG'),
        @('U exit killed', { param($d) $d.ui.exit_killed = $true }, 'MON-36-U-EXIT')
    )
    $baseV = Invoke-MfEvaluate $base
    $cases = @(); $okAll = $true
    foreach ($m in $muts) {
        $bv = @($baseV | Where-Object id -eq $m[2] | Select-Object -First 1)
        $d = & $clone
        try { & $m[1] $d } catch { $cases += [pscustomobject]@{ mutation = $m[0]; criterion = $m[2]; result = 'NOT APPLICABLE'; detail = $_.Exception.Message }; continue }
        $v = @((Invoke-MfEvaluate $d) | Where-Object id -eq $m[2] | Select-Object -First 1)
        $detected = $bv -and $bv.status -eq 'PASS' -and $v -and $v.status -eq 'FAIL'
        if (-not $detected) { $okAll = $false }
        $cases += [pscustomobject]@{ mutation = $m[0]; criterion = $m[2]; base = $bv.status; mutated = $v.status; detected = $detected }
    }
    $cases | Format-Table -AutoSize | Out-String -Width 200 | Write-Output
    if ($Out) { [pscustomobject]@{ from = $SelfTestFrom; cases = $cases; ok = $okAll } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8 }
    exit $(if ($okAll) { 0 } else { 1 })
}

# ------------------------------------------------------------------ measurement
if (-not $BinDir -or -not $Out) { throw '-BinDir and -Out are required (or -SelfTest)' }
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }

$bin = (Resolve-Path -LiteralPath $BinDir).Path
foreach ($n in 'mf-library.exe', 'mf-rec-worker.exe', 'mf-monitor-sim.exe', 'mf-hotkey-post.exe') { if (-not (Test-Path -LiteralPath (Join-Path $bin $n))) { throw "missing $n in $bin" } }
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task036/out/$Generation-$Part-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$sep = [IO.Path]::DirectorySeparatorChar
$ourDirs = @($bin.TrimEnd($sep) + $sep)
function Get-MfOurProcs([string]$Name = '') {
    @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $pp = try { $_.Path } catch { $null }; $pp -and ($Name -eq '' -or $_.ProcessName -eq $Name) -and @($ourDirs | Where-Object { $pp.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) }).Count -gt 0 })
}
$doc = [ordered]@{ task = 'task037-ui-monitor'; generation = $Generation; part = $Part; ui_languages = $UiLanguages; bin = $bin; started = (Get-Date).ToString('s'); categories = [ordered]@{ '1' = 'model/policy (worker part, unit tests in the gates)'; '2' = 'UI (ui part)'; '3' = 'common engine + synthetic source (sim part)'; '4' = 'real monitor capture: NOT RUN (not authorised)' } }

if ($Part -in 'all', 'sim') {
    $s = [ordered]@{}
    $sim = Join-Path $bin 'mf-monitor-sim.exe'
    foreach ($c in @(@('record', 'record', @()), @('loss_same', 'loss-same', @()), @('loss_other', 'loss-other', @()), @('loss_other_mutated', 'loss-other', @('--mutate', 'accept-other')),
            @('stale_grant', 'stale-grant', @()), @('init_error', 'init-error', @()), @('ambiguous', 'ambiguous', @()), @('disconnect', 'disconnect-before-start', @()), @('id_reuse', 'id-reuse', @()))) {
        $a = @('--scenario', $c[1], '--ffmpeg', $ffmpeg, '--ffprobe', $ffprobe, '--out', (Join-Path $work "sim-$($c[0])"), '--seconds', '4', '--fps', '30') + $c[2]
        $o = & $sim @a 2>$null | Where-Object { $_.StartsWith('{') } | Select-Object -Last 1
        $j = if ($o) { try { $o | ConvertFrom-Json } catch { $null } } else { $null }
        if ($j) { $j | Add-Member -NotePropertyName exit -NotePropertyValue $LASTEXITCODE -Force }
        $s[$c[0]] = $j
    }
    $doc.sim = [pscustomobject]$s
}

if ($Part -in 'all', 'worker', 'ui') {
    # the worker part also gives the UI part its reference counts
    $w = [ordered]@{}
    $worker = Join-Path $bin 'mf-rec-worker.exe'
    $salt = -join ((1..8) | ForEach-Object { '{0:x2}' -f (Get-Random -Minimum 1 -Maximum 256) })
    $lines = @(& $worker --list-monitors --id-salt $salt 2>$null)
    $head = $lines | Where-Object { $_ -like 'MONITORS *' } | Select-Object -First 1
    $mon = @($lines | Where-Object { $_ -like 'MONITOR id=*' })
    $num = { param($k) if ($head -match "$k=(\d+)") { [int]$Matches[1] } else { -1 } }
    $released = if ($head -match 'released=(\w+)') { $Matches[1] } else { 'missing' }
    $w.list = [pscustomobject]@{ exit = $LASTEXITCODE; entries = (& $num 'entries'); available = (& $num 'available'); lines = $mon.Count; primary = @($mon | Where-Object { $_ -like '* primary=true *' }).Count; released = $released
        device_path_seen = [bool](@($lines | Where-Object { $_.Contains('\\?\') -or $_.Contains('#{') -or $_.Contains('DISPLAY#') }).Count) }
    # revision 2: the identities of the real listing are kept ONLY to refuse any worker start that would contain one of them (never passed on)
    $listed = @($mon | ForEach-Object { ($_ -split ' ')[1].Substring(3) } | Where-Object { $_ })
    $script:safe = ($released -eq 'false')
    $synth = 'm1:MF-SYNTHETIC-NO-SUCH-DISPLAY:5157:7:1ffff:7e57:f1f1:70b0'
    $startDevices = New-Object System.Collections.Generic.List[string]
    $script:realRefused = 0
    $all = New-Object System.Collections.Generic.List[string]
    $started = 0
    function Invoke-MfWorker([string]$Label, [string[]]$A) {
        $dir = Join-Path $work "w-$Label"
        # revision 2 guard: a start that holds an identity of the real listing is never made (counted, criterion MON-36-W2-SYNTHETIC-ONLY)
        if (@($A | Where-Object { $x = $_; @($listed | Where-Object { $x.Contains($_) }).Count -gt 0 }).Count -gt 0) { $script:realRefused++; return $null }
        for ($i = 0; $i -lt $A.Count; $i++) {
            $val = if ($A[$i].StartsWith('user-monitor:')) { $A[$i].Substring('user-monitor:'.Length) } elseif ($i -gt 0 -and $A[$i - 1] -eq '--confirmed') { $A[$i] } else { $null }
            if ($val) { $startDevices.Add((($val -split ':') + @('', ''))[1]) }
        }
        # read line by line; KILL at the first STARTED / CAPTURING line (SAFETY PRECONDITION)
        $psi = [Diagnostics.ProcessStartInfo]::new($worker)
        foreach ($x in @($A + @('--ffmpeg', $ffmpeg, '--out', $dir, '--seconds', '5'))) { $psi.ArgumentList.Add($x) }
        $psi.RedirectStandardOutput = $true; $psi.RedirectStandardError = $true; $psi.UseShellExecute = $false
        $pr = [Diagnostics.Process]::Start($psi)
        $null = $pr.StandardError.ReadToEndAsync()
        $o = New-Object System.Collections.Generic.List[string]; $killed = $false
        while ($null -ne ($line = $pr.StandardOutput.ReadLine())) {
            $o.Add($line)
            if ($line -like 'STARTED *' -or $line -like 'CAPTURING*') { try { $pr.Kill($true) } catch { Write-Verbose 'already ended' }; $killed = $true; break }
        }
        $pr.WaitForExit()
        $code = $pr.ExitCode
        $o = $o.ToArray()
        $items = @($o | Where-Object { $_ -like 'MONITOR-ITEMS attempted=*' } | ForEach-Object { $_.Substring('MONITOR-ITEMS attempted='.Length) })
        foreach ($i in $items) { $all.Add($i) }
        $st = [bool](@($o | Where-Object { $_ -like 'STARTED *' }).Count)
        if ($st) { $script:started++ }
        [pscustomobject]@{ exit = $code; refused = (@($o | Where-Object { $_ -like 'REFUSED *' }) | Select-Object -First 1); items = ($items | Select-Object -First 1); started = $st
            capturing = [bool](@($o | Where-Object { $_ -like 'CAPTURING*' }).Count); selected = [bool](@($o | Where-Object { $_ -like 'SELECTED *' }).Count)
            authorized = [bool](@($o | Where-Object { $_ -like 'AUTHORIZED *' }).Count); folder = (Test-Path -LiteralPath $dir); killed = $killed }
    }
    if ($script:safe) {
        $w.synth_select = Invoke-MfWorker 'synth-select' @('--candidate', "user-monitor:$synth", '--confirmed', $synth, '--id-salt', $salt)
        $w.standin = Invoke-MfWorker 'standin' @('--candidate', 'monitor:STAND-IN-MONITOR:77:0')
        $w.no_salt = Invoke-MfWorker 'no-salt' @('--candidate', "user-monitor:$synth", '--confirmed', $synth)
        $w.mixed = Invoke-MfWorker 'mixed' @('--candidate', "user-monitor:$synth", '--candidate', 'user-window:1:1:1', '--select', '0', '--scope', 'own:1:1', '--confirmed', $synth, '--id-salt', $salt)
    }
    Start-Sleep -Milliseconds 500
    $w.all_items = $all.ToArray(); $w.any_started = $started; $w.left = @(Get-MfOurProcs 'mf-rec-worker').Count
    $w.start_devices = $startDevices.ToArray(); $w.real_ids_refused = $script:realRefused
    $doc.worker = [pscustomobject]$w
}

if ($Part -in 'all', 'ui') {
    $u = [ordered]@{}
    if (-not $script:safe) { $u.error = 'precondition: the listing binary does not report released=false; the ui part was not started' }
    else {
    $dir = Join-Path $work 'ui'; New-Item -ItemType Directory -Force -Path $dir | Out-Null
    $evLog = Join-Path $dir 'events.jsonl'
    $lib = $null
    function Read-MfEvents([string]$Path) { if (-not (Test-Path -LiteralPath $Path)) { return @() }; @(Get-Content -LiteralPath $Path | Where-Object { $_.StartsWith('{') } | ForEach-Object { try { $_ | ConvertFrom-Json } catch { $null } } | Where-Object { $_ }) }
    function Get-MfCount([scriptblock]$F) { @(Read-MfEvents $evLog | Where-Object $F).Count }
    function Wait-MfEvent([scriptblock]$F, [int]$After, [double]$Seconds = 10) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $h = @(Read-MfEvents $evLog | Where-Object $F); if ($h.Count -gt $After) { return $h[$After] }; Start-Sleep -Milliseconds 100 }; $null }
    function Find-MfById($root, [string]$Id) { try { $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::AutomationIdProperty), $Id)) } catch { $null } }
    function Find-MfByPrefix($root, [string]$Prefix) { Get-MfUiIdPrefix $root $Prefix }
    function Wait-MfById($root, [string]$Id, [double]$Seconds = 10) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfById $root $Id; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }; $null }
    function Invoke-MfEl($e) { if (-not $e) { return $false }; $pat = $null; try { if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); return $true }; if ($e.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) { $pat.Select(); return $true }; if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $pat.Toggle(); return $true } } catch { Write-Verbose $_.Exception.Message }; $false }
    function Get-MfName($root, [string]$Id) { $e = Find-MfById $root $Id; if ($e) { try { $e.Current.Name } catch { '' } } else { '' } }
    function Get-MfAppRoot([int]$ProcessId) { Get-MfUiAppRoot $ProcessId }
    try {
        $la = @('--data-dir', "`"$(Join-Path $dir 'data')`"", '--no-scan', '--no-watch', '--no-audio', '--no-thumbs', '--window-size', '1100x760', '--rec-scope', 'own:1:1',
            '--rec-ffmpeg', "`"$ffmpeg`"", '--rec-worker', "`"$(Join-Path $bin 'mf-rec-worker.exe')`"", '--rec-out', "`"$(Join-Path $dir 'rec')`"", '--rec-event-log', "`"$evLog`"", '--rec-seconds', '10')
        if ($UiLanguages) { $la += @('--ui-languages', "`"$UiLanguages`"") }
        $lib = Start-Process -FilePath (Join-Path $bin 'mf-library.exe') -ArgumentList $la -PassThru
        $t0 = [Diagnostics.Stopwatch]::StartNew(); $root = $null
        while (-not $root -and $t0.Elapsed.TotalSeconds -lt 25) { Start-Sleep -Milliseconds 300; $root = Get-MfAppRoot $lib.Id }
        if (-not $root) { throw 'the mf-library window did not appear' }
        # the interface language the window really uses (its own language event): every text interpretation below uses its resources
        $u.ui_language = Get-MfUiLanguage $evLog 10
        if (-not $u.ui_language) { throw 'the library logged no language event' }
        $T = Get-MfLangTable $Repo $u.ui_language
        $open = Wait-MfById $root 'mf.rec.open' 15
        $u.opened_by_id = [bool]$open
        $null = Invoke-MfEl $open
        $u.opened = [bool](Wait-MfById $root 'mf.rec.mode.monitor' 10)
        $m0 = Get-MfCount { $_.event -eq 'mode' }
        $null = Invoke-MfEl (Find-MfById $root 'mf.rec.mode.monitor')
        $u.mode_monitor_event = [bool](Wait-MfEvent { $_.event -eq 'mode' -and $_.mode -eq 'monitor' } 0 8)
        $le = Wait-MfEvent { $_.event -eq 'monitor-list' } 0 10
        $u.list_event = [bool]$le; $u.list_entries = [int]$le.entries; $u.list_available = [int]$le.available
        Start-Sleep -Milliseconds 800
        $items = @(Find-MfByPrefix $root 'mf.rec.monitor-item.')
        $names = @($items | ForEach-Object { try { $_.Current.Name } catch { '' } })
        $u.items = $items.Count
        $modeLike = @((Get-MfLangLike $T 'mon.mode'), (Get-MfLangLike $T 'mon.mode-dpi'))
        $u.items_with_mode = @($names | Where-Object { $n = $_; @($modeLike | Where-Object { $n -like "*$_*" }).Count -gt 0 }).Count
        $u.items_with_position = @($names | Where-Object { $_ -like ('*' + (Get-MfLangLike $T 'mon.distinguisher') + '*') }).Count
        $u.items_primary = @($names | Where-Object { $_ -like (Get-MfLangLike $T 'mon.row-primary') }).Count
        $availLike = @((Get-MfLangLike $T 'mon.row' @{ avail = (Get-MfLangLike $T 'mon.available') }), (Get-MfLangLike $T 'mon.row-primary' @{ avail = (Get-MfLangLike $T 'mon.available') }))
        $firstAvail = $null
        for ($i = 0; $i -lt $items.Count; $i++) { $n = $names[$i]; if (@($availLike | Where-Object { $n -like $_ }).Count) { $firstAvail = $items[$i]; break } }
        $u.select_tried = [bool]$firstAvail
        if ($firstAvail) {
            $s0 = Get-MfCount { $_.event -eq 'select' }
            $null = Invoke-MfEl $firstAvail
            $u.select_event = [bool](Wait-MfEvent { $_.event -eq 'select' -and $_.mode -eq 'monitor' } $s0 5)
            Start-Sleep -Milliseconds 1500
            $u.select_status = Get-MfName $root 'mf.rec.status'
            $u.idle_like = (Get-MfLangLike $T 'rec.status.idle') + '*'
            $u.select_workers = @(Get-MfOurProcs 'mf-rec-worker').Count + (Get-MfCount { $_.event -eq 'worker-started' })
            $st = Find-MfById $root 'mf.rec.start'
            $u.start_enabled = if ($st) { try { [bool]$st.Current.IsEnabled } catch { $null } } else { $null }
            $label = Get-MfName $root 'mf.rec.selected'
            # normalised tokens (the evaluator compares these tokens; they are not shown texts)
            $u.selected_label = if ($label -like (Get-MfLangLike $T 'rec.selected.monitor-none')) { 'Wybrany monitor: brak' } elseif ($label -like (Get-MfLangLike $T 'rec.selected.monitor')) { 'Wybrany monitor: (shown)' } else { 'other' }
            # REFRESH: same topology, the choice stays
            $l0 = Get-MfCount { $_.event -eq 'monitor-list' }
            $null = Invoke-MfEl (Find-MfById $root 'mf.rec.refresh')
            $le2 = Wait-MfEvent { $_.event -eq 'monitor-list' } $l0 8
            $u.refresh_event = [bool]$le2
            $u.refresh_same_counts = $le2 -and [int]$le2.entries -eq $u.list_entries -and [int]$le2.available -eq $u.list_available
            Start-Sleep -Milliseconds 500
            $u.refresh_dropped = Get-MfCount { $_.event -eq 'selection-dropped' }
            $u.refresh_label_same = (Get-MfName $root 'mf.rec.selected') -eq $label
        }
        # BACK to the window mode
        $null = Invoke-MfEl (Find-MfById $root 'mf.rec.mode.window')
        $u.back_event = [bool](Wait-MfEvent { $_.event -eq 'mode' -and $_.mode -eq 'window' } 0 8)
        # the window-list refresh is back: the control mf.rec.refresh shows the label of the WINDOW list (rec.refresh.windows) again
        $sw = [Diagnostics.Stopwatch]::StartNew(); $u.back_window_refresh = $false
        while (-not $u.back_window_refresh -and $sw.Elapsed.TotalSeconds -lt 5) { $u.back_window_refresh = (Get-MfName $root 'mf.rec.refresh') -like (Get-MfLangLike $T 'rec.refresh.windows'); if (-not $u.back_window_refresh) { Start-Sleep -Milliseconds 150 } }
        $wl = Get-MfName $root 'mf.rec.selected'
        $u.back_window_label = if ($wl -like (Get-MfLangLike $T 'rec.selected.window-none')) { 'Wybrane: brak' } else { 'other' }
    } catch { $u.error = $_.Exception.Message }
    finally {
        if ($lib) {
            $null = $lib.CloseMainWindow(); $killed = $false
            if (-not $lib.WaitForExit(20000)) { $lib.Kill(); $lib.WaitForExit(); $killed = $true }
            $u.exit_code = $lib.ExitCode; $u.exit_killed = $killed
        }
        Start-Sleep -Milliseconds 500
        $u.left = @(Get-MfOurProcs).Count
        $raw = if (Test-Path -LiteralPath $evLog) { Get-Content -LiteralPath $evLog -Raw } else { '' }
        $u.log_display = $raw.Contains('DISPLAY'); $u.log_backslash = $raw.Contains('\\'); $u.log_name = $raw.Contains('"name"')
        $u.log_worker_started = Get-MfCount { $_.event -eq 'worker-started' }
    }
    }
    $doc.ui = [pscustomobject]$u
}

$doc.finished = (Get-Date).ToString('s')
$v = Invoke-MfEvaluate ([pscustomobject]$doc)
$doc.verdicts = $v
$doc.summary = [ordered]@{ PASS = @($v | Where-Object status -eq 'PASS').Count; FAIL = @($v | Where-Object status -eq 'FAIL').Count; BLOCKED = @($v | Where-Object status -eq 'BLOCKED').Count; 'NOT RUN' = @($v | Where-Object status -eq 'NOT RUN').Count }
[pscustomobject]$doc | ConvertTo-Json -Depth 40 | Set-Content -LiteralPath $Out -Encoding utf8
$v | Format-Table -AutoSize | Out-String -Width 220 | Write-Output
"summary: $($doc.summary | ConvertTo-Json -Compress)"
exit $(if ($doc.summary.FAIL -eq 0 -and $doc.summary.BLOCKED -eq 0 -and $doc.summary.'NOT RUN' -eq 0) { 0 } else { 1 })
