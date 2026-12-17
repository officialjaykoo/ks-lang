# Dot-source in PowerShell before building:  . .\scripts\devenv.ps1
# Puts MSYS2 MINGW64 (LLVM 23, clang, gcc, ld) first on PATH for this shell only.
$ks_mingw = if ($env:KS_MINGW) { $env:KS_MINGW } else { 'C:\msys64\mingw64' }
if (-not (Test-Path "$ks_mingw\bin\llvm-config.exe")) {
    Write-Error "llvm-config not found under $ks_mingw\bin; see docs/SETUP.md"
    return
}
$env:PATH = "$ks_mingw\bin;$env:PATH"
$env:LLVM_SYS_231_PREFIX = $ks_mingw
Write-Host "KS dev env: $(& "$ks_mingw\bin\llvm-config.exe" --version) at $ks_mingw"
