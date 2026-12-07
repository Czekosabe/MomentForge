#requires -Version 7.0
<#
.SYNOPSIS
  Task 019, F1: size / quality / cost of LIMITED hardware-encoder (h264_nvenc) profiles for the video of an exact save or export, on authorised private copies (R01-R05) only.
  Same source segment, same resolution, same frame rate (-fps_mode passthrough), same GOP (-g 60); only the rate-control settings differ. Audio is identical in every profile (all tracks
  are kept by the product) and is therefore NOT part of the byte comparison (video only, -an). Nothing leaves the machine; frames are never shown to a model; the work folder is removed
  at the end after a path check.

  Profiles (registered BEFORE the run):
    current   p5 / hq / vbr / cq 21 / maxrate 40M / bufsize 80M          (the product's exact-save default, `exact.rs`)
    economy   p5 / hq / vbr / cq 25 / maxrate 20M / bufsize 40M          (a candidate lower-quality-ceiling profile)
    source    p5 / hq / vbr / cq 0 / b:v = bitrate of the SOURCE video stream of the segment / maxrate 1.5x / bufsize 3x   (source-characteristic reference)
    copy      stream copy of the same segment (reference for the source's own size; key-frame aligned, so only an approximate size)
  Metrics: video bytes, encode wall time, process CPU time and peak private memory of ffmpeg, mean PSNR (dB), 1st-percentile and minimum frame PSNR, mean SSIM, minimum frame SSIM, frame count
  (must equal the source's), on frames aligned by position (both streams start at the segment start).
  A profile counts as an ACCEPTABLE ECONOMICAL OPTION only if ALL hold against `current` on the same material:
    bytes <= 75 % of current; mean PSNR drop <= 1.5 dB; minimum-frame PSNR drop <= 3 dB; mean SSIM >= 0.985; encode time <= 1.3x current; frame count identical.
  This is a measurement on N materials and a short segment, NOT a general guarantee. GPU utilisation is NOT measured here (no reliable per-process encoder counter) -> `NOT RUN`.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$FfmpegDir, [Parameter(Mandatory)][string]$Out, [Parameter(Mandatory)][string]$Work,
      [Parameter(Mandatory)][string[]]$Sources, [double]$Start = 60, [double]$Seconds = 40)
$ErrorActionPreference = 'Stop'
$Sources = @($Sources | ForEach-Object { $_ -split ';' } | Where-Object { $_ })
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$ff = Join-Path $FfmpegDir 'ffmpeg.exe'
$tmp = Join-Path $Work ('enc-' + (Get-Date -Format 'HHmmss')); New-Item -ItemType Directory -Force -Path $tmp | Out-Null
function Invoke-MfFf([string[]]$A, [string]$Tag) {
    $al = $A | ForEach-Object { if ($_ -match '\s') { "`"$_`"" } else { $_ } }
    $err = Join-Path $tmp "$Tag.err"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $ff -ArgumentList $al -PassThru -WindowStyle Hidden -WorkingDirectory $tmp -RedirectStandardError $err
    $peak = 0.0
    while (-not $p.HasExited) { try { $p.Refresh(); $peak = [math]::Max($peak, $p.PrivateMemorySize64 / 1MB) } catch { }; Start-Sleep -Milliseconds 100 }
    $p.WaitForExit(); $sw.Stop()
    $cpu = try { $p.TotalProcessorTime.TotalSeconds } catch { $null }
    [pscustomobject]@{ rc = $p.ExitCode; sec = [math]::Round($sw.Elapsed.TotalSeconds, 1); cpu_s = $(if ($null -ne $cpu) { [math]::Round($cpu, 1) } else { $null }); peak_private_mib = [math]::Round($peak, 0); err = $err }
}
function Read-MfStats([string]$File, [string]$Key) {
    $v = [System.Collections.Generic.List[double]]::new()
    foreach ($l in [IO.File]::ReadLines($File)) { if ($l -match "$Key`:(\S+)") { $s = $Matches[1]; $v.Add($(if ($s -eq 'inf') { 100.0 } else { [double]::Parse($s, [cultureinfo]::InvariantCulture) })) } }
    ,$v.ToArray()
}
$rows = [System.Collections.Generic.List[object]]::new()
$si = 0
foreach ($src in $Sources) {
    $si++; $mat = "M$si"
    $st = @('-hide_banner', '-nostdin', '-v', 'error', '-y', '-ss', "$Start", '-t', "$Seconds", '-i', $src)
    # source video bitrate of the segment from a stream copy (video only)
    $cp = Join-Path $tmp "$mat-copy.mp4"
    $rc = Invoke-MfFf ($st + @('-map', '0:v:0', '-c', 'copy', '-an', $cp)) "$mat-copy"
    $copyBytes = (Get-Item -LiteralPath $cp).Length; $srcKbps = [int](($copyBytes * 8) / $Seconds / 1000)
    $enc = @('-pix_fmt', 'yuv420p', '-c:v', 'h264_nvenc', '-preset', 'p5', '-tune', 'hq', '-rc', 'vbr', '-profile:v', 'high', '-g', '60')
    $profiles = [ordered]@{
        current = $enc + @('-cq', '21', '-b:v', '0', '-maxrate', '40M', '-bufsize', '80M')
        economy = $enc + @('-cq', '25', '-b:v', '0', '-maxrate', '20M', '-bufsize', '40M')
        source  = $enc + @('-cq', '0', '-b:v', "${srcKbps}k", '-maxrate', "$([int]($srcKbps * 1.5))k", '-bufsize', "$($srcKbps * 3)k")
    }
    $rows.Add([pscustomobject]@{ material = $mat; profile = 'copy'; bytes = $copyBytes; kbps = $srcKbps; sec = $rc.sec })
    foreach ($name in $profiles.Keys) {
        $of = Join-Path $tmp "$mat-$name.mp4"
        $r = Invoke-MfFf ($st + @('-map', '0:v:0', '-an') + $profiles[$name] + @('-fps_mode:v', 'passthrough', $of)) "$mat-$name"
        if ($r.rc -ne 0) { $rows.Add([pscustomobject]@{ material = $mat; profile = $name; error = "encode rc=$($r.rc)" }); continue }
                $pl = "$mat-$name.psnr.log"; $sl = "$mat-$name.ssim.log"   # relative names: the process runs in the work folder (no drive letters inside the filter string)
        $filt = "[0:v]setpts=PTS-STARTPTS,split[a1][a2];[1:v]setpts=PTS-STARTPTS,split[b1][b2];[b1][a1]psnr=stats_file=$pl;[b2][a2]ssim=stats_file=$sl"
        $q = Invoke-MfFf (@('-hide_banner', '-nostdin', '-v', 'error', '-y', '-ss', "$Start", '-t', "$Seconds", '-i', $src, '-i', $of, '-filter_complex', $filt, '-f', 'null', '-')) "$mat-$name-q"
        $psnr = Read-MfStats (Join-Path $tmp $pl) 'psnr_avg'; $ssim = Read-MfStats (Join-Path $tmp $sl) 'All'
        $sorted = @($psnr | Sort-Object)
        $p1 = if ($sorted.Count) { $sorted[[math]::Min($sorted.Count - 1, [int][math]::Floor($sorted.Count * 0.01))] } else { $null }
        $rows.Add([pscustomobject]@{ material = $mat; profile = $name; bytes = (Get-Item -LiteralPath $of).Length; kbps = [int](((Get-Item -LiteralPath $of).Length * 8) / $Seconds / 1000)
            encode_s = $r.sec; cpu_s = $r.cpu_s; peak_private_mib = $r.peak_private_mib; frames = $psnr.Count; qc_rc = $q.rc
            psnr_mean = [math]::Round((($psnr | Measure-Object -Average).Average), 2); psnr_p1 = $p1; psnr_min = [math]::Round((($psnr | Measure-Object -Minimum).Minimum), 2)
            ssim_mean = [math]::Round((($ssim | Measure-Object -Average).Average), 4); ssim_min = [math]::Round((($ssim | Measure-Object -Minimum).Minimum), 4) })
        Write-Host ("{0} {1,-8} {2,10} B {3,6} kbps  enc {4,5}s cpu {5,5}s mem {6} MiB  PSNR mean {7} p1 {8} min {9}  SSIM {10}/{11}  frames {12}" -f $mat, $name, $rows[-1].bytes, $rows[-1].kbps, $r.sec, $r.cpu_s, $r.peak_private_mib, $rows[-1].psnr_mean, $rows[-1].psnr_p1, $rows[-1].psnr_min, $rows[-1].ssim_mean, $rows[-1].ssim_min, $psnr.Count)
    }
}
# verdict per the registered criteria
$verdicts = foreach ($mat in ($rows | Where-Object { $_.profile -eq 'current' }).material) {
    $cur = $rows | Where-Object { $_.material -eq $mat -and $_.profile -eq 'current' }
    foreach ($n in 'economy', 'source') {
        $x = $rows | Where-Object { $_.material -eq $mat -and $_.profile -eq $n }
        if (-not $x -or $x.error) { continue }
        $ok = ($x.bytes -le 0.75 * $cur.bytes) -and (($cur.psnr_mean - $x.psnr_mean) -le 1.5) -and (($cur.psnr_min - $x.psnr_min) -le 3) -and ($x.ssim_mean -ge 0.985) -and ($x.encode_s -le 1.3 * $cur.encode_s) -and ($x.frames -eq $cur.frames)
        [pscustomobject]@{ material = $mat; profile = $n; bytes_vs_current_pct = [math]::Round(100.0 * $x.bytes / $cur.bytes, 1); psnr_mean_drop_db = [math]::Round($cur.psnr_mean - $x.psnr_mean, 2); psnr_min_drop_db = [math]::Round($cur.psnr_min - $x.psnr_min, 2); acceptable_economical_option = $ok }
    }
}
$verdicts | Format-Table -AutoSize | Out-String | Write-Host
[pscustomobject]@{ task = 'task019'; id = 'F1-encode-profiles'; start_s = $Start; seconds = $Seconds; materials = $Sources.Count; gpu_utilisation = 'NOT RUN'; rows = @($rows); verdicts = @($verdicts) } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
$full = (Resolve-Path -LiteralPath $tmp).Path
if ($full.StartsWith((Resolve-Path -LiteralPath $Work).Path) -and (Split-Path -Leaf $full) -like 'enc-*') { Remove-Item -LiteralPath $full -Recurse -Force }
