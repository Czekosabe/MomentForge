<#
.SYNOPSIS
  L-105 (Task 017-R): the regression of the export path on the identifiable sources, for one generation (EXP-L105-01..06).
  For every case: the export (mf-edittool, exact ranges), then the INDEPENDENT decode check (l105-evaluate.ps1). One JSON line per case in summary.jsonl.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Generation, [string]$Root = (Split-Path -Parent $PSScriptRoot),
      # the folder of the mf-edittool.exe to run (an official generation runs the FROZEN copy, never target/release)
      [string]$BinDir = '',
      # run only the cases with these names (diagnostics); an official run runs all of them and the negative controls
      [string]$Only = '')   # names separated by |
$ErrorActionPreference = 'Stop'
$base = Join-Path $Root "perf-results/task017/l105/regression-$Generation"
New-Item -ItemType Directory -Force -Path $base | Out-Null
$src = Join-Path $Root 'perf-results/task017/l105/source'
$cfr = Join-Path $src 'l105_ids_cfr.mp4'; $vfr = Join-Path $src 'l105_ids_vfr.mp4'
if (-not $BinDir) { $BinDir = Join-Path $Root 'target/release' }
$exe = Join-Path $BinDir 'mf-edittool.exe'
$bin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
# ranges avoid the beeps (whole seconds, 100 ms) and are NOT on picture boundaries: 5/4 s = 37.5 pictures
$ranges = '5/4-15/4+9/2-15/2+33/4-39/4'
$cases = @(
    @{ name = 'A-cfr-kept-hevc-mkv'; src = $cfr; rate = 'source'; fps = 'source'; kind = 'export'; ids = '' },
    @{ name = 'B-cfr-24-hevc-mkv'; src = $cfr; rate = '24'; fps = '24'; kind = 'export'; ids = '' },
    @{ name = 'C-cfr-20-hevc-mkv'; src = $cfr; rate = '20'; fps = '20'; kind = 'export'; ids = '' },
    @{ name = 'D-cfr-15-hevc-mkv'; src = $cfr; rate = '15'; fps = '15'; kind = 'export'; ids = '' },
    @{ name = 'E-vfr-kept-hevc-mkv'; src = $vfr; rate = 'source'; fps = 'source'; kind = 'export'; ids = (Join-Path $src 'ids_vfr.txt') },
    @{ name = 'F-vfr-24-hevc-mkv'; src = $vfr; rate = '24'; fps = '24'; kind = 'export'; ids = (Join-Path $src 'ids_vfr.txt') },
    @{ name = 'G-cfr-exactsave-h264-mp4'; src = $cfr; rate = 'source'; fps = 'source'; kind = 'exact-save'; ids = '' },
    # Task 017-R, found in the real window: the MP4 muxer wrote an edit list one picture short (278 packets, 277 pictures decoded). These cases decode the result.
    @{ name = 'H-cfr-kept-h264-mp4-mix'; src = $cfr; rate = 'source'; fps = 'source'; kind = 'export'; ids = ''; container = 'mp4'; codec = 'h264'; audio = 'mix' },
    @{ name = 'I-cfr-kept-h264-mp4-separate'; src = $cfr; rate = 'source'; fps = 'source'; kind = 'export'; ids = ''; container = 'mp4'; codec = 'h264'; audio = 'separate' },
    @{ name = 'J-cfr-24-h264-mp4-mix'; src = $cfr; rate = '24'; fps = '24'; kind = 'export'; ids = ''; container = 'mp4'; codec = 'h264'; audio = 'mix' },
    @{ name = 'K-vfr-kept-h264-mp4-mix'; src = $vfr; rate = 'source'; fps = 'source'; kind = 'export'; ids = (Join-Path $src 'ids_vfr.txt'); container = 'mp4'; codec = 'h264'; audio = 'mix' },
    # the MP4 muxer rounds the end of the edit list to whole milliseconds; the last picture is cut when the last picture time is k/30 s with a fraction of 1/3 ms,
    # i.e. when (pictures - 1) mod 3 = 1. The ranges above give 210 pictures (fraction 2/3: rounded up, hidden); these give 209 (fraction 1/3: cut by the defect)
    @{ name = 'L-cfr-kept-h264-mp4-mix-209'; src = $cfr; rate = 'source'; fps = 'source'; kind = 'export'; ids = ''; container = 'mp4'; codec = 'h264'; audio = 'mix'; ranges = '5/4-15/4+9/2-15/2+33/4-583/60' },
    @{ name = 'M-cfr-kept-h264-mp4-separate-209'; src = $cfr; rate = 'source'; fps = 'source'; kind = 'export'; ids = ''; container = 'mp4'; codec = 'h264'; audio = 'separate'; ranges = '5/4-15/4+9/2-15/2+33/4-583/60' },
    @{ name = 'N-cfr-exactsave-h264-mp4-209'; src = $cfr; rate = 'source'; fps = 'source'; kind = 'exact-save'; ids = ''; ranges = '5/4-15/4+9/2-15/2+33/4-583/60' }
)
if ($Only) { $onlyNames = $Only -split [regex]::Escape("|"); $cases = @($cases | Where-Object { $onlyNames -contains $_.name }) }
$summary = Join-Path $base 'summary.jsonl'; Remove-Item -LiteralPath $summary -ErrorAction SilentlyContinue
foreach ($c in $cases) {
    $dir = Join-Path $base $c.name; New-Item -ItemType Directory -Force -Path (Join-Path $dir 'out'), (Join-Path $dir 'trace') | Out-Null
    $rg = @(); foreach ($r in ($(if ($c.ranges) { $c.ranges } else { $ranges }) -split '\+')) { $rg += @('--range-exact', $r) }
    # the plan of this selection (nothing is written): the segments the evaluator compares with
    $planArgs = @('export-plan', '--ffmpeg-dir', $bin, '--input', $c.src, '--container', 'mkv', '--codec', 'hevc', '--fps', $c.fps, '--mode', 'quality', '--audio-mode', 'separate') + $rg
    (& $exe @planArgs | Out-String) | Set-Content -LiteralPath (Join-Path $dir 'plan.json') -Encoding utf8
    $env:MF_EXPORT_TRACE_DIR = Join-Path $dir 'trace'
    try {
        if ($c.kind -eq 'export') {
            $a = @('export', '--ffmpeg-dir', $bin, '--input', $c.src, '--out-dir', (Join-Path $dir 'out'), '--container', $(if ($c.container) { $c.container } else { 'mkv' }), '--codec', $(if ($c.codec) { $c.codec } else { 'hevc' }), '--fps', $c.fps, '--mode', 'size', '--limit', '25MB', '--audio-mode', $(if ($c.audio) { $c.audio } else { 'mix' }), '--audio-kbps', '96') + $rg
        } else {
            $a = @('exact-save', '--ffmpeg-dir', $bin, '--input', $c.src, '--out-dir', (Join-Path $dir 'out'), '--encoder', 'nvenc') + $rg
        }
        (& $exe @a 2>&1 | Out-String) | Set-Content -LiteralPath (Join-Path $dir 'result.json') -Encoding utf8
    } finally { Remove-Item Env:\MF_EXPORT_TRACE_DIR -ErrorAction SilentlyContinue }
    $res = $null; try { $res = Get-Content -LiteralPath (Join-Path $dir 'result.json') -Raw | ConvertFrom-Json } catch { }
    $files = @(Get-ChildItem -LiteralPath (Join-Path $dir 'out') -File -ErrorAction SilentlyContinue)
    $line = [ordered]@{ case = $c.name; kind = $c.kind; rate = $c.rate; tool_ok = $res.ok; tool_error = $res.error; files = $files.Count }
    if ($files.Count -ge 1) {
        $ev = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'l105-evaluate.ps1') -Output $files[0].FullName -PlanJson (Join-Path $dir 'plan.json') -Rate $c.rate -Ids $c.ids -WorkDir $dir | Select-Object -Last 1
        Set-Content -LiteralPath (Join-Path $dir 'evaluation.json') -Value $ev -Encoding utf8
        $e = $ev | ConvertFrom-Json
        $line.eval_ok = $e.ok; $line.decoded = $e.decoded_pictures; $line.planned = $e.planned_pictures; $line.failed = ($e.failed -join '; ')
        $line.beeps = "$($e.beeps_found)/$($e.beeps_planned)"; $line.beep_dev_s = $e.max_beep_deviation_s; $line.time_dev_s = $e.max_time_deviation_s
    }
    ($line | ConvertTo-Json -Compress) | Add-Content -LiteralPath $summary
}
if ($Only) { Get-Content -LiteralPath $summary; return }   # a diagnostic subset has no case A to damage
# EXP-L105-06: NEGATIVE CONTROLS. Files damaged on purpose from the output of case A; the evaluator MUST report them (a check that cannot fail proves nothing).
$a0 = Join-Path $base 'A-cfr-kept-hevc-mkv'; $okFile = (Get-ChildItem -LiteralPath (Join-Path $a0 'out') -File | Select-Object -First 1).FullName
$ctl = Join-Path $base 'controls'; New-Item -ItemType Directory -Force -Path $ctl | Out-Null
$ff = Join-Path $bin 'ffmpeg.exe'
& $ff -v error -y -i $okFile -map 0 -c copy -frames:v 209 (Join-Path $ctl 'N1-last-picture-lost.mkv') 2>&1 | Out-Null
& $ff -v error -y -i $okFile -itsoffset 0.1 -i $okFile -map 0:v -map 1:a -c copy (Join-Path $ctl 'N2-audio-late-100ms.mkv') 2>&1 | Out-Null
& $ff -v error -y -i $okFile -map 0:v:0 -vf "select='not(eq(n\,100))',setpts=N/30/TB" -an -c:v mpeg4 -q:v 2 (Join-Path $ctl 'N3-middle-picture-lost.mkv') 2>&1 | Out-Null
$want = @{ 'N1-last-picture-lost.mkv' = 'pictures decoded = planned'; 'N2-audio-late-100ms.mkv' = 'audio: every beep within 30 ms of the planned time'; 'N3-middle-picture-lost.mkv' = 'pictures decoded = planned' }
foreach ($f in Get-ChildItem -LiteralPath $ctl -File -Filter *.mkv) {
    $ev = & pwsh -NoProfile -File (Join-Path $PSScriptRoot 'l105-evaluate.ps1') -Output $f.FullName -PlanJson (Join-Path $a0 'plan.json') -Rate source -WorkDir $ctl | Select-Object -Last 1
    $e = $ev | ConvertFrom-Json
    $detected = (-not $e.ok) -and ($e.failed -contains $want[$f.Name])
    $line = [ordered]@{ case = "control $($f.Name)"; kind = 'negative-control'; expected_failure = $want[$f.Name]; eval_ok = $e.ok; failed = ($e.failed -join '; '); control_detected = $detected }
    ($line | ConvertTo-Json -Compress) | Add-Content -LiteralPath $summary
}
Get-Content -LiteralPath $summary
