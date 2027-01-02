# Current state and what is left

The one page about where Pado stands. It is overwritten when that changes and does not grow: what was done, and why, is in the messages of the commits.

Status: 2027-01-01.

## What there is

- **The language** is complete for what was planned up to now, and frozen since 2026-12-26: `docs/SPEC.md`. What Rust has and Pado does not, and which names of std are planned: `docs/SCOPE.md`.
- **The compiler** (`compiler/`) is written in Pado and builds itself to the same bytes. A new machine starts with a released one: `docs/design/pado-compiler.md`. Std is in `std/`, the test suite in `tests/`. Embedded Clang 23 codegen powers `[c]` package sources (with IR inlining and C ABI checks) and `pado bind FILE.h`. The first compiler, in Rust, was deleted on 2026-12-31; the last commit with it is `e409c32`.
- **Systems:** Windows x86-64, Linux x86-64 and Linux on ARM (glibc), with the network and `EventedIo` on all. The compiler makes programs for the system it runs on, and on Linux for either kind of CPU.
- **Programs** in `examples/`: JSON (the package came from it), images, an HTTP server.
- **Speed:** all numbers are in `docs/BENCH.md` §6. The full run of 2026-12-26 on Windows: geomean of the 17 problems 1.33x Rust-safe on 1 thread, 1.18x on 6.

## What is slower than Rust

x-times Rust-safe if nothing else is said. Causes and what was ruled out: `docs/BENCH.md` §6.

| Where | Now |
|---|---|
| `mandelbrot`, 6 threads | 0.96x |
| `arc-contention`, 6 threads; on 4 E-cores | 0.931x, noisy; 0.981x, noisy |
| `thread-contention`, 6 threads; on 4 E-cores | 0.962x, noisy; 0.960x |
| `par-sort` on 4 E-cores | 0.997x, within the noise |
| `channel`, 1 thread | 0.993x |
| HTTP on Windows, 1 connection | 0.95x Tokio |
| HTTP on Linux, 512 connections | 0.93x Tokio, cause known |

## What comes next

**Release 0.0.4** is prepared for Windows x64 only (2027-01-02), the first release under the name Pado (`pado`, `.pa`). Linux needs to be built from source for now; releases **0.0.3** and older are KS-Lang (`ksc`, `.ks`).

**macOS** is put off (J, 2026-12-30). The code for it is on the branch `macos-ci`, and no program of Pado has run on a Mac yet.

**Packages** are built: `docs/design/pado-packages.md`. The first one is https://github.com/officialjaykoo/pado-json. In a local commit (not yet on `main`, pending a release with the new std additions) it implements `Sink` and `Source` of `std.data`, `Tree` editing, indented output and `Stream`.

**Linux on ARM** runs on a real CPU in `ci.yml` and `release.yml`, both started by hand. What is not there:
- Any number for its speed.
- The vectorized sorts and `matmul_add` ask for AVX2 (`__simd_has_avx2`). ARM takes the scalar way, which is right but slower.
- `Mask.to_bitmask` and the look at a group of `Map` take several instructions there, as NEON has no `movemask`. Four bits for each lane (`shrn`) would be enough to find the first match.
- `--pgo` was not tried.

What stands in the way of macOS on `main`. The half for ARM is there: `ARM` in `compiler/code/target.pa`. A `Platform` for macOS takes it as it is.

**macOS**
- `std/core/tasks_linux.pa`, `std/net/net_linux.pa` and `std/core/io_linux.pa` need a counterpart: there is `kqueue` in place of `epoll`, `eventfd` and `timerfd`, no `futex`, no `accept4`, and another name for `errno`.
- `sockaddr` begins with its length, and the numbers of errors and socket options differ. `std/net/net_posix.pa` has those of Linux.
- `std/io/ready_posix.pa` and `compiler/driver/system_posix.pa` call `fcntl` as a function with three fixed parameters. It is variadic, which on Apple silicon is another way to pass the third. Pado now supports variadic `extern "C" fn(..., ...)`, so those declarations can be updated when macOS is resumed.
- C on Apple silicon wants numbers of 8 and 16 bits extended to 32 by the caller, which on Linux the callee does. Calls and declarations of C need `signext` and `zeroext`.
- `stdout` of C has another name (`__stdoutp`), and the path of the running program comes from a function of its own.

**Prebuilt files**
- `--pgo=train` needs clang and its profile runtime, which are not in the archives.
- On Linux a program needs `clang` or `gcc` to be linked.
- `pado.exe` is not signed, so Windows may warn about it.

**Without a date:** the tools and names listed as planned in `docs/SCOPE.md`, an enum layout with fewer copies, an extension of the prover, NEON sorts, AVX-512 (postponed), and the ways to more speed in `docs/BENCH.md` §7.

## Open questions for J

- **`std.ffi.Library` and `call_address` are a proposal.** They find a C library while the program runs. The package `http` uses the TLS of Windows with them and still builds on Linux, where `https` is an error. Calling `extern "C" fn(..)` values in `unsafe` is now supported; system-specific files (`_windows`, `_posix`) in user packages remain open.

Possible later additions, no questions: a `Task[()]` for `let t = g.start(..)` of a closure without a result, which returns `()` now.

## Known issues

**The language and std**
- `BlockingIo` cannot interrupt a network call that has begun: a canceled task goes on until the other side answers.
- In a program that cancels, a thread that waits for a task with `BlockingIo` does not help with other tasks of the group. That can be slower than without a cancel; not measured.
- A body that waits for its tasks one after the other sees an error only when it gets to that task. `g.wait_next(io)` is planned for that.
- The prover knows nothing of the results of `trim` and `char_indices` of a text. Nor does it follow an `i64` in a tuple.
- On Linux, a program that `io.run` starts does not get a variable that code in C has added with `setenv`. Changed and removed ones are right.

**The compiler and its tools**
- With `clang` as the linker on Windows, `-L` cannot name a folder with characters outside of the code page of the system.
- On Windows a `pado` that `run.py` made loads DLLs of MSYS2, so run it inside `scripts/devenv.*`.
- `channel[Slice[i64]](4)` gives "this compiler cannot check `main` yet" instead of E0024.
- At 6 threads the ratios of `graph-bfs`, `mandelbrot`, `arc-contention` and `struct-buffers` spread by 6 to 21%, so 10 runs cannot decide a gate of 3% there.
