# Refcount counters per benchmark (docs/internals/design/semantics.md "Runtime cost"): builds
# every bench/*.velt (and bench/async/*.velt) in LLVM release mode with a *debug* compiler (whose
# programs have std's counters, also with `--release`) and runs it with VELT_RC_STATS=1.
#
#   pwsh bench/rc_stats.ps1        # needs `cargo build -p veltc --bin velt`
param([string]$Only = "")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root "target" }
$velt = Join-Path $target "debug/velt.exe"
$out = Join-Path $target "bench-rc"
New-Item -ItemType Directory -Force $out | Out-Null
Write-Output "| benchmark | retain | release | heap alloc | heap free |"
Write-Output "|---|---|---|---|---|"
$srcs = @(Get-ChildItem (Join-Path $root "bench") -Filter *.velt) + @(Get-ChildItem (Join-Path $root "bench/async") -Filter *.velt)
foreach ($src in $srcs | Sort-Object Name) {
    if ($Only -and $src.BaseName -ne $Only) { continue }
    $exe = Join-Path $out "$($src.BaseName).exe"
    & $velt build --release --backend llvm $src.FullName -o $exe
    if ($LASTEXITCODE -ne 0) { throw "build failed: $($src.Name)" }
    $env:VELT_RC_STATS = "1"
    $line = (& $exe 2>&1 | Select-String "rc stats:" | Select-Object -Last 1).ToString()
    Remove-Item Env:VELT_RC_STATS
    $n = [regex]::Matches($line, "=(\d+)") | ForEach-Object { $_.Groups[1].Value }
    Write-Output ("| {0} | {1} | {2} | {3} | {4} |" -f $src.BaseName, $n[0], $n[1], $n[2], $n[3])
}
Remove-Item Env:VELT_SUPPORT_LIB
