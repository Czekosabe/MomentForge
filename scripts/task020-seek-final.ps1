#requires -Version 7.0
<#
.SYNOPSIS
  Task 020, SEEK-R02 final (product defaults, no environment override; memory read from the bench's `mem` list): seek-latency series of the real mf-library window on authorised private copies (R04 = the L-142 material, R03 = control), one isolated library per
  copy, own window, no audio, watcher off. Variants (criteria S1..S7 in docs/phases/SEEK_SMART_UX.md, registered BEFORE this run):
    exact-pre2500  exact seek with the 2.5 s step back (the state before Task 020)   -> env MF_SEEK_PREROLL_MS=2500
    exact-pre0     exact seek without the step back (closed-GOP proof)               -> env MF_SEEK_PREROLL_MS=0
    preview-pre0   fast preview seek (what the window does while the bar is dragged)
    burst-pre2500 / burst-pre0   12 preview seeks followed by one exact seek (coalescing)
  Each variant is its own process (cold start). Never overwrites its result file; the copies are removed from the work folder (path checked) afterwards.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Corpus, [Parameter(Mandatory)][string]$Work, [Parameter(Mandatory)][string]$Out,
      [string]$Materials = 'R04,R03', [int]$Reps = 2)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$targets = @{ R04 = '1.0,5.0,8.8,12.5,16.0,14.0,9.0,3.0,0.4,16.9'; R03 = '5,100,47.3,170,12.1,90,3.3,150,60,120.5'; R05 = '1.0,5.0,8.8,12.5,13.0,10.0,6.0,3.0,0.4,13.5' }
$variants = @(
    @{ name = 'exact-default'; kind = 'exact' }, @{ name = 'preview-default'; kind = 'preview' }, @{ name = 'burst-default'; kind = 'burst' })
$run = Join-Path $Work ('seekseries-' + (Get-Date -Format 'HHmmss')); New-Item -ItemType Directory -Force -Path $run | Out-Null
$rows = foreach ($m in ($Materials -split ',' | Where-Object { $_ })) {
    foreach ($v in $variants) {
        $d = Join-Path $run "$m-$($v.name)"; $rec = Join-Path $d 'rec'; New-Item -ItemType Directory -Force -Path $rec | Out-Null
        Copy-Item -LiteralPath (Join-Path $Corpus "$m.mp4") -Destination (Join-Path $rec "$m.mp4")
        $o = Join-Path $d 'bench.json'
        Remove-Item Env:MF_SEEK_PREROLL_MS -ErrorAction SilentlyContinue   # the product default is measured
        try {
            $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$(Join-Path $d 'data')`"", '--add-folder', "`"$rec`"", '--ffmpeg-dir', "`"$ff`"", '--no-audio', '--no-watch', '--bench', 'seekseries',
                '--seek-kind', $v.kind, '--seek-targets', $targets[$m], '--seek-reps', "$Reps", '--out', "`"$o`"") -PassThru -WindowStyle Normal
            if (-not $p.WaitForExit(300000)) { $p.Kill($true); [pscustomobject]@{ material = $m; variant = $v.name; error = 'timeout 300 s' }; continue }
        } finally { }
        if (-not (Test-Path -LiteralPath $o)) { [pscustomobject]@{ material = $m; variant = $v.name; error = "no result file, exit $($p.ExitCode)" }; continue }
        $j = Get-Content -LiteralPath $o -Raw | ConvertFrom-Json -Depth 40
        $steps = @($j.steps); if ($steps.Count -eq 0) { $steps = @($j.results) }
        $ss = $steps | Where-Object { $_.step -eq 'seek_series' } | Select-Object -First 1
        $mem0 = @($j.mem) | Where-Object { $_.label -eq 'seek_series_start' } | Select-Object -First 1
        $mem1 = @($j.mem) | Where-Object { $_.label -eq 'seek_series_end' } | Select-Object -First 1
        $mem2 = @($j.mem) | Where-Object { $_.label -eq 'after_player_gone' } | Select-Object -First 1
        [pscustomobject]@{ material = $m; variant = $v.name; exit = $p.ExitCode; seeks = $ss.seeks; timeouts = $ss.timeouts; status = $ss.status; ui_latency_ms = $ss.ui_latency_ms; decode_ms = $ss.decode_ms
            deviation_ms = $ss.deviation_ms; ui_frames = $ss.ui_frames_during_series; mem_start = $mem0; mem_end = $mem1; mem_after_player = $mem2; rows = $ss.rows }
    }
}
[pscustomobject]@{ task = 'task020'; id = 'SEEK-R02'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; rows = @($rows) } | ConvertTo-Json -Depth 10 | Set-Content -LiteralPath $Out -Encoding utf8
$full = (Resolve-Path -LiteralPath $run).Path
if ($full.StartsWith((Resolve-Path -LiteralPath $Work).Path) -and (Split-Path -Leaf $full) -like 'seekseries-*') { Remove-Item -LiteralPath $full -Recurse -Force }
"done: $Out"
