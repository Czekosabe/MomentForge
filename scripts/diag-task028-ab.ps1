#requires -Version 7.0
<#
.SYNOPSIS
  Development tool (Task 028 round 2): alternating A/B series of the same diagnostic run with two binary sets (A B, B A, A B, ...), every run a new process set, all
  results kept. Metrics are read afterwards with scripts/analyze-task028-trace.ps1. Not a gate.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinA, [Parameter(Mandatory)][string]$BinB, [Parameter(Mandatory)][string]$Out, [string]$Series = 'one-d3d-1080p60', [int]$Pairs = 2, [int]$Seconds = 90, [int]$Kbps = 8000)
$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Out) { throw "refusing to reuse $Out" }
New-Item -ItemType Directory -Force -Path $Out | Out-Null
$diag = Join-Path $PSScriptRoot 'diag-task028-capture.ps1'
foreach ($i in 1..$Pairs) {
    $order = if ($i % 2 -eq 1) { @('A', 'B') } else { @('B', 'A') }
    foreach ($x in $order) {
        $bin = if ($x -eq 'A') { $BinA } else { $BinB }
        & $diag -BinDir $bin -Out (Join-Path $Out "$x-$i") -Series $Series -Seconds $Seconds -Kbps $Kbps | Out-Null
        Write-Host "done $x-$i"
    }
}
