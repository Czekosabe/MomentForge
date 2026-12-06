#requires -Version 7.0
<#
.SYNOPSIS
  Task 017-S, L-108 diagnostics (not a measurement of performance): the SAME encoder command (graph and arguments of a kept window export, a trace of Task 017-R) written with
  different MP4 muxing options; for each variant the file is read back: packets, pictures DECODED, durations, start times and the audio edit-list entry.
.DESCRIPTION
  -Trace is an `attempt-file0-*.txt` of MF_EXPORT_TRACE_DIR (graph after `--- graph ---`); -Source the film it was made from. Every variant writes into -OutDir; one JSON line per variant.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Trace, [Parameter(Mandatory)][string]$Source, [Parameter(Mandatory)][string]$OutDir, [string]$Root = '',
      [string[]]$Only = @())
$ErrorActionPreference = 'Stop'
$Only = @($Only | ForEach-Object { $_ -split ',' } | Where-Object { $_ })
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$ff = (Get-ChildItem (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$t = Get-Content -LiteralPath $Trace -Raw
$graph = ($t -split "--- graph ---\r?\n", 2)[1].Trim()
$gfile = Join-Path $OutDir 'graph.txt'; Set-Content -LiteralPath $gfile -Value $graph -Encoding ascii -NoNewline
# the -ss values and ranges of the trace: every `-ss X -i` pair of the recorded arguments
$argLines = @((($t -split "args:\r?\n", 2)[1] -split "\r?\n--- graph ---")[0] -split "\r?\n" | Where-Object { $_ -ne '' })
$inputs = @(); for ($i = 0; $i -lt $argLines.Count; $i++) { if ($argLines[$i] -eq '-ss') { $inputs += , @('-ss', $argLines[$i + 1], '-i', $Source) } }
$vk = ($argLines | Where-Object { $_ -like '*k' -and $_ -match '^\d+k$' } | Select-Object -First 1)
function Invoke-MfReadBack([string]$Name, [string]$o, [string]$Messages) {
    $r = [ordered]@{ variant = $Name; ffmpeg_messages = $Messages }
    $vp = (& (Join-Path $ff 'ffprobe.exe') -v error -select_streams v:0 -count_packets -count_frames -show_entries stream=nb_read_packets,nb_read_frames,duration,start_time -of csv=p=0 $o) -join ' '
    $ap = (& (Join-Path $ff 'ffprobe.exe') -v error -select_streams a:0 -count_packets -show_entries stream=nb_read_packets,duration,start_time -of csv=p=0 $o) -join ' '
    $v = $vp -split ','; $au = $ap -split ','
    $r.video_start = $v[0]; $r.video_duration = $v[1]; $r.decoded_pictures = [int]$v[2]; $r.video_packets = [int]$v[3]; $r.audio_start = $au[0]; $r.audio_duration = $au[1]
    $r.pictures_hidden = $r.video_packets - $r.decoded_pictures
    $tr = & (Join-Path $ff 'ffmpeg.exe') -v trace -i $o -t 0.01 -f null - 2>&1 | Where-Object { $_ -match 'edit list \d+ - media time' }
    $r.edit_lists = @($tr | ForEach-Object { ($_ -replace '^.*Processing ', '').Trim() })
    $r.file_bytes = (Get-Item -LiteralPath $o).Length
    ($r | ConvertTo-Json -Compress)
}
function Invoke-MfRemux([string]$Name, [string]$In, [string[]]$Opts) {
    if ($Only.Count -and $Only -notcontains $Name) { return }
    $o = Join-Path $OutDir "$Name.mp4"
    $err = & (Join-Path $ff 'ffmpeg.exe') -hide_banner -nostdin -v error -y -i $In -map 0 -c copy @Opts -f mp4 $o 2>&1 | Select-Object -First 3
    Invoke-MfReadBack $Name $o ($err -join ' ')
}
function Invoke-MfVariant([string]$Name, [string[]]$Pre, [string[]]$Mid) {
    if ($Only.Count -and $Only -notcontains $Name) { return }
    $o = Join-Path $OutDir "$Name.mp4"
    $a = @('-hide_banner', '-nostdin', '-v', 'error', '-y', '-copyts'); foreach ($in in $inputs) { $a += $in }
    $a += @('-/filter_complex', $gfile, '-map', '[vout]', '-map', '[amix]', '-map_metadata', '-1') + $Pre + @('-g', '60', '-pix_fmt', 'yuv420p', '-c:v', 'h264_nvenc', '-preset', 'p5', '-tune', 'hq', '-rc', 'vbr', '-profile:v', 'high', '-b:v', '20765k', '-maxrate', '23879k', '-bufsize', '41530k', '-multipass', 'fullres', '-c:a', 'aac', '-b:a:0', '160k') + $Mid + @('-f', 'mp4', $o)
    $err = & (Join-Path $ff 'ffmpeg.exe') @a 2>&1 | Select-Object -First 3
    $r = [ordered]@{ variant = $Name; ffmpeg_messages = ($err -join ' ') }
    $vp = (& (Join-Path $ff 'ffprobe.exe') -v error -select_streams v:0 -count_packets -count_frames -show_entries stream=nb_read_packets,nb_read_frames,duration,start_time -of csv=p=0 $o) -join ' '
    $ap = (& (Join-Path $ff 'ffprobe.exe') -v error -select_streams a:0 -count_packets -show_entries stream=nb_read_packets,duration,start_time -of csv=p=0 $o) -join ' '
    $v = $vp -split ','; $au = $ap -split ','
    $r.video_start = $v[0]; $r.video_duration = $v[1]; $r.decoded_pictures = [int]$v[2]; $r.video_packets = [int]$v[3]; $r.audio_start = $au[0]; $r.audio_duration = $au[1]
    $r.pictures_hidden = $r.video_packets - $r.decoded_pictures
    # the edit list entries as the demuxer reads them
    $tr = & (Join-Path $ff 'ffmpeg.exe') -v trace -i $o -t 0.01 -f null - 2>&1 | Where-Object { $_ -match 'edit list \d+ - media time' }
    $r.edit_lists = @($tr | ForEach-Object { ($_ -replace '^.*Processing ', '').Trim() })
    $r.file_bytes = (Get-Item -LiteralPath $o).Length
    ($r | ConvertTo-Json -Compress)
}
$base = @('-fps_mode:v', 'passthrough', '-enc_time_base:v', '1:15360', '-video_track_timescale', '15360')
Invoke-MfVariant 'A-historical-pins' $base @()
Invoke-MfVariant 'K-current-no-editlist' $base @('-movflags', '+negative_cts_offsets', '-use_editlist', '0')
# `-r` together with the pass-through mode is refused by FFmpeg ("contradictory"), so the muxer cannot be given the rate that way; the duration of the packets is set instead
Invoke-MfVariant 'S-setts-duration' $base @('-bsf:v', 'setts=duration=512')
Invoke-MfVariant 'T-setts-duration-negcts' $base @('-bsf:v', 'setts=duration=512', '-movflags', '+negative_cts_offsets')
# a stream copy of the encoder's file: the demuxer knows the duration of every sample (the last one from the sample table), the muxer writes a complete edit list
Invoke-MfRemux 'U-remux-of-A' (Join-Path $OutDir 'A-historical-pins.mp4') @()
Invoke-MfRemux 'V-remux-of-A-negcts' (Join-Path $OutDir 'A-historical-pins.mp4') @('-movflags', '+negative_cts_offsets')
