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
- **Programs** in `examples/`: JSON (the package came from it), images, an HTTP server.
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

**The Linux archives** of release 0.0.1, which has only the one for Windows. `release.yml` makes and tests them on Ubuntu 20.04; J looks at the result and decides. Later releases are built and tested on the laptop.

**macOS** is put off (J, 2026-12-30). The code for it is on the branch `macos-ci`, and no program of KS has run on a Mac yet.

**Packages** are built: `docs/design/ks-packages.md`. The first one is https://github.com/officialjaykoo/ks-json.

**Linux on ARM** runs on a real CPU in CI, the job `test-linux-arm`. What is not there:
- Any number for its speed.
- The vectorized sorts and `matmul_add` ask for AVX2 (`__simd_has_avx2`). ARM takes the scalar way, which is right but slower.
- `Mask.to_bitmask` and the look at a group of `Map` take several instructions there, as NEON has no `movemask`. Four bits for each lane (`shrn`) would be enough to find the first match.
- `--pgo` was not tried.

What stands in the way of macOS on `main`. The half for ARM is there: `ARM` in `compiler/code/target.ks`. A `Platform` for macOS takes it as it is.

**macOS**
- `std/core/tasks_linux.ks`, `std/net/net_linux.ks` and `std/core/io_linux.ks` need a counterpart: there is `kqueue` in place of `epoll`, `eventfd` and `timerfd`, no `futex`, no `accept4`, and another name for `errno`.
- `sockaddr` begins with its length, and the numbers of errors and socket options differ. `std/net/net_posix.ks` has those of Linux.
- `std/io/ready_posix.ks` and `compiler/driver/system_posix.ks` call `fcntl` as a function with three fixed parameters. It is variadic, which on Apple silicon is another way to pass the third. KS cannot declare variadic functions.
- C on Apple silicon wants numbers of 8 and 16 bits extended to 32 by the caller, which on Linux the callee does. Calls and declarations of C need `signext` and `zeroext`.
- `stdout` of C has another name (`__stdoutp`), and the path of the running program comes from a function of its own.

**Prebuilt files**
- `--pgo=train` needs clang and its profile runtime, which are not in the archives.
- On Linux a program needs `clang` or `gcc` to be linked.
- `ksc.exe` is not signed, so Windows may warn about it.

**Without a date:** the tools and names listed as planned in `docs/SCOPE.md`, an enum layout with fewer copies, an extension of the prover, NEON sorts, AVX-512 (postponed), and the ways to more speed in `docs/BENCH.md` §7.

## Open questions for J

Names and rules of std that are *proposals* until J has looked at them:
- `pow`, `sin`, `cos`, `exp`, `log` (J's list), and `dir`, `env`, `udp`, `utc`, `stat` are not in the list of short forms that SPEC §5 allows.
- `io.env_var` is a noun like `io.args`, though both ask the system, and `io.utc_now` is one like `io.now`.
- `get_or_insert` instead of `entry`; `PriorityQueue` gives the smallest first; `Path` is only functions for plain text; the module `std.random`.

A possible later addition, no question: a `Task[()]` for `let t = g.start(..)` of a closure without a result, which returns `()` now.

## Known issues

**The language and std**
- With `T: SimdElem + Hash`, `x.hash()` calls the `hash` of a trait of the program if the number type has one, and not that of the bound; with `T: Hash` it is that of the bound. So for each trait of std.
- With `T: SimdElem + Q`, where only one number type has `Q` and that type has the same method from another trait too, only a parameter `x: T` finds the method of `Q`. An element or a `let` is still ambiguous (E0006).
- A closure in a `Box[fn]` that blocks the thread when it is called gives no E0060, and an error about a wait in a generic function of std has its place in std.
- `BlockingIo` cannot interrupt a network call that has begun: a canceled task goes on until the other side answers.
- In a program that cancels, a thread that waits for a task with `BlockingIo` does not help with other tasks of the group. That can be slower than without a cancel; not measured.
- Nobody can cancel a group from inside one of its tasks, and a body that waits for its tasks one after the other sees an error only when it gets to that task. `g.wait_next(io)` is planned for that.
- The prover knows nothing of the results of `find`, `trim` and `char_indices` of a text. Nor does it follow an `i64` in a tuple.

**The compiler and its tools**
- The Rust compiler, which is frozen, takes `sin`, `exp`, `pow` and the like from mingw-w64 on Windows: 2.5 to 7 times slower than those that the KS compiler takes.
- `-128i8` stops as an overflow under `ksc test`.
- On Windows a `ksc` that `run.py` made loads DLLs of MSYS2, so run it inside `scripts/devenv.*`.
- MSYS2's `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` adds it.
- Tests are linked one after the other on the laptop (`-j 1`): in parallel, `ld` ran out of memory.
- At 6 threads the ratios of `graph-bfs`, `mandelbrot`, `arc-contention` and `struct-buffers` spread by 6 to 21%, so 10 runs cannot decide a gate of 3% there.
