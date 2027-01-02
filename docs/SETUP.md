# Development Setup

A new machine needs LLVM 23, a C compiler, and a first `pado`, which `run.py build` downloads from a release. Rust is needed only for the tests, which `rustc` builds. Two systems work: [Windows](#windows) and [Linux](#linux), both on x86-64, and Linux also [on ARM](#linux-on-arm). [Building `pado`](#building-pado) is the same on both.

## Windows

Verified on Windows 11 as a non-admin user. Nothing here needs administrator rights.

| Tool | Version | Source |
|---|---|---|
| Rust | 1.99.1 stable, `x86_64-pc-windows-gnu` (rustc is built on LLVM 23.1.1) | rustup |
| LLVM (dev libs, `llvm-config`) | 23.1.8 | MSYS2 MINGW64 `mingw-w64-x86_64-llvm` |
| clang, lld | 23.1.8 | MSYS2 MINGW64 |
| gcc / binutils (Rust's GNU linker, and the C++ files in `compiler/code`) | gcc 16.2.0 | MSYS2 MINGW64 |
| hyperfine | 2.0.0 | winget `sharkdp.hyperfine` |
| Python | 3 | for `bench/*/run.py` and `scripts/` |

### Why this setup

- Rust's `x86_64-pc-windows-gnu` target links **msvcrt**. MSYS2's **MINGW64** environment is also msvcrt plus libstdc++, so the static LLVM libraries link into `pado` without CRT mismatches. Do not use UCRT64 or CLANG64 with this Rust target.
- The official LLVM Windows installer ships no `llvm-config` or static libraries. The MSVC route would need Visual Studio Build Tools, which needs admin rights.
- Pado and Rust benchmark binaries all link the same MinGW CRT, so the comparison is fair.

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

### 3. hyperfine, only for `bench/run.ps1`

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

The script sets `PATH` (so `llvm-config`, `clang` and `gcc` resolve to MSYS2). To use a different MSYS2 location, set `PADO_MINGW`.

## Linux

Verified on Ubuntu, in CI (`.github/workflows/ci.yml`) and in WSL. It needs root for the packages.

```bash
sudo apt-get install -y wget lsb-release software-properties-common gnupg python3
wget -q https://apt.llvm.org/llvm.sh && chmod +x llvm.sh && sudo ./llvm.sh 23
sudo apt-get install -y llvm-23-dev clang-23 lld-23 libpolly-23-dev libffi-dev libzstd-dev zlib1g-dev
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh        # Rust, stable

export PADO_CC=clang-23
```

The variable is needed in every shell, whenever `pado` links. `scripts/devenv.*` are for Windows only. In WSL, keep the repository in the file system of Linux: builds on `/mnt/c` are slow.

## Linux on ARM

The packages and the variable are the same. On x86-64, `pado build --target-cpu=armv8-a` makes any program for ARM if `PADO_CC` finds the C library for it, as with `clang-23` and the package `gcc-aarch64-linux-gnu`.

## Building `pado`

```bash
python bench/code/run.py build            # bench/code/build/pado (python3 on Linux)
python bench/code/run.py itself           # it builds itself, twice: "the same"
bench/code/build/pado version
```

The first time there is no Pado compiler that could build it. Then `build` downloads the one of the release that `SEED` in `run.py` names and compares its sha256 with the one written there. That one builds the commits in `STEPS`, which `build` takes from git, and the last of them builds this folder. `PADO_SEED=/path/to/pado` is another one in place of all that, for a machine without a network.

How to run the tests: `docs/TESTS.md`.

## The files of a release

```bash
python bench/code/run.py build            # first, in the dev environment
python scripts/release.py                 # target/release-files/pado-lang-VERSION-SYSTEM.zip or .tar.gz
python scripts/release_test.py target/release-files/pado-lang-0.0.3-windows-x64.zip
```

`.github/workflows/release.yml` does it for Linux on both kinds of CPU, and for Windows if asked to, and tests the archives on machines without LLVM. It is started by hand and publishes nothing. On Linux it builds on Ubuntu 20.04 (glibc 2.31), because a program needs at least the glibc of the system that built it.

## Variables

| Variable | What it does |
|---|---|
| `PADO_CC` | The C compiler that links. Without it: on Windows `lld` inside of a released `pado`, or else `clang`; on Linux the first of `clang`, `gcc` and `cc` |
| `PADO_CACHE`, `PADO_CACHE_LIMIT` | The folder for objects of large programs, `0` for none; its most bytes |
| `PADO_SPLIT` | How large a module may be, to test programs in many modules |
| `PADO_MINGW` | Another place of MSYS2 for `scripts/devenv.*` |
| `PADO_THREADS` | In programs: threads of the scheduler |
| `PADO_MV_DEBUG` | In programs: prints which version of a `@multiversion` function runs |
| `PADO_RANDOM_SCHEDULE` | In programs: runs tasks in a random order, for tests |

## Known quirks

- Windows: a `pado` that `run.py` made loads DLLs of MSYS2, so run it inside the dev env. Nothing says so if it does not start.
