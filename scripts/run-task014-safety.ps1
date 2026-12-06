#requires -Version 7.0
<#
.SYNOPSIS
  Task 014 file-safety and failure scenarios on the SYNTHETIC corpus: EDIT-21 (collisions and path safety), EDIT-22 (recovery of an own interrupted save),
  EDIT-23 (helper-process crash), EDIT-24 (cancel and release of resources), EDIT-26 (integrity of the originals).
  Runs the real editor flow (mf-edittool exact-save) and kills/cancels/collides it from outside. Criteria (written before the first run):
    - an existing file is never overwritten, a file that appears at the target while the job runs is never overwritten (content compared byte for byte);
    - after every failure (collision, changed source, helper killed, cancel, forbidden name) no unfinished file stays in the output folder, no entry stays in
      the job registry, no ffmpeg process of the job stays alive, and the tool itself ends with a message (exit 1), never a crash;
    - when the application itself is killed during a save, the helper dies with it (job object), an unfinished file and its registry entry remain, `recover`
      reports it and removes it ONLY with --remove-abandoned, never touches a running job's file, a user's file or an unproven file;
    - every original (the corpus and the copies used here) has the same SHA-256 before and after.
  A scenario that did not execute its action cannot pass. Statuses: PASS / FAIL / BLOCKED / NOT RUN. Only own processes (started here) are ever stopped.
#>
[CmdletBinding()]
param([string]$Media = 'perf-results/task013/media', [string]$Json = 'perf-results/task014/scenarios-safety.json', [string]$Only = '.', [string]$EditToolPath = 'target/release/mf-edittool.exe')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
$ffDir = (Get-ChildItem -LiteralPath 'tools/ffmpeg-lgpl' -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
$tool = (Resolve-Path $EditToolPath).Path
$mediaDir = (Resolve-Path $Media).Path
$work = Join-Path ([IO.Path]::GetTempPath()) ("mf-t014-safe-{0}" -f [Guid]::NewGuid().ToString('N').Substring(0, 8))
New-Item -ItemType Directory -Path $work | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
function Add-MfResult([string]$id, [string]$status, [string]$detail) { $results.Add([pscustomobject]@{ id = $id; status = $status; detail = $detail }); Write-Host ("{0,-10} {1,-8} {2}" -f $id, $status, $detail) }
function Get-MfSha([string]$f) { (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash }
function Get-MfFfmpegChildren([int]$parentPid) { @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$parentPid" | Where-Object Name -eq 'ffmpeg.exe') }
function Get-MfAllJobFfmpeg { @(Get-CimInstance Win32_Process -Filter "Name='ffmpeg.exe'" | Where-Object { $_.CommandLine -like '*mf-t014-safe-*' -or $_.CommandLine -like "*$work*" }) }

# ---- the originals under test: the corpus files used here and private copies of the film (which some scenarios deliberately change) ----
$srcFilm = Join-Path $mediaDir 'film5min.mp4'
$origHashes = @{}
foreach ($f in Get-ChildItem -LiteralPath $mediaDir -File | Where-Object { $_.Extension -in '.mp4', '.mkv' }) { $origHashes[$f.FullName] = Get-MfSha $f.FullName }

function New-MfCase([string]$tag) {
    $d = Join-Path $work $tag; New-Item -ItemType Directory -Path $d | Out-Null
    $o = Join-Path $d 'out'; New-Item -ItemType Directory -Path $o | Out-Null
    $r = Join-Path $d 'reg'
    [pscustomobject]@{ dir = $d; out = $o; reg = $r }
}
# starts the tool detached; returns the process and the files holding its output
function Start-MfSave($case, [string]$src, [string[]]$extra, [string[]]$ranges = @('0-60000', '240000-300000')) {
    $a = @('exact-save', '--ffmpeg-dir', $ffDir, '--input', $src, '--out-dir', $case.out, '--registry-dir', $case.reg)
    foreach ($r in $ranges) { $a += @('--range', $r) }
    $a += $extra
    $so = Join-Path $case.dir 'stdout.json'
    $p = Start-Process -FilePath $tool -ArgumentList $a -PassThru -WindowStyle Hidden -RedirectStandardOutput $so -RedirectStandardError (Join-Path $case.dir 'stderr.txt')
    [pscustomobject]@{ proc = $p; stdout = $so }
}
function Wait-MfSave($job, [int]$timeoutSec = 120) {
    if (-not $job.proc.WaitForExit($timeoutSec * 1000)) { try { $job.proc.Kill($true) } catch {}; return [pscustomobject]@{ exit = -999; json = $null; raw = 'timeout' } }
    $raw = if (Test-Path -LiteralPath $job.stdout) { Get-Content -LiteralPath $job.stdout -Raw } else { '' }
    [pscustomobject]@{ exit = $job.proc.ExitCode; json = $(try { $raw | ConvertFrom-Json } catch { $null }); raw = $raw }
}
function Wait-MfPart($case, [string]$namePattern = '*.part', [int]$timeoutSec = 30) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $timeoutSec) { $p = Get-ChildItem -LiteralPath $case.out -Force -Filter $namePattern -ErrorAction SilentlyContinue | Select-Object -First 1; if ($p) { return $p }; Start-Sleep -Milliseconds 100 }
    $null
}
function Get-MfRegistryEntries($case) { if (Test-Path -LiteralPath $case.reg) { @(Get-ChildItem -LiteralPath $case.reg -Force -File) } else { @() } }
function Get-MfOutFiles($case) { @(Get-ChildItem -LiteralPath $case.out -Force | Select-Object -ExpandProperty Name) }
# the common "nothing left behind" post-condition after a failed save
function Test-MfClean($case, [System.Collections.Generic.List[string]]$bad, [string[]]$allowed = @()) {
    $left = @(Get-MfOutFiles $case | Where-Object { $_ -notin $allowed })
    if ($left.Count) { $bad.Add("left in the output folder: $($left -join ', ')") }
    $e = Get-MfRegistryEntries $case; if ($e.Count) { $bad.Add("$($e.Count) registry entr$(if ($e.Count -eq 1) {'y'} else {'ies'}) left") }
    $ff = Get-MfAllJobFfmpeg; if ($ff.Count) { $bad.Add("$($ff.Count) ffmpeg process(es) of the job still alive") }
}
function Invoke-MfScenario([string]$id, [scriptblock]$Body) {
    if ($id -notmatch $Only) { return }
    try { & $Body } catch { Add-MfResult $id 'FAIL' "exception: $($_.Exception.Message)" }
}
$bigRanges = @('0-60000', '240000-300000')

# ---- EDIT-21: collisions and path safety ----
Invoke-MfScenario 'EDIT-21a' {
    $c = New-MfCase 'c21a'; $bad = [System.Collections.Generic.List[string]]::new()
    $taken = Join-Path $c.out 'taken.mp4'; [IO.File]::WriteAllText($taken, 'precious user file'); $h0 = Get-MfSha $taken
    $r = Wait-MfSave (Start-MfSave $c $srcFilm @('--name', 'taken.mp4') @('1000-3000'))
    if ($r.exit -ne 1) { $bad.Add("exit $($r.exit), expected 1") }
    if (-not $r.json -or $r.json.ok -ne $false) { $bad.Add('no failure report') }
    if ((Get-MfSha $taken) -ne $h0) { $bad.Add('the existing file was changed') }
    Test-MfClean $c $bad @('taken.mp4')
    Add-MfResult 'EDIT-21a' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "existing target refused: $($r.json.error)" })
}
Invoke-MfScenario 'EDIT-21b' {
    $c = New-MfCase 'c21b'; $bad = [System.Collections.Generic.List[string]]::new()
    $job = Start-MfSave $c $srcFilm @('--name', 'late.mp4') $bigRanges
    $part = Wait-MfPart $c '.late.mp4.mf-tmp-*.part'
    if (-not $part) { Add-MfResult 'EDIT-21b' 'FAIL' 'the write never started (scenario not executed)'; try { $job.proc.Kill($true) } catch {}; return }
    $late = Join-Path $c.out 'late.mp4'; [IO.File]::WriteAllText($late, 'created by someone else after the write started')   # appears AFTER the check
    $r = Wait-MfSave $job
    if ($r.exit -ne 1) { $bad.Add("exit $($r.exit), expected 1") }
    if ([IO.File]::ReadAllText($late) -ne 'created by someone else after the write started') { $bad.Add('the file created by another process was overwritten') }
    Test-MfClean $c $bad @('late.mp4')
    Add-MfResult 'EDIT-21b' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "late collision refused, other file intact: $($r.json.error)" })
}
Invoke-MfScenario 'EDIT-21c' {
    $c = New-MfCase 'c21c'; $bad = [System.Collections.Generic.List[string]]::new()
    $canary = Join-Path $c.dir 'canary'; New-Item -ItemType Directory -Path $canary | Out-Null; [IO.File]::WriteAllText((Join-Path $canary 'keep.txt'), 'keep')
    $link = Join-Path $c.out 'linked.mp4'
    $null = cmd /c mklink /J "$link" "$canary" 2>&1
    if (-not (Test-Path -LiteralPath $link)) { Add-MfResult 'EDIT-21c' 'BLOCKED' 'cannot create a junction here'; return }
    $r = Wait-MfSave (Start-MfSave $c $srcFilm @('--name', 'linked.mp4') @('1000-3000'))
    if ($r.exit -ne 1) { $bad.Add("exit $($r.exit), expected 1") }
    if (-not (Test-Path -LiteralPath (Join-Path $canary 'keep.txt'))) { $bad.Add('the link target was modified') }
    Test-MfClean $c $bad @('linked.mp4')
    [IO.Directory]::Delete($link)   # removes the junction itself, never its target
    Add-MfResult 'EDIT-21c' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "a link at the target name is refused: $($r.json.error)" })
}
Invoke-MfScenario 'EDIT-21d' {
    $bad = [System.Collections.Generic.List[string]]::new(); $n = 0
    foreach ($name in 'CON.mp4', '..\evil.mp4', 'sub\x.mp4', 'a:b.mp4', 'trailing. ', 'x?.mp4') {
        $c = New-MfCase ("c21d$n"); $n++
        $r = Wait-MfSave (Start-MfSave $c $srcFilm @('--name', $name) @('1000-2000'))
        if ($r.exit -ne 1) { $bad.Add("name '$name': exit $($r.exit), expected 1") }
        Test-MfClean $c $bad
        if (Test-Path -LiteralPath (Join-Path $c.dir 'evil.mp4')) { $bad.Add("name '$name' wrote outside the output folder") }
    }
    Add-MfResult 'EDIT-21d' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { '6 forbidden names refused, nothing written' })
}
Invoke-MfScenario 'EDIT-21e' {
    $c = New-MfCase 'c21e'; $bad = [System.Collections.Generic.List[string]]::new()
    $copy = Join-Path $c.dir 'changing.mp4'; Copy-Item -LiteralPath $srcFilm -Destination $copy
    $job = Start-MfSave $c $copy @('--name', 'out.mp4') $bigRanges
    $part = Wait-MfPart $c '.out.mp4.mf-tmp-*.part'
    if (-not $part) { Add-MfResult 'EDIT-21e' 'FAIL' 'the write never started (scenario not executed)'; try { $job.proc.Kill($true) } catch {}; return }
    $fs = [IO.File]::Open($copy, 'Append', 'Write', 'ReadWrite'); $fs.WriteByte(0); $fs.Close()   # the SOURCE changes while the job runs
    $r = Wait-MfSave $job
    if ($r.exit -ne 1) { $bad.Add("exit $($r.exit), expected 1") }
    if ($r.json -and $r.json.error -notmatch 'chang|zmien|modif') { $bad.Add("error does not say the source changed: $($r.json.error)") }
    Test-MfClean $c $bad
    Add-MfResult 'EDIT-21e' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "source changed during the save: refused, nothing published: $($r.json.error)" })
}
# ---- EDIT-23: the helper crashes ----
Invoke-MfScenario 'EDIT-23a' {
    $c = New-MfCase 'c23a'; $bad = [System.Collections.Generic.List[string]]::new()
    $job = Start-MfSave $c $srcFilm @('--name', 'crash.mp4') $bigRanges
    $part = Wait-MfPart $c '.crash.mp4.mf-tmp-*.part'
    $kids = @(); $sw = [Diagnostics.Stopwatch]::StartNew()
    while (-not $kids.Count -and $sw.Elapsed.TotalSeconds -lt 20) { $kids = Get-MfFfmpegChildren $job.proc.Id; if (-not $kids.Count) { Start-Sleep -Milliseconds 100 } }
    if (-not $part -or -not $kids.Count) { Add-MfResult 'EDIT-23a' 'FAIL' 'the helper never ran (scenario not executed)'; try { $job.proc.Kill($true) } catch {}; return }
    Stop-Process -Id $kids[0].ProcessId -Force   # the encoder/muxer process dies abruptly
    $r = Wait-MfSave $job
    if ($r.exit -ne 1) { $bad.Add("exit $($r.exit), expected 1 (the tool must report, not crash)") }
    if (-not $r.json) { $bad.Add('no JSON report: the tool did not end in an orderly way') }
    Test-MfClean $c $bad
    if (Test-Path -LiteralPath (Join-Path $c.out 'crash.mp4')) { $bad.Add('a (partial) output was published') }
    Add-MfResult 'EDIT-23a' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "helper killed mid-write: orderly failure, nothing left: $(([string]$r.json.error).Substring(0, [math]::Min(110, ([string]$r.json.error).Length)))" })
}
# ---- EDIT-24: cancel ----
Invoke-MfScenario 'EDIT-24' {
    $c = New-MfCase 'c24'; $bad = [System.Collections.Generic.List[string]]::new()
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $job = Start-MfSave $c $srcFilm @('--name', 'cancel.mp4', '--cancel-after-ms', '3000') $bigRanges
    $r = Wait-MfSave $job
    $sw.Stop()
    if ($r.exit -ne 1) { $bad.Add("exit $($r.exit), expected 1") }
    if (-not $r.json -or $r.json.error -notmatch 'cancel|anul|przerw') { $bad.Add("error does not say cancelled: $($r.json.error)") }
    if ($sw.Elapsed.TotalSeconds -gt 9) { $bad.Add("cancel took effect after $([math]::Round($sw.Elapsed.TotalSeconds,1)) s (the job alone takes about 10 s; 3 s + prompt stop expected)") }
    Test-MfClean $c $bad
    Add-MfResult 'EDIT-24' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "cancelled after 3 s, tool ended after $([math]::Round($sw.Elapsed.TotalSeconds,1)) s, helper gone, nothing left" })
}
# ---- EDIT-22: the application is killed during a save; recovery at the next start ----
Invoke-MfScenario 'EDIT-22' {
    $c = New-MfCase 'c22'; $bad = [System.Collections.Generic.List[string]]::new()
    $userFile = Join-Path $c.out 'my own clip.mp4'; [IO.File]::WriteAllText($userFile, 'user data'); $uh = Get-MfSha $userFile
    $stray = Join-Path $c.out 'stray.part'; [IO.File]::WriteAllText($stray, 'not ours'); $sh = Get-MfSha $stray
    $job = Start-MfSave $c $srcFilm @('--name', 'killed.mp4') $bigRanges
    $part = Wait-MfPart $c '.killed.mp4.mf-tmp-*.part'
    $kids = @(); $sw = [Diagnostics.Stopwatch]::StartNew()
    while (-not $kids.Count -and $sw.Elapsed.TotalSeconds -lt 20) { $kids = Get-MfFfmpegChildren $job.proc.Id; if (-not $kids.Count) { Start-Sleep -Milliseconds 100 } }
    if (-not $part -or -not $kids.Count) { Add-MfResult 'EDIT-22' 'FAIL' 'the job never ran (scenario not executed)'; try { $job.proc.Kill($true) } catch {}; return }
    $helperPid = $kids[0].ProcessId; $partPath = $part.FullName
    Start-Sleep -Milliseconds 500
    Stop-Process -Id $job.proc.Id -Force   # the application dies (no cleanup code runs)
    $job.proc.WaitForExit(5000) | Out-Null
    $dead = $false; for ($i = 0; $i -lt 50 -and -not $dead; $i++) { if (-not (Get-Process -Id $helperPid -ErrorAction SilentlyContinue)) { $dead = $true } else { Start-Sleep -Milliseconds 100 } }
    if (-not $dead) { $bad.Add('the helper survived the death of the application (job object did not kill it)'); Stop-Process -Id $helperPid -Force -ErrorAction SilentlyContinue }
    if (-not (Test-Path -LiteralPath $partPath)) { $bad.Add('no unfinished file was left (the scenario did not create the situation)') }
    if ((Get-MfRegistryEntries $c).Count -ne 1) { $bad.Add("expected 1 registry entry, found $((Get-MfRegistryEntries $c).Count)") }
    # a damaged entry and a foreign file must be kept
    [IO.File]::WriteAllText((Join-Path $c.reg 'damaged.mfjob'), 'garbage')
    # (1) report only: nothing removed
    $rep = (& $tool recover --registry-dir $c.reg | Out-String | ConvertFrom-Json)
    $kinds = @($rep.findings | ForEach-Object { $_.kind }) | Sort-Object
    if (($kinds -join ',') -ne 'abandoned,ambiguous') { $bad.Add("findings: $($kinds -join ',') (expected abandoned,ambiguous)") }
    if (-not (Test-Path -LiteralPath $partPath)) { $bad.Add('the file was removed without permission') }
    # (2) a RUNNING job's file must survive a cleanup that is allowed to remove abandoned files
    $c2 = New-MfCase 'c22b'
    $c2reg = $c.reg   # same registry on purpose: the second job is registered next to the abandoned one
    $job2 = Start-MfSave ([pscustomobject]@{ dir = $c2.dir; out = $c2.out; reg = $c2reg }) $srcFilm @('--name', 'running.mp4') $bigRanges
    $part2 = Wait-MfPart $c2 '.running.mp4.mf-tmp-*.part'
    if (-not $part2) { $bad.Add('the second job never started'); }
    else {
        $rep2 = (& $tool recover --registry-dir $c.reg --remove-abandoned | Out-String | ConvertFrom-Json)
        if (-not (Test-Path -LiteralPath $part2.FullName)) { $bad.Add('the file of a RUNNING job was removed') }
        if ($rep2.active -lt 1) { $bad.Add('the running job was not reported as active') }
    }
    $r2 = Wait-MfSave $job2
    if ($r2.exit -ne 0 -or -not (Test-Path -LiteralPath (Join-Path $c2.out 'running.mp4'))) { $bad.Add("the running job did not finish normally (exit $($r2.exit)): $($r2.json.error)") }
    # (3) after the removal: the abandoned file is gone, nothing else was touched
    if (Test-Path -LiteralPath $partPath) { $bad.Add('the abandoned file of the killed application was not removed') }
    if ((Get-MfSha $userFile) -ne $uh) { $bad.Add("the user's file was changed") }
    if ((Get-MfSha $stray) -ne $sh) { $bad.Add('a foreign .part file was changed') }
    if (-not (Test-Path -LiteralPath (Join-Path $c.reg 'damaged.mfjob'))) { $bad.Add('the damaged entry was deleted') }
    if (Test-Path -LiteralPath (Join-Path $c.out 'killed.mp4')) { $bad.Add('the abandoned file was published') }
    Add-MfResult 'EDIT-22' $(if ($bad.Count) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "app killed: helper died, leftover reported, kept without permission, removed with it; running job, user file, foreign .part and damaged entry untouched" })
}
# ---- EDIT-26: originals ----
Invoke-MfScenario 'EDIT-26' {
    $bad = [System.Collections.Generic.List[string]]::new(); $n = 0
    foreach ($k in @($origHashes.Keys)) { $n++; if (-not (Test-Path -LiteralPath $k)) { $bad.Add("missing: $k") } elseif ((Get-MfSha $k) -ne $origHashes[$k]) { $bad.Add("changed: $k") } }
    $strayFiles = @(Get-ChildItem -LiteralPath $mediaDir -Force | Where-Object { $_.Name -like '*.part' -or $_.Name -like '*mf-tmp*' })
    if ($strayFiles.Count) { $bad.Add("unexpected files in the corpus folder: $($strayFiles.Name -join ', ')") }
    Add-MfResult 'EDIT-26' $(if ($bad.Count -or $n -eq 0) { 'FAIL' } else { 'PASS' }) $(if ($bad.Count) { $bad -join ' | ' } else { "$n original file(s) have the same SHA-256 as before this run" })
}

# ---- cleanup of the task-created work folder only ----
$full = (Resolve-Path -LiteralPath $work).Path
if ($full.StartsWith([IO.Path]::GetTempPath().TrimEnd('\')) -and (Split-Path -Leaf $full) -like 'mf-t014-safe-*') {
    # junctions inside were removed by the scenarios; remove any left link itself first, never following it
    Get-ChildItem -LiteralPath $full -Recurse -Force -ErrorAction SilentlyContinue | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint } | ForEach-Object { [IO.Directory]::Delete($_.FullName) }
    Remove-Item -LiteralPath $full -Recurse -Force
}
New-Item -ItemType Directory -Force -Path (Split-Path -Parent (Join-Path $repo $Json)) | Out-Null
($results | ConvertTo-Json -Depth 4) | Set-Content -LiteralPath (Join-Path $repo $Json) -Encoding utf8
$fails = @($results | Where-Object status -ne 'PASS').Count
"SAFETY scenarios: $($results.Count - $fails) PASS, $fails not PASS"
if ($results.Count -eq 0) { 'no scenario ran'; exit 1 }
exit $(if ($fails) { 1 } else { 0 })
