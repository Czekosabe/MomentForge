#requires -Version 7.0
<#
.SYNOPSIS
  REVISION r1 of eval-task011.ps1, written AFTER the official Task 011 run. The original evaluator stays unchanged as scripts/eval-task011.ps1 (its hash is in
  manifest-task011.json). r1 fixes parsing only, never limits: empty leftover list, ISO-01 test-name patterns, wgpu probe mode (no run_finished_normally
  field), handle census key name. Output: <RunDir>/evaluation-r1.json.
  Mechanical evaluation of the Phase 03-A criteria (docs/phases/PHASE_03_A_MEDIA_PLAYER_AUDIO.md, T11-CRITERIA block) against a measurement run
  (scripts/run-task011-measurements.ps1) and a captured `cargo test` log. It decides nothing by itself: every check lists the measured value and the
  limit. Limits are written here exactly as registered; they are never read from results. Non-execution is detected: a scenario without its record,
  or with fewer checks than registered, is FAIL (never PASS).

.DESCRIPTION
  Statuses: PASS / FAIL / BLOCKED / NOT RUN / N/A. Output: <RunDir>/evaluation.json and a table.
  Exit code: 0 = no FAIL and no BLOCKED among the evaluated scenarios; 1 otherwise.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$RunDir,
    [Parameter(Mandatory)][string]$TestsLog,
    [string]$MutationLog = ''
)
$ErrorActionPreference = 'Stop'
$run = (Resolve-Path -LiteralPath $RunDir).Path
$results = [ordered]@{}

function Read-MfJson([string]$Path) { if (Test-Path -LiteralPath $Path) { Get-Content -LiteralPath $Path -Raw -Encoding utf8 | ConvertFrom-Json } else { $null } }
function New-MfCheck([string]$Name, $Value, [string]$Limit, $Ok) { [pscustomobject]@{ check = $Name; value = $Value; limit = $Limit; ok = [bool]$Ok } }
function Add-MfResult([string]$Id, [string]$Title, $Checks, [string]$Override = '', [string]$Note = '') {
    $status = if ($Override) { $Override } elseif (@($Checks).Count -eq 0) { 'FAIL' } elseif (@($Checks | Where-Object { -not $_.ok }).Count -gt 0) { 'FAIL' } else { 'PASS' }
    $script:results[$Id] = [ordered]@{ title = $Title; status = $status; note = $Note; checks = @($Checks) }
}

# ---- cargo test log -----------------------------------------------------------------------------------------------------------------------------
$testStatus = @{}
$file = ''
foreach ($line in Get-Content -LiteralPath $TestsLog) {
    if ($line -match 'Running\s+tests[\\/](\w+)\.rs') { $file = $Matches[1]; continue }
    if ($line -match 'Running\s+unittests\s+(.*)$') { $file = 'unit:' + $Matches[1]; continue }
    if ($line -match '^test\s+(\S+)\s+\.\.\.\s+(\w+)') { $testStatus["$file::$($Matches[1])"] = $Matches[2] }
}
# every test of a registered file must be ok and at least $Min of them must exist
function Test-MfFile([string]$Pattern, [int]$Min) {
    $keys = @($testStatus.Keys | Where-Object { $_ -match $Pattern })
    $bad = @($keys | Where-Object { $testStatus[$_] -ne 'ok' })
    @(
        New-MfCheck "tests matching '$Pattern' found" $keys.Count ">= $Min" ($keys.Count -ge $Min)
        New-MfCheck "tests matching '$Pattern' not ok" $bad.Count '== 0' ($bad.Count -eq 0)
    )
}

# ---- PLY-01..PLY-12 (the tool states its own criteria and checks; here: presence, minimum number of checks, every check ok) -------------------------
$ply = Read-MfJson (Join-Path $run 'ply-synthetic.json')
$minChecks = @{ 'PLY-01' = 6; 'PLY-02' = 4; 'PLY-03' = 8; 'PLY-04' = 4; 'PLY-05' = 4; 'PLY-06' = 5; 'PLY-07' = 6; 'PLY-08' = 4; 'PLY-09' = 3; 'PLY-10' = 3; 'PLY-11' = 4; 'PLY-12' = 3 }
foreach ($id in $minChecks.Keys | Sort-Object) {
    $rec = if ($ply) { @($ply.scenarios | Where-Object { $_.id -eq $id }) | Select-Object -First 1 } else { $null }
    if (-not $rec) { Add-MfResult $id $id @() 'FAIL' 'no record in ply-synthetic.json (scenario did not run)'; continue }
    $checks = @($rec.checks | ForEach-Object { New-MfCheck $_.check $_.detail 'ok' $_.ok })
    $checks += New-MfCheck 'number of checks executed' $checks.Count (">= " + $minChecks[$id]) ($checks.Count -ge $minChecks[$id])
    $checks += New-MfCheck 'criteria text printed before the measurement' @($rec.criteria).Count '> 0' (@($rec.criteria).Count -gt 0)
    $over = if ($rec.status -eq 'BLOCKED') { 'BLOCKED' } else { '' }
    Add-MfResult $id $rec.title $checks $over "tool status: $($rec.status)$(if ($rec.blocked_reason) { '; ' + $rec.blocked_reason })"
}

# ---- PLY-13 -------------------------------------------------------------------------------------------------------------------------------------
$p13 = Read-MfJson (Join-Path $run 'ply13.json')
if (-not $p13) { Add-MfResult 'PLY-13' 'real recordings' @() 'NOT RUN' 'ply13.json missing (optional scenario was not executed)' }
else {
    $rec = @($p13.scenarios | Where-Object { $_.id -eq 'PLY-13' }) | Select-Object -First 1
    if (-not $rec) { Add-MfResult 'PLY-13' 'real recordings' @() 'FAIL' 'no PLY-13 record' }
    elseif ($rec.status -eq 'BLOCKED') { Add-MfResult 'PLY-13' $rec.title @() 'BLOCKED' "$($rec.blocked_reason)" }
    else {
        $checks = @($rec.checks | ForEach-Object { New-MfCheck $_.check $_.detail 'ok' $_.ok })
        $checks += New-MfCheck 'number of checks executed' $checks.Count '>= 10' ($checks.Count -ge 10)
        Add-MfResult 'PLY-13' $rec.title $checks '' "tool status: $($rec.status)"
    }
}

# ---- PLY-14 / run integrity ---------------------------------------------------------------------------------------------------------------------
$sum = Read-MfJson (Join-Path $run 'run-summary.json')
if (-not $sum) { Add-MfResult 'PLY-14' 'integrity' @() 'BLOCKED' 'run-summary.json missing' }
else {
    $c = @(
        New-MfCheck 'synthetic media SHA-256 identical before/after' $sum.media_sha256_identical 'true' $sum.media_sha256_identical
        New-MfCheck 'synthetic media files covered' $sum.media_files '> 0' ($sum.media_files -gt 0)
        New-MfCheck 'real clips: size + mtime unchanged (content never read by the runner)' $sum.gg_metadata_identical 'true' $sum.gg_metadata_identical
        New-MfCheck 'criteria block unchanged' $sum.criteria_unchanged 'true' $sum.criteria_unchanged
        New-MfCheck 'manifest verify before / after' ("{0} / {1}" -f $sum.manifest_verify_before, $sum.manifest_verify_after) '0 / 0' (($sum.manifest_verify_before -eq 0) -and ($sum.manifest_verify_after -eq 0))
        New-MfCheck 'leftover processes' (@($sum.leftover_processes | Where-Object { $_ }).Count) '== 0' (@($sum.leftover_processes | Where-Object { $_ }).Count -eq 0)
    )
    Add-MfResult 'PLY-14' 'integrity of the originals' $c
    $b = $sum.budgets_seconds
    $g = $sum.active_seconds_by_group
    $bc = @(
        New-MfCheck 'player_synthetic seconds' $g.player_synthetic ("<= " + $b.player_synthetic) ([double]$g.player_synthetic -le $b.player_synthetic)
        New-MfCheck 'real_clips seconds' $g.real_clips ("<= " + $b.real_clips) ([double]($g.real_clips ?? 0) -le $b.real_clips)
        New-MfCheck 'renderer_library seconds' $g.renderer_library ("<= " + $b.renderer_library) ([double]($g.renderer_library ?? 0) -le $b.renderer_library)
    )
    Add-MfResult 'BUDGET' 'time budgets registered in Task 011' $bc
}

# ---- ISO-01 and LIB-ID-R (tests) ----------------------------------------------------------------------------------------------------------------
Add-MfResult 'ISO-01' 'decode isolation: in-process safeguards' (@(Test-MfFile '^unit:.*\\player-[0-9a-f]{8,}' 15) + @(Test-MfFile '^engine::' 14) + @(Test-MfFile '^device::' 5)) '' 'Helper process: N/A, not introduced (ADR 0020).'
$idChecks = @(Test-MfFile '^identity_safety::' 10) + @(Test-MfFile '^identity::' 5) + @(Test-MfFile '^userdata::' 13)
if ($MutationLog -and (Test-Path -LiteralPath $MutationLog)) {
    $mut = (Get-Content -LiteralPath $MutationLog -Raw).Trim()
    $idChecks += New-MfCheck 'mutation test (weakened proof condition must break a test)' $mut 'BROKE' ($mut -eq 'BROKE')
}
else { $idChecks += New-MfCheck 'mutation test log' 'missing' 'present' $false }
Add-MfResult 'LIB-ID-R' 'clip identity safety' $idChecks

# ---- UI-R01 -------------------------------------------------------------------------------------------------------------------------------------
$ui = Join-Path $run 'ui-r01'
$uc = @(); $hashes = @{}; $blocked = @()
foreach ($f in Get-ChildItem -LiteralPath $ui -Filter '*.json' -ErrorAction SilentlyContinue | Sort-Object Name) {
    $j = Read-MfJson $f.FullName
    $tag = $f.BaseName
    if ($j.mode -in 'none', 'wgpu') { $uc += New-MfCheck "$tag stages" @($j.stages).Count '>= 3' (@($j.stages).Count -ge 3); continue }
    $uc += New-MfCheck "$tag finished normally" $j.run_finished_normally 'true' ($j.run_finished_normally -eq $true)
    $uc += New-MfCheck "$tag stages / adapter / backend recorded" ("{0} / {1} / {2}" -f @($j.stages).Count, $j.adapter_name, $j.adapter_backend) '>= 4 stages, adapter named' ((@($j.stages).Count -ge 4) -and [bool]$j.adapter_name)
    if ($j.mode -eq 'empty') {
        $uc += New-MfCheck "$tag animation frames and pixel hash" ("{0} / {1}" -f $j.animation_frames, $j.screenshot_pixels_fnv64) '> 0 frames, hash present' (([int]$j.animation_frames -gt 0) -and [bool]$j.screenshot_pixels_fnv64)
        $hashes[$tag] = "$($j.adapter_name)|$($j.adapter_backend)|$($j.screenshot_pixels_fnv64)"
    }
}
foreach ($t in @('none', 'wgpu-default', 'wgpu-dx12', 'wgpu-vulkan', 'wgpu-gl') + @(Get-ChildItem -LiteralPath $ui -Filter 'empty-*.stderr.txt' -ErrorAction SilentlyContinue | ForEach-Object { $_.Name -replace '\.stderr\.txt$', '' })) {
    if (-not (Test-Path -LiteralPath (Join-Path $ui "$t.json"))) {
        $se = Join-Path $ui "$t.stderr.txt"
        $msg = if (Test-Path -LiteralPath $se) { (Get-Content -LiteralPath $se -TotalCount 2) -join ' ' } else { 'no stderr' }
        if ($msg -match 'adapter|backend|surface|not supported|unavailable') { $blocked += "$t ($msg)" } else { $uc += New-MfCheck "$t produced a result" 'missing' 'present' $false }
    }
}
$groups = $hashes.GetEnumerator() | Group-Object { ($_.Value -split '\|')[0] + '|' + ($_.Value -split '\|')[2] }
$uiNote = "Display correctness (same adapter): " + (($hashes.GetEnumerator() | Group-Object { ($_.Value -split '\|')[0] } | ForEach-Object { '{0}: {1} distinct pixel hash(es) over {2} runs' -f $_.Name, @($_.Group | ForEach-Object { ($_.Value -split '\|')[2] } | Sort-Object -Unique).Count, $_.Count }) -join '; ') + $(if ($blocked.Count) { '. Not available here (BLOCKED, reason): ' + ($blocked -join '; ') } else { '' }) + '. No performance threshold is registered (recommendation only).'
Add-MfResult 'UI-R01' 'renderer cost matrix' $uc '' $uiNote

# ---- IO-01 --------------------------------------------------------------------------------------------------------------------------------------
$io = Read-MfJson (Join-Path $run 'io-01.json')
if (-not $io) { Add-MfResult 'IO-01' 'thumbnail read volume' @() 'BLOCKED' 'io-01.json missing' }
else {
    $c = @()
    $files = @($io.files)
    $c += New-MfCheck 'files measured' $files.Count '>= 4' ($files.Count -ge 4)
    $maxPct = ($files | Measure-Object -Property thumbnail_read_percent_of_file -Maximum).Maximum
    $maxMib = (($files | Measure-Object -Property thumbnail_read_bytes_including_probe -Maximum).Maximum) / 1MB
    $c += New-MfCheck 'max thumbnail read, % of file' ([math]::Round($maxPct, 1)) '<= 50' ($maxPct -le 50)
    $c += New-MfCheck 'max thumbnail read, MiB' ([math]::Round($maxMib, 2)) '<= 8' ($maxMib -le 8)
    $c += New-MfCheck 'all thumbnails ok' (@($files | Where-Object { -not $_.thumbnail_ok }).Count) '== 0 failed' (@($files | Where-Object { -not $_.thumbnail_ok }).Count -eq 0)
    # indices 0/2 = moov at the end, 1/3 = faststart (same content): the extra read caused by the layout
    if ($files.Count -ge 4) {
        $d = [math]::Abs(($files[0].thumbnail_read_bytes_including_probe + $files[2].thumbnail_read_bytes_including_probe) / 2 - ($files[1].thumbnail_read_bytes_including_probe + $files[3].thumbnail_read_bytes_including_probe) / 2) / 1MB
        $c += New-MfCheck 'moov-at-end vs faststart, extra MiB read per thumbnail' ([math]::Round($d, 3)) '<= 1' ($d -le 1)
    }
    Add-MfResult 'IO-01' 'thumbnail read volume (logical)' $c '' 'Physical disk I/O: NOT RUN (no system counters read). The counter is the own-process logical I/O and includes file-cache hits.'
}

# ---- LIB-14R2 (same thresholds as LIB-14R / LIB-24) -----------------------------------------------------------------------------------------------
$c14 = @(); $c24 = @()
foreach ($name in 'lib14r2-cold', 'lib14r2-warm') {
    $j = Read-MfJson (Join-Path $run "$name.json")
    if (-not $j) { $c14 += New-MfCheck "$name result file" 'missing' 'present' $false; continue }
    $mem = @{}; foreach ($m in $j.memory_inventory) { $mem[$m.label] = $m }
    $scroll = @($j.steps | Where-Object { $_.step -like 'scroll:*' })
    $done = @($scroll | Where-Object { $null -eq $_.status }).Count
    $c14 += New-MfCheck "$name completed scroll passes" $done '== 4' ($done -eq 4)
    $c14 += New-MfCheck "$name partial result" $j.meta.partial 'false' (-not $j.meta.partial)
    $p2 = $mem['after_scroll_pass2'].private_mib; $p4 = $mem['after_scroll_pass4'].private_mib
    $c14 += New-MfCheck "$name private MiB after pass 4 vs pass 2" $p4 ("<= {0} (110 % of {1})" -f ([math]::Round($p2 * 1.1, 1)), $p2) ($p4 -le $p2 * 1.1)
    $maxP = ($j.memory_inventory | Measure-Object -Property private_mib -Maximum).Maximum
    $c14 += New-MfCheck "$name max private MiB over all memory points" $maxP '< 800' ($maxP -lt 800)
    $fp = $mem['first_page_shown'].private_mib; $ie = $mem['idle_end'].private_mib
    $c14 += New-MfCheck "$name private MiB at idle_end vs first_page_shown" $ie ("<= {0} ({1} + 128)" -f ($fp + 128), $fp) ($ie -le $fp + 128)
    $c14 += New-MfCheck "$name handles first page / pass 4 / idle_end (reported)" ("{0} / {1} / {2}" -f $mem['first_page_shown'].handles, $mem['after_scroll_pass4'].handles, $mem['idle_end'].handles) 'report only' $true
    $seek = @($j.steps | Where-Object { $_.step -eq 'seek_first_decodable' }) | Select-Object -First 1
    $vis = @($j.steps | Where-Object { $_.step -eq 'visible_thumbnails' }) | Select-Object -First 1
    $c24 += New-MfCheck "$name seek_first_decodable found a clip" $(if ($seek) { "row $($seek.row_index)" } else { 'missing' }) 'present' ($seek -and $null -eq $seek.status)
    if ($vis) {
        $limit = if ($name -like '*cold') { 10 } else { 3 }
        $c24 += New-MfCheck "$name visible thumbnails timed out" $vis.timed_out 'false' (-not $vis.timed_out)
        $c24 += New-MfCheck "$name time to settled visible thumbnails (s)" ([math]::Round([double]$vis.time_to_settle_s, 3)) "<= $limit" ([double]$vis.time_to_settle_s -le $limit)
        $c24 += New-MfCheck "$name failed thumbnails in that step" $vis.thumbnail_work.failed '== 0' ([int]$vis.thumbnail_work.failed -eq 0)
    }
    else { $c24 += New-MfCheck "$name visible_thumbnails step" 'missing' 'present' $false }
    if ($j.process_io) { $c14 += New-MfCheck "$name process logical read MiB / thumbnails generated / disk cache hits (reported)" ("{0} / {1} / {2}" -f [math]::Round($j.process_io.io_read_bytes / 1MB, 1), $j.process_io.thumbnails_generated_total, $j.process_io.thumbnail_disk_cache_hits_total) 'report only' $true }
}
Add-MfResult 'LIB-14R2' 'scroll passes during thumbnail generation after the player integration (thresholds as LIB-14R)' $c14 '' 'The historical Task 010 LIB-14R FAIL stays recorded; this is a separate re-run.'
Add-MfResult 'LIB-24R2' 'real thumbnails in the window (as LIB-24)' $c24

# ---- HND-01 (census evidence; the classification itself is written in the report from these numbers) -----------------------------------------------
$cen = Read-MfJson (Join-Path $run 'info-census-cold.json')
if (-not $cen) { Add-MfResult 'HND-01' 'handle census' @() 'BLOCKED' 'info-census-cold.json missing' }
else {
    $withTypes = @($cen.memory_inventory | Where-Object { $_.handles_by_type })
    $c = @(New-MfCheck 'memory points carrying a handle census by kernel object type' $withTypes.Count '>= 3' ($withTypes.Count -ge 3))
    $h = @($cen.memory_inventory | Where-Object { $_.label -in 'first_page_shown', 'after_scroll_pass2', 'after_scroll_pass4', 'idle_end' } | ForEach-Object { $_.handles })
    $c += New-MfCheck 'handle counts first page / pass 2 / pass 4 / idle_end (reported)' ($h -join ' / ') 'report only' ($h.Count -ge 3)
    Add-MfResult 'HND-01' 'handle census by type' $c '' 'Leak/bounded-cache/active classification: see the report (growth between passes and cycles, PLY-10).'
}

# ---- UI-REV -------------------------------------------------------------------------------------------------------------------------------------
Add-MfResult 'UI-REV' 'review of the own window' @() 'NOT RUN' 'Executed during development on synthetic data (perf-results/task011/ui-review*); the visual assessment is written in the phase report from the screenshots actually viewed; not part of the frozen run.'

# ---- output -------------------------------------------------------------------------------------------------------------------------------------
$results | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $run 'evaluation-r1.json') -Encoding utf8
foreach ($k in $results.Keys) {
    $r = $results[$k]
    Write-Host ('{0,-10} {1,-8} {2}' -f $k, $r.status, $r.title)
    foreach ($ch in $r.checks | Where-Object { -not $_.ok }) { Write-Host ('             FAIL: {0} = {1} (limit {2})' -f $ch.check, $ch.value, $ch.limit) }
}
$bad = @($results.Values | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count
exit $(if ($bad) { 1 } else { 0 })
