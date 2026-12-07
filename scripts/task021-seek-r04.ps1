#requires -Version 7.0
<#
.SYNOPSIS
  Task 021, SEEK-R04-R: exact-seek latency of the real mf-library window on authorised private copies (R04 = the L-142 material, R03 = control), product policy
  (the closed-GOP proof of edit_core::gop decides the step back) against the forced 2.5 s step back (MF_SEEK_PREROLL_MS=2500) in the SAME session order A B A B,
  one isolated library per run, own window, no audio, watcher off. The editor opens its session through the same Session::open path (it passes no proof of its own).
  Keeps the bench JSON of every run. Never overwrites; the copies are removed from a temporary folder (path checked). Numbers only - no names, paths or hashes.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Corpus, [Parameter(Mandatory)][string]$Out, [int]$Reps = 2, [string[]]$Order = @('policy', 'pre2500', 'policy', 'pre2500'))
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Out) { throw "exists, never overwritten: $Out" }
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$targets = @{ R04 = '1.0,5.0,8.8,12.5,16.0,14.0,9.0,3.0,0.4,16.9'; R03 = '5,100,47.3,170,12.1,90,3.3,150,60,120.5' }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
foreach ($m in 'R04', 'R03') {
    $seq = if ($m -eq 'R04') { $Order } else { @('policy', 'pre2500') }
    $n = 0
    foreach ($variant in $seq) {
        $n++
        $d = Join-Path ([IO.Path]::GetFullPath($env:TEMP)) ('mf-t021-seek-' + [guid]::NewGuid().ToString('N').Substring(0, 8)); $rec = Join-Path $d 'rec'
        New-Item -ItemType Directory -Force -Path $rec | Out-Null
        Copy-Item -LiteralPath (Join-Path $Corpus "$m.mp4") -Destination (Join-Path $rec "$m.mp4")
        $o = Join-Path $Out "$m-$variant-$n.json"
        if ($variant -eq 'pre2500') { $env:MF_SEEK_PREROLL_MS = '2500' } else { Remove-Item Env:MF_SEEK_PREROLL_MS -ErrorAction SilentlyContinue }
        $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$(Join-Path $d 'data')`"", '--add-folder', "`"$rec`"", '--ffmpeg-dir', "`"$ff`"", '--no-audio', '--no-watch', '--bench', 'seekseries',
            '--seek-kind', 'exact', '--seek-targets', $targets[$m], '--seek-reps', "$Reps", '--out', "`"$o`"") -PassThru -WindowStyle Normal
        if (-not $p.WaitForExit(300000)) { $p.Kill($true); "$m ${variant}: TIMEOUT" } else { "$m ${variant}: exit $($p.ExitCode)" }
        Remove-Item Env:MF_SEEK_PREROLL_MS -ErrorAction SilentlyContinue
        $full = [IO.Path]::GetFullPath($d)
        if ($full.StartsWith([IO.Path]::GetFullPath($env:TEMP)) -and (Split-Path -Leaf $full) -like 'mf-t021-seek-*') { Remove-Item -LiteralPath $full -Recurse -Force }
    }
}
