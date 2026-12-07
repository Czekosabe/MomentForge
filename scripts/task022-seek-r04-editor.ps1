#requires -Version 7.0
<#
.SYNOPSIS
  Task 022, SEEK-EDITOR-R: exact-seek latency and outcome of the real EDITOR window (editor_script series, MF_EDITOR_SEEKS) on authorised private copies
  (R04 = the L-142 material, R03 = control), product policy against the forced 2.5 s step back (MF_SEEK_PREROLL_MS=2500) in the SAME session, order A B A B
  (R04) and A B (R03), one isolated library per run, own window, no audio, watcher off. The targets are the Task 021 targets, each twice.
  Criteria (registered before the run): every run exits 0 and its result file has the check `SEEK-EDITOR-R series` PASS (all seeks measured, none timed out);
  the product policy must not be slower than the forced step back by more than 10 % at the median on R04 (no regression), refused seeks are reported, not hidden.
  Never overwrites; the copies live in a temporary folder that is removed after the path is checked. Numbers only - no names, paths or hashes.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Corpus, [Parameter(Mandatory)][string]$Out, [string[]]$Order = @('policy', 'pre2500', 'policy', 'pre2500'))
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Out) { throw "exists, never overwritten: $Out" }
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$base = @{ R04 = '1.0,5.0,8.8,12.5,16.0,14.0,9.0,3.0,0.4,16.9'; R03 = '5,100,47.3,170,12.1,90,3.3,150,60,120.5' }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
foreach ($m in 'R04', 'R03') {
    $seq = if ($m -eq 'R04') { $Order } else { @('policy', 'pre2500') }
    $targets = "$($base[$m]),$($base[$m])"
    $n = 0
    foreach ($variant in $seq) {
        $n++
        $d = Join-Path ([IO.Path]::GetFullPath($env:TEMP)) ('mf-t022-seek-' + [guid]::NewGuid().ToString('N').Substring(0, 8)); $rec = Join-Path $d 'rec'
        New-Item -ItemType Directory -Force -Path $rec | Out-Null
        $copy = Join-Path $rec "$m.mp4"
        Copy-Item -LiteralPath (Join-Path $Corpus "$m.mp4") -Destination $copy
        $o = Join-Path $Out "$m-$variant-$n.json"
        if ($variant -eq 'pre2500') { $env:MF_SEEK_PREROLL_MS = '2500' } else { Remove-Item Env:MF_SEEK_PREROLL_MS -ErrorAction SilentlyContinue }
        $env:MF_EDITOR_SEEKS = $targets
        $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$(Join-Path $d 'data')`"", '--ffmpeg-dir', "`"$ff`"", '--no-audio', '--no-watch', '--editor-selftest', "`"$copy`"", '--out', "`"$o`"") -PassThru -WindowStyle Normal
        if (-not $p.WaitForExit(300000)) { $p.Kill($true); "$m ${variant}: TIMEOUT" } else { "$m ${variant}: exit $($p.ExitCode)" }
        Remove-Item Env:MF_SEEK_PREROLL_MS -ErrorAction SilentlyContinue
        Remove-Item Env:MF_EDITOR_SEEKS -ErrorAction SilentlyContinue
        $full = [IO.Path]::GetFullPath($d)
        if ($full.StartsWith([IO.Path]::GetFullPath($env:TEMP)) -and (Split-Path -Leaf $full) -like 'mf-t022-seek-*') { Remove-Item -LiteralPath $full -Recurse -Force }
    }
}
