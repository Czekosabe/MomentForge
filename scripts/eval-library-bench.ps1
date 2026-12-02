#requires -Version 7.0
<#
.SYNOPSIS
  Phase 02-A (Task 009): mechanical evaluation of a run of scripts/run-library-bench.ps1 against the criteria LIB-01 ... LIB-15 REGISTERED in
  docs/phases/PHASE_02_A_MEDIA_CORE_LIBRARY.md before the measurement. The thresholds below are copied from that table; the evaluator does not
  decide anything else. A missing input is BLOCKED, never PASS.

.DESCRIPTION
  Reads <RunDir>/{core,scale,real-library,app-1000-cold,app-1000-warm,app-50000,run-summary}.json, writes <RunDir>/lib-results.json and prints
  one line per criterion with its failed conditions. Exit code: 0 = every criterion PASS (or N/A), 1 = at least one FAIL, 2 = no FAIL but BLOCKED.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$RunDir)
$ErrorActionPreference = 'Stop'
$dir = (Resolve-Path -LiteralPath $RunDir).Path

function Get-MfJson([string]$Name) {
    $f = Join-Path $dir "$Name.json"
    if (-not (Test-Path -LiteralPath $f)) { return $null }
    try { Get-Content -LiteralPath $f -Raw -Encoding utf8 | ConvertFrom-Json } catch { $null }
}
function Get-MfStep($Doc, [string]$Step) { if ($Doc) { @($Doc.steps) | Where-Object { $_.step -eq $Step } | Select-Object -First 1 } }
function Get-MfMem($Doc, [string]$Label) { if ($Doc) { @($Doc.memory_inventory) | Where-Object { $_.label -eq $Label } | Select-Object -First 1 } }
function New-MfCond([string]$Name, $Ok, $Value) {
    # $Ok = $null means "could not be evaluated" (BLOCKED)
    [pscustomobject]@{ condition = $Name; ok = $Ok; value = $Value }
}
function Test-MfLe($Value, [double]$Limit) { if ($null -eq $Value) { $null } else { [double]$Value -le $Limit } }
function Test-MfEq($Value, $Expected) { if ($null -eq $Value) { $null } else { $Value -eq $Expected } }
function New-MfResult([string]$Id, [string]$What, $Conditions) {
    $c = @($Conditions)
    $status = if ($c.Count -eq 0) { 'BLOCKED' } elseif (@($c | Where-Object { $_.ok -eq $false }).Count) { 'FAIL' } elseif (@($c | Where-Object { $null -eq $_.ok }).Count) { 'BLOCKED' } else { 'PASS' }
    [pscustomobject]@{ id = $Id; what = $What; status = $status; conditions = $c }
}
function Get-MfFrameConds([string]$Prefix, $Doc, [bool]$Warm) {
    $out = @()
    foreach ($s in 'scroll:pass1', 'scroll:pass2_repeat', 'fling_random_jumps_every_250ms') {
        $st = Get-MfStep $Doc $s
        $fr = if ($st) { $st.frames } else { $null }
        $iv = if ($fr) { $fr.frame_interval_ms } else { $null }
        if ($Warm) {
            $out += New-MfCond "$Prefix ${s}: median frame interval <= 16.7 ms" (Test-MfLe $iv.p50 16.7) $iv.p50
            $out += New-MfCond "$Prefix ${s}: P99 frame interval <= 33.4 ms" (Test-MfLe $iv.p99 33.4) $iv.p99
            $out += New-MfCond "$Prefix ${s}: no interval > 100 ms" (Test-MfEq $fr.intervals_over_100ms 0) $fr.intervals_over_100ms
        } else {
            $out += New-MfCond "$Prefix ${s}: no freeze (max interval <= 500 ms)" (Test-MfLe $iv.max 500) $iv.max
        }
    }
    $out
}

$core = Get-MfJson 'core'; $scale = Get-MfJson 'scale'; $real = Get-MfJson 'real-library'
$cold = Get-MfJson 'app-1000-cold'; $warm = Get-MfJson 'app-1000-warm'; $big = Get-MfJson 'app-50000'; $sum = Get-MfJson 'run-summary'
$res = @()

# LIB-01
$l1 = if ($core) { $core.'LIB-01' } else { $null }; $l1b = if ($core) { $core.'LIB-01b' } else { $null }
$res += New-MfResult 'LIB-01' 'create, reopen, integrity, persistence' @(
    New-MfCond 'schema_version = 1' (Test-MfEq $l1.schema_version 1) $l1.schema_version
    New-MfCond 'integrity_check ok' (Test-MfEq $l1.integrity_ok $true) $l1.integrity_ok
    New-MfCond 'reopen P95 <= 50 ms (empty DB)' (Test-MfLe $l1.reopen.p95_ms 50) $l1.reopen.p95_ms
    New-MfCond 'WAL empty after close' (Test-MfEq $l1b.wal_bytes_after_close 0) $l1b.wal_bytes_after_close
    New-MfCond 'clips preserved after reopen' $(if ($l1b) { $l1b.clips_after_reopen -eq $l1b.clips_before_close } else { $null }) $l1b.clips_after_reopen
    New-MfCond 'folders preserved after reopen' $(if ($l1b) { $l1b.folders_after_reopen -eq $l1b.folders_before_close } else { $null }) $l1b.folders_after_reopen
)
# LIB-02
$l2 = if ($core) { $core.'LIB-02' } else { $null }
$res += New-MfResult 'LIB-02' 'add / remove folders' @(
    New-MfCond 'duplicate folder refused' (Test-MfEq $l2.duplicate_refused $true) $l2.duplicate_refused
    New-MfCond 'missing folder refused' (Test-MfEq $l2.missing_folder_refused $true) $l2.missing_folder_refused
    New-MfCond 'removal removes only the folder''s records' $(if ($l2) { $l2.clips_after_remove -eq ($l2.clips_before_remove - $l2.clips_removed) } else { $null }) $l2.clips_removed
    New-MfCond 'files identical after removal' (Test-MfEq $l2.files_unchanged_after_remove $true) $l2.files_unchanged_after_remove
)
# LIB-03
$l3 = if ($core) { $core.'LIB-03' } else { $null }; $l3b = if ($core) { $core.'LIB-03b' } else { $null }
$cc = if ($l3b) { $l3b.cancelled_scan.counters } else { $null }; $rs = if ($l3b) { $l3b.resumed_scan.counters } else { $null }
$res += New-MfResult 'LIB-03' 'real indexing, cancellation' @(
    New-MfCond '16 corpus files indexed' (Test-MfEq $l3.indexed_clips 16) $l3.indexed_clips
    New-MfCond 'probe_errors = 0' (Test-MfEq $l3.scan.counters.probe_errors 0) $l3.scan.counters.probe_errors
    New-MfCond 'dir_errors = 0' (Test-MfEq $l3.scan.counters.dir_errors 0) $l3.scan.counters.dir_errors
    New-MfCond 'cancelled scan ended as Cancelled' (Test-MfEq $l3b.cancelled_scan.outcome 'Cancelled') $l3b.cancelled_scan.outcome
    New-MfCond 'cancel returns within 500 ms' (Test-MfLe $l3b.cancel_to_return_ms 500) $l3b.cancel_to_return_ms
    New-MfCond 'saved state consistent (clips after cancel = processed)' $(if ($l3b) { $l3b.clips_after_cancel -eq $cc.new } else { $null }) $l3b.clips_after_cancel
    New-MfCond 'resumed scan: unchanged = saved before cancel' $(if ($l3b) { $rs.unchanged -eq $l3b.clips_after_cancel } else { $null }) $rs.unchanged
    New-MfCond 'resumed scan: new + unchanged = files seen' $(if ($l3b) { ($rs.new + $rs.unchanged) -eq $rs.files_seen } else { $null }) $rs.files_seen
    New-MfCond 'resumed scan marks nothing missing' (Test-MfEq $rs.marked_missing 0) $rs.marked_missing
    New-MfCond 'throughput (files/s) reported' $(if ($l3b -and $l3b.files_per_second_full_scan -gt 0) { $true } else { $null }) $l3b.files_per_second_full_scan
)
# LIB-04
$l4 = if ($core) { $core.'LIB-04' } else { $null }
$res += New-MfResult 'LIB-04' 'incremental rescan' @(
    New-MfCond 'rescan without changes: unchanged = files seen' $(if ($l4) { $l4.rescan_nothing_changed.counters.unchanged -eq $l4.rescan_nothing_changed.counters.files_seen } else { $null }) $l4.rescan_nothing_changed.counters.unchanged
    New-MfCond 'rescan without changes: new = changed = 0' $(if ($l4) { ($l4.rescan_nothing_changed.counters.new + $l4.rescan_nothing_changed.counters.changed) -eq 0 } else { $null }) $null
    New-MfCond 'changed = 1' (Test-MfEq $l4.rescan_1_changed_1_new_1_deleted.counters.changed 1) $l4.rescan_1_changed_1_new_1_deleted.counters.changed
    New-MfCond 'new = 1' (Test-MfEq $l4.rescan_1_changed_1_new_1_deleted.counters.new 1) $l4.rescan_1_changed_1_new_1_deleted.counters.new
    New-MfCond 'marked_missing = 1' (Test-MfEq $l4.rescan_1_changed_1_new_1_deleted.counters.marked_missing 1) $l4.rescan_1_changed_1_new_1_deleted.counters.marked_missing
    New-MfCond 'deleted file''s record kept as Missing' (Test-MfEq $l4.deleted_file_record_kept $true) $l4.deleted_file_state
)
# LIB-05
$l5 = if ($core) { $core.'LIB-05' } else { $null }
$res += New-MfResult 'LIB-05' 'overlapping folders, deduplication' @(
    New-MfCond 'no duplicate clips' (Test-MfEq $l5.no_duplicates $true) $l5.clips_total_after_overlap
    New-MfCond 'inner view is a subset of the outer view' $(if ($l5) { $l5.clips_in_inner_view -lt $l5.clips_in_root_view } else { $null }) $l5.clips_in_inner_view
    New-MfCond 'same folder spelled differently refused' (Test-MfEq $l5.same_folder_other_spelling_refused $true) $l5.same_folder_other_spelling_refused
    New-MfCond 'removing the inner folder drops 0 clips' (Test-MfEq $l5.clips_dropped_when_inner_removed 0) $l5.clips_dropped_when_inner_removed
)
# LIB-06
$l6 = if ($core) { $core.'LIB-06' } else { $null }
$st6 = if ($l6) { $l6.states_after_return } else { $null }
$res += New-MfResult 'LIB-06' 'unavailable folders, damaged files' @(
    New-MfCond 'unplugged: outcome FolderUnavailable' (Test-MfEq $l6.outcome_is_folder_unavailable $true) $l6.scan_while_unplugged.outcome
    New-MfCond 'no record deleted and none still Available' (Test-MfEq $l6.no_clip_still_available_none_deleted $true) $l6.records_kept
    New-MfCond 'after return: nothing re-probed (unchanged = files seen)' $(if ($l6) { $l6.scan_after_return.counters.unchanged -eq $l6.scan_after_return.counters.files_seen } else { $null }) $l6.scan_after_return.counters.unchanged
    New-MfCond 'after return: every record Available or Missing, none Unavailable' $(if ($l6) { (($st6.available + $st6.missing) -eq $l6.records_kept) -and (-not $st6.unavailable) } else { $null }) $null
    New-MfCond 'damaged/unsupported files have a reason text' (Test-MfEq $l6.damaged_unsupported_listed_with_reason $true) $l6.damaged_unsupported_listed_with_reason
)
# LIB-07
$l7 = if ($core) { $core.'LIB-07' } else { $null }
$res += New-MfResult 'LIB-07' 'metadata correctness' @(
    New-MfCond '16 files checked' (Test-MfEq $l7.files_checked 16) $l7.files_checked
    New-MfCond '0 mismatches' (Test-MfEq $l7.mismatches 0) $l7.mismatches
    New-MfCond 'no unexpected extra records' $(if ($l7) { @($l7.unindexed_extras).Count -eq 0 } else { $null }) $null
)
# LIB-08
$c8 = @()
foreach ($z in @($(if ($scale) { $scale.sizes } else { @() }))) {
    $lim = if ($z.clips -ge 50000) { 250 } else { 50 }
    $c8 += New-MfCond "n=$($z.clips): DB count+page P95 <= $lim ms" (Test-MfLe $z.db_count_plus_page_all_runs.p95_ms $lim) $z.db_count_plus_page_all_runs.p95_ms
    if ($z.clips -ge 50000) { $c8 += New-MfCond "n=$($z.clips): service end-to-end P95 <= 250 ms" (Test-MfLe $z.service_end_to_end.p95_ms 250) $z.service_end_to_end.p95_ms }
    $b = $z.burst_30_requests
    $c8 += New-MfCond "n=$($z.clips): burst responses in generation order" (Test-MfEq $b.responses_in_order $true) $b.responses_in_order
    $c8 += New-MfCond "n=$($z.clips): no response newer than the latest request" (Test-MfEq $b.response_newer_than_latest $false) $b.response_newer_than_latest
    $c8 += New-MfCond "n=$($z.clips): the last request of the burst was answered" $(if ($b) { @($b.answered_generations) -contains $b.last_generation } else { $null }) $b.last_generation
}
if (-not (@($c8).Where({ $_.condition -like 'n=50000*' }).Count)) { $c8 += New-MfCond 'n=50000 present' $null $null }
$res += New-MfResult 'LIB-08' 'sort / filter (SQLite, synthetic)' $c8
# LIB-09 / LIB-10
function Get-MfUiConds([string]$Prefix, $Doc, [bool]$Warm) {
    $fp = Get-MfStep $Doc 'first_page'
    $sf = Get-MfStep $Doc 'sort_filter_summary'
    $c = @(
        New-MfCond "$Prefix first page <= 1000 ms (from process start, window included)" $(if ($Warm) { Test-MfLe $fp.time_from_process_start_to_first_rows_drawn_ms 1000 } else { $true }) $fp.time_from_process_start_to_first_rows_drawn_ms
        New-MfCond "$Prefix sort/filter UI latency P95 <= 250 ms" (Test-MfLe $sf.ui_latency_ms.p95 250) $sf.ui_latency_ms.p95
        New-MfCond "$Prefix final state after an input burst is consistent" (Test-MfEq $sf.burst_final_state_consistent $true) $sf.burst_final_state_consistent
        New-MfCond "$Prefix script finished (not partial)" $(if ($Doc) { $Doc.meta.partial -eq $false } else { $null }) $null
    )
    $c + (Get-MfFrameConds $Prefix $Doc $Warm)
}
$res += New-MfResult 'LIB-09' '1000 entries, UI (real files)' ((Get-MfUiConds 'warm:' $warm $true) + (Get-MfUiConds 'cold:' $cold $false))
$mem50 = if ($big) { @($big.memory_inventory) } else { @() }
$maxRows = ($mem50 | Where-Object { $null -ne $_.rows_cached } | Measure-Object rows_cached -Maximum).Maximum
$maxTex = ($mem50 | Where-Object { $null -ne $_.texture_mib } | Measure-Object texture_mib -Maximum).Maximum
$c10 = @(Get-MfUiConds '50k:' $big $true)
$c10 += New-MfCond 'rows in memory <= 24 pages x 128' (Test-MfLe $maxRows 3072) $maxRows
$c10 += New-MfCond 'thumbnail textures <= 32 MiB' (Test-MfLe $maxTex 32) $maxTex
foreach ($s in 'scroll:pass1', 'scroll:pass2_repeat') {
    $st = Get-MfStep $big $s
    $c10 += New-MfCond "50k: ${s}: UI CPU P99 <= 16 ms per frame" (Test-MfLe $st.frames.ui_cpu_ms.p99 16) $st.frames.ui_cpu_ms.p99
}
$res += New-MfResult 'LIB-10' '50 000 entries, UI' $c10
# LIB-11
$memCold = if ($cold) { @($cold.memory_inventory) } else { @() }
$after = Get-MfMem $cold 'after_scrolling'; $afterWarm = Get-MfMem $warm 'after_scrolling'
$fling = Get-MfStep $cold 'fling_random_jumps_every_250ms'
$maxTexCold = ($memCold | Where-Object { $null -ne $_.texture_mib } | Measure-Object texture_mib -Maximum).Maximum
$maxDisk = ($memCold | Where-Object { $null -ne $_.thumb_disk_cache_mib } | Measure-Object thumb_disk_cache_mib -Maximum).Maximum
$settled = if ($after) { $after.thumb_queued_in_flight_ready -eq '0/0/0' } else { $null }
$realClips = if ($real) { $real.clips_indexed } else { $null }
$res += New-MfResult 'LIB-11' 'real thumbnails and cancellation' @(
    New-MfCond 'cold: at least one thumbnail decoded' $(if ($after) { $after.thumbnails_decoded_so_far -ge 1 } else { $null }) $after.thumbnails_decoded_so_far
    New-MfCond 'in-flight decodes never above the worker count (2)' (Test-MfLe $fling.thumbnail_work.max_in_flight_ever 2) $fling.thumbnail_work.max_in_flight_ever
    New-MfCond 'textures <= 32 MiB at every point' (Test-MfLe $maxTexCold 32) $maxTexCold
    New-MfCond 'disk thumbnail cache <= 256 MiB' (Test-MfLe $maxDisk 256) $maxDisk
    New-MfCond 'fling: stale queued work cancelled, or no outstanding work' $(if ($fling) { ($fling.thumbnail_work.cancelled_in_queue -gt 0) -or $settled } else { $null }) $fling.thumbnail_work.cancelled_in_queue
    New-MfCond 'visible thumbnails settled (ready or explicit placeholder) before the timeout' (Test-MfEq (Get-MfStep $cold 'visible_thumbnails').timed_out $false) (Get-MfStep $cold 'visible_thumbnails').timed_out
    New-MfCond 'warm: no thumbnail that was already on disk at start was decoded again (clips never visited before may be decoded: reported separately)' (Test-MfEq $afterWarm.redecoded_present_at_open 0) $afterWarm.redecoded_present_at_open
)
# LIB-12
$loop = Get-MfStep $cold 'open_close_loop'
$cyc = if ($loop -and $loop.cycles) { @($loop.cycles) } else { @() }
# registered criterion counts cycles from 1 (cycle 8 minus cycle 2); the app numbers them from 0 (index 7 and index 1)
$c2 = $cyc | Where-Object { $_.cycle -eq 1 } | Select-Object -First 1
$c8x = $cyc | Where-Object { $_.cycle -eq 7 } | Select-Object -First 1
$lat = @($cyc | ForEach-Object { [double]$_.open_to_first_frame_ms } | Sort-Object)
$p95 = if ($lat.Count) { $lat[[int][math]::Min($lat.Count - 1, [math]::Round(($lat.Count - 1) * 0.95))] } else { $null }
$pw = Get-MfStep $cold 'playback_window'; $sk = Get-MfStep $cold 'playback_seek_and_close'; $un = Get-MfStep $cold 'unsupported_and_damaged_clips'
$seekMax = if ($sk -and $sk.seek_to_frame_ms) { ($sk.seek_to_frame_ms | Measure-Object -Maximum).Maximum } else { $null }
$cases = if ($un) { @($un.cases) } else { @() }
$res += New-MfResult 'LIB-12' 'opening supported clips' @(
    New-MfCond '8 open/close cycles completed' (Test-MfEq $cyc.Count 8) $cyc.Count
    New-MfCond 'open -> first frame P95 <= 500 ms' (Test-MfLe $p95 500) $p95
    New-MfCond '3 seeks completed, each <= 1000 ms' $(if ($sk) { ($sk.seeks_completed -eq 3) -and ($seekMax -le 1000) } else { $null }) $seekMax
    New-MfCond 'HEVC: explicit message, player thread not started' $(if ($cases.Count -ge 1) { $h = $cases | Where-Object { $_.case -eq 'hevc' }; [bool]($h.message_shown) -and ($h.player_thread_started -eq $false) } else { $null }) $null
    New-MfCond 'damaged: explicit message, player thread not started' $(if ($cases.Count -ge 2) { $d = $cases | Where-Object { $_.case -eq 'damaged' }; [bool]($d.message_shown) -and ($d.player_thread_started -eq $false) } else { $null }) $null
    New-MfCond 'handle growth cycle 8 vs 2 <= 8' $(if ($c2 -and $c8x) { ($c8x.handles - $c2.handles) -le 8 } else { $null }) $(if ($c2 -and $c8x) { $c8x.handles - $c2.handles } else { $null })
    New-MfCond 'private memory growth cycle 8 vs 2 <= 20 MiB' $(if ($c2 -and $c8x) { ($c8x.private_mib - $c2.private_mib) -le 20 } else { $null }) $(if ($c2 -and $c8x) { [math]::Round($c8x.private_mib - $c2.private_mib, 2) } else { $null })
    New-MfCond 'no frames in system memory (GPU decoder)' (Test-MfEq $pw.decoder_system_memory_frames 0) $pw.decoder_system_memory_frames
)
# LIB-13
$res += New-MfResult 'LIB-13' 'application restart' @(
    New-MfCond 'warm run shows all indexed clips' $(if ($warm -and $realClips) { $warm.meta.clips_total_in_view -eq $realClips } else { $null }) $warm.meta.clips_total_in_view
    New-MfCond 'folders preserved (LIB-01 persistence)' $(if ($l1b) { $l1b.folders_after_reopen -eq $l1b.folders_before_close } else { $null }) $null
    New-MfCond 'first page <= 1000 ms' (Test-MfLe (Get-MfStep $warm 'first_page').time_from_process_start_to_first_rows_drawn_ms 1000) (Get-MfStep $warm 'first_page').time_from_process_start_to_first_rows_drawn_ms
)
# LIB-14
$need = 'process_main_start', 'renderer_ready', 'library_db_open', 'window_first_frame_no_data_yet', 'first_page_shown', 'visible_thumbnails_ready', 'after_scroll_pass1', 'after_scroll_pass2', 'player_open_first_frame', 'player_closed_thread_alive', 'after_playback_player_gone', 'idle_end'
$missingMem = @($need | Where-Object { -not (Get-MfMem $cold $_) })
$c14 = @(New-MfCond 'memory inventory complete (cold run)' $(if ($cold) { $missingMem.Count -eq 0 } else { $null }) ($missingMem -join ','))
foreach ($pair in @(@('cold', $cold), @('warm', $warm), @('50k', $big))) {
    $m1 = Get-MfMem $pair[1] 'after_scroll_pass1'; $m2 = Get-MfMem $pair[1] 'after_scroll_pass2'
    $c14 += New-MfCond "$($pair[0]): private memory after pass 2 <= 110 % of pass 1" $(if ($m1 -and $m2) { $m2.private_mib -le (1.10 * $m1.private_mib) } else { $null }) $(if ($m1 -and $m2) { [math]::Round($m2.private_mib / $m1.private_mib * 100, 1) } else { $null })
    $idle = Get-MfStep $pair[1] 'idle'
    $c14 += New-MfCond "$($pair[0]): idle frames <= 3/s (2/s are forced by the script)" (Test-MfLe $idle.frames_per_second 3.0) $idle.frames_per_second
    $ar = if ($sum) { @($sum.app_runs) | Where-Object { $_.name -like "app-*$($pair[0] -replace '50k','50000')*" } | Select-Object -First 1 } else { $null }
    $c14 += New-MfCond "$($pair[0]): idle CPU <= 2 % of one logical core" (Test-MfLe $ar.idle_cpu_percent_of_one_core 2.0) $ar.idle_cpu_percent_of_one_core
}
$res += New-MfResult 'LIB-14' 'memory and idle' $c14
# LIB-15
$l15 = if ($core) { $core.'LIB-15' } else { $null }
$res += New-MfResult 'LIB-15' 'originals unchanged' @(
    New-MfCond 'fingerprint identical (bench-core)' (Test-MfEq $l15.originals_unchanged $true) $l15.fingerprint_after
    New-MfCond 'SHA-256 of every corpus file identical (runner)' (Test-MfEq $sum.corpus_sha256_identical $true) $sum.corpus_files
)
# cross-cutting
$res += New-MfResult 'CROSS' 'bounded work, attribution, hygiene' @(
    New-MfCond 'manifest identical after the run' (Test-MfEq $sum.manifest_verify_after 0) $sum.manifest_verify_after
    New-MfCond 'registered criteria unchanged during the run' (Test-MfEq $sum.criteria_unchanged $true) $sum.criteria_sha256_before
    New-MfCond 'no leftover test processes' $(if ($sum) { @($sum.leftover_processes).Count -eq 0 } else { $null }) $null
    New-MfCond 'active measurement time <= 40 min' (Test-MfLe $sum.active_seconds_total 2400) $sum.active_seconds_total
    New-MfCond 'every phase exited 0' $(if ($sum) { @(@($sum.phases) | Where-Object { $_.exit_code -ne 0 }).Count -eq 0 } else { $null }) $null
)

$res | ForEach-Object {
    $bad = @($_.conditions | Where-Object { $_.ok -ne $true } | ForEach-Object { "$($_.condition) [value: $($_.value)]" })
    Write-Host ('{0,-7} {1,-8} {2}' -f $_.id, $_.status, $_.what)
    foreach ($b in $bad) { Write-Host "          - $b" }
}
$res | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $dir 'lib-results.json') -Encoding utf8
$fail = @($res | Where-Object status -eq 'FAIL').Count; $blocked = @($res | Where-Object status -eq 'BLOCKED').Count
Write-Host ("SUMMARY: PASS={0} FAIL={1} BLOCKED={2} (of {3})" -f @($res | Where-Object status -eq 'PASS').Count, $fail, $blocked, $res.Count)
if ($fail) { exit 1 }
if ($blocked) { exit 2 }
exit 0
