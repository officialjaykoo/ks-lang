# HTTP server benchmark: `examples/http` (Pado) against `bench/http/rust_safe`, on loopback.
# Every round runs each case once with each server, always in a fresh server process, and the server
# that goes first alternates. Rounds that are complete when -StopAfterMinutes is over still count.
# The result is x-times Rust: pado req/s / rust req/s, each the median over the rounds.
# The default masks are for an i3-1315U (logical CPUs 0-3: two P-cores with two threads each, 4-7:
# four E-cores): the server gets one thread of each P-core, the load generator the E-cores.
param(
    [int]$Rounds = 10,
    [int]$WarmupMs = 1000,
    [int]$MeasuredMs = 5000,
    [int]$ServerMask = 0x05,
    [int]$ServerCores = 2,
    [int]$LoadMask = 0xF0,
    [double]$StopAfterMinutes = 25,
    [switch]$NoCsv
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$inv = [System.Globalization.CultureInfo]::InvariantCulture
. (Join-Path $repoRoot "scripts\devenv.ps1") | Out-Null

$env:RUSTFLAGS = "-C target-cpu=native"
$benchToml = Join-Path $repoRoot "bench\Cargo.toml"
python (Join-Path $repoRoot "bench\code\run.py") build
if ($LASTEXITCODE -ne 0) { throw "the build of pado failed" }
cargo build --release --manifest-path $benchToml -p http-rust-safe -p http-loadgen --quiet
if ($LASTEXITCODE -ne 0) { throw "cargo build of the Rust server or the load generator failed" }
$buildDir = Join-Path $PSScriptRoot "build"
New-Item -ItemType Directory -Force $buildDir | Out-Null
$padoServer = Join-Path $buildDir "http-pado.exe"
& (Join-Path $repoRoot "bench\code\build\pado.exe") build (Join-Path $repoRoot "examples\http\main.pa") -o $padoServer
if ($LASTEXITCODE -ne 0) { throw "pado build of the server failed" }
$servers = [ordered]@{ pado = $padoServer; rust = Join-Path $repoRoot "bench\target\release\http-rust-safe.exe" }
$loadgen = Join-Path $repoRoot "bench\target\release\http-loadgen.exe"

$cases = @(
    @{ Name = "plaintext-1c"; Path = "/plaintext"; Connections = 1; Pipeline = 1 }
    @{ Name = "plaintext-${ServerCores}c"; Path = "/plaintext"; Connections = $ServerCores; Pipeline = 1 }
    @{ Name = "json-1c"; Path = "/json"; Connections = 1; Pipeline = 1 }
    @{ Name = "json-${ServerCores}c"; Path = "/json"; Connections = $ServerCores; Pipeline = 1 }
    @{ Name = "plaintext-${ServerCores}c-pipeline16"; Path = "/plaintext"; Connections = $ServerCores; Pipeline = 16 }
)

function Invoke-One($case, [string]$exe) {
    $info = [System.Diagnostics.ProcessStartInfo]::new($exe, "0 $($case.Connections)")
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $server = [System.Diagnostics.Process]::Start($info)
    try {
        $server.ProcessorAffinity = [IntPtr]$ServerMask
        $line = $server.StandardOutput.ReadLine()
        if ($line -notmatch '^listening on 127\.0\.0\.1:(\d+)$') { throw "unexpected first line from ${exe}: '$line'" }
        # The load generator inherits the CPUs of this script.
        $out = & $loadgen $Matches[1] $case.Path $case.Connections $case.Pipeline $WarmupMs $MeasuredMs
        if ($LASTEXITCODE -ne 0) { throw "the load generator failed for $($case.Name) with $exe" }
        $server.Refresh()
        if ($server.HasExited) { throw "$exe stopped during $($case.Name)" }
        $r = $out | ConvertFrom-Json
        # Only the server's own work: it leaves out the client and the waiting between them.
        $r | Add-Member cpu_us ($server.TotalProcessorTime.TotalMilliseconds * 1000 / $r.all_requests)
        $r | Add-Member user_us ($server.UserProcessorTime.TotalMilliseconds * 1000 / $r.all_requests)
        return $r
    } finally {
        if (-not $server.HasExited) { $server.Kill() }
        $server.WaitForExit()
        $server.Dispose()
    }
}

function Get-Median([double[]]$values) {
    $s = @($values | Sort-Object)
    $mid = [int][math]::Floor($s.Count / 2)
    if ($s.Count % 2) { $s[$mid] } else { ($s[$mid - 1] + $s[$mid]) / 2 }
}

# Standard deviation in percent of the mean.
function Get-SigmaPercent([double[]]$values) {
    if ($values.Count -lt 2) { return 0.0 }
    $mean = ($values | Measure-Object -Average).Average
    $sq = 0.0
    foreach ($x in $values) { $sq += ($x - $mean) * ($x - $mean) }
    100 * [math]::Sqrt($sq / ($values.Count - 1)) / $mean
}

$self = [System.Diagnostics.Process]::GetCurrentProcess()
$oldAffinity = $self.ProcessorAffinity
$clock = [System.Diagnostics.Stopwatch]::StartNew()
$results = [System.Collections.Generic.List[object]]::new()
$finished = 0
$runs = 0
Write-Host ("server CPUs 0x{0:X}, load generator CPUs 0x{1:X}, {2} rounds x {3} cases x 2 servers" -f $ServerMask, $LoadMask, $Rounds, $cases.Count)
try {
    $self.ProcessorAffinity = [IntPtr]$LoadMask
    :rounds for ($round = 0; $round -lt $Rounds; $round++) {
        $ofRound = @()
        for ($c = 0; $c -lt $cases.Count; $c++) {
            $order = if (($round + $c) % 2) { @("rust", "pado") } else { @("pado", "rust") }
            foreach ($lang in $order) {
                if ($clock.Elapsed.TotalMinutes -ge $StopAfterMinutes) {
                    Write-Host "Time is over: round $($round + 1) is left out."
                    break rounds
                }
                $r = Invoke-One $cases[$c] $servers[$lang]
                $runs++
                $ofRound += [pscustomobject]@{ Case = $cases[$c].Name; Lang = $lang; R = $r }
                Write-Host ([string]::Format($inv, "{0,2} {1,-25} {2,-4} {3,9:F0} req/s  p50={4:F1} p99={5:F1} us  server cpu={6:F2} user={7:F2} us/req",
                    ($round + 1), $cases[$c].Name, $lang, $r.req_s, $r.p50_us, $r.p99_us, $r.cpu_us, $r.user_us))
            }
        }
        $results.AddRange($ofRound)
        $finished++
    }
} finally {
    $self.ProcessorAffinity = $oldAffinity
}
if ($finished -eq 0) { throw "no complete round" }

Write-Host ("`n{0} complete rounds, {1} runs, {2:F1} minutes. Medians:" -f $finished, $runs, $clock.Elapsed.TotalMinutes)
$csvPath = Join-Path $repoRoot "bench\results\http.csv"
if (-not $NoCsv -and -not (Test-Path $csvPath)) {
    Set-Content $csvPath "date,commit,case,rounds,pado_req_s,rust_req_s,x_times_rust,pado_sigma_pct,rust_sigma_pct,pado_p50_us,rust_p50_us,pado_p99_us,rust_p99_us,pado_cpu_us,rust_cpu_us,pado_user_us,rust_user_us" -Encoding UTF8
}
$date = (Get-Date).ToString("yyyy-MM-dd")
$commit = (git -C $repoRoot rev-parse --short HEAD).Trim()
foreach ($case in $cases) {
    $m = @{}
    foreach ($lang in $servers.Keys) {
        $rs = @($results | Where-Object { $_.Case -eq $case.Name -and $_.Lang -eq $lang } | ForEach-Object { $_.R })
        foreach ($f in "req_s", "p50_us", "p99_us", "cpu_us", "user_us") { $m["$lang.$f"] = Get-Median @($rs.$f) }
        $m["$lang.sigma"] = Get-SigmaPercent @($rs.req_s)
    }
    $ratio = $m["pado.req_s"] / $m["rust.req_s"]
    $noisy = if ($m["pado.sigma"] -gt 5 -or $m["rust.sigma"] -gt 5) { " [NOISY: sigma > 5%]" } else { "" }
    $slower = if ($ratio -lt 1) { " [BELOW 1.0x]" } else { "" }
    Write-Host ([string]::Format($inv, "{0,-25} {1:F3}x Rust | req/s {2:F0} vs {3:F0} | sigma {4:F1}% vs {5:F1}% | p50 {6:F1} vs {7:F1} us | p99 {8:F1} vs {9:F1} us | server cpu/req {10:F2} vs {11:F2} us (user {12:F2} vs {13:F2}){14}{15}",
        $case.Name, $ratio, $m["pado.req_s"], $m["rust.req_s"], $m["pado.sigma"], $m["rust.sigma"], $m["pado.p50_us"], $m["rust.p50_us"],
        $m["pado.p99_us"], $m["rust.p99_us"], $m["pado.cpu_us"], $m["rust.cpu_us"], $m["pado.user_us"], $m["rust.user_us"], $slower, $noisy))
    if (-not $NoCsv) {
        Add-Content $csvPath ([string]::Format($inv, "{0},{1},{2},{3},{4:F0},{5:F0},{6:F4},{7:F2},{8:F2},{9:F2},{10:F2},{11:F2},{12:F2},{13:F3},{14:F3},{15:F3},{16:F3}",
            $date, $commit, $case.Name, $finished, $m["pado.req_s"], $m["rust.req_s"], $ratio, $m["pado.sigma"], $m["rust.sigma"], $m["pado.p50_us"], $m["rust.p50_us"],
            $m["pado.p99_us"], $m["rust.p99_us"], $m["pado.cpu_us"], $m["rust.cpu_us"], $m["pado.user_us"], $m["rust.user_us"])) -Encoding UTF8
    }
}
