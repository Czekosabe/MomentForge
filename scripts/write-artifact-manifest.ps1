#requires -Version 7.0
<#
.SYNOPSIS
  Writes mf-artifacts.txt (FFI-R02, Task 016): the manifest of the ARTIFACT SET of one build of the program folder. The program starts mf-mediahelper.exe only when its
  SHA-256 equals the entry of this manifest (editor::helperguard), so a stale helper from another build, or a file swapped after the build, is refused before launch.
  One set per build: run it again after every build that changes the helper. It is NOT a signature (someone who can write to the folder can rewrite it): it ties the
  helper to its build and lets the program hold the verified file while it runs.
.EXAMPLE
  pwsh -File scripts/write-artifact-manifest.ps1 -Dir target/release
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Dir, [string]$SetId = '', [string[]]$Files = @('mf-mediahelper.exe', 'mf-library.exe', 'mf-edittool.exe'))
$ErrorActionPreference = 'Stop'
$Files = @($Files | ForEach-Object { $_ -split '[,;]' } | Where-Object { $_ })
$full = (Resolve-Path -LiteralPath $Dir).Path
$helper = Join-Path $full 'mf-mediahelper.exe'
if (-not (Test-Path -LiteralPath $helper)) { Write-Host "ERROR: $helper missing"; exit 2 }
$out = Join-Path $full 'mf-artifacts.txt'
$lines = [System.Collections.Generic.List[string]]::new()
$present = @($Files | Where-Object { Test-Path -LiteralPath (Join-Path $full $_) })
$hashes = [ordered]@{}
foreach ($f in $present) { $hashes[$f] = (Get-FileHash -LiteralPath (Join-Path $full $f) -Algorithm SHA256).Hash }
if (-not $SetId) {
    # the set id names the build: a short digest of the listed hashes (the same files always give the same id)
    $sha = [System.Security.Cryptography.SHA256]::Create()
    $bytes = [Text.Encoding]::UTF8.GetBytes((($hashes.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join ';'))
    $SetId = 'set-' + ([BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '').Substring(0, 16).ToLowerInvariant())
}
$lines.Add('# MomentForge artifact set (scripts/write-artifact-manifest.ps1); one set per build. Not a signature.')
$lines.Add("set: $SetId")
foreach ($k in $hashes.Keys) { $lines.Add("$($hashes[$k])  $k") }
# the file is replaced as a whole (a previous manifest of an older build is intentionally superseded)
Set-Content -LiteralPath $out -Value $lines -Encoding ascii
Write-Host "wrote $out ($SetId, $($hashes.Count) files)"
