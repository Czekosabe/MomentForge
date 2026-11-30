# Lokalna instalacja narzędzi łańcucha dostaw (zgoda właściciela, Task 003). Nie modyfikuje PATH ani globalnego Cargo.
# Użycie: pwsh -File scripts/install-cargo-tools.ps1   (instaluje do tools/cargo-tools, ignorowanego przez Git)
# Wersje przypięte poniżej po weryfikacji (rustc 1.100.1 z rust-toolchain.toml); zmiana wersji = świadoma zmiana + wpis w docs/DEPENDENCIES.md.
param([string]$AuditVersion = '', [string]$DenyVersion = '')
$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
Set-Location $repo
. (Join-Path $PSScriptRoot 'env.ps1')
$root = Join-Path $repo 'tools/cargo-tools'
New-Item -ItemType Directory -Force -Path $root | Out-Null
foreach ($t in @(@('cargo-audit', $AuditVersion), @('cargo-deny', $DenyVersion))) {
    $a = @('install', '--locked', '--root', $root, $t[0])
    if ($t[1]) { $a += @('--version', $t[1]) }
    & cargo @a
    if ($LASTEXITCODE -ne 0) { Write-Error "install of $($t[0]) failed (exit $LASTEXITCODE)"; exit 1 }
}
& (Join-Path $root 'bin/cargo-audit.exe') audit --version
& (Join-Path $root 'bin/cargo-deny.exe') deny --version
