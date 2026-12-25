# Handoff

Each session overwrites "Current state", "Stage plan", "Open questions for J", and "Known issues", replaces the single latest session entry below, and adds the full entry to the top of the current stage's history file (see `docs/HISTORY.md`, currently `docs/history/stage4.md`). `HANDOFF.md` must not grow over time.

## Current state (2026-12-26, before the full suite that ends the language freeze)

- **Stages 0 to 4.5 are done:** three real programs in `examples` (JSON, images, an HTTP server) and async with `IocpIo`. `docs/ROADMAP.md` has the commits, `docs/history/stage4.md` the log.
- **Language freeze — all parts DONE (2026-12-26):** rules that would break programs if they changed later (parts 1 and 1b: SPEC §2, §3, §10; `settled_rules.rs`), `Copy` only with `@derive(Copy)` (SPEC §4, E0063), canceling tasks (part 2: SPEC §9.3, `std/core/cancel.ks`, `tasks_that_wait.rs`). The docs are up to date with it.
- **Not run since the freeze began:** the full test suite, and any timing. The related tests of each part passed.
- **Benchmarks:** the last full run is the Stage 3 verdict (`183c44b`: all 17 at 1 thread 1.22x Rust-safe, general 1.03x, edge 1.55x; below 0.90x: `nbody`, 0.890x). Later numbers come from single commits (`docs/FASTEST.md`, "Done since"). Below 1.0x of Rust-safe there: `graph-bfs` 0.992x, par-sort on 4 E-cores 0.92x. The Stage 4 gate (no problem more than 3% slower than in Stage 3) is not measured.
- **Next up:** the full suite, which ends the freeze; then the list under "After the freeze".
- **Toolchain:** Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. Run full verification with `.\scripts\verify.ps1` (or `.\scripts\verify.ps1 -Bench`); uses `-j 1` because parallel linking ran `ld` out of memory on the laptop.

## Stage plan

- **Stages 0–3** — **CLOSED** (Stage 3 at `183c44b`).
- **Stage 4 — Three real programs + async:** **4.0** tooling, SIMD, dispatch; **4.1** JSON; **4.2** images; **4.3** memory rules and usability; **4.4** HTTP server; **4.5** async — all **DONE**. The **language freeze** ends with the full suite.
- **After the freeze, in this order:** enum layout and copies, then race the KS parser against the Rust one again; reuse fuzzer; string utilities; `ksc doc --json`; extension of the built-in prover; the std that the compiler needs; flat fast parser and self-hosting (Stage 6).
- **Stage 5 — Platforms:** Windows x64 and Linux x64 first; includes 9b NEON multiversioning and NEON SIMD sort on ARM. Its place in the order above is not decided.

## Open questions for J

Two *proposals* in SPEC that are built and were never confirmed; neither has to be settled for the freeze to be tested:

1. The name `Deque[T]` (SPEC §4), after `List` and `Map`. The name is in std, so a change after the freeze breaks programs.
2. Printing an f-string longer than 1024 bytes writes it in parts (SPEC §10). Only the size is open, and it can change later.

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
- SPEC §9 says that a task needs no heap allocation. The scheduler takes blocks for tasks and groups from `malloc`, uses them again and never gives them back (`std/core/tasks.ks`); `alloc_count` does not count them.

## Session log

### 2026-12-26: Docs brought up to date
- All docs follow the code again, history and decisions of 2026-12-22 to 12-26 are added, and J decided the two open questions on canceling (kept as built). No code changed. Full log in `docs/history/stage4.md`.

Older session entries are archived by stage in `docs/history/` (indexed in `docs/HISTORY.md`).
