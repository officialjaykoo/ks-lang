<img src="docs/logo/pado.svg" alt="Pado" width="160">

# Pado

A native language whose only goal is runtime speed: to beat Rust, measured as x-times Rust in the same run.

It uses the same LLVM as Rust. Its wins come from rules of the language that let the compiler prove what Rust cannot: no aliasing (mutable value semantics), no check at run time for an index that is proven, `@soa` layout, `vector for` and `par for` that are errors if they cannot be done, `@fast_math` where it is asked for, regions, and tasks that borrow.

```
fn main() {
    let io = BlockingIo.new()
    var squares = List[i64].new()
    for i in 1..11 { squares.push(i * i) }
    io.println(f"{squares.iter().sum()}")
}
```

**Status (2027-01-01):** the language is complete for what was planned so far and frozen. The compiler is written in Pado and builds itself. It runs on Windows and Linux on x86-64, and on Linux on ARM. What comes next: [docs/HANDOFF.md](docs/HANDOFF.md).

**Speed:** in the last full run (2026-12-26, Windows, one laptop), the geometric mean of the 17 problems was 1.33x safe Rust on one thread and 1.18x on six. Four of the problems are slower than Rust on six threads. All numbers, also against the fastest known Rust programs: [docs/BENCH.md](docs/BENCH.md).

## Install

Releases `0.0.3` and older are called `ks-lang` and contain `ksc`.

On Windows 10 or newer, unpack [ks-lang-0.0.3-windows-x64.zip](https://github.com/officialjaykoo/ks-lang/releases/tag/v0.0.3) and put its folder on `PATH`. Nothing else is needed:

```
pado run hello.pa
pado build hello.pa
```

On Linux with glibc 2.31 or newer (Ubuntu 20.04), take the file for x64 or arm64 from [the page of 0.0.2](https://github.com/officialjaykoo/ks-lang/releases/tag/v0.0.2). It needs a C compiler to link programs: `sudo apt install gcc libc6-dev`.

## Build it yourself

[docs/SETUP.md](docs/SETUP.md) says what to install. Then, in PowerShell on Windows:

```powershell
. .\scripts\devenv.ps1
python bench/code/run.py build           # bench/code/build/pado.exe
.\bench\code\build\pado.exe run hello.pa
```

`pado doc start` says what to read first, `pado doc <name>` shows a topic, a type or a method, and `pado explain <code>` an error.

## The compiler

| Folder | |
|---|---|
| `compiler/` | The compiler, in Pado |
| `std/` | The standard library, which is in `pado` |
| `tests/` | The test suite |

## Documentation

- [User guide](docs/guide/README.md) and [error codes](docs/errors/README.md); both are in `pado`
- [docs/SPEC.md](docs/SPEC.md): the language
- [docs/HANDOFF.md](docs/HANDOFF.md): where the project stands, what comes next, open questions, known issues
- [docs/SCOPE.md](docs/SCOPE.md): Pado next to Rust, and what is planned
- [docs/DESIGN.md](docs/DESIGN.md): goals, main decisions, how the compiler is built; details in [docs/design/](docs/design/pado-compiler.md)
- [docs/BENCH.md](docs/BENCH.md): how speed is measured, and the numbers
- [docs/DECISIONS.md](docs/DECISIONS.md): what was decided, when and why
- [docs/SETUP.md](docs/SETUP.md), [docs/TESTS.md](docs/TESTS.md), [AGENTS.md](AGENTS.md): for work on the compiler
