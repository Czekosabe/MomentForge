<#
.SYNOPSIS
  L-105 / EXP-L105-02 (Task 017-R): the EXACT request of the real window, replayed through mf-edittool, compared with what the window did.
.DESCRIPTION
  Input: the kept run folder of scripts/measure-task017-editor-ui.ps1 (MF_KEEP_OUTPUTS=1); its `trace` folder holds `*-replay-args.txt` (the request as the window
  built it: exact fractional ranges, container, codec, resolution, rate, mode, limit, audio) and `*-attempt-file0-kbps*.txt` (plan numbers, encoder arguments and
  the filter graph of every encoder attempt). The replay file is run by `mf-edittool export --args-file` into a fresh folder with its own trace. Compared:
  planned pictures, segments of the plan, filter graph (text), encoder arguments (paths normalized), and the pictures of the two result files (independent decode count).
  Output: one JSON line (also written to -OutFile).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$RunDir, [Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$OutFile, [string]$Root = (Split-Path -Parent $PSScriptRoot))
$ErrorActionPreference = 'Stop'
$RunDir = (Resolve-Path -LiteralPath $RunDir).Path; $BinDir = (Resolve-Path -LiteralPath $BinDir).Path
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$tdir = Join-Path $RunDir 'trace'
$replay = @(Get-ChildItem -LiteralPath $tdir -Filter '*replay-args.txt' | Sort-Object Name)
if (-not $replay.Count) { throw "no replay-args in $tdir" }
# the first export of the run (name ui-export): the replay written when its plan was prepared
$uiAtt = @(Get-ChildItem -LiteralPath $tdir -Filter '*attempt-file0-*.txt' | Sort-Object Name)[0]
$work = Join-Path $RunDir 'cli-replay'; $cliTrace = Join-Path $work 'trace'; $cliOut = Join-Path $work 'out'
New-Item -ItemType Directory -Force -Path $cliTrace, $cliOut | Out-Null
$env:MF_EXPORT_TRACE_DIR = $cliTrace
try { $json = (& (Join-Path $BinDir 'mf-edittool.exe') --args-file $replay[0].FullName --out-dir $cliOut 2>&1 | Out-String) } finally { Remove-Item Env:\MF_EXPORT_TRACE_DIR -ErrorAction SilentlyContinue }
Set-Content -LiteralPath (Join-Path $work 'result.json') -Value $json -Encoding utf8
$res = $json | ConvertFrom-Json
$cliAtt = @(Get-ChildItem -LiteralPath $cliTrace -Filter '*attempt-file0-*.txt' | Sort-Object Name)[0]
function Read-MfAttempt([string]$f) {
    $t = Get-Content -LiteralPath $f -Raw
    $head, $rest = $t -split "args:\r?\n", 2
    $argText, $graph = $rest -split "\r?\n--- graph ---\r?\n", 2
    $args2 = @($argText -split "\r?\n" | Where-Object { $_ -ne '' })
    # paths that must differ between two runs: the temp graph file, input/output file URLs
    $norm = for ($i = 0; $i -lt $args2.Count; $i++) {
        if ($args2[$i] -eq '-/filter_complex') { '-/filter_complex'; '<graph file>'; $i++ }
        elseif ($args2[$i] -like 'file:*') { 'file:<path>' }
        else { $args2[$i] }
    }
    [pscustomobject]@{ head = (($head -split "\r?\n" | Where-Object { $_ -notlike 'tool=*' }) -join "`n"); args = ($norm -join "`n"); graph = $graph.Trim() }
}
$u = Read-MfAttempt $uiAtt.FullName; $c = Read-MfAttempt $cliAtt.FullName
$cliFile = @(Get-ChildItem -LiteralPath $cliOut -File)[0]
$uiFile = @(Get-ChildItem -LiteralPath (Join-Path $RunDir 'clips') -File -Filter 'ui-export.mkv')[0]
function Get-MfFrames([string]$f) { [int]((& (Join-Path $ffBin 'ffprobe.exe') -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 $f) | Select-Object -First 1) }
$out = [ordered]@{
    replay_args_file = $replay[0].Name; ui_attempt = $uiAtt.Name; cli_attempt = $cliAtt.Name
    plan_and_segments_identical = ($u.head -eq $c.head); graph_identical = ($u.graph -eq $c.graph); encoder_args_identical = ($u.args -eq $c.args)
    ui_frames_in_file = if ($uiFile) { Get-MfFrames $uiFile.FullName } else { $null }; cli_frames_in_file = if ($cliFile) { Get-MfFrames $cliFile.FullName } else { $null }
    cli_ok = $res.ok; cli_error = $res.error
}
$out.pass = [bool]($out.plan_and_segments_identical -and $out.graph_identical -and $out.encoder_args_identical -and $out.cli_ok -and $out.ui_frames_in_file -and ($out.ui_frames_in_file -eq $out.cli_frames_in_file))
if (-not $out.plan_and_segments_identical) { $out.head_ui = $u.head; $out.head_cli = $c.head }
($out | ConvertTo-Json -Compress -Depth 4) | Tee-Object -FilePath $OutFile
