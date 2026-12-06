<#
.SYNOPSIS
  FFI-R01 (Task 014): ABI and load-safety control of the native FFmpeg components, all local.
  1. struct offsets of crates/player-ffmpeg/src/ffi.rs against the real headers (check-ffmpeg-offsets.ps1);
  2. the SHA-256 pins in ffi.rs (PINNED_DLLS) against an INDEPENDENT implementation (Get-FileHash, i.e. the Windows crypto stack), so the crate's own
     SHA-256 is never the only judge of the DLLs;
  3. the folder of the DLLs: not a reparse point; principals that can write there (diagnostic: an account that can write to the folder can replace
     DLLs between process runs - the exclusive handle of verify_pinned protects only while the process holds it);
  4. only the four pinned DLLs are loaded by the crate (the list in ffi.rs equals the four expected names).
  Exit 0 = checks 1, 2, 4 PASS (check 3 is reported, never silently ignored: WARN when write access beyond Administrators/SYSTEM/owner exists).
#>
param([string]$Root = '', [string]$DllDir = '')
$ErrorActionPreference = 'Stop'
if (-not $Root) { $Root = Split-Path -Parent $PSScriptRoot }
$ffi = Join-Path $Root 'crates/player-ffmpeg/src/ffi.rs'
if (-not $DllDir) {
    $b = Get-ChildItem -LiteralPath (Join-Path $Root 'tools/ffmpeg-lgpl') -Recurse -Directory -Filter bin -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($b) { $DllDir = $b.FullName }
}
$fail = 0
function Write-MfNative([string]$Status, [string]$Text) { Write-Host ("[{0}] {1}" -f $Status, $Text); if ($Status -eq 'FAIL') { $script:fail++ } }

& pwsh -NoProfile -File (Join-Path $PSScriptRoot 'check-ffmpeg-offsets.ps1') *> $null
Write-MfNative $(if ($LASTEXITCODE -eq 0) { 'PASS' } else { 'FAIL' }) "FFI-R01.1 struct offsets against the headers (check-ffmpeg-offsets.ps1 exit $LASTEXITCODE)"

$text = Get-Content -LiteralPath $ffi -Raw
$m = [regex]::Matches($text, '"([A-Za-z0-9._-]+\.dll)",\s*"([0-9A-Fa-f]{64})"')
$pins = @($m | ForEach-Object { [pscustomobject]@{ name = $_.Groups[1].Value; sha = $_.Groups[2].Value.ToUpperInvariant() } })
$expected = 'avutil-60.dll', 'swresample-6.dll', 'avcodec-62.dll', 'avformat-62.dll'
$names = @($pins | ForEach-Object { $_.name })
$sameSet = ($pins.Count -eq 4) -and (@($expected | Where-Object { $names -notcontains $_ }).Count -eq 0)
Write-MfNative $(if ($sameSet) { 'PASS' } else { 'FAIL' }) "FFI-R01.4 pinned set in ffi.rs = $($names -join ', ')"

if (-not $DllDir -or -not (Test-Path -LiteralPath $DllDir)) { Write-MfNative 'BLOCKED' 'FFI-R01.2/3 DLL folder not found (tools/ffmpeg-lgpl is not in the tree)'; exit 2 }
foreach ($p in $pins) {
    $f = Join-Path $DllDir $p.name
    if (-not (Test-Path -LiteralPath $f)) { Write-MfNative 'FAIL' "FFI-R01.2 $($p.name) missing in $DllDir"; continue }
    $h = (Get-FileHash -LiteralPath $f -Algorithm SHA256).Hash.ToUpperInvariant()
    Write-MfNative $(if ($h -eq $p.sha) { 'PASS' } else { 'FAIL' }) "FFI-R01.2 $($p.name): pin $($p.sha.Substring(0, 12)) vs Windows SHA-256 $($h.Substring(0, 12))"
}
$dirItem = Get-Item -LiteralPath $DllDir
Write-MfNative $(if (-not ($dirItem.Attributes -band [IO.FileAttributes]::ReparsePoint)) { 'PASS' } else { 'FAIL' }) 'FFI-R01.3a the DLL folder is not a reparse point'
$acl = Get-Acl -LiteralPath $DllDir
$writeMask = [Security.AccessControl.FileSystemRights]::Write -bor [Security.AccessControl.FileSystemRights]::Modify -bor [Security.AccessControl.FileSystemRights]::FullControl -bor [Security.AccessControl.FileSystemRights]::CreateFiles -bor [Security.AccessControl.FileSystemRights]::WriteData
function Get-MfSidValue($Identity) { try { $Identity.Translate([Security.Principal.SecurityIdentifier]).Value } catch { [string]$Identity.Value } }
# locale-independent: well-known SIDs of SYSTEM, Administrators, TrustedInstaller (and the owner of the folder)
$trustedSids = @('S-1-5-18', 'S-1-5-32-544', 'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464', (Get-MfSidValue ([Security.Principal.NTAccount]$acl.Owner)))
$others = @($acl.Access | Where-Object { $_.AccessControlType -eq 'Allow' -and ($_.FileSystemRights -band $writeMask) -and ($trustedSids -notcontains (Get-MfSidValue $_.IdentityReference)) } | ForEach-Object { $_.IdentityReference.Value } | Sort-Object -Unique)
if ($others.Count -eq 0) { Write-MfNative 'PASS' 'FFI-R01.3b write access to the DLL folder: only SYSTEM, Administrators, TrustedInstaller and the owner' }
else { Write-MfNative 'WARN' "FFI-R01.3b other principals can write to the DLL folder ($($others.Count): $($others -join ', ')) - between process runs a DLL could be replaced by them; the hash check and the exclusive handle stop it at load time, not before the next start" }
Write-Host "FFI-R01: $fail FAIL"
exit $(if ($fail) { 1 } else { 0 })
