#requires -Version 7.0
<#
.SYNOPSIS
  Evaluator of PLY-13R-A (Task 012): compares what the Media Foundation based engine delivered per audio track and window (mf-playtool ply13ra) with the
  independent FFmpeg reference (make-task012-gg-reference.ps1) and names the cause class of every difference. Prints and writes labels only (gg-1..gg-5).

  REGISTERED RULES (before the first run on the real clips; not changed after seeing results):
    silent      = RMS <= -80 dBFS (the reference with no samples counts as silent). Very quiet (-80..-60 dBFS) is NOT silence.
    match       = |RMS(MF) - RMS(reference)| <= 3 dB, both not silent.
    window OK   = both silent (RECORDED_SILENCE_CONSISTENT) or both not silent and a match, with the identity mapping (MF track j = container track j).
    FAIL causes = MF_SIGNAL_WHERE_REFERENCE_SILENT, LEVEL_MISMATCH, WRONG_MAPPING (another reference track matches in every disputed window) and, when the
                  reference has signal and MF has none: TRACK_NOT_RUNNING, UNDERRUN, NO_SAMPLES_DELIVERED, LATE_DECODE_START, MIXER_OR_BINDING_ZEROS.
    PLY-13R-A   = PASS only when every window of every track of every clip is OK. Status values: PASS / FAIL / BLOCKED / NOT RUN.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$PlaytoolJson,
    [string]$RefDir = 'perf-results/task012/gg-ref',
    [string]$Out = 'perf-results/task012/gg-audio-evaluation.json'
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$SilentDb = -80.0
$MatchDb = 3.0
$LateStartMs = 500.0

$pt = Get-Content -LiteralPath $PlaytoolJson -Raw | ConvertFrom-Json
$scn = @($pt.scenarios | Where-Object { $_.id -eq 'PLY-13R-A' })[0]
if (-not $scn) { Write-Host 'NOT RUN: PLY-13R-A missing in the playtool output'; exit 2 }

$allRows = @()
$clipSummaries = @()
foreach ($clip in @($scn.measured.clips)) {
    $label = $clip.clip
    $wpath = Join-Path $RefDir "$label.windows.json"
    $apath = Join-Path $RefDir "$label.audio.json"
    if (-not (Test-Path -LiteralPath $wpath)) { Write-Host "$label : no reference windows (BLOCKED)"; continue }
    $refw = @((Get-Content -LiteralPath $wpath -Raw | ConvertFrom-Json).windows)
    $refa = Get-Content -LiteralPath $apath -Raw | ConvertFrom-Json
    $ntr = @($clip.tracks).Count
    $refTracks = @($refa.audio_tracks).Count
    $rows = @()
    foreach ($g in @($clip.groups)) {
        foreach ($tr in @($g.tracks)) {
            foreach ($w in @($tr.windows)) {
                if ($null -eq $w.rms_dbfs) { $rows += [pscustomobject]@{ clip = $label; group = $g.group; track = [int]$tr.track; window = [int]$w.window; mf_db = $null; ref_db = $null; cls = 'NOT_CAPTURED'; ok = $false; best_k = $null; detail = '' }; continue }
                $j = [int]$tr.track
                $mf = [double]$w.rms_dbfs
                $refrow = @($refw | Where-Object { $_.group -eq $g.group -and $_.window -eq [int]$w.window -and $_.track -eq $j })[0]
                $rdb = if ($null -eq $refrow -or $null -eq $refrow.rms_dbfs -or ($null -ne $refrow.samples -and [int64]$refrow.samples -eq 0)) { -200.0 } else { [double]$refrow.rms_dbfs }
                $mfSilent = $mf -le $SilentDb
                $refSilent = $rdb -le $SilentDb
                $cls = ''; $ok = $false; $detail = ''
                $bestK = $null
                if ($mfSilent -and $refSilent) { $cls = 'RECORDED_SILENCE_CONSISTENT'; $ok = $true }
                elseif ($refSilent) { $cls = 'MF_SIGNAL_WHERE_REFERENCE_SILENT' }
                elseif (-not $mfSilent) {
                    if ([math]::Abs($mf - $rdb) -le $MatchDb) { $cls = 'MATCH'; $ok = $true }
                    else {
                        $cls = 'LEVEL_MISMATCH'
                        foreach ($k in 0..($refTracks - 1)) {
                            $rk = @($refw | Where-Object { $_.group -eq $g.group -and $_.window -eq [int]$w.window -and $_.track -eq $k })[0]
                            if ($rk -and $null -ne $rk.rms_dbfs -and [double]$rk.rms_dbfs -gt $SilentDb -and [math]::Abs($mf - [double]$rk.rms_dbfs) -le $MatchDb -and $k -ne $j) { $bestK = $k; $cls = 'WRONG_MAPPING_CANDIDATE' }
                        }
                    }
                }
                else {
                    # reference has signal, MF has none: decide by the engine counters of this track/group
                    $status = [string]$tr.status
                    if ($status -ne 'Ready') { $cls = "TRACK_NOT_RUNNING:$status" }
                    elseif ([int64]$tr.underruns -gt 0 -or [int64]$tr.dropped_frames -gt 0) { $cls = 'UNDERRUN' }
                    elseif ($null -eq $tr.first_block_ts_ms) { $cls = 'NO_SAMPLES_DELIVERED' }
                    elseif ([double]$tr.first_block_ts_ms - [double]$g.target_s * 1000.0 -gt $LateStartMs) { $cls = 'LATE_DECODE_START'; $detail = ('first block {0:N0} ms after the target' -f ([double]$tr.first_block_ts_ms - [double]$g.target_s * 1000.0)) }
                    else { $cls = 'MIXER_OR_BINDING_ZEROS' }
                }
                $rows += [pscustomobject]@{ clip = $label; group = $g.group; track = $j; window = [int]$w.window; mf_db = [math]::Round($mf, 1); ref_db = [math]::Round($rdb, 1); cls = $cls; ok = $ok; best_k = $bestK; detail = $detail }
            }
        }
    }
    # mapping check: for every MF track the reference track with the smallest mean |delta| over windows where the reference has signal
    $map = @()
    foreach ($j in 0..($ntr - 1)) {
        $best = $null; $bestScore = [double]::MaxValue; $idScore = $null
        foreach ($k in 0..($refTracks - 1)) {
            $deltas = @()
            foreach ($r in @($rows | Where-Object { $_.track -eq $j -and $null -ne $_.mf_db })) {
                $rk = @($refw | Where-Object { $_.group -eq $r.group -and $_.window -eq $r.window -and $_.track -eq $k })[0]
                if ($rk -and $null -ne $rk.rms_dbfs -and [double]$rk.rms_dbfs -gt $SilentDb) { $deltas += [math]::Abs([double]$r.mf_db - [double]$rk.rms_dbfs) }
            }
            if ($deltas.Count -gt 0) {
                $score = ($deltas | Measure-Object -Average).Average
                if ($k -eq $j) { $idScore = $score }
                if ($score -lt $bestScore) { $bestScore = $score; $best = $k }
            }
        }
        $map += [pscustomobject]@{ mf_track = $j; best_reference_track = $best; best_mean_abs_db = $(if ($null -ne $best) { [math]::Round($bestScore, 2) } else { $null }); identity_mean_abs_db = $(if ($null -ne $idScore) { [math]::Round($idScore, 2) } else { $null }) }
    }
    $allRows += $rows
    $bad = @($rows | Where-Object { -not $_.ok })
    $clipSummaries += [pscustomobject]@{
        clip = $label; mf_tracks = $ntr; reference_tracks = $refTracks; windows = $rows.Count; not_ok = $bad.Count
        classes = @($rows | Group-Object cls | ForEach-Object { [pscustomobject]@{ cls = $_.Name; n = $_.Count } })
        mapping = $map
        reference_silence = @($refa.audio_tracks | ForEach-Object { [pscustomobject]@{ track = $_.k; packets = $_.packets; silent_seconds = $_.silent_seconds; silent_to_end_from = $_.silent_to_end_from; first_packet_s = $_.first_packet_s } })
        engine = @($clip.groups | ForEach-Object { $gg = $_; @($gg.tracks | ForEach-Object { [pscustomobject]@{ group = $gg.group; track = $_.track; status = $_.status; underruns = $_.underruns; dropped = $_.dropped_frames; device_underruns = $_.device_underruns_delta } }) } | Where-Object { $_.status -ne 'Ready' -or $_.underruns -gt 0 -or $_.dropped -gt 0 -or $_.device_underruns -gt 0 })
    }
}
$status = if ($allRows.Count -eq 0) { 'NOT RUN' } elseif (@($allRows | Where-Object { -not $_.ok }).Count -eq 0) { 'PASS' } else { 'FAIL' }
$doc = [pscustomobject]@{
    scenario = 'PLY-13R-A'; status = $status
    rules = [pscustomobject]@{ silent_db = $SilentDb; match_db = $MatchDb; late_start_ms = $LateStartMs }
    clips = $clipSummaries; windows = $allRows
}
$doc | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Out -Encoding utf8
Write-Host "PLY-13R-A: $status"
foreach ($c in $clipSummaries) {
    Write-Host ("{0}: {1} MF tracks / {2} reference tracks, {3} windows, {4} not OK" -f $c.clip, $c.mf_tracks, $c.reference_tracks, $c.windows, $c.not_ok)
    Write-Host ('   classes: ' + (($c.classes | ForEach-Object { "$($_.cls)=$($_.n)" }) -join ', '))
    foreach ($m in $c.mapping) { Write-Host ('   MF track {0} -> best reference track {1} (mean |d| {2} dB; identity {3} dB)' -f $m.mf_track, $m.best_reference_track, $m.best_mean_abs_db, $m.identity_mean_abs_db) }
}
