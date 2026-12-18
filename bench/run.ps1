param(
    [string[]]$Problems = @("nbody", "spectral-norm", "fannkuch-redux", "k-nucleotide", "k-nucleotide-defaults", "fasta-revcomp", "json"),
    [int]$Runs = 10,
    [int]$CooldownSeconds = 15
)

$ErrorActionPreference = "Stop"
if ($Runs -lt 10) {
    throw "BENCH.md requires at least 10 hyperfine runs (got $Runs)."
}

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    $devenv = Join-Path $repoRoot "scripts\devenv.ps1"
    if (Test-Path $devenv) {
        . $devenv | Out-Null
    }

    $env:RUSTFLAGS = "-C target-cpu=native"
    Write-Host "Ensuring release ksc and bench workspace dependencies are built..."
    cargo build --release -p ksc --quiet
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release -p ksc failed" }
    $kscExe = Join-Path $repoRoot "target\release\ksc.exe"

    cargo build --release --manifest-path (Join-Path $PSScriptRoot "Cargo.toml") --quiet
    if ($LASTEXITCODE -ne 0) { throw "cargo build bench workspace failed" }

    $specs = @{
        "nbody"                 = @{ BenchArg = "50000000"; CheckArg = "1000"; Expected = "bench\nbody\expected.txt"; UsesRayon = $false; HasBest = $true; KsDir = "nbody"; RustPkg = "nbody-rust-safe"; RustMain = "nbody\rust_safe\src\main.rs" }
        "spectral-norm"         = @{ BenchArg = "5500"; CheckArg = "100"; Expected = "bench\spectral-norm\expected.txt"; UsesRayon = $true; HasBest = $true; KsDir = "spectral-norm"; RustPkg = "spectral-norm-rust-safe"; RustMain = "spectral-norm\rust_safe\src\main.rs" }
        "fannkuch-redux"        = @{ BenchArg = "12"; CheckArg = "7"; Expected = "bench\fannkuch-redux\expected.txt"; UsesRayon = $true; HasBest = $true; KsDir = "fannkuch-redux"; RustPkg = "fannkuch-redux-rust-safe"; RustMain = "fannkuch-redux\rust_safe\src\main.rs" }
        "k-nucleotide"          = @{ BenchArg = "bench/k-nucleotide/input_25m.fasta"; CheckArg = "bench/k-nucleotide/input_25k.fasta"; Expected = $null; UsesRayon = $false; HasBest = $false; KsDir = "k-nucleotide"; RustPkg = "k-nucleotide-rust-safe"; RustMain = "k-nucleotide\rust_safe\src\main.rs" }
        "k-nucleotide-defaults" = @{ BenchArg = "bench/k-nucleotide/input_25m.fasta"; CheckArg = "bench/k-nucleotide/input_25k.fasta"; Expected = $null; UsesRayon = $false; HasBest = $false; KsDir = "k-nucleotide"; RustPkg = "k-nucleotide-rust-std"; RustMain = "k-nucleotide\rust_std\src\main.rs" }
        "fasta-revcomp"         = @{ BenchArg = "25000000"; CheckArg = "1000"; Expected = $null; UsesRayon = $false; HasBest = $false; KsDir = "fasta-revcomp"; RustPkg = "fasta-revcomp-rust-safe"; RustMain = "fasta-revcomp\rust_safe\src\main.rs" }
        "json"                  = @{ BenchArg = "bench/json/input_500k.json 10"; CheckArg = "bench/json/input_1k.json 1"; Expected = $null; UsesRayon = $false; HasBest = $false; KsDir = "json"; RustPkg = "json-rust-safe"; RustMain = "json\rust_safe\src\main.rs" }
        "mandelbrot"            = @{ BenchArg = "16000"; CheckArg = "200"; Expected = "bench\mandelbrot\expected.pbm"; UsesRayon = $true; HasBest = $true; KsDir = "mandelbrot"; RustPkg = "mandelbrot-rust-safe"; RustMain = "mandelbrot\rust_safe\src\main.rs" }
        "aliasing-kernel"       = @{ BenchArg = "1000"; CheckArg = "1000"; Expected = $null; UsesRayon = $false; HasBest = $true; KsDir = "aliasing-kernel"; RustPkg = "aliasing-kernel-rust-safe"; RustMain = "aliasing-kernel\rust_safe\src\main.rs" }
    }

    $fastaExe = Join-Path $PSScriptRoot "target\release\fasta-revcomp-rust-safe.exe"
    if (($Problems -contains "k-nucleotide") -or ($Problems -contains "k-nucleotide-defaults")) {
        if (-not (Test-Path "bench\k-nucleotide\input_25k.fasta")) {
            Write-Host "Generating bench/k-nucleotide/input_25k.fasta..."
            Start-Process -FilePath $fastaExe -ArgumentList "25000","fasta" -NoNewWindow -Wait -RedirectStandardOutput "bench\k-nucleotide\input_25k.fasta"
        }
        if (-not (Test-Path "bench\k-nucleotide\input_25m.fasta")) {
            Write-Host "Generating bench/k-nucleotide/input_25m.fasta (25M fasta)..."
            Start-Process -FilePath $fastaExe -ArgumentList "25000000","fasta" -NoNewWindow -Wait -RedirectStandardOutput "bench\k-nucleotide\input_25m.fasta"
        }
    }
    $jsonExe = Join-Path $PSScriptRoot "target\release\json-rust-safe.exe"
    if ($Problems -contains "json") {
        if (-not (Test-Path "bench\json\input_1k.json")) {
            Write-Host "Generating bench/json/input_1k.json..."
            Start-Process -FilePath $jsonExe -ArgumentList "--gen","1000" -NoNewWindow -Wait -RedirectStandardOutput "bench\json\input_1k.json"
        }
        if (-not (Test-Path "bench\json\input_500k.json")) {
            Write-Host "Generating bench/json/input_500k.json (500k records)..."
            Start-Process -FilePath $jsonExe -ArgumentList "--gen","500000" -NoNewWindow -Wait -RedirectStandardOutput "bench\json\input_500k.json"
        }
    }

    $resultsDir = Join-Path $PSScriptRoot "results"
    New-Item -ItemType Directory -Force -Path $resultsDir | Out-Null
    $csvPath = Join-Path $resultsDir "results.csv"

    $date = (Get-Date).ToString("yyyy-MM-dd")
    $commit = (git rev-parse --short HEAD).Trim()

    function Test-ByteEqual([byte[]]$a, [byte[]]$b) {
        if ($a.Length -ne $b.Length) { return $false }
        for ($i = 0; $i -lt $a.Length; $i++) {
            if ($a[$i] -ne $b[$i]) { return $false }
        }
        return $true
    }

    function Get-ExeOutput([string]$exe, [string]$argStr) {
        $tmp = [System.IO.Path]::GetTempFileName()
        try {
            $argList = $argStr -split ' '
            $p = Start-Process -FilePath $exe -ArgumentList $argList -NoNewWindow -Wait -PassThru -RedirectStandardOutput $tmp
            if ($p.ExitCode -ne 0) { throw "$exe $argStr exited with $($p.ExitCode)" }
            return [System.IO.File]::ReadAllBytes($tmp)
        } finally {
            Remove-Item -Force -ErrorAction SilentlyContinue $tmp
        }
    }

    function Get-StrippedSize([string]$exe) {
        $tmp = [System.IO.Path]::GetTempFileName() + ".exe"
        try {
            Copy-Item -Force $exe $tmp
            & strip $tmp
            if ($LASTEXITCODE -ne 0) { throw "strip failed on $exe" }
            return (Get-Item $tmp).Length
        } finally {
            Remove-Item -Force -ErrorAction SilentlyContinue $tmp
        }
    }

    $probIndex = 0
    foreach ($name in $Problems) {
        if (-not $specs.ContainsKey($name)) { throw "Unknown problem: $name" }
        if ($probIndex -gt 0 -and $CooldownSeconds -gt 0) {
            Write-Host "`nCooling down for $CooldownSeconds s before $name..."
            Start-Sleep -Seconds $CooldownSeconds
        }
        $probIndex++

        $s = $specs[$name]
        $ksDir = $s.KsDir
        $rustPkg = $s.RustPkg
        $rustBest = Join-Path $PSScriptRoot "target\release\$ksDir-rust-best.exe"
        $rustSafe = Join-Path $PSScriptRoot "target\release\$rustPkg.exe"
        $rustSafeMain = Join-Path $PSScriptRoot $s.RustMain

        # Measure Rust-safe release compile time
        (Get-Item $rustSafeMain).LastWriteTime = Get-Date
        $swRust = [System.Diagnostics.Stopwatch]::StartNew()
        cargo build --release --manifest-path (Join-Path $PSScriptRoot "Cargo.toml") -p $rustPkg --quiet
        $swRust.Stop()
        if ($LASTEXITCODE -ne 0) { throw "cargo build failed for $rustPkg" }
        $rustCompileS = $swRust.Elapsed.TotalSeconds
        $rustSize = Get-StrippedSize $rustSafe

        # Measure KS-Lang release compile time and stripped size
        $ksSrc = Join-Path $PSScriptRoot "$ksDir\ks\$ksDir.ks"
        $ksBin = Join-Path $PSScriptRoot "$ksDir\ks\main.exe"
        $hasKs = $false
        $ksCompileS = $null
        $ksSize = $null
        if (Test-Path $ksSrc) {
            Write-Host "Building KS-Lang $ksDir via release ksc..."
            $swKs = [System.Diagnostics.Stopwatch]::StartNew()
            & $kscExe build $ksSrc -o $ksBin
            $swKs.Stop()
            if ($LASTEXITCODE -ne 0) { throw "ksc build failed for $ksDir" }
            $ksCompileS = $swKs.Elapsed.TotalSeconds
            $ksSize = Get-StrippedSize $ksBin
            $hasKs = $true
        }

        Write-Host "`n=== $name (input=$($s.BenchArg)) ==="
        if ($hasKs) {
            $sizeRatio = $ksSize / [double]$rustSize
            Write-Host ("Compile time: KS={0:F3}s  Rust-safe={1:F3}s" -f $ksCompileS, $rustCompileS)
            Write-Host ("Stripped size: KS={0} B  Rust-safe={1} B ({2:F2}x Rust-safe)" -f $ksSize, $rustSize, $sizeRatio)
            if ($sizeRatio -gt 2.0) {
                Write-Warning "BINARY SIZE WARNING: KS-Lang stripped binary ($ksSize B) is > 2x Rust-safe ($rustSize B)!"
            }
        }

        # 1. Byte-exact output verification on check input
        if ($s.Expected) {
            $expBytes = [System.IO.File]::ReadAllBytes((Join-Path $repoRoot $s.Expected))
            if ($s.HasBest) {
                $got = Get-ExeOutput $rustBest $s.CheckArg
                if (-not (Test-ByteEqual $expBytes $got)) { throw "$name (rust-best) failed byte-exact check" }
            }
            $gotSafe = Get-ExeOutput $rustSafe $s.CheckArg
            if (-not (Test-ByteEqual $expBytes $gotSafe)) { throw "$name (rust-safe) failed byte-exact check" }
            if ($hasKs) {
                $gotKs = Get-ExeOutput $ksBin $s.CheckArg
                if (-not (Test-ByteEqual $expBytes $gotKs)) { throw "$name (ks) failed byte-exact check" }
            }
        } else {
            $safeCheck = Get-ExeOutput $rustSafe $s.CheckArg
            if ($s.HasBest) {
                $bestCheck = Get-ExeOutput $rustBest $s.CheckArg
                if (-not (Test-ByteEqual $bestCheck $safeCheck)) { throw "$name rust-safe does not match rust-best" }
            }
            if ($hasKs) {
                $ksCheck = Get-ExeOutput $ksBin $s.CheckArg
                if (-not (Test-ByteEqual $safeCheck $ksCheck)) { throw "$name ks output does not match rust-safe" }
            }
        }
        Write-Host "Output check passed (byte-exact)."

        # 2. Interleaved hyperfine run
        $jsonPath = [System.IO.Path]::GetTempFileName()
        try {
            $cmds = @()
            $bestIdx = -1
            if ($s.HasBest) {
                $bestIdx = $cmds.Count
                $cmds += "$(($rustBest -replace '\\', '/')) $($s.BenchArg)"
            }
            $safeIdx = $cmds.Count
            $safeCmd = ($rustSafe -replace '\\', '/')
            $cmds += "$safeCmd $($s.BenchArg)"
            $ksIdx = -1
            if ($hasKs) {
                $ksIdx = $cmds.Count
                $cmds += "$(($ksBin -replace '\\', '/')) $($s.BenchArg)"
            }

            & hyperfine --warmup 3 --runs $Runs --export-json $jsonPath @cmds
            if ($LASTEXITCODE -ne 0) { throw "hyperfine failed for $name" }

            $data = Get-Content -Raw $jsonPath | ConvertFrom-Json
            $inv = [System.Globalization.CultureInfo]::InvariantCulture
            $bestStr = if ($bestIdx -ge 0) { ([double]$data.results[$bestIdx].summary.time_wall_clock.median).ToString("F6", $inv) } else { "" }

            $safeSum = $data.results[$safeIdx].summary.time_wall_clock
            $safeMed = [double]$safeSum.median
            $safeMin = [double]$safeSum.min
            $safeStd = [double]$safeSum.stddev
            $safeStr = $safeMed.ToString("F6", $inv)

            $ksMed = $null
            $ksMin = $null
            $ksStd = $null
            $ksMedStr = ""
            $ratioStr = ""
            $noisy = $false
            if ($ksIdx -ge 0) {
                $ksSum = $data.results[$ksIdx].summary.time_wall_clock
                $ksMed = [double]$ksSum.median
                $ksMin = [double]$ksSum.min
                $ksStd = [double]$ksSum.stddev
                $ksMedStr = $ksMed.ToString("F6", $inv)
                $ratioStr = ($safeMed / $ksMed).ToString("F4", $inv)
                if (($ksStd / $ksMed) -gt 0.05 -or ($safeStd / $safeMed) -gt 0.05) {
                    $noisy = $true
                }
                $noiseTag = if ($noisy) { " [NOISY: sigma > 5%]" } else { "" }
                Write-Host ("STATS {0}: KS min={1:F3}s med={2:F3}s sigma={3:F3}s ({4:F1}%) | Rust-safe min={5:F3}s med={6:F3}s sigma={7:F3}s ({8:F1}%) | ratio={9}x{10}" -f `
                    $name, $ksMin, $ksMed, $ksStd, (100.0 * $ksStd / $ksMed), $safeMin, $safeMed, $safeStd, (100.0 * $safeStd / $safeMed), $ratioStr, $noiseTag)
            }

            $safe1tMed = $safeMed
            if ($s.UsesRayon) {
                $json1t = [System.IO.Path]::GetTempFileName()
                try {
                    & hyperfine --warmup 3 --runs $Runs --env "RAYON_NUM_THREADS=1" --export-json $json1t "$safeCmd $($s.BenchArg)"
                    if ($LASTEXITCODE -ne 0) { throw "hyperfine (1t) failed for $name" }
                    $data1t = Get-Content -Raw $json1t | ConvertFrom-Json
                    $safe1tMed = [double]$data1t.results[0].summary.time_wall_clock.median
                } finally {
                    Remove-Item -Force -ErrorAction SilentlyContinue $json1t
                }
            }
            $safe1tStr = $safe1tMed.ToString("F6", $inv)
            $ratio1tStr = if ($null -ne $ksMed) { ($safe1tMed / $ksMed).ToString("F4", $inv) } else { "" }

            $ksCompStr = if ($null -ne $ksCompileS) { $ksCompileS.ToString("F3", $inv) } else { "" }
            $rsCompStr = $rustCompileS.ToString("F3", $inv)
            $ksSizeStr = if ($null -ne $ksSize) { "$ksSize" } else { "" }
            $rsSizeStr = "$rustSize"

            $row = "$date,$commit,$name,$($s.BenchArg),$ksMedStr,$bestStr,$safeStr,$ratioStr,$safe1tStr,$ratio1tStr,$ksCompStr,$rsCompStr,$ksSizeStr,$rsSizeStr"
            Add-Content -Path $csvPath -Value $row -Encoding UTF8
            Write-Host "CSV: $row"
        } finally {
            Remove-Item -Force -ErrorAction SilentlyContinue $jsonPath
        }
    }
} finally {
    Pop-Location
}
