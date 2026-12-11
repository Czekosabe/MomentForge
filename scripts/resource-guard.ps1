#requires -Version 7.0
<#
.SYNOPSIS
  RES-01 (Task 015): local resource guard for EXPENSIVE operations (builds, full gates, measurements).
.DESCRIPTION
  Criteria are REGISTERED HERE, before any run, and written to the log on every call (docs/QUALITY_GATES.md section 13):
    Heavy class   start only if  available physical memory >= 8192 MB  AND  commit charge <= 75 % of the commit limit
                  AND free space on the target drive >= 25 GiB (+ -ExtraDiskGiB).
    Light class   start only if  available physical memory >= 3072 MB  AND  commit charge <= 85 %  AND free disk >= 25 GiB.
    Abort rule    while a guarded child runs (poll every 2 s): if available memory < 2560 MB (Heavy) / 1536 MB (Light)
                  OR commit charge > 92 % in 2 consecutive polls, the guard stops ITS OWN child process tree and exits 3.
  Safety properties (each one has a test in scripts/test-resource-guard.ps1):
    * Only the child process the guard itself started is ever stopped, identified by (PID + creation time) - never by name.
      Descendants of that child (its job tree) are stopped with it. Other user applications (games, browsers, ...) are never touched.
    * One heavy operation at a time: a lock file names the holder (PID + creation time); a live holder = exit 4 (no queueing, no waiting).
    * No automatic retry: an abort for resource pressure writes a stop marker for that -Name; the next run of the same -Name
      is refused (exit 5) until a person/agent consciously passes -AcknowledgeStop after re-checking resources.
    * Parallelism of compilation is limited for the CHILD ONLY via CARGO_BUILD_JOBS (default 4). No global Cargo/Windows/pagefile change.
    * The guard reads only machine-wide counters (free memory, commit, disk). It does not enumerate or log other applications.
  Exit codes: 0 = precheck passed (Check) / child exited 0 (Run); child's own non-zero exit code is passed through (1, 2, ...);
              12 = BLOCKED by precheck (resources insufficient: nothing was started); 13 = child stopped by the guard (memory pressure);
              14 = another heavy operation is active; 15 = previous resource stop for this name not acknowledged;
              16 = child stopped by the guard because -TimeoutSec expired (time budget; no resource-stop marker).
  (Codes are offset by 10 so they never collide with the quality gate's 0/1/2.)
.EXAMPLE
  pwsh -File scripts/resource-guard.ps1 -Action Check -Class Heavy
  pwsh -File scripts/resource-guard.ps1 -Action Run -Name quality-full -Class Heavy -FilePath pwsh -ArgumentList 'scripts/quality.ps1 -Mode full -Strict'   # the first token must not start with a dash
#>
[CmdletBinding()]
param(
    [ValidateSet('Check', 'Run')][string]$Action = 'Check',
    [ValidateSet('Heavy', 'Light')][string]$Class = 'Heavy',
    [string]$Name = 'unnamed',
    [string]$FilePath = '',
    [string[]]$ArgumentList = @(),
    [string]$WorkingDirectory = '',
    [string]$LogPath = '',
    [int]$ExtraDiskGiB = 0,
    [int]$CargoJobs = 4,
    [int]$PollMs = 2000,
    # Task 016 (BUDGET-R01): hard wall-clock limit for the child (0 = none); on expiry the guard stops ITS OWN child tree and exits 16
    [int]$TimeoutSec = 0,
    # test hooks (defaults = registered criteria); lowering them must be visible in the log line
    [int]$MinAvailMB = -1,
    [int]$MaxCommitPct = -1,
    [int]$AbortAvailMB = -1,
    [int]$AbortCommitPct = 92,
    [switch]$AcknowledgeStop,
    [string]$StateDir = ''
)
$ErrorActionPreference = 'Stop'
# pwsh -File delivers an array argument as ONE comma-joined string: split explicitly (arguments must not contain commas/semicolons).
$ArgumentList = @($ArgumentList | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$root = Split-Path -Parent $PSScriptRoot
if (-not $StateDir) { $StateDir = Join-Path $root 'perf-results/task015/guard' }
New-Item -ItemType Directory -Force -Path $StateDir | Out-Null
$logFile = Join-Path $StateDir 'resource-guard.jsonl'

if ($Class -eq 'Heavy') { $defStart = 8192; $defPct = 75; $defAbort = 2560 } else { $defStart = 3072; $defPct = 85; $defAbort = 1536 }
if ($MinAvailMB -lt 0) { $MinAvailMB = $defStart }
if ($MaxCommitPct -lt 0) { $MaxCommitPct = $defPct }
if ($AbortAvailMB -lt 0) { $AbortAvailMB = $defAbort }

function Get-MfResourceSnapshot {
    param([string]$DriveRoot)
    $os = Get-CimInstance -ClassName Win32_OperatingSystem
    $limitKB = [double]$os.TotalVirtualMemorySize
    $freeVirtKB = [double]$os.FreeVirtualMemory
    $drive = [System.IO.DriveInfo]::new($DriveRoot)
    [pscustomobject]@{
        AvailMB    = [math]::Round($os.FreePhysicalMemory / 1024)
        TotalMB    = [math]::Round($os.TotalVisibleMemorySize / 1024)
        CommitPct  = [math]::Round(100.0 * ($limitKB - $freeVirtKB) / $limitKB, 1)
        CommitGiB  = [math]::Round(($limitKB - $freeVirtKB) / 1MB, 1)
        LimitGiB   = [math]::Round($limitKB / 1MB, 1)
        FreeDiskGiB = [math]::Round($drive.AvailableFreeSpace / 1GB, 1)
    }
}
function Write-MfGuardLog {
    param([string]$Event, $Snapshot, [hashtable]$Extra = @{})
    $o = [ordered]@{ t = (Get-Date).ToString('s'); event = $Event; name = $Name; class = $Class
        availMB = $Snapshot.AvailMB; commitPct = $Snapshot.CommitPct; freeDiskGiB = $Snapshot.FreeDiskGiB
        crit = "start>=${MinAvailMB}MB,commit<=${MaxCommitPct}%,abort<${AbortAvailMB}MB|>${AbortCommitPct}%" }
    foreach ($k in $Extra.Keys) { $o[$k] = $Extra[$k] }
    Add-Content -LiteralPath $logFile -Value ($o | ConvertTo-Json -Compress)
}
function Get-MfProcessIdentity {
    param([int]$ProcessId)
    try { $p = Get-Process -Id $ProcessId -ErrorAction Stop; [pscustomobject]@{ Pid = $p.Id; Start = [long]$p.StartTime.ToUniversalTime().Ticks } } catch { $null }
}
function Test-MfIdentityAlive {
    param($Identity)
    if (-not $Identity) { return $false }
    $cur = Get-MfProcessIdentity -ProcessId ([int]$Identity.Pid)
    return ($null -ne $cur) -and ([long]$cur.Start -eq [long]$Identity.Start)   # integer ticks: ConvertFrom-Json would turn an ISO string into a DateTime
}
function Stop-MfOwnedTree {
    # stops ONLY the process identified by (pid + creation time) that this guard started, together with its descendants
    param($Identity)
    if (-not (Test-MfIdentityAlive -Identity $Identity)) { return $false }
    & taskkill.exe /PID ([string]$Identity.Pid) /T /F *> $null
    return $true
}

$driveRoot = [System.IO.Path]::GetPathRoot($root)
$snap = Get-MfResourceSnapshot -DriveRoot $driveRoot
$needDisk = 25 + $ExtraDiskGiB
$why = @()
if ($snap.AvailMB -lt $MinAvailMB) { $why += "available memory $($snap.AvailMB) MB < $MinAvailMB MB" }
if ($snap.CommitPct -gt $MaxCommitPct) { $why += "commit charge $($snap.CommitPct) % > $MaxCommitPct %" }
if ($snap.FreeDiskGiB -lt $needDisk) { $why += "free disk $($snap.FreeDiskGiB) GiB < $needDisk GiB" }

if ($why.Count -gt 0) {
    Write-MfGuardLog -Event 'precheck-blocked' -Snapshot $snap -Extra @{ why = ($why -join '; ') }
    Write-Output "RES-01 BLOCKED ($Class '$Name'): $($why -join '; '). Nothing was started. Not retried automatically."
    exit 12
}
Write-MfGuardLog -Event 'precheck-pass' -Snapshot $snap
Write-Output "RES-01 PASS ($Class '$Name'): available $($snap.AvailMB) MB, commit $($snap.CommitPct) % ($($snap.CommitGiB)/$($snap.LimitGiB) GiB), free disk $($snap.FreeDiskGiB) GiB."
if ($Action -eq 'Check') { exit 0 }

# ---- Run ----
if (-not $FilePath) { throw 'Run needs -FilePath' }
$safeName = ($Name -replace '[^A-Za-z0-9_.-]', '_')
$stopMarker = Join-Path $StateDir "stop-$safeName.json"
if ((Test-Path -LiteralPath $stopMarker) -and -not $AcknowledgeStop) {
    Write-MfGuardLog -Event 'refused-unacknowledged-stop' -Snapshot $snap
    Write-Output "RES-01 REFUSED: '$Name' was previously stopped for resource pressure ($stopMarker). Re-check resources and pass -AcknowledgeStop deliberately; no automatic retry."
    exit 15
}
$lockFile = Join-Path $StateDir 'heavy.lock.json'
if ($Class -eq 'Heavy' -and (Test-Path -LiteralPath $lockFile)) {
    $holder = $null
    try { $holder = Get-Content -LiteralPath $lockFile -Raw | ConvertFrom-Json } catch { $holder = $null }
    if ($holder -and (Test-MfIdentityAlive -Identity $holder)) {
        Write-MfGuardLog -Event 'refused-lock-held' -Snapshot $snap -Extra @{ holderPid = $holder.Pid; holderName = $holder.Name }
        Write-Output "RES-01 REFUSED: another heavy operation ('$($holder.Name)', pid $($holder.Pid)) is active. Heavy operations run sequentially."
        exit 14
    }
}
$self = Get-MfProcessIdentity -ProcessId $PID
if ($Class -eq 'Heavy') { Set-Content -LiteralPath $lockFile -Value (@{ Pid = $self.Pid; Start = $self.Start; Name = $Name } | ConvertTo-Json -Compress) }

$exit = 0
$child = $null
try {
    if (-not $LogPath) { $LogPath = Join-Path $StateDir "run-$safeName.log" }
    $errPath = "$LogPath.err"
    # a guarded command is non-interactive: its standard input is an EMPTY file (end of input at once), so a command that reads stdin cannot wait for it (L-112)
    $stdinPath = "$LogPath.stdin"
    New-Item -ItemType File -Force -Path $stdinPath | Out-Null
    $psi = @{ FilePath = $FilePath; ArgumentList = $ArgumentList; PassThru = $true; NoNewWindow = $true
        RedirectStandardOutput = $LogPath; RedirectStandardError = $errPath; RedirectStandardInput = $stdinPath }
    if ($WorkingDirectory) { $psi['WorkingDirectory'] = $WorkingDirectory }
    # the child-only limit on compile parallelism (process-scoped environment; the guard's own caller environment is restored below)
    $oldJobs = $env:CARGO_BUILD_JOBS
    $oldGuarded = $env:MF_RESOURCE_GUARDED
    $oldTimeout = $env:MF_GUARD_TIMEOUT_S
    if (-not $env:CARGO_BUILD_JOBS) { $env:CARGO_BUILD_JOBS = [string]$CargoJobs }
    $env:MF_RESOURCE_GUARDED = '1'   # tells quality.ps1 / test-gates.ps1 that this guard already ran the precheck
    $env:MF_GUARD_TIMEOUT_S = [string]$TimeoutSec   # L-241 (Task 031): the child may report its time reserve (informational; 0 = no limit)
    try { $child = Start-Process @psi } finally { $env:CARGO_BUILD_JOBS = $oldJobs; $env:MF_RESOURCE_GUARDED = $oldGuarded; $env:MF_GUARD_TIMEOUT_S = $oldTimeout }
    $ident = Get-MfProcessIdentity -ProcessId $child.Id
    Write-MfGuardLog -Event 'child-started' -Snapshot $snap -Extra @{ childPid = $child.Id; cargoJobs = $CargoJobs }
    $strikes = 0
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (-not $child.HasExited) {
        Start-Sleep -Milliseconds $PollMs
        if ($TimeoutSec -gt 0 -and $clock.Elapsed.TotalSeconds -gt $TimeoutSec -and -not $child.HasExited) {
            $stopped = Stop-MfOwnedTree -Identity $ident
            Write-MfGuardLog -Event 'child-stopped-timeout' -Snapshot (Get-MfResourceSnapshot -DriveRoot $driveRoot) -Extra @{ childPid = $child.Id; stopped = $stopped; timeoutSec = $TimeoutSec }
            Write-Output "RES-01 STOPPED '$Name': time limit $TimeoutSec s reached. Own child tree stopped."
            $exit = 16
            break
        }
        $s = Get-MfResourceSnapshot -DriveRoot $driveRoot
        if ($s.AvailMB -lt $AbortAvailMB -or $s.CommitPct -gt $AbortCommitPct) { $strikes++ } else { $strikes = 0 }
        if ($strikes -ge 2 -and -not $child.HasExited) {
            $stopped = Stop-MfOwnedTree -Identity $ident
            Write-MfGuardLog -Event 'child-stopped-pressure' -Snapshot $s -Extra @{ childPid = $child.Id; stopped = $stopped }
            Set-Content -LiteralPath $stopMarker -Value (@{ t = (Get-Date).ToString('s'); availMB = $s.AvailMB; commitPct = $s.CommitPct } | ConvertTo-Json -Compress)
            Write-Output "RES-01 STOPPED '$Name': memory pressure (available $($s.AvailMB) MB, commit $($s.CommitPct) %). Own child tree stopped; no automatic retry."
            $exit = 13
            break
        }
    }
    if ($exit -eq 0) {
        $child.WaitForExit()
        $exit = $child.ExitCode
        Write-MfGuardLog -Event 'child-exited' -Snapshot (Get-MfResourceSnapshot -DriveRoot $driveRoot) -Extra @{ exit = $exit }
    }
} finally {
    if ($child -and -not $child.HasExited) { $null = Stop-MfOwnedTree -Identity (Get-MfProcessIdentity -ProcessId $child.Id) }   # e.g. Ctrl+C of the guard: never leave our child behind
    if ($Class -eq 'Heavy' -and (Test-Path -LiteralPath $lockFile)) {
        $h = $null; try { $h = Get-Content -LiteralPath $lockFile -Raw | ConvertFrom-Json } catch { $h = $null }
        if ($h -and [int]$h.Pid -eq [int]$self.Pid -and [long]$h.Start -eq [long]$self.Start) { Remove-Item -LiteralPath $lockFile -Force }   # only our own lock file
    }
}
exit $exit
