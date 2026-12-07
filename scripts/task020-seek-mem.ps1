#requires -Version 7.0
<#
.SYNOPSIS
  Task 020, S6 (criterion F4): private-memory growth over a seek series on the frozen final build, product defaults. Keeps the bench's own JSON (the first final series
  discarded it with the temporary folder, and its summary fields came out empty). Private copies of R03/R04 in a temporary folder, removed afterwards (path checked).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Corpus, [Parameter(Mandatory)][string]$Out, [int]$Reps = 2)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Out) { throw "exists, never overwritten: $Out" }
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$targets = @{ R04 = '1.0,5.0,8.8,12.5,16.0,14.0,9.0,3.0,0.4,16.9'; R03 = '5,100,47.3,170,12.1,90,3.3,150,60,120.5' }
Remove-Item Env:MF_SEEK_PREROLL_MS -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Out | Out-Null
foreach ($m in 'R04', 'R03') {
    foreach ($kind in 'exact', 'burst') {
        $d = Join-Path ([IO.Path]::GetFullPath($env:TEMP)) ('mf-t020-mem-' + [guid]::NewGuid().ToString('N').Substring(0, 8)); $rec = Join-Path $d 'rec'
        New-Item -ItemType Directory -Force -Path $rec | Out-Null
        Copy-Item -LiteralPath (Join-Path $Corpus "$m.mp4") -Destination (Join-Path $rec "$m.mp4")
        $o = Join-Path $Out "$m-$kind.json"
        $p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$(Join-Path $d 'data')`"", '--add-folder', "`"$rec`"", '--ffmpeg-dir', "`"$ff`"", '--no-audio', '--no-watch', '--bench', 'seekseries',
            '--seek-kind', $kind, '--seek-targets', $targets[$m], '--seek-reps', "$Reps", '--out', "`"$o`"") -PassThru -WindowStyle Normal
        if (-not $p.WaitForExit(300000)) { $p.Kill($true); "$m ${kind}: TIMEOUT" } else { "$m ${kind}: exit $($p.ExitCode)" }
        $full = [IO.Path]::GetFullPath($d)
        if ($full.StartsWith([IO.Path]::GetFullPath($env:TEMP)) -and (Split-Path -Leaf $full) -like 'mf-t020-mem-*') { Remove-Item -LiteralPath $full -Recurse -Force }
    }
}
