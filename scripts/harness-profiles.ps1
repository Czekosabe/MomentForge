# Named harness profiles (Task 006, H10R). Only EXISTING mf-harness options are used; no code of the harness depends on the name.
#   Standard   - basic process metrics every 1000 ms (CPU, memory, handles, I/O), NO thread counting, NO GPU counters.
#   Gpu        - Standard + per-process GPU counters every 5000 ms (the accepted A11R2 profile).
#   Diagnostic - extended: also the thread count every 5000 ms (+ GPU every 5000 ms). Only for tests that need it; its real
#                cost is reported separately and is NOT judged against the Standard budget. The thread-count code is unchanged.
$script:MfHarnessProfiles = @{
    Standard   = @('--interval-ms', '1000', '--threads-interval-ms', '0')
    Gpu        = @('--interval-ms', '1000', '--threads-interval-ms', '0', '--gpu', '--gpu-interval-ms', '5000')
    Diagnostic = @('--interval-ms', '1000', '--threads-interval-ms', '5000', '--gpu', '--gpu-interval-ms', '5000')
}
function Get-MfHarnessProfileArgs {
    param([Parameter(Mandatory)][ValidateSet('Standard', 'Gpu', 'Diagnostic')][string]$Name)
    return @($script:MfHarnessProfiles[$Name])
}
