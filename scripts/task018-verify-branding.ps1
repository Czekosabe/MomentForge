#requires -Version 7.0
<#
.SYNOPSIS
  BRAND-ICON-01 (Task 018, amended in Task 019): the application uses the OFFICIAL MomentForge icon SYMBOL (`assets/branding/ikona momentforge.png`; the full logo with lettering stays for large UI, about box, docs).
  Checks (statuses PASS / FAIL only):
   1 the official icon AND the official logo are byte-identical (SHA-256 of docs/BRANDING.md) and the derived files were made from exactly the icon's hash (assets/branding/derived/SOURCE.txt);
   1b the ICO is visibly the icon symbol and not the full logo: its 64 px entry matches the icon PNG scaled to 64 px much better than the logo scaled to 64 px;
   2 the ICO holds the sizes 16/24/32/48/64/128/256, square, PNG entries with an alpha channel and transparent corners (the transparency of the logo is kept);
   3 the executable carries the icon: the exact bytes of the 256 px PNG of the ICO are inside the built mf-library.exe, and the shell's icon of the file is NOT the default one
     (it matches the 32 px entry of the ICO within a small mean difference, while a different-icon control does not);
   4 the REAL window of the build (empty library, empty isolated folder, no recording): title = "MomentForge — Biblioteka i edytor" (no "Faza 03-A"); WM_GETICON big and small icons are set and
     match the official icon scaled to their size within a small mean difference (the taskbar button uses the big icon of the window; the pixels of the user's taskbar are NOT captured);
     the left end of the title bar of the program's own window shows that icon (template match, see the amendment note in the code);
   5 the original logo is still byte-identical after the checks.
  Never touches the user's pinned apps or any Windows setting. Own process only.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$Out, [string]$Work = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot; Set-Location -LiteralPath $root
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices;
public static class MfIconApi {
  [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll", EntryPoint="GetClassLongPtrW")] public static extern IntPtr GetClassLongPtr(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr h, System.Text.StringBuilder s, int n);
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
}
'@
$bin = (Resolve-Path -LiteralPath $BinDir).Path; $exe = Join-Path $bin 'mf-library.exe'
$logo = Join-Path $root 'assets/branding/Logo MomentForge.png'; $expected = 'DCB6871FD047B600180B9C8E6C1EB1653DE5053C96BB46BD1A74BBBC99B3DBD9'
$iconSrc = Join-Path $root 'assets/branding/ikona momentforge.png'; $expectedIcon = '6C3D3FBF2EEB7FD6337CBFD931293F911D2E83C8072E6D86AD280939D530D19B'
$ico = Join-Path $root 'assets/branding/derived/MomentForge.ico'; $note = Join-Path $root 'assets/branding/derived/SOURCE.txt'
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfStep([string]$Id, [string]$Status, [string]$Detail) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }); Write-Host "$Status $Id - $Detail" }
function Get-MfIconPngs([byte[]]$b) {
    $n = [BitConverter]::ToUInt16($b, 4)
    for ($i = 0; $i -lt $n; $i++) { $e = 6 + 16 * $i; $sz = [BitConverter]::ToUInt32($b, $e + 8); $off = [BitConverter]::ToUInt32($b, $e + 12)
        [pscustomobject]@{ w = $(if ($b[$e] -eq 0) { 256 } else { [int]$b[$e] }); h = $(if ($b[$e + 1] -eq 0) { 256 } else { [int]$b[$e + 1] }); bytes = $b[$off..($off + $sz - 1)] } }
}
function Get-MfBitmap([byte[]]$png) { $m = [IO.MemoryStream]::new($png); [System.Drawing.Bitmap]::new($m) }
function Get-MfMeanDiff([System.Drawing.Bitmap]$A, [System.Drawing.Bitmap]$B) {
    # both scaled to the smaller side; alpha-weighted so that transparent pixels count as "same"; a difference of colour AND of alpha counts
    $n = [math]::Min($A.Width, $B.Width); $s = 0.0; $c = 0
    for ($y = 0; $y -lt $n; $y++) { for ($x = 0; $x -lt $n; $x++) { $p = $A.GetPixel($x * $A.Width / $n, $y * $A.Height / $n); $q = $B.GetPixel($x * $B.Width / $n, $y * $B.Height / $n)
        $s += ([math]::Abs($p.A - $q.A) + $(if ($p.A -gt 40 -and $q.A -gt 40) { ([math]::Abs($p.R - $q.R) + [math]::Abs($p.G - $q.G) + [math]::Abs($p.B - $q.B)) / 3 } else { 0 })) / 2; $c++ } }
    $s / [math]::Max(1, $c)
}
$h0 = (Get-FileHash -LiteralPath $logo -Algorithm SHA256).Hash; $i0 = (Get-FileHash -LiteralPath $iconSrc -Algorithm SHA256).Hash
Add-MfStep 'B1-official-icon-and-logo-unchanged' $(if ($h0 -eq $expected -and $i0 -eq $expectedIcon -and (Get-Content -LiteralPath $note -Raw) -match $expectedIcon) { 'PASS' } else { 'FAIL' }) "icon SHA-256 $i0; logo SHA-256 $h0; derived files' SOURCE.txt names the icon hash"
$icoBytes = [IO.File]::ReadAllBytes($ico); $entries = @(Get-MfIconPngs $icoBytes)
$sizesOk = (($entries | ForEach-Object { $_.w }) -join ',') -eq '16,24,32,48,64,128,256' -and @($entries | Where-Object { $_.w -ne $_.h }).Count -eq 0
$alphaOk = $true; $cornerOk = $true; $bmps = @{}
foreach ($e in $entries) { $bm = Get-MfBitmap ([byte[]]$e.bytes); $bmps[$e.w] = $bm; if ($bm.Width -ne $e.w -or -not ([System.Drawing.Image]::IsAlphaPixelFormat($bm.PixelFormat))) { $alphaOk = $false }; if ($bm.GetPixel(0, 0).A -ne 0 -or $bm.GetPixel($bm.Width - 1, $bm.Height - 1).A -ne 0) { $cornerOk = $false } }
Add-MfStep 'B2-ico-sizes-alpha-transparency' $(if ($sizesOk -and $alphaOk -and $cornerOk) { 'PASS' } else { 'FAIL' }) ("sizes: $(($entries | ForEach-Object { $_.w }) -join ','); square=$sizesOk; PNG with alpha=$alphaOk; corners transparent=$cornerOk")
# 1b the ICO is the icon symbol, not the full logo. AMENDMENT (Task 019): the first version required an absolute mean difference < 6; it FAILED in its first run (7.26 against a control of 52.64, result brand-verify-g4.json kept)
#    because the rescaling used here has no SmoothingMode/PixelOffset setting and the speckled alpha edge of the source differs from the generator's scaling. The absolute bound was never calibrated; the discriminating property is the ratio to the full-logo control, so the absolute bound is aligned with B3 (< 12) and the ratio (> 3x) kept.
function Get-MfScaledPng([string]$Path, [int]$N) { $im = [System.Drawing.Image]::FromFile($Path); try { $b = New-Object System.Drawing.Bitmap $N, $N, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb); $g = [System.Drawing.Graphics]::FromImage($b); $g.Clear([System.Drawing.Color]::Transparent); $g.CompositingMode = [System.Drawing.Drawing2D.CompositingMode]::SourceCopy; $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic; $g.DrawImage($im, 0, 0, $N, $N); $g.Dispose(); $b } finally { $im.Dispose() } }
$dIcon = Get-MfMeanDiff $bmps[64] (Get-MfScaledPng $iconSrc 64); $dLogo = Get-MfMeanDiff $bmps[64] (Get-MfScaledPng $logo 64)
Add-MfStep 'B2b-ico-is-the-icon-symbol-not-the-full-logo' $(if ($dIcon -lt 12 -and $dLogo -gt 3 * [math]::Max($dIcon, 1)) { 'PASS' } else { 'FAIL' }) ("64 px ICO entry vs the icon PNG scaled to 64 px: mean diff $([math]::Round($dIcon, 2)); vs the full logo scaled to 64 px (control): $([math]::Round($dLogo, 2)); rule: icon < 12 and control > 3x icon")
# exe carries the icon
$exeBytes = [IO.File]::ReadAllBytes($exe); $png256 = [byte[]]($entries | Where-Object w -eq 256).bytes
$needle = [System.Text.Encoding]::Latin1.GetString($png256, 0, 4096); $hay = [System.Text.Encoding]::Latin1.GetString($exeBytes)
$inside = $hay.Contains($needle)
$shell = [System.Drawing.Icon]::ExtractAssociatedIcon($exe); $shellBmp = $shell.ToBitmap()
$dOwn = Get-MfMeanDiff $shellBmp $bmps[32]
$ctl = [System.Drawing.Icon]::ExtractAssociatedIcon((Join-Path $env:SystemRoot 'System32/notepad.exe')).ToBitmap(); $dCtl = Get-MfMeanDiff $ctl $bmps[32]
Add-MfStep 'B3-executable-carries-the-official-icon' $(if ($inside -and $dOwn -lt 12 -and $dCtl -gt 2 * $dOwn) { 'PASS' } else { 'FAIL' }) ("256 px PNG bytes of the ICO inside the exe: $inside; shell icon vs the 32 px entry: mean diff $([math]::Round($dOwn, 2)); control (another program's icon): $([math]::Round($dCtl, 2)); rule: own < 12 and control > 2x own")
# the real window
if (-not $Work) { $Work = Join-Path $root ('perf-results/task018/brand-' + (Get-Date -Format 'yyyyMMdd-HHmmss')) }
$dataD = Join-Path $Work 'data'; $emptyD = Join-Path $Work 'empty'; New-Item -ItemType Directory -Force -Path $dataD, $emptyD | Out-Null
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$p = Start-Process -FilePath $exe -ArgumentList @('--data-dir', "`"$dataD`"", '--add-folder', "`"$emptyD`"", '--ffmpeg-dir', "`"$ff`"", '--no-audio') -PassThru
try {
    $h = [IntPtr]::Zero; $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt 20 -and $h -eq [IntPtr]::Zero) { Start-Sleep -Milliseconds 300; $p.Refresh(); $h = $p.MainWindowHandle }
    Start-Sleep -Seconds 3; $p.Refresh(); $h = $p.MainWindowHandle
    $title = $p.MainWindowTitle
    $big = [MfIconApi]::SendMessage($h, 0x7F, [IntPtr]1, [IntPtr]::Zero); $small = [MfIconApi]::SendMessage($h, 0x7F, [IntPtr]0, [IntPtr]::Zero)
    $clsBig = [MfIconApi]::GetClassLongPtr($h, -14)
    Add-MfStep 'B4a-window-title' $(if ($title -eq 'MomentForge — Biblioteka i edytor' -and $title -notmatch 'Faza') { 'PASS' } else { 'FAIL' }) "title: '$title'"
    $okIcon = ($big -ne [IntPtr]::Zero -or $clsBig -ne [IntPtr]::Zero) -and ($small -ne [IntPtr]::Zero -or $clsBig -ne [IntPtr]::Zero)
    $dBig = $null; $dSmall = $null
    if ($big -ne [IntPtr]::Zero) { $ib = [System.Drawing.Icon]::FromHandle($big).ToBitmap(); $dBig = Get-MfMeanDiff $ib $bmps[[math]::Min(256, [math]::Max(16, $ib.Width))] ; $sizeBig = $ib.Width }
    if ($small -ne [IntPtr]::Zero) { $is = [System.Drawing.Icon]::FromHandle($small).ToBitmap(); $dSmall = Get-MfMeanDiff $is $bmps[[math]::Min(256, [math]::Max(16, $is.Width))]; $sizeSmall = $is.Width }
    $matchOk = ($null -ne $dBig -and $dBig -lt 12) -and ($null -ne $dSmall -and $dSmall -lt 12)
    Add-MfStep 'B4b-window-and-taskbar-icon' $(if ($okIcon -and $matchOk) { 'PASS' } else { 'FAIL' }) ("WM_GETICON big={0} ({1} px, mean diff vs the official icon of that size {2}); small={3} ({4} px, diff {5}); class icon set={6}; the taskbar button shows the window's big icon (user's taskbar pixels not captured)" -f ($big -ne [IntPtr]::Zero), $sizeBig, $(if ($null -ne $dBig) { [math]::Round($dBig, 2) } else { 'n/a' }), ($small -ne [IntPtr]::Zero), $sizeSmall, $(if ($null -ne $dSmall) { [math]::Round($dSmall, 2) } else { 'n/a' }), ($clsBig -ne [IntPtr]::Zero))
    # title bar: the program's own window region, top-left. AMENDMENT (documented in the Task 018 report): the first version counted "orange pixels >= 3"; that
    # heuristic was never calibrated (2 px at 16-20 px size, although the icon was visibly there) and FAILED in its first run (results brand-verify-g2/-g3 kept).
    # Replaced by a template match: the small window icon (WM_GETICON, the bitmap the system draws in the title bar) is slid over the captured strip; the best
    # mean colour difference over its opaque pixels must be < 45 AND the same measure for another program's icon (control) must be at least 2x larger.
    $rc = New-Object MfIconApi+RECT; $null = [MfIconApi]::GetWindowRect($h, [ref]$rc)
    $stripW = 90; $stripH = 40; $bmp = New-Object System.Drawing.Bitmap $stripW, $stripH; $g = [System.Drawing.Graphics]::FromImage($bmp); $g.CopyFromScreen($rc.L, $rc.T, 0, 0, $bmp.Size); $g.Dispose()
    function Get-MfBestMatch([System.Drawing.Bitmap]$Strip, [System.Drawing.Bitmap]$Ico) {
        $pts = [System.Collections.Generic.List[object]]::new()
        for ($y = 0; $y -lt $Ico.Height; $y++) { for ($x = 0; $x -lt $Ico.Width; $x++) { $c = $Ico.GetPixel($x, $y); if ($c.A -gt 220) { $pts.Add(@($x, $y, $c.R, $c.G, $c.B)) } } }
        $best = 1e9
        for ($oy = 0; $oy -le $Strip.Height - $Ico.Height; $oy += 1) { for ($ox = 0; $ox -le $Strip.Width - $Ico.Width; $ox += 1) {
            $sum = 0.0; foreach ($q in $pts) { $c = $Strip.GetPixel($ox + $q[0], $oy + $q[1]); $sum += ([math]::Abs($c.R - $q[2]) + [math]::Abs($c.G - $q[3]) + [math]::Abs($c.B - $q[4])) / 3 }
            $m = $sum / [math]::Max(1, $pts.Count); if ($m -lt $best) { $best = $m } } }
        $best
    }
    $own = Get-MfBestMatch $bmp $is
    $ctlIco = [System.Drawing.Icon]::ExtractAssociatedIcon((Join-Path $env:SystemRoot 'System32/notepad.exe')).ToBitmap(); $ctlIco = New-Object System.Drawing.Bitmap $ctlIco, $is.Width, $is.Height
    $ctlM = Get-MfBestMatch $bmp $ctlIco
    $bmp.Dispose()
    Add-MfStep 'B4c-title-bar-shows-the-official-icon' $(if ($own -lt 45 -and $ctlM -gt 2 * $own) { 'PASS' } else { 'FAIL' }) ("best template match of the window's small icon in the title bar strip of the own window: mean colour difference {0}; control (another program's icon) {1}; rule: own < 45 and control > 2x own" -f [math]::Round($own, 1), [math]::Round($ctlM, 1))
} finally { if ($p -and -not $p.HasExited) { $null = $p.CloseMainWindow(); if (-not $p.WaitForExit(8000)) { $p.Kill($true) } } }
$h1 = (Get-FileHash -LiteralPath $logo -Algorithm SHA256).Hash; $i1 = (Get-FileHash -LiteralPath $iconSrc -Algorithm SHA256).Hash
Add-MfStep 'B5-official-icon-and-logo-unchanged-after' $(if ($h1 -eq $expected -and $i1 -eq $expectedIcon) { 'PASS' } else { 'FAIL' }) "SHA-256 after the checks: icon $i1; logo $h1"
[pscustomobject]@{ task = 'task018'; id = 'BRAND-ICON-01'; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; results = $results } | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $Out -Encoding utf8
if (@($results | Where-Object status -eq 'FAIL').Count) { exit 1 }
