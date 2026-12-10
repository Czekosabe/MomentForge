#requires -Version 7.0
<#
.SYNOPSIS
  Development tool (Task 028 round 2): runs scripts/diag-task028-capture.ps1 while scripts/diag-task028-sampler-load.ps1 reproduces the load of the resource
  sampler next to it (A/B against the same series without it).
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Series, [int]$Seconds = 20, [int]$Runs = 0, [int]$Kbps = 8000)
$ErrorActionPreference = 'Stop'
$stop = Join-Path ([IO.Path]::GetTempPath()) ("mf-sampler-load-" + [guid]::NewGuid().ToString('N') + '.stop')
$load = Start-Process -FilePath pwsh -ArgumentList @('-NoProfile', '-File', (Join-Path $PSScriptRoot 'diag-task028-sampler-load.ps1'), '-Seconds', '1100', '-StopFile', $stop) -PassThru -WindowStyle Hidden
try {
    & (Join-Path $PSScriptRoot 'diag-task028-capture.ps1') -BinDir $BinDir -Out $Out -Series $Series -Seconds $Seconds -Runs $Runs -Kbps $Kbps
} finally {
    New-Item -ItemType File -Path $stop -Force | Out-Null
    [void]$load.WaitForExit(15000)
    if (-not $load.HasExited) { $load.Kill() }
    Remove-Item -LiteralPath $stop -Force -ErrorAction SilentlyContinue
}
