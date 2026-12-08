#requires -Version 7.0
<#
.SYNOPSIS
  Game Discovery cost and stability measurements (Task 025, REQ-PERF-06 subset): CPU, memory, handles and snapshot latency of the polling loop of
  `mf-gamedisc watch`, measured on the OWN process of the tool only (never on other processes of the machine), from a FROZEN binary directory.

.DESCRIPTION
  Criteria (registered here BEFORE the official run; thresholds are budgets for a background loop, not results):
    DISC-IDLE-01   interval 1000 ms, no test windows, -IdleSeconds s : exit 0; mean CPU <= 2 % of one core; handle count end <= start + 3;
                   private bytes: (last sample - sample after 10 s warm-up) <= 2 MiB; snapshot p95 <= 50 ms.
    DISC-STRESS-01 interval 250 ms, -StressSeconds s                 : exit 0; mean CPU <= 8 % of one core; same handle / memory limits.
    DISC-CHURN-01  interval 1000 ms, -ChurnSeconds s of start/stop of short-lived fake game windows (mf-fakewin renamed to <name>.exe, matched by a
                   directory rule created by `mf-gamedisc rules add`; some end by themselves, some are killed early): every spawned fake (matched by process id) produces exactly
                   one Started and one Ended event (both seen), no fake process is left running, handle / memory limits as above.
  Not measured here (and reported as such): the effect on the frame rate of a running game (no game is started; REQ-PERF-06), GPU use (the tool uses no
  graphics API; N/A), disk use beyond the start/end I/O byte counters of the tool's own process.
  Status per criterion: PASS / FAIL. The JSON result is never overwritten.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$BinDir,
    [Parameter(Mandatory)][string]$Generation,
    [Parameter(Mandatory)][string]$Out,
    [int]$IdleSeconds = 120,
    [int]$StressSeconds = 60,
    [int]$ChurnSeconds = 180,
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
Set-Location $Repo
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
$bin = (Resolve-Path -LiteralPath $BinDir).Path
$tool = Join-Path $bin 'mf-gamedisc.exe'
$fake = Join-Path $bin 'mf-fakewin.exe'
foreach ($f in $tool, $fake) { if (-not (Test-Path -LiteralPath $f)) { throw "missing $f" } }
$work = Join-Path $Repo ("perf-results/task025/out/$Generation-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$cores = [Environment]::ProcessorCount

function Get-MfIoBytes([int]$ProcId) {
    $c = Get-CimInstance Win32_Process -Filter "ProcessId=$ProcId" -ErrorAction SilentlyContinue
    if ($c) { [pscustomobject]@{ read = [int64]$c.ReadTransferCount; write = [int64]$c.WriteTransferCount } } else { $null }
}

# Runs `mf-gamedisc watch` and samples ITS process every second; $Driver (optional) is called in the loop with the elapsed seconds.
function Invoke-MfWatch([string]$Label, [int]$Seconds, [int]$IntervalMs, [string]$RulesFile, [scriptblock]$Driver) {
    $so = Join-Path $work "$Label.out.jsonl"
    $args2 = @('watch', '--seconds', "$Seconds", '--interval-ms', "$IntervalMs", '--json', '--rules', "`"$RulesFile`"")
    $p = Start-Process -FilePath $tool -ArgumentList $args2 -NoNewWindow -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
    $samples = New-Object System.Collections.Generic.List[object]
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $io0 = Get-MfIoBytes $p.Id
    $cpu0 = $null; $t0 = $null
    while (-not $p.HasExited) {
        $q = Get-Process -Id $p.Id -ErrorAction SilentlyContinue
        if ($q) {
            if ($null -eq $cpu0) { $cpu0 = $q.TotalProcessorTime.TotalSeconds; $t0 = $sw.Elapsed.TotalSeconds }
            $samples.Add([pscustomobject]@{ t = $sw.Elapsed.TotalSeconds; ws = $q.WorkingSet64; priv = $q.PrivateMemorySize64; handles = $q.HandleCount; threads = $q.Threads.Count; cpu = $q.TotalProcessorTime.TotalSeconds })
        }
        if ($Driver) { & $Driver $sw.Elapsed.TotalSeconds }
        Start-Sleep -Milliseconds 1000
    }
    $p.WaitForExit()
    $io1 = $null   # the process is gone: the I/O counters were read at the start only (reported as the start value; see 'io_note')
    $lines = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue)
    $summary = $null; $events = @()
    foreach ($l in $lines) { try { $j = $l | ConvertFrom-Json } catch { continue }; if ($j.PSObject.Properties.Name -contains 'summary') { $summary = $j.summary } elseif ($j.PSObject.Properties.Name -contains 'event') { $events += $j } }
    $first = $samples | Where-Object { $_.t -ge 10 } | Select-Object -First 1
    $last = $samples | Select-Object -Last 1
    $start = $samples | Select-Object -First 1
    $wall = if ($last -and $start) { $last.t - $start.t } else { 0 }
    $cpuPct = if ($wall -gt 0) { 100.0 * ($last.cpu - $start.cpu) / $wall } else { $null }
    [pscustomobject]@{
        label = $Label; exit = $p.ExitCode; seconds = $Seconds; interval_ms = $IntervalMs; samples = $samples.Count
        cpu_percent_of_one_core = $cpuPct; cpu_percent_of_machine = if ($null -ne $cpuPct) { $cpuPct / $cores } else { $null }
        cpu_seconds_total = if ($last) { $last.cpu } else { $null }
        handles_start = $start.handles; handles_end = $last.handles; handles_max = ($samples | Measure-Object handles -Maximum).Maximum
        threads_max = ($samples | Measure-Object threads -Maximum).Maximum
        ws_start_mib = [math]::Round($start.ws / 1MB, 2); ws_peak_mib = [math]::Round((($samples | Measure-Object ws -Maximum).Maximum) / 1MB, 2)
        priv_warm_mib = if ($first) { [math]::Round($first.priv / 1MB, 2) } else { $null }; priv_end_mib = [math]::Round($last.priv / 1MB, 2)
        priv_growth_after_warmup_mib = if ($first) { [math]::Round(($last.priv - $first.priv) / 1MB, 2) } else { $null }
        priv_peak_mib = [math]::Round((($samples | Measure-Object priv -Maximum).Maximum) / 1MB, 2)
        summary = $summary; events = $events
        io_start = $io0; io_note = 'process-lifetime I/O counters are read at start only; the tool writes no file during watch'
    }
}

function Add-MfVerdict($List, [string]$Id, [bool]$Ok, [string]$Detail) { $List.Add([pscustomobject]@{ id = $Id; status = $(if ($Ok) { 'PASS' } else { 'FAIL' }); detail = $Detail }) }
$verdicts = New-Object System.Collections.Generic.List[object]
$emptyRules = Join-Path $work 'empty-rules.mfr'   # a missing file = no rules

# ---- IDLE ----------------------------------------------------------------------------------------------------------------------------------
$idle = Invoke-MfWatch 'idle' $IdleSeconds 1000 $emptyRules $null
Add-MfVerdict $verdicts 'DISC-IDLE-01/exit' ($idle.exit -eq 0) "exit $($idle.exit)"
Add-MfVerdict $verdicts 'DISC-IDLE-01/cpu' ($idle.cpu_percent_of_one_core -le 2.0) ("{0:N2} % of one core" -f $idle.cpu_percent_of_one_core)
Add-MfVerdict $verdicts 'DISC-IDLE-01/handles' ($idle.handles_end -le $idle.handles_start + 3) "$($idle.handles_start) -> $($idle.handles_end)"
Add-MfVerdict $verdicts 'DISC-IDLE-01/memory' ($idle.priv_growth_after_warmup_mib -le 2.0) "private bytes growth after warm-up $($idle.priv_growth_after_warmup_mib) MiB"
Add-MfVerdict $verdicts 'DISC-IDLE-01/latency' ($idle.summary.snapshot_ms.p95 -le 50) "snapshot mean/p95/max $($idle.summary.snapshot_ms.mean)/$($idle.summary.snapshot_ms.p95)/$($idle.summary.snapshot_ms.max) ms"

# ---- STRESS --------------------------------------------------------------------------------------------------------------------------------
$stress = Invoke-MfWatch 'stress' $StressSeconds 250 $emptyRules $null
Add-MfVerdict $verdicts 'DISC-STRESS-01/exit' ($stress.exit -eq 0) "exit $($stress.exit)"
Add-MfVerdict $verdicts 'DISC-STRESS-01/cpu' ($stress.cpu_percent_of_one_core -le 8.0) ("{0:N2} % of one core" -f $stress.cpu_percent_of_one_core)
Add-MfVerdict $verdicts 'DISC-STRESS-01/handles' ($stress.handles_end -le $stress.handles_start + 3) "$($stress.handles_start) -> $($stress.handles_end)"
Add-MfVerdict $verdicts 'DISC-STRESS-01/memory' ($stress.priv_growth_after_warmup_mib -le 2.0) "private bytes growth after warm-up $($stress.priv_growth_after_warmup_mib) MiB"

# ---- CHURN ---------------------------------------------------------------------------------------------------------------------------------
$fakeDir = Join-Path $work 'fakes'
New-Item -ItemType Directory -Force -Path $fakeDir | Out-Null
$churnRules = Join-Path $work 'churn-rules.mfr'
& $tool rules add --rules $churnRules --dir $fakeDir --policy auto --label churn | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'could not create the churn rule' }
$spawned = New-Object System.Collections.Generic.List[object]
$script:nextSpawn = 2.0
$driver = {
    param([double]$t)
    if ($t -ge $script:nextSpawn -and $t -lt $ChurnSeconds) {
        $n = $spawned.Count
        $exe = Join-Path $fakeDir "churngame$n.exe"
        Copy-Item -LiteralPath $fake -Destination $exe
        $life = 12
        $px = 30 + ($n % 5) * 30
        $fp = Start-Process -FilePath $exe -ArgumentList @('--class', "ChurnCls$n", '--title', "Churn $n", '--seconds', "$life", '--x', "$px", '--y', '400', '--w', '400', '--h', '240') -PassThru -RedirectStandardOutput (Join-Path $work "fake$n.out")
        $spawned.Add([pscustomobject]@{ n = $n; pid = $fp.Id; exe = "churngame$n.exe"; proc = $fp; at = $t; kill_at = $(if ($n % 3 -eq 2) { $t + 6 } else { $null }) })
        $script:nextSpawn = $t + 7.0
    }
    foreach ($s in $spawned) { if ($s.kill_at -and $t -ge $s.kill_at -and -not $s.proc.HasExited) { Stop-Process -Id $s.pid -Force -ErrorAction SilentlyContinue } }
}
$churn = Invoke-MfWatch 'churn' ($ChurnSeconds + 25) 1000 $churnRules $driver
Start-Sleep -Seconds 1
$left = @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $_.ProcessName -like 'churngame*' }).Count
# events are matched to the spawned fakes by PROCESS ID (the event detail starts with "<pid>@<creation time>"; the display name is the rule label, not the file name)
$fakePids = @($spawned | ForEach-Object { [int]$_.pid })
function Get-MfEventPid($e) { if ($e.detail -match '^(\d+)@') { [int]$Matches[1] } else { -1 } }
$startedFake = 0; $endedFake = 0; $endedExit = 0
foreach ($fp in $fakePids) {
    $st = @($churn.events | Where-Object { $_.event -eq 'started' -and (Get-MfEventPid $_) -eq $fp }).Count
    $en = @($churn.events | Where-Object { $_.event -eq 'ended' -and (Get-MfEventPid $_) -eq $fp })
    if ($st -eq 1) { $startedFake++ }
    if ($en.Count -eq 1) { $endedFake++; if ($en[0].detail -match 'reason=ProcessExited') { $endedExit++ } }
}
$foreign = @($churn.events | Where-Object { $_.event -in 'started', 'ended' -and $fakePids -notcontains (Get-MfEventPid $_) }).Count
Add-MfVerdict $verdicts 'DISC-CHURN-01/exit' ($churn.exit -eq 0) "exit $($churn.exit)"
Add-MfVerdict $verdicts 'DISC-CHURN-01/started' ($startedFake -eq $spawned.Count) "spawned $($spawned.Count), Started events for fakes $startedFake"
Add-MfVerdict $verdicts 'DISC-CHURN-01/ended' ($endedFake -eq $spawned.Count -and $endedExit -eq $spawned.Count) "Ended events for fakes $endedFake (ProcessExited $endedExit)"
Add-MfVerdict $verdicts 'DISC-CHURN-01/no-leftover' ($left -eq 0) "fake processes still running: $left"
Add-MfVerdict $verdicts 'DISC-CHURN-01/handles' ($churn.handles_end -le $churn.handles_start + 3) "$($churn.handles_start) -> $($churn.handles_end)"
Add-MfVerdict $verdicts 'DISC-CHURN-01/memory' ($churn.priv_growth_after_warmup_mib -le 2.0) "private bytes growth after warm-up $($churn.priv_growth_after_warmup_mib) MiB"

# cleanup: only the folder created by this script (path checked), after every fake exited
if ($left -eq 0 -and $fakeDir.StartsWith((Join-Path $Repo 'perf-results/task025/out')) -and (Split-Path -Leaf $fakeDir) -eq 'fakes') {
    Get-ChildItem -LiteralPath $fakeDir -File -Filter 'churngame*.exe' | Remove-Item -Force
}
$result = [pscustomobject]@{
    generation = $Generation; task = 'task025'; machine_cores = $cores; started = (Get-Date).ToString('o')
    criteria_registered_in = 'scripts/measure-task025-discovery.ps1 (header)'
    not_measured = @('effect on the frame rate / 1% low of a running game (no game was started)', 'GPU use (no graphics API in the tool; N/A)')
    idle = $idle; stress = $stress; churn = $churn; spawned = @($spawned | ForEach-Object { [pscustomobject]@{ n = $_.n; pid = $_.pid; exe = $_.exe; kill = [bool]$_.kill_at } }); foreign_events = $foreign
    verdicts = $verdicts
}
$result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $Out -Encoding utf8
$verdicts | Format-Table id, status, detail -AutoSize -Wrap | Out-String | Write-Host
$bad = @($verdicts | Where-Object { $_.status -ne 'PASS' }).Count
Write-Host "DISC measurements: $($verdicts.Count) criteria, $bad FAIL"
exit $(if ($bad) { 1 } else { 0 })
