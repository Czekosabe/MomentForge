#requires -Version 7.0
<#
.SYNOPSIS
  Runs ONE command with a hard deadline inside a Job object (Task 038, L-278; library: scripts/mf-supervise-lib.ps1) and writes an evidence log.
.DESCRIPTION
  The command's output goes to <LogPath>.out / <LogPath>.err while it runs (survives a kill); <LogPath> is the merged log with the supervisor lines.
  Exit code: the command's own exit code when it ended in time; 124 deadline (job terminated); 125 processes survived; 126 no job. 124/125/126 are never a pass.
  -ExtraEnv is a hashtable: it works when this script is called with `&` (in-process), NOT through `pwsh -File` (a string arrives there). An existing log is renamed
  to <log>.prev-<ticks>, never overwritten.
#>
param(
    [Parameter(Mandatory)][string]$FilePath,
    [string]$ArgumentList = '',
    [Parameter(Mandatory)][int]$DeadlineSec,
    [Parameter(Mandatory)][string]$LogPath,
    [string]$WorkingDirectory = (Get-Location).Path,
    [hashtable]$ExtraEnv = @{}
)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'mf-supervise-lib.ps1')
$logDir = Split-Path -Parent $LogPath
if ($logDir -and -not (Test-Path -LiteralPath $logDir)) { New-Item -ItemType Directory -Force -Path $logDir | Out-Null }
function Add-MfSupLine([string]$Text) { Add-Content -LiteralPath $LogPath -Value $Text -Encoding utf8 }
if (Test-Path -LiteralPath $LogPath) { Move-Item -LiteralPath $LogPath -Destination "$LogPath.prev-$([DateTime]::UtcNow.Ticks)" }
Set-Content -LiteralPath $LogPath -Value '' -Encoding utf8
$outFile = "$LogPath.out"; $errFile = "$LogPath.err"
$h = Start-MfSupervised -FilePath $FilePath -ArgumentList $ArgumentList -WorkingDirectory $WorkingDirectory -OutFile $outFile -ErrFile $errFile -Env $ExtraEnv
if ($h.Class -eq 'NO-JOB') { Add-MfSupLine "[supervisor] $($h.Detail)"; Write-Output 'class=NO-JOB exit=126'; exit 126 }
Add-MfSupLine "[supervisor] started pid $($h.Pid) at $($h.Started.ToString('s')) created suspended, assigned to a job object, then resumed; deadline ${DeadlineSec}s, file '$([IO.Path]::GetFileName($FilePath))'"
$r = Wait-MfSupervised -Handle $h -DeadlineSec $DeadlineSec
if ($r.Detail) { Add-MfSupLine "[supervisor] $($r.Detail)" }
if ($r.Survivors) { Add-MfSupLine "[supervisor] processes of the job still running when the command ended / was stopped: $($r.Survivors)" }
$merged = @()
if (Test-Path -LiteralPath $outFile) { $merged += @(Get-Content -LiteralPath $outFile | ForEach-Object { "[out] $_" }) }
if (Test-Path -LiteralPath $errFile) { $merged += @(Get-Content -LiteralPath $errFile | ForEach-Object { "[err] $_" }) }
if ($merged.Count) { Add-Content -LiteralPath $LogPath -Value $merged -Encoding utf8 }   # one write, not one per line
Add-MfSupLine "[supervisor] class=$($r.Class) exit=$($r.Code) seconds=$($r.Seconds) active-after=$($r.Active)"
Write-Output "class=$($r.Class) exit=$($r.Code) seconds=$($r.Seconds) active-after=$($r.Active)"
# NOTE for callers: exit 124 / 125 / 126 can also be the command's OWN exit code; the class= line above says which it was (TIMEOUT-*, *-SURVIVED, NO-JOB are supervisor results).
exit $r.Code
