# KS-Lang Roadmap

Status: synced 2026-12-26. There are seven stages (0–6). Stages 0–4.5 are done; the language freeze is under way, and [After the freeze](#after-the-freeze) lists what comes next. Each stage targets its **benchmark gate** in `docs/BENCH.md` (gates are targets, not blockers; a missed gate is recorded in `docs/HANDOFF.md` and never stops development): same machine, same run, interleaved, with Rust alongside. See DESIGN §2 for the metric.

## Stages

### Stage 0: Foundation — DONE (2026-12-17)
- Repository, workspace, `ksc` driver, LLVM toolchain proven (smoke test). **Done 2026-12-17.**
- Design docs: DESIGN, SPEC (including the memory model), ROADMAP, SETUP. **Done 2026-12-17.**
- Benchmark harness (`bench/run.ps1`) with `Rust-safe` and `Rust-best` baselines (problems 1–3, 7, 12 in `docs/BENCH.md`). Runs interleaved via `hyperfine` and writes CSV results. **Done 2026-12-17.**
- Choose the global allocator by benchmark (mimalloc vs. the system allocator). **Deferred** (system allocator in use via swappable `__ks_alloc` hooks).
- **Gate (`docs/BENCH.md`):** problems 1–3, 7, 12 build and run in `Rust-safe` and `Rust-best`, outputs match, and CSV results are written. No KS-Lang yet.

### Stage 1: Minimal language plus native LLVM — CLOSED at `e2cd1ea` (2026-12-17)
- Integers, floats and `bool`; functions; `type` structs; `enum` and `match`; arrays and slices; control flow; monomorphized generics; value semantics with `let`/`inout`/`move` and the call-site marks; `panic=abort`; native executables.
- Memory-model *rules* apply from stage 1. Code written now must not use rules that change later; only the full checker waits for stage 2.
- The `Io` trait with `BlockingIo` as the synchronous benchmark baseline.
- **Gate target (`docs/BENCH.md`):** problems 1–3 (n-body, spectral-norm, fannkuch-redux) are **each ≥ 0.9× Rust-safe**.

### Stage 2: Memory and safety — CLOSED at `e9d188b` (2026-12-18)
- Complete move and ownership checker, traits, heap containers (`List`, `Map`, `Box`), regions, `Rc`/`Arc`, `unsafe` and raw pointers, C FFI in both directions.
- `noalias` only where exclusivity is proven; shared (`Rc`/`Arc`), slice, and FFI pointers get their own rule and tests.
- `Io` keeps only `BlockingIo` (the `io: Io` parameter leaves room for a fast backend later without changing user code).
- **Gate target (`docs/BENCH.md`):** problems 1–14 geomean **≥ 1.0× Rust-safe**; problem 12 (aliasing kernel) **≥ 1.1×**; none below **0.9×**. Every safety test (use after move, aliasing violation, region escape, overlapping `inout`) is a **compile error**.

### Stage 3: Edge proof — CLOSED at `183c44b` (2026-12-20)
Verdict recorded in `bench/results/results.csv` (`75ca61e`), 1t Balanced power: all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**); 6t geomean **1.16×**. (Laptop power switched to Best performance on 2026-12-20; compare only same-run ratios across that change.)
- **3.1 Aliasing — DONE:** proven-exclusive scoped `!alias.scope`/`!noalias` on owned `List` parameters and struct-field `List` buffers (`struct-buffers`).
- **3.2 Hidden-copy audit — DONE:** 26-pattern IR audit, 8 fixes, `hidden_copy_audit.rs`.
- **3.3 Relaxed float + `vector for` — DONE:** `@fast_math` (`reassoc contract`) and guaranteed `vector for` (`spectral-norm`, `mandelbrot`, `float-reduce`).
- **3.4 `@soa` — DONE:** struct-of-arrays layout transform (`particles`).
- **3.5 Region multi-thread — DONE:** per-worker lexical regions, `E0033`/`E0035`, direct-address `RegionId[T]`, mask-aligned `bump_alloc` + cold `bump_alloc_slow` (`binary-trees`).
- **3.6 Floor fixes + bounds checks — DONE:** `ipnsort` port (`par-sort`), sub-slicing + `extend_from_slice` (`graph-bfs`), guaranteed bounds-check elimination (`bounds_check_elim.rs`), small-struct (`<= 16 B`) register returns.
- Automatic pipeline fusion remains deferred (not planned for any stage yet).
- **Gate target (`docs/BENCH.md`):** verdict at **1 thread** (6t reference only) across problems 1–17: general problems 1t geomean **≥ 0.95× Rust-safe**, edge problems each **≥ 1.1×** and geomean **≥ 1.2×**, none below **0.90×**.

### Stage 4: Three real programs + async
Only the standard library needed to build three real programs, followed by the first evented async backend. The order of 4.3 to 4.5 is the one of 2026-12-22 (`docs/DECISIONS.md`):
- **4.0 Explainability, tooling, SIMD & dispatch — DONE (`bb1394d`):**
  1. `@cold` + `cold_path()` (`1b05329`, `2212d5c`).
  2. `ksc build --time-report` (`47d95b9`).
  3. Debug info `-g` / `-g1` (`60c66e1`): DWARF (Linux) / CodeView-PDB (Windows) line tables and local variables via LLVM `DIBuilder`.
  4. `--why-slow` and `--why-slow-json` (`cdfa393`, `cb816f0`): LLVM optimization remarks mapped to KS source lines, remaining bounds checks, and hidden copies.
  5. `--error-format=json` with structured fixes (`1abdb1a`), Coming-from-Rust errors (`E0039`) + `ksc fix`, `ksc check`, and VS Code extension `editors/vscode` (`611eef4`, `992b653`; `String.len()` hint + fix).
  6. Partial field moves out of owned structs (`29e8288`; non-`Copy` `let`/`inout` params treated as borrowed; prelude diagnostics show std file and line).
  7. `@reference(plain_fn[, tol = x])` + `@reference_case(...)` light equivalence testing in `ksc test` (`c6a85bf`, `a0b83c5`).
  8. **8a:** `Simd[T, N]` and `Mask[T, N]` (`ac75aec`; `table_lookup_16` per 16-byte half, shifts masked to bit width, wrapping int ops, `Mask` stored as `<N x i8>`, disallowed in `extern`/`@export`). **8b:** `nbody-simd` edge benchmark (`4114878`).
  9. **9a:** `@multiversion(avx2, avx512)` with CPUID+XGETBV runtime dispatch and `ksc --target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4>`, default `native` (`bb1394d`).
  *(Every step 6–9a left the IR of all 17 benchmarks byte-identical vs `611eef4`.)*
- **Pre-4.1 engineering (J decision 2026-12-20) — DONE (2026-12-21):**
  1. Per-feature code review and bug fixes with regression tests — **DONE (`d2edd1e`, `pre-mir-baseline`).**
  2. MIR (`ks_mir`, CFG IR between HIR and LLVM) as the sole codegen path, verified with full `ksc` suite + 17-bench IR A/B — **DONE (`44487dc`).**
  3. Per-crate refactor of `ks_codegen`, `ks_mir`, `ks_sema`, and `ksc` — **DONE (`e1f2b6d`, `c92a3f8`).**
- **4.1 JSON parser — DONE (`6692aaa`, 2026-12-21):** RFC 8259 flat-arena Tape parser (`examples/json/{json,main}.ks`), 32B ASCII + 16B Keiser-Lemire SIMD UTF-8 validation (`std/bytes_string.ks`), and MIR **direct state-machine jumps** (`ks_mir/src/passes/state_machine.rs`) threading constant-state `loop { match state { ... } }` transitions directly to target arms without new syntax.
- **4.2 Image processing — DONE (`201d394`, 2026-12-21):** pure-KS PPM (`P6`) image filter CLI (`examples/imgproc/{imgproc,main}.ks`) exercising `@soa`, `@fast_math`, and 2D `vector for` (`grayscale`, `contrast`, `sepia`, 5-tap Gaussian `blur`, 3×3 `sobel`), plus `f32`/`f64` float literal suffixes and `BlockingIo.read_file_bytes`/`write_file_bytes`.
- **Before 4.3 (`Condvar` and MPMC channels) — DONE (`5215188`, 2026-12-22):** sequence-counter futex `Condvar` (`new`, `wait`, `notify_one`, `notify_all`) and bounded/unbounded MPMC channels (`channel[T](cap)`, `Sender[T]`, `Receiver[T]`, `SendError`, `RecvError`, `TryRecvError`) in `std/sync.ks`.
- **4.3 Memory rules and usability — DONE (2026-12-22, `253647d` to `c013a0c`):** one model of accesses and loans for all checks, exclusive views, `UnsafeCell` and `Sendable`/`Sync` as traits, functions that return a place, private std, strict evaluation order, generic bodies checked against their bounds, no silent copies, nested patterns, `Deque`, f-strings that print without allocating. This was the memory-model checkpoint that had been planned for the end of Stage 4 (`docs/design/stage4.3.md`).
- **4.4 HTTP server — DONE (2026-12-23, `6e7b8a3`, `03d656e`, `8dc1c4d`, `56b0c5a`):** TCP in `Io` (Windows), an HTTP/1.1 parser and server in `examples/http` on `BlockingIo` and threads. First result against the same server on Rust `std`: 0.998× to 1.017× requests per second (`bench/results/http.csv`, `8dc1c4d`).
- **Between 4.4 and 4.5 — DONE (2026-12-23 to 12-25):** MIR carries all that codegen needs; a built-in prover with `requires` and `checked`, and an error for what is not proven (E0046, E0048); audits; mistakes that compiled silently are errors; `ksc doc`; faster benchmarks (`docs/history/stage4.md`).
- **4.5 Async — DONE (2026-12-25, `d935990`, `b6d3409`, `71fc5ce`, `1e9419e`):** `IocpIo`, frames of fixed size, one scheduler in KS for `par for`, `task_group` and tasks, `Task[T]`, waits with an `Io`; the HTTP example serves each connection in a task. The prerequisites are settled: a function that waits cannot call itself (E0058) or wait through a function pointer (E0059), and a `Mutex` blocks the thread but cannot be held over a wait (E0043).
- **After 4.5 — DONE (2026-12-25):** split and cached builds, parallel `ksc check`, `--pgo`, modules of std, the lexer and parser of ksc in KS (`bench/parser`).
- **Language freeze — parts 1, 1b, `Copy` and 2 DONE (2026-12-26);** the full test suite ends it. Before the freeze only what would break programs later is done.
- **Reviewed and not adopted (2026-12-19):** from Rattle, Gleam, Pony, Julia, Koka, Roc and Vale: an own backend, linear types by default, actor-only concurrency, syntax changes. Proof systems were on this list too; since 2026-12-23 the compiler has a small prover of its own. No Z3 (2026-12-25).
- **Gate (`docs/BENCH.md`, stages 4–5):** problems 1–17 show no regression greater than **3%** against stage 3. **Not measured yet:** there was no full run of all problems since the Stage 3 verdict.

### After the freeze

In this order:

1. Layout of enums and fewer copies; then race the KS parser against the Rust one again.
2. The reuse fuzzer.
3. String utilities.
4. `ksc doc --json`.
5. An extension of the built-in prover.
6. The parts of std that the compiler needs.
7. A flat, fast parser, and self-hosting (Stage 6).

JSON becomes a package, not a part of std. `ensures`, `select`, `timeout` and `Task[()]` can come later without breaking programs. Packages (`ksc add`, GitHub repos with version tags, no central registry), a formatter and a language server have no date. AVX-512 work is postponed.

### Stage 5: Platforms
- Windows x64 and Linux x64 first (macOS and ARM later if needed); no WASM, no embedded, no `@no_std`.
- **Deferred for ARM (9b):** NEON `@multiversion` dispatch and ARM NEON SIMD sort (`vqsort` reference), with the macOS/ARM targets.
- **Done for x86 SIMD sort:** the vectorized quicksort for AVX2 is the default for numbers (`645281d`, `e0bf9ba`). An AVX-512 one is postponed.
- The network, `IocpIo` and the evented waits exist only on Windows; Linux has no evented backend yet.

### Stage 6: Self-hosting
- Starts with the parser only: a KS-written parser validated against the Rust parser. A first port exists and gives the same tokens, trees and errors (`bench/parser`, `a18443e`); the Rust compiler stays as the bootstrap and reference. Whether to self-host the full compiler is decided after that.

GUI, games, operating systems and drivers belong to the ecosystem, not the language roadmap.

## Benchmark suite

Canonical problem definitions, baselines, and gates live in `docs/BENCH.md`. Current problem numbering (1–18):

| # | Benchmark | Measures | Stage | Group |
|---|---|---|---|---|
| 1 | n-body | float math, small structs | 1 / 3.3 | general / scalar (`Rust-safe`) |
| 1b | nbody-simd | safe `Simd[f64, 4]` n-body (exact `sqrt`, `@fast_math`) | 4.0 (8b) | edge (`Simd[T, N]`; outside Stage 3 verdict) |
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
| 18 | `channel` | bounded MPMC channel | 4.3 | outside the Stage 3 verdict |

## Measurement rules

- **Rust:** stable; `opt-level=3`, `target-cpu=native`, `codegen-units=1`, `lto="fat"`, `panic="abort"`. Two versions of each benchmark: the fastest safe Rust (`Rust-safe`, no `unsafe` and no intrinsics), and the fastest known Rust (`Rust-best`, reference column only). Gates compare safe KS-Lang against `Rust-safe`; both ratios are reported.
- **KS-Lang:** `ksc` release build for the native CPU (no `unsafe` in benchmark code).
- Same input for all versions. Outputs are compared byte for byte, and a mismatch fails the run.
- Median of at least 10 runs per binary (`hyperfine --warmup 3`, per `docs/BENCH.md`). Runs are **interleaved** (A B A B ...) in one harness session, so drift such as thermal or background load hits every language equally.
- The report records the toolchain versions (`rustc -vV`, `ksc version`, LLVM), the CPU, the OS and the power state.
- **Hybrid CPUs** (the dev laptop is an i3-1315U with 2 P-cores and 4 E-cores): pin single-threaded benchmarks to one P-core (affinity), run on AC power with the high-performance power plan, and report the core type. Multi-threaded benchmarks use all cores and say so.
- **Never silent:** the report lists every benchmark with its ratio. Any ratio < 1.0 is named. A regression greater than 3% against the stage 3 result is flagged.

## Harness design (built in stage 0)

```
bench/
  <name>/
    rust_safe/   Cargo project
    rust_best/   Cargo project
    ks/          main.ks (or problem-specific .ks via KsFile)
    expected.*   expected output / hash check
  run.ps1        PowerShell harness: builds all versions, runs interleaved via hyperfine, verifies output, appends CSV
  results/       results.csv (one row per benchmark run)
```

- `bench/run.ps1` drives builds, byte-for-byte output verification, interleaved `hyperfine` timing (`--warmup 3`, ≥ 10 runs), P-core / 4tE affinity pinning, compile-time and stripped binary-size reporting, and CSV logging.
- Report columns: Rust-safe, Rust-best (reference), and KS median times; KS speedup vs Rust-safe (`rust_safe_time / ks_time`); compile times and stripped binary sizes; geomean per group.
