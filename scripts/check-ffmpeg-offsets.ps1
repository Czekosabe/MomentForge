#requires -Version 7.0
<#
.SYNOPSIS
  ABI check of the hand-written FFmpeg FFI (Task 013, part A): compiles a small C program against the REAL FFmpeg headers of the supported build with the
  MSVC compiler (development tool only; nothing it produces is shipped) and compares every byte offset, struct size and constant with the values in
  crates/player-ffmpeg/src/ffi.rs. A matching ABI NUMBER alone does not prove that the offsets are right; this does.

.DESCRIPTION
  Exit codes: 0 PASS (every value equal) · 1 FAIL (at least one differs or is missing in ffi.rs) · 2 BLOCKED (headers or compiler not found).
  The temporary folder is created under $env:TEMP by this run and only that folder is removed (path checked before removal).
  Also prints the SHA-256 of the header files it compiled against (for the manifest).
#>
[CmdletBinding()]
param(
    [string]$IncludeDir = '',
    [string]$VcVars = 'C:\Program Files (x86)\Microsoft Visual Studio\2019\Community\VC\Auxiliary\Build\vcvars64.bat',
    [string]$FfiFile = ''
)
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
if (-not $FfiFile) { $FfiFile = Join-Path $repo 'crates/player-ffmpeg/src/ffi.rs' }
if (-not $IncludeDir) {
    $hit = Get-ChildItem -LiteralPath (Join-Path $repo 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter include -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($hit) { $IncludeDir = $hit.FullName }
}
if (-not $IncludeDir -or -not (Test-Path -LiteralPath (Join-Path $IncludeDir 'libavformat/avformat.h'))) { Write-Host 'BLOCKED: FFmpeg headers not found (tools/ffmpeg-lgpl/**/include)'; exit 2 }
if (-not (Test-Path -LiteralPath $VcVars)) { Write-Host "BLOCKED: MSVC environment script not found: $VcVars"; exit 2 }

# Rust name -> C expression. `off::` entries are offsets/sizes, the others are constants.
$table = [ordered]@{
    'off::FMT_NB_STREAMS' = 'offsetof(AVFormatContext, nb_streams)'
    'off::FMT_STREAMS' = 'offsetof(AVFormatContext, streams)'
    'off::FMT_DURATION' = 'offsetof(AVFormatContext, duration)'
    'off::FMT_START_TIME' = 'offsetof(AVFormatContext, start_time)'
    'off::FMT_PB' = 'offsetof(AVFormatContext, pb)'
    'off::FMT_METADATA' = 'offsetof(AVFormatContext, metadata)'
    'off::FMT_IFORMAT' = 'offsetof(AVFormatContext, iformat)'
    'off::IFMT_NAME' = 'offsetof(AVInputFormat, name)'
    'off::STREAM_INDEX' = 'offsetof(AVStream, index)'
    'off::STREAM_ID' = 'offsetof(AVStream, id)'
    'off::STREAM_CODECPAR' = 'offsetof(AVStream, codecpar)'
    'off::STREAM_TIME_BASE' = 'offsetof(AVStream, time_base)'
    'off::STREAM_START_TIME' = 'offsetof(AVStream, start_time)'
    'off::STREAM_DISCARD' = 'offsetof(AVStream, discard)'
    'off::STREAM_METADATA' = 'offsetof(AVStream, metadata)'
    'off::STREAM_AVG_FRAME_RATE' = 'offsetof(AVStream, avg_frame_rate)'
    'off::STREAM_R_FRAME_RATE' = 'offsetof(AVStream, r_frame_rate)'
    'off::PAR_CODEC_TYPE' = 'offsetof(AVCodecParameters, codec_type)'
    'off::PAR_CODEC_ID' = 'offsetof(AVCodecParameters, codec_id)'
    'off::PAR_FORMAT' = 'offsetof(AVCodecParameters, format)'
    'off::PAR_WIDTH' = 'offsetof(AVCodecParameters, width)'
    'off::PAR_HEIGHT' = 'offsetof(AVCodecParameters, height)'
    'off::PAR_SAMPLE_RATE' = 'offsetof(AVCodecParameters, sample_rate)'
    'off::PAR_CH_NB' = 'offsetof(AVCodecParameters, ch_layout) + offsetof(AVChannelLayout, nb_channels)'
    'off::PKT_PTS' = 'offsetof(AVPacket, pts)'
    'off::PKT_DTS' = 'offsetof(AVPacket, dts)'
    'off::PKT_SIZE' = 'offsetof(AVPacket, size)'
    'off::PKT_STREAM_INDEX' = 'offsetof(AVPacket, stream_index)'
    'off::PKT_FLAGS' = 'offsetof(AVPacket, flags)'
    'off::PKT_DURATION' = 'offsetof(AVPacket, duration)'
    'off::PKT_POS' = 'offsetof(AVPacket, pos)'
    'off::FRAME_DATA' = 'offsetof(AVFrame, data)'
    'off::FRAME_NB_SAMPLES' = 'offsetof(AVFrame, nb_samples)'
    'off::FRAME_WIDTH' = 'offsetof(AVFrame, width)'
    'off::FRAME_HEIGHT' = 'offsetof(AVFrame, height)'
    'off::FRAME_FORMAT' = 'offsetof(AVFrame, format)'
    'off::FRAME_PTS' = 'offsetof(AVFrame, pts)'
    'off::FRAME_BEST_EFFORT' = 'offsetof(AVFrame, best_effort_timestamp)'
    'off::FRAME_SAMPLE_RATE' = 'offsetof(AVFrame, sample_rate)'
    'off::FRAME_CH_LAYOUT' = 'offsetof(AVFrame, ch_layout)'
    'off::FRAME_EXTENDED_DATA' = 'offsetof(AVFrame, extended_data)'
    'off::CTX_GET_FORMAT' = 'offsetof(AVCodecContext, get_format)'
    'off::CTX_HW_DEVICE_CTX' = 'offsetof(AVCodecContext, hw_device_ctx)'
    'off::CTX_THREAD_COUNT' = 'offsetof(AVCodecContext, thread_count)'
    'off::CTX_PKT_TIMEBASE' = 'offsetof(AVCodecContext, pkt_timebase)'
    'off::CTX_OPAQUE' = 'offsetof(AVCodecContext, opaque)'
    'off::CTX_EXTRA_HW_FRAMES' = 'offsetof(AVCodecContext, extra_hw_frames)'
    'off::HWDEV_HWCTX' = 'offsetof(AVHWDeviceContext, hwctx)'
    'off::D3D11DEV_DEVICE' = 'offsetof(AVD3D11VADeviceContext, device)'
    'off::D3D11DEV_BIND_FLAGS' = 'offsetof(AVD3D11VADeviceContext, BindFlags)'
    'off::DICT_KEY' = 'offsetof(AVDictionaryEntry, key)'
    'off::DICT_VALUE' = 'offsetof(AVDictionaryEntry, value)'
    'off::CH_LAYOUT_SIZE' = 'sizeof(AVChannelLayout)'
    'AVERROR_EOF' = 'AVERROR_EOF'
    'PIX_D3D11' = 'AV_PIX_FMT_D3D11'
    'PIX_D3D11VA_VLD' = 'AV_PIX_FMT_D3D11VA_VLD'
    'PIX_DXVA2_VLD' = 'AV_PIX_FMT_DXVA2_VLD'
    'HWDEVICE_D3D11VA' = 'AV_HWDEVICE_TYPE_D3D11VA'
    'SEEK_BACKWARD' = 'AVSEEK_FLAG_BACKWARD'
    'MEDIA_VIDEO' = 'AVMEDIA_TYPE_VIDEO'
    'MEDIA_AUDIO' = 'AVMEDIA_TYPE_AUDIO'
    'SAMPLE_FLT' = 'AV_SAMPLE_FMT_FLT'
    'DISCARD_ALL' = 'AVDISCARD_ALL'
    'CODEC_HEVC' = 'AV_CODEC_ID_HEVC'
    'CODEC_H264' = 'AV_CODEC_ID_H264'
    'AVIO_WRITE' = 'AVIO_FLAG_WRITE'
    'PKT_KEY' = 'AV_PKT_FLAG_KEY'
    'DICT_IGNORE_SUFFIX' = 'AV_DICT_IGNORE_SUFFIX'
}

# --- parse the Rust constants ---
$ffi = Get-Content -LiteralPath $FfiFile -Raw
$rust = @{}
$inOff = $false
foreach ($line in ($ffi -split "`n")) {
    if ($line -match '^\s*pub mod off\s*\{') { $inOff = $true; continue }
    if ($inOff -and $line -match '^\}') { $inOff = $false; continue }
    if ($line -match '^\s*pub const (\w+)\s*:\s*\w+\s*=\s*([^;]+);') {
        $name = $Matches[1]; $expr = $Matches[2].Trim().Replace('_', '')
        $val = $null
        if ($expr -match '^-?\d+$') { $val = [int64]$expr }
        elseif ($expr -match '^\d+(\s*\+\s*\d+)+$') { $val = ($expr -split '\+' | ForEach-Object { [int64]$_.Trim() } | Measure-Object -Sum).Sum }
        $key = if ($inOff) { "off::$name" } else { $name }
        $rust[$key] = $val
    }
}

# --- C program ---
$tmpRoot = Join-Path ([IO.Path]::GetTempPath()) ("mf-ffcheck-{0}" -f [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $tmpRoot | Out-Null
try {
    $c = New-Object System.Text.StringBuilder
    [void]$c.AppendLine('#include <stddef.h>'); [void]$c.AppendLine('#include <stdio.h>')
    foreach ($h in 'libavutil/avutil.h', 'libavutil/error.h', 'libavutil/dict.h', 'libavutil/frame.h', 'libavutil/channel_layout.h', 'libavutil/pixfmt.h', 'libavutil/hwcontext.h', 'libavutil/samplefmt.h', 'libavcodec/avcodec.h', 'libavformat/avformat.h', 'libavformat/avio.h') { [void]$c.AppendLine("#include <$h>") }
    [void]$c.AppendLine('#include <d3d11.h>'); [void]$c.AppendLine('#include <libavutil/hwcontext_d3d11va.h>')
    [void]$c.AppendLine('int main(void){')
    foreach ($k in $table.Keys) { [void]$c.AppendLine(('printf("{0}=%lld\n", (long long)({1}));' -f $k, $table[$k])) }
    [void]$c.AppendLine('return 0;}')
    $src = Join-Path $tmpRoot 'abi.c'; $exe = Join-Path $tmpRoot 'abi.exe'
    Set-Content -LiteralPath $src -Value $c.ToString() -Encoding ascii
    $bat = Join-Path $tmpRoot 'build.cmd'
    Set-Content -LiteralPath $bat -Encoding ascii -Value @("@echo off", "call `"$VcVars`" >nul", "cl /nologo /W0 /I `"$IncludeDir`" `"$src`" /Fe:`"$exe`" /Fo:`"$tmpRoot\abi.obj`" >`"$tmpRoot\cl.log`" 2>&1", "exit /b %errorlevel%")
    & cmd /c $bat
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $exe)) { Write-Host 'BLOCKED: the C program did not compile:'; Get-Content -LiteralPath (Join-Path $tmpRoot 'cl.log') -Tail 15; exit 2 }
    $outLines = & $exe
    $c_vals = @{}
    foreach ($l in $outLines) { if ($l -match '^(\S+)=(-?\d+)$') { $c_vals[$Matches[1]] = [int64]$Matches[2] } }
    $bad = 0; $ok = 0
    foreach ($k in $table.Keys) {
        if (-not $rust.ContainsKey($k) -or $null -eq $rust[$k]) { Write-Host ("FAIL  {0,-26} not defined (or not a plain number) in ffi.rs; C says {1}" -f $k, $c_vals[$k]); $bad++; continue }
        if ($rust[$k] -ne $c_vals[$k]) { Write-Host ("FAIL  {0,-26} ffi.rs={1}  headers={2}" -f $k, $rust[$k], $c_vals[$k]); $bad++ } else { $ok++ }
    }
    # headers the check compiled against (for the manifest)
    $hdrs = Get-ChildItem -LiteralPath $IncludeDir -Recurse -File -Filter *.h | Sort-Object FullName
    $set = (($hdrs | ForEach-Object { '{0}:{1}' -f [IO.Path]::GetRelativePath($IncludeDir, $_.FullName).Replace('\', '/'), (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash }) -join "`n")
    $sha = [Security.Cryptography.SHA256]::Create()
    $setHash = -join ($sha.ComputeHash([Text.Encoding]::UTF8.GetBytes($set)) | ForEach-Object { $_.ToString('X2') })
    Write-Host ("ffmpeg ABI check: {0} values compared, {1} equal, {2} different; {3} header files, set SHA-256 {4}" -f $table.Count, $ok, $bad, $hdrs.Count, $setHash)
    if ($bad -gt 0) { Write-Host 'FAIL'; exit 1 }
    Write-Host 'PASS'
    exit 0
}
finally {
    # remove only the folder created by this run
    $full = [IO.Path]::GetFullPath($tmpRoot)
    if ($full.StartsWith([IO.Path]::GetFullPath([IO.Path]::GetTempPath()), [StringComparison]::OrdinalIgnoreCase) -and (Split-Path -Leaf $full) -like 'mf-ffcheck-*') {
        Remove-Item -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue
    }
}
