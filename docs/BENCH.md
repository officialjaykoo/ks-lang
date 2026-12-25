# KS-Lang Benchmark Suite

Status: v1, 2026-12-18 (renumbered by measurement order, added problems 13–14, schedule, iterator parity, compile-time & binary-size rules). This suite is KS-Lang's use case: the language exists to win here. Every stage gate in `docs/ROADMAP.md` is measured with this file.

## 1. How we measure

- **Same machine, same run.** KS-Lang and Rust builds of a problem run in the same `bench/run.ps1` session, interleaved: each round runs every command once in rotating order (3 warmup rounds, then at least 10 measured rounds), and every run is its own `hyperfine -N --runs 1` process. Never compare numbers from different runs or machines.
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
| 1 | n-body | float math, small structs | value semantics, scalar FP | Benchmarks Game (`Rust-safe`, scalar) | Stage 1 |
| 1b | nbody-simd | safe portable SIMD n-body | `Simd[f64, 4]`, `@fast_math`, exact `sqrt` | Reuses `nbody`'s `Rust-safe` (gate) & `Rust-best` (ref) via `run.ps1` `KsFile` | Stage 4.0 (8b) |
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
| 11 | graph BFS / shortest path | pointer-heavy graph | `par for`, `List[AtomicI64]` | Rust with index vectors and with `Rc<RefCell>` | End of Stage 2 |
| 12 | aliasing kernel | in-place updates through several references | 2nd-class refs, global noalias | Write per Tree Borrows paper: a case where safe Rust needs `RefCell`, raw pointers or loses `noalias` | End of Stage 2 |
| 13 | thread contention | shared `Atomic` counter + `Mutex<Map>` across threads | `Atomic`, `Mutex`, threads | Rust-safe (`Arc<AtomicI64>` + `Arc<Mutex<HashMap>>`) | Stage 2 (after `par for`) |
| 14 | `Arc` clone/drop contention | atomic refcount traffic across threads | `Arc`, threads | Rust-safe (`Arc::clone` / `drop` across threads) | End of Stage 2 (after `Arc`) |
| 15 | `struct-buffers` (edge: aliasing) | 9 owned `List[f64]` fields in `&mut self` cell update | MVS proven-exclusive struct-field `!alias.scope` / `!noalias` | Idiomatic Rust-safe (`&mut self` + `.iter_mut().zip()`), Rust-best (9-slice split) | Stage 3.1 |
| 16 | `particles` (edge: `@soa`) | AoS vs SoA particle update | `@soa` layout transform | Idiomatic Rust-safe AoS `Vec<Particle>`, Rust-best manual SoA | Stage 3.4 |
| 17 | `float-reduce` (edge: `@fast_math` + `vector for`) | FP reductions & SIMD math | `@fast_math` + `vector for` | Idiomatic Rust-safe strict IEEE FP reduction | Stage 3.3 |
| 18 | `channel` | bounded MPMC channel, `1024` slots, `u64` messages | `channel[T](cap)`, `thread_scope` | Rust-safe (`std::sync::mpsc::sync_channel`, receiver shared behind a `Mutex`), Rust-best (`crossbeam-channel` bounded) | Stage 4.3 |

Benchmarks Game programs and reference outputs: https://benchmarksgame-team.pages.debian.net/benchmarksgame/

**Beside the problems.** These use another method or other input than the problem of the same name, so they count for no gate: `spectral-norm-simd`, `fannkuch-simd`, `fasta-revcomp-simd`, `matmul-packed`, `graph-bfs-dir`, `aliasing-kernel-prefetch`, `par-sort-sorted`, `par-sort-nearly-sorted` and `par-sort-duplicates` in `bench/run.ps1`; the HTTP server and parser (`bench/http`, results in `bench/results/http.csv`); tasks against Rayon and Tokio (`bench/tasks`); the parser of ksc in KS against the one in Rust (`bench/parser`).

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
2. **Stage 2, benchmark point 1:** problems 4–6 (single-threaded `Rust-safe` vs. KS-Lang).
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
- **Problem 18 (`channel`):** 1t `60,000,000` messages (one thread fills all `1024` slots, then drains them); 6t `6,000,000` messages (`3` producers, `3` consumers, equal shares; every consumer sums, the total is printed). Two sizes (`run.ps1` `BenchArgMT`) because a message costs `Rust-safe` over ten times more at 6t than at 1t, so no single size keeps both in 1–3 s. No Stage 3 result exists, so the Stage 4–5 gate does not cover it.

## 6. Stage-3 Verdict & Latest Numbers

The table below holds official runs only (`bench/results/results.csv`), and most of it is from the Stage 3 verdict. The compiler and many programs changed since: later ratios stand in the commits and in `docs/history/stage4.md` (2026-12-24 to 12-25). **There was no full run since Stage 3, so the Stage 4–5 gate is not measured.**

**Stage 3 verdict (`183c44b`, `bench/results/results.csv`, `75ca61e`, Balanced power):**
- **1t:** all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**).
- **6t:** geomean **1.16×** (one thread per physical core on `i3-1315U`).
- Laptop power switched to **Best performance** on 2026-12-20; compare only same-run ratios across that change.

**`nbody-simd` decision (J, 2026-12-20, option D):**
- Official problem 1 `nbody` stays scalar and judged vs `Rust-safe` (floor gap to be fixed in the compiler, asm comparison first).
- New edge problem `nbody-simd` (`bench/nbody/ks/nbody-simd.ks`): safe `Simd[f64, 4]`, exact `sqrt`, `@fast_math` on `advance`; gate vs `Rust-safe`, `Rust-best` as reference (`Rust-best` uses `f32` rsqrt + Newton, no FMA). Reuses `nbody`'s Rust programs, inputs, and `expected.txt` via the `run.ps1` `KsFile` field; not part of the closed Stage 3 verdict.
- **Run at `4114878`, 1t, Best performance:** `nbody` **0.927×** `Rust-safe` (**0.875×** `Rust-best`); `nbody-simd` **1.211×** `Rust-safe`, **1.149×** `Rust-best`.

| # | Problem | 1t x-Rust | 1t Commit | 6t x-Rust | MT Commit | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | n-body | **0.8902×** | `183c44b` | — | — | Stage 3 verdict floor miss; Best perf `4114878`: `0.927×` vs `Rust-safe` (`0.875×` vs `Rust-best`) |
| 1b | nbody-simd *(edge: `Simd`)* | **1.211×** | `4114878` | — | — | Best perf (outside Stage 3 verdict); `1.149×` vs `Rust-best` |
| 2 | spectral-norm *(edge: `@fast_math`)* | **1.6003×** | `183c44b` | 1.2925× | `183c44b` | PASS |
| 3 | fannkuch-redux | 1.2740× | `183c44b` | 0.9454× | `183c44b` | `n = 11` |
| 4 | k-nucleotide | 0.9786× | `183c44b` | — | — | OK |
| 4b | k-nucleotide-defaults *(ref)* | 3.2001× | `183c44b` | — | — | vs Rust SipHash |
| 5 | fasta-revcomp | 1.0376× | `183c44b` | — | — | OK |
| 6 | json | 1.1433× | `183c44b` | — | — | OK |
| 7 | mandelbrot *(edge: `vector for`)* | **1.0083×** | `183c44b` | 0.8605× | `183c44b` | `<1.1×` edge target vs BG #4 `F64x8` |
| 8 | matmul | 1.0066× | `183c44b` | 0.9224× | `183c44b` | OK |
| 9 | par-sort | 0.9845× | `183c44b` | 0.8512× | `183c44b` | `ipnsort` port |
| 10 | binary-trees | 1.2049× | `183c44b` | 0.9950× | `183c44b` | PASS |
| 11 | graph-bfs | 1.0591× | `183c44b` | 1.7591× | `183c44b` | OK |
| 12 | aliasing-kernel | **1.0304×** | `183c44b` | 0.9767× | `183c44b` | `<1.1×` edge target |
| 13 | thread-contention | 0.9958× | `183c44b` | 0.7887× | `183c44b` | `016e3bc`: 1t `1.0219×`, 6t `1.0275×`, 4tE `0.9607×` |
| 14 | arc-contention | 0.9955× | `183c44b` | 1.1188× | `183c44b` | OK |
| 15 | struct-buffers *(edge: aliasing)* | **1.4931×** | `183c44b` | 1.0587× | `183c44b` | PASS |
| 16 | particles *(edge: `@soa`)* | **1.9114×** | `183c44b` | — | — | PASS |
| 17 | float-reduce *(edge: `@fast_math`)* | **3.6925×** | `183c44b` | 4.4760× | `183c44b` | PASS |
| 18 | channel | 0.9987× | `eb989de` | 9.4640× | `eb989de` | Outside the Stage 3 verdict; vs `Rust-best` 1t `0.996×`, 6t `0.887×` |
