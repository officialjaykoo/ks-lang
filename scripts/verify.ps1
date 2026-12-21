param(
    [string[]]$Tests = @(),
    [switch]$Bench,
    [string]$Base = "pre-mir-baseline"
)

$ErrorActionPreference = "Continue"
$repoRoot = Split-Path -Parent $PSScriptRoot
$logDir = Join-Path $repoRoot "target"
if (!(Test-Path $logDir)) { New-Item -ItemType Directory -Path $logDir | Out-Null }
$logFile = Join-Path $logDir "verify.log"

$cargoArgs = @("test")
if ($Tests.Count -gt 0) {
    $cargoArgs += @("-p", "ksc", "--no-fail-fast", "-j", "1")
    foreach ($t in $Tests) {
        $cargoArgs += @("--test", $t)
    }
} else {
    $cargoArgs += @("--workspace", "--no-fail-fast", "-j", "1")
}

Write-Host "[1/2] Running cargo $($cargoArgs -join ' ') ..." -ForegroundColor Cyan

$passed = 0
$failed = 0
$ignored = 0
$suites = 0
$failedLines = [System.Collections.Generic.List[string]]::new()
$panicLines = [System.Collections.Generic.List[string]]::new()
$warningLines = [System.Collections.Generic.List[string]]::new()
$errorLines = [System.Collections.Generic.List[string]]::new()

$writer = [System.IO.StreamWriter]::new($logFile, $false, [System.Text.Encoding]::UTF8)
try {
    & cargo @cargoArgs 2>&1 | ForEach-Object {
        $s = "$_"
        $writer.WriteLine($s)

        if ($s -match "^\s*(Compiling|Finished) ") {
            Write-Host "  $($s.Trim())" -ForegroundColor DarkGray
        } elseif ($s -match "^\s*Running (?:unittests |tests\\)?([^\s(]+)") {
            Write-Host -NoNewline "  [RUN] $($Matches[1]) ... " -ForegroundColor Gray
        } elseif ($s -match "^test result: (.+?)\. (\d+) passed; (\d+) failed; (\d+) ignored;") {
            $suites++
            $p = [int]$Matches[2]
            $f = [int]$Matches[3]
            $ig = [int]$Matches[4]
            $passed += $p
            $failed += $f
            $ignored += $ig
            if ($f -eq 0) {
                Write-Host "ok ($p passed)" -ForegroundColor Green
            } else {
                Write-Host "FAILED ($p passed, $f failed)" -ForegroundColor Red
            }
        } elseif ($s -match "^test .+ \.\.\. FAILED") {
            $failedLines.Add($s)
            Write-Host "  $s" -ForegroundColor Red
        } elseif ($s -match "panicked at") {
            $panicLines.Add($s)
        } elseif ($s -match "^warning:") {
            $warningLines.Add($s)
        } elseif ($s -match "^error(\[|\:)") {
            $errorLines.Add($s)
            Write-Host "  $s" -ForegroundColor Red
        }
    }
    $cargoExit = $LASTEXITCODE
} finally {
    $writer.Close()
}

Write-Host ""
if ($errorLines.Count -gt 0) {
    Write-Host "=== COMPILE ERRORS ($($errorLines.Count)) ===" -ForegroundColor Red
    $errorLines | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
}
if ($warningLines.Count -gt 0) {
    Write-Host "=== WARNINGS ($($warningLines.Count)) ===" -ForegroundColor Yellow
    $warningLines | Select-Object -Unique | ForEach-Object { Write-Host "  $_" -ForegroundColor Yellow }
}
if ($failedLines.Count -gt 0) {
    Write-Host "=== FAILED TESTS ($($failedLines.Count)) ===" -ForegroundColor Red
    $failedLines | ForEach-Object { Write-Host "  $_" -ForegroundColor Red }
    $panicLines | ForEach-Object { Write-Host "  $_" -ForegroundColor DarkRed }
}

$ok = ($cargoExit -eq 0 -and $failed -eq 0 -and $errorLines.Count -eq 0)
$statusColor = if ($ok) { "Green" } else { "Red" }
$statusTag = if ($ok) { "PASS" } else { "FAIL" }
Write-Host ("=== TEST SUMMARY [$statusTag]: $passed passed, $failed failed, $ignored ignored across $suites suites (warnings: $($warningLines.Count), exit: $cargoExit) ===") -ForegroundColor $statusColor
Write-Host "Full log: $logFile" -ForegroundColor DarkGray

if ($Bench -and $ok) {
    Write-Host ""
    Write-Host "[2/2] Running .\ir-ab.ps1 -Base $Base ..." -ForegroundColor Cyan
    & .\ir-ab.ps1 -Base $Base
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

exit $cargoExit
