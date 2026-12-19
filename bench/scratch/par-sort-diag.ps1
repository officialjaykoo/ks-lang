$ErrorActionPreference = 'Stop'

function Assert-Ok($msg) {
    if ($LASTEXITCODE -ne 0) { throw "$msg (exit $LASTEXITCODE)" }
}

$scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$repoRoot  = (Resolve-Path (Join-Path $scriptDir "..\..")).Path
$kscExe    = Join-Path $repoRoot "target\release\ksc.exe"
$srcKs     = Join-Path $repoRoot "bench\par-sort\ks\par-sort.ks"
$outDir    = "$env:TEMP\ks_parsort_diag"
New-Item -ItemType Directory -Path $outDir -Force | Out-Null

$dispExe  = (Join-Path $outDir "par-sort-disp.exe") -replace '\\','/'
$nodispExe = (Join-Path $outDir "par-sort-nodisp.exe") -replace '\\','/'

# 1. Build par-sort.ks twice: normal (dispatch ON) and --no-sort-dispatch
& $kscExe build $srcKs -o $dispExe
Assert-Ok "ksc build par-sort (dispatch) failed"

& $kscExe build --no-sort-dispatch $srcKs -o $nodispExe
Assert-Ok "ksc build par-sort (--no-sort-dispatch) failed"

$n = 60000000
$allMask = [IntPtr]([int]([math]::Pow(2, [Environment]::ProcessorCount) - 1))
$proc = [System.Diagnostics.Process]::GetCurrentProcess()

# 2. Verify identical output
$env:KS_THREADS = "1"
$o1 = (& $dispExe $n).Trim()
Assert-Ok "par-sort dispatch output check failed"
$o2 = (& $nodispExe $n).Trim()
Assert-Ok "par-sort no-dispatch output check failed"
if ($o1 -ne $o2) {
    throw "par-sort output mismatch: disp='$o1' vs nodisp='$o2'"
}
Write-Host "par-sort output verified: $o1"

# 3. 1t pinned to P-cores (affinity 3)
$env:KS_THREADS = "1"
$proc.ProcessorAffinity = [IntPtr]3
$json1t = (Join-Path $outDir "hf_1t.json") -replace '\\','/'
hyperfine --warmup 3 --runs 10 --export-json $json1t `
    "$dispExe $n" `
    "$nodispExe $n"
Assert-Ok "hyperfine 1t failed"

# 4. 6t across all cores
$env:KS_THREADS = "6"
$proc.ProcessorAffinity = $allMask
$json6t = (Join-Path $outDir "hf_6t.json") -replace '\\','/'
hyperfine --warmup 3 --runs 10 --export-json $json6t `
    "$dispExe $n" `
    "$nodispExe $n"
Assert-Ok "hyperfine 6t failed"

$d1 = Get-Content $json1t -Raw | ConvertFrom-Json
$d6 = Get-Content $json6t -Raw | ConvertFrom-Json
$rows = @(
    [PSCustomObject]@{
        Build       = "dispatch (default)"
        "1t_med_s"  = [math]::Round([double]$d1.results[0].median, 4)
        "6t_med_s"  = [math]::Round([double]$d6.results[0].median, 4)
        "6t_speedup"= [math]::Round([double]$d1.results[0].median / [double]$d6.results[0].median, 2)
    },
    [PSCustomObject]@{
        Build       = "no-sort-dispatch"
        "1t_med_s"  = [math]::Round([double]$d1.results[1].median, 4)
        "6t_med_s"  = [math]::Round([double]$d6.results[1].median, 4)
        "6t_speedup"= [math]::Round([double]$d1.results[1].median / [double]$d6.results[1].median, 2)
    }
)
Write-Host "`npar-sort 1t vs 6t Diagnosis (n=$n, hyperfine --warmup 3 --runs 10):"
$rows | Format-Table -AutoSize
