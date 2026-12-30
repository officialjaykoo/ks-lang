# Current state and what is left

The one page about where KS-Lang stands. It is overwritten when that changes and does not grow: what was done, and why, is in the messages of the commits.

Status: 2026-12-30.

## What there is

- **The language** is complete for what was planned up to now, and frozen since 2026-12-26: `docs/SPEC.md`. What Rust has and KS does not, and which names of std are planned: `docs/SCOPE.md`.
- **Two compilers, one std.**
  - `compiler/` is written in KS. It is the main one: it builds itself to the same bytes, passes the test suite, and is the only one that gets new features. How it is built: `docs/design/ks-compiler.md`.
  - `crates/` is written in Rust. It is frozen: it makes the first `ksc` on a new machine, and gets only bug fixes.
  - Std is `crates/ks_sema/src/std`, for both. The Rust compiler builds `compiler/` and std on a new machine, so neither may use what only the KS compiler can do.
- **Systems:** Windows x86-64 and Linux x86-64 (glibc), with the network and `EventedIo` on both. The compiler makes programs only for the system it runs on.
- **Programs** in `examples/`: JSON, images, an HTTP server.
- **Speed:** all numbers are in `docs/BENCH.md` §6. The full run of 2026-12-26 on Windows: geomean of the 17 problems 1.33x Rust-safe on 1 thread, 1.18x on 6.

## What is slower than Rust

x-times Rust-safe if nothing else is said. Causes and what was ruled out: `docs/BENCH.md` §6.

| Where | Now |
|---|---|
| `struct-buffers`, 6 threads | 0.718x, a regression of the scheduler in KS; cause not found |
| `mandelbrot`, 6 threads | 0.823x, noisy |
| `arc-contention`, 6 threads; on 4 E-cores | 0.931x, noisy; 0.981x, noisy |
| `thread-contention`, 6 threads; on 4 E-cores | 0.962x, noisy; 0.960x |
| `par-sort` on 4 E-cores | 0.997x, within the noise |
| `channel`, 1 thread | 0.993x |
| HTTP on Windows, 1 connection | 0.88x Tokio, noisy |
| HTTP on Linux, 512 connections | 0.93x Tokio, cause known |

## What comes next

In this order:

1. Linux on ARM.
2. macOS on Apple silicon.
3. Prebuilt `ksc` files, so that a new machine needs no Rust.

What stands in the way, from reading the code. Nothing of it was tried.

**Both ARM systems**
- `compiler/code/target.ks` is for x86-64 only: it starts LLVM's X86 backend, and has the names of CPUs, the features behind `@multiversion`, `cpuid`, intrinsics (`rsqrt`, `rcp`, `pshufb`, `permd`, `pause`), and one triple and data layout for each system. These need a second set, chosen by the CPU.
- The intrinsics have to get a form for ARM where they are used: `code/lanes.ks`, `code/builtins.ks`.
- `@multiversion` and `--target-cpu` know only names of x86. Which ones ARM gets is a question for J.
- The vectorized sorts and `matmul_add` ask for AVX2 (`__simd_has_avx2`). Without it, sorts take the scalar way, which is right but slower. There is no version for NEON.
- What a function returns in registers and how C passes values has to be checked against the ABI of ARM.
- The Rust compiler has the same limits, so the first `ksc` for ARM has to be made on x86-64 for ARM, or the Rust one has to learn it too.

**Linux on ARM**
- `std/core/tasks_linux.ks`: a record of `epoll` has 12 bytes on x86-64 and 16 on ARM, and `futex` is system call 202 only on x86-64.
- `compiler/driver/system_linux.ks`: the layout of `stat` is another one.

**macOS**
- `std/core/tasks_linux.ks`, `std/net/net_linux.ks` and `std/core/io_linux.ks` need a counterpart: there is `kqueue` in place of `epoll`, `eventfd` and `timerfd`, no `futex`, no `accept4`, and another name for `errno`.
- `sockaddr` begins with its length, and the numbers of errors and socket options differ. `std/net/net_posix.ks` has those of Linux.
- `std/io/ready_posix.ks` and `compiler/driver/system_posix.ks` call `fcntl` as a function with three fixed parameters. It is variadic, which on Apple silicon is another way to pass the third. KS cannot declare variadic functions.
- `stdout` of C has another name (`__stdoutp`), and the path of the running program comes from a function of its own.

**Prebuilt files**
- On Windows `ksc` needs DLLs of MSYS2 (LLVM, `libstdc++`, `libffi`, `zlib`, `zstd`, `winpthread`), on Linux those of LLVM 23.
- `ksc` calls a C compiler to link (`KS_CC`), so a machine without `clang` can check programs but not build them.

**Without a date:** the tools and names listed as planned in `docs/SCOPE.md`, an enum layout with fewer copies, an extension of the prover, NEON sorts, AVX-512 (postponed), and the ways to more speed in `docs/BENCH.md` §7.

## Open questions for J

1. *Proposal* in SPEC §10, built and never confirmed: printing an f-string longer than 1024 bytes writes it in parts. Only the size is open.
2. Does the 3% gate of stages 4 and 5 count at 1 thread only, as the Stage 3 verdict did, or at 6 threads too? `docs/BENCH.md` does not say. *Proposal:* the verdict is taken at 1 thread; 6 threads are reported, and a drop there is looked into only if an interleaved A/B confirms it.
3. *Proposal:* `requires` accepts `s.byte_len()` of a `Str` or `String`. The prover could use it as it is. Both compilers reject it (E0047), although the help of E0046 can suggest to "let this function require it".
4. SPEC §5 says that a feature has one name, and §4 that there is no `Clone`. Std has `clone()` and `copy()` on `Rc` and `Arc`, which do the same, and `clone()` on `Sender` and `Receiver`. Which one is right, SPEC or std?
5. SPEC §5 says that what allocates has no noun as its name. `io.args()` and `env.args()` give a new `List[String]`, and are two names for one thing. An exception, or another name?
6. SPEC §5 allows nine abbreviations. Std also has `iter`, `args`, `recv`, `addr`, `rev`, `div`, `rem`, `sqrt` and others. A longer list, or other names?

A possible later addition, no question: a `Task[()]` for `let t = g.start(..)` of a closure without a result, which returns `()` now.

## Known issues

**The language and std**
- With `T: SimdElem + Q`, a call of a method of `Q` is ambiguous (E0006) if another trait of the program has the same method for that number type.
- A field moved before a `break` in a `for` or `while` is rejected (E0011) if the field is not moved on every way out; in a `loop` it is accepted.
- A `break` of a loop inside of a `defer` is rejected (E0023), although it is safe.
- A closure in a `Box[fn]` that blocks the thread when it is called gives no E0060, and an error about a wait in a generic function of std has its place in std.
- `BlockingIo` cannot interrupt a network call that has begun: a canceled task goes on until the other side answers.
- In a program that cancels, a thread that waits for a task with `BlockingIo` does not help with other tasks of the group. That can be slower than without a cancel; not measured.
- Nobody can cancel a group from inside one of its tasks, and a body that waits for its tasks one after the other sees an error only when it gets to that task. `g.wait_next(io)` is planned for that.
- The prover forgets the length of a `String` at `push`, `push_str` and `truncate`, and knows nothing of the results of `find`, `trim` and `char_indices` or of the length of `s.copy()`. Nor does it follow an `i64` in a tuple.

**The compiler and its tools**
- `bench/mir/rust`, the helper that compares MIR with the Rust compiler, does not compile since `3b26516`. So most commands of `bench/mir/run.py` do not work. `bench/code/run.py` does not need it, but for the list of benchmarks in that script.
- On Windows `ksc` loads DLLs of MSYS2, so run it inside `scripts/devenv.*`.
- MSYS2's `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` adds it.
- Tests are linked one after the other on the laptop (`-j 1`): in parallel, `ld` ran out of memory.
- At 6 threads the ratios of `graph-bfs`, `mandelbrot`, `arc-contention` and `struct-buffers` spread by 6 to 21%, so 10 runs cannot decide a gate of 3% there.
