# KS-Lang VS Code Extension

Plain-JavaScript VS Code extension for KS-Lang (`.ks`) — no build step or `npm install` required.

## Run

Launch VS Code with the extension loaded directly from this directory:

```powershell
code --extensionDevelopmentPath=C:\KS-LANG\editors\vscode C:\KS-LANG
```

## Settings

- `ks.kscPath`: Path to the `ksc` executable (default: `"ksc"`). Set this to `C:\KS-LANG\bench\code\build\ksc-ks.exe` if `ksc` is not on your `PATH`.
- `ks.mingwPath`: Path to the MinGW64 root directory (defaults to `C:\msys64\mingw64` on Windows, empty elsewhere). When set, `<mingwPath>\bin` is prepended to `PATH` for every `ksc` invocation so `ksc.exe` finds `libLLVM-23.dll` without launching VS Code from a devenv shell.
- `ks.libPaths`: Additional library directories passed as `-L` to `ksc`.
