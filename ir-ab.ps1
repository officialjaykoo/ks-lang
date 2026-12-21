# IR A/B: old ksc (-Base, default 611eef4) vs working tree ksc on all 17 bench programs.
# Same IR => no codegen change for that bench, no timing needed.
# Run from C:\KS-LANG after: . .\scripts\devenv.ps1
param([string]$Base = "611eef4")
$ErrorActionPreference = "Stop"
$root = "C:\KS-LANG"
$old  = "C:\KS-LANG-ab"
$ab   = Join-Path $root "temp\ir-ab"
if (Test-Path $ab) { Remove-Item -Recurse -Force $ab }
New-Item -ItemType Directory -Force $ab | Out-Null

Write-Host "[1/3] old worktree at $Base"
git -C $root worktree prune
if (-not (Test-Path $old)) { git -C $root worktree add $old $Base } else { git -C $old checkout --detach $Base }
if ($LASTEXITCODE -ne 0) { throw "worktree failed" }

Write-Host "[2/3] build old and new ksc"
Push-Location $old; cargo build --release -p ksc --quiet; $e = $LASTEXITCODE; Pop-Location
if ($e -ne 0) { throw "old ksc build failed" }
Push-Location $root; cargo build --release -p ksc --quiet; $e = $LASTEXITCODE; Pop-Location
if ($e -ne 0) { throw "new ksc build failed" }
$kOld = Join-Path $old  "target\release\ksc.exe"
$kNew = Join-Path $root "target\release\ksc.exe"

Write-Host "[3/3] emit IR for each bench with both compilers"
$same = @(); $diff = @()
$progs = Get-ChildItem (Join-Path $root "bench") -Directory | Where-Object { Test-Path (Join-Path $_.FullName "ks\$($_.Name).ks") }
$i = 0
foreach ($d in $progs) {
    $i++; $p = $d.Name
    Write-Host "  ($i/$($progs.Count)) $p"
    $src = Join-Path $d.FullName "ks\$p.ks"
    $oDir = Join-Path $ab "old"; $nDir = Join-Path $ab "new"
    New-Item -ItemType Directory -Force $oDir, $nDir | Out-Null
    & $kOld build $src -o (Join-Path $oDir "$p.exe") --emit-llvm; if ($LASTEXITCODE -ne 0) { throw "old build $p" }
    & $kNew build $src -o (Join-Path $nDir "$p.exe") --emit-llvm; if ($LASTEXITCODE -ne 0) { throw "new build $p" }
    $a = Get-Content (Join-Path $oDir "$p.ll") | Where-Object { $_ -notmatch '^(; ModuleID|source_filename)' }
    $b = Get-Content (Join-Path $nDir "$p.ll") | Where-Object { $_ -notmatch '^(; ModuleID|source_filename)' }
    if (Compare-Object $a $b -SyncWindow 0) { $diff += $p } else { $same += $p }
}
Write-Host ""
Write-Host "SAME IR ($($same.Count)): $($same -join ', ')"
Write-Host "DIFFERENT IR ($($diff.Count)): $($diff -join ', ')"
Write-Host "DONE. Paste the last two lines. IR files are in $ab (old\ and new\)."
