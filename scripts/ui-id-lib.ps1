#requires -Version 7.0
<#
.SYNOPSIS
  Language-independent UI Automation helpers for the maintained UI measurement scripts (Task 037, L-262; D-262): controls are FOUND only by their stable
  accessibility ids `mf.*` (UI Automation AutomationId, ADR 0069), never by the text they show. The few states that the product shows only as text (the
  recording state, the availability of a list entry, a refusal reason) are INTERPRETED through the translation resources of the language the running
  window really uses (`crates/localization/locales/<lang>.lang`; the language is read from the `language` event of the window's own event log): a pattern
  is built from the resource text of a key, never from a fixed Polish or English sentence. Patterns only (Invoke / SelectionItem / Toggle) - never a mouse
  or keyboard event. Dot-sourced by scripts/measure-ui-*.ps1; it reads no other process and changes nothing.
#>
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes

function Find-MfUiId($Root, [string]$Id) {
    if (-not $Root) { return $null }
    $c = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::AutomationIdProperty), $Id
    try { $Root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $c) } catch { $null }
}
function Get-MfUiIdPrefix($Root, [string]$Prefix) {
    if (-not $Root) { return @() }
    $all = try { @($Root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)) } catch { @() }
    # the tree changes while the program draws: an element can vanish between listing and reading it
    @($all | Where-Object { try { "$($_.Current.AutomationId)".StartsWith($Prefix, [StringComparison]::Ordinal) } catch { $false } })
}
function Wait-MfUiId($Root, [string]$Id, [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfUiId $Root $Id; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }
    $null
}
function Get-MfUiIdName($Root, [string]$Id) { $e = Find-MfUiId $Root $Id; if ($e) { try { "$($e.Current.Name)" } catch { '' } } else { '' } }
function Get-MfUiIdEnabled($Root, [string]$Id) { $e = Find-MfUiId $Root $Id; if ($e) { try { [bool]$e.Current.IsEnabled } catch { $null } } else { $null } }
function Get-MfUiIdToggle($Root, [string]$Id) {
    $e = Find-MfUiId $Root $Id; $pat = $null
    if ($e) { try { if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { return "$($pat.Current.ToggleState)" } } catch { return '' } }
    ''
}
function Invoke-MfUiElement($e) {
    if (-not $e) { return $false }
    $pat = $null
    try {
        if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); return $true }
        if ($e.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) { $pat.Select(); return $true }
        if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $pat.Toggle(); return $true }
    } catch { Write-Verbose "pattern call failed: $($_.Exception.Message)" }
    $false
}
# a control by its id; a pattern call can fail while the program redraws (the node was replaced): up to 5 tries, never a click
function Invoke-MfUiId($Root, [string]$Id) {
    for ($k = 0; $k -lt 5; $k++) { if (Invoke-MfUiElement (Find-MfUiId $Root $Id)) { return $true }; Start-Sleep -Milliseconds 250 }
    $false
}
# the main window of a process: the top-level element of the process that has an accessibility tree (the app's root carries the title; winit's hidden
# event-target window has no tree). Found by the process id and by a tree that contains the stable navigation id - not by the translated title.
function Get-MfUiAppRoot([int]$ProcessId, [string]$ProbeId = 'mf.nav.hotkeys') {
    $cond = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::ProcessIdProperty), $ProcessId
    foreach ($e in @([System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond))) {
        if (Find-MfUiId $e $ProbeId) { return $e }
    }
    $null
}

# --- translation resources: key -> raw text of one language (the same files the product embeds)
function Get-MfLangTable([string]$Repo, [string]$Lang) {
    $f = Join-Path $Repo "crates/localization/locales/$Lang.lang"
    if (-not (Test-Path -LiteralPath $f)) { throw "no translation resource for the language '$Lang'" }
    $t = @{}
    foreach ($l in [IO.File]::ReadAllLines($f, [Text.Encoding]::UTF8)) {
        # the same reading as the product (crates/localization/src/catalog.rs): trimmed line, split at the first '=', key and text trimmed
        $line = $l.Trim()
        if ($line -eq '' -or $line.StartsWith('#')) { continue }
        $i = $line.IndexOf('=')
        if ($i -gt 0) { $t[$line.Substring(0, $i).Trim()] = $line.Substring($i + 1).Trim() }
    }
    $t
}
# a -like pattern for the text of a key: wildcard characters of the text are escaped, {{ and }} are literal braces, each {name} becomes the sub-pattern
# given for it in $Sub (already a pattern) or '*'. A missing key is an error (a test never silently matches nothing).
function Get-MfLangLike($Table, [string]$Key, [hashtable]$Sub = @{}) {
    if (-not $Table.ContainsKey($Key)) { throw "translation key '$Key' not found" }
    # escapes of the resource format: \ is a backslash, \n a line break (a sentinel keeps \n apart from \n)
    $raw = $Table[$Key].Replace('\', [string][char]1).Replace('\n', "`n").Replace([string][char]1, '\')
    $sb = New-Object System.Text.StringBuilder
    $i = 0
    while ($i -lt $raw.Length) {
        $ch = $raw[$i]
        if ($ch -eq '{' -and $i + 1 -lt $raw.Length -and $raw[$i + 1] -eq '{') { [void]$sb.Append('{'); $i += 2; continue }
        if ($ch -eq '}' -and $i + 1 -lt $raw.Length -and $raw[$i + 1] -eq '}') { [void]$sb.Append('}'); $i += 2; continue }
        if ($ch -eq '{') {
            $j = $raw.IndexOf('}', $i)
            if ($j -lt 0) { throw "translation key '$Key': unclosed placeholder" }
            $name = $raw.Substring($i + 1, $j - $i - 1)
            [void]$sb.Append($(if ($Sub.ContainsKey($name)) { $Sub[$name] } else { '*' }))
            $i = $j + 1; continue
        }
        if ($ch -in '[', ']', '*', '?', '`') { [void]$sb.Append('`') }
        [void]$sb.Append($ch); $i++
    }
    $sb.ToString()
}
# the interface language the running window really uses: the `lang` of its start `language` event (ADR 0069), '' when not (yet) logged
function Get-MfUiLanguage([string]$EventLog, [double]$Seconds = 10) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.Elapsed.TotalSeconds -lt $Seconds) {
        if (Test-Path -LiteralPath $EventLog) {
            foreach ($l in @(Get-Content -LiteralPath $EventLog -ErrorAction SilentlyContinue)) {
                if (-not $l.StartsWith('{')) { continue }
                $e = try { $l | ConvertFrom-Json } catch { $null }
                if ($e -and $e.event -eq 'language' -and $e.origin -eq 'start') { return "$($e.lang)" }
            }
        }
        Start-Sleep -Milliseconds 100
    }
    ''
}
