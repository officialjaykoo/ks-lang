# Dot-source in PowerShell before building:  . .\scripts\devenv.ps1
# Puts MSYS2 MINGW64 (LLVM 23, clang, gcc, ld) first on PATH for this shell only.
$pado_mingw = if ($env:PADO_MINGW) { $env:PADO_MINGW } else { 'C:\msys64\mingw64' }
if (-not (Test-Path "$pado_mingw\bin\llvm-config.exe")) {
    Write-Error "llvm-config not found under $pado_mingw\bin; see docs/SETUP.md"
    return
}
$env:PATH = "$pado_mingw\bin;$env:PATH"
Write-Host "Pado dev env: $(& "$pado_mingw\bin\llvm-config.exe" --version) at $pado_mingw"
