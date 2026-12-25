# Development Setup

Verified on 2026-12-17 on Windows 11 (x86-64), as a non-admin user. Nothing here needs administrator rights.

| Tool | Version | Source |
|---|---|---|
| Rust | 1.99.1 stable, `x86_64-pc-windows-gnu` (rustc is built on LLVM 23.1.1) | rustup |
| LLVM (dev libs, `llvm-config`) | 23.1.8 | MSYS2 MINGW64 `mingw-w64-x86_64-llvm` |
| clang, lld | 23.1.8 | MSYS2 MINGW64 |
| gcc / binutils (Rust's GNU linker, and the C++ shim `crates/ks_codegen/cpp/pgo.cpp`) | gcc 16.2.0 | MSYS2 MINGW64 |
| hyperfine | 2.0.0 | winget `sharkdp.hyperfine` |
| inkwell / llvm-sys | 0.11.0 (`llvm23-1-force-static`) / 231.0.6 | crates.io |

## Why this setup

- Rust's `x86_64-pc-windows-gnu` target links **msvcrt**. MSYS2's **MINGW64** environment is also msvcrt plus libstdc++, so the static LLVM libraries link into `ksc` without CRT mismatches. Do not use UCRT64 or CLANG64 with this Rust target.
- The official LLVM Windows installer ships no `llvm-config` or static libraries. The MSVC route would need Visual Studio Build Tools, which needs admin rights.
- KS-Lang and Rust benchmark binaries all link the same MinGW CRT, so the comparison is fair.

## Steps

### 1. Rust

```powershell
rustup toolchain install stable-x86_64-pc-windows-gnu
rustup default stable-x86_64-pc-windows-gnu
```

### 2. MSYS2 (no installer, no admin)

Download `msys2-base-x86_64-<date>.sfx.exe` and its `.sha256` from https://github.com/msys2/msys2-installer/releases. Use a dated release, not `nightly-x86_64`; 2026-12-16 was used. Then:

```powershell
# verify the checksum, then extract to C:\ (creates C:\msys64)
.\msys2-base-x86_64-20261216.sfx.exe -y -oC:\
C:\msys64\usr\bin\bash.exe -lc "echo first-run init"
$env:MSYSTEM = "MINGW64"
C:\msys64\usr\bin\bash.exe -lc "pacman -Syuu --noconfirm"
C:\msys64\usr\bin\bash.exe -lc "pacman -S --needed --noconfirm mingw-w64-x86_64-llvm mingw-w64-x86_64-clang mingw-w64-x86_64-lld mingw-w64-x86_64-gcc"
```

Check: `C:\msys64\mingw64\bin\llvm-config.exe --version` prints `23.1.8`. Static libraries such as `C:\msys64\mingw64\lib\libLLVMCore.a` are present.

### 3. hyperfine

```powershell
winget install --id sharkdp.hyperfine -e --scope user
```

winget adds it to the user PATH, which new shells pick up.

### 4. Dev environment (every shell)

Do **not** add `C:\msys64\mingw64\bin` to the permanent PATH. Other toolchains on PATH would win or lose unpredictably: this machine also has the Android NDK clang (which targets Android) and a WinLibs UCRT gcc (wrong CRT). Instead, prepend MSYS2 for the current shell:

```powershell
. .\scripts\devenv.ps1      # PowerShell
```
```bash
. scripts/devenv.sh         # Git Bash
```

The script sets `PATH` (so `llvm-config`, `clang` and `gcc` resolve to MSYS2) and `LLVM_SYS_231_PREFIX=C:\msys64\mingw64`. To use a different MSYS2 location, set `KS_MINGW`.

### 5. Build and smoke test

```powershell
cargo build
cargo test -p ksc --test smoke
.\target\debug\ksc.exe version     # ksc 0.0.1 (LLVM 23.1.8, host x86_64-w64-windows-gnu)
.\target\debug\ksc.exe smoke -o hello.exe --emit-llvm
.\hello.exe                         # 5050
```

`ksc smoke` builds a small module through LLVM: `sum_to(100)` as a loop, plus `main` calling `printf`. It verifies the module, runs `default<O3>` for the host CPU, writes `hello.o`, and links `hello.exe` with `clang`. Set `KS_CC` to use another driver. With `--emit-llvm` it also writes `hello.ll`; after O3 the loop is folded to the constant `5050`.

## Known quirks

- MSYS2's `llvm-config --link-static --system-libs` omits `-lffi`. `crates/ks_codegen/build.rs` adds it for `windows-gnu`.
- `ksc.exe` still loads a few MSYS2 runtime DLLs (`libstdc++-6`, `libffi-8`, `libz-1`, `libzstd`, `libwinpthread-1`), so run it inside the dev env. A fully static `ksc` is a later task.
- The first build compiles llvm-sys and links static LLVM, which takes about a minute; incremental builds take about 20 s.
- Run the full integration test suite with `cargo test -p ksc --no-fail-fast -j 1`; parallel linking of test binaries ran `ld` out of memory on the laptop.
