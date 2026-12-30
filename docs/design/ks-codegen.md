# Code generation and the driver in `compiler/`

From the units of `finish/middle.ks` to an executable, and the command `ksc`. What must be the same as in the Rust compiler: what a program prints, how it stops and with which text. The text of the IR may differ.

## How it talks to LLVM

It writes LLVM IR as text, one text for each module, and hands that to LLVM through a dozen functions of its C API: parse, run passes, write the object (`code/llvm.ks`).

| Way | For | Against |
|---|---|---|
| **Text** (taken) | No declaration in KS of 150 C functions. Each thread writes its own text without LLVM. `--emit-llvm`, tests and bug reports have it for nothing. A hash of the text is an exact key for a kept object. Debug info and metadata are text too | LLVM has to parse it |
| C API, call by call, as inkwell does | No parser | All calls are `unsafe` and unknown to the checker; nothing of it is there without LLVM |
| Bitcode, as Zig writes it | Fast to parse | A format to write and keep right for each version of LLVM, and to debug. Can replace the writer later: only `text.ks` knows how an instruction looks |

Measured with the compiler itself (60,000 lines, 69 modules, 74 MB of IR): the parser takes far less than a second in all, and the passes and machine code 90 s of CPU time.

Looked at: Zig wrote its own builder for bitcode to be free of the C++ API and to need LLVM only at the end (ziglang/zig#13265): the same border as here. Carbon lowers in one walk with a context for each file and one for each function, and makes instances with the same code once. rustc splits by module and into generic and other functions; larger parts optimize better and are reused less.

## One place for each CPU and system

- `code/target.ks`: `Cpu` with what depends on the kind of CPU, x86-64 or ARM (intrinsics, and how they differ), next to it the names, features, versions for `@multiversion`, `cpuid` and the start of LLVM's backends, and `Platform` with what depends on the system and has a `Cpu`: triple, data layout, `stdout` of C, threads, the manifest of Windows.
- `driver/system.ks`: the trait `System`, with files, folders, other programs, the environment and what the linker is told. `system_windows.ks` and `system_linux.ks` have it, and what all but Windows share is in `system_posix.ks`. Each system also has a small file next to `ksc.ks` that starts the compiler with its type.
- Std: files with the ending `_windows`, `_posix` (all but Windows) or `_linux`, and `_linux_x86` or `_linux_arm` for one kind of CPU. `parse/std_files.ks` picks them.

Nothing else may ask which system or CPU it is. The compiler makes programs for the system it runs on, for either kind of CPU. What a new system or CPU needs is in `docs/HANDOFF.md`.

## Parts

- `code/text.ks`: the text of a module. Values are numbers `%7`, blocks `b3`. The entry block, with its `alloca`s, is written last and put in front.
- `code/layouts.ks`: size, alignment and LLVM type of each type, the niches of an `enum`, what a function returns in registers. By the id of the type, once for a program.
- `code/function.ks`: one unit: locals, places, instructions, ends of blocks. `in_place.ks`: which locals can lie where their value ends up.
- `code/builtins.ks`, `code/lanes.ks`, `code/atomics.ks`, `code/threads.ks`, `code/waits.ks`: what only the compiler knows.
- `code/runtime.ks`, `code/stops.ks`: the entry point, stops, and what is not in std.
- `code/modules.ks`: which module each function is in. `code/links.ks`: the names of functions in a module. `code/llvm.ks`: the C API.
- `code/tests.ks`: the runner of `ksc test`. `code/debug.ks`: `-g`. `code/versions.ks`: `@multiversion`.
- `driver/objects.ks`: the object files, made by several threads or kept from the last build. `driver/start.ks`, `commands.ks`: the commands.

A drop is a unit of its own already, so codegen only calls it.

**Modules and threads.** A program of up to 70,000 instructions is one module. In a larger one, a function has one module, with a symbol from its name, and small ones are copied into each module that calls them. Where a module ends depends only on names and sizes near that place, so an edit leaves the others as they are. Threads take the largest module that is left. LLVM needs a stack of 64 MB: the linker gives that to all threads of the compiler on Windows (`KS_DEEP_STACK` in `base_cases.cpp`), `system_linux.ks` asks for it on Linux. `KSC_SPLIT=300` makes many small modules, for tests.

**Kept objects.** A module's text has numbers of its own, so a hash of it says if the object of the last build can be used. The folder is `KSC_CACHE` or one of the user; `KSC_CACHE=0` keeps nothing, `KSC_CACHE_LIMIT` sets its size. `--time-report` shows what was kept.

**C++.** Two files that both compilers use, in `crates/ks_codegen/cpp`: `pgo.cpp` for what LLVM's C API lacks, and `base_cases.cpp` with two passes: the base case of a recursion where it is called, and wide masks between blocks.

## Rules

- No `noalias` for a local of a copied base case, nor for any other local: only parameters and the result pointer get it, and lists that `alias.ks` holds apart. The copy of a base case gets no more than the call would have got.
- Loops whose two indices meet have a compare in MIR (`finish/meets.ks`). Codegen adds nothing.
- `ks-base-cases` (C++) does the base cases. The step for it in MIR (`finish/base_cases.ks`) is off, as it made binary-trees 0.95x and tree-four 0.91x as fast.
- `__copies_bits` is answered from `Program.known`.
- What the checker or lowering leaves undecided is an error, "this compiler cannot check `X` yet", so no wrong program passes by it.
- All `Return`s of a function go to one block: with several `ret`, LLVM left loops over iterators as they were (k-nucleotide 0.92x). Only a function whose value is made in a single place returns it there (tree-sum 0.95x otherwise).
- `scopes.ks` says which lists of a function stay apart (struct-buffers 0.67x without). `@cold` of a method is a flag of its node, not an attribute of the function (binary-trees 0.70x without).
- What a kernel of a `par for` captures and is a constant is written into it as one (`constants.ks`; matmul 0.86x without).
- A function of C is declared with its types: with others LLVM does not know what `memcpy` or `sqrt` does.
- The frames of functions that wait are laid out for the whole program before any text, so such a function can be in any module.
- One place of code in a cache line or another moves a result by 2%. A loss below 3% is looked at only with the hot loop side by side; if the instructions are the same, it is written down as that.
- Std stays small. What only the compiler needs of a system is in `driver/system_*.ks` on top of C, since a new API in std is a decision for J.
- Std, `docs/errors` and `docs/guide` are in the executable: `run.py build` puts them in `libks_files.a`, and `driver/own_files.ks` finds them there. After a change of one of them the compiler has to be linked again.

## Allocator, locks and printing

They are code of std: `core/alloc.ks`, `core/locks.ks`, `core/io.ks`. For raw functions like `__ptr_alloc`, code generation calls `__alloc`, `__realloc` and `__dealloc` of std, with the size and the alignment of a buffer. All programs have these, so `check/hidden.ks` adds them first.

## What differs from the Rust compiler

- `ksc smoke` and `KSC_CHECK_PROOFS` are only in the Rust one. Hints of `ksc check` are only in this one.
- `--emit-mir` shows the MIR of KS in the way of Rust's, so its details are other ones.
- With `--emit-llvm`, functions have names that say what they are (`List__push__u8`).
- The place of three errors about waits is the block or body, not the whole item.

How fast its programs are against those of the Rust compiler: `docs/BENCH.md` §6.
