#requires -Version 7.0
<#
.SYNOPSIS
  L-135 diagnostics (Task 019): the SIMULTANEOUS private-memory peak of the process tree of one export, sampled while it runs.
  Registered BEFORE the official runs (the criteria below are fixed):
    - sample every 150 ms: PrivateMemorySize64 and WorkingSet64 of `mf-edittool` (the driver) and of its child `mf-mediahelper` (found by parent pid),
      plus the size of the growing output file (temp or published) to tell the writing phase from the verification phase;
    - the tree peak is the maximum over time of the SUM of the processes alive at that instant (not the sum of separate peaks);
    - the report states, per process, the peak and the time of the peak, the tree peak, and the memory just before the process exits;
    - nothing is deleted except the output directory this script created (path checked); the source is read only.
  Compared runs must use the SAME source, ranges and settings; a "before/after" claim is made only when the arguments are identical.
.PARAMETER Edit        mf-edittool.exe of the frozen generation
.PARAMETER Input       the (private copy of the) recording
.PARAMETER ExportArgsText  arguments after `export --input <file>` separated by ';' (ranges, mode, limit, ...)
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Edit,
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$FfmpegDir,
    [Parameter(Mandatory)][string]$Out,
    [Parameter(Mandatory)][string]$Work,
    [string]$ExportArgsText = '',
    [string]$Label = 'run',
    [int]$IntervalMs = 150
)
$ErrorActionPreference = 'Stop'
$ExportArgs = @($ExportArgsText -split ';' | Where-Object { $_ })   # one string, arguments separated by ';' (pwsh -File cannot pass arrays)
if (Test-Path -LiteralPath $Out) { throw "result file exists, never overwritten: $Out" }
$runDir = Join-Path $Work ("exp-" + $Label + '-' + (Get-Date -Format 'HHmmss'))
New-Item -ItemType Directory -Force -Path $runDir | Out-Null
$stdout = Join-Path $runDir 'stdout.json'
$argList = @('export', '--input', "`"$Source`"") + @($ExportArgs | ForEach-Object { if ($_ -match '\s') { "`"$_`"" } else { $_ } }) + @('--out-dir', "`"$runDir`"", '--name', 'out', '--ffmpeg-dir', "`"$FfmpegDir`"")
$sw = [Diagnostics.Stopwatch]::StartNew()
$p = Start-Process -FilePath $Edit -ArgumentList $argList -PassThru -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError (Join-Path $runDir 'stderr.txt')
$samples = [System.Collections.Generic.List[object]]::new()
$peak = @{}
while (-not $p.HasExited) {
    $t = $sw.Elapsed.TotalSeconds
    # every descendant of the driver (the helper, and the FFmpeg processes the helper starts), found by walking the parent links
    $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name -ErrorAction SilentlyContinue)
    $ids = [System.Collections.Generic.HashSet[uint32]]::new(); [void]$ids.Add([uint32]$p.Id)
    do { $before = $ids.Count; foreach ($c in $all) { if ($ids.Contains([uint32]$c.ParentProcessId) -and $c.ProcessId -ne $p.Id) { [void]$ids.Add([uint32]$c.ProcessId) } } } while ($ids.Count -ne $before)
    $kids = @($all | Where-Object { $ids.Contains([uint32]$_.ProcessId) -and $_.ProcessId -ne $p.Id })
    $row = [ordered]@{ t = [math]::Round($t, 2) }
    $sum = 0.0
    $procs = @($p) + @($kids | ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue })
    foreach ($q in $procs) {
        if (-not $q) { continue }
        try { $k = [string]$q.ProcessName; $q.Refresh(); $pm = [math]::Round($q.PrivateMemorySize64 / 1MB, 1); $ws = [math]::Round($q.WorkingSet64 / 1MB, 1) } catch { continue }
        if (-not $k) { continue }
        $row["${k}_$($q.Id)_private_mib"] = $pm
        $sum += $pm
        $kk = "$k"; if (-not $peak.ContainsKey($kk) -or $pm -gt $peak[$kk].mib) { $peak[$kk] = @{ mib = $pm; t = [math]::Round($t, 2) } }
    }
    $row['tree_private_mib'] = [math]::Round($sum, 1)
    $f = Get-ChildItem -LiteralPath $runDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -notin 'stdout.json', 'stderr.txt' } | Sort-Object Length -Descending | Select-Object -First 1
    $row['output_bytes'] = if ($f) { $f.Length } else { 0 }
    $samples.Add([pscustomobject]$row)
    Start-Sleep -Milliseconds $IntervalMs
}
$sw.Stop(); $p.WaitForExit()
$rc = $p.ExitCode
$treePeak = ($samples | Measure-Object -Property tree_private_mib -Maximum).Maximum
$treeAt = ($samples | Where-Object { $_.tree_private_mib -eq $treePeak } | Select-Object -First 1).t
$outFile = Get-ChildItem -LiteralPath $runDir -File | Where-Object { $_.Name -notin 'stdout.json', 'stderr.txt' } | Select-Object -First 1
$json = $null; try { $json = (Get-Content -LiteralPath $stdout -Raw | ConvertFrom-Json -Depth 30) } catch { }
$helperSeen = @($samples | Where-Object { @($_.PSObject.Properties.Name | Where-Object { $_ -like 'mf-mediahelper_*' }).Count -gt 0 }).Count
$res = [pscustomobject]@{
    task = 'task019'; id = 'L135-export-memory'; label = $Label; exit_code = $rc; seconds = [math]::Round($sw.Elapsed.TotalSeconds, 1)
    args = $ExportArgs; samples = $samples.Count; helper_samples = $helperSeen
    per_process_peak = $peak; tree_peak_private_mib = $treePeak; tree_peak_at_s = $treeAt
    output_bytes = $(if ($outFile) { $outFile.Length } else { 0 }); result_json_has_error = $(if ($json) { [bool]($json.PSObject.Properties.Name -contains 'refused') } else { $null })
    curve = @($samples | Where-Object { $_.t -is [double] } | ForEach-Object { $_ } | Select-Object -Property t, tree_private_mib, output_bytes)
}
$res | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8
Write-Host ("{0}: rc={1} {2}s tree peak {3} MiB at {4}s; per process: {5}" -f $Label, $rc, $res.seconds, $treePeak, $treeAt, (($peak.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value.mib) MiB@$($_.Value.t)s" }) -join ', '))
# only the folder this script created is removed (path and prefix checked)
$full = (Resolve-Path -LiteralPath $runDir).Path
if ($full.StartsWith((Resolve-Path -LiteralPath $Work).Path) -and (Split-Path -Leaf $full) -like 'exp-*') { Remove-Item -LiteralPath $full -Recurse -Force }
