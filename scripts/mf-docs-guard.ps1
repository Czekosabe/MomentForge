#requires -Version 7.0
<#
.SYNOPSIS
  DOC-09 (Task 024 remediation, review R-10/R-11): consistency guard of docs/PROJECT_STATE.md - the defects the earlier rules did not see: a paragraph that was
  overwritten in the middle (a broken bold span followed by punctuation that belongs to another sentence) and a status row that still names the previous task.
.DESCRIPTION
  Test-MfStateConsistency -Text <PROJECT_STATE.md content> returns the problems found (nothing = consistent):
    * a bold span that closes and is followed by SPACE and stray punctuation ("** ,"; "**;" and "**," without a space are normal markdown): the signature of text spliced into the middle of a paragraph;
    * the line "**Ostatnia aktualizacja:**" must name a task, and the row "| Ostatnie zako*czone zadanie |" must name THE SAME (newest) task as "**Task NNN**".
  Used by scripts/check-docs.ps1 (rule DOC-09) and tested with negative cases (DG-1..DG-4) by scripts/test-gates.ps1.
#>
function Test-MfStateConsistency {
    param([AllowEmptyString()][string]$Text)
    $problems = New-Object System.Collections.Generic.List[string]
    if ([string]::IsNullOrWhiteSpace($Text)) { $problems.Add('PROJECT_STATE.md is empty'); return @($problems) }
    $lines = $Text -split "`r?`n"
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $m = [regex]::Match($lines[$i], '\*\*[ \t]+[,;]\s')
        if ($m.Success) { $problems.Add("line $($i + 1): a bold span is followed by stray punctuation ('$($lines[$i].Substring([Math]::Max(0, $m.Index - 30), [Math]::Min(60, $lines[$i].Length - [Math]::Max(0, $m.Index - 30))))'): text was spliced into the middle of a paragraph") }
    }
    # an odd number of bold markers (outside code spans) in a line means a broken span
    for ($i = 0; $i -lt $lines.Count; $i++) {
        $plain = [regex]::Replace($lines[$i], '`[^`]*`', '')
        if (([regex]::Matches($plain, '\*\*')).Count % 2 -eq 1) { $problems.Add("line $($i + 1): an odd number of bold markers (a broken span)") }
    }
    $upd = @($lines | Where-Object { $_ -match '^\*\*Ostatnia aktualizacja:\*\*' } | Select-Object -First 1)
    $row = @($lines | Where-Object { $_ -match '^\|\s*Ostatnie zako\S*czone zadanie\s*\|' } | Select-Object -First 1)
    if ($upd.Count -eq 0) { $problems.Add('the line "Ostatnia aktualizacja" is missing') }
    elseif ($row.Count -eq 0) { $problems.Add('the row "Ostatnie zakonczone zadanie" is missing') }
    else {
        $um = [regex]::Match($upd[0], '\*\*Task (\d+)')
        if (-not $um.Success) { $um = [regex]::Match($upd[0], 'Task (\d+)') }
        if (-not $um.Success) { $problems.Add('the line "Ostatnia aktualizacja" names no task') }
        else {
            $rm = [regex]::Match($row[0], '\*\*Task (\d+)')
            if (-not $rm.Success) { $problems.Add('the row "Ostatnie zakonczone zadanie" names no task in bold') }
            elseif (-not ($Text -match ("(?m)^\*\*Task " + $um.Groups[1].Value + " \("))) { $problems.Add("no paragraph '**Task $($um.Groups[1].Value) (…' exists for the task named in the last update") }
            elseif ($rm.Groups[1].Value -ne $um.Groups[1].Value) { $problems.Add("the row 'Ostatnie zakonczone zadanie' names Task $($rm.Groups[1].Value) but the last update names Task $($um.Groups[1].Value)") }
        }
    }
    @($problems)
}
