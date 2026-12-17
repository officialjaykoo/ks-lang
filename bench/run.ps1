param(
    [string[]]$Problems = @("nbody", "spectral-norm", "fannkuch-redux", "mandelbrot", "aliasing-kernel"),
    [int]$Runs = 10
)

$ErrorActionPreference = "Stop"
if ($Runs -lt 10) {
    throw "BENCH.md requires at least 10 hyperfine runs (got $Runs)."
}

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot
try {
    # Ensure MSYS2 toolchain is on PATH if present
    $devenv = Join-Path $repoRoot "scripts\devenv.ps1"
    if (Test-Path $devenv) {
        . $devenv | Out-Null
    }

    # Build all Rust benchmark binaries with BENCH.md flags:
    # opt-level=3, lto="fat", codegen-units=1, panic="abort" (in bench/Cargo.toml) + -C target-cpu=native
    $env:RUSTFLAGS = "-C target-cpu=native"
    Write-Host "Building bench workspace (release, target-cpu=native)..."
    cargo build --release --manifest-path (Join-Path $PSScriptRoot "Cargo.toml")
    if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }

    $specs = @{
        "nbody" = @{ BenchArg = "50000000"; CheckArg = "1000"; Expected = "bench\nbody\expected.txt"; UsesRayon = $false }
        "spectral-norm" = @{ BenchArg = "5500"; CheckArg = "100"; Expected = "bench\spectral-norm\expected.txt"; UsesRayon = $true }
        "fannkuch-redux" = @{ BenchArg = "12"; CheckArg = "7"; Expected = "bench\fannkuch-redux\expected.txt"; UsesRayon = $true }
        "mandelbrot" = @{ BenchArg = "16000"; CheckArg = "200"; Expected = "bench\mandelbrot\expected.pbm"; UsesRayon = $true }
        "aliasing-kernel" = @{ BenchArg = "1000"; CheckArg = "1000"; Expected = $null; UsesRayon = $false }
    }

    $resultsDir = Join-Path $PSScriptRoot "results"
    New-Item -ItemType Directory -Force -Path $resultsDir | Out-Null
    $csvPath = Join-Path $resultsDir "results.csv"
    if (-not (Test-Path $csvPath)) {
        Set-Content -Path $csvPath -Value "date,commit,problem,input_size,ks_s,rust_best_s,rust_safe_s,x_times_rust,rust_safe_1t_s,x_times_rust_1t" -Encoding UTF8
    }

    $date = (Get-Date).ToString("yyyy-MM-dd")
    $commit = (git rev-parse --short HEAD).Trim()

    function Test-ByteEqual([byte[]]$a, [byte[]]$b) {
        if ($a.Length -ne $b.Length) { return $false }
        for ($i = 0; $i -lt $a.Length; $i++) {
            if ($a[$i] -ne $b[$i]) { return $false }
        }
        return $true
    }

    function Get-ExeOutput([string]$exe, [string]$arg) {
        $tmp = [System.IO.Path]::GetTempFileName()
        try {
            $p = Start-Process -FilePath $exe -ArgumentList $arg -NoNewWindow -Wait -PassThru -RedirectStandardOutput $tmp
            if ($p.ExitCode -ne 0) { throw "$exe $arg exited with $($p.ExitCode)" }
            return [System.IO.File]::ReadAllBytes($tmp)
        } finally {
            Remove-Item -Force -ErrorAction SilentlyContinue $tmp
        }
    }

    foreach ($name in $Problems) {
        if (-not $specs.ContainsKey($name)) { throw "Unknown problem: $name" }
        $s = $specs[$name]
        $rustBest = Join-Path $PSScriptRoot "target\release\$name-rust-best.exe"
        $rustSafe = Join-Path $PSScriptRoot "target\release\$name-rust-safe.exe"
        # Stage 1+ slot: if bench/<name>/ks/<name>.ks exists, build it with ksc
        $ksSrc = Join-Path $PSScriptRoot "$name\ks\$name.ks"
        $ksBin = Join-Path $PSScriptRoot "$name\ks\main.exe"
        if (Test-Path $ksSrc) {
            Write-Host "Building KS-Lang $name via ksc..."
            cargo build -p ksc --quiet
            if ($LASTEXITCODE -ne 0) { throw "cargo build -p ksc failed" }
            $kscExe = Join-Path $repoRoot "target\debug\ksc.exe"
            & $kscExe build $ksSrc -o $ksBin
            if ($LASTEXITCODE -ne 0) { throw "ksc build failed for $name" }
        }
        $hasKs = Test-Path $ksBin

        Write-Host "`n=== $name (input=$($s.BenchArg)) ==="

        # 1. Byte-exact output verification on check input
        if ($s.Expected) {
            $expBytes = [System.IO.File]::ReadAllBytes((Join-Path $repoRoot $s.Expected))
            foreach ($pair in @(@("rust-best", $rustBest), @("rust-safe", $rustSafe))) {
                $got = Get-ExeOutput $pair[1] $s.CheckArg
                if (-not (Test-ByteEqual $expBytes $got)) {
                    throw "$name ($($pair[0])) failed byte-exact check against $($s.Expected)"
                }
            }
            if ($hasKs) {
                $gotKs = Get-ExeOutput $ksBin $s.CheckArg
                if (-not (Test-ByteEqual $expBytes $gotKs)) {
                    throw "$name (ks) failed byte-exact check against $($s.Expected)"
                }
            }
        } else {
            $bestCheck = Get-ExeOutput $rustBest $s.CheckArg
            $safeCheck = Get-ExeOutput $rustSafe $s.CheckArg
            if (-not (Test-ByteEqual $bestCheck $safeCheck)) {
                throw "$name rust-safe output does not match rust-best"
            }
            if ($hasKs) {
                $ksCheck = Get-ExeOutput $ksBin $s.CheckArg
                if (-not (Test-ByteEqual $bestCheck $ksCheck)) {
                    throw "$name ks output does not match rust-best"
                }
            }
        }
        Write-Host "Output check passed (byte-exact)."

        # 2. Interleaved hyperfine run
        $jsonPath = [System.IO.Path]::GetTempFileName()
        try {
            $bestCmd = ($rustBest -replace '\\', '/')
            $safeCmd = ($rustSafe -replace '\\', '/')
            $cmds = @(
                "$bestCmd $($s.BenchArg)",
                "$safeCmd $($s.BenchArg)"
            )
            if ($hasKs) {
                $ksCmd = ($ksBin -replace '\\', '/')
                $cmds += "$ksCmd $($s.BenchArg)"
            }
            & hyperfine --warmup 3 --runs $Runs --export-json $jsonPath @cmds
            if ($LASTEXITCODE -ne 0) { throw "hyperfine failed for $name" }

            $data = Get-Content -Raw $jsonPath | ConvertFrom-Json
            $bestMed = [double]$data.results[0].summary.time_wall_clock.median
            $safeMed = [double]$data.results[1].summary.time_wall_clock.median
            $ksMed = $null
            $ksMedStr = ""
            $ratioStr = ""
            if ($hasKs) {
                $ksMed = [double]$data.results[2].summary.time_wall_clock.median
                $ksMedStr = $ksMed.ToString("F6", [System.Globalization.CultureInfo]::InvariantCulture)
                $ratioStr = ($safeMed / $ksMed).ToString("F4", [System.Globalization.CultureInfo]::InvariantCulture)
            }

            # Diagnostic-only single-threaded Rust-safe (RAYON_NUM_THREADS=1)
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
            $safe1tStr = $safe1tMed.ToString("F6", [System.Globalization.CultureInfo]::InvariantCulture)
            $ratio1tStr = ""
            if ($hasKs) {
                $ratio1tStr = ($safe1tMed / $ksMed).ToString("F4", [System.Globalization.CultureInfo]::InvariantCulture)
            }

            $bestStr = $bestMed.ToString("F6", [System.Globalization.CultureInfo]::InvariantCulture)
            $safeStr = $safeMed.ToString("F6", [System.Globalization.CultureInfo]::InvariantCulture)
            $row = "$date,$commit,$name,$($s.BenchArg),$ksMedStr,$bestStr,$safeStr,$ratioStr,$safe1tStr,$ratio1tStr"
            Add-Content -Path $csvPath -Value $row -Encoding UTF8
            Write-Host "CSV: $row"
        } finally {
            Remove-Item -Force -ErrorAction SilentlyContinue $jsonPath
        }
    }
} finally {
    Pop-Location
}
