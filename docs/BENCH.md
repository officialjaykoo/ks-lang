# Pado Benchmark Suite

This suite is Pado's use case: the language exists to win here. §1 to §5 are the rules, which only J changes; §6 has the latest numbers, §7 the ways to more speed that are left.

## 1. How we measure

- **Same machine, same run.** Pado and Rust builds of a problem run in the same `bench/run.ps1` session, interleaved: each round runs every command once in rotating order (3 warmup rounds, then at least 10 measured rounds), and every run is its own `hyperfine -N --runs 1` process. Never compare numbers from different runs or machines.
- **Result = x-times Rust** for each problem: `rust_safe_time / pado_time` (above 1.0 means Pado is faster). The suite score is the geometric mean.
- **Two Rust baselines per problem:**
  - **Rust-safe:** the fastest Rust program with no `unsafe` and no intrinsics (use a published program when it is already safe; otherwise write one with the same algorithm).
  - **Rust-best:** the fastest published Rust program (Benchmarks Game where it exists), as is, including its `unsafe` and intrinsics — reported as a reference column only.
  - Gates compare safe Pado (no `unsafe` in benchmark code) against `Rust-safe`. `Rust-best` stays as a reference column only.
- **Build flags:**
  - Rust: `opt-level=3`, `lto="fat"`, `codegen-units=1`, `panic="abort"`, `-C target-cpu=native`.
  - Pado: release mode with the same CPU target.
- **Same algorithm & idiomatic parity.** The Pado version may use language features (regions, `par for`, `@soa`) but not a different algorithm. Thread count is the same for all builds. If the `Rust-safe` version uses iterator chains, the Pado version uses iterators too (same algorithm, idiomatic code).
- **Output check.** Each run's output must match the reference output byte for byte, or the result doesn't count.
- **Compile time and binary size.** Every run also records **release compile time** and **stripped release binary size** for both languages. A stripped Pado binary size over **2× `Rust-safe`** is a warning: note the likely cause in §6; it never blocks.
- **Record.** Each run writes a CSV row: date, commit, problem, input size, pado/rust-best/rust-safe times (median), x-times Rust, plus compile times and stripped binary sizes. Kept in `bench/results/`.
- **Cores.** The dev laptop is an i3-1315U with 2 P-cores and 4 E-cores. Runs with one thread are pinned to one P-core, those with more use all cores, and `-4tE` rows are pinned to the 4 E-cores. AC power, power plan "Best performance" (since 2026-12-20; before that "Balanced", so compare only ratios from the same run across that date).
- **Never silent.** A report lists every benchmark with its ratio, and names each one below 1.0x and each regression of more than 3%.
- **Which compiler.** `bench/run.ps1`, `bench/tasks/run.py` and `bench/http/run.ps1` build the Pado programs with `bench/code/build/pado`. `python bench/code/run.py speed` compares the code of the Pado compiler with that of the one before; its ratios say nothing about Rust programs. Until 2026-12-31 the first compiler, in Rust, built them, and "the Rust compiler" in a result below is that one.

A problem is a folder of `bench/` with `rust_safe/`, `rust_best/`, `pado/` and the expected output.

## 2. Problems

| # | Problem | What it stresses | Pado feature it tests | Baseline source | Measurement point |
| --- | --- | --- | --- | --- | --- |
| 1 | n-body | float math, small structs | value semantics, scalar FP | Benchmarks Game (`Rust-safe`, scalar) | Stage 1 |
| 1b | nbody-simd | safe portable SIMD n-body | `Simd[f64, 4]`, `@fast_math`, exact `sqrt` | Reuses `nbody`'s `Rust-safe` (gate) & `Rust-best` (ref) via `run.ps1` `PadoFile` | Stage 4.0 (8b) |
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

**Beside the problems.** These use another method or other input than the problem of the same name, so they count for no gate: `spectral-norm-simd`, `fannkuch-simd`, `fasta-revcomp-simd`, `matmul-packed`, `graph-bfs-dir`, `aliasing-kernel-prefetch`, `par-sort-sorted`, `par-sort-nearly-sorted` and `par-sort-duplicates` in `bench/run.ps1`; the HTTP server and parser (`bench/http`, results in `bench/results/http.csv`); tasks against Rayon and Tokio (`bench/tasks`); the parser of pado in Pado against the one of the first compiler, in Rust (history: both that parser and `bench/parser` are deleted).

### Problem 8 (`matmul`) and Problem 12 (`aliasing-kernel`, formerly Problem 8)

- **Problem 8 (`matmul`):** Dense `f64` matrix multiply (`2048 × 2048`, `64 × 64` cache blocking). Per `docs/DECISIONS.md` (2026-12-18), Problem 8 has **no special target** beyond the general Stage-3 targets.
- **Problem 12 (`aliasing-kernel`, originally numbered Problem 8 in Stage 0):** Merged from the former `docs/bench/problem8.md`. Its concrete shape was chosen in Stage 0 (see Tree Borrows, PLDI 2025, listed in SPEC references):
  - **Shape:** A graph/mesh relaxation loop over `100,000` nodes and `400,000` edges `(u, v, k)` with `u != v`. On every iteration, each edge updates both endpoint `Node`s in place via `relax_pair(a, b, k)`: reads `a.val`, `b.val`, `a.vel`, `b.vel`, `a.mass`, `b.mass` and updates `a.acc`, `b.acc`, `a.val`, `b.val`, `a.vel`, `b.vel`.
  - **Why safe Rust cannot get `noalias` here:** In Rust's aliasing model (Tree Borrows, PLDI 2025), obtaining two simultaneous `&mut Node` references into the same `Vec<Node>` is disallowed in safe code without `split_at_mut` or interior mutability:
    1. **`RefCell<Node>` (`Rust-safe` in Stage 0):** Storing `Vec<RefCell<Node>>` and calling `nodes[u].borrow_mut()` and `nodes[v].borrow_mut()` wraps each `Node` in `UnsafeCell`. Because `UnsafeCell` permits interior mutability, the compiler cannot emit `noalias` on `&RefCell<Node>`, and every edge pays runtime borrow-flag checks and writes plus bounds checks.
    2. **Index-based `&mut [Node]`:** Passing `(nodes: &mut [Node], u, v)` gives LLVM only a single slice pointer; without proving `u != v` at compile time, LLVM must treat `nodes[u]` and `nodes[v]` as potentially aliasing and reload fields after stores.
    3. **`split_at_mut`:** Adds a branch (`u < v` vs `u > v`), an equality panic check (`u == v`), and two bounds checks per edge.
  - **`Rust-best` vs Pado:** `Rust-best` uses `unsafe` (`nodes.as_mut_ptr().add(u/v)`) to materialize two disjoint `&mut Node` references (`noalias`) with zero bounds or borrow checks. Pado (Stage 2+) provides the same `noalias` guarantee in safe code via second-class `inout` exclusivity checks.

## 3. Measurement schedule

1. **Stage 1:** problems 1–3.
2. **Stage 2, benchmark point 1:** problems 4–6 (single-threaded `Rust-safe` vs. Pado).
3. **Stage 2, after `par for` + threads/`Mutex`/`Atomic`:** problems 7–9 and 13.
4. **End of Stage 2 (after `Rc`/`Arc`, `region`, `Pool`, `aliasing-kernel`):** problems 10–12 and 14.
5. **End of Stage 3:** full rerun of all problems 1–17 in batches (each batch under 30 minutes).

## 4. Gates

| Stage | Problems | Pass rule |
| --- | --- | --- |
| 0 | 1–3, 7, 12 (Rust-best and Rust-safe) | Harness runs, outputs match, CSV written. No Pado yet. |
| 1 | 1–3 | Each problem at least 0.9x Rust-safe |
| 2 | 1–14 | Geomean at least 1.0x Rust-safe; problem 12 at least 1.1x; none below 0.9x |
| 3 | 1–17 (general + edge) | Verdict at 1t: general problems geomean `>= 0.95x` Rust-safe; edge problems each `>= 1.1x` and geomean `>= 1.2x`; none below `0.90x` |
| 4–5 | 1–17 | Verdict at 1t: no problem gets slower than its stage 3 result by more than 3%. 6t is reported, and a drop there is looked into only if an interleaved A/B confirms it |

Bench gates are targets, not blockers: a missed gate never stops development. Record the result and likely cause in §6 and continue. Rules and problems cannot be changed to make numbers look better; changing this file needs J's approval and an entry in `docs/DECISIONS.md`.

## 5. Inputs

Use the Benchmarks Game input sizes where they exist (`n-body`: `50000000`, `spectral-norm`: `5500`, `fannkuch-redux`: `11` [reduced from 12 per 2026-12-20 decision to keep runs within 1–3 s], `k-nucleotide`: `25000000` fasta input, `fasta + reverse-complement`: `25000000`, `mandelbrot`: `16000`). For problems without a Benchmarks Game input size, pick sizes where `Rust-safe` takes between 1 and 10 seconds on J's laptop, and write them here:

- **Problem 6 (`json`):** `500,000` records (`102.9 MB` JSON file with UTF-8 strings, escapes, nested objects/arrays, numbers, bools, nulls), `10` UTF-8 validate + parse iterations (~2.1 s for `Rust-safe`).
- **Problem 8 (`matmul`):** `2048` (`2048 × 2048` dense `f64` matrices, `64 × 64` cache blocking; ~1.14 s for `Rust-safe` 1t).
- **Problem 9 (`par-sort`):** `60,000,000` pseudo-random `u64` keys (SplitMix64, 256-bucket top-byte radix histogram + scatter + per-bucket sort; ~1.15 s for `Rust-safe` 1t).
- **Problem 10 (`binary-trees`):** `20` (calibrated to 1–3 s/run; ~1.85 s for `Rust-safe` 1t using `bumpalo::Bump` + `rayon`, ~1.57 s for Pado 1t).
- **Problem 11 (`graph-bfs`):** `1500000 10` (`1,500,000`-node deterministic CSR graph, avg degree `7.5`, `10` level-synchronous BFS traversals; ~2.52 s for `Rust-safe` 1t, ~2.84 s for Pado 1t).
- **Problem 12 (`aliasing-kernel`):** `125` iterations × `8` independent graphs (`1,000` total graph-iterations, `100,000` nodes, `400,000` edges per graph = `400M` edge relaxations; ~2.21 s for idiomatic `Rust-safe` 1t, ~2.12 s for Pado 1t, ~1.38 s for `Rust-best` 6t).
- **Problem 13 (`thread-contention`):** `15,000,000` outer ops (`16` `AtomicI64::fetch_add` + `1` `Mutex<HashMap<i64, i64>>` update per op across `1024` keys; ~1.24 s for `Rust-safe` 1t).
- **Problem 14 (`arc-contention`):** `150,000,000` `Arc` clone + payload read + drop ops across `1` and `8` threads (~1.28 s for `Rust-safe` 1t, ~6.61 s for `Rust-safe` 8t).
- **Problem 7 (`mandelbrot`):** `16000` (Benchmarks Game input size; `Rust-safe` and `Rust-best` are Benchmarks Game Rust #4 `F64x8` ~1.79 s 1t; Pado uses `par for` + plain `vector for(width: 8)` + `@fast_math` ~1.77 s 1t; explicit `<threads>` CLI arg verified via `workers=<N>` on stderr).
- **Problem 15 (`struct-buffers`):** `16384 900` (`16,384` cells × `16` bodies × `9` `f64` buffers stepped `900` timesteps, explicit `<threads>` CLI arg verified via `workers=<N>` on stderr; ~1.80 s for idiomatic `Rust-safe` 1t, ~1.18 s for `Rust-best` 1t [100% safe manual 9-slice split], ~1.14 s for Pado 1t).
- **Problem 16 (`particles`):** `2000000 250` (`2,000,000` 64-byte particles — `128 MB`, well beyond L2/L3 — with 9 fields: `x, y, z, vx, vy, vz, mass: f64`, `charge: f32`, `flags: u32`; 250 single-threaded 3D position-drift steps touching only `x, y, z, vx, vy, vz`; ~1.98 s for idiomatic `Rust-safe` `Vec<Particle>` AoS, ~1.10 s for `Rust-best` manual SoA in safe Rust, ~0.98 s for Pado `@soa` with the identical loop).
- **Problem 17 (`float-reduce`):** `131072 16000` (`131,072`-element `f64` dot product + sum of squares over `16,000` iterations, `16,384`-element chunks, explicit `<threads>` CLI arg verified via `workers=<N>` on stderr, normalized output rounded to 9 decimal places / `< 1e-9` relative tolerance; ~1.98–2.00 s for idiomatic `Rust-safe` 1t, ~0.43 s for `Rust-best` 1t [100% safe manual 8-way accumulators + `f64::mul_add`], ~0.44 s for Pado `@fast_math` 1t).
- **Problem 18 (`channel`):** 1t `60,000,000` messages (one thread fills all `1024` slots, then drains them); 6t `6,000,000` messages (`3` producers, `3` consumers, equal shares; every consumer sums, the total is printed). Two sizes (`run.ps1` `BenchArgMT`) because a message costs `Rust-safe` over ten times more at 6t than at 1t, so no single size keeps both in 1–3 s. No Stage 3 result exists, so the Stage 4–5 gate does not cover it.

## 6. Latest numbers

### The suite against Rust

**Full run of 2026-12-26 on Windows (`e4ccc4c`, `bench/results/results.csv`), programs built by the Rust compiler.** 29 problems, 51 configurations, 1,859 runs (1,430 measured, 10 of each command), on AC power with Best performance. All outputs matched. Every ratio is x-times Rust from the same run.

- **1t:** all-17 geomean **1.33×** Rust-safe (Stage 3: 1.22×), general **1.15×** (1.03×), edge **1.63×** (1.55×). None of the 17 is below 1.0×. Edge problems below 1.1×: `mandelbrot`, `aliasing-kernel`, as in Stage 3.
- **6t:** geomean **1.18×** (1.16×). Below 1.0×: `mandelbrot`, `thread-contention`, `arc-contention`, `struct-buffers`.
- **Gate of stage 4 (no problem more than 3% below its Stage 3 ratio): missed.** At 1t by `struct-buffers` and `particles`, at 6t by `struct-buffers`, `graph-bfs`, `arc-contention` and `mandelbrot`. Only `struct-buffers` at 6t is shown to be a regression of Pado; see below.

Sigma is Pado/Rust-safe; above 5% a row is marked noisy. Bold: below 1.0×, or more than 3% below Stage 3. Rows without a number do not count for the gate, and neither do 1b, 4b and 18.

| # | Problem | 1t Rust-safe | 1t Rust-best | 1t sigma % | since Stage 3 | 6t Rust-safe | 6t Rust-best | 6t sigma % | since Stage 3 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | nbody | 1.023× | **0.962×** | 0.5/0.6 | +14.9% | — | — | — | — |
| 1b | nbody-simd | 1.281× | 1.209× | 0.4/0.4 | — | — | — | — | — |
| 2 | spectral-norm | 1.610× | 1.229× | 0.9/0.4 | +0.6% | 1.332× | 1.217× | 6.1/2.4 noisy | +3.1% |
| 3 | fannkuch-redux | 1.247× | **0.541×** | 0.3/0.5 | −2.1% | 1.076× | **0.550×** | 2.6/1.2 | +13.9% |
| 4 | k-nucleotide | 1.115× | **0.871×** | 2.6/0.6 | +14.0% | — | — | — | — |
| 4b | k-nucleotide-defaults | 3.536× | — | 1.7/0.7 | +10.5% | — | — | — | — |
| 5 | fasta-revcomp | 1.067× | — | 0.3/0.5 | +2.9% | — | — | — | — |
| 6 | json | 1.594× | 1.602× | 0.5/0.6 | +39.4% | — | — | — | — |
| 7 | mandelbrot | 1.006× | 1.004× | 0.4/0.3 | −0.2% | **0.823×** | **0.830×** | 10.6/6.6 noisy | **−4.4%** |
| 8 | matmul | 1.146× | — | 1.7/1.1 | +13.9% | 1.072× | — | 4.2/3.8 | +16.3% |
| 9 | par-sort | 1.413× | 1.072× | 0.8/0.4 | +43.5% | 1.101× | 1.070× | 4.3/2.3 | +29.4% |
| 10 | binary-trees | 1.691× | **0.735×** | 0.3/0.7 | +40.3% | 1.786× | **0.595×** | 4.6/5.0 | +79.5% |
| 11 | graph-bfs | 1.032× | **0.288×** | 0.4/0.3 | −2.6% | 1.025× | **0.305×** | 12.9/9.1 noisy | **−41.7%** |
| 12 | aliasing-kernel | 1.017× | 1.013× | 1.9/1.7 | −1.3% | 1.019× | 1.002× | 6.5/3.9 noisy | +4.3% |
| 13 | thread-contention | 1.030× | — | 0.3/0.5 | +3.5% | **0.962×** | — | 6.9/9.2 noisy | +22.0% |
| 14 | arc-contention | 1.002× | — | 0.4/0.4 | +0.6% | **0.931×** | — | 6.4/14.7 noisy | **−16.8%** |
| 15 | struct-buffers | 1.394× | 1.018× | 0.8/0.8 | **−6.6%** | **0.718×** | **0.763×** | 7.1/10.5 noisy | **−32.2%** |
| 16 | particles | 1.826× | 1.100× | 0.5/0.2 | **−4.5%** | — | — | — | — |
| 17 | float-reduce | 4.231× | 1.031× | 4.5/0.3 | +14.6% | 4.425× | 1.725× | 6.1/2.0 noisy | −1.1% |
| 18 | channel | **0.993×** | **0.994×** | 0.4/0.3 | — | 10.664× | 1.179× | 5.7/4.3 noisy | — |
| — | spectral-norm-simd | 7.205× | 1.033× | 1.1/0.2 | — | 5.169× | 1.121× | 9.8/2.8 noisy | — |
| — | fannkuch-simd | 5.728× | **0.900×** | 1.9/0.2 | — | 3.661× | **0.928×** | 6.2/1.9 noisy | — |
| — | fasta-revcomp-simd | 32.686× | **0.993×** | 2.2/0.5 | — | — | — | — | — |
| — | matmul-packed | 3.284× | 1.116× | 0.4/0.5 | — | — | — | — | — |
| — | graph-bfs-dir | 7.458× | **0.918×** | 0.6/0.3 | — | — | — | — | — |
| — | aliasing-kernel-prefetch | 1.512× | 1.039× | 0.9/0.4 | — | 1.495× | 1.004× | 7.9/3.9 noisy | — |
| — | par-sort-sorted | 1.291× | 1.078× | 1.5/1.8 | — | 2.182× | 1.107× | 3.4/6.7 noisy | — |
| — | par-sort-nearly-sorted | 1.461× | 1.084× | 0.5/0.3 | — | 1.571× | 1.111× | 4.3/7.2 noisy | — |
| — | par-sort-duplicates | 1.310× | 1.074× | 1.6/1.4 | — | 1.407× | 1.147× | 6.8/5.0 noisy | — |

| Problem | 4 E-cores Rust-safe | Rust-best | sigma % |
| --- | --- | --- | --- |
| par-sort | **0.997×** | 1.124× | 1.7/0.8 |
| thread-contention | **0.960×** | — | 4.1/4.7 |
| arc-contention | **0.981×** | — | 21.0/9.8 noisy |

**The misses,** checked with programs that the Stage 3 compiler and three later ones made from the sources of their time, in turns with Rust-safe (diagnostic runs, not in the CSV):

- **`struct-buffers` 6t: the loss does not come back.** On 2026-12-31 the program of the Pado compiler gave 0.91× to 1.16× in the races where the laptop did not throttle, before the change of the scheduler below. In the steadiest race (15 rounds, sigma 3%) it was 1.16× before that change and 1.19× after it, with less CPU time than Rust-safe (3.5 against 4.2 s). This laptop has slow and fast phases, in which the same program differs by a factor of two, and the numbers from 0.718× to 0.785× mixed them; what else changed since then was not looked for.
  - *Tried without gain:* to let every other loop go from the end to the start, so that it finds in the cache what the last one used at the end. Both orders in turns within one process, medians: 0 to 1% slower with 16384 cells, 4 to 6% faster with 32768, 5 to 6% slower with 8192. Hardware counters were not read.
- **`struct-buffers` and `particles` 1t:** the Stage 3 programs give the same as today's (1.391× and 1.395×; 1.832× and 1.840×), and against Rust-best the ratios did not move. The loop of `particles` is the same machine code. So Rust-safe moved relative to both Pado and Rust-best, not Pado; the likely reason is the change of the power plan.
- **`graph-bfs` 6t:** the Stage 3 program does not repeat its 1.759× either; it gives 1.094×, and today's 1.034×, with sigma 10 to 13%. The Stage 3 number was an outlier. A loss of up to about 5% since then cannot be ruled out.
- **`arc-contention` 6t:** the same for all five compilers (0.873× to 0.884×), so no regression, but Pado is slower than Rust-safe. The loops differ by one load of a captured pointer; the likely cause is where the counter, which all threads write, lies in memory. Not proven. On 4 E-cores a shorter run (50 million operations) gave 0.71× for today's program and 0.68× for the Stage 3 one, steadier (sigma 2 to 5%) and worse than the 0.981× of the table.
- **`mandelbrot` 6t: cause found, 0.83× before and 0.96× after (2026-12-31).** Threads waited: Pado had 3.75 of them busy, Rust 4.3. A part of a loop that ran was never split again, and one can have 1000 of the heavy rows. And a thread that waited for the rest of its loop did not count as one without work, so nobody split for it. Now a part runs in 16 pieces, with a look at the others after each. The sigma fell from 12% to 1–2%. The same change against the scheduler before it, 6 threads: `spectral-norm` 1.05×, `struct-buffers` 1.03×, `par-sort` 1.03× (noisy), `graph-bfs` 1.00×, **`matmul` 0.98×** (sigma 3%), and **`struct-buffers` with only 1024 cells 0.97×**, where a loop takes 22 µs. `push` on one thread takes 22 to 30 ms of 700, which is most of what is left. Loops with `reduce` still do not split a part that runs.

- **Recursions, Pado compiler against the Rust compiler (not a comparison with Rust programs):** `fib` 0.856× and `tree-depth` 0.937× are no loss of the Pado compiler. Both make the same machine code, byte by byte but for the addresses. What differs is where a function begins: the same `fib` takes 29 to 36 ms depending on its place within a cache line, and a mere copy of the program differs from itself by up to 5% in the median. A fixed place (64 bytes, with 0, 16, 32 or 48 more) or aligned loops help some of eight recursions and slow down others, so nothing was changed.

**Below 1.0× elsewhere:** `thread-contention` 6t and 4 E-cores (it was 0.789× at 6t in Stage 3; noisy), `par-sort` on 4 E-cores (within the noise), `channel` 1t (0.993×, small but outside of the noise).

**Tasks and HTTP on Windows (`bench/tasks/run.py`, 11 rounds, 6 threads unless said otherwise), x-times Rayon or Tokio:** scaling 1.13× (1t), 1.08× (2t), 1.09× (4t), 1.11×; fork-join 1.05× (1t, noisy), 7.50× (noisy); mixed 1.12×; channel-many 5.29× (noisy); channel-pairs 6.15×; tasks-start 6.81×; tasks-sleep 2.26×; tasks-nap 2.30× (noisy); arc-shared 1.59× (noisy); arc-own 1.13× (1t), 1.14× (noisy). HTTP, requests per second: **1 connection 0.88×** (noisy), 64 connections 1.53× (noisy), 512 connections 2.81× (noisy), 64 with a pipeline of 16 1.16× (noisy). The p99 latency with 64 connections is worse than Tokio's: 1966 against 705 µs.

**1 connection, cause found (2026-12-31): 0.89× before and 0.95× to 0.97× after.** A worker without work looks for some for a few microseconds before it sleeps. With one connection the next request always comes later than that, and the search only delayed the sleep. Now a worker whose last 64 searches found nothing makes them short, but for one in 64. In the last run (11 rounds): 1 connection 0.95×, 64 connections 1.36× (noisy), 512 connections 2.36× (noisy), 64 with a pipeline of 16 1.10×. Against the same server before the change: 1 connection 1.11×, 64 1.04×, 512 1.16× (noisy). *Ruled out:* the time limits of the streams (0.90× without them), and a longer search (0.83×). On Linux it was not measured.

### HTTP on Linux

**2026-12-30 (`e1a33c6`), in WSL on the same laptop, Pado built by the Rust compiler, 11 rounds in turns, x-times Tokio in requests per second:** 1 connection 1.03x, 64 connections 1.33x, **512 connections 0.93x**, 64 with a pipeline of 16 1.11x.

**Why 512 connections are slower.** Cycles for each request, from counters:

| | Pado | Tokio |
| --- | --- | --- |
| Sleeping and waking | about 1,520 (`epoll_wait` 1,320, `eventfd` 204) | about 710 (`futex` 694) |
| Looking for events | 905 | 569 |
| Limit of a wait (`getsockopt`), gone since `e1a33c6` | 773 | none |

All workers of Pado may sleep in the one `epoll`. So single events wake more workers, and each finds little to do: about 21 events for each wait against 67, and 16,000 sleeps in 2 seconds against 1,900. What was tried, x-times Tokio with 512 connections, against the state of the same run without it:

| Change | 512 connections | Why it was not kept |
| --- | --- | --- |
| Up to 128 or 256 events at once | no gain | |
| One worker in the `epoll`, which does not hand it over | 0.988x (0.942x) | tasks that compute for long keep all others from the network |
| The same, and it always hands over | 0.987x (0.944x) | 1 connection falls to 0.49x |
| Two workers in the `epoll` | 0.913x (0.927x) | |
| A worker that looks for work asks the system once, not four times | 0.949x (0.928x) | 1 connection 1.004x (1.032x) |

Both together would need a watcher with a timer. Not built.

### The Pado compiler against the Rust compiler (history)

Time of programs built by the Rust compiler / time of the same programs built by the Pado compiler (`bench/code/run.py speed`, 10 rounds, Windows, `724d861` and `ed3a952`). This is not a comparison with Rust programs.

- **1 thread:** geomean of 28 benchmarks 1.002x. Below by more than the noise: tree-build **0.978x**, tree-term **0.990x**, tree-sum **0.991x** (0.953x in that run, better since `41eb621`), fannkuch-redux **0.995x**. par-sort-sorted 0.975x is noisy.
- **6 threads,** one run: geomean of 19 benchmarks 1.007x. Below, all noisy but the last three: par-sort **0.927x**, binary-trees **0.957x**, struct-buffers **0.961x**, channel **0.972x**, par-sort-duplicates **0.989x**, fannkuch-simd **0.990x**, graph-bfs **0.991x**.

How long the compilers themselves take, x-times the Rust one, on the same input:

| Part | Speed |
| --- | --- |
| Lexer and parser, whole files (history: `bench/parser/run.py file-race`) | 5.7x to 10.0x; 4.6x to 8.8x with mimalloc in Rust |
| Type check, 1 thread (history: `bench/sema/run.py race`) | 8.1x (52,000 generated lines), 10.1x (`compiler/`) |
| MIR and prover, 1 thread (the tool that measured it is gone) | 8.0x and 14.4x; without the verifier of Rust 5.9x and 8.6x |
| Whole build of `compiler/`, all threads | 13.7 s against 17.0 s; 1.5 s against 3.7 s if nothing changed |

### Earlier verdicts

**Stage 3 verdict (`183c44b`, `bench/results/results.csv`, `75ca61e`, Balanced power):**
- **1t:** all-17 geomean **1.22×**, general **1.03×**, edge **1.55×**; edge below 1.1×: `mandelbrot`, `aliasing-kernel`; floor miss: `nbody` only (**0.890×**).
- **6t:** geomean **1.16×** (one thread per physical core on `i3-1315U`).
- Laptop power switched to **Best performance** on 2026-12-20; compare only same-run ratios across that change.

**`nbody-simd` decision (J, 2026-12-20, option D):**
- Official problem 1 `nbody` stays scalar and judged vs `Rust-safe` (floor gap to be fixed in the compiler, asm comparison first).
- New edge problem `nbody-simd` (`bench/nbody/pado/nbody_simd.pa`): safe `Simd[f64, 4]`, exact `sqrt`, `@fast_math` on `advance`; gate vs `Rust-safe`, `Rust-best` as reference (`Rust-best` uses `f32` rsqrt + Newton, no FMA). Reuses `nbody`'s Rust programs, inputs, and `expected.txt` via the `run.ps1` `PadoFile` field; not part of the closed Stage 3 verdict.
- **Run at `4114878`, 1t, Best performance:** `nbody` **0.927×** `Rust-safe` (**0.875×** `Rust-best`); `nbody-simd` **1.211×** `Rust-safe`, **1.149×** `Rust-best`.

## 7. Ways to more speed

The fastest known program for each problem, from research of 2026-12-20, and what Pado has of its method. A technique that needs intrinsics or `unsafe` enters Pado through the compiler or std, written in Pado, and the program of the problem keeps the algorithm of `Rust-safe`. Programs that use another method stand beside the problem (`-simd`, `-packed`, `-dir`, `-prefetch`).

**In Pado already:** the estimate of `1/sqrt` with a refinement (`approx_recip_sqrt`: `nbody-simd`), a packed matrix product after [BLIS](https://www.cs.utexas.edu/~flame/pubs/sc13.pdf) (`matmul_add`), text scanning with SIMD after [simdjson](https://arxiv.org/abs/1902.08318), a vectorized quicksort after [vqsort](https://arxiv.org/abs/2205.05982) for AVX2, byte shuffles (`fannkuch-simd`), the estimate of `1/x` (`spectral-norm-simd`), integer keys without a seed (`TrustedKey`), direction-optimizing BFS after [GAP](https://arxiv.org/abs/1508.03619) (`graph-bfs-dir`), bytes reversed and translated with SIMD (`fasta-revcomp-simd`).

**Left:**

| Problem | Idea | Note |
| --- | --- | --- |
| 14 `Arc` | [Biased reference counting](https://core.ac.uk/download/186334775.pdf): the thread that owns an object counts without atomics | More than 2x faster counting in the thesis; helps programs more than this problem |
| 13 `Mutex` | 1 byte and a short spin, as [parking_lot](https://docs.rs/crate/parking_lot/latest/source/README.md) | Counts only with several threads |
| 7 mandelbrot | The best known program is only 1.07x of ours; the loss at 6 threads is around the parallel loop (§6) | |
| 11 graph BFS | 0.29x of a `Rust-best` that goes through the same levels | |
| 4 k-nucleotide | 0.87x `Rust-best`: layout of the table | |
| 10 binary-trees | 0.74x `Rust-best` | |
| 9 sort | NEON | Needed for ARM |
