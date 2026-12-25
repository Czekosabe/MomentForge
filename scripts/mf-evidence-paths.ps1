#requires -Version 7.0
# Evidence-path helpers (Task 052): a log or output folder of a new run is NEVER an earlier run's file or folder, and never leaves perf-results.
function Get-MfEvidenceRoot { return (Join-Path (Split-Path -Parent $PSScriptRoot) 'perf-results') }

function Assert-MfUnderEvidence {
    param([Parameter(Mandatory)][string]$Path)
    $root = [IO.Path]::GetFullPath((Get-MfEvidenceRoot)).TrimEnd('\') + '\'
    $full = [IO.Path]::GetFullPath($(if ([IO.Path]::IsPathRooted($Path)) { $Path } else { Join-Path (Split-Path -Parent $PSScriptRoot) $Path }))
    if (-not ($full + '\').StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) { throw "EVIDENCE-PATH-REFUSED: '$Path' is outside perf-results" }
    return $full
}

# Creates a NEW, uniquely named log file path next to an existing folder: <dir>/<stem>-<yyyyMMdd-HHmmss>-<pid>[-n].log; refuses an existing name.
function New-MfRunLogPath {
    param([Parameter(Mandatory)][string]$Dir, [Parameter(Mandatory)][string]$Stem)
    if ($Stem -notmatch '^[A-Za-z0-9._-]{1,60}$' -or $Stem.Contains('..')) { throw "EVIDENCE-PATH-REFUSED: stem '$Stem'" }
    $d = Assert-MfUnderEvidence -Path $Dir
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    $ts = Get-Date -Format 'yyyyMMdd-HHmmss'
    for ($n = 0; $n -lt 1000; $n++) {
        $name = if ($n -eq 0) { "$Stem-$ts-$PID.log" } else { "$Stem-$ts-$PID-$n.log" }
        $p = Join-Path $d $name
        try { $fs = [IO.File]::Open($p, [IO.FileMode]::CreateNew, [IO.FileAccess]::Write, [IO.FileShare]::Read); $fs.Dispose(); return $p } catch [IO.IOException] { continue }
    }
    throw 'EVIDENCE-PATH-REFUSED: no free log name'
}

# Creates a NEW output folder <dir>/<stem>-<yyyyMMdd-HHmmss>-<pid>; existing folders are never reused.
function New-MfRunFolder {
    param([Parameter(Mandatory)][string]$Dir, [Parameter(Mandatory)][string]$Stem)
    if ($Stem -notmatch '^[A-Za-z0-9._-]{1,60}$' -or $Stem.Contains('..')) { throw "EVIDENCE-PATH-REFUSED: stem '$Stem'" }
    $d = Assert-MfUnderEvidence -Path $Dir
    New-Item -ItemType Directory -Force -Path $d | Out-Null
    $ts = Get-Date -Format 'yyyyMMdd-HHmmss'
    for ($n = 0; $n -lt 1000; $n++) {
        $p = Join-Path $d $(if ($n -eq 0) { "$Stem-$ts-$PID" } else { "$Stem-$ts-$PID-$n" })
        try { [IO.Directory]::CreateDirectory($p) | Out-Null; if (@(Get-ChildItem -LiteralPath $p -Force).Count -eq 0 -and -not (Test-Path -LiteralPath (Join-Path $p '.mf-run-owner'))) { Set-Content -LiteralPath (Join-Path $p '.mf-run-owner') -Value "$PID" -NoNewline; return $p } } catch { continue }
    }
    throw 'EVIDENCE-PATH-REFUSED: no free folder name'
}
