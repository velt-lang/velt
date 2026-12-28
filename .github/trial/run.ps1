$env:VELT_THREADS = "4"
netsh int ipv4 show dynamicport tcp
velt --version
velt build churn.velt -o churn.exe
if (-not (Test-Path churn.exe)) { "NOT BUILT"; exit 1 }
function Waiting { $t = netstat -ano -p tcp | Select-String "TIME_WAIT"; "  TIME_WAIT: $($t.Count)"; $t | ForEach-Object { $c = -split $_.Line.Trim(); "$($c[1] -replace ':\d+$','') -> $($c[2] -replace ':\d+$','')" } | Group-Object | Sort-Object Count -Descending | Select-Object -First 6 | ForEach-Object { "    $($_.Count) $($_.Name)" } }
foreach ($n in 1, 8) {
  "== $n address(es)"; Waiting
  foreach ($run in 1..6) { .\churn.exe $n; Waiting }
  "waiting for the closed connections to go"; Start-Sleep 150
}
"== the test's own way: VELT_SCHED_LEAD"; $env:VELT_SCHED_LEAD = "1"; foreach ($run in 1..6) { .\churn.exe 1 }; Waiting
