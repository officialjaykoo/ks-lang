# KS-Lang Roadmap

Status: draft v0, 2026-12-17. There are six stages, taken in order. Each stage targets its **benchmark gate** in `docs/BENCH.md` (gates are targets, not blockers; a missed gate is recorded in `docs/HANDOFF.md` and never stops development): same machine, same run, interleaved, with Rust alongside. See DESIGN §2 for the metric.

## Stages

### Stage 0: Foundation
- Repository, workspace, `ksc` driver, LLVM toolchain proven (smoke test). **Done 2026-12-17.**
- Design docs: DESIGN, SPEC (including the memory model), ROADMAP, SETUP. **Done, draft v0.**
- Benchmark harness with `Rust-safe` and `Rust-best` baselines (starting with problems 1–4 and 8 in `docs/BENCH.md`). It runs them in the same session and reports x-times Rust. **Done 2026-12-17.**
- Choose the global allocator by benchmark (mimalloc vs. the system allocator). **To do.**
- **Gate (`docs/BENCH.md`):** problems 1–4 and 8 build and run in `Rust-safe` and `Rust-best`, outputs match, and CSV results are written. No KS-Lang yet.

### Stage 1: Minimal language plus native LLVM
- Integers, floats and `bool`; functions; `type` structs; `enum` and `match`; arrays and slices; control flow; monomorphized generics; value semantics with `let`/`inout`/`sink` and the call-site marks; `panic=abort`; native executables.
- Memory-model *rules* apply from stage 1. Code written now must not use rules that change later; only the full checker waits for stage 2.
- The `Io` trait with `BlockingIo` (`start` runs inline, `start_concurrent` uses a thread pool), as the async benchmark baseline. Check whether misuse of `start` vs `start_concurrent` can be caught at compile time (SPEC §9).
- **Gate target (`docs/BENCH.md`):** problems 1–4 (n-body, spectral-norm, fannkuch-redux, mandelbrot) are **each ≥ 0.9× Rust-safe**.

### Stage 2: Memory and safety
- Complete move and ownership checker, traits, heap containers (`List`, `Map`, `Box`), regions, `Rc`/`Arc`, `unsafe` and raw pointers, C FFI in both directions.
- `noalias` only where exclusivity is proven; shared (`Rc`/`Arc`), slice, and FFI pointers get their own rule and tests.
- `Io` keeps only `BlockingIo` (the `io: Io` parameter leaves room for a fast backend later without changing user code).
- **Gate target (`docs/BENCH.md`):** problems 1–10 geomean **≥ 0.95× Rust-safe**; problem 8 (aliasing kernel) **≥ 1.1×**; none below **0.8×**. Every safety test (use after move, aliasing violation, region escape, overlapping `inout`) is a **compile error**.

### Stage 3: Performance features
- Scoped alias metadata (where exclusivity is proven), bounds-check elimination by proof, `@soa`, guaranteed `vector for`, `@relaxed`, SIMD types with per-function multiversioning, `par for`, async tasks as fixed-size state machines in `task_group` (SPEC §9), niche layout for `Option`/enums. Automatic pipeline fusion is deferred (not planned for any stage yet).
- Decided by benchmark: string SSO (SPEC §10), and the cache-layout defaults `@cold`, `@align(64)` and per-task padding (SPEC §6).
- **Gate target (`docs/BENCH.md`):** problems 1–12 geomean **≥ 1.0× Rust-safe**; data-parallel problems (2, 4, 11, 12) geomean **≥ 1.2×**; none below **0.9×**.

### Stage 4: A usable language
- Standard library (strings, files, IO, networking), package manager (`ksc add` fetching GitHub repos with version tags; no central registry), extended comptime, macros only where comptime falls short, formatter, debug info.
- **Gate (`docs/BENCH.md`, stages 4–5):** problems 1–12 show no regression greater than **3%** against stage 3.

### Stage 5: Platforms
- Windows x64 and Linux x64 only (macOS and ARM later if needed); no WASM, no embedded, no `@no_std`. Self-hosting review.

GUI, games, operating systems and drivers belong to the ecosystem, not the language roadmap.

## Benchmark suite

Canonical problem definitions, baselines, and gates live in `docs/BENCH.md`. `Rust-safe` and `Rust-best` versions for problems 1–4 and 8 are written in stage 0; remaining problems are added when their stage opens.

| # | Benchmark | Measures | Stage | Data-parallel group |
|---|---|---|---|---|
| 1 | n-body | float math, small structs | 1 | |
| 2 | spectral-norm | float loops | 1 | yes |
| 3 | fannkuch-redux | integer arrays, permutations | 1 | |
| 4 | mandelbrot | SIMD, bit output | 1 | yes |
| 5 | binary-trees | many small allocations | 2 | |
| 6 | k-nucleotide | hash maps, strings | 2 | |
| 7 | fasta + reverse-complement | byte streams, I/O | 2 | |
| 8 | aliasing kernel | in-place updates, global noalias | 2 | |
| 9 | graph BFS / shortest path | pointer-heavy graph | 2 | |
| 10 | JSON parse + validate | UTF-8 validation, branches | 2 | |
| 11 | matrix multiply (dense f64) | cache, data parallel | 3 | yes |
| 12 | parallel sort / histogram | multicore | 3 | yes |

## Measurement rules

- **Rust:** stable; `opt-level=3`, `target-cpu=native`, `codegen-units=1`, `lto="fat"`, `panic="abort"`. Two versions of each benchmark: the fastest safe Rust (`Rust-safe`, no `unsafe` and no intrinsics), and the fastest known Rust (`Rust-best`, reference column only). Gates compare safe KS-Lang against `Rust-safe`; both ratios are reported.
- **KS-Lang:** `ksc` release build for the native CPU (no `unsafe` in benchmark code).
- Same input for all versions. Outputs are compared byte for byte, and a mismatch fails the run.
- Median of at least 10 runs per binary (`hyperfine --warmup 3`, per `docs/BENCH.md`). Runs are **interleaved** (A B A B ...) in one harness session, so drift such as thermal or background load hits every language equally.
- The report records the toolchain versions (`rustc -vV`, `ksc version`, LLVM), the CPU, the OS and the power state.
- **Hybrid CPUs** (the dev laptop is an i3-1315U with 2 P-cores and 4 E-cores): pin single-threaded benchmarks to one P-core (affinity), run on AC power with the high-performance power plan, and report the core type. Multi-threaded benchmarks use all cores and say so.
- **Never silent:** the report lists every benchmark with its ratio. Any ratio < 1.0 is named. A regression greater than 3% against the previous recorded run is flagged (*proposal*).

## Harness design (*proposal*, built in stage 0)

```
bench/
  <name>/
    rust_safe/   Cargo project
    rust_best/   Cargo project
    ks/          main.ks        (added when the stage opens)
    input.*      or a generator, plus expected output hash
  runner/        Rust binary: builds all versions, runs interleaved, writes report
  results/       JSON + Markdown reports, one per run (committed when gating)
```

- The runner is a Rust workspace member (no Python dependency). hyperfine remains available for ad-hoc checks.
- Report columns: Rust-safe, Rust-best (reference), and KS times; KS speedup vs Rust-safe (`rust_safe_time / ks_time`); geomean per group; target status.
