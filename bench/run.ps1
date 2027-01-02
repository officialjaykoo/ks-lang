param(
    [string[]]$Problems = @("spectral-norm", "fannkuch-redux", "mandelbrot", "matmul", "par-sort", "thread-contention"),
    [int]$Runs = 10,
    [int]$CooldownSeconds = 15,
    [int]$Threads = 6,
    [int]$PinMask = 3,
    [int]$ECoreMask = 0xF0,
    [int]$ECoreThreads = 4,
    [string[]]$ECoreProblems = @("thread-contention", "arc-contention", "par-sort")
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

    $cpuInfo = Get-CimInstance Win32_Processor | Select-Object -First 1
    $eCoreMaskHex = "0x{0:X}" -f $ECoreMask
    $eCoreProblemsStr = $ECoreProblems -join ","
    Write-Host "CPU: $($cpuInfo.Name) | Cores=$($cpuInfo.NumberOfCores) Logical=$($cpuInfo.NumberOfLogicalProcessors) | Multi-thread count=$Threads | PinMask (1t)=$PinMask | ECoreMask=$eCoreMaskHex ECoreThreads=$ECoreThreads ECoreProblems=$eCoreProblemsStr"

    $env:RUSTFLAGS = "-C target-cpu=native"
    Write-Host "Ensuring pado and bench workspace dependencies are built..."
    python (Join-Path $repoRoot "bench\code\run.py") build
    if ($LASTEXITCODE -ne 0) { throw "the build of pado failed" }
    $padoExe = Join-Path $repoRoot "bench\code\build\pado.exe"

    cargo build --release --manifest-path (Join-Path $PSScriptRoot "Cargo.toml") --quiet
    if ($LASTEXITCODE -ne 0) { throw "cargo build bench workspace failed" }

    $specs = @{
        "nbody"                 = @{ BenchArg = "50000000"; CheckArg = "1000"; Expected = "bench\nbody\expected.txt"; ParallelMode = "none"; HasBest = $true; PadoDir = "nbody"; RustPkg = "nbody-rust-safe"; RustMain = "nbody\rust_safe\src\main.rs" }
        "nbody-simd"            = @{ BenchArg = "50000000"; CheckArg = "1000"; Expected = "bench\nbody\expected.txt"; ParallelMode = "none"; HasBest = $true; PadoDir = "nbody"; PadoFile = "nbody\pado\nbody_simd.pa"; RustPkg = "nbody-rust-safe"; RustMain = "nbody\rust_safe\src\main.rs" }
        "spectral-norm"         = @{ BenchArg = "5500"; CheckArg = "100"; Expected = "bench\spectral-norm\expected.txt"; ParallelMode = "arg"; HasBest = $true; AssertWorkers = $true; PadoDir = "spectral-norm"; RustPkg = "spectral-norm-rust-safe"; RustMain = "spectral-norm\rust_safe\src\main.rs" }
        "spectral-norm-simd"    = @{ BenchArg = "5500"; CheckArg = "100"; Expected = "bench\spectral-norm\expected.txt"; ParallelMode = "arg"; HasBest = $true; AssertWorkers = $true; PadoDir = "spectral-norm"; PadoFile = "spectral-norm\pado\spectral_norm_simd.pa"; BestPkg = "spectral-norm-simd-rust-best"; RustPkg = "spectral-norm-rust-safe"; RustMain = "spectral-norm\rust_safe\src\main.rs" }
        "fannkuch-redux"        = @{ BenchArg = "11"; CheckArg = "7"; Expected = "bench\fannkuch-redux\expected.txt"; ParallelMode = "env"; HasBest = $true; PadoDir = "fannkuch-redux"; RustPkg = "fannkuch-redux-rust-safe"; RustMain = "fannkuch-redux\rust_safe\src\main.rs" }
        "fannkuch-simd"         = @{ BenchArg = "11"; CheckArg = "7"; Expected = "bench\fannkuch-redux\expected.txt"; ParallelMode = "env"; HasBest = $true; PadoDir = "fannkuch-redux"; PadoFile = "fannkuch-redux\pado\fannkuch_simd.pa"; BestPkg = "fannkuch-simd-rust-best"; RustPkg = "fannkuch-redux-rust-safe"; RustMain = "fannkuch-redux\rust_safe\src\main.rs" }
        "k-nucleotide"          = @{ BenchArg = "bench/k-nucleotide/input_25m.fasta"; CheckArg = "bench/k-nucleotide/input_25k.fasta"; Expected = $null; ParallelMode = "none"; HasBest = $true; PadoDir = "k-nucleotide"; RustPkg = "k-nucleotide-rust-safe"; RustMain = "k-nucleotide\rust_safe\src\main.rs" }
        "k-nucleotide-defaults" = @{ BenchArg = "bench/k-nucleotide/input_25m.fasta"; CheckArg = "bench/k-nucleotide/input_25k.fasta"; Expected = $null; ParallelMode = "none"; HasBest = $false; PadoDir = "k-nucleotide"; RustPkg = "k-nucleotide-rust-std"; RustMain = "k-nucleotide\rust_std\src\main.rs" }
        "fasta-revcomp"         = @{ BenchArg = "25000000"; CheckArg = "1000"; Expected = $null; ParallelMode = "none"; HasBest = $false; PadoDir = "fasta-revcomp"; RustPkg = "fasta-revcomp-rust-safe"; RustMain = "fasta-revcomp\rust_safe\src\main.rs" }
        "fasta-revcomp-simd"    = @{ BenchArg = "25000000"; CheckArg = "1000"; Expected = $null; ParallelMode = "none"; HasBest = $true; PadoDir = "fasta-revcomp"; PadoFile = "fasta-revcomp\pado\fasta_revcomp_simd.pa"; RustPkg = "fasta-revcomp-rust-safe"; RustMain = "fasta-revcomp\rust_safe\src\main.rs" }
        "json"                  = @{ BenchArg = "bench/json/input_500k.json 10"; CheckArg = "bench/json/input_1k.json 1"; Expected = $null; ParallelMode = "none"; HasBest = $true; PadoDir = "json"; RustPkg = "json-rust-safe"; RustMain = "json\rust_safe\src\main.rs" }
        "mandelbrot"            = @{ BenchArg = "16000"; CheckArg = "200"; Expected = "bench\mandelbrot\expected.pbm"; ParallelMode = "arg"; HasBest = $true; AssertWorkers = $true; PadoDir = "mandelbrot"; RustPkg = "mandelbrot-rust-safe"; RustMain = "mandelbrot\rust_safe\src\main.rs" }
        "matmul"                = @{ BenchArg = "2048"; CheckArg = "256"; Expected = $null; ParallelMode = "env"; HasBest = $false; PadoDir = "matmul"; RustPkg = "matmul-rust-safe"; RustMain = "matmul\rust_safe\src\main.rs" }
        "matmul-packed"         = @{ BenchArg = "2048"; CheckArg = "256"; Expected = $null; ParallelMode = "none"; HasBest = $true; PadoDir = "matmul"; PadoFile = "matmul\pado\matmul_packed.pa"; RustPkg = "matmul-rust-safe"; RustMain = "matmul\rust_safe\src\main.rs" }
        "par-sort"              = @{ BenchArg = "60000000"; CheckArg = "100000"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "par-sort"; RustPkg = "par-sort-rust-safe"; RustMain = "par-sort\rust_safe\src\main.rs" }
        "par-sort-sorted"       = @{ BenchArg = "120000000 sorted"; CheckArg = "100000 sorted"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "par-sort"; PadoFile = "par-sort\pado\par_sort_data.pa"; RustPkg = "par-sort-data-rust-safe"; RustMain = "par-sort\rust_safe_data\src\main.rs" }
        "par-sort-nearly-sorted"= @{ BenchArg = "60000000 nearly-sorted"; CheckArg = "100000 nearly-sorted"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "par-sort"; PadoFile = "par-sort\pado\par_sort_data.pa"; RustPkg = "par-sort-data-rust-safe"; RustMain = "par-sort\rust_safe_data\src\main.rs" }
        "par-sort-duplicates"   = @{ BenchArg = "120000000 duplicates"; CheckArg = "100000 duplicates"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "par-sort"; PadoFile = "par-sort\pado\par_sort_data.pa"; RustPkg = "par-sort-data-rust-safe"; RustMain = "par-sort\rust_safe_data\src\main.rs" }
        "binary-trees"          = @{ BenchArg = "20"; CheckArg = "10"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "binary-trees"; RustPkg = "binary-trees-rust-safe"; RustMain = "binary-trees\rust_safe\src\main.rs" }
        "graph-bfs"             = @{ BenchArg = "1500000 10"; CheckArg = "50000 4"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "graph-bfs"; BestPkg = "graph-bfs-level-rust-best"; RustPkg = "graph-bfs-rust-safe"; RustMain = "graph-bfs\rust_safe\src\main.rs" }
        "graph-bfs-dir"         = @{ BenchArg = "1500000 10"; CheckArg = "50000 4"; Expected = $null; ParallelMode = "none"; HasBest = $true; PadoDir = "graph-bfs"; PadoFile = "graph-bfs\pado\graph_bfs_dir.pa"; RustPkg = "graph-bfs-rust-safe"; RustMain = "graph-bfs\rust_safe\src\main.rs" }
        "aliasing-kernel"       = @{ BenchArg = "125"; CheckArg = "5"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "aliasing-kernel"; RustPkg = "aliasing-kernel-rust-safe"; RustMain = "aliasing-kernel\rust_safe\src\main.rs" }
        "aliasing-kernel-prefetch" = @{ BenchArg = "125"; CheckArg = "5"; Expected = $null; ParallelMode = "env"; HasBest = $true; PadoDir = "aliasing-kernel"; PadoFile = "aliasing-kernel\pado\aliasing_kernel_prefetch.pa"; BestPkg = "aliasing-kernel-prefetch-rust-best"; RustPkg = "aliasing-kernel-rust-safe"; RustMain = "aliasing-kernel\rust_safe\src\main.rs" }
        "thread-contention"     = @{ BenchArg = "15000000"; CheckArg = "200000"; Expected = $null; ParallelMode = "arg"; HasBest = $false; PadoDir = "thread-contention"; RustPkg = "thread-contention-rust-safe"; RustMain = "thread-contention\rust_safe\src\main.rs" }
        "arc-contention"        = @{ BenchArg = "150000000"; CheckArg = "500000"; Expected = $null; ParallelMode = "arg"; HasBest = $false; PadoDir = "arc-contention"; RustPkg = "arc-contention-rust-safe"; RustMain = "arc-contention\rust_safe\src\main.rs" }
        "channel"               = @{ BenchArg = "60000000"; BenchArgMT = "6000000"; CheckArg = "200000"; Expected = $null; ParallelMode = "arg"; HasBest = $true; PadoDir = "channel"; RustPkg = "channel-rust-safe"; RustMain = "channel\rust_safe\src\main.rs" }
        "struct-buffers"        = @{ BenchArg = "16384 900"; CheckArg = "512 100"; Expected = $null; ParallelMode = "arg"; HasBest = $true; AssertWorkers = $true; PadoDir = "struct-buffers"; RustPkg = "struct-buffers-rust-safe"; RustMain = "struct-buffers\rust_safe\src\main.rs" }
        "float-reduce"          = @{ BenchArg = "131072 16000"; CheckArg = "4096 20"; Expected = $null; ParallelMode = "arg"; HasBest = $true; AssertWorkers = $true; PadoDir = "float-reduce"; RustPkg = "float-reduce-rust-safe"; RustMain = "float-reduce\rust_safe\src\main.rs" }
        "particles"             = @{ BenchArg = "2000000 250"; CheckArg = "4096 10"; Expected = $null; ParallelMode = "none"; HasBest = $true; PadoDir = "particles"; RustPkg = "particles-rust-safe"; RustMain = "particles\rust_safe\src\main.rs" }
    }

    $resultsDir = Join-Path $PSScriptRoot "results"
    New-Item -ItemType Directory -Force -Path $resultsDir | Out-Null
    $csvPath = Join-Path $resultsDir "results.csv"

    $date = (Get-Date).ToString("yyyy-MM-dd")
    $commit = (git rev-parse --short HEAD).Trim()
    $inv = [System.Globalization.CultureInfo]::InvariantCulture

    function Test-ByteEqual([byte[]]$a, [byte[]]$b) {
        if ($a.Length -ne $b.Length) { return $false }
        for ($i = 0; $i -lt $a.Length; $i++) {
            if ($a[$i] -ne $b[$i]) { return $false }
        }
        return $true
    }

    function Get-ExeOutput([string]$exe, [string]$argStr, [int]$expectedWorkers = 0) {
        $tmp = [System.IO.Path]::GetTempFileName()
        $errTmp = [System.IO.Path]::GetTempFileName()
        try {
            $argList = $argStr -split ' '
            $p = Start-Process -FilePath $exe -ArgumentList $argList -NoNewWindow -Wait -PassThru -RedirectStandardOutput $tmp -RedirectStandardError $errTmp
            if ($p.ExitCode -ne 0) { throw "$exe $argStr exited with $($p.ExitCode)" }
            if ($expectedWorkers -gt 0) {
                $errText = [System.IO.File]::ReadAllText($errTmp)
                $needle = "workers=$expectedWorkers"
                if ($errText -notmatch "(?m)^$needle\r?$") {
                    throw "$exe $argStr worker count check failed: expected '$needle' on stderr, got: '$errText'"
                }
            }
            return [System.IO.File]::ReadAllBytes($tmp)
        } finally {
            Remove-Item -Force -ErrorAction SilentlyContinue $tmp
            Remove-Item -Force -ErrorAction SilentlyContinue $errTmp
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

    function Get-Summary([double[]]$values) {
        $sorted = @($values | Sort-Object)
        $n = $sorted.Count
        $mean = ($sorted | Measure-Object -Sum).Sum / $n
        $sq = 0.0
        foreach ($x in $sorted) { $sq += ($x - $mean) * ($x - $mean) }
        $mid = [int][math]::Floor($n / 2)
        $median = if ($n % 2) { $sorted[$mid] } else { ($sorted[$mid - 1] + $sorted[$mid]) / 2.0 }
        return [ordered]@{
            unit = "second"; count = $n; mean = $mean; stddev = [math]::Sqrt($sq / ($n - 1))
            median = $median; min = $sorted[0]; max = $sorted[$n - 1]
        }
    }

    # Runs every command once per round, rotating the start position each round, so drift hits all
    # commands equally (hyperfine itself runs each command as one block). Every run is its own
    # `hyperfine -N --runs 1` process: the first command of a hyperfine call measures slower than
    # later ones, and no shell means no per-call shell-time correction.
    # Writes the measured rounds to $jsonPath in hyperfine's export shape.
    function Invoke-RotatingRuns([string]$label, [string[]]$cmds, [int]$warmup, [int]$runs, [string]$jsonPath) {
        $n = $cmds.Count
        $measurements = @(foreach ($c in $cmds) { , [System.Collections.Generic.List[object]]::new() })
        $metadata = $null
        $onePath = [System.IO.Path]::GetTempFileName()
        Write-Host "Running ${label}: $n commands x ($warmup warmup + $runs measured) rounds, rotating order"
        try {
            for ($round = 0; $round -lt ($warmup + $runs); $round++) {
                $order = @(for ($k = 0; $k -lt $n; $k++) { ($round + $k) % $n })
                foreach ($i in $order) {
                    $log = & hyperfine -N --style none --warmup 0 --runs 1 --export-json $onePath $cmds[$i] 2>&1
                    if ($LASTEXITCODE -ne 0) { throw "hyperfine failed for $label (round $round): $($cmds[$i])`n$($log -join "`n")" }
                    if ($round -ge $warmup) {
                        $one = Get-Content -Raw $onePath | ConvertFrom-Json
                        if (-not $metadata) { $metadata = $one.metadata }
                        $measurements[$i].Add($one.results[0].measurements[0])
                    }
                }
                $kind = if ($round -lt $warmup) { "warmup $($round + 1)" } else { "run $($round - $warmup + 1)" }
                Write-Verbose "$label ${kind}: order $($order -join ' ')"
            }
        } finally {
            Remove-Item -Force -ErrorAction SilentlyContinue $onePath
        }
        $results = @(for ($i = 0; $i -lt $n; $i++) {
            $summary = [ordered]@{}
            foreach ($metric in @("time_cpu", "time_system", "time_user", "time_wall_clock")) {
                $summary[$metric] = Get-Summary @($measurements[$i] | ForEach-Object { [double]$_.$metric.value })
            }
            [ordered]@{ command = $cmds[$i]; measurements = $measurements[$i].ToArray(); summary = $summary }
        })
        [ordered]@{ schema_version = 2; metadata = $metadata; primary_metric = "time_wall_clock"; results = $results } |
            ConvertTo-Json -Depth 8 | Set-Content -Path $jsonPath -Encoding UTF8
    }

    function Invoke-InterleavedBench([string]$label, [string]$rustSafeCmd, [string]$padoCmd, [string]$rustBestCmd, [int]$numThreads, [string]$parMode, [int]$affinityMask = 0) {
        $prevRayon = $env:RAYON_NUM_THREADS
        $prevPado = $env:PADO_THREADS
        $proc = [System.Diagnostics.Process]::GetCurrentProcess()
        $prevAffinity = $proc.ProcessorAffinity
        $pinned = $false
        $jsonPath = [System.IO.Path]::GetTempFileName()
        try {
            if ($parMode -eq "env" -or $parMode -eq "none") {
                $env:RAYON_NUM_THREADS = "$numThreads"
                $env:PADO_THREADS = "$numThreads"
            }
            $effectiveMask = if ($affinityMask -gt 0) {
                $affinityMask
            } elseif ($numThreads -eq 1 -and $PinMask -gt 0) {
                $PinMask
            } else {
                0
            }
            if ($effectiveMask -gt 0) {
                $proc.ProcessorAffinity = [IntPtr]$effectiveMask
                $pinned = $true
            }
            $cmds = @()
            $bestIdx = -1
            if ($rustBestCmd) {
                $bestIdx = $cmds.Count
                $cmds += $rustBestCmd
            }
            $safeIdx = $cmds.Count
            $cmds += $rustSafeCmd
            $padoIdx = -1
            if ($padoCmd) {
                $padoIdx = $cmds.Count
                $cmds += $padoCmd
            }

            Invoke-RotatingRuns $label $cmds 3 $Runs $jsonPath

            $data = Get-Content -Raw $jsonPath | ConvertFrom-Json
            $bestMed = if ($bestIdx -ge 0) { [double]$data.results[$bestIdx].summary.time_wall_clock.median } else { $null }
            $safeSum = $data.results[$safeIdx].summary.time_wall_clock
            $safeMed = [double]$safeSum.median
            $safeMin = [double]$safeSum.min
            $safeStd = [double]$safeSum.stddev

            $padoMed = $null; $padoMin = $null; $padoStd = $null; $ratio = $null; $noisy = $false
            if ($padoIdx -ge 0) {
                $padoSum = $data.results[$padoIdx].summary.time_wall_clock
                $padoMed = [double]$padoSum.median
                $padoMin = [double]$padoSum.min
                $padoStd = [double]$padoSum.stddev
                $ratio = $safeMed / $padoMed
                if (($padoStd / $padoMed) -gt 0.05 -or ($safeStd / $safeMed) -gt 0.05) {
                    $noisy = $true
                }
                $noiseTag = if ($noisy) { " [NOISY: sigma > 5%]" } else { "" }
                $bestTag = if ($null -ne $bestMed) { " | Rust-best={0:F3}s (vs best={1:F4}x)" -f $bestMed, ($bestMed / $padoMed) } else { "" }
                Write-Host ("STATS {0} ({1}t): Pado min={2:F3}s med={3:F3}s sigma={4:F3}s ({5:F1}%) | Rust-safe min={6:F3}s med={7:F3}s sigma={8:F3}s ({9:F1}%) | ratio={10:F4}x{11}{12}" -f `
                    $label, $numThreads, $padoMin, $padoMed, $padoStd, (100.0 * $padoStd / $padoMed), $safeMin, $safeMed, $safeStd, (100.0 * $safeStd / $safeMed), $ratio, $bestTag, $noiseTag)
            }
            return @{ BestMed = $bestMed; SafeMed = $safeMed; SafeMin = $safeMin; SafeStd = $safeStd; PadoMed = $padoMed; PadoMin = $padoMin; PadoStd = $padoStd; Ratio = $ratio; Noisy = $noisy }
        } finally {
            if ($pinned) {
                $proc.ProcessorAffinity = $prevAffinity
            }
            $env:RAYON_NUM_THREADS = $prevRayon
            $env:PADO_THREADS = $prevPado
            Remove-Item -Force -ErrorAction SilentlyContinue $jsonPath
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
        $padoDir = $s.PadoDir
        $rustPkg = $s.RustPkg
        $bestPkg = if ($s.BestPkg) { $s.BestPkg } else { "$padoDir-rust-best" }
        $rustBest = Join-Path $PSScriptRoot "target\release\$bestPkg.exe"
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

        # Measure Pado release compile time and stripped size
        $padoSrc = if ($s.PadoFile) { Join-Path $PSScriptRoot $s.PadoFile } else { Join-Path $PSScriptRoot "$padoDir\pado\$($padoDir.Replace('-', '_')).pa" }
        $padoBin = if ($s.PadoFile) { Join-Path $PSScriptRoot "$padoDir\pado\$name.exe" } else { Join-Path $PSScriptRoot "$padoDir\pado\main.exe" }
        $hasPado = $false
        $padoCompileS = $null
        $padoSize = $null
        if (Test-Path $padoSrc) {
            Write-Host "Building Pado $name via release pado..."
            $swPado = [System.Diagnostics.Stopwatch]::StartNew()
            & $padoExe build $padoSrc -o $padoBin
            $swPado.Stop()
            if ($LASTEXITCODE -ne 0) { throw "pado build failed for $name" }
            $padoCompileS = $swPado.Elapsed.TotalSeconds
            $padoSize = Get-StrippedSize $padoBin
            $hasPado = $true
        }

        Write-Host "`n=== $name (input=$($s.BenchArg)) ==="
        if ($hasPado) {
            $sizeRatio = $padoSize / [double]$rustSize
            Write-Host ("Compile time: Pado={0:F3}s  Rust-safe={1:F3}s" -f $padoCompileS, $rustCompileS)
            Write-Host ("Stripped size: Pado={0} B  Rust-safe={1} B ({2:F2}x Rust-safe)" -f $padoSize, $rustSize, $sizeRatio)
            if ($sizeRatio -gt 2.0) {
                Write-Warning "BINARY SIZE WARNING: Pado stripped binary ($padoSize B) is > 2x Rust-safe ($rustSize B)!"
            }
        }

        # 1. Byte-exact output verification on check input (1t, Mt, and ECoreThreads when enabled)
        $runECore = $s.ParallelMode -ne "none" -and $ECoreMask -gt 0 -and $ECoreThreads -gt 0 -and ($ECoreProblems -contains $name)
        $checkModes = if ($s.ParallelMode -eq "none") { @(1) } else { @(1, $Threads) }
        if ($runECore -and ($checkModes -notcontains $ECoreThreads)) {
            $checkModes += $ECoreThreads
        }
        foreach ($tc in $checkModes) {
            $cArg = if ($s.ParallelMode -eq "arg") { "$($s.CheckArg) $tc" } else { $s.CheckArg }
            if ($s.ParallelMode -eq "env") { $env:RAYON_NUM_THREADS = "$tc"; $env:PADO_THREADS = "$tc" }
            try {
                if ($s.Expected) {
                    $expBytes = [System.IO.File]::ReadAllBytes((Join-Path $repoRoot $s.Expected))
                    if ($s.HasBest) {
                        $got = Get-ExeOutput $rustBest $cArg
                        if (-not (Test-ByteEqual $expBytes $got)) { throw "$name (rust-best, ${tc}t) failed byte-exact check" }
                    }
                    $gotSafe = Get-ExeOutput $rustSafe $cArg
                    if (-not (Test-ByteEqual $expBytes $gotSafe)) { throw "$name (rust-safe, ${tc}t) failed byte-exact check" }
                    if ($hasPado) {
                        $gotPado = Get-ExeOutput $padoBin $cArg
                        if (-not (Test-ByteEqual $expBytes $gotPado)) { throw "$name (pado, ${tc}t) failed byte-exact check" }
                    }
                } else {
                    $expW = if ($s.AssertWorkers) { $tc } else { 0 }
                    $safeCheck = Get-ExeOutput $rustSafe $cArg $expW
                    if ($s.HasBest) {
                        $bestCheck = Get-ExeOutput $rustBest $cArg $expW
                        if (-not (Test-ByteEqual $bestCheck $safeCheck)) { throw "$name rust-safe (${tc}t) does not match rust-best" }
                    }
                    if ($hasPado) {
                        $padoCheck = Get-ExeOutput $padoBin $cArg $expW
                        if (-not (Test-ByteEqual $safeCheck $padoCheck)) { throw "$name pado (${tc}t) does not match rust-safe" }
                    }
                }
            } finally {
                Remove-Item Env:\RAYON_NUM_THREADS -ErrorAction SilentlyContinue
                Remove-Item Env:\PADO_THREADS -ErrorAction SilentlyContinue
            }
        }
        Write-Host "Output check passed (byte-exact)."

        $safeExe = ($rustSafe -replace '\\', '/')
        $padoExe = if ($hasPado) { ($padoBin -replace '\\', '/') } else { $null }
        $bestExe = if ($s.HasBest) { ($rustBest -replace '\\', '/') } else { $null }

        $padoCompStr = if ($null -ne $padoCompileS) { $padoCompileS.ToString("F3", $inv) } else { "" }
        $rsCompStr = $rustCompileS.ToString("F3", $inv)
        $padoSizeStr = if ($null -ne $padoSize) { "$padoSize" } else { "" }
        $rsSizeStr = "$rustSize"

        if ($s.ParallelMode -eq "none") {
            $bArg = $s.BenchArg
            $res = Invoke-InterleavedBench $name "$safeExe $bArg" $(if ($padoExe) { "$padoExe $bArg" } else { $null }) $(if ($bestExe) { "$bestExe $bArg" } else { $null }) 1 "none"
            $padoMedStr = if ($null -ne $res.PadoMed) { $res.PadoMed.ToString("F6", $inv) } else { "" }
            $bestStr = if ($null -ne $res.BestMed) { $res.BestMed.ToString("F6", $inv) } else { "" }
            $safeStr = $res.SafeMed.ToString("F6", $inv)
            $ratioStr = if ($null -ne $res.Ratio) { $res.Ratio.ToString("F4", $inv) } else { "" }
            $row = "$date,$commit,$name,$bArg,$padoMedStr,$bestStr,$safeStr,$ratioStr,$safeStr,$ratioStr,$padoCompStr,$rsCompStr,$padoSizeStr,$rsSizeStr"
            Add-Content -Path $csvPath -Value $row -Encoding UTF8
            Write-Host "CSV: $row"
        } else {
            # Single-threaded interleaved run (1t)
            $bArg1 = if ($s.ParallelMode -eq "arg") { "$($s.BenchArg) 1" } else { $s.BenchArg }
            $res1 = Invoke-InterleavedBench "$name-1t" "$safeExe $bArg1" $(if ($padoExe) { "$padoExe $bArg1" } else { $null }) $(if ($bestExe) { "$bestExe $bArg1" } else { $null }) 1 $s.ParallelMode
            $pado1Str = if ($null -ne $res1.PadoMed) { $res1.PadoMed.ToString("F6", $inv) } else { "" }
            $best1Str = if ($null -ne $res1.BestMed) { $res1.BestMed.ToString("F6", $inv) } else { "" }
            $safe1Str = $res1.SafeMed.ToString("F6", $inv)
            $ratio1Str = if ($null -ne $res1.Ratio) { $res1.Ratio.ToString("F4", $inv) } else { "" }
            $row1 = "$date,$commit,$name-1t,$bArg1,$pado1Str,$best1Str,$safe1Str,$ratio1Str,$safe1Str,$ratio1Str,$padoCompStr,$rsCompStr,$padoSizeStr,$rsSizeStr"
            Add-Content -Path $csvPath -Value $row1 -Encoding UTF8
            Write-Host "CSV(1t): $row1"

            if ($CooldownSeconds -gt 0) {
                Write-Host "Cooling down for $CooldownSeconds s before $name (${Threads}t)..."
                Start-Sleep -Seconds $CooldownSeconds
            }

            # Multi-threaded interleaved run ($Threads)
            # `BenchArgMT`: a separate input for problems whose 1t and multi-thread costs per item differ too much for one size.
            $inM = if ($s.BenchArgMT) { $s.BenchArgMT } else { $s.BenchArg }
            $bArgM = if ($s.ParallelMode -eq "arg") { "$inM $Threads" } else { $inM }
            $resM = Invoke-InterleavedBench "$name-${Threads}t" "$safeExe $bArgM" $(if ($padoExe) { "$padoExe $bArgM" } else { $null }) $(if ($bestExe) { "$bestExe $bArgM" } else { $null }) $Threads $s.ParallelMode
            $padoMStr = if ($null -ne $resM.PadoMed) { $resM.PadoMed.ToString("F6", $inv) } else { "" }
            $bestMStr = if ($null -ne $resM.BestMed) { $resM.BestMed.ToString("F6", $inv) } else { "" }
            $safeMStr = $resM.SafeMed.ToString("F6", $inv)
            $ratioMStr = if ($null -ne $resM.Ratio) { $resM.Ratio.ToString("F4", $inv) } else { "" }
            $rowM = "$date,$commit,$name-${Threads}t,$bArgM,$padoMStr,$bestMStr,$safeMStr,$ratioMStr,$safe1Str,$ratio1Str,$padoCompStr,$rsCompStr,$padoSizeStr,$rsSizeStr"
            Add-Content -Path $csvPath -Value $rowM -Encoding UTF8
            Write-Host "CSV(${Threads}t): $rowM"

            if ($runECore) {
                if ($CooldownSeconds -gt 0) {
                    Write-Host "Cooling down for $CooldownSeconds s before $name (${ECoreThreads}tE)..."
                    Start-Sleep -Seconds $CooldownSeconds
                }

                # E-core-pinned multi-threaded interleaved run ($ECoreThreads)
                $bArgE = if ($s.ParallelMode -eq "arg") { "$($s.BenchArg) $ECoreThreads" } else { $s.BenchArg }
                $resE = Invoke-InterleavedBench "$name-${ECoreThreads}tE" "$safeExe $bArgE" $(if ($padoExe) { "$padoExe $bArgE" } else { $null }) $(if ($bestExe) { "$bestExe $bArgE" } else { $null }) $ECoreThreads $s.ParallelMode $ECoreMask
                $padoEStr = if ($null -ne $resE.PadoMed) { $resE.PadoMed.ToString("F6", $inv) } else { "" }
                $bestEStr = if ($null -ne $resE.BestMed) { $resE.BestMed.ToString("F6", $inv) } else { "" }
                $safeEStr = $resE.SafeMed.ToString("F6", $inv)
                $ratioEStr = if ($null -ne $resE.Ratio) { $resE.Ratio.ToString("F4", $inv) } else { "" }
                $rowE = "$date,$commit,$name-${ECoreThreads}tE,$bArgE,$padoEStr,$bestEStr,$safeEStr,$ratioEStr,$safe1Str,$ratio1Str,$padoCompStr,$rsCompStr,$padoSizeStr,$rsSizeStr"
                Add-Content -Path $csvPath -Value $rowE -Encoding UTF8
                Write-Host "CSV(${ECoreThreads}tE): $rowE"
            }
        }
    }
} finally {
    Pop-Location
}
