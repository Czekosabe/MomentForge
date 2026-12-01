#requires -Version 7.0
<#
.SYNOPSIS
  Extension of the measurement manifest for P01-D (Task 006): everything outside the repository that influences the result of a
  hardware-encoding measurement - GPU drivers, the vendor encoder libraries and the Media Foundation encoder modules that were
  actually loaded, the validation tools (ffmpeg/ffprobe), the adapters (name, vendor, LUID of this boot) and the encoder runtime
  versions reported by the binaries. No SDK is installed or used; this is recorded explicitly.

.DESCRIPTION
  -Action Create  writes the extension (JSON). The loaded encoder modules are found by starting a short real encode on each
                  vendor (mf-encode-dgpu on NVIDIA, mf-encode on AMD) and listing the modules of THAT process.
  -Action Verify  recomputes the same facts and compares them (driver versions and dates, adapter LUIDs, library/tool/module
                  hashes). Exit 0 identical, 1 differs (the result cannot be attributed), 2 unreadable/incomplete.
  Per-run facts (encoder settings, source configuration, recording parameters, output file hashes) are written by
  scripts/run-p01d.ps1 into its results file (applied settings are read back from the driver by the binaries).
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][ValidateSet('Create', 'Verify')][string]$Action,
    [Parameter(Mandatory)][string]$Path,
    [string]$BinDir = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $BinDir) { $BinDir = Join-Path $root 'target/release' }

function Get-MfExtFile([string]$p) {
    if (-not (Test-Path -LiteralPath $p)) { return [pscustomobject]@{ path = $p; present = $false } }
    $i = Get-Item -LiteralPath $p
    [pscustomobject]@{ path = $i.FullName; present = $true; bytes = $i.Length; file_version = $i.VersionInfo.FileVersion; product_version = $i.VersionInfo.ProductVersion; company = $i.VersionInfo.CompanyName; sha256 = (Get-FileHash -LiteralPath $i.FullName -Algorithm SHA256).Hash }
}
function Get-MfExtToolLine([string]$name, [string[]]$a) {
    $c = Get-Command $name -ErrorAction SilentlyContinue
    if (-not $c) { return [pscustomobject]@{ name = $name; present = $false } }
    $v = (& $c.Source @a 2>&1 | Select-Object -First 1) -join ''
    $f = Get-MfExtFile $c.Source
    [pscustomobject]@{ name = $name; present = $true; path = $c.Source; first_line = $v; sha256 = $f.sha256; bytes = $f.bytes }
}
function Get-MfExtLoadedModules([string]$exe, [string]$luid) {
    # real encode for a few seconds; then the modules of that process that belong to drivers/encoders/Media Foundation
    $out = Join-Path ([IO.Path]::GetTempPath()) ('mf-ext-' + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $out | Out-Null
    try {
        $p = Start-Process -FilePath $exe -ArgumentList @('feed', '--scene', 'dynamic', '--codec', 'h264', '--rc', 'cbr:20000000', '--frames', '1800', '--adapter-luid', $luid, '--label', 'ext', '--out-dir', $out, '--out', (Join-Path $out 'r.json')) -PassThru -WindowStyle Hidden
        # one snapshot at a fixed time (5 s of real encoding) so that Create and Verify observe the same state
        Start-Sleep -Seconds 5
        $mods = @()
        try { $p.Refresh(); $mods = @($p.Modules | ForEach-Object { $_.FileName }) } catch {}
        if (-not $p.HasExited) { try { $p.Kill() } catch {}; $p.WaitForExit(10000) | Out-Null }
        $sel = @($mods | Sort-Object -Unique | Where-Object { $_ -match '(?i)nv(enc|cuda|d3d|ldumd|apid|wgf|vppe|ml)|nvEnc|amf|amd(h26|dxx|vlk|ox|xc)|atidxx|aticfx|mfh26|mfx|mfcore|mfplat|mfsrcsnk|mf\.dll|d3d11|dxgi|d3dcompiler|mfreadwrite|ksuser' })
        @($sel | ForEach-Object { Get-MfExtFile $_ })
    } finally {
        # delete only the task-created temp directory after verifying its path
        $full = [IO.Path]::GetFullPath($out)
        if ($full.StartsWith([IO.Path]::GetFullPath([IO.Path]::GetTempPath())) -and (Split-Path -Leaf $full) -like 'mf-ext-*') { Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue }
    }
}
function Get-MfExtFacts {
    $inv = Join-Path ([IO.Path]::GetTempPath()) ('mf-ext-inv-' + [guid]::NewGuid().ToString('N') + '.json')
    & (Join-Path $BinDir 'mf-capture.exe') inventory --out $inv | Out-Null
    $ad = Get-Content -LiteralPath $inv -Raw | ConvertFrom-Json
    $enc = Join-Path ([IO.Path]::GetTempPath()) ('mf-ext-enc-' + [guid]::NewGuid().ToString('N') + '.json')
    & (Join-Path $BinDir 'mf-encode.exe') inventory --out $enc | Out-Null
    $encInv = Get-Content -LiteralPath $enc -Raw | ConvertFrom-Json
    foreach ($t in $inv, $enc) { if ((Split-Path -Leaf $t) -like 'mf-ext-*' -and $t.StartsWith([IO.Path]::GetFullPath([IO.Path]::GetTempPath()))) { Remove-Item -LiteralPath $t -Force } }
    $nv = $ad | Where-Object { $_.vendor_id -eq '0x10DE' -and -not $_.software_adapter } | Select-Object -First 1
    $amd = $ad | Where-Object { $_.vendor_id -eq '0x1002' -and -not $_.software_adapter } | Select-Object -First 1
    $sys = Join-Path $env:WINDIR 'System32'
    [pscustomobject]@{
        windows = ((cmd /c ver | Where-Object { $_ }) -join ' ')
        sdk = 'NO vendor SDK installed or linked (NVENC Video Codec SDK / AMF headers not used); encoders are reached through the Windows Media Foundation hardware MFTs of the installed drivers'
        video_controllers = @(Get-CimInstance Win32_VideoController | ForEach-Object { [pscustomobject]@{ name = $_.Name; driver_version = $_.DriverVersion; driver_date = $_.DriverDate.ToString('yyyy-MM-dd'); vendor = $_.AdapterCompatibility } })
        adapters_this_boot = @($ad | ForEach-Object { [pscustomobject]@{ name = $_.name; vendor_id = $_.vendor_id; luid = $_.luid; software_adapter = $_.software_adapter } })
        encoder_runtime_reported_by_binaries = [pscustomobject]@{ nvenc = $encInv.nvenc_runtime; amf = $encInv.amf_runtime; h264_mfts = @($encInv.hardware_encoder_mfts_any_adapter_h264); hevc_mfts = @($encInv.hardware_encoder_mfts_any_adapter_hevc) }
        vendor_libraries = @((Get-MfExtFile (Join-Path $sys 'nvEncodeAPI64.dll')), (Get-MfExtFile (Join-Path $sys 'amfrt64.dll')))
        validation_tools = @((Get-MfExtToolLine 'ffmpeg' @('-hide_banner', '-version')), (Get-MfExtToolLine 'ffprobe' @('-hide_banner', '-version')))
        loaded_modules_nvidia_encode_process = @(Get-MfExtLoadedModules (Join-Path $BinDir 'mf-encode-dgpu.exe') $nv.luid)
        loaded_modules_amd_encode_process = @(Get-MfExtLoadedModules (Join-Path $BinDir 'mf-encode.exe') $amd.luid)
    }
}
function Get-MfExtKeys($f) {
    # flat key list "name=value" of the facts that must not change between Create and Verify
    $k = [System.Collections.Generic.List[string]]::new()
    $k.Add("windows=$($f.windows)")
    foreach ($v in $f.video_controllers) { $k.Add("driver:$($v.name)=$($v.driver_version)|$($v.driver_date)") }
    foreach ($a in $f.adapters_this_boot) { $k.Add("adapter:$($a.name)=$($a.vendor_id)|$($a.luid)") }
    $k.Add("nvenc=$($f.encoder_runtime_reported_by_binaries.nvenc)"); $k.Add("amf=$($f.encoder_runtime_reported_by_binaries.amf)")
    foreach ($l in $f.vendor_libraries) { $k.Add("lib:$($l.path)=$($l.sha256)|$($l.file_version)") }
    foreach ($t in $f.validation_tools) { $k.Add("tool:$($t.name)=$($t.sha256)|$($t.first_line)") }
    foreach ($m in $f.loaded_modules_nvidia_encode_process) { $k.Add("nvmod:$($m.path)=$($m.sha256)") }
    foreach ($m in $f.loaded_modules_amd_encode_process) { $k.Add("amdmod:$($m.path)=$($m.sha256)") }
    $k
}

if ($Action -eq 'Create') {
    $facts = Get-MfExtFacts
    $missing = @()
    if (@($facts.loaded_modules_nvidia_encode_process).Count -eq 0) { $missing += 'no loaded modules recorded for the NVIDIA encode process' }
    if (@($facts.loaded_modules_amd_encode_process).Count -eq 0) { $missing += 'no loaded modules recorded for the AMD encode process' }
    if (-not ($facts.validation_tools | Where-Object { $_.present })) { $missing += 'ffmpeg/ffprobe not found' }
    if ($missing.Count) { $missing | ForEach-Object { Write-Host "ERROR: $_" }; exit 2 }
    [pscustomobject]@{ manifest_ext_version = 1; created = (Get-Date -Format 'o'); facts = $facts; keys = @(Get-MfExtKeys $facts) } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Path -Encoding utf8
    Write-Host ("manifest-ext: {0} drivers, {1} libraries, {2} tools, {3}+{4} loaded modules" -f @($facts.video_controllers).Count, @($facts.vendor_libraries).Count, @($facts.validation_tools).Count, @($facts.loaded_modules_nvidia_encode_process).Count, @($facts.loaded_modules_amd_encode_process).Count)
    exit 0
}
if (-not (Test-Path -LiteralPath $Path)) { Write-Host "ERROR: manifest-ext not found: $Path"; exit 2 }
try { $rec = Get-Content -LiteralPath $Path -Raw | ConvertFrom-Json } catch { Write-Host "ERROR: manifest-ext unreadable: $($_.Exception.Message)"; exit 2 }
if (-not $rec.keys -or @($rec.keys).Count -eq 0) { Write-Host 'INCOMPLETE: manifest-ext has no keys'; exit 2 }
$cur = @(Get-MfExtKeys (Get-MfExtFacts))
$diff = @(Compare-Object @($rec.keys) $cur | ForEach-Object { "$($_.SideIndicator) $($_.InputObject)" })
if ($diff.Count) { $diff | Select-Object -First 12 | ForEach-Object { Write-Host "MISMATCH: $_" }; Write-Host "manifest-ext: FAIL ($($diff.Count) differences)"; exit 1 }
Write-Host ("manifest-ext: PASS ({0} facts identical)" -f @($rec.keys).Count)
exit 0
