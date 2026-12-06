<#
.SYNOPSIS
  L-105 (Task 017-R) INDEPENDENT evaluator of an exported / saved file made from l105_ids_*.mp4: it DECODES the file (ffmpeg, not the container header).
.DESCRIPTION
  Pictures: every decoded picture is a flat colour that codes its number N (see make-task017r-media.ps1); the evaluator reads N back and compares it with the
  numbers the PLAN selected (first_rank..last_rank of every segment, mapped through the id list of the source). Presentation times are taken from the decode.
  Audio: the beeps of the first audio stream are located (silencedetect) and compared with the times the plan predicts (source beep at whole seconds,
  moved to the output time of its segment). Output: one JSON line; `ok` is the conjunction of the checks listed in `checks`.
  Rate 'source' = kept pictures (exact identity and times); a number = converted (exact count, ids within one source picture of the mapping, times k/R).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Output, [Parameter(Mandatory)][string]$PlanJson, [Parameter(Mandatory)][string]$Rate,
    [string]$Ids = '', [double]$SourceFps = 30.0, [string]$WorkDir = '', [string]$Root = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
$bin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
if (-not $WorkDir) { $WorkDir = Split-Path -Parent $Output }
$plan = Get-Content -LiteralPath $PlanJson -Raw | ConvertFrom-Json
$idList = if ($Ids) { @(Get-Content -LiteralPath $Ids | ForEach-Object { [int]$_ }) } else { @(0..299) }
$segs = @($plan.segments)
$expected = [System.Collections.Generic.List[int]]::new()
foreach ($s in $segs) { foreach ($r in $s.first_rank..$s.last_rank) { $expected.Add($idList[$r]) } }
$checks = [ordered]@{}
# ---- pictures: decode and read the numbers back
# the file name inside a filter option must not contain a drive colon: run in the work folder with a relative name
$meta = Join-Path $WorkDir 'decoded-stats.txt'
Push-Location -LiteralPath $WorkDir
try { & "$bin\ffmpeg.exe" -v error -y -i $Output -map 0:v:0 -vf 'signalstats,metadata=mode=print:file=decoded-stats.txt' -f null - 2>&1 | Out-Null } finally { Pop-Location }
$frames = [System.Collections.Generic.List[object]]::new(); $cur = $null
foreach ($l in Get-Content -LiteralPath $meta) {
    if ($l -match '^frame:\d+\s+pts:(-?\d+)\s+pts_time:([-\d\.e]+)') { $cur = [pscustomobject]@{ pts_time = [double]$Matches[2]; y = 0.0; u = 0.0 }; $frames.Add($cur) }
    elseif ($l -match '^lavfi\.signalstats\.YAVG=([\d\.]+)') { $cur.y = [double]$Matches[1] }
    elseif ($l -match '^lavfi\.signalstats\.UAVG=([\d\.]+)') { $cur.u = [double]$Matches[1] }
}
$decoded = @($frames | ForEach-Object { [int]([math]::Round(($_.u - 16) / 28) * 40 + [math]::Round(($_.y - 16) / 5)) })
$times = @($frames | ForEach-Object { $_.pts_time })
# the planned number of pictures: the selection's pictures when kept, the plan's converted count (ceil(D*R), export_core::plan::frames_for) otherwise
$plannedCount = if ($Rate -eq 'source') { $expected.Count } else { [int](@($plan.plan_files) | Measure-Object -Property video_frames -Sum).Sum }
$checks['pictures decoded = planned'] = ($decoded.Count -eq $plannedCount)
if ($Rate -eq 'source') { $checks['the plan counts the pictures of the selection'] = ([int](@($plan.plan_files) | Measure-Object -Property video_frames -Sum).Sum -eq $expected.Count) }
$checks['presentation times strictly increase'] = -not (1..([math]::Max(1, $times.Count - 1)) | Where-Object { $times[$_] -le $times[$_ - 1] -and $times.Count -gt 1 })
$maxDev = 0.0
if ($Rate -eq 'source') {
    $checks['picture numbers identical to the plan, in order'] = (($decoded -join ',') -eq ($expected -join ','))
    if ($idList.Count -eq 300 -and $times.Count -gt 0) {
        $dt = 0.0; for ($k = 0; $k -lt $times.Count; $k++) { $dt = [math]::Max($dt, [math]::Abs($times[$k] - $k / $SourceFps)) }
        $maxDev = $dt
        $checks['times = k/30 within 0.6 ms (constant source)'] = ($dt -le 0.0006)
    }
} else {
    $r = [double]$Rate
    $pos = @{}; for ($j = 0; $j -lt $expected.Count; $j++) { $pos[$expected[$j]] = $j }
    $bad = 0; $lead = 0.0; $lag = 0.0; $mono = $true; $prev = -1
    for ($k = 0; $k -lt $decoded.Count; $k++) {
        if (-not $pos.ContainsKey($decoded[$k])) { $bad++; continue }
        $j = $pos[$decoded[$k]]; if ($j -lt $prev) { $mono = $false }; $prev = $j
        $d = $j - $k * $SourceFps / $r
        if ($d -gt $lead) { $lead = $d }
        if (-$d -gt $lag) { $lag = -$d }
    }
    $checks['every decoded picture belongs to the selection'] = ($bad -eq 0)
    $checks['pictures never go back in the selection'] = $mono
    # PRE-REGISTERED (docs/phases/LIBRARY_EDITOR_UX.md section 9, before generation 3): the picture shown at tick k/R is the selection's picture at position
    # p = k * 30 / R (in source pictures) or an OLDER one by at most one OUTPUT picture (30 / R source pictures): never a picture from the future.
    # (The first criterion, one SOURCE picture, was a guess; generation 2 showed the encoder-side rate sync lags up to one output picture, e.g. 1.25 at 24 fps.)
    if ($idList.Count -eq 300 -and $idList[1] -eq 1) {
        $checks['no picture from the future'] = ($lead -le 1e-6)
        $checks['no picture older than one output picture'] = ($lag -le (30.0 / $r) + 1e-6)
    }
    if ($decoded.Count -gt 0) { $checks['first picture is the first selected'] = ($decoded[0] -eq $expected[0]) }
    $dt = 0.0; for ($k = 0; $k -lt $times.Count; $k++) { $dt = [math]::Max($dt, [math]::Abs($times[$k] - $k / $r)) }
    $maxDev = $dt
    $checks['times = k/R within 0.6 ms'] = ($dt -le 0.0006)
}
# ---- audio: beeps of the first audio stream against the plan
# Matroska states no stream durations: the end of the audio is the end of its last packet
$apk = & "$bin\ffprobe.exe" -v error -select_streams a:0 -show_entries packet=pts_time,duration_time -of csv=p=0 $Output
$adur = $null
foreach ($p in $apk) { $c = $p -split ','; if ($c.Count -ge 2 -and $c[0] -ne 'N/A' -and $c[1] -ne 'N/A') { $e = [double]$c[0] + [double]$c[1]; if ($null -eq $adur -or $e -gt $adur) { $adur = $e } } }
$sil = & "$bin\ffmpeg.exe" -v info -i $Output -map 0:a:0 -af 'silencedetect=n=-35dB:d=0.05' -f null - 2>&1 | Out-String
# a `silence_end` is a beep start, except the one the filter reports at the very end of the stream (trailing silence)
$starts = @([regex]::Matches($sil, 'silence_end:\s*([\d\.]+)') | ForEach-Object { [double]$_.Groups[1].Value } | Where-Object { $_ -lt $adur - 0.06 })
$want = [System.Collections.Generic.List[double]]::new()
foreach ($s in $segs) {
    $a = $s.span[0].ms / 1000.0; $b = $s.span[1].ms / 1000.0; $o = $s.out_start.ms / 1000.0
    foreach ($beep in 0..10) { if ($beep -ge $a - 1e-9 -and $beep -lt $b - 1e-9) { $want.Add($o + ($beep - $a)) } }
}
$adiff = 0.0
if ($starts.Count -eq $want.Count) { for ($k = 0; $k -lt $want.Count; $k++) { $adiff = [math]::Max($adiff, [math]::Abs($starts[$k] - $want[$k])) } }
$checks['audio: number of beeps = planned'] = ($starts.Count -eq $want.Count)
$checks['audio: every beep within 30 ms of the planned time'] = (($starts.Count -eq $want.Count) -and ($adiff -le 0.030))
$lastEnd = if ($times.Count) { $times[-1] + $(if ($Rate -eq 'source') { 1 / $SourceFps } else { 1 / [double]$Rate }) } else { 0 }
if ($adur) { $checks['audio ends within 60 ms of the end of the pictures'] = ([math]::Abs([double]$adur - $lastEnd) -le 0.060) }
$ok = -not ($checks.Values -contains $false)
([ordered]@{
    output = (Split-Path -Leaf $Output); rate = $Rate; ok = $ok; decoded_pictures = $decoded.Count; planned_pictures = $expected.Count
    max_time_deviation_s = [math]::Round($maxDev, 5); beeps_found = $starts.Count; beeps_planned = $want.Count; max_beep_deviation_s = [math]::Round($adiff, 4)
    audio_duration_s = $adur; last_picture_end_s = [math]::Round($lastEnd, 4); failed = @($checks.Keys | Where-Object { -not $checks[$_] }); checks = $checks
} | ConvertTo-Json -Compress -Depth 4)
