# Pado VS Code Extension

Plain-JavaScript VS Code extension for Pado (`.pa`) — no build step or `npm install` required.

## Run

Launch VS Code with the extension loaded directly from this directory:

```powershell
code --extensionDevelopmentPath=C:\PADO\editors\vscode C:\PADO
```

## Settings

- `pado.padoPath`: Path to the `pado` executable (default: `"pado"`). Set this to `C:\PADO\bench\code\build\pado.exe` if `pado` is not on your `PATH`.
- `pado.mingwPath`: Path to the MinGW64 root directory (defaults to `C:\msys64\mingw64` on Windows, empty elsewhere). When set, `<mingwPath>\bin` is prepended to `PATH` for every `pado` invocation so `pado.exe` finds `libLLVM-23.dll` without launching VS Code from a devenv shell.
- `pado.libPaths`: Additional library directories passed as `-L` to `pado`.
