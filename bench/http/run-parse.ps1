# Parser benchmark, one thread on a P-core: `examples/http/http.ks` against `httparse`.
# "rust" is httparse and the header loop of the Rust server, which does the same work as the KS side;
# "raw" is httparse alone, which does less. Each round runs every command once, in rotating order.
param([int]$Runs = 10, [int]$Warmup = 3, [int]$Mask = 0x03, [int]$ShortRounds = 500000, [int]$LongRounds = 100000)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$inv = [System.Globalization.CultureInfo]::InvariantCulture
. (Join-Path $repoRoot "scripts\devenv.ps1") | Out-Null

$env:RUSTFLAGS = "-C target-cpu=native"
cargo build --release --manifest-path (Join-Path $repoRoot "Cargo.toml") -p ksc --quiet
if ($LASTEXITCODE -ne 0) { throw "cargo build of ksc failed" }
cargo build --release --manifest-path (Join-Path $repoRoot "bench\Cargo.toml") -p http-rust-safe --quiet
if ($LASTEXITCODE -ne 0) { throw "cargo build of the Rust side failed" }
$buildDir = Join-Path $PSScriptRoot "build"
New-Item -ItemType Directory -Force $buildDir | Out-Null
Copy-Item -Force (Join-Path $PSScriptRoot "ks\parse.ks"), (Join-Path $repoRoot "examples\http\http.ks") $buildDir
$ks = Join-Path $buildDir "http-parse-ks.exe"
& (Join-Path $repoRoot "target\release\ksc.exe") build (Join-Path $buildDir "parse.ks") -o $ks
if ($LASTEXITCODE -ne 0) { throw "ksc build failed" }
$rust = Join-Path $repoRoot "bench\target\release\http-parse-rust-safe.exe"

# 64 requests each, with different targets: what the load generator sends, and what a browser sends.
$short = ""
$long = ""
for ($i = 0; $i -lt 64; $i++) {
    $short += "GET /plaintext?$i HTTP/1.1`r`nHost: 127.0.0.1:8080`r`n`r`n"
    $long += "GET /articles/$($i * 7919)/index.html?page=$i HTTP/1.1`r`nHost: www.example.com`r`nConnection: keep-alive`r`n" +
        "User-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36`r`n" +
        "Accept: text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8`r`n" +
        "Accept-Encoding: gzip, deflate, br, zstd`r`nAccept-Language: en-US,en;q=0.9`r`nReferer: https://www.example.com/articles/`r`n" +
        "Sec-Fetch-Dest: document`r`nSec-Fetch-Mode: navigate`r`nSec-Fetch-Site: same-origin`r`nUpgrade-Insecure-Requests: 1`r`n" +
        "Cookie: session=0123456789abcdef0123456789abcdef; theme=dark; consent=yes`r`n`r`n"
}
$inputs = @(
    @{ Name = "short"; Text = $short; Rounds = $ShortRounds }
    @{ Name = "browser"; Text = $long; Rounds = $LongRounds }
)

$self = [System.Diagnostics.Process]::GetCurrentProcess()
$oldAffinity = $self.ProcessorAffinity
$onePath = Join-Path $buildDir "one.json"
$total = 0
try {
    $self.ProcessorAffinity = [IntPtr]$Mask
    foreach ($in in $inputs) {
        $file = Join-Path $buildDir "$($in.Name).txt"
        [System.IO.File]::WriteAllText($file, $in.Text)
        $a = & $ks $file 3; $b = & $rust $file 3
        if ($LASTEXITCODE -ne 0 -or $a -ne $b) { throw "the results differ for $($in.Name): KS '$a', Rust '$b'" }
        $cmds = @("""$ks"" ""$file"" $($in.Rounds)", """$rust"" ""$file"" $($in.Rounds)", """$rust"" ""$file"" $($in.Rounds) raw") -replace '\\', '/'
        $ns = @([System.Collections.Generic.List[double]]::new(), [System.Collections.Generic.List[double]]::new(), [System.Collections.Generic.List[double]]::new())
        for ($round = 0; $round -lt $Warmup + $Runs; $round++) {
            for ($k = 0; $k -lt 3; $k++) {
                $i = ($round + $k) % 3
                hyperfine -N --style none --warmup 0 --runs 1 --export-json $onePath $cmds[$i] | Out-Null
                if ($LASTEXITCODE -ne 0) { throw "hyperfine failed: $($cmds[$i])" }
                $total++
                if ($round -ge $Warmup) {
                    $one = (Get-Content -Raw $onePath | ConvertFrom-Json).results[0].measurements[0]
                    $ns[$i].Add([double]$one.time_wall_clock.value * 1e9 / (64.0 * $in.Rounds))
                }
            }
        }
        $med = @(); $sig = @()
        foreach ($v in $ns) {
            $s = @($v | Sort-Object); $mid = [int][math]::Floor($s.Count / 2)
            $med += if ($s.Count % 2) { $s[$mid] } else { ($s[$mid - 1] + $s[$mid]) / 2 }
            $mean = ($v | Measure-Object -Average).Average
            $sq = 0.0; foreach ($x in $v) { $sq += ($x - $mean) * ($x - $mean) }
            $sig += 100 * [math]::Sqrt($sq / ($v.Count - 1)) / $mean
        }
        $noisy = if (($sig | Measure-Object -Maximum).Maximum -gt 5) { " [NOISY: sigma > 5%]" } else { "" }
        $slower = if ($med[1] -lt $med[0]) { " [BELOW 1.0x]" } else { "" }
        Write-Host ([string]::Format($inv, "{0,-8} {1} bytes: {2:F3}x Rust, {3:F3}x raw httparse | ns per request: KS {4:F1}, Rust {5:F1}, raw {6:F1} | sigma {7:F1}% {8:F1}% {9:F1}%{10}{11}",
            $in.Name, [int]($in.Text.Length / 64), ($med[1] / $med[0]), ($med[2] / $med[0]), $med[0], $med[1], $med[2], $sig[0], $sig[1], $sig[2], $slower, $noisy))
    }
} finally {
    $self.ProcessorAffinity = $oldAffinity
    Remove-Item -Force -ErrorAction SilentlyContinue $onePath
}
Write-Host "$total runs."
