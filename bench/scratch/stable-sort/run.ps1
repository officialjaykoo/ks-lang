$ErrorActionPreference = 'Stop'

function Assert-Ok($msg) {
    if ($LASTEXITCODE -ne 0) { throw "$msg (exit $LASTEXITCODE)" }
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot  = (Resolve-Path (Join-Path $scriptDir "..\..\..")).Path
$kscExe    = Join-Path $repoRoot "target\release\ksc.exe"
$outDir    = "$env:TEMP\ks_stable_sort"
New-Item -ItemType Directory -Path $outDir -Force | Out-Null
$ksDispExe  = Join-Path $outDir "stable-sort-ks-dispatch.exe"
$ksDriftExe = Join-Path $outDir "stable-sort-ks-drift.exe"

# 1. Build KS (type-dispatch ON), KS (driftsort-only via --no-sort-dispatch), and Rust binaries
& $kscExe build (Join-Path $scriptDir "ks\stable-sort.ks") -o $ksDispExe
Assert-Ok "ksc build stable-sort.ks (dispatch) failed"

& $kscExe build --no-sort-dispatch --emit-llvm (Join-Path $scriptDir "ks\stable-sort.ks") -o $ksDriftExe
Assert-Ok "ksc build stable-sort.ks (--no-sort-dispatch --emit-llvm) failed"

$prevRustFlags = $env:RUSTFLAGS
$env:RUSTFLAGS = "-C target-cpu=native"
try {
    cargo build --release --manifest-path (Join-Path $scriptDir "rust\Cargo.toml") -q
    Assert-Ok "cargo build stable-sort rust failed"
} finally {
    $env:RUSTFLAGS = $prevRustFlags
}
$rsExe = Join-Path $scriptDir "rust\target\release\stable-sort-rust.exe"

# 2. Pin to P-cores (affinity 3) and single thread
$env:KS_THREADS = "1"
$env:RAYON_NUM_THREADS = "1"
[System.Diagnostics.Process]::GetCurrentProcess().ProcessorAffinity = [IntPtr]3

$cases = @(
    @{ Type = "u64";      Pat = "random"    },
    @{ Type = "u64";      Pat = "sorted"    },
    @{ Type = "u64";      Pat = "reversed"  },
    @{ Type = "u64";      Pat = "few"       },
    @{ Type = "u64";      Pat = "swaps1pct" },
    @{ Type = "u64";      Pat = "blocks16"  },
    @{ Type = "f64";      Pat = "random"    },
    @{ Type = "pair";     Pat = "random"    },
    @{ Type = "pair";     Pat = "sorted"    },
    @{ Type = "pair";     Pat = "reversed"  },
    @{ Type = "pair";     Pat = "few"       },
    @{ Type = "pair_key"; Pat = "random"    },
    @{ Type = "pair_key"; Pat = "few"       }
)
$sizes = @(100000, 10000000)
$runs = 5

# 3. Verify all 3 checksums match and collect 5 sort-only ms timings per binary per case & size
$rows = @()
foreach ($n in $sizes) {
    $nLabel = if ($n -eq 100000) { "100k" } else { "10M" }
    foreach ($c in $cases) {
        $label = "$($c.Type)/$($c.Pat)"
        $dispTimes  = @()
        $driftTimes = @()
        $rsTimes    = @()
        $expectedHash = $null

        for ($r = 1; $r -le $runs; $r++) {
            $dOut = (& $ksDispExe  $c.Type $c.Pat $n).Trim()
            Assert-Ok "KS dispatch run $r failed for $label ($nLabel)"
            $fOut = (& $ksDriftExe $c.Type $c.Pat $n).Trim()
            Assert-Ok "KS drift run $r failed for $label ($nLabel)"
            $rOut = (& $rsExe      $c.Type $c.Pat $n).Trim()
            Assert-Ok "Rust run $r failed for $label ($nLabel)"

            $dParts = $dOut -split '\s+'
            $fParts = $fOut -split '\s+'
            $rParts = $rOut -split '\s+'
            if ($dParts[0] -ne $rParts[0] -or $fParts[0] -ne $rParts[0]) {
                throw "Checksum mismatch on ${label} (${nLabel}) run ${r}: disp=$($dParts[0]) drift=$($fParts[0]) rust=$($rParts[0])"
            }
            if ($null -eq $expectedHash) {
                $expectedHash = $rParts[0]
            } elseif ($rParts[0] -ne $expectedHash) {
                throw "Non-deterministic checksum on ${label} (${nLabel}) run ${r}"
            }
            $dispTimes  += [double]$dParts[1]
            $driftTimes += [double]$fParts[1]
            $rsTimes    += [double]$rParts[1]
        }

        $dispMed  = ($dispTimes  | Sort-Object)[2]
        $driftMed = ($driftTimes | Sort-Object)[2]
        $rsMed    = ($rsTimes    | Sort-Object)[2]
        $dispRatio  = if ($rsMed -gt 0.0) { $dispMed  / $rsMed } else { 0.0 }
        $driftRatio = if ($rsMed -gt 0.0) { $driftMed / $rsMed } else { 0.0 }

        $rows += [PSCustomObject]@{
            Case         = $label
            N            = $nLabel
            KS_disp_ms   = [math]::Round($dispMed, 2)
            KS_drift_ms  = [math]::Round($driftMed, 2)
            Rust_ms      = [math]::Round($rsMed, 2)
            "Disp/Rust"  = [math]::Round($dispRatio, 3)
            "Drift/Rust" = [math]::Round($driftRatio, 3)
        }
    }
}

Write-Host "`nStable Sort Sort-Only Median ($runs runs, 1t, P-core pinned; < 1.0 means KS faster than Rust):"
$rows | Format-Table -AutoSize

# 4. Crossover size sweep for u64/random and f64/random at 100k, 300k, 1M, 3M, 10M
$sweepSizes = @(
    @{ N = 100000;   Label = "100k" },
    @{ N = 300000;   Label = "300k" },
    @{ N = 1000000;  Label = "1M"   },
    @{ N = 3000000;  Label = "3M"   },
    @{ N = 10000000; Label = "10M"  }
)
$sweepTypes = @("u64", "f64")
$sweepRows = @()
foreach ($ty in $sweepTypes) {
    foreach ($sz in $sweepSizes) {
        $n = $sz.N
        $nLabel = $sz.Label
        $dispTimes  = @()
        $driftTimes = @()
        $rsTimes    = @()
        for ($r = 1; $r -le $runs; $r++) {
            $dOut = (& $ksDispExe  $ty "random" $n).Trim()
            Assert-Ok "KS dispatch sweep run $r failed for $ty/random ($nLabel)"
            $fOut = (& $ksDriftExe $ty "random" $n).Trim()
            Assert-Ok "KS drift sweep run $r failed for $ty/random ($nLabel)"
            $rOut = (& $rsExe      $ty "random" $n).Trim()
            Assert-Ok "Rust sweep run $r failed for $ty/random ($nLabel)"

            $dParts = $dOut -split '\s+'
            $fParts = $fOut -split '\s+'
            $rParts = $rOut -split '\s+'
            if ($dParts[0] -ne $rParts[0] -or $fParts[0] -ne $rParts[0]) {
                throw "Sweep checksum mismatch on $ty/random ($nLabel) run $r"
            }
            $dispTimes  += [double]$dParts[1]
            $driftTimes += [double]$fParts[1]
            $rsTimes    += [double]$rParts[1]
        }
        $dispMed  = ($dispTimes  | Sort-Object)[2]
        $driftMed = ($driftTimes | Sort-Object)[2]
        $rsMed    = ($rsTimes    | Sort-Object)[2]
        $sweepRows += [PSCustomObject]@{
            Case         = "$ty/random"
            N            = $nLabel
            KS_disp_ms   = [math]::Round($dispMed, 2)
            KS_drift_ms  = [math]::Round($driftMed, 2)
            Rust_ms      = [math]::Round($rsMed, 2)
            "Disp/Rust"  = [math]::Round($dispMed  / $rsMed, 3)
            "Drift/Rust" = [math]::Round($driftMed / $rsMed, 3)
        }
    }
}

Write-Host "`nRadix Crossover Size Sweep (u64/random and f64/random; $runs runs, 1t, P-core pinned):"
$sweepRows | Format-Table -AutoSize

# 5. IR check: find real mangled names of stable partition / merge (and driftsort) functions in emitted .ll
$ksDriftLl = [System.IO.Path]::ChangeExtension($ksDriftExe, ".ll")
if (-not (Test-Path $ksDriftLl)) {
    throw "Expected emitted LLVM IR at $ksDriftLl"
}
$irLines = Get-Content -Path $ksDriftLl
$irRows = @()
$inFn = $false
$curName = $null
$curKind = $null
$closureCalls = 0
$indirectCalls = 0

foreach ($line in $irLines) {
    if (-not $inFn) {
        if ($line -match '^define\b.*@("?[^"(\s]+"?)\s*\(') {
            $rawName = $Matches[1].Trim('"')
            $kind = $null
            if ($rawName -match '__drift_stable_partition') {
                $kind = "partition"
            } elseif ($rawName -match '__drift_merge') {
                $kind = "merge"
            } elseif ($rawName -match '__drift_quicksort') {
                $kind = "quicksort"
            } elseif ($rawName -match '__drift_sort_main') {
                $kind = "sort_main"
            }
            if ($null -ne $kind) {
                $inFn = $true
                $curName = $rawName
                $curKind = $kind
                $closureCalls = 0
                $indirectCalls = 0
            }
        }
    } else {
        if ($line -match '^\}') {
            $irRows += [PSCustomObject]@{
                Kind          = $curKind
                MangledName   = $curName
                ClosureCalls  = $closureCalls
                IndirectCalls = $indirectCalls
            }
            $inFn = $false
        } else {
            if ($line -match '\bcall\b[^\r\n]*@"?__closure_') {
                $closureCalls++
            } elseif ($line -match '(?<![A-Za-z0-9_.])call\b[^\r\n@]*%[A-Za-z0-9_.]+\s*\(' -and $line -notmatch '@[^(\r\n]*\(') {
                $indirectCalls++
            }
        }
    }
}

if ($irRows.Count -eq 0) {
    throw "IR check found no driftsort partition/merge/quicksort/sort_main definitions in $ksDriftLl"
}

Write-Host "`nIR Comparator-Call Check ($ksDriftLl):"
$irRows | Format-Table -AutoSize

$badIr = $irRows | Where-Object { $_.ClosureCalls -gt 0 -or $_.IndirectCalls -gt 0 }
if ($badIr) {
    throw "IR check failed: non-inlined comparator calls found in driftsort functions"
}
