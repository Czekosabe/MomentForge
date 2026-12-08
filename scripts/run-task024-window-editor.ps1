#requires -Version 7.0
<#
.SYNOPSIS
  Task 024 (review remediation, section 6): REAL-WINDOW scenarios of the editor flow and of the smart-collection rule editor (mf-library window), guarded
  (scripts/ui-guard-lib.ps1), synthetic media only. Needs a program folder whose mf-artifacts.txt matches its binaries (-BinDir; see docs of the phase report).
.DESCRIPTION
  Scenario Exact (HEVC-EXACT-R + HEVC-SAVE-W): in the real range editor an HEVC clip gets one range; "dokładny zapis" (exact save, H.264 + AAC) must be REFUSED with a
  message that names the reason and publishes NO file (the directory listing is identical before and after, the source hash is unchanged); the control "szybki zapis"
  (copy) of the same range must publish exactly one file that decodes and contains HEVC (the same flow, so the refusal is not a broken flow).
  Scenario Rule (L-165): in the real rule editor a smart collection with the condition "Rozmiar (MiB) < 7.3" is created, counted, saved; reopened ("Edytuj regułę…") the
  value is exactly 7.3; edited to 12.34 and saved, reopened: exactly 12.34 and the count follows the rule (clip of 10.4 MiB: 0 for < 7.3, 1 for < 12.34);
  after closing and restarting the program on the same data folder the saved collection is still there with exactly 12.34.
  Statuses: PASS / FAIL / BLOCKED / NOT RUN. A guard abort stops the scenario (BLOCKED), never a pass.
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Run,
    [ValidateSet('Exact', 'Rule', 'Both')][string]$Scenario = 'Both',
    [Parameter(Mandatory)][string]$BinDir,
    [string]$Media = (Join-Path (Split-Path -Parent $PSScriptRoot) 'perf-results\task024\media-hevc-r2'),
    [string]$Tag = 'run'
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
if (Test-Path -LiteralPath $Run) { throw "refusing to reuse $Run" }
. (Join-Path $PSScriptRoot 'ui-guard-lib.ps1')
Assert-MfUiGuardedInvoke
$exe = Join-Path (Resolve-Path -LiteralPath $BinDir).Path 'mf-library.exe'
New-Item -ItemType Directory -Force -Path $Run | Out-Null
$results = [System.Collections.Generic.List[object]]::new()
function Add-Res([string]$Id, [string]$Status, [string]$Text) { $results.Add([pscustomobject]@{ id = $Id; status = $Status; text = $Text }); Write-Host ("[{0}] {1} {2}" -f $Id, $Status, $Text) }
$ff = (Get-ChildItem -LiteralPath (Join-Path $root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin | Select-Object -First 1).FullName
function Start-MfApp([string]$Clips, [string]$Data) {
    $p = Start-MfUiProcess -Exe $exe -ArgumentList @('--data-dir', "`"$Data`"", '--add-folder', "`"$Clips`"", '--ffmpeg-dir', "`"$ff`"", '--window-size', '1100x700') -WaitSec 8
    $r = Get-MfUiRoot $p.Id; Initialize-MfUiGuard
    @{ P = $p; R = $r }
}
function Get-MfTexts($r) { @(Get-MfUiAll $r | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Text' } catch { $false } } | ForEach-Object { try { $_.Current.Name } catch { } }) }
function Set-MfValue($e, [string]$v) { $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($v) }
function Get-MfValue($e) { $e.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value }
function Get-MfDialog($r) { Find-MfUi $r 'Nowa inteligentna kolekcja' 'Window' }
function Get-MfDialogAny($r) { $w = @(Get-MfUiAll $r | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Window' -and $_.Current.Name -match 'inteligentn' } catch { $false } }); if ($w.Count) { $w[0] } else { $null } }
function Select-MfCombo($r, $dlg, [int]$Index, [string[]]$ItemNames) {
    # opens the combo box (guarded click) and invokes the popup item with one of the names; returns the names offered when none matched
    $cs = @(Get-MfUiAll $dlg | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.ComboBox' } catch { $false } })
    $b = $cs[$Index].Current.BoundingRectangle
    Send-MfGuardedClick ([int]($b.X + $b.Width / 2)) ([int]($b.Y + $b.Height / 2)); Start-Sleep -Milliseconds 600
    foreach ($n in $ItemNames) { $it = Find-MfUi $r $n 'Button'; if ($it) { [void](Invoke-MfUi $it); Start-Sleep -Milliseconds 500; return $null } }
    $offered = @(Get-MfUiAll $r | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' -and [int]$_.Current.BoundingRectangle.X -ge ([int]$b.X - 30) -and [int]$_.Current.BoundingRectangle.X -le ([int]$b.X + 30) -and [int]$_.Current.BoundingRectangle.Y -gt [int]$b.Y } catch { $false } } | ForEach-Object { $_.Current.Name })
    ,$offered
}
function Get-MfCombosValues($dlg) { @(Get-MfUiAll $dlg | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.ComboBox' } catch { $false } } | ForEach-Object { Get-MfValue $_ }) }
function Get-MfFirstEditAfterCombos($dlg) { @(Get-MfUiAll $dlg | Where-Object { try { $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit' } catch { $false } }) }

# =====================================================================================================================================================
if ($Scenario -in 'Exact', 'Both') {
    $clips = Join-Path $Run 'exact\clips'; $data = Join-Path $Run 'exact\data'; New-Item -ItemType Directory -Force -Path $clips, $data | Out-Null
    $src = Join-Path $Media 'hv30_closed.mp4'; $srcHash = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash
    Copy-Item -LiteralPath $src -Destination (Join-Path $clips 'hv30_closed.mp4')
    $copyHash = (Get-FileHash -LiteralPath (Join-Path $clips 'hv30_closed.mp4') -Algorithm SHA256).Hash
    $app = $null
    try {
        $app = Start-MfApp $clips $data; $r = $app.R
        [void](Invoke-MfUi (Find-MfUi $r 'Tryb eksperymentalny*' 'CheckBox')); Start-Sleep -Milliseconds 400
        [void](Invoke-MfUi (Find-MfUi $r 'hv30_closed.mp4' 'Button')); Start-Sleep -Milliseconds 400
        [void](Invoke-MfUi (Find-MfUi $r 'Edytuj zakresy…' 'Button')); Start-Sleep -Seconds 3
        $opened = [bool](Find-MfUi $r 'Edytor zakresów' 'Text')
        if (-not $opened) { Add-Res 'HEVC-EXACT-R' 'FAIL' "the range editor did not open: $((Get-MfTexts $r | Where-Object { $_ -match 'Nie można|nie mo' } | Select-Object -First 1))" }
        else {
            [void](Invoke-MfUi (Find-MfUi $r 'Dodaj zakres w kursorze*' 'Button')); Start-Sleep -Milliseconds 600
            $rangeTxt = (Get-MfTexts $r | Where-Object { $_ -match '^Zakresy: \d+' } | Select-Object -First 1)
            $before = @(Get-ChildItem -LiteralPath $clips -File | ForEach-Object { "$($_.Name):$($_.Length)" })
            # ---- exact save: must be refused
            [void](Invoke-MfUi (Find-MfUi $r 'dokładny zapis*' 'RadioButton')); Start-Sleep -Milliseconds 400
            $textsBefore = Get-MfTexts $r
            [void](Invoke-MfUi (Find-MfUi $r 'Wytnij i zapisz…' 'Button'))
            $msg = $null; $deadline = (Get-Date).AddSeconds(15)
            while ((Get-Date) -lt $deadline -and -not $msg) {
                Start-Sleep -Milliseconds 700
                $new = @(Get-MfTexts $r | Where-Object { $textsBefore -notcontains $_ -and $_ -match 'HEVC|hevc|dokładn|nie jest|nie można|Nie można|odmow|eksport' })
                if ($new.Count) { $msg = $new -join ' | ' }
            }
            Start-Sleep -Seconds 1
            $after = @(Get-ChildItem -LiteralPath $clips -File | ForEach-Object { "$($_.Name):$($_.Length)" })
            $same = (($before -join ';') -ceq ($after -join ';'))
            Add-Res 'HEVC-EXACT-R' $(if ($msg -and $same -and $msg.Length -ge 20) { 'PASS' } else { 'FAIL' }) "real range editor ($rangeTxt), exact save of an HEVC clip: message shown [$msg]; files before [$($before -join ',')] after [$($after -join ',')] identical=$same"
            # ---- control: fast save of the same range works in the same flow
            [void](Invoke-MfUi (Find-MfUi $r 'szybki zapis*' 'RadioButton')); Start-Sleep -Milliseconds 400
            [void](Invoke-MfUi (Find-MfUi $r 'Wytnij i zapisz…' 'Button'))
            # the editor first shows the plan ("Co zostanie zapisane") that has to be confirmed
            $dlgSave = $null; $dl = (Get-Date).AddSeconds(10)
            while ((Get-Date) -lt $dl -and -not $dlgSave) { Start-Sleep -Milliseconds 400; $dlgSave = Find-MfUi $r 'Co zostanie zapisane' 'Window' }
            if ($dlgSave) { [void](Invoke-MfUi (Find-MfUi $dlgSave 'Zapisz' 'Button')) }
            $deadline = (Get-Date).AddSeconds(40); $newFiles = @()
            while ((Get-Date) -lt $deadline -and $newFiles.Count -eq 0) { Start-Sleep -Milliseconds 800; $newFiles = @(Get-ChildItem -LiteralPath $clips -File | Where-Object { $_.Name -ne 'hv30_closed.mp4' -and $_.Extension -in '.mp4', '.mkv' }) }
            Start-Sleep -Seconds 1
            if ($newFiles.Count -eq 1) {
                $v = & ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,nb_frames -of csv=p=0 $newFiles[0].FullName
                $dec = (& ffmpeg -v error -i $newFiles[0].FullName -map 0 -f null - 2>&1 | Out-String).Trim()
                Add-Res 'HEVC-SAVE-W' $(if ($v -match '^hevc' -and -not $dec) { 'PASS' } else { 'FAIL' }) "control, same editor flow, fast save of the range: 1 file $($newFiles[0].Name) [$v]; decoder messages: $(if ($dec) { $dec.Substring(0, [Math]::Min(100, $dec.Length)) } else { 'none' })"
            } else {
                $tx = @(Get-MfTexts $r | Where-Object { $_ -match 'zapis|Zapis|granic|klatk|Nie |nie |błąd|Błąd|zakres|Zakres|wynik' } | ForEach-Object { $_.Substring(0, [Math]::Min(160, $_.Length)) })
                Add-Res 'HEVC-SAVE-W' 'FAIL' "control, fast save: $($newFiles.Count) new files after 40 s; editor texts: $($tx -join ' || ')"
            }
        }
    } catch {
        $isG = $_.Exception -is [MfUiGuardAbort]
        Add-Res $(if ($isG) { 'GUARD-ABORT/exact' } else { 'SCENARIO-ERROR/exact' }) $(if ($isG) { 'BLOCKED' } else { 'FAIL' }) "$($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
    } finally { Stop-MfUiProcess }
    $h2 = (Get-FileHash -LiteralPath $src -Algorithm SHA256).Hash; $h3 = (Get-FileHash -LiteralPath (Join-Path $clips 'hv30_closed.mp4') -Algorithm SHA256).Hash
    Add-Res 'SOURCE-SAFE-R/editor' $(if ($h2 -eq $srcHash -and $h3 -eq $copyHash) { 'PASS' } else { 'FAIL' }) 'the source and the library copy have the same SHA-256 after the editor scenario'
}

# =====================================================================================================================================================
if ($Scenario -in 'Rule', 'Both') {
    $clips = Join-Path $Run 'rule\clips'; $data = Join-Path $Run 'rule\data'; New-Item -ItemType Directory -Force -Path $clips, $data | Out-Null
    Copy-Item -LiteralPath (Join-Path $Media 'hv30_closed.mp4') -Destination (Join-Path $clips 'hv30_closed.mp4')
    $sizeMiB = [Math]::Round((Get-Item -LiteralPath (Join-Path $clips 'hv30_closed.mp4')).Length / 1MB, 3)
    function Open-MfRuleDialog($r) { [void](Invoke-MfUi (Find-MfUi $r 'Edytuj regułę…' 'Button')); Start-Sleep -Milliseconds 900; Get-MfDialogAny $r }
    function Read-MfRuleValue($dlg) { $ed = Get-MfFirstEditAfterCombos $dlg; if ($ed.Count -ge 2) { Get-MfValue $ed[1] } else { $null } }
    try {
        $app = Start-MfApp $clips $data; $r = $app.R
        [void](Invoke-MfUi (Find-MfUi $r '+ Nowa inteligentna kolekcja…' 'Button')); Start-Sleep -Milliseconds 900
        $dlg = Get-MfDialogAny $r
        if (-not $dlg) { throw 'the rule editor did not open' }
        $eds = Get-MfFirstEditAfterCombos $dlg; Set-MfValue $eds[0] 'Test size rule'; Start-Sleep -Milliseconds 300
        $off = Select-MfCombo $r $dlg 1 @('Rozmiar (MiB)')
        if ($off) { Add-Res 'L-165/field' 'FAIL' "the field list does not offer 'Rozmiar (MiB)': offered [$($off -join ', ')]"; throw 'field not selectable' }
        $dlg = Get-MfDialogAny $r
        $eds = Get-MfFirstEditAfterCombos $dlg; Set-MfValue $eds[1] '7.3'; Start-Sleep -Milliseconds 400
        [void](Invoke-MfUi (Find-MfUi $dlg 'Policz pasujące' 'Button')); Start-Sleep -Milliseconds 1200
        $cnt1 = (Get-MfTexts $dlg | Where-Object { $_ -match 'Pasuje klipów' } | Select-Object -First 1)
        $combos1 = Get-MfCombosValues $dlg
        [void](Invoke-MfUi (Find-MfUi $dlg 'Zapisz' 'Button')); Start-Sleep -Milliseconds 1200
        $listed = [bool](Find-MfUi $r '*Test size rule*' 'Button')
        Add-Res 'L-165/create' $(if ($listed -and $cnt1 -match 'Pasuje klipów: 0' -and $combos1[1] -eq 'Rozmiar (MiB)') { 'PASS' } else { 'FAIL' }) "created in the real rule editor: condition [$($combos1 -join ' / ')] value 7.3; count text [$cnt1] (the clip is $sizeMiB MiB, so < 7.3 matches 0); collection listed in the sidebar: $listed"
        # reopen: the exact value
        $dlg = Open-MfRuleDialog $r
        $v1 = if ($dlg) { Read-MfRuleValue $dlg } else { $null }
        Add-Res 'L-165/reopen' $(if ($v1 -eq '7.3') { 'PASS' } else { 'FAIL' }) "reopened with 'Edytuj regułę…': the value shown is [$v1] (typed: 7.3)"
        # edit and resave
        if ($dlg) {
            $eds = Get-MfFirstEditAfterCombos $dlg; Set-MfValue $eds[1] '12.34'; Start-Sleep -Milliseconds 400
            [void](Invoke-MfUi (Find-MfUi $dlg 'Policz pasujące' 'Button')); Start-Sleep -Milliseconds 1200
            $cnt2 = (Get-MfTexts $dlg | Where-Object { $_ -match 'Pasuje klipów' } | Select-Object -First 1)
            [void](Invoke-MfUi (Find-MfUi $dlg 'Zapisz' 'Button')); Start-Sleep -Milliseconds 1200
            $dlg = Open-MfRuleDialog $r
            $v2 = if ($dlg) { Read-MfRuleValue $dlg } else { $null }
            Add-Res 'L-165/edit-resave' $(if ($v2 -eq '12.34' -and $cnt2 -match 'Pasuje klipów: 1') { 'PASS' } else { 'FAIL' }) "edited to 12.34, counted [$cnt2] (10.4 MiB clip < 12.34 -> 1), saved, reopened: value [$v2]"
            if ($dlg) { $c = Find-MfUi $dlg 'Anuluj' 'Button'; [void](Invoke-MfUi $c); Start-Sleep -Milliseconds 500 }
        }
    } catch {
        $isG = $_.Exception -is [MfUiGuardAbort]
        Add-Res $(if ($isG) { 'GUARD-ABORT/rule' } else { 'SCENARIO-ERROR/rule' }) $(if ($isG) { 'BLOCKED' } else { 'FAIL' }) "$($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
    } finally { Stop-MfUiProcess }
    # persistence: a new process on the same data folder
    try {
        $app = Start-MfApp $clips $data; $r = $app.R
        $btn = Find-MfUi $r '*Test size rule*' 'Button'
        if ($btn) { [void](Invoke-MfUi $btn); Start-Sleep -Milliseconds 700 }
        $dlg = if ($btn) { Open-MfRuleDialog $r } else { $null }
        $v3 = if ($dlg) { Read-MfRuleValue $dlg } else { $null }
        $fld = if ($dlg) { (Get-MfCombosValues $dlg)[1] } else { $null }
        Add-Res 'L-165/persist' $(if ($btn -and $v3 -eq '12.34' -and $fld -eq 'Rozmiar (MiB)') { 'PASS' } else { 'FAIL' }) "after closing and starting the program again on the same data folder: collection listed=$([bool]$btn); field [$fld]; value [$v3] (saved: 12.34)"
        if ($dlg) { [void](Invoke-MfUi (Find-MfUi $dlg 'Anuluj' 'Button')) }
    } catch {
        $isG = $_.Exception -is [MfUiGuardAbort]
        Add-Res $(if ($isG) { 'GUARD-ABORT/persist' } else { 'SCENARIO-ERROR/persist' }) $(if ($isG) { 'BLOCKED' } else { 'FAIL' }) "$($_.Exception.Message) (line $($_.InvocationInfo.ScriptLineNumber))"
    } finally { Stop-MfUiProcess }
}
$left = @(Get-Process -Name 'mf-library' -ErrorAction SilentlyContinue | Where-Object { $_.Id -eq $script:MfUiProc.Id }).Count
Add-Res 'CLEANUP' $(if ($left -eq 0) { 'PASS' } else { 'FAIL' }) "own program process exited (left: $left)"
[pscustomobject]@{ stage = 'task024-remediation'; scenario = $Scenario; exe_sha256 = (Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash; guard_log = @(Get-MfUiGuardLog); results = $results } | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath (Join-Path $Run "result-$Tag.json") -Encoding utf8
if (@($results | Where-Object { $_.status -in 'FAIL', 'BLOCKED' }).Count) { exit 1 } else { exit 0 }
