# KS-Lang Benchmark Suite

Status: draft v0, 2026-12-17. This suite is KS-Lang's use case: the language exists to win here. Every stage gate in `docs/ROADMAP.md` is measured with this file.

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
- **Same algorithm.** The KS-Lang version may use language features (regions, `par for`, `@soa`) but not a different algorithm. Thread count is the same for all builds.
- **Output check.** Each run's output must match the reference output byte for byte, or the result doesn't count.
- **Record.** Each run writes a CSV row: date, commit, problem, input size, ks/rust-best/rust-safe times (median), x-times Rust. Kept in `bench/results/`.

## 2. Problems

| # | Problem | What it stresses | KS-Lang feature it tests | Baseline source | From stage |
| --- | --- | --- | --- | --- | --- |
| 1 | n-body | float math, small structs | value semantics, `@soa` | Benchmarks Game | 1 |
| 2 | spectral-norm | float loops | `vector for` | Benchmarks Game | 1 |
| 3 | fannkuch-redux | integer arrays, permutations | `Array`, noalias | Benchmarks Game | 1 |
| 4 | mandelbrot | SIMD, bit output | `vector for`, `par for` | Benchmarks Game | 1 |
| 5 | binary-trees | many small allocations | `region` | Benchmarks Game | 2 |
| 6 | k-nucleotide | hash maps, strings | `Map`, `String` | Benchmarks Game | 2 |
| 7 | fasta + reverse-complement | byte streams, I/O | `Bytes`, `Io` | Benchmarks Game | 2 |
| 8 | aliasing kernel | in-place updates through several references | 2nd-class refs, global noalias | Write per Tree Borrows paper: a case where safe Rust needs `RefCell`, raw pointers or loses `noalias` | 2 |
| 9 | graph BFS / shortest path | pointer-heavy graph | `Pool` handles | Rust with index vectors and with `Rc<RefCell>` | 2 |
| 10 | JSON parse + validate | UTF-8 validation, branches | `String.try_from_utf8`, SIMD | serde_json / simd-json in Rust | 2 |
| 11 | matrix multiply (dense f64) | cache, data parallel | `par for`, `@align` | hand-written Rust + rayon | 3 |
| 12 | parallel sort / histogram | multicore | `par_sort`, task_group | Rust + rayon | 3 |

Benchmarks Game programs and reference outputs: https://benchmarksgame-team.pages.debian.net/benchmarksgame/

Problem 8 is the one KS-Lang is designed to win. Choose its concrete shape in stage 0 and write down why safe Rust can't get `noalias` there (see Tree Borrows, PLDI 2025, listed in SPEC references).

## 3. Gates

| Stage | Problems | Pass rule |
| --- | --- | --- |
| 0 | 1-4, 8 (Rust-best and Rust-safe) | Harness runs, outputs match, CSV written. No KS-Lang yet. |
| 1 | 1-4 | Each problem at least 0.9x Rust-safe |
| 2 | 1-10 | Geomean at least 0.95x Rust-safe; problem 8 at least 1.1x; none below 0.8x |
| 3 | 1-12 | Geomean at least 1.0x Rust-safe; data-parallel problems (2, 4, 11, 12) geomean at least 1.2x; none below 0.9x |
| 4-5 | 1-12 | No problem gets slower than its stage 3 result by more than 3% |

Bench gates are targets, not blockers: a missed gate never stops development. Record the result and likely cause in `docs/HANDOFF.md` and continue. Rules and problems cannot be changed to make numbers look better; changing this file needs J's approval and an entry in `docs/DECISIONS.md`.

## 4. Inputs

Use the Benchmarks Game input sizes where they exist (`n-body`: `50000000`, `spectral-norm`: `5500`, `fannkuch-redux`: `12`, `mandelbrot`: `16000`). For problems 8-12, pick sizes where the `Rust-safe` time is between 1 and 10 seconds on J's laptop, and write them here:

- **Problem 8 (`aliasing-kernel`):** `1000` iterations (`100,000` nodes, `400,000` edges; ~3.76 s for `Rust-safe`, ~2.62 s for `Rust-best`).
