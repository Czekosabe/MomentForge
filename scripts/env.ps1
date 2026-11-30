# Dot-source this file to make the Rust toolchain usable in the CURRENT PowerShell session only:
#     . .\scripts\env.ps1
# MomentForge never modifies the user/system PATH (decision D-010/D-015); rustup was installed with --no-modify-path.
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
if (-not (Test-Path -LiteralPath (Join-Path $cargoBin 'cargo.exe'))) {
    Write-Warning "cargo not found in $cargoBin - Rust is not installed for this user (see docs/ENVIRONMENT.md)."
} elseif (($env:Path -split ';') -notcontains $cargoBin) {
    $env:Path = "$cargoBin;$env:Path"
}
# Keep Cargo output language-neutral and colourless for logs; no network access policy is changed here.
$env:CARGO_TERM_COLOR = 'never'
