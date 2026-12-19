# KS-Lang Roadmap

Status: draft v0, 2026-12-17 (updated 2026-12-18). There are seven stages (0–6), taken in order. Each stage targets its **benchmark gate** in `docs/BENCH.md` (gates are targets, not blockers; a missed gate is recorded in `docs/HANDOFF.md` and never stops development): same machine, same run, interleaved, with Rust alongside. See DESIGN §2 for the metric.

## Stages

### Stage 0: Foundation
- Repository, workspace, `ksc` driver, LLVM toolchain proven (smoke test). **Done 2026-12-17.**
- Design docs: DESIGN, SPEC (including the memory model), ROADMAP, SETUP. **Done, draft v0.**
- Benchmark harness with `Rust-safe` and `Rust-best` baselines (starting with problems 1–4 and 8 in `docs/BENCH.md`). It runs them in the same session and reports x-times Rust. **Done 2026-12-17.**
- Choose the global allocator by benchmark (mimalloc vs. the system allocator). **To do.**
- **Gate (`docs/BENCH.md`):** problems 1–4 and 8 build and run in `Rust-safe` and `Rust-best`, outputs match, and CSV results are written. No KS-Lang yet.

### Stage 1: Minimal language plus native LLVM
- Integers, floats and `bool`; functions; `type` structs; `enum` and `match`; arrays and slices; control flow; monomorphized generics; value semantics with `let`/`inout`/`move` and the call-site marks; `panic=abort`; native executables.
- Memory-model *rules* apply from stage 1. Code written now must not use rules that change later; only the full checker waits for stage 2.
- The `Io` trait with `BlockingIo` (`start` runs inline, `start_concurrent` uses a thread pool), as the async benchmark baseline. Check whether misuse of `start` vs `start_concurrent` can be caught at compile time (SPEC §9).
- **Gate target (`docs/BENCH.md`):** problems 1–4 (n-body, spectral-norm, fannkuch-redux, mandelbrot) are **each ≥ 0.9× Rust-safe**.

### Stage 2: Memory and safety
- Complete move and ownership checker, traits, heap containers (`List`, `Map`, `Box`), regions, `Rc`/`Arc`, `unsafe` and raw pointers, C FFI in both directions.
- `noalias` only where exclusivity is proven; shared (`Rc`/`Arc`), slice, and FFI pointers get their own rule and tests.
- `Io` keeps only `BlockingIo` (the `io: Io` parameter leaves room for a fast backend later without changing user code).
- **Gate target (`docs/BENCH.md`):** problems 1–14 geomean **≥ 1.0× Rust-safe**; problem 12 (aliasing kernel) **≥ 1.1×**; none below **0.9×**. Every safety test (use after move, aliasing violation, region escape, overlapping `inout`) is a **compile error**.

### Stage 3: Edge proof
Prove KS-Lang's runtime speed edges over idiomatic safe Rust before widening stdlib scope:
- **3.1 Aliasing:** pointer provenance, proven-exclusive scoped `!alias.scope`/`!noalias` on owned `List` parameters and struct-field `List` buffers (problem 15 `struct-buffers`).
- **3.2 Hidden-copy audit:** systematically audit and eliminate avoidable aggregate copies in hot loops, with IR regression tests.
- **3.3 Relaxed float + `vector for`:** `@fast_math` (`reassoc contract`) and guaranteed `vector for` with problems 1 (`n-body`), 2 (`spectral-norm`), 7 (`mandelbrot`), and new problem 17 (`float-reduce`).
- **3.4 `@soa`:** struct-of-arrays layout transform with new problem 16 (`particles`).
- **3.5 Region multi-thread — DONE (2026-12-19):** per-worker lexical regions (`par for` / `task_group` / `thread_scope`), read-only outer region views, `E0033`/`E0035` static safety, direct-address `RegionId[T]` (`Region.alloc_id`/`get`/`set`), mask-aligned `bump_alloc` with cold non-inlined `bump_alloc_slow`, and recursive-type cycle guards. Fair per-node Problem 10 (`binary-trees`) measures **`1.1338×`** 1t (KS `2.023 s` vs `Rust-safe` `2.294 s`, pinned, σ `4.1%`, byte-exact) / **`1.1586×`** 6t (noisy, σ `6.3%`/`7.9%`). Open item for later: small-struct (`<= 16 B`) returns still use hidden `sret` pointers instead of registers. `Region.reset()` and a `mimalloc`-style global allocator remain deferred until a Stage 4 workload shows large-chunk contention.
- **3.6 Floor fixes + bounds checks:** bring problems 9 (`par-sort`) and 11 (`graph-bfs`, currently `0.89×`) above `0.90×` Rust-safe, plus guaranteed bounds-check elimination where a loop range proves the index in range.
  - **3.6 remaining work (2026-12-19):** stable sort as a line-by-line port of Rust `core::slice::sort::stable` (driftsort) with partly sorted bench inputs; `sort_by_key` small-`Copy` direct path; loop versioning in `ks_codegen` (one overflow-safe range guard before an innermost counted loop, then an unchecked copy of the loop; motivated by problem 8 `matmul`); extern declaration type mismatch becomes a compile error (today it can emit invalid IR); problem 1 (`n-body`, `0.84×`) KS vs Rust assembly comparison before any further change.
- **Before the Stage 3 verdict run:** small-struct (`<= 16 B`) returns in registers instead of hidden `sret`; explicit fixed bench inputs for every problem (for example `fannkuch-redux` n = 11); then the full 1–17 rerun in batches on a cool, plugged-in machine (6t numbers from 2026-12-19 are not reliable).
- Automatic pipeline fusion remains deferred (not planned for any stage yet).
- **Gate target (`docs/BENCH.md`):** verdict at **1 thread** (6t is reference only) across problems 1–17: general problems 1t geomean **≥ 0.95× Rust-safe**, edge problems each **≥ 1.1×** and geomean **≥ 1.2×**, none below **0.90×**. If no edge problem reaches 1.1×, the design is reviewed before stage 4.

### Stage 4: Three real programs + async
Only the standard library needed to build three real programs, in order, followed by the first evented async backend:
- **4.0 Explainability + partial moves + `ksc fix` (after the Stage 3 verdict, before 4.1):** a performance explanation report (for example `ksc build --why-slow`: where vectorization failed, where hidden copies remain, which bounds checks were kept and why), machine-readable JSON diagnostics with fix suggestions, Coming from Rust errors with exact rewrites + `ksc fix` (auto-rewrite of Rust-habit forms such as `let mut`, `;`, `::`, `<T>`, `&mut`), and the fix for partial field moves out of owned structs (which currently deep-copy via `Copyable.copy`).
  - **`--why-slow` additions:** also list functions where an optimization gave up and why (LLVM optimization remarks mapped back to KS source lines), and calls marked or expected to inline that remain inside hot loops. JSON output in the same format as the other diagnostics, top reasons first.
  - **Light equivalence test:** opt-in `@reference(plain_fn)` on a fast function makes `ksc test` compare it with its plain reference. Inputs are fixed, documented and the same every run (no random inputs): ints `0`, `1`, `-1`, min, max; floats `0.0`, `-0.0`, `1.0`, NaN, `+inf`, `-inf`, smallest subnormal; arrays empty, length 1, 2, 3, the target vector width, width + 1, and one odd length built from those values; plus inputs the test author writes. Numeric scalars and arrays/slices of them only. `@fast_math` functions state an error tolerance in the attribute.
  - **`@cold` + `cold_path()`** (as in Zig and Rust): replaces the codegen's list of cold function names with the attribute on those std functions; behavior unchanged.
  - **Debug info:** DWARF (Linux) and CodeView/PDB (Windows) line tables and local variables via LLVM `DIBuilder`, so KS programs can be stepped in gdb/lldb/Visual Studio; needed before the Stage 4 real programs. Release builds keep line tables only; no change to generated code.
  - **Compile-time report:** `ksc build --time-report` prints time per phase (parse, sema, codegen, LLVM pass groups, link) and the slowest functions, to explain the compile-time growth from about 0.33 s to about 1.5 s.
- **4.1 JSON parser:** real-world UTF-8 / parsing workload, including SIMD UTF-8 validation (Stage 2 leftover).
  - **Direct state-machine jumps:** a `loop { match state { ... } }` whose arms set the next state to a constant compiles to a direct jump to that arm instead of back through the dispatch (like Zig's labeled switch continue and Rust nightly `loop_match`). No new syntax; the compiler recognizes the pattern. Measured on the 4.1 JSON parser against Rust stable.
- **4.2 Image processing:** CLI filters on image files (not a viewer) — comes second as the most direct real-program test of the Stage 3 edges (`vector for`, `@soa`, `@fast_math`).
- **Before 4.3:** `Condvar` and channels (deferred from Stage 2 M6).
- **4.3 HTTP server (`BlockingIo` + threads):** judged against an idiomatic Rust `std` synchronous server. Every I/O call goes through an `io: Io` parameter so 4.4 can swap the backend without rewriting the server.
- **4.4 Async (first evented `Io` backend):** `IocpIo` (Windows IOCP first; later backends unscheduled), measured on the same 4.3 HTTP server (`BlockingIo` vs `IocpIo`, plus a `tokio` Rust async reference). Last because it is a compiler feature and the riskiest item.
  - **4.4 prerequisites:** prove fixed-size stackless task frames work through function pointers and generics, and that async recursion is a compile error; resolve the contradiction that SPEC §9.1 says waiting on `Mutex` suspends the task while the current `Mutex` blocks the OS thread.
- Full Rust-level stdlib scope, package manager (`ksc add` fetching GitHub repos with version tags; no central registry), formatter, and tooling are decided after the Stage-3 verdict.
- **Deferred, decide on evidence:**
  - `Simd[T, N]` value type (as in Zig, Mojo, Odin; sketched in DESIGN.md): decide after the problem 1 (`n-body`) KS vs Rust assembly comparison shows whether explicit SIMD closes the 0.84x gap.
  - Light `requires` contracts (integer comparisons and `len()` only, to drop bounds checks): add only when `--why-slow` shows remaining bounds checks cost real time in a bench.
- **Reviewed and not adopted (2026-12-19):** from Rattle, Gleam, Pony, Julia, Koka, Roc and Vale: proof systems, an own backend, linear types by default, actor-only concurrency, syntax changes.
- **Gate (`docs/BENCH.md`, stages 4–5):** problems 1–17 show no regression greater than **3%** against stage 3.

### Stage 5: Platforms
- Windows x64 and Linux x64 first (macOS and ARM later if needed); no WASM, no embedded, no `@no_std`.
- **Deferred for ARM:** ARM NEON SIMD sort is required later, with the macOS/ARM work (`vqsort` is a reference for ARM).
- **Deferred for x86 SIMD sort:** Enable the AVX2/AVX-512 SIMD sort by default only after it beats `ipnsort` by >=5% on a measured CPU (tie on i3-1315U AVX2, 2026-12-19).

- **Memory-model checkpoint (end of Stage 4):** workarounds for memory rules found while building the 4.1-4.4 programs are logged during Stage 4; at the end of Stage 4 the memory rules are reviewed against that log and frozen before Stage 6 starts.

### Stage 6: Self-hosting
- Starts with the parser only: a KS-written parser validated against the Rust parser; the Rust compiler stays as the bootstrap and reference. Whether to self-host the full compiler is decided after that.

GUI, games, operating systems and drivers belong to the ecosystem, not the language roadmap.

## Benchmark suite

Canonical problem definitions, baselines, and gates live in `docs/BENCH.md`. Current problem numbering (1–17):

| # | Benchmark | Measures | Stage | Group |
|---|---|---|---|---|
| 1 | n-body | float math, small structs | 1 / 3.3 | general / edge (`@fast_math` + `vector for`) |
| 2 | spectral-norm | float loops | 1 / 2 / 3.3 | general / edge (`@fast_math` + `vector for`) |
| 3 | fannkuch-redux | integer arrays, permutations | 1 / 2 | general |
| 4 | k-nucleotide | hash maps, strings | 2 | general |
| 5 | fasta + reverse-complement | byte streams, I/O | 2 | general |
| 6 | JSON parse + validate | UTF-8 validation, branches | 2 | general |
| 7 | mandelbrot | SIMD, bit output | 2 / 3.3 | general / edge (`@fast_math` + `vector for`) |
| 8 | matrix multiply (dense f64) | cache, data parallel | 2 | general (no special target) |
| 9 | parallel sort / histogram | multicore | 2 / 3.6 | general |
| 10 | binary-trees | many small allocations (`region`) | 2 / 3.5 | general |
| 11 | graph BFS / shortest path | pointer-heavy graph (`List[AtomicI64]`) | 2 / 3.6 | general |
| 12 | aliasing kernel | in-place updates through references | 2 / 3.1 | general |
| 13 | thread contention | shared `Atomic` + `Mutex<Map>` | 2 | general |
| 14 | `Arc` clone/drop contention | atomic refcount traffic | 2 | general |
| 15 | `struct-buffers` | 9 owned `List[f64]` fields in `&mut self` | 3.1 | edge (aliasing) |
| 16 | `particles` | `@soa` layout transform | 3.4 | edge (`@soa`) |
| 17 | `float-reduce` | `@fast_math` + `vector for` FP reduction | 3.3 | edge (`@fast_math` + `vector for`) |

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
