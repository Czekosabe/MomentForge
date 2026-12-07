#requires -Version 7.0
<#
.SYNOPSIS
  Task 018/019 (official icon): derives the application icon files from the OWNER'S official ICON SYMBOL (Task 019: `ikona momentforge.png`; the full logo with its
  lettering is unreadable at small sizes) by SCALING and CONTAINER CONVERSION only (no redesign, no recolouring, no cropping; the symbol is square, so proportions are
  kept 1:1, the alpha channel is kept). The full logo `Logo MomentForge.png` is NOT a source of the derived files; it is only checked to stay byte-identical.
  Source (read only, SHA-256 verified before AND after): assets/branding/ikona momentforge.png
  Output (derived, committed): assets/branding/derived/MomentForge.ico      multi-size ICO, PNG-compressed entries 16/24/32/48/64/128/256 px
                               assets/branding/derived/window-icon-256.rgba raw 256x256 RGBA (straight alpha) for the window / taskbar icon (include_bytes! in mf-library)
                               assets/branding/derived/logo-about-384.rgba  Task 020: raw 384x384 RGBA of the FULL logo `Logo MomentForge.png` (scaling only) for the "About" window (include_bytes!)
                               assets/branding/derived/SOURCE.txt           which source hash the files were derived from
  Refuses to overwrite existing outputs unless -Force (they are reproducible: the same source gives the same scaling by the same code).
#>
[CmdletBinding()]
param([switch]$Force)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$src = Join-Path $root 'assets/branding/ikona momentforge.png'
$logo = Join-Path $root 'assets/branding/Logo MomentForge.png'
$expected = '6C3D3FBF2EEB7FD6337CBFD931293F911D2E83C8072E6D86AD280939D530D19B'
$expectedLogo = 'DCB6871FD047B600180B9C8E6C1EB1653DE5053C96BB46BD1A74BBBC99B3DBD9'
$h0 = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash
$l0 = (Get-FileHash -LiteralPath $logo -Algorithm SHA256).Hash
if ($h0 -ne $expected) { throw "the official icon hash differs from docs/BRANDING.md ($h0): not deriving anything" }
if ($l0 -ne $expectedLogo) { throw "the official logo hash differs from docs/BRANDING.md ($l0): not deriving anything" }
$outDir = Join-Path $root 'assets/branding/derived'
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
$icoPath = Join-Path $outDir 'MomentForge.ico'; $rgbaPath = Join-Path $outDir 'window-icon-256.rgba'; $notePath = Join-Path $outDir 'SOURCE.txt'; $aboutPath = Join-Path $outDir 'logo-about-384.rgba'
foreach ($f in $icoPath, $rgbaPath, $notePath, $aboutPath) { if ((Test-Path -LiteralPath $f) -and -not $Force) { throw "exists (use -Force to regenerate): $f" } }
Add-Type -AssemblyName System.Drawing
$bytes = [IO.File]::ReadAllBytes($src)
$ms = [IO.MemoryStream]::new($bytes)
$img = [System.Drawing.Image]::FromStream($ms)
if ($img.Width -ne $img.Height) { throw 'the icon is not square: proportions would not be kept' }
function New-MfScaled([int]$N, $Image = $img) {
    $bmp = New-Object System.Drawing.Bitmap $N, $N, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::Transparent)
    $g.CompositingMode = [System.Drawing.Drawing2D.CompositingMode]::SourceCopy
    $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
    $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
    $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
    $g.DrawImage($Image, 0, 0, $N, $N)
    $g.Dispose(); $bmp
}
$sizes = 16, 24, 32, 48, 64, 128, 256
$pngs = foreach ($n in $sizes) { $b = New-MfScaled $n; $m = [IO.MemoryStream]::new(); $b.Save($m, [System.Drawing.Imaging.ImageFormat]::Png); $b.Dispose(); , $m.ToArray() }
# ICO container: ICONDIR + ICONDIRENTRY[] + PNG images
$w = [IO.MemoryStream]::new(); $bw = [IO.BinaryWriter]::new($w)
$bw.Write([uint16]0); $bw.Write([uint16]1); $bw.Write([uint16]$sizes.Count)
$offset = 6 + 16 * $sizes.Count
for ($i = 0; $i -lt $sizes.Count; $i++) {
    $n = $sizes[$i]; $d = if ($n -ge 256) { 0 } else { $n }
    $bw.Write([byte]$d); $bw.Write([byte]$d); $bw.Write([byte]0); $bw.Write([byte]0); $bw.Write([uint16]1); $bw.Write([uint16]32)
    $bw.Write([uint32]$pngs[$i].Length); $bw.Write([uint32]$offset); $offset += $pngs[$i].Length
}
foreach ($p in $pngs) { $bw.Write($p) }
$bw.Flush(); [IO.File]::WriteAllBytes($icoPath, $w.ToArray())
# raw RGBA 256x256 (straight alpha), row by row
$b256 = New-MfScaled 256
$rect = [System.Drawing.Rectangle]::new(0, 0, 256, 256)
$bd = $b256.LockBits($rect, [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$raw = New-Object byte[] (256 * 256 * 4)
[Runtime.InteropServices.Marshal]::Copy($bd.Scan0, $raw, 0, $raw.Length)
$b256.UnlockBits($bd); $b256.Dispose()
for ($i = 0; $i -lt $raw.Length; $i += 4) { $bl = $raw[$i]; $raw[$i] = $raw[$i + 2]; $raw[$i + 2] = $bl }   # BGRA -> RGBA
[IO.File]::WriteAllBytes($rgbaPath, $raw)
# the FULL logo for the About window (Task 020): scaling only, square (1254 x 1254), alpha kept
$lbytes = [IO.File]::ReadAllBytes($logo); $lms = [IO.MemoryStream]::new($lbytes); $limg = [System.Drawing.Image]::FromStream($lms)
if ($limg.Width -ne $limg.Height) { throw 'the logo is not square: proportions would not be kept' }
$bl = New-MfScaled 384 $limg
$bd2 = $bl.LockBits([System.Drawing.Rectangle]::new(0, 0, 384, 384), [System.Drawing.Imaging.ImageLockMode]::ReadOnly, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
$raw2 = New-Object byte[] (384 * 384 * 4)
[Runtime.InteropServices.Marshal]::Copy($bd2.Scan0, $raw2, 0, $raw2.Length)
$bl.UnlockBits($bd2); $bl.Dispose()
for ($i = 0; $i -lt $raw2.Length; $i += 4) { $t = $raw2[$i]; $raw2[$i] = $raw2[$i + 2]; $raw2[$i + 2] = $t }
[IO.File]::WriteAllBytes($aboutPath, $raw2)
$limg.Dispose(); $lms.Dispose()
$img.Dispose(); $ms.Dispose()
$h1 = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash
$l1 = (Get-FileHash -LiteralPath $logo -Algorithm SHA256).Hash
if ($h1 -ne $h0 -or $l1 -ne $l0) { throw 'AN OFFICIAL BRANDING FILE CHANGED during the derivation (must never happen)' }
Set-Content -LiteralPath $notePath -Encoding utf8 -Value @(
    'Derived from the official icon symbol "assets/branding/ikona momentforge.png" (unchanged) by scaling (bicubic, alpha kept, square) and container conversion only.',
    "Source SHA-256: $h0",
    "Full logo (verified unchanged): $l0 - source ONLY of logo-about-384.rgba (raw RGBA 384x384, scaling only, for the About window); not a source of the icon files",
    "Sizes (px): $($sizes -join ', ')  (ICO: PNG-compressed entries; window-icon-256.rgba: raw RGBA 256x256)",
    "Tool: scripts/make-branding-icons.ps1 (System.Drawing). No redesign, recolouring or cropping.")
"derived: $((Get-Item $icoPath).Length) B ico, $((Get-Item $rgbaPath).Length) B rgba; icon hash before = after = $h1; logo hash before = after = $l1"
