# KS-Lang Roadmap

Status: draft v0, 2026-12-17. There are six stages, taken in order. A stage ends only when its **benchmark gate** passes in the harness: same machine, same run, interleaved, with Rust and C alongside. See DESIGN §2 for the metric.

## Stages

### Stage 0: Foundation
- Repository, workspace, `ksc` driver, LLVM toolchain proven (smoke test). **Done 2026-12-17.**
- Design docs: DESIGN, SPEC (including the memory model), ROADMAP, SETUP. **Done, draft v0.**
- Benchmark harness with Rust (safe and fastest-known) and C baselines for the whole suite below. It runs them in the same session and reports x-times Rust. **To do.**
- Choose the global allocator by benchmark (mimalloc vs. the system allocator). **To do.**
- **Gate:** every benchmark in the suite builds and runs in Rust and C, outputs match by hash, and the harness prints a report.

### Stage 1: Minimal language plus native LLVM
- Integers, floats and `bool`; functions; `type` structs; `enum` and `match`; arrays and slices; control flow; monomorphized generics; value semantics with `let`/`inout`/`sink` and the call-site marks; `panic=abort`; native executables.
- Memory-model *rules* apply from stage 1. Code written now must not use rules that change later; only the full checker waits for stage 2.
- The `Io` trait with `BlockingIo` (`start` runs inline, `start_concurrent` uses a thread pool), as the async benchmark baseline. Check whether misuse of `start` vs `start_concurrent` can be caught at compile time (SPEC §9).
- **Gate:** n-body, spectral-norm, mandelbrot, fannkuch-redux, matmul and sieve are **each ≥ 0.95× Rust**.

### Stage 2: Memory and safety
- Complete move and ownership checker, traits, heap containers (`List`, `Map`, `Box`), regions, `Rc`/`Arc`, `unsafe` and raw pointers, C FFI in both directions.
- Io backends `IocpIo` (Windows, first, since the dev PC runs Windows) and `UringIo` (Linux).
- **Gate:** binary-trees, k-nucleotide and hashmap insert/lookup are each **≥ 1.0× Rust**. Every safety test (use after move, aliasing violation, region escape, overlapping `inout`) is a **compile error**.

### Stage 3: Performance features
- Global `noalias` plus scoped alias metadata, bounds-check elimination by proof, `@soa`, guaranteed `vector for`, `@relaxed`, guaranteed pipeline fusion, SIMD types with per-function multiversioning, `par for`, async tasks as fixed-size state machines in `task_group` (SPEC §9).
- Io backends `EpollIo` and `KqueueIo`. Windows IoRing and RIO are added only if a benchmark shows they beat IOCP.
- Decided by benchmark: string SSO (SPEC §10), and the cache-layout defaults `@cold`, `@align(64)` and per-task padding (SPEC §6).
- **Gate:** suite geomean **≥ 1.00× Rust**, data-parallel kernels geomean **≥ 1.20×**, no benchmark below **0.90×**.

### Stage 4: A usable language
- Standard library (strings, files, IO, networking), package manager, extended comptime, macros only where comptime falls short, formatter, debug info.
- **Gate:** three real programs (JSON parser, HTTP server, image processing) are each **≥ 1.0× Rust**.

### Stage 5: Platforms
- WASM with the `WasiIo` backend (WASI 0.3), freestanding (`no_std`) mode for embedded and OS-kernel work (the user implements `Io`), cross-compilation, self-hosting review.

GUI, games, operating systems and drivers belong to the ecosystem, not the language roadmap.

## Benchmark suite

Rust and C versions are written in stage 0. The KS-Lang version of each benchmark is added when its stage opens.

| Benchmark | Measures | Stage | Data-parallel group (*proposal*) |
|---|---|---|---|
| n-body | FP loops, struct access | 1 | |
| spectral-norm | matrix-vector product, inlining | 1 | yes |
| mandelbrot | vectorization, bit operations | 1 | yes |
| fannkuch-redux | integer array permutations | 1 | |
| matmul (f32, 1024²) | cache blocking, SIMD | 1 | yes |
| sieve | memory bandwidth, bounds checks | 1 | |
| binary-trees | allocation, regions | 2 | |
| k-nucleotide | hash map, strings | 2 | |
| hashmap insert/lookup | hashing | 2 | |
| SoA particle update | layout switching | 3 | yes |
| histogram, prefix sum | reduction vectorization | 3 | yes |
| parallel reduce, parallel sort | multicore | 3 | yes |
| BFS graph traversal | irregular memory access | 3 | |
| JSON parsing | SIMD string processing | 4 | |
| regex-redux, string split | standard library | 4 | |

The "data-parallel group" column is the *proposal* for which benchmarks count toward the ≥ 1.20× target. J confirms it.

## Measurement rules

- **Rust:** stable; `opt-level=3`, `target-cpu=native`, `codegen-units=1`, `lto="fat"`, `panic="abort"`. Two versions of each benchmark: idiomatic safe Rust, and the fastest known Rust. Both ratios are reported.
- **C:** clang `-O3 -march=native`, from the same LLVM major version as rustc where possible.
- **KS-Lang:** `ksc` release build for the native CPU.
- Same input for all versions. Outputs are compared by hash, and a mismatch fails the run.
- Median of at least 5 runs per binary. Runs are **interleaved** (A B C A B C ...) in one harness session, so drift such as thermal or background load hits every language equally.
- The report records the toolchain versions (`rustc -vV`, `clang --version`, `ksc version`, LLVM), the CPU, the OS and the power state.
- **Hybrid CPUs** (the dev laptop is an i3-1315U with 2 P-cores and 4 E-cores): pin single-threaded benchmarks to one P-core (affinity), run on AC power with the high-performance power plan, and report the core type. Multi-threaded benchmarks use all cores and say so.
- **Never silent:** the report lists every benchmark with its ratio. Any ratio < 1.0 is named. A regression greater than 3% against the previous recorded run is flagged (*proposal*).

## Harness design (*proposal*, built in stage 0)

```
bench/
  <name>/
    rust_safe/   Cargo project
    rust_fast/   Cargo project
    c/           main.c
    ks/          main.ks        (added when the stage opens)
    input.*      or a generator, plus expected output hash
  runner/        Rust binary: builds all versions, runs interleaved, writes report
  results/       JSON + Markdown reports, one per run (committed when gating)
```

- The runner is a Rust workspace member (no Python dependency). hyperfine remains available for ad-hoc checks.
- Report columns: C, Rust safe, Rust fast and KS times; KS speedup vs each Rust; geomean per group; pass or fail per gate.
