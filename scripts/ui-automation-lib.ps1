# UI Automation helpers for scripts/measure-task016-ui.ps1 (Task 016, EXP-UI-R): finds and invokes the controls of the program's OWN window through its accessibility tree; mouse clicks only on that window.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfInput {
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
  public static void Click(int x, int y) { SetCursorPos(x, y); mouse_event(2, 0, 0, 0, UIntPtr.Zero); mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  // a drag with the left button in small steps (the program's own window only; Task 017: drawing a range on the timeline)
  public static void Drag(int x1, int y1, int x2, int y2, int steps) {
    SetCursorPos(x1, y1); System.Threading.Thread.Sleep(120); mouse_event(2, 0, 0, 0, UIntPtr.Zero);
    for (int i = 1; i <= steps; i++) { SetCursorPos(x1 + (x2 - x1) * i / steps, y1 + (y2 - y1) * i / steps); System.Threading.Thread.Sleep(30); }
    System.Threading.Thread.Sleep(120); mouse_event(4, 0, 0, 0, UIntPtr.Zero);
  }
}
'@
$script:AE = [System.Windows.Automation.AutomationElement]
function Get-MfUiRoot([int]$ProcessId) {
    $cond = New-Object System.Windows.Automation.PropertyCondition ($script:AE::ProcessIdProperty), $ProcessId
    $script:AE::RootElement.FindFirst([System.Windows.Automation.TreeScope]::Children, $cond)
}
function Get-MfUiAll($Root) {
    try { @($Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) } catch { @() }
}
function Find-MfUi($Root, [string]$Like, [string]$Type = '') {
    foreach ($e in (Get-MfUiAll $Root)) {
        # the tree changes while the program draws: an element can vanish between listing and reading it
        try {
            $t = $e.Current.ControlType.ProgrammaticName.Replace('ControlType.', '')
            if ($e.Current.Name -like $Like -and ($Type -eq '' -or $t -eq $Type)) { return $e }
        } catch { continue }
    }
    $null
}
function Invoke-MfUi($e) {
    if (-not $e) { return $false }
    $pat = $null
    # a pattern call can fail with "Unrecognized error" while the program redraws (the node was replaced): then the element is clicked at its place instead
    try {
        if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); return $true }
        if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $pat.Toggle(); return $true }
        if ($e.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) { $pat.Select(); return $true }
    } catch { Write-Verbose "pattern call failed ($($_.Exception.Message)); clicking instead" }
    $r = $e.Current.BoundingRectangle
    if ($r.Width -gt 0) { [MfInput]::Click([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); return $true }
    $false
}
function Show-MfUi($Root, [int]$Max = 150) {
    $i = 0
    foreach ($e in (Get-MfUiAll $Root)) { if ($i++ -ge $Max) { break }; "{0} | {1} | {2}" -f $e.Current.ControlType.ProgrammaticName.Replace('ControlType.', ''), $e.Current.Name, $e.Current.AutomationId }
}
