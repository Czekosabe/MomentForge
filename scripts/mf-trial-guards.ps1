#requires -Version 7.0
<#
.SYNOPSIS
  Task 054: guards and the external supervisor of a long Instant Replay trial (Smoke today, the 8 h trial later). Dot-source it.
.DESCRIPTION
  Everything here is read-only towards the user's system: it reads free space, the commit charge, the foreground window geometry and (only as a yes/no) whether
  a process runs from a well-known game install directory. NO name, title or path of a foreign process is returned or stored. The only processes it ever
  stops are the ones it started itself (the process tree of the supervised command, identified by process id AND creation time).
  A guard violation, a stale heartbeat, a process that outlives its hard limit or a hung read all end in the same way: the own tree is killed, the reason is
  logged, the exit code is 125. A hang inside the supervised program cannot defeat it, because the supervisor is a separate process.
#>
Set-StrictMode -Version Latest

Add-Type -ErrorAction SilentlyContinue -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class MfGuardNative {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
  [DllImport("user32.dll")] public static extern int GetSystemMetrics(int i);
}
'@

# Directories whose programs are games with high probability (a heuristic: yes/no only, nothing is stored).
$script:MfGameDirs = @('\steamapps\common\', '\epic games\', '\gog galaxy\games\', '\riot games\', '\battle.net\', '\ubisoft game launcher\games\')

function Get-MfGuardSnapshot {
  [CmdletBinding()]
  param([Parameter(Mandatory)][string]$Drive, [int]$OwnProcessId = 0)
  $os = Get-CimInstance Win32_OperatingSystem -Property TotalVirtualMemorySize, FreeVirtualMemory
  $commitPct = if ($os.TotalVirtualMemorySize -gt 0) { [math]::Round(100.0 * ($os.TotalVirtualMemorySize - $os.FreeVirtualMemory) / $os.TotalVirtualMemorySize, 1) } else { 0 }
  $free = (Get-PSDrive -Name $Drive).Free
  # a foreground window that covers its whole screen and does not belong to the shell or to the supervised tree
  $fullscreen = $false
  $h = [MfGuardNative]::GetForegroundWindow()
  if ($h -ne [IntPtr]::Zero) {
    $r = New-Object MfGuardNative+RECT
    [void][MfGuardNative]::GetWindowRect($h, [ref]$r)
    [uint32]$wpid = 0
    [void][MfGuardNative]::GetWindowThreadProcessId($h, [ref]$wpid)
    $w = [MfGuardNative]::GetSystemMetrics(0); $ht = [MfGuardNative]::GetSystemMetrics(1)
    $covers = ($r.Right - $r.Left) -ge $w -and ($r.Bottom - $r.Top) -ge $ht -and $r.Left -le 0 -and $r.Top -le 0
    if ($covers) {
      $p = Get-Process -Id $wpid -ErrorAction SilentlyContinue
      $shell = $p -and ($p.ProcessName -in @('explorer', 'SearchHost', 'ShellExperienceHost', 'StartMenuExperienceHost', 'LockApp'))
      if (-not $shell -and $wpid -ne $OwnProcessId) { $fullscreen = $true }
    }
  }
  $game = $false
  foreach ($p in Get-Process -ErrorAction SilentlyContinue) {
    $path = $null
    try { $path = $p.Path } catch { $path = $null }
    if ($path) { $l = $path.ToLowerInvariant(); foreach ($d in $script:MfGameDirs) { if ($l.Contains($d)) { $game = $true; break } } }
    if ($game) { break }
  }
  [pscustomobject]@{ FreeBytes = [int64]$free; CommitPct = [double]$commitPct; FullscreenForeign = [bool]$fullscreen; GamePresent = [bool]$game }
}

function Test-MfGuardSnapshot {
  [CmdletBinding()]
  param([Parameter(Mandatory)]$Snapshot, [int64]$MinFreeBytes = 20GB, [double]$MaxCommitPct = 80)
  $why = [System.Collections.Generic.List[string]]::new()
  if ($Snapshot.FreeBytes -lt $MinFreeBytes) { $why.Add("free disk $([int]($Snapshot.FreeBytes / 1GB)) GB is below $([int]($MinFreeBytes / 1GB)) GB") }
  if ($Snapshot.CommitPct -ge $MaxCommitPct) { $why.Add("commit charge $($Snapshot.CommitPct) % is not below $MaxCommitPct %") }
  if ($Snapshot.FullscreenForeign) { $why.Add('a full-screen window of another program is in the foreground') }
  if ($Snapshot.GamePresent) { $why.Add('a program from a game install directory is running') }
  , $why.ToArray()
}

function Stop-MfOwnTree {
  # kills the root and every descendant that was started AFTER the root (pid reuse safe: the creation time of the root is checked first)
  [CmdletBinding()]
  param([Parameter(Mandatory)][int]$RootId, [Parameter(Mandatory)][datetime]$RootStart)
  $root = Get-Process -Id $RootId -ErrorAction SilentlyContinue
  if (-not $root -or [math]::Abs(($root.StartTime - $RootStart).TotalSeconds) -gt 2) { return }
  $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, CreationDate
  $kill = [System.Collections.Generic.List[int]]::new(); $kill.Add($RootId)
  $grew = $true
  while ($grew) {
    $grew = $false
    foreach ($p in $all) {
      if ($kill.Contains([int]$p.ParentProcessId) -and -not $kill.Contains([int]$p.ProcessId) -and $p.CreationDate -ge $RootStart.AddSeconds(-2)) { $kill.Add([int]$p.ProcessId); $grew = $true }
    }
  }
  foreach ($id in ($kill | Sort-Object -Descending)) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
}

function Invoke-MfSupervised {
  <#
  .SYNOPSIS Runs a command under supervision. Returns an object { ExitCode; Reason }. Reason is empty when the command ended by itself.
  .PARAMETER HeartbeatPath A file the command touches regularly (the trial writes soak.csv every 10 s). A file that is not touched for HeartbeatStaleSeconds ends the run.
  .PARAMETER SnapshotProvider Replaceable for tests (a script block returning the same shape as Get-MfGuardSnapshot).
  #>
  [CmdletBinding()]
  param(
    [Parameter(Mandatory)][string]$FilePath,
    [string[]]$ArgumentList = @(),
    [Parameter(Mandatory)][int]$HardLimitSeconds,
    [string]$HeartbeatPath = '',
    [int]$HeartbeatGraceSeconds = 120,
    [int]$HeartbeatStaleSeconds = 180,
    [int]$CheckEverySeconds = 5,
    [int]$GuardEverySeconds = 60,
    [Parameter(Mandatory)][string]$Drive,
    [int64]$MinFreeBytes = 20GB,
    [double]$MaxCommitPct = 80,
    [scriptblock]$SnapshotProvider = $null,
    [string]$LogPath = ''
  )
  $log = { param($m) $line = "$(Get-Date -Format s) SUPERVISOR $m"; if ($LogPath) { Add-Content -LiteralPath $LogPath -Value $line } ; Write-Host $line }
  if (-not $SnapshotProvider) { $SnapshotProvider = { param($own) Get-MfGuardSnapshot -Drive $Drive -OwnProcessId $own } }
  # refuse to start when a guard is already violated
  $pre = Test-MfGuardSnapshot -Snapshot (& $SnapshotProvider 0) -MinFreeBytes $MinFreeBytes -MaxCommitPct $MaxCommitPct
  if ($pre.Count -gt 0) { & $log "REFUSED before the start: $($pre -join '; ')"; return [pscustomobject]@{ ExitCode = 125; Reason = "refused: $($pre -join '; ')" } }
  $proc = Start-Process -FilePath $FilePath -ArgumentList $ArgumentList -PassThru -WindowStyle Hidden
  $rootStart = $proc.StartTime
  $began = Get-Date; $nextGuard = $began.AddSeconds($GuardEverySeconds); $reason = ''
  & $log "started pid $($proc.Id), hard limit $HardLimitSeconds s"
  while (-not $proc.HasExited) {
    Start-Sleep -Seconds $CheckEverySeconds
    $now = Get-Date; $el = ($now - $began).TotalSeconds
    if ($proc.HasExited) { break }
    if ($el -gt $HardLimitSeconds) { $reason = "hard time limit of $HardLimitSeconds s exceeded"; break }
    if ($HeartbeatPath -and $el -gt $HeartbeatGraceSeconds) {
      # the heartbeat may be a wildcard (the trial writes soak.csv into a folder created by the test itself): the newest match counts
      $hb = @(Get-ChildItem -Path $HeartbeatPath -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1)
      $age = if ($hb.Count -gt 0) { ($now - $hb[0].LastWriteTime).TotalSeconds } else { [double]::PositiveInfinity }
      if ($age -gt $HeartbeatStaleSeconds) { $reason = "no heartbeat for $([int][math]::Min($age, 99999)) s (a hung read or a stuck process)"; break }
    }
    if ($now -ge $nextGuard) {
      $nextGuard = $now.AddSeconds($GuardEverySeconds)
      $v = Test-MfGuardSnapshot -Snapshot (& $SnapshotProvider $proc.Id) -MinFreeBytes $MinFreeBytes -MaxCommitPct $MaxCommitPct
      if ($v.Count -gt 0) { $reason = "guard: $($v -join '; ')"; break }
    }
  }
  if ($reason) {
    & $log "STOP: $reason - ending the own process tree"
    Stop-MfOwnTree -RootId $proc.Id -RootStart $rootStart
    [void]$proc.WaitForExit(15000)
    return [pscustomobject]@{ ExitCode = 125; Reason = $reason }
  }
  [void]$proc.WaitForExit()
  & $log "ended by itself with exit code $($proc.ExitCode)"
  [pscustomobject]@{ ExitCode = $proc.ExitCode; Reason = '' }
}
