#requires -Version 7.0
<#
.SYNOPSIS
  Mechanical evaluation of the Phase 02-B criteria (docs/phases/PHASE_02_B_LIBRARY_RELIABILITY.md, LIB-CRITERIA block) against a measurement run
  and a captured `cargo test` log. It decides nothing by itself: every check lists the measured value and the registered limit. The limits are
  written here exactly as registered in the document; they are never read from results.

.DESCRIPTION
  Statuses: PASS / FAIL / BLOCKED (an input is missing) / NOT RUN / N/A. Output: <RunDir>/evaluation.json and a table on the console.
  Exit code: 0 = every evaluated scenario PASS or N/A / NOT RUN as registered; 1 = at least one FAIL or BLOCKED.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$RunDir,
    [Parameter(Mandatory)][string]$TestsLog
)
$ErrorActionPreference = 'Stop'
$run = (Resolve-Path -LiteralPath $RunDir).Path
$results = [ordered]@{}

function Read-MfJson([string]$Path) { if (Test-Path -LiteralPath $Path) { Get-Content -LiteralPath $Path -Raw -Encoding utf8 | ConvertFrom-Json } else { $null } }
function New-MfCheck([string]$Name, $Value, [string]$Limit, $Ok) { [pscustomobject]@{ check = $Name; value = $Value; limit = $Limit; ok = [bool]$Ok } }
function Add-MfResult([string]$Id, [string]$Title, $Checks, [string]$Override = '', [string]$Note = '') {
    $status = if ($Override) { $Override } elseif (@($Checks | Where-Object { -not $_.ok }).Count -gt 0) { 'FAIL' } else { 'PASS' }
    $script:results[$Id] = [ordered]@{ title = $Title; status = $status; note = $Note; checks = @($Checks) }
}
function Get-MfSample($Doc, [string]$Stage, [string]$NoteLike = '*') {
    @($Doc.samples | Where-Object { $_.stage -eq $Stage -and "$($_.note)" -like $NoteLike }) | Select-Object -First 1
}

# ---- tests --------------------------------------------------------------------------------------------------------------------------------------
$testStatus = @{}
$file = ''
foreach ($line in Get-Content -LiteralPath $TestsLog) {
    if ($line -match 'Running\s+tests[\\/](\w+)\.rs') { $file = $Matches[1]; continue }
    if ($line -match 'Running\s+unittests\s+(\S+)') { $file = 'unit:' + $Matches[1]; continue }
    if ($line -match '^test\s+(\S+)\s+\.\.\.\s+(\w+)') { $testStatus["$file::$($Matches[1])"] = $Matches[2] }
}
function Test-MfTests([string]$File, [string[]]$Names) {
    foreach ($n in $Names) {
        $s = $testStatus["${File}::$n"]
        New-MfCheck "test $File::$n" $(if ($s) { $s } else { 'not found' }) 'ok' ($s -eq 'ok')
    }
}
function Get-MfAllTestsOf([string]$File) { @($testStatus.Keys | Where-Object { $_ -like "${File}::*" } | ForEach-Object { $_.Substring($File.Length + 2) }) }

# ---- LIB-12R ------------------------------------------------------------------------------------------------------------------------------------
$c = Read-MfJson (Join-Path $run 'profiles/lib12r-cycles.stages.json')
if (-not $c) { Add-MfResult 'LIB-12R' 'cycles' @() 'BLOCKED' 'lib12r-cycles.stages.json missing' }
else {
    $w = Get-MfSample $c 'warmup_end'
    $cyc = @($c.samples | Where-Object { $_.stage -eq 'cycle' })
    $after = Get-MfSample $c 'after_cycles_5s'
    $measuredCycles = [int]$c.cycles_completed_incl_warmup - [int]$c.warmup
    $maxPriv = ($cyc + @($after) | Measure-Object -Property private_mib -Maximum).Maximum
    $checks = @(
        New-MfCheck 'cycles after warm-up' $measuredCycles '>= 100' ($measuredCycles -ge 100)
        New-MfCheck 'frames presented (all cycles, incl. warm-up)' $c.frames_presented ">= $($c.cycles_completed_incl_warmup)" ([int]$c.frames_presented -ge [int]$c.cycles_completed_incl_warmup)
        New-MfCheck 'max private MiB over cycle markers and after_cycles_5s' $maxPriv ("<= {0} (warmup_end {1} + 64)" -f ($w.private_mib + 64), $w.private_mib) ($maxPriv -le ($w.private_mib + 64))
        New-MfCheck 'handles at the last cycle marker' $cyc[-1].handles ("<= {0} (warmup_end {1} + 32)" -f ($w.handles + 32), $w.handles) ($cyc[-1].handles -le ($w.handles + 32))
    )
    Add-MfResult 'LIB-12R' '100+ open/close cycles after warm-up' $checks '' ("private at warmup_end {0} MiB, last cycle {1} MiB, after +5 s {2} MiB; handles {3} -> {4}" -f $w.private_mib, $cyc[-1].private_mib, $after.private_mib, $w.handles, $cyc[-1].handles)
}

# ---- LIB-16 / LIB-17 (cold a, cold b) and warm ------------------------------------------------------------------------------------------------
$recovery = @()
$total16 = @()
foreach ($tag in 'lib16-cold-a', 'lib16-cold-b') {
    $d = Read-MfJson (Join-Path $run "profiles/$tag.stages.json")
    $s = Read-MfJson (Join-Path $run "profiles/$tag.summary.json")
    if (-not $d -or -not $s) { $total16 += New-MfCheck "$tag inputs" 'missing' 'present' $false; continue }
    $gen = @($d.samples | Where-Object { $_.stage -eq 'generating' })
    $t0 = (Get-MfSample $d 'thumb_service_started').t_s
    $t1 = (Get-MfSample $d 'generation_done').t_s
    $cut = $t0 + (2.0 / 3.0) * ($t1 - $t0)
    $early = @($gen | Where-Object { $_.t_s -lt $cut })
    $late = @($gen | Where-Object { $_.t_s -ge $cut })
    if ($early.Count -eq 0 -or $late.Count -eq 0) { $total16 += New-MfCheck "$tag thirds" 'too few samples' '>= 1 in each part' $false }
    else {
        $me = ($early | Measure-Object -Property private_mib -Maximum).Maximum
        $ml = ($late | Measure-Object -Property private_mib -Maximum).Maximum
        $total16 += New-MfCheck "$tag last-third max private MiB" $ml ("<= {0} (first two thirds {1} + 256)" -f ($me + 256), $me) ($ml -le ($me + 256))
    }
    $total16 += New-MfCheck "$tag peak total private MiB (process tree, external sampler)" $s.peak_total_private_mib '< 800' ($s.peak_total_private_mib -lt 800)
    $total16 += New-MfCheck "$tag decode failures" $d.failed '== 0' ([int]$d.failed -eq 0)
    $total16 += New-MfCheck "$tag exit code" $s.exit_code '== 0' ([int]$s.exit_code -eq 0)
    $total16 += New-MfCheck "$tag left-over child processes" $s.left_over_children '== 0' ([int]$s.left_over_children -eq 0)
    $init = (Get-MfSample $d 'thumb_service_started').private_mib
    $alive = Get-MfSample $d 'settle_service_alive' '*+10 s*'
    $drop = Get-MfSample $d 'after_drop_5s'
    $recovery += New-MfCheck "$tag private MiB after +10 s idle, workers alive" $alive.private_mib ("<= {0} (thumb_service_started {1} + 128)" -f ($init + 128), $init) ($alive.private_mib -le ($init + 128))
    $recovery += New-MfCheck "$tag private MiB 5 s after the service was dropped" $drop.private_mib ("<= {0}" -f ($init + 128)) ($drop.private_mib -le ($init + 128))
    $recovery += New-MfCheck "$tag handles (reported, no limit): start / after drop" ("{0} / {1}" -f (Get-MfSample $d 'thumb_service_started').handles, $drop.handles) 'report only' $true
    $recovery += New-MfCheck "$tag VRAM dedicated MiB at the end (reported, no limit)" $drop.vram_dedicated_mib 'report only' $true
    $total16 += New-MfCheck "$tag decodable rows requested / generated / generation s (reported)" ("{0} / {1} / {2}" -f $d.requested, $d.generated, $d.generation_seconds) 'report only' $true
    $total16 += New-MfCheck "$tag disk cache bytes (LIB-22: <= 256 MiB)" $d.disk_cache_bytes '<= 268435456' ([double]$d.disk_cache_bytes -le 268435456)
}
$warm = Read-MfJson (Join-Path $run 'profiles/lib16-warm.stages.json')
$warmS = Read-MfJson (Join-Path $run 'profiles/lib16-warm.summary.json')
if ($warm -and $warmS) {
    $vr = @($warm.samples | Where-Object { $null -ne $_.vram_dedicated_mib -and $_.vram_dedicated_mib -gt 0 }).Count
    $total16 += New-MfCheck 'warm: peak total private MiB' $warmS.peak_total_private_mib '<= 150' ($warmS.peak_total_private_mib -le 150)
    $total16 += New-MfCheck 'warm: samples with a graphics device on the thumbnail side' $vr '== 0' ($vr -eq 0)
    $total16 += New-MfCheck 'warm: decoded / cache hits (reported)' ("{0} / n.a." -f $warm.generated) 'report only' $true
}
else { $total16 += New-MfCheck 'warm inputs' 'missing' 'present' $false }
Add-MfResult 'LIB-16' 'total thumbnail-system memory' $total16
Add-MfResult 'LIB-17' 'recovery after generation' $recovery
$w2 = Read-MfJson (Join-Path $run 'profiles/info-cold-2workers.summary.json')
$results['INFO-2-workers'] = [ordered]@{ title = 'informational (no criterion): cold, 2 workers'; status = 'N/A'; note = $(if ($w2) { "peak total private $($w2.peak_total_private_mib) MiB, wall $($w2.wall_seconds) s, peak handles $($w2.peak_handles)" } else { 'missing' }); checks = @() }

# ---- LIB-14R / LIB-24 ---------------------------------------------------------------------------------------------------------------------------
$c14 = @(); $c24 = @()
foreach ($name in 'lib14r-cold', 'lib14r-warm') {
    $j = Read-MfJson (Join-Path $run "$name.json")
    $err = Join-Path $run "$name.stderr.txt"
    if (-not $j) { $c14 += New-MfCheck "$name result file" 'missing' 'present' $false; $c24 += New-MfCheck "$name result file" 'missing' 'present' $false; continue }
    $mem = @{}; foreach ($m in $j.memory_inventory) { $mem[$m.label] = $m }
    $scroll = @($j.steps | Where-Object { $_.step -like 'scroll:*' })
    $done = @($scroll | Where-Object { $null -eq $_.status }).Count
    $c14 += New-MfCheck "$name completed scroll passes" $done '== 4' ($done -eq 4)
    $c14 += New-MfCheck "$name partial result" $j.meta.partial 'false' (-not $j.meta.partial)
    $p2 = $mem['after_scroll_pass2'].private_mib; $p4 = $mem['after_scroll_pass4'].private_mib
    $c14 += New-MfCheck "$name private MiB after pass 4 vs pass 2" $p4 ("<= {0} (110 % of {1})" -f ([math]::Round($p2 * 1.1, 1)), $p2) ($p4 -le $p2 * 1.1)
    $maxP = ($j.memory_inventory | Measure-Object -Property private_mib -Maximum).Maximum
    $c14 += New-MfCheck "$name max private MiB over all memory points (whole window process)" $maxP '< 800' ($maxP -lt 800)
    $fp = $mem['first_page_shown'].private_mib; $ie = $mem['idle_end'].private_mib
    $c14 += New-MfCheck "$name private MiB at idle_end vs first_page_shown" $ie ("<= {0} ({1} + 128)" -f ($fp + 128), $fp) ($ie -le $fp + 128)
    $c14 += New-MfCheck "$name handles first page / pass 4 / idle_end (reported)" ("{0} / {1} / {2}" -f $mem['first_page_shown'].handles, $mem['after_scroll_pass4'].handles, $mem['idle_end'].handles) 'report only' $true
    $seek = @($j.steps | Where-Object { $_.step -eq 'seek_first_decodable' }) | Select-Object -First 1
    $vis = @($j.steps | Where-Object { $_.step -eq 'visible_thumbnails' }) | Select-Object -First 1
    $c24 += New-MfCheck "$name seek_first_decodable found a clip" $(if ($seek) { "row $($seek.row_index)" } else { 'missing' }) 'no N/A status' ($seek -and $null -eq $seek.status)
    if ($vis) {
        $limit = if ($name -like '*cold') { 10 } else { 3 }
        $c24 += New-MfCheck "$name visible thumbnails timed out" $vis.timed_out 'false' (-not $vis.timed_out)
        $c24 += New-MfCheck "$name visible decodable cards" $vis.visible_decodable_cards '> 0' ([int]$vis.visible_decodable_cards -gt 0)
        $c24 += New-MfCheck "$name time to settled visible thumbnails (s)" ([math]::Round([double]$vis.time_to_settle_s, 3)) "<= $limit" ([double]$vis.time_to_settle_s -le $limit)
        if ($name -like '*cold') { $c24 += New-MfCheck "$name thumbnails generated during that step" $vis.thumbnail_work.generated '> 0' ([int]$vis.thumbnail_work.generated -gt 0) }
        else { $c24 += New-MfCheck "$name disk cache hits during that step" $vis.thumbnail_work.disk_cache_hits '> 0' ([int]$vis.thumbnail_work.disk_cache_hits -gt 0) }
        $c24 += New-MfCheck "$name failed thumbnails in that step" $vis.thumbnail_work.failed '== 0' ([int]$vis.thumbnail_work.failed -eq 0)
    }
    else { $c24 += New-MfCheck "$name visible_thumbnails step" 'missing' 'present' $false }
    $worst = ($scroll | ForEach-Object { $_.frames.frame_interval_ms.p99 } | Measure-Object -Maximum).Maximum
    $c14 += New-MfCheck "$name worst p99 frame interval over the passes, ms (reported)" ([math]::Round([double]$worst, 2)) 'report only' $true
}
Add-MfResult 'LIB-14R' 'scroll passes during generation, cold and warm' $c14
Add-MfResult 'LIB-24' 'real thumbnails in the window, time to visible thumbnails' $c24 '' 'Visual assessment of the layout: NOT RUN (a window screenshot needs separate consent)'

# ---- tests-based scenarios ---------------------------------------------------------------------------------------------------------------------
Add-MfResult 'LIB-18' 'cancel / failure / helper-process restart' (@(
        Test-MfTests 'thumbs' @('service_uses_the_disk_cache_and_does_not_retry_failures', 'service_decodes_visible_first_and_cancels_what_scrolled_away', 'service_bounds_concurrency_queue_and_results', 'idle_hook_runs_after_work_once_per_worker_and_never_while_busy')
    )) '' 'Helper-process restart: N/A - no helper process was introduced (not justified by the measurements, see the report). The in-process checks above are the evaluated part.'
$ud = 'userdata'
Add-MfResult 'LIB-19' 'user data survives folder removal / unavailability' (Test-MfTests $ud @('removing_a_folder_keeps_user_data_and_re_adding_it_restores_it', 'a_temporarily_missing_folder_keeps_rows_and_user_data', 'overlapping_folders_share_user_data_without_duplicating_or_deleting_it', 'purging_orphaned_user_data_is_a_separate_explicit_operation', 'clearing_the_last_user_setting_leaves_no_empty_record'))
Add-MfResult 'LIB-20' 'schema migration, WAL-consistent backup, interruption' (@(
        Test-MfTests $ud @('a_version_1_database_migrates_keeping_user_data_and_upgrades_identities_at_the_first_scan', 'legacy_user_data_is_not_moved_to_a_file_that_changed_since_the_old_scan', 'an_interrupted_migration_leaves_the_old_database_intact_and_the_next_open_completes_it', 'a_backup_is_consistent_with_committed_data_still_in_the_wal', 'reopening_after_an_abrupt_end_keeps_everything_that_was_committed')
        Test-MfTests 'storage' @('migrations_upgrade_in_place_roll_back_on_failure_and_refuse_newer_files', 'user_data_survives_rescans_and_game_rules_hold')
    ))
Add-MfResult 'LIB-21' 'stable clip identity' (@(
        Test-MfTests $ud @('renaming_a_file_keeps_its_user_data_but_replacing_it_with_another_film_does_not', 'a_copy_is_the_same_content_and_shows_the_same_user_data', 'a_file_that_is_still_being_written_gets_a_provisional_identity_that_becomes_a_fingerprint')
        Test-MfTests 'identity' (Get-MfAllTestsOf 'identity')
        New-MfCheck 'identity tests found' (Get-MfAllTestsOf 'identity').Count '>= 5' ((Get-MfAllTestsOf 'identity').Count -ge 5)
    ))
Add-MfResult 'LIB-22' 'disk thumbnail cache: limit, LRU, invalidation' (@(
        Test-MfTests 'thumbs' @('disk_cache_stays_under_its_byte_limit_and_evicts_least_recently_used', 'disk_cache_round_trip_corruption_and_leftovers')
        @($total16 | Where-Object { $_.check -like '*disk cache bytes*' })
    ))
Add-MfResult 'LIB-23' 'cache: clear, failed write, smaller limit' (Test-MfTests 'thumbs' @('clearing_the_cache_removes_only_thumbnails_and_never_touches_user_data', 'a_failed_write_is_reported_and_leaves_the_cache_consistent', 'a_cache_already_over_a_smaller_limit_shrinks_at_open'))
Add-MfResult 'LIB-25' 'damaged / locked / mislabelled files' (@(Test-MfTests 'corrupt' @('damaged_files_get_explicit_states_and_never_stop_the_scan', 'a_file_that_is_repaired_is_probed_again', 'a_locked_file_is_a_transient_failure_that_is_retried_and_does_not_block_the_scan', 'a_huge_sparse_looking_file_is_bounded_by_the_probe_limits_not_by_its_size')))

# ---- LIB-26 / LIB-27 --------------------------------------------------------------------------------------------------------------------------
$sum = Read-MfJson (Join-Path $run 'run-summary.json')
if (-not $sum) { Add-MfResult 'LIB-26' 'original integrity' @() 'BLOCKED' 'run-summary.json missing' }
else {
    Add-MfResult 'LIB-26' 'original integrity' @(
        New-MfCheck 'corpus files hashed' $sum.corpus_files '> 0' ([int]$sum.corpus_files -gt 0)
        New-MfCheck 'corpus SHA-256 identical before/after' $sum.corpus_sha256_identical 'true' ($sum.corpus_sha256_identical -eq $true)
        New-MfCheck 'GG clips checked / missing' ("{0} / {1}" -f $sum.gg_clips_checked, $sum.gg_clips_missing_before) '5 / 0' (([int]$sum.gg_clips_checked -eq 5) -and ([int]$sum.gg_clips_missing_before -eq 0))
        New-MfCheck 'GG clips size + mtime identical before/after' $sum.gg_metadata_identical 'true' ($sum.gg_metadata_identical -eq $true)
    )
}
$gg = Read-MfJson (Join-Path (Split-Path -Parent $run) 'gg-probe.json')
$ggN = if ($gg) { @($gg.clips).Count } else { 0 }
$results['LIB-27'] = [ordered]@{ title = 'GG metadata analysis (read-only)'; status = $(if ($ggN -eq 5) { 'PASS' } else { 'FAIL' }); note = "gg-probe.json (local, outside Git) lists $ggN clips; the repository-wide privacy scan of tracked files is a separate gate recorded in the report"; checks = @() }

$results | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $run 'evaluation.json') -Encoding utf8
foreach ($k in $results.Keys) {
    '{0,-8} {1,-8} {2}' -f $k, $results[$k].status, $results[$k].title
    foreach ($ch in $results[$k].checks) { if (-not $ch.ok) { '           FAIL: {0} = {1} (limit {2})' -f $ch.check, $ch.value, $ch.limit } }
}
$bad = @($results.Keys | Where-Object { $results[$_].status -in 'FAIL', 'BLOCKED' })
exit $(if ($bad.Count) { 1 } else { 0 })
