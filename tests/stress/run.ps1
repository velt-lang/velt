# The run-time stress suite (README.md) on Windows: what run.sh does, in PowerShell. Builds each
# program (debug, and release unless STRESS_MODES says otherwise) with this checkout's `velt`,
# then runs them round after round with a new seed and the next VELT_THREADS / VELT_RESCUE pair
# until STRESS_MINUTES pass. A run fails on a non-zero exit, a missing `ok` line, a
# `velt debug-alloc:` report, unfreed blocks or heap strings (`VELT_RC_STATS=1`), or a run longer
# than STRESS_RUN_LIMIT seconds. Programs marked `// requires: unix` are skipped.
#
#   pwsh tests/stress/run.ps1
#   $env:STRESS_MINUTES = 60; pwsh tests/stress/run.ps1
$ErrorActionPreference = "Stop"

$here = $PSScriptRoot
$root = (Resolve-Path (Join-Path $here "../..")).Path
$minutes = if ($env:STRESS_MINUTES) { [int]$env:STRESS_MINUTES } else { 20 }
$modes = if ($env:STRESS_MODES) { $env:STRESS_MODES -split " " } else { @("debug", "release") }
$only = if ($env:STRESS_ONLY) { $env:STRESS_ONLY -split "," } else { @() }
$limit = if ($env:STRESS_RUN_LIMIT) { [int]$env:STRESS_RUN_LIMIT } else { 300 }
$scale = if ($env:STRESS_SCALE) { $env:STRESS_SCALE } else { "1" }
$out = if ($env:STRESS_OUT) { $env:STRESS_OUT } else { Join-Path $root "target/stress" }
$threadsList = if ($env:STRESS_THREADS) { $env:STRESS_THREADS -split " " } else { @("1", "2", "4", "8") }

$velt = $env:VELT
if (-not $velt) {
  $velt = Join-Path $root "target/debug/velt.exe"
  if (-not (Test-Path $velt)) {
    Push-Location $root
    # `velt build` links the support archive next to it (velt_link `find_runtime_lib`).
    cargo build -q -p veltc -p velt_support
    if ($LASTEXITCODE -ne 0) { exit 1 }
    Pop-Location
  }
}
if (-not $env:VELT_STD) { $env:VELT_STD = Join-Path $root "std" }
New-Item -ItemType Directory -Force -Path (Join-Path $out "bin"), (Join-Path $out "fail") | Out-Null

$programs = @()
$netPrograms = @()
foreach ($f in Get-ChildItem -Path $here -Filter "*.velt") {
  $name = $f.BaseName
  if ($name -eq "common" -or $name -eq "package") { continue }
  if ($only.Count -gt 0 -and -not ($only -contains $name)) { continue }
  if ((Get-Content $f.FullName -TotalCount 3) -match "^// requires: unix") { continue }
  $programs += $name
  if (Select-String -Path $f.FullName -Pattern 'from "velt/(net|http)' -Quiet) { $netPrograms += $name }
}

# Each closed client connection keeps its local port in TIME_WAIT for a while (a minute or two on
# Windows), and a run of tcp or http opens about a thousand. Back to back, the runs used up
# Windows' dynamic port range (16,384 ports) and `connect` failed with os error 10048 (address
# in use) after about 17 runs: the OS's pool, not the run time, was the limit. Before a program
# that connects, wait (bounded) until fewer than $twLimit ports are in TIME_WAIT.
$twLimit = if ($env:STRESS_TIME_WAIT_LIMIT) { [int]$env:STRESS_TIME_WAIT_LIMIT } else { 10000 }
function Wait-PortPool {
  $until = (Get-Date).AddSeconds(300)
  while ($true) {
    # netstat, not Get-NetTCPConnection: that takes tens of seconds with 15,000 sockets.
    $n = @(netstat -an -p tcp | Select-String -SimpleMatch "TIME_WAIT").Count
    if ($n -lt $twLimit -or (Get-Date) -ge $until) { return }
    Start-Sleep -Seconds 2
  }
}
if ($programs.Count -eq 0) { Write-Host "stress: no program selected"; exit 2 }
Write-Host "stress: $($programs -join ' '); modes: $($modes -join ' '); $minutes min; threads: $($threadsList -join ' ')"

foreach ($mode in $modes) {
  foreach ($name in $programs) {
    $exe = Join-Path $out "bin/$name-$mode.exe"
    $buildArgs = @("build")
    if ($mode -eq "release") { $buildArgs += "--release" }
    $buildArgs += @((Join-Path $here "$name.velt"), "-o", $exe)
    & $velt @buildArgs *> (Join-Path $out "bin/$name-$mode.log")
    if ($LASTEXITCODE -ne 0) {
      Write-Host "stress: FAIL build $name ($mode)"
      Get-Content (Join-Path $out "bin/$name-$mode.log")
      exit 1
    }
  }
}

# The leak verdict of `VELT_RC_STATS=1`'s line (`blocks A + alloc S == freed F + free T`). None
# after a caught panic: on Windows its frames have no cleanup pads, and std says so with
# `rc stats: std caught a panic`, as std's test runner skips it (std/test/plan.velt).
function Test-Balanced([string]$errFile) {
  if (Select-String -Path $errFile -Pattern "^rc stats: std caught a panic$" -Quiet) { return $true }
  $line = Select-String -Path $errFile -Pattern "^rc stats: retain=" | Select-Object -Last 1
  if (-not $line) { return $false }
  $m = [regex]::Match($line.Line, "alloc=(\d+) free=(\d+) blocks=(\d+)/(\d+)")
  if (-not $m.Success) { return $false }
  $s = [long]$m.Groups[1].Value; $t = [long]$m.Groups[2].Value
  $a = [long]$m.Groups[3].Value; $f = [long]$m.Groups[4].Value
  return ($a + $s) -eq ($f + $t)
}

$end = (Get-Date).AddMinutes($minutes)
$runs = 0; $fails = 0; $round = 0
$log = Join-Path $out "run.log"
while ((Get-Date) -lt $end) {
  :rounds foreach ($threads in $threadsList) {
    foreach ($rescue in @("0", "1")) {
      foreach ($mode in $modes) {
        foreach ($name in $programs) {
          if ((Get-Date) -ge $end) { break rounds }
          $round++
          $seed = $round * 7919 + ($PID % 1000)
          $envs = @{
            STRESS_SEED = "$seed"; STRESS_SCALE = $scale; VELT_THREADS = $threads
            VELT_RESCUE = $rescue; VELT_RC_STATS = "1"
          }
          if ($mode -eq "debug") { $envs["VELT_DEBUG_ALLOC"] = "1" }
          if ($netPrograms -contains $name) { Wait-PortPool }
          foreach ($k in $envs.Keys) { Set-Item -Path "env:$k" -Value $envs[$k] }
          $exe = Join-Path $out "bin/$name-$mode.exe"
          $p = Start-Process -FilePath $exe -NoNewWindow -PassThru `
            -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
          $done = $p.WaitForExit($limit * 1000)
          foreach ($k in $envs.Keys) { Remove-Item -Path "env:$k" -ErrorAction SilentlyContinue }
          $runs++
          $why = ""
          if (-not $done) {
            $p.Kill($true)
            $why = "no end within ${limit}s"
          } elseif ($p.ExitCode -ne 0) {
            $why = "exit $($p.ExitCode)"
          } elseif ((Get-Content "$log.out" -Tail 1) -ne "ok $name") {
            $why = "no ok line"
          } elseif (Select-String -Path "$log.err" -Pattern "velt debug-alloc:" -Quiet) {
            $why = "debug-alloc report"
          } elseif (-not (Test-Balanced "$log.err")) {
            $why = "leak: $((Select-String -Path "$log.err" -Pattern '^rc stats: ' | Select-Object -Last 1).Line)"
          }
          if ($why) {
            $fails++
            $keep = Join-Path $out "fail/$name-$mode-$seed"
            New-Item -ItemType Directory -Force -Path $keep | Out-Null
            Copy-Item "$log.out" (Join-Path $keep "stdout")
            Copy-Item "$log.err" (Join-Path $keep "stderr")
            $desc = ($envs.GetEnumerator() | Sort-Object Name | ForEach-Object { "$($_.Name)=$($_.Value)" }) -join " "
            Set-Content -Path (Join-Path $keep "command") -Value "$desc $exe"
            Write-Host "stress: FAIL $name ($mode) $desc`: $why"
          }
        }
      }
    }
  }
}
Write-Host "stress: $runs runs, $fails failed (kept in $out/fail)"
if ($fails -gt 0) { exit 1 }
