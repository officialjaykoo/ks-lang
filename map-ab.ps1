# Same-run A/B: old ksc (-Base, default 7dc4d62) vs working tree ksc, on thread-contention 4tE and k-nucleotide 1t.
# Run from C:\KS-LANG after: . .\scripts\devenv.ps1
param([string]$Base = "7dc4d62", [string]$NewRoot = "C:\KS-LANG")
$ErrorActionPreference = "Stop"
$root = "C:\KS-LANG"
$old  = "C:\KS-LANG-ab"
$ab   = Join-Path $root "temp\ab"
New-Item -ItemType Directory -Force $ab | Out-Null

Write-Host "[1/5] old worktree at $Base"
if (-not (Test-Path $old)) { git -C $root worktree add $old $Base } else { git -C $old checkout --detach $Base }
if ($LASTEXITCODE -ne 0) { throw "worktree failed" }

Write-Host "[2/5] build old and new ksc"
Push-Location $old; cargo build --release -p ksc --quiet; $e = $LASTEXITCODE; Pop-Location
if ($e -ne 0) { throw "old ksc build failed" }
Push-Location $NewRoot; cargo build --release -p ksc --quiet; $e = $LASTEXITCODE; Pop-Location
if ($e -ne 0) { throw "new ksc build failed" }
$kOld = Join-Path $old "target\release\ksc.exe"
$kNew = Join-Path $NewRoot "target\release\ksc.exe"

Write-Host "[3/5] compile both programs with both compilers"
foreach ($p in "thread-contention","k-nucleotide") {
    $src = Join-Path $root "bench\$p\ks\$p.ks"
    & $kOld build $src -o (Join-Path $ab "$p-old.exe"); if ($LASTEXITCODE -ne 0) { throw "old build $p" }
    & $kNew build $src -o (Join-Path $ab "$p-new.exe"); if ($LASTEXITCODE -ne 0) { throw "new build $p" }
}

foreach ($f in Get-ChildItem $ab -Filter *.exe) { Write-Host "  built $($f.Name)" }
foreach ($n in "thread-contention-old","thread-contention-new","k-nucleotide-old","k-nucleotide-new") {
    if (-not (Test-Path (Join-Path $ab "$n.exe"))) { throw "missing $n.exe" }
}
# hyperfine -N treats backslashes as escapes, so pass forward slashes
$abF = $ab -replace '\\','/'
$inF = (Join-Path $root "bench\k-nucleotide\input_25m.fasta") -replace '\\','/'

Write-Host "  checking old and new outputs match"
$o1 = & "$ab\thread-contention-old.exe" 200000 4; $o2 = & "$ab\thread-contention-new.exe" 200000 4
if ("$o1" -ne "$o2") { throw "thread-contention output differs: old=[$o1] new=[$o2]" }
$chk = Join-Path $root "bench\k-nucleotide\input_25k.fasta"
$o1 = (& "$ab\k-nucleotide-old.exe" $chk) -join "`n"; $o2 = (& "$ab\k-nucleotide-new.exe" $chk) -join "`n"
if ($o1 -ne $o2) { throw "k-nucleotide output differs" }

$proc = [System.Diagnostics.Process]::GetCurrentProcess()
$prev = $proc.ProcessorAffinity
try {
    Write-Host "[4/5] thread-contention 4 threads on E-cores (mask 0xF0)"
    $proc.ProcessorAffinity = [IntPtr]0xF0
    & hyperfine --warmup 3 --runs 10 -N `
        "$abF/thread-contention-old.exe 15000000 4" `
        "$abF/thread-contention-new.exe 15000000 4"
    if ($LASTEXITCODE -ne 0) { throw "hyperfine thread-contention failed" }
    Start-Sleep -Seconds 15

    Write-Host "[5/5] k-nucleotide 1t on P-core (mask 0x3)"
    $proc.ProcessorAffinity = [IntPtr]0x3
    & hyperfine --warmup 3 --runs 10 -N `
        "$abF/k-nucleotide-old.exe $inF" `
        "$abF/k-nucleotide-new.exe $inF"
    if ($LASTEXITCODE -ne 0) { throw "hyperfine k-nucleotide failed" }
} finally {
    $proc.ProcessorAffinity = $prev
}
Write-Host "DONE. Paste the two hyperfine summaries."
