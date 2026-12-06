#requires -Version 7.0
<#
.SYNOPSIS
  OUT-RES-01 (Task 017-S): cost of the integrity validation. Runs `mf-edittool export` (encode -> stream-copy rewrite of the MP4 -> validation by a full decode) on a short synthetic film
  with several independent audio tracks and on the 5-minute synthetic film with three tracks, sampling the whole PROCESS TREE of the tool every ~300 ms: private memory, CPU seconds,
  GPU Video Encode / Video Decode engine use, I/O, wall time of each phase (classified by the command line of the child process: encode, rewrite (-c copy), validation (-f null)).
  Then `export-verify` (the validation alone) and the same cancelled after 2 s (time to stop, processes left). Synthetic corpus only (scripts/make-task013-media.ps1).
  Nothing is invented: every number is read from the samples; a value that could not be sampled is reported as null.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$BinDir, [Parameter(Mandatory)][string]$OutDir, [switch]$IncludeHevc, [string]$Root = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$tool = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-edittool.exe'
$ffBin = (Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
$OutDir = (Resolve-Path -LiteralPath $OutDir).Path
$media = Join-Path $Root 'perf-results/task013/media'
function Get-MfResTree([int]$RootPid) {
    $all = @(Get-CimInstance Win32_Process -ErrorAction SilentlyContinue)
    $ids = [System.Collections.Generic.HashSet[int]]::new(); [void]$ids.Add($RootPid)
    $grew = $true
    while ($grew) { $grew = $false; foreach ($p in $all) { if ($ids.Contains([int]$p.ParentProcessId) -and $ids.Add([int]$p.ProcessId)) { $grew = $true } } }
    @($all | Where-Object { $ids.Contains([int]$_.ProcessId) })
}
function Get-MfResClass([string]$Cmd, [string]$Name) {
    if ($Name -like 'mf-edittool*') { return 'tool' }
    if ($Name -like 'mf-mediahelper*') { return 'scan-helper' }
    if ($Cmd -match ' -f null ') { return 'validation' }
    if ($Cmd -match ' -c copy ') { return 'rewrite' }
    if ($Cmd -match 'nvenc|libx264|h264_mf|hevc_mf|-c:v ') { return 'encode' }
    'other'
}
function Invoke-MfResRun([string]$Id, [string[]]$ToolArgs, [int]$KillAfterMs = 0) {
    $out = Join-Path $OutDir "$Id.stdout.txt"; $err = Join-Path $OutDir "$Id.stderr.txt"
    $availBefore = (Get-Counter '\Memory\Available MBytes').CounterSamples[0].CookedValue
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $tool -ArgumentList $ToolArgs -PassThru -WindowStyle Hidden -RedirectStandardOutput $out -RedirectStandardError $err
    $cls = @{}; $peakTotal = 0L; $seenPids = @{}; $samples = 0
    $gpuEnc = [System.Collections.Generic.List[double]]::new(); $gpuDec = [System.Collections.Generic.List[double]]::new()
    while (-not $p.HasExited) {
        $tree = Get-MfResTree $p.Id
        $sum = 0L
        foreach ($t in $tree) {
            $gp = Get-Process -Id $t.ProcessId -ErrorAction SilentlyContinue
            if (-not $gp) { continue }
            $c = Get-MfResClass ([string]$t.CommandLine) ([string]$t.Name)
            $mem = $gp.PrivateMemorySize64; $sum += $mem
            if (-not $cls.ContainsKey($c)) { $cls[$c] = [ordered]@{ first_s = $sw.Elapsed.TotalSeconds; last_s = 0.0; peak_private_mib = 0.0; cpu_s = 0.0; read_mib = 0.0; write_mib = 0.0; pids = @{} } }
            $e = $cls[$c]; $e.last_s = $sw.Elapsed.TotalSeconds; $e.peak_private_mib = [math]::Max($e.peak_private_mib, $mem / 1MB)
            $e.pids[[int]$t.ProcessId] = @{ cpu = $gp.TotalProcessorTime.TotalSeconds; r = [long]$t.ReadTransferCount; w = [long]$t.WriteTransferCount }
            $seenPids[[int]$t.ProcessId] = $true
            if ($c -eq 'encode' -or $c -eq 'validation') {
                try { $s = Get-Counter -Counter "\GPU Engine(pid_$($t.ProcessId)*engtype_VideoEncode)\Utilization Percentage" -ErrorAction Stop; $gpuEnc.Add(($s.CounterSamples | Measure-Object CookedValue -Sum).Sum) } catch { }
                try { $s = Get-Counter -Counter "\GPU Engine(pid_$($t.ProcessId)*engtype_VideoDecode)\Utilization Percentage" -ErrorAction Stop; $gpuDec.Add(($s.CounterSamples | Measure-Object CookedValue -Sum).Sum) } catch { }
            }
        }
        $peakTotal = [math]::Max($peakTotal, $sum); $samples++
        if ($KillAfterMs -gt 0 -and $sw.ElapsedMilliseconds -ge $KillAfterMs) { break }
        Start-Sleep -Milliseconds 200
    }
    $endedBy = 'exited'
    if (-not $p.HasExited) { $endedBy = 'timer'; }
    $wall = $sw.Elapsed.TotalSeconds
    $p.WaitForExit()
    $exitCode = $p.ExitCode
    # resources recovered: time until none of the processes of the tree is alive and the available memory is back near the start
    $rec = [Diagnostics.Stopwatch]::StartNew(); $left = 0
    while ($rec.Elapsed.TotalSeconds -lt 15) { $left = @($seenPids.Keys | Where-Object { Get-Process -Id $_ -ErrorAction SilentlyContinue }).Count; if ($left -eq 0) { break }; Start-Sleep -Milliseconds 100 }
    $availAfter = (Get-Counter '\Memory\Available MBytes').CounterSamples[0].CookedValue
    $phases = [ordered]@{}
    foreach ($k in $cls.Keys) {
        $e = $cls[$k]
        $cpu = 0.0; $r = 0L; $w = 0L; foreach ($v in $e.pids.Values) { $cpu += $v.cpu; $r += $v.r; $w += $v.w }
        $phases[$k] = [ordered]@{ first_seen_s = [math]::Round($e.first_s, 2); last_seen_s = [math]::Round($e.last_s, 2); span_s = [math]::Round($e.last_s - $e.first_s, 2); peak_private_mib = [math]::Round($e.peak_private_mib, 1); cpu_seconds = [math]::Round($cpu, 1); read_mib = [math]::Round($r / 1MB, 1); write_mib = [math]::Round($w / 1MB, 1); processes = $e.pids.Count }
    }
    $json = $null; try { $json = (Get-Content -LiteralPath $out -Raw) | ConvertFrom-Json } catch { }
    [ordered]@{ run = $Id; wall_seconds = [math]::Round($wall, 2); exit_code = $exitCode; ended_by = $endedBy; samples = $samples; peak_private_tree_mib = [math]::Round($peakTotal / 1MB, 1)
        phases = $phases; gpu_video_encode_max_percent = if ($gpuEnc.Count) { [math]::Round(($gpuEnc | Measure-Object -Maximum).Maximum, 1) } else { $null }
        gpu_video_decode_max_percent = if ($gpuDec.Count) { [math]::Round(($gpuDec | Measure-Object -Maximum).Maximum, 1) } else { $null }
        gpu_samples = $gpuEnc.Count; processes_left_after_exit = $left; seconds_until_no_process = [math]::Round($rec.Elapsed.TotalSeconds, 2)
        available_mib_before = [math]::Round($availBefore); available_mib_after = [math]::Round($availAfter)
        ok = $json.ok; error = $json.error; check = $json.check; verify_seconds = $json.verify_seconds; files = @($json.files | ForEach-Object { [ordered]@{ bytes = $_.bytes; frames = $_.frames; audio_ms = $_.audio_duration_ms } }) }
}
$cases = @(
    @{ id = 'short-5tracks'; src = 'film_5tracks.mp4'; name = 'short.mp4'; container = 'mp4'; codec = 'h264' },
    @{ id = 'long-5min-3tracks'; src = 'film5min.mp4'; name = 'long.mp4'; container = 'mp4'; codec = 'h264' }
)
if ($IncludeHevc) { $cases += @{ id = 'long-5min-3tracks-hevc-mkv'; src = 'film5min.mp4'; name = 'long.mkv'; container = 'mkv'; codec = 'hevc' } }
$all = [System.Collections.Generic.List[object]]::new()
foreach ($c in $cases) {
    $src = Join-Path $media $c.src; $d = Join-Path $OutDir $c.id; New-Item -ItemType Directory -Force -Path $d | Out-Null
    $common = @('--ffmpeg-dir', "`"$ffBin`"", '--input', "`"$src`"", '--whole', '--container', $c.container, '--codec', $c.codec, '--resolution', '720', '--fps', '30', '--mode', 'bitrate', '--video-kbps', '5000', '--audio-mode', 'separate', '--audio-kbps', '96')
    $r1 = Invoke-MfResRun "$($c.id)-export" (@('export') + $common + @('--out-dir', "`"$d`"", '--name', $c.name))
    $all.Add($r1); Write-Host (($r1 | ConvertTo-Json -Depth 6 -Compress).Substring(0, [math]::Min(1500, ($r1 | ConvertTo-Json -Depth 6 -Compress).Length)))
    $made = Join-Path $d $c.name
    if (Test-Path -LiteralPath $made) {
        $r2 = Invoke-MfResRun "$($c.id)-verify-only" (@('export-verify') + $common + @('--verify-file', "`"$made`""))
        $all.Add($r2); Write-Host (($r2 | ConvertTo-Json -Depth 6 -Compress).Substring(0, [math]::Min(1200, ($r2 | ConvertTo-Json -Depth 6 -Compress).Length)))
        if ($c.id -like 'long-5min-3tracks') {
            $r3 = Invoke-MfResRun "$($c.id)-verify-cancelled-2s" (@('export-verify') + $common + @('--verify-file', "`"$made`"", '--cancel-after-ms', '2000'))
            $all.Add($r3); Write-Host (($r3 | ConvertTo-Json -Depth 6 -Compress).Substring(0, [math]::Min(1200, ($r3 | ConvertTo-Json -Depth 6 -Compress).Length)))
        }
    }
}
$all | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $OutDir 'summary.json') -Encoding utf8
# the large outputs of this run are removed (own folder, names checked); the numbers stay in summary.json
foreach ($c in $cases) { $d = Join-Path $OutDir $c.id; if ((Test-Path -LiteralPath $d) -and $d.StartsWith($OutDir)) { Get-ChildItem -LiteralPath $d -File | Where-Object { $_.Name -eq $c.name } | Remove-Item -Force } }
