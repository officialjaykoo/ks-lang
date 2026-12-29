# Design of code generation and the driver in `compiler/`

The last part of the compiler in KS: from the units of `finish/middle.ks` to an executable, and the command `ksc`. Not a port of `crates/ks_codegen` (15,000 lines). What must be the same as in Rust: what a program prints, how it stops and with which text, and how fast it runs. The text of the IR may differ.

## How it talks to LLVM

It writes LLVM IR as text, one text for each module, and hands that to LLVM through a dozen functions of its C API: parse, run passes, write the object.

| Way | For | Against |
|---|---|---|
| **Text** (taken) | No declaration in KS of 150 C functions. Each thread writes its own text without LLVM. `--emit-llvm`, tests and bug reports have it for nothing. A hash of the text is an exact key for a kept object: Rust needs 640 lines (`key.rs`) and a test mode to say the same without the IR. Debug info and metadata are text too | LLVM has to parse it |
| C API, call by call, as inkwell does | No parser | All calls are `unsafe` and unknown to the checker; nothing of it is there without LLVM |
| Bitcode, as Zig writes it | Fast to parse | A format to write and keep right for each version of LLVM, and to debug. Can replace the writer later: only `text.ks` knows how an instruction looks |

Measured with the compiler itself (60,000 lines, 69 modules, 74 MB of IR): the parser takes far less than a second in all, and the passes and machine code 90 s of CPU time.

Looked at: Zig wrote its own builder for bitcode to be free of the C++ API and to need LLVM only at the end (ziglang/zig#13265): the same border as here. Carbon lowers in one walk with a context for each file and one for each function, and makes instances with the same code once. rustc splits by module and into generic and other functions; larger parts optimize better and are reused less.

## One place for each CPU and system

- `code/target.ks`: triple, data layout, name and features of the CPU, widths of vectors, how C passes what, which names C gives `stdout` and so on.
- `driver/system_windows.ks`: files, processes, threads with a large stack. Another system gets its own file with the same functions, as std has it (`io_windows.ks`, `io_other.ks`).
- `driver/link.ks`: how the linker is called.

Nothing else may ask which system or CPU it is. After self-hosting come Linux, macOS and Windows, on x86 and ARM; now only Windows on x86-64 has to work.

## Parts

- `code/text.ks`: the text of a module. Values are numbers `%7`, blocks `b3`. The entry block, with its `alloca`s, is written last and put in front.
- `code/layouts.ks`: size, alignment and LLVM type of each type, the niches of an `enum`, what a function returns in registers. By the id of the type, once for a program.
- `code/function.ks`: one unit: locals, places, instructions, ends of blocks. `in_place.ks`: which locals can lie where their value ends up.
- `code/builtins.ks`, `code/lanes.ks`, `code/atomics.ks`, `code/threads.ks`, `code/waits.ks`: what only the compiler knows.
- `code/runtime.ks`: the entry point, stops, and what is not in std.
- `code/parts.ks`: modules. `code/llvm.ks`: the C API.
- `driver/ksc.ks`: `main` and the commands.

A drop is a unit of its own already, so codegen only calls it.

**Modules and threads** as in Rust: a program of up to 70,000 instructions is one module; else a function has one module, with a symbol from its name, small ones are copied into each module that calls them, and where a module ends depends only on names and sizes near that place. Threads take the largest module that is left. LLVM needs a stack of 64 MB, so these threads are made by `system.ks` and not by `par for`.

**After an edit** `Middle` keeps units. The text of a module is written again (a few ms), and its hash says if the object of the last build can be used. To keep the text of each unit is possible later: it names others only by symbols.

**Not to be blocked later:** each instruction has a `node`, so debug info and `--why-slow` find their place in the source; `--why-slow` and PGO need C++ behind LLVM's C API, as in Rust, and get the same shim; a clone for `@multiversion` is the same unit with another CPU.

## Rules

- No `noalias` for a local of a copied base case, nor for any other local: only parameters and the result pointer get it, and lists that `alias.ks` holds apart. The copy of a base case gets no more than the call would have got.
- Loops whose two indices meet have a compare in MIR (`finish/meets.ks`). Codegen adds nothing.
- `ks-base-cases` (C++) stays in Rust. KS does its base cases in MIR; the last job measures if the C++ pass is still worth it, and then the shim has it.
- `__copies_bits` is answered from `Program.known`.
- `ksc check` in KS shows the errors of waits too. Rust gets the same.
- One place of code in a cache line or another moves a result by 2%. A loss below 3% is looked at only with the hot loop side by side; if the instructions are the same, it is written down as that.
- Std stays small. Files, processes and paths of the compiler are in `driver/system_windows.ks` on top of C, since a new API in std would be a decision for J.
- Std is read from the folder in `KS_STD`, or `std` next to the compiler. Rust has it in the executable; KS has no way to include a file.

## Allocator, locks and printing

Decided (question 4 of `ks-mir.md`): they become KS in std, for both compilers. What makes a benchmark slower stays. Until that job `code/runtime.ks` has them as IR text.

## Comparing with Rust

By what programs do: the same output, the same exit code and the same text when they stop. `bench/code/run.py`:
- `programs NAME…`: builds each with both compilers and compares. The programs of `bench/mir/programs` and those that the tests of `crates/ksc/tests` contain are there already.
- `speed NAME…`: time against Rust-safe, as `bench/mir/run.py speed`.
- `itself`: the compiler builds itself, the result builds it again, and both have to be the same bytes.

## Jobs

The shortest way to a compiler that builds itself comes first. It needs no `Io` that waits, no tests, no debug info.

1. Text, layouts, LLVM, entry point; numbers, control flow, calls, places, aggregates, lists, memory, drops, stops, printing, closures.
2. Atomics, threads, `par for`, tasks.
3. `Simd`, `vector for`, `@multiversion`, the sorts with vectors.
4. Driver: `build`, `run`, `check`, linking, errors with their source lines.
5. Modules, threads, objects that are kept.
6. KS builds itself, twice, with the same result.
7. Allocator, slow way of a mutex, printing in std, in both compilers.
8. Functions that wait.
9. `ksc test`, `@reference`, `--count-allocs`, `--check-overflow`, `--target-cpu`.
10. The full suite, all benchmarks.

After that: `-g`, `--why-slow`, `--pgo`, `ksc fix`, `ksc doc`, `ksc explain`; then the other systems.

## Notes

