# Current state and what is left

The one page about where KS-Lang stands. It is overwritten when that changes and does not grow: what was done, and why, is in the messages of the commits.

Status: 2026-12-30.

## What there is

- **The language** is complete for what was planned up to now, and frozen since 2026-12-26: `docs/SPEC.md`. What Rust has and KS does not, and which names of std are planned: `docs/SCOPE.md`.
- **Two compilers, one std.**
  - `compiler/` is written in KS. It is the main one: it builds itself to the same bytes, passes the test suite, and is the only one that gets new features. How it is built: `docs/design/ks-compiler.md`.
  - `crates/` is written in Rust. It is frozen: it makes the first `ksc` on a new machine, and gets only bug fixes.
  - Std is `crates/ks_sema/src/std`, for both. The Rust compiler builds `compiler/` and std on a new machine, so neither may use what only the KS compiler can do.
- **Systems:** Windows x86-64, Linux x86-64 and Linux on ARM (glibc), with the network and `EventedIo` on all. The compiler makes programs for the system it runs on, and on Linux for either kind of CPU.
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

1. macOS on Apple silicon.
2. Prebuilt `ksc` files, so that a new machine needs no Rust.
3. Packages: `docs/design/ks-packages.md`. Projects, folders as dependencies and `ksc add` are built (jobs 1 to 3); next is JSON as the first package (job 4). None of it has run on Windows yet: `projects.rs`, `packages.rs` and `add.rs` with the KS compiler.

**Linux on ARM** was tested only in an emulator on x86-64, which may not show a missing barrier. The first run on a real CPU is the job `test-linux-arm` in CI. What is not there:
- Any number for its speed.
- The vectorized sorts and `matmul_add` ask for AVX2 (`__simd_has_avx2`). ARM takes the scalar way, which is right but slower.
- `Mask.to_bitmask` and the look at a group of `Map` take several instructions there, as NEON has no `movemask`. Four bits for each lane (`shrn`) would be enough to find the first match.
- `--pgo` was not tried.

What stands in the way of macOS, from reading the code. The half for ARM is there: `ARM` in `compiler/code/target.ks`. A `Platform` for macOS takes it as it is.

**macOS**
- `std/core/tasks_linux.ks`, `std/net/net_linux.ks` and `std/core/io_linux.ks` need a counterpart: there is `kqueue` in place of `epoll`, `eventfd` and `timerfd`, no `futex`, no `accept4`, and another name for `errno`.
- `sockaddr` begins with its length, and the numbers of errors and socket options differ. `std/net/net_posix.ks` has those of Linux.
- `std/io/ready_posix.ks` and `compiler/driver/system_posix.ks` call `fcntl` as a function with three fixed parameters. It is variadic, which on Apple silicon is another way to pass the third. KS cannot declare variadic functions.
- C on Apple silicon wants numbers of 8 and 16 bits extended to 32 by the caller, which on Linux the callee does. Calls and declarations of C need `signext` and `zeroext`.
- `stdout` of C has another name (`__stdoutp`), and the path of the running program comes from a function of its own.

**Prebuilt files**
- On Windows `ksc` needs DLLs of MSYS2 (LLVM, `libstdc++`, `libffi`, `zlib`, `zstd`, `winpthread`), on Linux those of LLVM 23.
- `ksc` calls a C compiler to link (`KS_CC`), so a machine without `clang` can check programs but not build them.

**Without a date:** the tools and names listed as planned in `docs/SCOPE.md`, an enum layout with fewer copies, an extension of the prover, NEON sorts, AVX-512 (postponed), and the ways to more speed in `docs/BENCH.md` §7.

## Open questions for J

None.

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
- The prover forgets the length of a `String` at `push`, `push_str` and `truncate`, and knows nothing of the results of `find`, `trim` and `char_indices` or of the length of `s.clone()`. Nor does it follow an `i64` in a tuple.

**The compiler and its tools**
- On Windows `ksc` loads DLLs of MSYS2, so run it inside `scripts/devenv.*`.
- MSYS2's `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` adds it.
- Tests are linked one after the other on the laptop (`-j 1`): in parallel, `ld` ran out of memory.
- At 6 threads the ratios of `graph-bfs`, `mandelbrot`, `arc-contention` and `struct-buffers` spread by 6 to 21%, so 10 runs cannot decide a gate of 3% there.
