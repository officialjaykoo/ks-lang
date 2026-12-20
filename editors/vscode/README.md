# KS-Lang VS Code Extension

Plain-JavaScript VS Code extension for KS-Lang (`.ks`) — no build step or `npm install` required.

## Install (Windows PowerShell)

Create a directory junction from this folder into VS Code's extensions directory:

```powershell
New-Item -ItemType Junction -Path "$env:USERPROFILE\.vscode\extensions\ks-lang" -Target "C:\KS-LANG\editors\vscode"
```

(Or copy the folder instead: `Copy-Item -Recurse "C:\KS-LANG\editors\vscode" "$env:USERPROFILE\.vscode\extensions\ks-lang"`.)

Then reload VS Code (`Ctrl+Shift+P` → **Developer: Reload Window**).

If `ksc` is not on your `PATH`, set `ks.kscPath` in VS Code Settings to the full path of `ksc.exe`.
