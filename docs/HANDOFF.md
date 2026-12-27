# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-26, after the full suite and the full benchmark run)

- **Stages 0 to 4.5 are done:** three real programs in `examples` (JSON, images, an HTTP server) and async with `IocpIo`. `docs/ROADMAP.md` has the commits, `docs/history/stage4.md` the log.
- **Language freeze — COMPLETE (2026-12-26):** rules that would break programs if they changed later (parts 1 and 1b: SPEC §2, §3, §10; `settled_rules.rs`), `Copy` only with `@derive(Copy)` (SPEC §4, E0063), canceling tasks (part 2: SPEC §9.3, `std/core/cancel.ks`, `tasks_that_wait.rs`). The docs are up to date with it.
- **Full suite (`6d01fce`):** 597 passed, 0 failed, 0 ignored in 100 suites, no warnings. Soundness: `check_proofs.py alias` no difference, `gen` 200 programs no false proof, `loans` 200 programs, one stop that was a mistake of the generator (`e4ccc4c` fixes it; that seed and 100 new programs are clean).
- **Benchmarks (`e4ccc4c`, all numbers in `docs/BENCH.md` §6):** all 17 at 1 thread 1.33x Rust-safe (Stage 3: 1.22x), at 6 threads 1.18x (1.16x). None of the 17 is below 1.0x at 1 thread. Below 1.0x of Rust-safe: `struct-buffers` 6t 0.718x, `mandelbrot` 6t 0.823x, `arc-contention` 6t 0.931x and 4 E-cores 0.981x, `thread-contention` 6t 0.962x and 4 E-cores 0.960x, `par-sort` 4 E-cores 0.997x, `channel` 1t 0.993x; HTTP with 1 connection 0.88x Tokio; the parser in KS 0.83x to 0.90x of the one in Rust.
- **Stage 4 gate (no problem more than 3% below Stage 3): missed.** 1t: `struct-buffers` -6.6%, `particles` -4.5%. 6t: `graph-bfs` -41.7%, `struct-buffers` -32.2%, `arc-contention` -16.8%, `mandelbrot` -4.4%. Programs built by the Stage 3 compiler give the same as today's in all of these within the noise, except `struct-buffers` 6t: that one is a regression of KS, which starts with the scheduler in KS (`b6d3409`).
- **The language freeze is complete (2026-12-26, decided by J).** `Deque[T]` keeps its name.
- **Next up:** the list under "After the freeze"; not started. `struct-buffers` at 6 threads was looked into and not fixed, see "Known issues".
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. Run full verification with `.\scripts\verify.ps1` (or `.\scripts\verify.ps1 -Bench`); uses `-j 1` because parallel linking ran `ld` out of memory on the laptop.

## Stage plan

- **Stages 0–3** — **CLOSED** (Stage 3 at `183c44b`).
- **Stage 4 — Three real programs + async:** **4.0** tooling, SIMD, dispatch; **4.1** JSON; **4.2** images; **4.3** memory rules and usability; **4.4** HTTP server; **4.5** async — all **DONE**. The full suite that ends the **language freeze** is green.
- **After the freeze, in this order:** enum layout and copies, then race the KS parser against the Rust one again; reuse fuzzer; string utilities; `ksc doc --json`; extension of the built-in prover; the std that the compiler needs; flat fast parser and self-hosting (Stage 6).
- **Stage 5 — Platforms:** Windows x64 and Linux x64 first; includes 9b NEON multiversioning and NEON SIMD sort on ARM. Its place in the order above is not decided.

## Open questions for J

1. *Proposal* in SPEC, built and never confirmed: printing an f-string longer than 1024 bytes writes it in parts (SPEC §10). Only the size is open, and it can change later.
2. SPEC §7.10 says that language features never allocate on their own, but the scheduler takes the blocks for tasks and groups from `malloc` (§9). Should §7.10 name that as an exception?
3. Does the 3% gate of stages 4 and 5 count at 1 thread only, as the Stage 3 verdict did, or at 6 threads too? `docs/BENCH.md` does not say. *Proposal:* the verdict is taken at 1 thread; 6 threads are reported, and a drop there is looked into only if an interleaved A/B confirms it.

4. *Proposal:* `requires` accepts `s.byte_len()` of a `Str` or `String` parameter. The prover could use it as it is; it is an error now because the language is frozen, although the help of E0046 suggests to "let this function require it".

Possible later addition, no question: a `Task[()]` for `let t = g.start(..)` of a closure without a result, which returns `()` now.

## Known issues

- `ksc.exe` loads MSYS2 DLLs (`libstdc++-6`, `libffi-8`, `libz-1`, `libzstd`, `libwinpthread-1`), so run inside `scripts/devenv.*`.
- MSYS2 `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` adds it.
- User PATH has Android NDK clang and WinLibs UCRT gcc; always use `scripts/devenv.*`.
- Parallel linking of `ksc` integration tests ran `ld` out of memory on the laptop; use `cargo test --workspace -j 1` or `cargo test -p ksc --no-fail-fast -j 1`.
- With `T: SimdElem + Q`, a call of a method of `Q` is ambiguous (E0006) if another trait of the program has the same method for that number type.
- A field moved before a `break` in a `for` or `while` is still rejected (E0011) if the field is not moved on every way out; in a `loop` it is accepted.
- A `break` of a loop inside of a `defer` is rejected (E0023), although it is safe.
- `BlockingIo` cannot interrupt a network call that has begun: a canceled task goes on until the other side answers.
- In a program that cancels, a thread that waits for a task with `BlockingIo` does not help with other tasks of the group. That can be slower than without a cancel; not measured.
- Nobody can cancel a group from inside one of its tasks, and a body that waits for its tasks one after the other sees an error only when it gets to that task. `g.wait_next(io)` is planned for that.
- The network and `IocpIo` exist only on Windows. On Linux the methods for TCP return `Unsupported`.
- The scheduler takes blocks for tasks and groups from `malloc`, uses them again and never gives them back (`std/core/tasks.ks`, SPEC §9); `alloc_count` does not count them.
- `struct-buffers` at 6 threads is about 0.78x Rust-safe, with the C pool before `b6d3409` about 0.92x. The work itself is slower there, by 12 to 15% for each cell, and only if the data is larger than the L3 cache. The cause is not found. Next to try: hardware counters (L3 misses, memory reads) of both builds, and the C pool linked to today's compiler.
- At 6 threads the ratios of `graph-bfs`, `mandelbrot`, `arc-contention` and `struct-buffers` spread by 6 to 21%, so a 3% gate cannot be decided from 10 runs there.

## Session log

### 2026-12-27: The length of a `Str` is followed
- A range of a `Str` or `String` is proven by the rules for slices; that no character is cut is still checked at run time. Eight `checked` went. Only the related tests ran, no full suite and no benchmark. Full log in `docs/history/stage4.md`. The sessions since 2026-12-26 in between have no entry, only their commits (`3f46acf` to `be0acbf`).

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
