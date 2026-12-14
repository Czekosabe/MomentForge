#requires -Version 7.0
<#
.SYNOPSIS
  Measurements of Task 037 (LOC-1, localization foundation, ADR 0069) on the REAL mf-library window: automatic choice of the interface language from an
  INJECTED Windows UI-language reading (`--ui-languages`; nothing of Windows is read for the choice and nothing is changed), the manual choice, its
  persistence across restarts, the switch without a restart during a running recording of an OWN controlled test window (mf-capwin), the hotkey after
  the switch, the blocked monitor start in English, and the stable accessibility ids (`mf.*`, UI Automation AutomationId) in both languages.

  Functional steps find controls ONLY by AutomationId (`mf.*`) or by language-independent data inside an entry (the window handle `ID <hex>`, which is
  not translated); states are read from the event log (language-independent keys). Displayed texts are read only by the translation criteria (LOC-37-T-*).
  Every mf-library instance has its own data folder (`--data-dir` under perf-results) - the owner's settings are never touched. Capture scope: own test
  window only (`--rec-scope own:<pid>:<created>`); the monitor list is metadata only and no monitor start is ever requested (the live monitor backend
  stays blocked). Hotkeys: the test combination Ctrl+Alt+Shift+F24 in the own data folder, WM_HOTKEY posted by the test tool mf-hotkey-post to the own
  registrar thread only. Run it from a FROZEN binary directory (scripts/freeze-measurement.ps1, loc-gN).

.DESCRIPTION
  Criteria - registered here BEFORE the first official run (development runs are not official). They are not relaxed after an official result is seen. A
  criterion that cannot be evaluated is BLOCKED, a registered scenario that did not run is NOT RUN - never PASS. No run is repeated to reach a PASS.

  Part auto (one short mf-library start per reading, no settings file; the `language` start event, the window title and one translated control):
    LOC-37-A-PL        `pl-PL;en-US` -> lang pl, basis matched, setting auto, file missing; the window title is "MomentForge — Biblioteka i edytor".
    LOC-37-A-EN        `en-GB;pl-PL` (Polish only on position 2) -> lang en, basis matched; title "MomentForge — Library and editor".
    LOC-37-A-EN-CA     `en-CA` -> lang en, basis matched.
    LOC-37-A-OTHER     `de-DE;pl-PL` -> lang en, basis unsupported.
    LOC-37-A-INVALID   `pl_PL` -> lang en, basis invalid.
    LOC-37-A-NONE      `none` (empty list) -> lang en, basis empty.
    LOC-37-A-ERROR     `error:5` (failed reading) -> lang en, basis failed.
    LOC-37-A-NO-FILE   across the part: no language.txt was created by a start (a start never writes the setting).
    LOC-37-A-REAL      (added before any official run) one start WITHOUT --ui-languages: the real GetUserPreferredUILanguages reading gives basis matched or
                       unsupported (a real Windows reports a valid tag), a system tag other than none/unprintable, and a language consistent with the rule
                       (pl exactly when the primary subtag of that tag is pl). The tag itself is kept only in the local result file, never in the documents.
  Part ids (the pl-PL and the en-GB instances of part auto; the recorder, hotkey and language windows opened by id):
    LOC-37-I-IDS       every id of the registered list exists in BOTH languages (found by AutomationId; real UIA visibility, not only an egui id).
    LOC-37-T-DIFFER    the shown names of mf.rec.open, mf.rec.start, mf.rec.status, mf.hk.master, mf.nav.hotkeys differ between the two languages;
                       mf.lang.option.pl is "Polski" and mf.lang.option.en is "English" in both.
    LOC-37-T-NO-KEYS   no shown name of a listed id is empty, "…", holds a standalone "…" (a missing argument inside a sentence) or is a message key
                       (`^[a-z]+(\.[a-z0-9-]+)+$`).
    LOC-37-U-MONITOR-EN  (en instance) monitor mode by id -> a `monitor-list` event; when >= 1 item exists, selecting the first by id gives a `select`
                       event, 1.5 s later no worker-started event, no worker process, mf.rec.start disabled (BLOCKED when no monitor is listed).
  Part switch (fixture window A; data folder with hotkeys.txt master=on, toggle-recording=Ctrl+Alt+Shift+F24 enabled; system reading `pl-PL`):
    LOC-37-S-START     the interface starts in Polish (start event lang pl); the hotkey is registered; window A is selected by id + handle and recorded
                       (ui-state recording after the start control mf.rec.start).
    LOC-37-S-SWITCH    3 s into the recording mf.nav.language -> mf.lang.option.en: a `language` event origin user setting en lang en; the title becomes
                       English; mf.rec.status now shows English text; language.txt holds `language=en`.
    LOC-37-S-NO-SIDE   between the switch and the stop request: no ui-state change (still recording), no mode, select, selection-dropped, worker-started,
                       worker-exited, hotkey-registration, hotkey-service or hotkey-config event; hotkeys.txt byte-identical; the same worker keeps running.
                       (independent review, MEDIUM; added before any official run) the switch keeps the selected source and the mode: before AND after
                       it the selection label mf.rec.selected holds the (untranslated) handle " · ID <hex>" of window A and mf.rec.mode.window is on.
    LOC-37-S-HOTKEY    the hotkey after the switch: WM_HOTKEY (own registrar, id and thread of the start registration) -> a command toggle from hotkey with
                       outcome stop-requested, then `ended` UserRequest ok.
    LOC-37-S-FILE      the recording file: decodable h264 1280x720, every picture of window A (none foreign or unreadable), >= 120 pictures, no backwards
                       number, media-core probe Complete.
    LOC-37-S-MASTER    (added before any official run; regression of the hotkey panel in both languages, by ids) after the recording ended, in English:
                       mf.hk.master off -> hotkey-config master false; on -> hotkey-config master true and a new `registered` registration; then
                       mf.lang.option.pl -> language event user pl, no hotkey-registration event in the 1.5 s after it; the shown binding of
                       mf.hk.binding.toggle-recording is the same in English and Polish and holds "Ctrl+Alt+Shift+F24" (bindings are not translated);
                       hotkeys.txt still master=on; then mf.lang.option.en again (language event user en) so that part restart starts from English.
    LOC-37-S-EXIT      the instance closes on WM_CLOSE with exit 0; no process of the generation is left (fixture stopped by the script).
  Part restart (the same data folder, system reading `pl-PL`):
    LOC-37-R-MANUAL    restart 1: start event setting en lang en file loaded (the manual choice wins over the Polish system); English title.
    LOC-37-R-AUTO      restart 1: mf.lang.option.auto -> event origin user setting auto lang pl; Polish title; language.txt `language=auto`.
    LOC-37-R-AUTO-KEPT restart 2: start event setting auto lang pl.
  Part damaged (a new data folder; language.txt `format=1` + `language=klingon`; system reading `en-US`):
    LOC-37-D-SAFE      start event setting auto lang en file damaged; the window opens (English title); the file is byte-identical after the close.

  Self-test: `-SelfTest -SelfTestFrom <result json>` re-evaluates a recorded run with mutated facts (an inverted automatic rule, an ignored manual setting,
  a lost setting, a missing translation shown as a key, a functional step that needed displayed text, a recording state changed by the switch, ...);
  every mutation must turn its criterion into FAIL.
#>
param(
    [string]$BinDir = '',
    [string]$Generation = 'dev',
    [string]$Out = '',
    [ValidateSet('all', 'auto', 'switch', 'damaged')][string]$Part = 'all',
    [switch]$SelfTest,
    [string]$SelfTestFrom = '',
    [string]$Repo = (Split-Path -Parent $PSScriptRoot)
)
$ErrorActionPreference = 'Stop'
$verdicts = New-Object System.Collections.Generic.List[object]
function Add-MfVerdict([string]$Id, [string]$Status, [string]$Detail) { $verdicts.Add([pscustomobject]@{ id = $Id; status = $Status; detail = $Detail }) }
function Add-MfCheck([string]$Id, [bool]$Ok, [string]$Detail) { Add-MfVerdict $Id $(if ($Ok) { 'PASS' } else { 'FAIL' }) $Detail }
function Get-MfProp($o, [string]$Name) { if ($o -and $o.PSObject.Properties[$Name]) { $o.$Name } else { $null } }
function ConvertTo-MfJsonLine($o) { $o | ConvertTo-Json -Compress -Depth 8 }

$TitlePl = 'MomentForge — Biblioteka i edytor'
$TitleEn = 'MomentForge — Library and editor'
$Ids = @('mf.nav.search', 'mf.nav.filters', 'mf.nav.refresh', 'mf.rec.open', 'mf.nav.hotkeys', 'mf.nav.about', 'mf.nav.language',
    'mf.rec.mode.window', 'mf.rec.mode.monitor', 'mf.rec.status', 'mf.rec.refresh', 'mf.rec.start', 'mf.rec.stop', 'mf.rec.selected',
    'mf.hk.master', 'mf.hk.edit.toggle-recording', 'mf.hk.enabled.toggle-recording', 'mf.hk.binding.toggle-recording', 'mf.hk.state.toggle-recording', 'mf.hk.restore',
    'mf.lang.option.auto', 'mf.lang.option.pl', 'mf.lang.option.en', 'mf.lang.current')
$Differ = @('mf.rec.open', 'mf.rec.start', 'mf.rec.status', 'mf.hk.master', 'mf.nav.hotkeys')

# ------------------------------------------------------------------ evaluation (pure: the recorded facts -> verdicts)
function Test-MfStart($s, [string]$Lang, [string]$Basis) { $s -and $s.start -and $s.start.lang -eq $Lang -and $s.start.basis -eq $Basis -and $s.start.setting -eq 'auto' -and $s.start.file -eq 'missing' }
function Test-MfAuto($a) {
    $one = {
        param($id, $key, $lang, $basis, $title)
        $s = Get-MfProp $a $key
        if (-not $s) { Add-MfVerdict $id 'NOT RUN' 'not executed'; return }
        if (Get-MfProp $s 'error') { Add-MfCheck $id $false "error: $($s.error)"; return }
        $ok = (Test-MfStart $s $lang $basis) -and (-not $title -or $s.title -eq $title)
        Add-MfCheck $id $ok "start $(ConvertTo-MfJsonLine $s.start); title '$($s.title)'"
    }
    & $one 'LOC-37-A-PL' 'pl' 'pl' 'matched' $TitlePl
    & $one 'LOC-37-A-EN' 'en_gb' 'en' 'matched' $TitleEn
    & $one 'LOC-37-A-EN-CA' 'en_ca' 'en' 'matched' $TitleEn
    & $one 'LOC-37-A-OTHER' 'other' 'en' 'unsupported' $TitleEn
    & $one 'LOC-37-A-INVALID' 'invalid' 'en' 'invalid' $TitleEn
    & $one 'LOC-37-A-NONE' 'none' 'en' 'empty' $TitleEn
    & $one 'LOC-37-A-ERROR' 'error' 'en' 'failed' $TitleEn
    $r = Get-MfProp $a 'real'
    if (-not $r) { Add-MfVerdict 'LOC-37-A-REAL' 'NOT RUN' 'not executed' }
    elseif (Get-MfProp $r 'error') { Add-MfCheck 'LOC-37-A-REAL' $false "error: $($r.error)" }
    else {
        $sys = "$($r.start.system)"; $prim = ($sys -split '-')[0].ToLowerInvariant()
        $want = if ($prim -eq 'pl') { 'pl' } else { 'en' }
        $ok = $r.start.basis -in 'matched', 'unsupported' -and $sys -notin '', 'none', 'unprintable' -and $r.start.lang -eq $want -and $r.start.setting -eq 'auto' -and $r.start.file -eq 'missing'
        Add-MfCheck 'LOC-37-A-REAL' $ok "basis $($r.start.basis); language $($r.start.lang) (rule gives $want for the reported tag); setting $($r.start.setting); file $($r.start.file)"
    }
    $files = Get-MfProp $a 'files_created'
    if ($null -eq $files) { Add-MfVerdict 'LOC-37-A-NO-FILE' 'NOT RUN' 'not executed' } else { Add-MfCheck 'LOC-37-A-NO-FILE' ([int]$files -eq 0) "language.txt files created by starts: $files" }
    $pl = Get-MfProp $a 'pl'; $en = Get-MfProp $a 'en_gb'
    if (-not $pl -or -not $en -or -not (Get-MfProp $pl 'names') -or -not (Get-MfProp $en 'names')) { foreach ($i in 'LOC-37-I-IDS', 'LOC-37-T-DIFFER', 'LOC-37-T-NO-KEYS') { Add-MfVerdict $i 'NOT RUN' 'the pl or en instance did not record the ids' } }
    else {
        $missing = @(); foreach ($l in @(@('pl', $pl), @('en', $en))) { foreach ($i in $Ids) { if ($null -eq (Get-MfProp $l[1].names $i)) { $missing += "$($l[0]):$i" } } }
        Add-MfCheck 'LOC-37-I-IDS' ($missing.Count -eq 0 -and [bool]$pl.found_by_id -and [bool]$en.found_by_id) "ids $($Ids.Count) per language; missing [$($missing -join ', ')]; functional steps by id: pl $($pl.found_by_id), en $($en.found_by_id)"
        $same = @($Differ | Where-Object { (Get-MfProp $pl.names $_) -ceq (Get-MfProp $en.names $_) })
        $native = (Get-MfProp $pl.names 'mf.lang.option.pl') -eq 'Polski' -and (Get-MfProp $en.names 'mf.lang.option.pl') -eq 'Polski' -and (Get-MfProp $pl.names 'mf.lang.option.en') -eq 'English' -and (Get-MfProp $en.names 'mf.lang.option.en') -eq 'English'
        Add-MfCheck 'LOC-37-T-DIFFER' ($same.Count -eq 0 -and $native) "identical in both languages: [$($same -join ', ')]; native names $native; e.g. mf.rec.open '$(Get-MfProp $pl.names 'mf.rec.open')' / '$(Get-MfProp $en.names 'mf.rec.open')'"
        $bad = @(); foreach ($l in @(@('pl', $pl), @('en', $en))) { foreach ($i in $Ids) { $n = "$(Get-MfProp $l[1].names $i)"; if ($n.Trim() -eq '' -or $n -eq '…' -or $n -match '(^|\s)…(\s|$)' -or $n -cmatch '^[a-z]+(\.[a-z0-9-]+)+$') { $bad += "$($l[0]):$i='$n'" } } }
        Add-MfCheck 'LOC-37-T-NO-KEYS' ($bad.Count -eq 0) "empty, placeholder or key-shaped names: [$($bad -join ', ')]"
    }
    $m = Get-MfProp $en 'monitor'
    if (-not $m) { Add-MfVerdict 'LOC-37-U-MONITOR-EN' 'NOT RUN' 'not executed' }
    elseif (-not $m.list_event) { Add-MfCheck 'LOC-37-U-MONITOR-EN' $false 'no monitor-list event' }
    elseif ([int]$m.items -lt 1) { Add-MfVerdict 'LOC-37-U-MONITOR-EN' 'BLOCKED' 'no monitor listed' }
    else { Add-MfCheck 'LOC-37-U-MONITOR-EN' ($m.select_event -and [int]$m.workers -eq 0 -and [int]$m.worker_started -eq 0 -and $m.start_enabled -eq $false) "items $($m.items); select event $($m.select_event); workers $($m.workers); worker-started $($m.worker_started); start enabled $($m.start_enabled)" }
}
function Test-MfSwitch($s) {
    if (-not $s) { foreach ($i in 'LOC-37-S-START', 'LOC-37-S-SWITCH', 'LOC-37-S-NO-SIDE', 'LOC-37-S-HOTKEY', 'LOC-37-S-FILE', 'LOC-37-S-MASTER', 'LOC-37-S-EXIT', 'LOC-37-R-MANUAL', 'LOC-37-R-AUTO', 'LOC-37-R-AUTO-KEPT') { Add-MfVerdict $i 'NOT RUN' 'not executed' }; return }
    $err = Get-MfProp $s 'error'
    Add-MfCheck 'LOC-37-S-START' (-not $err -and $s.start.lang -eq 'pl' -and $s.registered -and $s.selected_by_id -and $s.recording) "start $(ConvertTo-MfJsonLine $s.start); hotkey registered $($s.registered); selected by id+handle $($s.selected_by_id); recording $($s.recording); error '$err'"
    Add-MfCheck 'LOC-37-S-SWITCH' ($s.switch_event -and $s.switch_event.origin -eq 'user' -and $s.switch_event.setting -eq 'en' -and $s.switch_event.lang -eq 'en' -and $s.title_after -eq $TitleEn -and $s.status_en -and $s.file_after_switch -eq 'en') "event $(ConvertTo-MfJsonLine $s.switch_event); title '$($s.title_after)'; status shown in English $($s.status_en); language.txt '$($s.file_after_switch)'"
    $side = $s.side
    $sideOk = $side -and [int]$side.ui_state -eq 0 -and [int]$side.mode -eq 0 -and [int]$side.select -eq 0 -and [int]$side.dropped -eq 0 -and [int]$side.worker_started -eq 0 -and [int]$side.worker_exited -eq 0 -and [int]$side.hk_registration -eq 0 -and [int]$side.hk_service -eq 0 -and [int]$side.hk_config -eq 0 -and $s.hotkeys_same -and $s.same_worker -and $s.selected_before -and $s.selected_after -and $s.mode_before -eq $true -and $s.mode_after -eq $true
    Add-MfCheck 'LOC-37-S-NO-SIDE' $sideOk "events between the switch and the stop: $(ConvertTo-MfJsonLine $side); hotkeys.txt identical $($s.hotkeys_same); same worker $($s.same_worker); window A selected before/after $($s.selected_before)/$($s.selected_after); window mode on before/after $($s.mode_before)/$($s.mode_after)"
    Add-MfCheck 'LOC-37-S-HOTKEY' ($s.hotkey_command -and $s.hotkey_command.origin -eq 'hotkey' -and $s.hotkey_command.outcome -eq 'stop-requested' -and $s.ended -and $s.ended.reason -eq 'UserRequest' -and $s.ended.ok -eq $true) "command $(ConvertTo-MfJsonLine $s.hotkey_command); ended $(ConvertTo-MfJsonLine $s.ended)"
    $f = $s.file; $an = Get-MfProp $f 'analysis'; $mp = Get-MfProp $an 'media_core_probe'
    $fileOk = $f -and $f.file_exists -and $an -and -not (Get-MfProp $an 'error') -and $an.codec -eq 'h264' -and $an.width -eq 1280 -and $an.height -eq 720 -and [int]$f.chosen -eq [int]$an.frames -and [int]$f.other -eq 0 -and [int]$an.frames -ge 120 -and [int]$an.backwards -eq 0 -and $mp.ok -and $mp.state -eq 'Complete'
    Add-MfCheck 'LOC-37-S-FILE' $fileOk "frames $($an.frames): window A $($f.chosen), other/unreadable $($f.other); $($an.codec) $($an.width)x$($an.height); backwards $($an.backwards); probe $($mp.ok)/$($mp.state)"
    $m = Get-MfProp $s 'master'
    if (-not $m) { Add-MfVerdict 'LOC-37-S-MASTER' 'NOT RUN' 'not executed' }
    else { Add-MfCheck 'LOC-37-S-MASTER' (-not (Get-MfProp $m 'error') -and $m.off_event -and $m.on_event -and $m.reregistered -and $m.pl_event -and [int]$m.reg_after_pl -eq 0 -and "$($m.binding_en)" -ne '' -and $m.binding_en -eq $m.binding_pl -and "$($m.binding_en)".Contains('Ctrl+Alt+Shift+F24') -and $m.master_file -eq 'on' -and $m.en_again) "off $($m.off_event); on $($m.on_event); registered again $($m.reregistered); Polish event $($m.pl_event); registrations after the change $($m.reg_after_pl); binding en '$($m.binding_en)' pl '$($m.binding_pl)'; master in file $($m.master_file); English again $($m.en_again); error '$(Get-MfProp $m 'error')'" }
    Add-MfCheck 'LOC-37-S-EXIT' ($s.exit_code -eq 0 -and -not $s.exit_killed -and [int]$s.left -eq 0) "exit $($s.exit_code) killed $($s.exit_killed); left $($s.left)"
    $r1 = Get-MfProp $s 'restart1'; $r2 = Get-MfProp $s 'restart2'
    if (-not $r1) { Add-MfVerdict 'LOC-37-R-MANUAL' 'NOT RUN' 'not executed'; Add-MfVerdict 'LOC-37-R-AUTO' 'NOT RUN' 'not executed' }
    else {
        Add-MfCheck 'LOC-37-R-MANUAL' ($r1.start.setting -eq 'en' -and $r1.start.lang -eq 'en' -and $r1.start.file -eq 'loaded' -and $r1.start.system -eq 'pl-PL' -and $r1.title -eq $TitleEn) "start $(ConvertTo-MfJsonLine $r1.start); title '$($r1.title)'"
        Add-MfCheck 'LOC-37-R-AUTO' ($r1.auto_event -and $r1.auto_event.origin -eq 'user' -and $r1.auto_event.setting -eq 'auto' -and $r1.auto_event.lang -eq 'pl' -and $r1.title_after -eq $TitlePl -and $r1.file_after -eq 'auto') "event $(ConvertTo-MfJsonLine $r1.auto_event); title '$($r1.title_after)'; language.txt '$($r1.file_after)'"
    }
    if (-not $r2) { Add-MfVerdict 'LOC-37-R-AUTO-KEPT' 'NOT RUN' 'not executed' } else { Add-MfCheck 'LOC-37-R-AUTO-KEPT' ($r2.start.setting -eq 'auto' -and $r2.start.lang -eq 'pl' -and $r2.title -eq $TitlePl) "start $(ConvertTo-MfJsonLine $r2.start); title '$($r2.title)'" }
}
function Test-MfDamaged($d) {
    if (-not $d) { Add-MfVerdict 'LOC-37-D-SAFE' 'NOT RUN' 'not executed'; return }
    Add-MfCheck 'LOC-37-D-SAFE' (-not (Get-MfProp $d 'error') -and $d.start.setting -eq 'auto' -and $d.start.lang -eq 'en' -and $d.start.file -eq 'damaged' -and $d.title -eq $TitleEn -and $d.file_same) "start $(ConvertTo-MfJsonLine $d.start); title '$($d.title)'; file identical $($d.file_same); error '$(Get-MfProp $d 'error')'"
}
function Invoke-MfEvaluate($doc) {
    $verdicts.Clear()
    if ($doc.part -in 'all', 'auto') { Test-MfAuto (Get-MfProp $doc 'auto') }
    if ($doc.part -in 'all', 'switch') { Test-MfSwitch (Get-MfProp $doc 'switch') }
    if ($doc.part -in 'all', 'damaged') { Test-MfDamaged (Get-MfProp $doc 'damaged') }
    , $verdicts.ToArray()
}

# ------------------------------------------------------------------ self-test (criteria must detect errors)
if ($SelfTest) {
    $base = Get-Content -LiteralPath $SelfTestFrom -Raw | ConvertFrom-Json -Depth 40
    $clone = { $base | ConvertTo-Json -Depth 40 | ConvertFrom-Json -Depth 40 }
    $muts = @(
        @('inverted auto rule: Polish system -> English', { param($d) $d.auto.pl.start.lang = 'en' }, 'LOC-37-A-PL'),
        @('inverted auto rule: English system -> Polish', { param($d) $d.auto.en_gb.start.lang = 'pl' }, 'LOC-37-A-EN'),
        @('second list position decides', { param($d) $d.auto.en_gb.start.lang = 'pl'; $d.auto.en_gb.title = 'MomentForge — Biblioteka i edytor' }, 'LOC-37-A-EN'),
        @('other language not English', { param($d) $d.auto.other.start.lang = 'pl' }, 'LOC-37-A-OTHER'),
        @('invalid tag accepted', { param($d) $d.auto.invalid.start.basis = 'matched' }, 'LOC-37-A-INVALID'),
        @('detector error not English', { param($d) $d.auto.error.start.lang = 'pl' }, 'LOC-37-A-ERROR'),
        @('a start wrote the setting', { param($d) $d.auto.files_created = 1 }, 'LOC-37-A-NO-FILE'),
        @('real reading inconsistent with the rule', { param($d) $d.auto.real.start.lang = $(if ($d.auto.real.start.lang -eq 'pl') { 'en' } else { 'pl' }) }, 'LOC-37-A-REAL'),
        @('real reading failed', { param($d) $d.auto.real.start.basis = 'failed' }, 'LOC-37-A-REAL'),
        @('id missing in English', { param($d) $d.auto.en_gb.names.PSObject.Properties.Remove('mf.rec.start') }, 'LOC-37-I-IDS'),
        @('functional step needed displayed text', { param($d) $d.auto.pl.found_by_id = $false }, 'LOC-37-I-IDS'),
        @('not translated', { param($d) $d.auto.en_gb.names.'mf.rec.open' = $d.auto.pl.names.'mf.rec.open' }, 'LOC-37-T-DIFFER'),
        @('no English fallback: key shown', { param($d) $d.auto.en_gb.names.'mf.rec.start' = 'rec.start' }, 'LOC-37-T-NO-KEYS'),
        @('no English fallback: placeholder shown', { param($d) $d.auto.pl.names.'mf.hk.master' = '…' }, 'LOC-37-T-NO-KEYS'),
        @('monitor started in English', { param($d) $d.auto.en_gb.monitor.worker_started = 1 }, 'LOC-37-U-MONITOR-EN'),
        @('ignored manual setting (live)', { param($d) $d.switch.switch_event.lang = 'pl' }, 'LOC-37-S-SWITCH'),
        @('title not switched', { param($d) $d.switch.title_after = 'MomentForge — Biblioteka i edytor' }, 'LOC-37-S-SWITCH'),
        @('lost persistence (not saved)', { param($d) $d.switch.file_after_switch = 'missing' }, 'LOC-37-S-SWITCH'),
        @('recording state changed by the switch', { param($d) $d.switch.side.ui_state = 1 }, 'LOC-37-S-NO-SIDE'),
        @('source reselected by the switch', { param($d) $d.switch.side.dropped = 1 }, 'LOC-37-S-NO-SIDE'),
        @('hotkeys re-registered by the switch', { param($d) $d.switch.side.hk_registration = 1 }, 'LOC-37-S-NO-SIDE'),
        @('hotkey settings changed', { param($d) $d.switch.hotkeys_same = $false }, 'LOC-37-S-NO-SIDE'),
        @('recording restarted', { param($d) $d.switch.same_worker = $false }, 'LOC-37-S-NO-SIDE'),
        @('selected source lost by the switch', { param($d) $d.switch.selected_after = $false }, 'LOC-37-S-NO-SIDE'),
        @('mode changed by the switch', { param($d) $d.switch.mode_after = $false }, 'LOC-37-S-NO-SIDE'),
        @('missing argument inside a sentence', { param($d) $d.auto.en_gb.names.'mf.rec.status' = 'Recording state: Recording — …' }, 'LOC-37-T-NO-KEYS'),
        @('hotkey dead after the switch', { param($d) $d.switch.hotkey_command = $null }, 'LOC-37-S-HOTKEY'),
        @('foreign picture in the file', { param($d) $d.switch.file.other = 2 }, 'LOC-37-S-FILE'),
        @('master switch without effect', { param($d) $d.switch.master.off_event = $false }, 'LOC-37-S-MASTER'),
        @('hotkeys re-registered by the language change', { param($d) $d.switch.master.reg_after_pl = 1 }, 'LOC-37-S-MASTER'),
        @('binding translated', { param($d) $d.switch.master.binding_pl = 'Ctrl+Alt+Shift+F24 (pl)' }, 'LOC-37-S-MASTER'),
        @('ignored manual setting (restart)', { param($d) $d.switch.restart1.start.lang = 'pl' }, 'LOC-37-R-MANUAL'),
        @('lost persistence (restart)', { param($d) $d.switch.restart1.start.file = 'missing'; $d.switch.restart1.start.setting = 'auto' }, 'LOC-37-R-MANUAL'),
        @('auto not re-read', { param($d) $d.switch.restart1.auto_event.lang = 'en' }, 'LOC-37-R-AUTO'),
        @('auto not kept', { param($d) $d.switch.restart2.start.setting = 'en' }, 'LOC-37-R-AUTO-KEPT'),
        @('damaged file overwritten', { param($d) $d.damaged.file_same = $false }, 'LOC-37-D-SAFE'),
        @('damaged file not safe', { param($d) $d.damaged.start.file = 'loaded' }, 'LOC-37-D-SAFE')
    )
    $baseV = Invoke-MfEvaluate $base
    $cases = @(); $okAll = $true
    foreach ($m in $muts) {
        $bv = @($baseV | Where-Object id -eq $m[2] | Select-Object -First 1)
        $d = & $clone
        try { & $m[1] $d } catch { $okAll = $false; $cases += [pscustomobject]@{ mutation = $m[0]; criterion = $m[2]; base = $bv.status; mutated = 'NOT APPLICABLE'; detected = $false }; continue }
        $v = @((Invoke-MfEvaluate $d) | Where-Object id -eq $m[2] | Select-Object -First 1)
        $detected = $bv -and $bv.status -eq 'PASS' -and $v -and $v.status -eq 'FAIL'
        if (-not $detected) { $okAll = $false }
        $cases += [pscustomobject]@{ mutation = $m[0]; criterion = $m[2]; base = $bv.status; mutated = $v.status; detected = $detected }
    }
    $cases | Format-Table -AutoSize | Out-String -Width 200 | Write-Output
    if ($Out) { [pscustomobject]@{ from = $SelfTestFrom; cases = $cases; ok = $okAll } | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $Out -Encoding utf8 }
    exit $(if ($okAll) { 0 } else { 1 })
}

# ------------------------------------------------------------------ measurement
if (-not $BinDir -or -not $Out) { throw '-BinDir and -Out are required (or -SelfTest)' }
if (Test-Path -LiteralPath $Out) { throw "refusing to overwrite $Out" }
. (Join-Path $PSScriptRoot 'ui-automation-lib.ps1')
$bin = (Resolve-Path -LiteralPath $BinDir).Path
foreach ($n in 'mf-library.exe', 'mf-rec-worker.exe', 'mf-capwin.exe', 'mf-cap-run.exe', 'mf-hotkey-post.exe') { if (-not (Test-Path -LiteralPath (Join-Path $bin $n))) { throw "missing $n in $bin" } }
$ff = Get-ChildItem -LiteralPath (Join-Path $Repo 'tools/ffmpeg-lgpl') -Recurse -Filter ffmpeg.exe -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $ff) { throw 'the pinned FFmpeg is not in tools/ffmpeg-lgpl' }
$ffmpeg = $ff.FullName; $ffprobe = Join-Path $ff.DirectoryName 'ffprobe.exe'
$work = Join-Path $Repo ("perf-results/task037/out/$Generation-$Part-" + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Force -Path $work | Out-Null
$work = (Resolve-Path -LiteralPath $work).Path
$sep = [IO.Path]::DirectorySeparatorChar
$ourDirs = @($bin, $ff.DirectoryName) | ForEach-Object { $_.TrimEnd($sep) + $sep }
function Get-MfOurProcs([string]$Name = '') {
    @(Get-Process -ErrorAction SilentlyContinue | Where-Object { $pp = try { $_.Path } catch { $null }; $pp -and ($Name -eq '' -or $_.ProcessName -eq $Name) -and @($ourDirs | Where-Object { $pp.StartsWith($_, [StringComparison]::OrdinalIgnoreCase) }).Count -gt 0 })
}
$q = { param($s) "`"$s`"" }
$baseA = 0x10000000
$lpW = (0x87 -shl 16) -bor 7   # Ctrl+Alt+Shift (MOD_CONTROL|MOD_ALT|MOD_SHIFT) + F24 (0x87)

function Read-MfEvents([string]$Path) { if (-not (Test-Path -LiteralPath $Path)) { return @() }; @(Get-Content -LiteralPath $Path | Where-Object { $_.StartsWith('{') } | ForEach-Object { try { $_ | ConvertFrom-Json } catch { $null } } | Where-Object { $_ }) }
function Wait-MfEvent([string]$Log, [scriptblock]$F, [int]$After, [double]$Seconds = 10) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $h = @(Read-MfEvents $Log | Where-Object $F); if ($h.Count -gt $After) { return $h[$After] }; Start-Sleep -Milliseconds 100 }; $null }
function Get-MfCount([string]$Log, [scriptblock]$F) { @(Read-MfEvents $Log | Where-Object $F).Count }
function Find-MfById($root, [string]$Id) { try { $root.FindFirst([System.Windows.Automation.TreeScope]::Descendants, (New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::AutomationIdProperty), $Id)) } catch { $null } }
function Find-MfByPrefix($root, [string]$Prefix) { @(Get-MfUiAll $root | Where-Object { try { $_.Current.AutomationId.StartsWith($Prefix) } catch { $false } }) }
function Wait-MfById($root, [string]$Id, [double]$Seconds = 10) { $sw = [Diagnostics.Stopwatch]::StartNew(); while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $e = Find-MfById $root $Id; if ($e) { return $e }; Start-Sleep -Milliseconds 150 }; $null }
function Invoke-MfEl($e) { if (-not $e) { return $false }; $pat = $null; try { if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pat)) { $pat.Invoke(); return $true }; if ($e.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) { $pat.Select(); return $true }; if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { $pat.Toggle(); return $true } } catch { Write-Verbose $_.Exception.Message }; $false }
function Invoke-MfId($root, [string]$Id, [double]$Seconds = 10) { Invoke-MfEl (Wait-MfById $root $Id $Seconds) }
function Get-MfOn($root, [string]$Id) { $e = Find-MfById $root $Id; if (-not $e) { return $null }; $pat = $null; try { if ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$pat)) { return "$($pat.Current.ToggleState)" -eq 'On' }; if ($e.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$pat)) { return [bool]$pat.Current.IsSelected } } catch { Write-Verbose $_.Exception.Message }; $null }
function Get-MfName($root, [string]$Id) { $e = Find-MfById $root $Id; if ($e) { try { $e.Current.Name } catch { '' } } else { $null } }
function Get-MfAppRoot([int]$ProcessId) { $cond = New-Object System.Windows.Automation.PropertyCondition ([System.Windows.Automation.AutomationElement]::ProcessIdProperty), $ProcessId; foreach ($e in @([System.Windows.Automation.AutomationElement]::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $cond))) { try { if ($e.Current.Name -like 'MomentForge*') { return $e } } catch { continue } }; $null }
function Get-MfTitle($p) { $r = Get-MfAppRoot $p.Id; if ($r) { try { $r.Current.Name } catch { '' } } else { '' } }
function Wait-MfTitle($p, [string]$Want, [double]$Seconds = 5) { $sw = [Diagnostics.Stopwatch]::StartNew(); $t = ''; while ($sw.Elapsed.TotalSeconds -lt $Seconds) { $t = Get-MfTitle $p; if ($t -eq $Want) { break }; Start-Sleep -Milliseconds 150 }; $t }
function Get-MfLangFile([string]$Data) { $f = Join-Path $Data 'settings/language.txt'; if (-not (Test-Path -LiteralPath $f)) { return 'missing' }; $l = @(Get-Content -LiteralPath $f) | Where-Object { $_ -like 'language=*' } | Select-Object -First 1; if ($l) { $l.Substring(9) } else { 'other' } }
function Start-MfLibrary([string]$Data, [string]$EvLog, [string]$UiLanguages, [string]$Scope = 'own:1:1') {
    $la = @('--data-dir', (& $q $Data), '--no-scan', '--no-watch', '--no-audio', '--no-thumbs', '--window-size', '1200x800',
        '--rec-scope', $Scope, '--rec-ffmpeg', (& $q $ffmpeg), '--rec-worker', (& $q (Join-Path $bin 'mf-rec-worker.exe')), '--rec-out', (& $q (Join-Path $Data '..\rec')),
        '--rec-event-log', (& $q $EvLog), '--rec-encoder', 'nvenc', '--rec-fps', '30', '--rec-seconds', '60')
    # an empty reading = no option: the REAL Windows reading (LOC-37-A-REAL only)
    if ($UiLanguages) { $la += @('--ui-languages', (& $q $UiLanguages)) }
    $p = Start-Process -FilePath (Join-Path $bin 'mf-library.exe') -ArgumentList $la -PassThru
    $t0 = [Diagnostics.Stopwatch]::StartNew(); $root = $null
    while (-not $root -and $t0.Elapsed.TotalSeconds -lt 25) { Start-Sleep -Milliseconds 300; $root = Get-MfAppRoot $p.Id }
    [pscustomobject]@{ proc = $p; root = $root }
}
function Stop-MfLibrary($l) { if (-not $l -or -not $l.proc) { return @{ code = $null; killed = $false } }; $null = $l.proc.CloseMainWindow(); $k = $false; if (-not $l.proc.WaitForExit(20000)) { $l.proc.Kill(); $l.proc.WaitForExit(); $k = $true }; @{ code = $l.proc.ExitCode; killed = $k } }
function Get-MfStartEvent([string]$EvLog) { $e = Wait-MfEvent $EvLog { $_.event -eq 'language' -and $_.origin -eq 'start' } 0 10; if ($e) { [pscustomobject]@{ setting = $e.setting; lang = $e.lang; basis = $e.basis; system = $e.system; file = $e.file } } else { $null } }
function Get-MfIdNames($root) {
    $n = [ordered]@{}
    $null = Invoke-MfId $root 'mf.rec.open'; $null = Wait-MfById $root 'mf.rec.mode.monitor' 8
    $null = Invoke-MfId $root 'mf.nav.hotkeys'; $null = Wait-MfById $root 'mf.hk.master' 8
    $null = Invoke-MfId $root 'mf.nav.language'; $null = Wait-MfById $root 'mf.lang.option.auto' 8
    Start-Sleep -Milliseconds 600
    foreach ($i in $Ids) { $v = Get-MfName $root $i; if ($null -ne $v) { $n[$i] = $v } }
    [pscustomobject]$n
}

$doc = [ordered]@{ task = 'task037'; generation = $Generation; part = $Part; bin = $bin; started = (Get-Date).ToString('s') }

if ($Part -in 'all', 'auto') {
    $a = [ordered]@{}
    $created = 0
    foreach ($c in @(@('pl', 'pl-PL;en-US'), @('en_gb', 'en-GB;pl-PL'), @('en_ca', 'en-CA'), @('other', 'de-DE;pl-PL'), @('invalid', 'pl_PL'), @('none', 'none'), @('error', 'error:5'), @('real', ''))) {
        $dir = Join-Path $work "auto-$($c[0])"; $data = Join-Path $dir 'data'; New-Item -ItemType Directory -Force -Path $data | Out-Null
        $ev = Join-Path $dir 'events.jsonl'
        $s = [ordered]@{ reading = $c[1] }
        $l = $null
        try {
            $l = Start-MfLibrary $data $ev $c[1]
            if (-not $l.root) { throw 'the mf-library window did not appear' }
            $s.start = Get-MfStartEvent $ev
            $s.title = Get-MfTitle $l.proc
            if ($c[0] -in 'pl', 'en_gb') {
                $s.names = Get-MfIdNames $l.root
                # functional steps by id only: the recorder, hotkey and language windows were opened through their ids (found = the controls inside exist)
                $s.found_by_id = $null -ne (Get-MfProp $s.names 'mf.rec.start') -and $null -ne (Get-MfProp $s.names 'mf.hk.master') -and $null -ne (Get-MfProp $s.names 'mf.lang.option.en')
                if ($c[0] -eq 'en_gb') {
                    $m = [ordered]@{}
                    $null = Invoke-MfId $l.root 'mf.rec.mode.monitor'
                    $le = Wait-MfEvent $ev { $_.event -eq 'monitor-list' } 0 10
                    $m.list_event = [bool]$le
                    Start-Sleep -Milliseconds 800
                    $items = @(Find-MfByPrefix $l.root 'mf.rec.monitor-item.')
                    $m.items = $items.Count
                    if ($items.Count -gt 0) {
                        $null = Invoke-MfEl $items[0]
                        $m.select_event = [bool](Wait-MfEvent $ev { $_.event -eq 'select' -and $_.mode -eq 'monitor' } 0 5)
                        Start-Sleep -Milliseconds 1500
                        $m.workers = @(Get-MfOurProcs 'mf-rec-worker').Count
                        $m.worker_started = Get-MfCount $ev { $_.event -eq 'worker-started' }
                        $st = Find-MfById $l.root 'mf.rec.start'
                        $m.start_enabled = if ($st) { try { [bool]$st.Current.IsEnabled } catch { $null } } else { $null }
                    }
                    $null = Invoke-MfId $l.root 'mf.rec.mode.window'
                    $s.monitor = [pscustomobject]$m
                }
            }
        } catch { $s.error = $_.Exception.Message }
        finally { $x = Stop-MfLibrary $l; $s.exit_code = $x.code; $s.exit_killed = $x.killed }
        if (Test-Path -LiteralPath (Join-Path $data 'settings/language.txt')) { $created++ }
        $a[$c[0]] = [pscustomobject]$s
    }
    $a.files_created = $created
    $doc.auto = [pscustomobject]$a
}

if ($Part -in 'all', 'switch') {
    $s = [ordered]@{}
    $dir = Join-Path $work 'switch'; $data = Join-Path $dir 'data'; New-Item -ItemType Directory -Force -Path (Join-Path $data 'settings') | Out-Null
    "format=1`nmaster=on`ntoggle-recording.binding=Ctrl+Alt+Shift+F24`ntoggle-recording.enabled=on`n" | Set-Content -LiteralPath (Join-Path $data 'settings/hotkeys.txt') -NoNewline -Encoding utf8NoBOM
    $hkFile = Join-Path $data 'settings/hotkeys.txt'
    $ev = Join-Path $dir 'events.jsonl'
    $fx = $null; $l = $null
    try {
        $nonce = -join ((1..16) | ForEach-Object { '{0:x2}' -f (Get-Random -Maximum 256) })
        $so = Join-Path $dir 'fixture-A.out.txt'
        $fx = Start-Process -FilePath (Join-Path $bin 'mf-capwin.exe') -ArgumentList @('--nonce', $nonce, '--w', '1280', '--h', '720', '--hz', '30', '--seconds', '90', '--index-base', "$baseA", '--x', '0', '--y', '0', '--icon') -PassThru -RedirectStandardOutput $so -RedirectStandardError "$so.err"
        $sw = [Diagnostics.Stopwatch]::StartNew(); $ready = $null
        while (-not $ready -and $sw.Elapsed.TotalSeconds -lt 15) { $ready = @(Get-Content -LiteralPath $so -ErrorAction SilentlyContinue) | Where-Object { $_ -like 'READY *' } | Select-Object -First 1; Start-Sleep -Milliseconds 50 }
        if (-not $ready) { throw 'the test window did not become ready' }
        $hwnd = [uint64](($ready -split ' ' | Where-Object { $_ -like 'hwnd=*' }) -replace 'hwnd=', '')
        $created = [uint64](Get-Process -Id $fx.Id).StartTime.ToFileTimeUtc()
        $hkHash = (Get-FileHash -LiteralPath $hkFile -Algorithm SHA256).Hash
        $l = Start-MfLibrary $data $ev 'pl-PL' "own:$($fx.Id):$created"
        if (-not $l.root) { throw 'the mf-library window did not appear' }
        $s.start = Get-MfStartEvent $ev
        $reg = Wait-MfEvent $ev { $_.event -eq 'hotkey-registration' -and $_.state -eq 'registered' } 0 10
        $s.registered = [bool]$reg
        if (-not (Invoke-MfId $l.root 'mf.rec.open' 15)) { throw 'cannot open the recorder by id' }
        # the entry of window A: id prefix + its (untranslated) handle in the entry
        $hex = $hwnd.ToString('X'); $item = $null; $sw = [Diagnostics.Stopwatch]::StartNew()
        while (-not $item -and $sw.Elapsed.TotalSeconds -lt 10) { $item = @(Find-MfByPrefix $l.root 'mf.rec.window-item.') | Where-Object { try { $_.Current.Name.Contains(" · ID $hex") } catch { $false } } | Select-Object -First 1; if (-not $item) { Start-Sleep -Milliseconds 200 } }
        $s.selected_by_id = [bool]$item -and (Invoke-MfEl $item) -and [bool](Wait-MfEvent $ev { $_.event -eq 'select' } 0 5)
        if (-not $s.selected_by_id) { throw 'window A could not be selected by id' }
        Start-Sleep -Milliseconds 500
        $null = Invoke-MfId $l.root 'mf.rec.start'
        $s.recording = [bool](Wait-MfEvent $ev { $_.event -eq 'ui-state' -and $_.state -eq 'recording' } 0 20)
        if (-not $s.recording) { throw 'the recording did not start' }
        $workerPid = @(Get-MfOurProcs 'mf-rec-worker' | ForEach-Object { $_.Id })
        $s.selected_before = "$(Get-MfName $l.root 'mf.rec.selected')".Contains(" · ID $hex")
        $s.mode_before = Get-MfOn $l.root 'mf.rec.mode.window'
        Start-Sleep -Seconds 3
        $before = @(Read-MfEvents $ev).Count
        $null = Invoke-MfId $l.root 'mf.nav.language'
        if (-not (Invoke-MfId $l.root 'mf.lang.option.en' 8)) { throw 'cannot choose English by id' }
        $se = Wait-MfEvent $ev { $_.event -eq 'language' -and $_.origin -eq 'user' } 0 8
        $s.switch_event = if ($se) { [pscustomobject]@{ origin = $se.origin; setting = $se.setting; lang = $se.lang } } else { $null }
        $s.title_after = Wait-MfTitle $l.proc $TitleEn 5
        Start-Sleep -Milliseconds 400
        $s.status_en = "$(Get-MfName $l.root 'mf.rec.status')".StartsWith('Recording state: Recording')
        $s.file_after_switch = Get-MfLangFile $data
        Start-Sleep -Seconds 3
        # the side effects between the switch and the stop request
        $mid = @(Read-MfEvents $ev | Select-Object -Skip $before)
        $cnt = { param($k) @($mid | Where-Object { $_.event -eq $k }).Count }
        $s.side = [pscustomobject]@{ ui_state = (& $cnt 'ui-state'); mode = (& $cnt 'mode'); select = (& $cnt 'select'); dropped = (& $cnt 'selection-dropped'); worker_started = (& $cnt 'worker-started'); worker_exited = (& $cnt 'worker-exited')
            hk_registration = (& $cnt 'hotkey-registration'); hk_service = (& $cnt 'hotkey-service'); hk_config = (& $cnt 'hotkey-config'); language = (& $cnt 'language') }
        $s.hotkeys_same = (Get-FileHash -LiteralPath $hkFile -Algorithm SHA256).Hash -eq $hkHash
        $nowPid = @(Get-MfOurProcs 'mf-rec-worker' | ForEach-Object { $_.Id })
        $s.selected_after = "$(Get-MfName $l.root 'mf.rec.selected')".Contains(" · ID $hex")
        $s.mode_after = Get-MfOn $l.root 'mf.rec.mode.window'
        $s.same_worker = $workerPid.Count -eq 1 -and $nowPid.Count -eq 1 -and $workerPid[0] -eq $nowPid[0]
        # the hotkey in English: WM_HOTKEY to the own registrar thread with the id of the registration
        $c0 = Get-MfCount $ev { $_.event -eq 'command' -and $_.origin -eq 'hotkey' }
        $null = & (Join-Path $bin 'mf-hotkey-post.exe') $l.proc.Id ([int64]$reg.thread) ([int]$reg.id) $lpW 2>&1
        $hc = Wait-MfEvent $ev { $_.event -eq 'command' -and $_.origin -eq 'hotkey' } $c0 8
        $s.hotkey_command = if ($hc) { [pscustomobject]@{ origin = $hc.origin; cmd = $hc.cmd; outcome = $hc.outcome } } else { $null }
        $en = Wait-MfEvent $ev { $_.event -eq 'ended' } 0 25
        $s.ended = if ($en) { [pscustomobject]@{ reason = $en.reason; ok = $en.ok } } else { $null }
        # the hotkey panel and the master switch by ids, then a language change and back (LOC-37-S-MASTER)
        $m = [ordered]@{}
        try {
            if (-not (Find-MfById $l.root 'mf.hk.master')) { $null = Invoke-MfId $l.root 'mf.nav.hotkeys' }
            if (-not (Wait-MfById $l.root 'mf.hk.master' 8)) { throw 'the hotkey panel did not open by id' }
            Start-Sleep -Milliseconds 400
            $m.binding_en = Get-MfName $l.root 'mf.hk.binding.toggle-recording'
            $r0 = Get-MfCount $ev { $_.event -eq 'hotkey-registration' -and $_.state -eq 'registered' }
            $null = Invoke-MfId $l.root 'mf.hk.master'
            $m.off_event = [bool](Wait-MfEvent $ev { $_.event -eq 'hotkey-config' -and $_.master -eq $false } 0 6)
            Start-Sleep -Milliseconds 800
            $null = Invoke-MfId $l.root 'mf.hk.master'
            $m.on_event = [bool](Wait-MfEvent $ev { $_.event -eq 'hotkey-config' -and $_.master -eq $true } 0 6)
            $m.reregistered = [bool](Wait-MfEvent $ev { $_.event -eq 'hotkey-registration' -and $_.state -eq 'registered' } $r0 8)
            Start-Sleep -Milliseconds 800
            $rr = Get-MfCount $ev { $_.event -eq 'hotkey-registration' }
            if (-not (Find-MfById $l.root 'mf.lang.option.pl')) { $null = Invoke-MfId $l.root 'mf.nav.language' }
            $u0 = Get-MfCount $ev { $_.event -eq 'language' -and $_.origin -eq 'user' }
            if (-not (Invoke-MfId $l.root 'mf.lang.option.pl' 8)) { throw 'cannot choose Polish by id' }
            $pe = Wait-MfEvent $ev { $_.event -eq 'language' -and $_.origin -eq 'user' } $u0 8
            $m.pl_event = [bool]($pe -and $pe.lang -eq 'pl')
            Start-Sleep -Milliseconds 1500
            $m.reg_after_pl = (Get-MfCount $ev { $_.event -eq 'hotkey-registration' }) - $rr
            $m.binding_pl = Get-MfName $l.root 'mf.hk.binding.toggle-recording'
            $ml = @(Get-Content -LiteralPath $hkFile) | Where-Object { $_ -like 'master=*' } | Select-Object -First 1
            $m.master_file = if ($ml) { $ml.Substring(7) } else { 'missing' }
            $null = Invoke-MfId $l.root 'mf.lang.option.en' 8
            $ee = Wait-MfEvent $ev { $_.event -eq 'language' -and $_.origin -eq 'user' } ($u0 + 1) 8
            $m.en_again = [bool]($ee -and $ee.lang -eq 'en')
        } catch { $m.error = $_.Exception.Message }
        $s.master = [pscustomobject]$m
    } catch { $s.error = $_.Exception.Message }
    finally {
        $x = Stop-MfLibrary $l; $s.exit_code = $x.code; $s.exit_killed = $x.killed
        Start-Sleep -Milliseconds 1000
        $s.left = @(Get-MfOurProcs | Where-Object { $_.ProcessName -ne 'mf-capwin' }).Count
        if ($fx -and -not $fx.HasExited) { try { $fx.Kill() } catch { Write-Verbose 'ended' } }
    }
    # the file: every picture number must belong to window A (base 0x10000000, within 0x100000)
    $recDir = @(Get-ChildItem -LiteralPath (Join-Path $dir 'rec') -Directory -ErrorAction SilentlyContinue | Select-Object -First 1)
    $file = if ($recDir) { Join-Path $recDir[0].FullName 'seg-000000.mp4' } else { Join-Path $dir 'rec/none.mp4' }
    $f = [ordered]@{ file_exists = (Test-Path -LiteralPath $file) }
    if ($f.file_exists) {
        $o = & (Join-Path $bin 'mf-cap-run.exe') inspect --file $file --ffmpeg $ffmpeg --ffprobe $ffprobe --fps 30 2>$null | Where-Object { $_.StartsWith('{') } | Select-Object -Last 1
        $j = if ($o) { try { $o | ConvertFrom-Json -Depth 20 } catch { $null } } else { $null }
        $f.analysis = $j.analysis
        $idx = @($j.indices)
        $f.chosen = @($idx | Where-Object { $null -ne $_ -and [int64]$_ -ge $baseA -and [int64]$_ -lt $baseA + 0x100000 }).Count
        $f.other = $idx.Count - $f.chosen
    }
    $s.file = [pscustomobject]$f
    # restart 1: the manual choice survives; back to Automatic
    if (-not (Get-MfProp ([pscustomobject]$s) 'error')) {
        $r1 = [ordered]@{}; $ev1 = Join-Path $dir 'events-restart1.jsonl'; $l1 = $null
        try {
            $l1 = Start-MfLibrary $data $ev1 'pl-PL'
            if (-not $l1.root) { throw 'the mf-library window did not appear' }
            $r1.start = Get-MfStartEvent $ev1
            $r1.title = Get-MfTitle $l1.proc
            $null = Invoke-MfId $l1.root 'mf.nav.language'
            $null = Invoke-MfId $l1.root 'mf.lang.option.auto' 8
            $ae = Wait-MfEvent $ev1 { $_.event -eq 'language' -and $_.origin -eq 'user' } 0 8
            $r1.auto_event = if ($ae) { [pscustomobject]@{ origin = $ae.origin; setting = $ae.setting; lang = $ae.lang } } else { $null }
            $r1.title_after = Wait-MfTitle $l1.proc $TitlePl 5
            $r1.file_after = Get-MfLangFile $data
        } catch { $r1.error = $_.Exception.Message }
        finally { $null = Stop-MfLibrary $l1 }
        $s.restart1 = [pscustomobject]$r1
        $r2 = [ordered]@{}; $ev2 = Join-Path $dir 'events-restart2.jsonl'; $l2 = $null
        try {
            $l2 = Start-MfLibrary $data $ev2 'pl-PL'
            if (-not $l2.root) { throw 'the mf-library window did not appear' }
            $r2.start = Get-MfStartEvent $ev2
            $r2.title = Get-MfTitle $l2.proc
        } catch { $r2.error = $_.Exception.Message }
        finally { $null = Stop-MfLibrary $l2 }
        $s.restart2 = [pscustomobject]$r2
    }
    $doc.switch = [pscustomobject]$s
}

if ($Part -in 'all', 'damaged') {
    $d = [ordered]@{}
    $dir = Join-Path $work 'damaged'; $data = Join-Path $dir 'data'; New-Item -ItemType Directory -Force -Path (Join-Path $data 'settings') | Out-Null
    $lf = Join-Path $data 'settings/language.txt'
    "format=1`nlanguage=klingon`n" | Set-Content -LiteralPath $lf -NoNewline -Encoding utf8NoBOM
    $h0 = (Get-FileHash -LiteralPath $lf -Algorithm SHA256).Hash
    $ev = Join-Path $dir 'events.jsonl'; $l = $null
    try {
        $l = Start-MfLibrary $data $ev 'en-US'
        if (-not $l.root) { throw 'the mf-library window did not appear' }
        $d.start = Get-MfStartEvent $ev
        $d.title = Get-MfTitle $l.proc
    } catch { $d.error = $_.Exception.Message }
    finally { $x = Stop-MfLibrary $l; $d.exit_code = $x.code }
    $d.file_same = (Test-Path -LiteralPath $lf) -and (Get-FileHash -LiteralPath $lf -Algorithm SHA256).Hash -eq $h0
    $doc.damaged = [pscustomobject]$d
}

$doc.finished = (Get-Date).ToString('s')
$v = Invoke-MfEvaluate ([pscustomobject]$doc)
$doc.verdicts = $v
$doc.summary = [ordered]@{ PASS = @($v | Where-Object status -eq 'PASS').Count; FAIL = @($v | Where-Object status -eq 'FAIL').Count; BLOCKED = @($v | Where-Object status -eq 'BLOCKED').Count; 'NOT RUN' = @($v | Where-Object status -eq 'NOT RUN').Count }
[pscustomobject]$doc | ConvertTo-Json -Depth 40 | Set-Content -LiteralPath $Out -Encoding utf8
$v | Format-Table -AutoSize | Out-String -Width 220 | Write-Output
"summary: $($doc.summary | ConvertTo-Json -Compress)"
exit $(if ($doc.summary.FAIL -eq 0 -and $doc.summary.BLOCKED -eq 0 -and $doc.summary.'NOT RUN' -eq 0) { 0 } else { 1 })
