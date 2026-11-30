# Helper functions shared by run-p010-measurements.ps1, quality.ps1 (Q-16) and scripts/test-gates.ps1.
# Pure functions only (no side effects) so that they can be tested deterministically (Task 004, P010R-08 closure).
# Dot-source: . (Join-Path $PSScriptRoot 'measure-lib.ps1')

# Names from $Names that were NOT reported as "test [module::]<name> ... ok" in the cargo-test output.
# "FAILED", "ignored", a longer name that merely starts with the wanted one, or a different module-path suffix do not count.
function Get-MissingNamedTests([string]$Output, [string[]]$Names) {
    @($Names | Where-Object { $Output -notmatch ('(?m)^test (?:\S+::)?' + [regex]::Escape($_) + ' \.\.\. ok\s*$') })
}

# Sum of the "N passed" counts of every "test result: ok." line.
function Get-PassedTestCount([string]$Output) {
    $m = [regex]::Matches($Output, 'test result: ok\. (\d+) passed')
    if ($m.Count -eq 0) { return 0 }
    [int](($m | ForEach-Object { [int]$_.Groups[1].Value } | Measure-Object -Sum).Sum)
}

# Requested scenario ids without any result row. A result id matches a scenario when it equals it or starts with
# "<scenario>@" / "<scenario>#" (H10 produces "H10@1000ms#1" ...).
function Get-UncoveredScenarios([string[]]$Requested, [string[]]$ResultIds) {
    @($Requested | Where-Object {
            $s = $_
            -not @($ResultIds | Where-Object { $_ -eq $s -or $_.StartsWith($s + '@') -or $_.StartsWith($s + '#') }).Count
        })
}

# Recorded binaries ({file, sha256}) that are missing in $BinDir or whose SHA-256 differs from the recorded one.
# An empty/absent list is reported as a single problem: a result that is not bound to binaries proves nothing.
function Get-BinaryBindingProblems($Binaries, [string]$BinDir) {
    $list = @($Binaries | Where-Object { $_ })
    if ($list.Count -eq 0) { return @('result file records no binaries (not bound to a build)') }
    $problems = foreach ($b in $list) {
        $p = Join-Path $BinDir ([string]$b.file)
        if (-not (Test-Path -LiteralPath $p)) { "$($b.file): not present in $BinDir" }
        else {
            $h = (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash
            if ($h -ne [string]$b.sha256) { "$($b.file): recorded $([string]$b.sha256) but current $h" }
        }
    }
    @($problems)
}
