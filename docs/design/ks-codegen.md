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
- `code/modules.ks`: which module each function is in. `code/links.ks`: the names of functions in a module. `code/llvm.ks`: the C API.
- `driver/objects.ks`: the object files, made by several threads or kept from the last build. `ksc.ks`: `main` and the commands.

A drop is a unit of its own already, so codegen only calls it.

**Modules and threads** as in Rust: a program of up to 70,000 instructions is one module; else a function has one module, with a symbol from its name, small ones are copied into each module that calls them, and where a module ends depends only on names and sizes near that place. Threads take the largest module that is left. LLVM needs a stack of 64 MB: the linker gives that to all threads of the compiler (`KS_DEEP_STACK` in `base_cases.cpp`).

**After an edit** `Middle` keeps units. The text of a module is written again (a few ms), and its hash says if the object of the last build can be used. To keep the text of each unit is possible later: it names others only by symbols.

**Not to be blocked later:** each instruction has a `node`, so debug info and `--why-slow` find their place in the source; `--why-slow` and PGO need C++ behind LLVM's C API, as in Rust, and get the same shim; a clone for `@multiversion` is the same unit with another CPU.

## Rules

- No `noalias` for a local of a copied base case, nor for any other local: only parameters and the result pointer get it, and lists that `alias.ks` holds apart. The copy of a base case gets no more than the call would have got.
- Loops whose two indices meet have a compare in MIR (`finish/meets.ks`). Codegen adds nothing.
- Both compilers use `ks-base-cases` (C++). The one in MIR (`finish/base_cases.ks`) made binary-trees 0.95x and tree-four 0.91x as fast, so it is off.
- `__copies_bits` is answered from `Program.known`.
- `ksc check` in KS shows the errors of waits too. Rust gets the same.
- One place of code in a cache line or another moves a result by 2%. A loss below 3% is looked at only with the hot loop side by side; if the instructions are the same, it is written down as that.
- Std stays small. Files, processes and paths of the compiler are in `driver/system_windows.ks` on top of C, since a new API in std would be a decision for J.
- Std, `docs/errors` and `docs/guide` are in the executable: `run.py build` puts them in `libks_files.a`, and `driver/own_files.ks` finds them there. After a change of std the compiler has to be linked again.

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

All commands and options of Rust are there, but for `smoke` and `KSC_CHECK_PROOFS`. After that: the other systems.

## Notes

- Functions (1): all `Return`s go to one block. With several `ret`, LLVM joined whole values there, and loops over iterators stayed as they were (k-nucleotide 0.92x).
- Lists (1): `scopes.ks` says which lists of a function stay apart (struct-buffers 0.67x without). `@cold` of a method is a flag of its node and not an attribute of the function (binary-trees 0.70x without).
- `par for` (2): what a kernel captures and is a constant is written into it as one (`constants.ks`; matmul 0.86x without).
- `-g`, `--why-slow`: `code/debug.ks` notes from which byte of the text on another line is meant, and puts the places in when the function is done. `code/remarks.ks` reads the module of LLVM into plain lists, and `driver/why_slow.ks` finds what to say in them.
- A function of C is declared with its types: with others LLVM does not know what `memcpy` or `sqrt` does.
- Lanes (3): `@multiversion` has its versions in `code/versions.ks`.
- Modules (5): the text of a module has numbers of its own, so its hash is all that the key of a kept object needs. The compiler itself: 62 modules, 13.7 s against 17.0 s in Rust; 1.5 s if nothing changed (Rust 3.7 s); about 3 s after a change in one function. `KSC_SPLIT=300` makes many small modules, for tests.
- Driver (4): errors look as in Rust, with colors, lines of the source and `--error-format=json`. The place of three errors about waits is the block or body, not the whole item as in Rust. `ksc check` in Rust shows errors about waits now too. `--emit-mir` shows the MIR of KS in the way of Rust's, so its details are other ones.
- Waiting (8): the frames are laid out for the whole program before any text, so a function that waits can be in any module.
- Test and flags (9): `code/tests.ks` writes the runner of `ksc test`. With `--emit-llvm`, functions have names that say what they are (`List__push__u8`).
- What the checker or lowering leaves undecided is now an error, "this compiler cannot check `X` yet", so no wrong program passes by it.
- Tests of ksc with this compiler: put `ksc-ks.exe` in place of `target/debug/ksc.exe` and run the test files that are built. 565 of the 566 tests pass; `smoke` is a command of the Rust compiler only.
- `in_place.ks`: the same method as in Rust, without the look at flags of drops. `KSC_NO_IN_PLACE=1` turns it off, to compare.
- Std instead of the runtime (7): `core/io.ks`, `core/locks.ks` and `core/alloc.ks`, with the parts of a system in `*_windows.ks` and `*_other.ks`; only Windows is tested. Nothing had to stay as it was: old against new, 5 rounds, binary-trees 0.999x, struct-buffers 1.001x, k-nucleotide 1.003x, json 0.988x (best 0.995x), graph-bfs 0.983x (best 0.994x), all within noise. The typed raw functions still get the alignment of a buffer in code generation, and call `__alloc`, `__realloc` and `__dealloc`. All programs have these, so `hidden.ks` adds them first. SPEC and DESIGN still say `__ks_alloc` for what is now `__alloc`.
- End (10): `run.py itself` gives the same bytes. The full suite, with the Rust compiler: 665 tests, one of them had to learn a new name. `ROUNDS=10 PAUSE=15 run.py speed`, code of KS against that of the Rust compiler, one thread: geomean of the 28 benchmarks 1.002x, with the same output in all. Below by more than the noise: tree-sum 0.953x, tree-build 0.978x, tree-term 0.990x, fannkuch-redux 0.995x. par-sort-sorted has 0.975x with sigma 3.0% (best 1.009x). The cause of tree-sum was the one `ret` for all: a function whose value has only one place where it is made returns it there now (0.991x).
- 6 threads (`THREADS=6 ROUNDS=10 PAUSE=10 run.py speed`), code of KS against that of the Rust compiler: geomean of the 19 parallel benchmarks 1.007x. Below: par-sort 0.927x (best 0.991x, sigma 5.1%), binary-trees 0.957x (best 1.028x, 11.1%), struct-buffers 0.961x (best 0.999x, 5.8%), channel 0.972x (best 1.037x, 9.6%), par-sort-duplicates 0.989x, fannkuch-simd 0.990x, graph-bfs 0.991x. Only one run; par-sort is the one to measure again.
