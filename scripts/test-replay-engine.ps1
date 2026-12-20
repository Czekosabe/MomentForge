#requires -Version 7.0
<#
.SYNOPSIS
  Runs the real-process integration tests of the Instant Replay engine (Task 049): the real FFmpeg/NVENC, synthetic material only, release build.
.DESCRIPTION
  These tests are #[ignore]d in the ordinary workspace test run because each starts the encoder for 20-60 s. They go through scripts/resource-guard.ps1
  (sequential, resource check). Nothing is captured: the source is the built-in generator. Logs: <LogDir>/replay-engine-it.log (+ .err).
#>
[CmdletBinding()]
param(
  [string]$LogDir = 'perf-results/task049',
  [string]$Filter = '',
  [ValidateSet('engine', 'app', 'soak', 'wgc', 'cost')][string]$Target = 'engine'
)
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
$cargo = Join-Path $env:USERPROFILE '.cargo/bin/cargo.exe'
$args2 = @('test', '--release', '-p', 'replay-engine', '--test', 'first_clip', '--test', 'engine_it', '--test', 'probe', '--test', 'exact_it', '--test', 'failures_it', '--', '--ignored', '--test-threads=1', '--nocapture')
if ($Target -eq 'cost') {
  # the cost scenarios: run them with the sampler (scripts/sample-replay-cost.ps1 -RootNamePattern 'cost_it*') beside them
  $args2 = @('test', '--release', '-p', 'replay-engine', '--test', 'cost_it', '--', '--ignored', '--test-threads=1', '--nocapture')
}
if ($Target -eq 'soak') {
  $args2 = @('test', '--release', '-p', 'replay-engine', '--test', 'soak_it', '--', '--ignored', '--test-threads=1', '--nocapture')
}
if ($Target -eq 'wgc') {
  # OUR OWN test window through Windows.Graphics.Capture (mf-capwin), never another window; the test lives in the capture crate
  $args2 = @('test', '--release', '-p', 'capture-win', '--test', 'wgc_replay_it', '--', '--ignored', '--test-threads=1', '--nocapture')
}
if ($Target -eq 'app') {
  # the panel + controller + real engine tests live in the application crate (a binary crate: unit tests of `mf-library`, never distributed)
  $args2 = @('test', '--release', '-p', 'library-app', '--bin', 'mf-library', '--', '--ignored', '--test-threads=1', '--nocapture')
}
if ($Filter) { $args2 += $Filter }
& pwsh -NoProfile -File scripts/resource-guard.ps1 -Action Run -Name 'replay-engine-it' -Class Heavy -FilePath $cargo -ArgumentList ($args2 -join ',') -LogPath "$LogDir/replay-engine-it.log"
exit $LASTEXITCODE
