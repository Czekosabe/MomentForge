#requires -Version 7.0
<#
.SYNOPSIS
  Guarded real-window automation for MomentForge scenarios (Task 024 remediation, section 6). Dot-source this file (after nothing else: it loads ui-automation-lib.ps1).
.DESCRIPTION
  Rules enforced here (a scenario that needs more must not be written with this library):
    * every input (mouse click, drag) is preceded by a check that the FOREGROUND window belongs to the MomentForge process the scenario started (pid), that the target
      point lies inside that process's top-level window AND that the window found at that point (WindowFromPoint, root window) belongs to that pid; on any mismatch the
      library throws MfUiGuardAbort and sends nothing - the scenario stops, no retry, no input to another application;
    * the window is activated ONCE at the start (Initialize-MfUiGuard); the library never fights for the foreground afterwards: losing it is an abort, not a retry;
    * every mouse event is preceded by a query (at the moment of the event) of the foreground window and of the window under the real cursor; a pressed button is
      released when the check fails (MfWin.GuardedClick / GuardedDrag); the raw MfInput class of ui-automation-lib.ps1 must NOT be used by scenarios;
    * screenshots capture only the rectangle of the own window and only after an ownership check on a grid of points over it (an occluding window of another
      application = abort); a tiny overlay between the grid points is not excluded (the picture is decoded in memory only, never stored or sent);
    * UI Automation Invoke/Toggle/Value patterns (no mouse) are used wherever the control offers them; they need no foreground;
    * processes: only the one this library started is ever closed (Id + start time checked), by CloseMainWindow, then Kill of that one process after a timeout;
    * audio: the level meter of the Windows audio SESSION of this process only (IAudioMeterInformation of the session whose process id is ours): no capture of any
      sound, no microphone, no other application's session is read.
  Every guard decision is appended to $script:MfUiGuardLog (returned by Get-MfUiGuardLog) so the verdict can state what was checked.
#>
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
if (-not ('MfWin' -as [type])) {
    Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class MfWin {
    [StructLayout(LayoutKind.Sequential)] public struct POINT { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int Left, Top, Right, Bottom; }
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(POINT p);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr h, uint flags);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int hgt, bool repaint);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool GetCursorPos(out POINT p);
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
    public static uint PidOf(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
    // true when BOTH the foreground window and the window under the REAL cursor belong to pid (queried at the moment of the call, not from an earlier check)
    public static bool OwnAtCursor(uint pid) { POINT p; if (!GetCursorPos(out p)) return false; return PidOf(GetForegroundWindow()) == pid && RootPidAt(p.X, p.Y) == pid; }
    // Every mouse event is preceded by OwnAtCursor; when it fails nothing more is sent and a pressed button is released (stuck buttons are never left behind). The remaining
    // gap is the few microseconds between the query and the event (an operating-system limit, not removable from user mode) - the scenario must run while the owner is idle.
    public static bool GuardedClick(uint pid, int x, int y) {
        SetCursorPos(x, y);
        if (!OwnAtCursor(pid)) return false;
        mouse_event(2, 0, 0, 0, UIntPtr.Zero);
        bool ok = OwnAtCursor(pid);
        mouse_event(4, 0, 0, 0, UIntPtr.Zero);
        return ok;
    }
    public static bool GuardedDrag(uint pid, int x1, int y1, int x2, int y2, int steps) {
        SetCursorPos(x1, y1); System.Threading.Thread.Sleep(120);
        if (!OwnAtCursor(pid)) return false;
        mouse_event(2, 0, 0, 0, UIntPtr.Zero);
        bool ok = true;
        for (int i = 1; i <= steps && ok; i++) {
            SetCursorPos(x1 + (x2 - x1) * i / steps, y1 + (y2 - y1) * i / steps); System.Threading.Thread.Sleep(30);
            ok = OwnAtCursor(pid);
        }
        if (ok) { System.Threading.Thread.Sleep(120); ok = OwnAtCursor(pid); }
        mouse_event(4, 0, 0, 0, UIntPtr.Zero);
        return ok;
    }
    public static uint RootPidAt(int x, int y) { var pt = new POINT { X = x, Y = y }; var h = WindowFromPoint(pt); if (h == IntPtr.Zero) return 0; var root = GetAncestor(h, 2); return PidOf(root == IntPtr.Zero ? h : root); }
}
'@
}
if (-not ('MfAudioMeter' -as [type])) {
    Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfAudioMeter {
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] class MMDeviceEnumeratorCom { }
    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator { int EnumAudioEndpoints(int flow, int mask, out IntPtr devices); int GetDefaultAudioEndpoint(int flow, int role, out IMMDevice dev); }
    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice { int Activate(ref Guid iid, int ctx, IntPtr p, [MarshalAs(UnmanagedType.IUnknown)] out object o); }
    [ComImport, Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionManager2 { int GetAudioSessionControl(IntPtr g, int f, out IntPtr c); int GetSimpleAudioVolume(IntPtr g, int f, out IntPtr v); int GetSessionEnumerator(out IAudioSessionEnumerator e); }
    [ComImport, Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionEnumerator { int GetCount(out int n); int GetSession(int i, out IAudioSessionControl2 s); }
    [ComImport, Guid("bfb7ff88-7239-4fc9-8fa2-07c950be9c6d"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioSessionControl2 {
        int GetState(out int s); int GetDisplayName([MarshalAs(UnmanagedType.LPWStr)] out string n); int SetDisplayName([MarshalAs(UnmanagedType.LPWStr)] string n, ref Guid c);
        int GetIconPath([MarshalAs(UnmanagedType.LPWStr)] out string p); int SetIconPath([MarshalAs(UnmanagedType.LPWStr)] string p, ref Guid c);
        int GetGroupingParam(out Guid g); int SetGroupingParam(ref Guid g, ref Guid c); int RegisterAudioSessionNotification(IntPtr n); int UnregisterAudioSessionNotification(IntPtr n);
        int GetSessionIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string id); int GetSessionInstanceIdentifier([MarshalAs(UnmanagedType.LPWStr)] out string id);
        int GetProcessId(out uint pid); int IsSystemSoundsSession(); int SetDuckingPreference(bool b);
    }
    [ComImport, Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioMeterInformation { int GetPeakValue(out float peak); }
    // largest peak (0..1) over the sessions of process `pid` on the default render device; -1 when the process has no audio session
    public static float PeakOf(uint pid) {
        var en = (IMMDeviceEnumerator)new MMDeviceEnumeratorCom();
        IMMDevice dev; if (en.GetDefaultAudioEndpoint(0, 0, out dev) != 0) return -2;
        Guid iid = new Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F"); object o; dev.Activate(ref iid, 23, IntPtr.Zero, out o);
        var mgr = (IAudioSessionManager2)o; IAudioSessionEnumerator se; mgr.GetSessionEnumerator(out se);
        int n; se.GetCount(out n); float best = -1;
        for (int i = 0; i < n; i++) {
            IAudioSessionControl2 c; se.GetSession(i, out c); uint p; c.GetProcessId(out p);
            if (p != pid) continue;
            float v; ((IAudioMeterInformation)c).GetPeakValue(out v); if (v > best) best = v;
        }
        return best;
    }
}
'@
}
[void][MfWin]::SetProcessDPIAware()
$script:MfUiGuardLog = New-Object System.Collections.Generic.List[string]
$script:MfUiProc = $null

class MfUiGuardAbort : System.Exception { MfUiGuardAbort([string]$m) : base($m) { } }

function Get-MfUiGuardLog { @($script:MfUiGuardLog) }
function Write-MfUiGuard([string]$Text) { $script:MfUiGuardLog.Add(("{0:HH:mm:ss.fff} {1}" -f (Get-Date), $Text)) }

function Start-MfUiProcess {
    # starts the program, remembers (Id, start time); the ONLY process this library will ever close
    param([Parameter(Mandatory)][string]$Exe, [string[]]$ArgumentList = @(), [int]$WaitSec = 8)
    $p = Start-Process -FilePath $Exe -ArgumentList $ArgumentList -PassThru
    $script:MfUiProc = [pscustomobject]@{ Process = $p; Id = $p.Id; Start = $p.StartTime }
    Start-Sleep -Seconds $WaitSec
    $p.Refresh()
    if ($p.HasExited) { throw [MfUiGuardAbort]::new("the program exited during start (code $($p.ExitCode))") }
    Write-MfUiGuard "started pid $($p.Id)"
    $p
}
function Get-MfUiOwnHwnd { $p = $script:MfUiProc.Process; $p.Refresh(); $p.MainWindowHandle }
function Assert-MfUiOwn([switch]$Foreground, [switch]$SkipCorners) {
    $own = $script:MfUiProc; if (-not $own) { throw [MfUiGuardAbort]::new('no program started by this library') }
    $p = $own.Process; $p.Refresh()
    if ($p.HasExited) { throw [MfUiGuardAbort]::new('the program has exited') }
    $h = $p.MainWindowHandle
    if ($h -eq [IntPtr]::Zero) { throw [MfUiGuardAbort]::new('the program has no main window') }
    if ([MfWin]::IsIconic($h)) { throw [MfUiGuardAbort]::new('the window is minimised') }
    if ($Foreground) {
        $fg = [MfWin]::GetForegroundWindow(); $fgPid = [MfWin]::PidOf($fg)
        if ($fgPid -ne $own.Id) { throw [MfUiGuardAbort]::new("the foreground window belongs to another application (pid $fgPid), not to the program (pid $($own.Id)): nothing is sent") }
    }
    if (-not $SkipCorners) {
        $r = New-Object MfWin+RECT; [void][MfWin]::GetWindowRect($h, [ref]$r)
        foreach ($pt in @(@(($r.Left + 8), ($r.Top + 8)), @(($r.Right - 8), ($r.Top + 8)), @(($r.Left + 8), ($r.Bottom - 8)), @(($r.Right - 8), ($r.Bottom - 8)), @((($r.Left + $r.Right) / 2), (($r.Top + $r.Bottom) / 2)))) {
            $owner = [MfWin]::RootPidAt([int]$pt[0], [int]$pt[1])
            if ($owner -ne $own.Id) { throw [MfUiGuardAbort]::new("the window at ($([int]$pt[0]),$([int]$pt[1])) belongs to pid $owner, not to the program (occluded): nothing is captured or sent") }
        }
    }
}
function Initialize-MfUiGuard {
    # the ONE activation of the own window at the start; afterwards only verification
    $h = Get-MfUiOwnHwnd
    [void][MfWin]::ShowWindow($h, 9)
    # the OWN window is moved fully into the work area of the primary screen (never under the task bar): a corner covered by the shell would make the ownership check abort
    $wa = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $rc = New-Object MfWin+RECT; [void][MfWin]::GetWindowRect($h, [ref]$rc)
    $w = [Math]::Min($rc.Right - $rc.Left, $wa.Width - 80); $hh = [Math]::Min($rc.Bottom - $rc.Top, $wa.Height - 80)
    [void][MfWin]::MoveWindow($h, $wa.Left + 40, $wa.Top + 30, $w, $hh, $true)
    Start-Sleep -Milliseconds 400
    [void][MfWin]::SetForegroundWindow($h)
    Start-Sleep -Milliseconds 500
    Assert-MfUiOwn -Foreground
    Write-MfUiGuard 'own window activated once; foreground and all corners verified'
}
function Test-MfUiPointOwn([int]$X, [int]$Y) {
    $h = Get-MfUiOwnHwnd; $r = New-Object MfWin+RECT; [void][MfWin]::GetWindowRect($h, [ref]$r)
    ($X -ge $r.Left -and $X -le $r.Right -and $Y -ge $r.Top -and $Y -le $r.Bottom -and [MfWin]::RootPidAt($X, $Y) -eq $script:MfUiProc.Id)
}
function Send-MfGuardedClick([int]$X, [int]$Y) {
    Assert-MfUiOwn -Foreground -SkipCorners
    if (-not (Test-MfUiPointOwn $X $Y)) { throw [MfUiGuardAbort]::new("the click point ($X,$Y) is not on the program's window: nothing is sent") }
    if (-not [MfWin]::GuardedClick([uint32]$script:MfUiProc.Id, $X, $Y)) { throw [MfUiGuardAbort]::new("the foreground window or the window under the cursor changed while clicking ($X,$Y): the input was stopped and the button released") }
    Write-MfUiGuard "click ($X,$Y) sent to own window (ownership re-checked at the cursor before each mouse event)"
}
function Send-MfGuardedDrag([int]$X1, [int]$Y1, [int]$X2, [int]$Y2, [int]$Steps = 8) {
    Assert-MfUiOwn -Foreground -SkipCorners
    foreach ($pt in @(@($X1, $Y1), @($X2, $Y2))) { if (-not (Test-MfUiPointOwn $pt[0] $pt[1])) { throw [MfUiGuardAbort]::new("the drag point ($($pt[0]),$($pt[1])) is not on the program's window: nothing is sent") } }
    if (-not [MfWin]::GuardedDrag([uint32]$script:MfUiProc.Id, $X1, $Y1, $X2, $Y2, $Steps)) { throw [MfUiGuardAbort]::new("the foreground window or the window under the cursor changed during the drag ($X1,$Y1)->($X2,$Y2): the input was stopped and the button released") }
    Write-MfUiGuard "drag ($X1,$Y1)->($X2,$Y2) sent to own window (ownership re-checked at the cursor at every step)"
}
function Get-MfUiWindowShot {
    # bitmap of the own window rectangle; refuses when a window of another application is found on a GRID of points (every 80 px) over it. A very small overlay between the
    # grid points could still appear in the picture (it is decoded in memory only and never stored or sent) - this is a reduction of the risk, not a guarantee.
    Assert-MfUiOwn
    $rr = New-Object MfWin+RECT; [void][MfWin]::GetWindowRect((Get-MfUiOwnHwnd), [ref]$rr)
    for ($gy = $rr.Top + 6; $gy -lt $rr.Bottom; $gy += 80) { for ($gx = $rr.Left + 6; $gx -lt $rr.Right; $gx += 80) {
        $ow = [MfWin]::RootPidAt($gx, $gy); if ($ow -ne $script:MfUiProc.Id) { throw [MfUiGuardAbort]::new("the window at ($gx,$gy) belongs to pid $ow (occluded): nothing is captured") } } }
    $h = Get-MfUiOwnHwnd; $r = New-Object MfWin+RECT; [void][MfWin]::GetWindowRect($h, [ref]$r)
    $bmp = New-Object System.Drawing.Bitmap ($r.Right - $r.Left), ($r.Bottom - $r.Top)
    $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($r.Left, $r.Top, 0, 0, $bmp.Size); $g.Dispose()
    $bmp
}
function Get-MfUiAudioPeak { [MfAudioMeter]::PeakOf([uint32]$script:MfUiProc.Id) }
function Stop-MfUiProcess {
    # closes the program this library started (and nothing else)
    $own = $script:MfUiProc; if (-not $own) { return }
    $p = $own.Process
    try {
        $p.Refresh()
        if (-not $p.HasExited -and $p.StartTime -eq $own.Start) {
            [void]$p.CloseMainWindow()
            if (-not $p.WaitForExit(6000)) { $p.Kill() }
        }
        $p.WaitForExit()
    } catch { }
    Write-MfUiGuard "program pid $($own.Id) closed (exit code $($p.ExitCode))"
}

function Invoke-MfUi($e) {
    # GUARDED replacement of the base helper: UI Automation patterns first (no mouse, no foreground needed); when a control offers none, or the call fails because the
    # program redraws, the control is clicked at its centre - through Send-MfGuardedClick (foreground + ownership checks), never with a raw click.
    if (-not $e) { return $false }
    $pat = $null
    try {
        if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); return $true }
        if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $pat.Toggle(); return $true }
        if ($e.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) { $pat.Select(); return $true }
    } catch { Write-MfUiGuard "pattern call failed ($($_.Exception.Message)); clicking instead (guarded)" }
    $r = $e.Current.BoundingRectangle
    if ($r.Width -gt 0) { Send-MfGuardedClick ([int]($r.X + $r.Width / 2)) ([int]($r.Y + $r.Height / 2)); return $true }
    $false
}

function Assert-MfUiGuardedInvoke {
    # a later dot-source of ui-automation-lib.ps1 would silently bring back the raw (unguarded) Invoke-MfUi: scenarios call this once at the start
    $src = (Get-Command Invoke-MfUi -CommandType Function).ScriptBlock.File
    if ($src -notlike '*ui-guard-lib.ps1') { throw [MfUiGuardAbort]::new("Invoke-MfUi comes from '$src', not from ui-guard-lib.ps1: the unguarded click would be used") }
}