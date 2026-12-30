# KS-Lang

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

**Status (2026-12-30):** the language is complete for what was planned so far and frozen. The compiler is written in KS and builds itself. It runs on Windows and Linux on x86-64, and on Linux on ARM. macOS on Apple silicon comes next: [docs/HANDOFF.md](docs/HANDOFF.md).

**Speed:** in the last full run (2026-12-26, Windows, one laptop), the geometric mean of the 17 problems was 1.33x safe Rust on one thread and 1.18x on six. Four of the problems are slower than Rust on six threads. All numbers, also against the fastest known Rust programs: [docs/BENCH.md](docs/BENCH.md).

## Install

Version 0.0.1 is not published yet. Its files need no Rust and no LLVM. Unpack the one for your system and put its folder on `PATH`, then:

```
ksc run hello.ks
ksc build hello.ks
```

| File | Needs |
|---|---|
| `ks-lang-0.0.1-windows-x64.zip` | Windows 10 or newer |
| `ks-lang-0.0.1-linux-x64.tar.gz` | glibc 2.31 or newer, and `clang` or `gcc`, which links the programs |
| `ks-lang-0.0.1-linux-arm64.tar.gz` | The same |

## Build it yourself

[docs/SETUP.md](docs/SETUP.md) says what to install. Then, in PowerShell on Windows:

```powershell
. .\scripts\devenv.ps1
cargo build --release -p ksc             # the first compiler, in Rust
python bench/code/run.py build           # the main one, in KS: bench/code/build/ksc-ks.exe
.\bench\code\build\ksc-ks.exe run hello.ks
```

`ksc doc start` says what to read first, `ksc doc <name>` shows a topic, a type or a method, and `ksc explain <code>` an error.

## The two compilers

| Folder | |
|---|---|
| `compiler/` | The main compiler, in KS. New features go only here |
| `crates/` | The first compiler, in Rust. Frozen: it makes the first `ksc` on a new machine and gets only bug fixes. Std (`crates/ks_sema/src/std`) and the test suite (`crates/ksc/tests`) are here too, for both |

## Documentation

- [User guide](docs/guide/README.md) and [error codes](docs/errors/README.md); both are in `ksc`
- [docs/SPEC.md](docs/SPEC.md): the language
- [docs/HANDOFF.md](docs/HANDOFF.md): where the project stands, what comes next, open questions, known issues
- [docs/SCOPE.md](docs/SCOPE.md): KS next to Rust, and what is planned
- [docs/DESIGN.md](docs/DESIGN.md): goals, main decisions, how the compiler is built; details in [docs/design/](docs/design/ks-compiler.md)
- [docs/BENCH.md](docs/BENCH.md): how speed is measured, and the numbers
- [docs/DECISIONS.md](docs/DECISIONS.md): what was decided, when and why
- [docs/SETUP.md](docs/SETUP.md), [docs/TESTS.md](docs/TESTS.md), [AGENTS.md](AGENTS.md): for work on the compiler
