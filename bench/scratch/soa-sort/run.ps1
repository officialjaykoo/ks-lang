$ErrorActionPreference = 'Stop'

function Assert-Ok($msg) {
    if ($LASTEXITCODE -ne 0) { throw "$msg (exit $LASTEXITCODE)" }
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot  = (Resolve-Path (Join-Path $scriptDir "..\..\..")).Path
$kscExe    = Join-Path $repoRoot "target\release\ksc.exe"
$outDir    = "$env:TEMP\ks_soa_sort"
New-Item -ItemType Directory -Path $outDir -Force | Out-Null
$ksDispExe  = Join-Path $outDir "soa-sort-ks-dispatch.exe"
$ksDriftExe = Join-Path $outDir "soa-sort-ks-drift.exe"

# 1. Build KS (@soa dispatch ON & --no-sort-dispatch) and Rust Vec<Wide> binaries
& $kscExe build (Join-Path $scriptDir "ks\soa-sort.ks") -o $ksDispExe
Assert-Ok "ksc build soa-sort.ks (dispatch) failed"

& $kscExe build --no-sort-dispatch (Join-Path $scriptDir "ks\soa-sort.ks") -o $ksDriftExe
Assert-Ok "ksc build soa-sort.ks (--no-sort-dispatch) failed"

$prevRustFlags = $env:RUSTFLAGS
$env:RUSTFLAGS = "-C target-cpu=native"
try {
    cargo build --release --manifest-path (Join-Path $scriptDir "rust\Cargo.toml") -q
    Assert-Ok "cargo build soa-sort rust failed"
} finally {
    $env:RUSTFLAGS = $prevRustFlags
}
$rsExe = Join-Path $scriptDir "rust\target\release\soa-sort-rust.exe"

# 2. Pin to P-cores (affinity 3) and single thread
$env:KS_THREADS = "1"
$env:RAYON_NUM_THREADS = "1"
[System.Diagnostics.Process]::GetCurrentProcess().ProcessorAffinity = [IntPtr]3

$n = 2000000
$runs = 5
$dispTimes  = @()
$driftTimes = @()
$rsTimes    = @()
$expectedHash = $null

for ($r = 1; $r -le $runs; $r++) {
    $dOut = (& $ksDispExe  $n).Trim()
    Assert-Ok "KS @soa dispatch run $r failed"
    $fOut = (& $ksDriftExe $n).Trim()
    Assert-Ok "KS @soa drift run $r failed"
    $rOut = (& $rsExe      $n).Trim()
    Assert-Ok "Rust Vec<Wide> run $r failed"

    $dParts = $dOut -split '\s+'
    $fParts = $fOut -split '\s+'
    $rParts = $rOut -split '\s+'
    if ($dParts[0] -ne $rParts[0] -or $fParts[0] -ne $rParts[0]) {
        throw "Checksum mismatch on soa-sort run ${r}: disp=$($dParts[0]) drift=$($fParts[0]) rust=$($rParts[0])"
    }
    if ($null -eq $expectedHash) {
        $expectedHash = $rParts[0]
    } elseif ($rParts[0] -ne $expectedHash) {
        throw "Non-deterministic checksum on soa-sort run ${r}"
    }
    $dispTimes  += [double]$dParts[1]
    $driftTimes += [double]$fParts[1]
    $rsTimes    += [double]$rParts[1]
}

$dispMed  = ($dispTimes  | Sort-Object)[2]
$driftMed = ($driftTimes | Sort-Object)[2]
$rsMed    = ($rsTimes    | Sort-Object)[2]

$rows = @(
    [PSCustomObject]@{
        Case         = "soa_wide(u64+8xf64)/random"
        N            = "2M"
        KS_disp_ms   = [math]::Round($dispMed, 2)
        KS_drift_ms  = [math]::Round($driftMed, 2)
        Rust_ms      = [math]::Round($rsMed, 2)
        "Disp/Rust"  = [math]::Round($dispMed  / $rsMed, 3)
        "Drift/Rust" = [math]::Round($driftMed / $rsMed, 3)
    }
)

Write-Host "`n@soa Wide-Struct Sort-Only Median ($runs runs, 1t, P-core pinned; < 1.0 means KS faster than Rust):"
$rows | Format-Table -AutoSize
