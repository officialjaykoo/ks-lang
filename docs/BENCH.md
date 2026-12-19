# KS-Lang Benchmark Suite

Status: v1, 2026-12-18 (renumbered by measurement order, added problems 13–14, schedule, iterator parity, compile-time & binary-size rules). This suite is KS-Lang's use case: the language exists to win here. Every stage gate in `docs/ROADMAP.md` is measured with this file.

## 1. How we measure

- **Same machine, same run.** KS-Lang and Rust builds of a problem run interleaved in one hyperfine invocation (`--warmup 3`, at least 10 runs). Never compare numbers from different runs or machines.
- **Result = x-times Rust** for each problem: `rust_safe_time / ks_time` (above 1.0 means KS-Lang is faster). The suite score is the geometric mean.
- **Two Rust baselines per problem:**
  - **Rust-safe:** the fastest Rust program with no `unsafe` and no intrinsics (use a published program when it is already safe; otherwise write one with the same algorithm).
  - **Rust-best:** the fastest published Rust program (Benchmarks Game where it exists), as is, including its `unsafe` and intrinsics — reported as a reference column only.
  - Gates compare safe KS-Lang (no `unsafe` in benchmark code) against `Rust-safe`. `Rust-best` stays as a reference column only.
- **Build flags:**
  - Rust: `opt-level=3`, `lto="fat"`, `codegen-units=1`, `panic="abort"`, `-C target-cpu=native`.
  - KS-Lang: release mode with the same CPU target.
- **Same algorithm & idiomatic parity.** The KS-Lang version may use language features (regions, `par for`, `@soa`) but not a different algorithm. Thread count is the same for all builds. If the `Rust-safe` version uses iterator chains, the KS-Lang version uses iterators too (same algorithm, idiomatic code).
- **Output check.** Each run's output must match the reference output byte for byte, or the result doesn't count.
- **Compile time and binary size.** Every run also records **release compile time** and **stripped release binary size** for both languages. A stripped KS-Lang binary size over **2× `Rust-safe`** is a warning: note the likely cause in `docs/HANDOFF.md`; it never blocks.
- **Record.** Each run writes a CSV row: date, commit, problem, input size, ks/rust-best/rust-safe times (median), x-times Rust, plus compile times and stripped binary sizes. Kept in `bench/results/`.

## 2. Problems

| # | Problem | What it stresses | KS-Lang feature it tests | Baseline source | Measurement point |
| --- | --- | --- | --- | --- | --- |
| 1 | n-body | float math, small structs | value semantics, `@soa` | Benchmarks Game | Stage 1 |
| 2 | spectral-norm | float loops | `vector for`, `par for` | Benchmarks Game | Stage 1 / Stage 2 |
| 3 | fannkuch-redux | integer arrays, permutations | `Array`, noalias | Benchmarks Game | Stage 1 |
| 4 | k-nucleotide | hash maps, strings | `Map` (seeded foldhash), `String`, iterators | Benchmarks Game (`Rust-safe`: `FxHashMap`, gate row) | Stage 2 (point 1) |
| 4b | k-nucleotide (defaults, ref only) | hash maps, strings (default hashers) | `Map` (seeded foldhash) vs. Rust `std::collections::HashMap` (SipHash) | Reference row only; does not count for gates | Stage 2 (point 1) |
| 5 | fasta + reverse-complement | byte streams, I/O | `Bytes`, `Io`, iterators | Benchmarks Game | Stage 2 (point 1) |
| 6 | JSON parse + validate | UTF-8 validation, branches | `String.try_from_utf8`, SIMD | `serde_json` / `simd-json` in Rust | Stage 2 (point 1) |
| 7 | mandelbrot | SIMD, bit output | `vector for`, `par for` | Benchmarks Game | Stage 2 (after `par for`) |
| 8 | matrix multiply (dense f64) | cache, data parallel | `par for`, `@align` | hand-written Rust + rayon | Stage 2 (after `par for`) |
| 9 | parallel sort / histogram | multicore | `par_sort`, `task_group` | Rust + rayon | Stage 2 (after `par for`) |
| 10 | binary-trees | many small allocations | `region` | Benchmarks Game | End of Stage 2 |
| 11 | graph BFS / shortest path | pointer-heavy graph | `Pool` handles | Rust with index vectors and with `Rc<RefCell>` | End of Stage 2 |
| 12 | aliasing kernel | in-place updates through several references | 2nd-class refs, global noalias | Write per Tree Borrows paper: a case where safe Rust needs `RefCell`, raw pointers or loses `noalias` | End of Stage 2 |
| 13 | thread contention | shared `Atomic` counter + `Mutex<Map>` across threads | `Atomic`, `Mutex`, threads | Rust-safe (`Arc<AtomicI64>` + `Arc<Mutex<HashMap>>`) | Stage 2 (after `par for`) |
| 14 | `Arc` clone/drop contention | atomic refcount traffic across threads | `Arc`, threads | Rust-safe (`Arc::clone` / `drop` across threads) | End of Stage 2 (after `Arc`) |
| 15 | `struct-buffers` (edge: aliasing) | 9 owned `List[f64]` fields in `&mut self` cell update | MVS proven-exclusive struct-field `!alias.scope` / `!noalias` | Idiomatic Rust-safe (`&mut self` + `.iter_mut().zip()`), Rust-best (9-slice split) | Stage 3.1 |
| 16 | `particles` (edge: `@soa`) | AoS vs SoA particle update | `@soa` layout transform | Idiomatic Rust-safe AoS `Vec<Particle>`, Rust-best manual SoA | Stage 3.4 |
| 17 | `float-reduce` (edge: `@fast_math` + `vector for`) | FP reductions & SIMD math | `@fast_math` + `vector for` | Idiomatic Rust-safe strict IEEE FP reduction | Stage 3.3 |

Benchmarks Game programs and reference outputs: https://benchmarksgame-team.pages.debian.net/benchmarksgame/

### Problem 8 (`matmul`) and Problem 12 (`aliasing-kernel`, formerly Problem 8)

- **Problem 8 (`matmul`):** Dense `f64` matrix multiply (`2048 × 2048`, `64 × 64` cache blocking). Per `docs/DECISIONS.md` (2026-12-18), Problem 8 has **no special target** beyond the general Stage-3 targets.
- **Problem 12 (`aliasing-kernel`, originally numbered Problem 8 in Stage 0):** Merged from the former `docs/bench/problem8.md`. Its concrete shape was chosen in Stage 0 (see Tree Borrows, PLDI 2025, listed in SPEC references):
  - **Shape:** A graph/mesh relaxation loop over `100,000` nodes and `400,000` edges `(u, v, k)` with `u != v`. On every iteration, each edge updates both endpoint `Node`s in place via `relax_pair(a, b, k)`: reads `a.val`, `b.val`, `a.vel`, `b.vel`, `a.mass`, `b.mass` and updates `a.acc`, `b.acc`, `a.val`, `b.val`, `a.vel`, `b.vel`.
  - **Why safe Rust cannot get `noalias` here:** In Rust's aliasing model (Tree Borrows, PLDI 2025), obtaining two simultaneous `&mut Node` references into the same `Vec<Node>` is disallowed in safe code without `split_at_mut` or interior mutability:
    1. **`RefCell<Node>` (`Rust-safe` in Stage 0):** Storing `Vec<RefCell<Node>>` and calling `nodes[u].borrow_mut()` and `nodes[v].borrow_mut()` wraps each `Node` in `UnsafeCell`. Because `UnsafeCell` permits interior mutability, the compiler cannot emit `noalias` on `&RefCell<Node>`, and every edge pays runtime borrow-flag checks and writes plus bounds checks.
    2. **Index-based `&mut [Node]`:** Passing `(nodes: &mut [Node], u, v)` gives LLVM only a single slice pointer; without proving `u != v` at compile time, LLVM must treat `nodes[u]` and `nodes[v]` as potentially aliasing and reload fields after stores.
    3. **`split_at_mut`:** Adds a branch (`u < v` vs `u > v`), an equality panic check (`u == v`), and two bounds checks per edge.
  - **`Rust-best` vs KS-Lang:** `Rust-best` uses `unsafe` (`nodes.as_mut_ptr().add(u/v)`) to materialize two disjoint `&mut Node` references (`noalias`) with zero bounds or borrow checks. KS-Lang (Stage 2+) provides the same `noalias` guarantee in safe code via second-class `inout` exclusivity checks.

## 3. Measurement schedule

1. **Stage 1:** problems 1–3.
2. **Stage 2, benchmark point 1 (now):** problems 4–6 (single-threaded `Rust-safe` vs. KS-Lang).
3. **Stage 2, after `par for` + threads/`Mutex`/`Atomic`:** problems 7–9 and 13.
4. **End of Stage 2 (after `Rc`/`Arc`, `region`, `Pool`, `aliasing-kernel`):** problems 10–12 and 14.
5. **End of Stage 3:** full rerun of all problems 1–17 in batches (each batch under 30 minutes).

## 4. Gates

| Stage | Problems | Pass rule |
| --- | --- | --- |
| 0 | 1–3, 7, 12 (Rust-best and Rust-safe) | Harness runs, outputs match, CSV written. No KS-Lang yet. |
| 1 | 1–3 | Each problem at least 0.9x Rust-safe |
| 2 | 1–14 | Geomean at least 1.0x Rust-safe; problem 12 at least 1.1x; none below 0.9x |
| 3 | 1–17 (general + edge) | Verdict at 1t: general problems geomean `>= 0.95x` Rust-safe; edge problems each `>= 1.1x` and geomean `>= 1.2x`; none below `0.90x` |
| 4–5 | 1–17 | No problem gets slower than its stage 3 result by more than 3% |

Bench gates are targets, not blockers: a missed gate never stops development. Record the result and likely cause in `docs/HANDOFF.md` and continue. Rules and problems cannot be changed to make numbers look better; changing this file needs J's approval and an entry in `docs/DECISIONS.md`.

## 5. Inputs

Use the Benchmarks Game input sizes where they exist (`n-body`: `50000000`, `spectral-norm`: `5500`, `fannkuch-redux`: `11` [reduced from 12 per 2026-12-20 decision to keep runs within 1–3 s], `k-nucleotide`: `25000000` fasta input, `fasta + reverse-complement`: `25000000`, `mandelbrot`: `16000`). For problems without a Benchmarks Game input size, pick sizes where `Rust-safe` takes between 1 and 10 seconds on J's laptop, and write them here:

- **Problem 6 (`json`):** `500,000` records (`102.9 MB` JSON file with UTF-8 strings, escapes, nested objects/arrays, numbers, bools, nulls), `10` UTF-8 validate + parse iterations (~2.1 s for `Rust-safe`).
- **Problem 8 (`matmul`):** `2048` (`2048 × 2048` dense `f64` matrices, `64 × 64` cache blocking; ~1.14 s for `Rust-safe` 1t).
- **Problem 9 (`par-sort`):** `60,000,000` pseudo-random `u64` keys (SplitMix64, 256-bucket top-byte radix histogram + scatter + per-bucket sort; ~1.15 s for `Rust-safe` 1t).
- **Problem 10 (`binary-trees`):** `20` (calibrated to 1–3 s/run; ~1.85 s for `Rust-safe` 1t using `bumpalo::Bump` + `rayon`, ~1.57 s for KS 1t).
- **Problem 11 (`graph-bfs`):** `1500000 10` (`1,500,000`-node deterministic CSR graph, avg degree `7.5`, `10` level-synchronous BFS traversals; ~2.52 s for `Rust-safe` 1t, ~2.84 s for KS 1t).
- **Problem 12 (`aliasing-kernel`):** `125` iterations × `8` independent graphs (`1,000` total graph-iterations, `100,000` nodes, `400,000` edges per graph = `400M` edge relaxations; ~2.21 s for idiomatic `Rust-safe` 1t, ~2.12 s for KS 1t, ~1.38 s for `Rust-best` 6t).
- **Problem 13 (`thread-contention`):** `15,000,000` outer ops (`16` `AtomicI64::fetch_add` + `1` `Mutex<HashMap<i64, i64>>` update per op across `1024` keys; ~1.24 s for `Rust-safe` 1t).
- **Problem 14 (`arc-contention`):** `150,000,000` `Arc` clone + payload read + drop ops across `1` and `8` threads (~1.28 s for `Rust-safe` 1t, ~6.61 s for `Rust-safe` 8t).
- **Problem 7 (`mandelbrot`):** `16000` (Benchmarks Game input size; `Rust-safe` and `Rust-best` are Benchmarks Game Rust #4 `F64x8` ~1.79 s 1t; KS uses `par for` + plain `vector for(width: 8)` + `@fast_math` ~1.77 s 1t; explicit `<threads>` CLI arg verified via `workers=<N>` on stderr).
- **Problem 15 (`struct-buffers`):** `16384 900` (`16,384` cells × `16` bodies × `9` `f64` buffers stepped `900` timesteps, explicit `<threads>` CLI arg verified via `workers=<N>` on stderr; ~1.80 s for idiomatic `Rust-safe` 1t, ~1.18 s for `Rust-best` 1t [100% safe manual 9-slice split], ~1.14 s for KS 1t).
- **Problem 16 (`particles`):** `2000000 250` (`2,000,000` 64-byte particles — `128 MB`, well beyond L2/L3 — with 9 fields: `x, y, z, vx, vy, vz, mass: f64`, `charge: f32`, `flags: u32`; 250 single-threaded 3D position-drift steps touching only `x, y, z, vx, vy, vz`; ~1.98 s for idiomatic `Rust-safe` `Vec<Particle>` AoS, ~1.10 s for `Rust-best` manual SoA in safe Rust, ~0.98 s for KS `@soa` with the identical loop).
- **Problem 17 (`float-reduce`):** `131072 16000` (`131,072`-element `f64` dot product + sum of squares over `16,000` iterations, `16,384`-element chunks, explicit `<threads>` CLI arg verified via `workers=<N>` on stderr, normalized output rounded to 9 decimal places / `< 1e-9` relative tolerance; ~1.98–2.00 s for idiomatic `Rust-safe` 1t, ~0.43 s for `Rust-best` 1t [100% safe manual 8-way accumulators + `f64::mul_add`], ~0.44 s for KS `@fast_math` 1t).

## 6. Stage-2 Gate Summary (latest recorded numbers)

Multi-thread policy: from `791f037` onward, multi-thread runs use **6 threads** (one per physical core on `i3-1315U`); earlier runs are marked `(8t)`.

| # | Problem | 1t x-Rust | 1t Commit | 6t x-Rust (or prior 8t) | MT Commit | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | n-body | **0.8414×** | `9c9481f` | — | — | `<0.9×` floor (1t) |
| 2 | spectral-norm *(edge: `@fast_math`)* | **1.5961×** | `010d29f` | 1.3278× (6t NOISY) | `010d29f` | **PASS `>= 1.1×` edge target** (clean σ 1.0%/1.0%; 1.23× faster than `Rust-best`) |
| 3 | fannkuch-redux | 1.1676× | `41c5dcf` | 0.9584× (8t) | `41c5dcf` | OK |
| 4 | k-nucleotide | 1.0395× | `9c9481f` | — | — | OK |
| 5 | fasta-revcomp | 0.9934× | `9c9481f` | — | — | OK |
| 6 | json | 1.0950× | `c6edd10` | — | — | OK |
| 7 | mandelbrot *(edge: `vector for`)* | **1.0132×** | `33bc460`* | **0.8979×** (6t NOISY) | `33bc460`* | clean 1t σ 0.7%/1.0% vs BG #4 `F64x8` (`<1.1×` edge target; beats old KS `0.9323×`) |
| 8 | matmul | 1.1322× | `41c5dcf` | **0.8878×** (8t) | `41c5dcf` | `<0.9×` (8t), data-parallel |
| 9 | par-sort | **0.5681×** | `41c5dcf` | **0.8843×** (8t) | `41c5dcf` | `<0.9×` (1t, 8t), data-parallel |
| 10 | binary-trees | **1.1754×** | `791f037` | **1.5062×** (6t) | `791f037` | PASS |
| 11 | graph-bfs | **0.8863×** | `791f037` | 0.9362× (6t) | `791f037` | `<0.9×` (1t NOISY) |
| 12 | aliasing-kernel | **1.0415×** | `e9d188b` | 0.9761× (6t) | `e9d188b` | `<1.1×` target (faster than `Rust-best` 1t) |
| 13 | thread-contention | 0.9985× | `41c5dcf` | **0.8683×** (8t) | `41c5dcf` | `<0.9×` (8t) |
| 14 | arc-contention | 1.0057× | `f2f3620` | 1.0302× (8t) | `f2f3620` | OK |
| 15 | struct-buffers *(edge: aliasing)* | **1.5831×** | `717aea1` | **1.1097×** (6t) | `717aea1` | **PASS `>= 1.1×` edge target** (clean σ 1.9%/2.9%; faster than `Rust-best`) |
| 16 | particles *(edge: `@soa`)* | **2.0216×** | `2e8bf36`* | — | — | **PASS `>= 1.1×` edge target** (1t clean σ 2.1%/1.8%; faster than manual-SoA `Rust-best` `1.101 s` vs KS `0.977 s` = `1.13×`) |
| 17 | float-reduce *(edge: `@fast_math`)* | **4.5741×** | `010d29f` | **4.2694×** (6t) | `010d29f`* | **PASS `>= 1.1×` edge target** (1t clean σ 2.8%/1.2%; with `mul_add` `Rust-best` 0.425 s vs KS 0.438 s = `0.97×`) |

- **Stage-3 edge problems measured so far (5 clean 1t verdicts):** Problem 15 (`1.5831×`), Problem 2 (`1.5961×`), Problem 7 (`1.0132×`, `<1.1×` edge target vs BG #4 `F64x8`), Problem 16 (`2.0216×`), Problem 17 (`4.5741×`) -> **edge geomean `1.8830×`** (`1.5083×` without `#17`; target `>= 1.20×`). *(`2e8bf36`* = Stage 3.4a working tree on top of `2e8bf36`, committed immediately after bench.)*
