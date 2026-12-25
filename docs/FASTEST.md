# Fastest known implementation per bench problem

Research of Dec 20, 2026; the numbers of KS in [Priority](#priority) and [Details](#details-by-rank) are from then (commit `124d95f`). What was done since is in [Done since](#done-since). For each bench problem: the fastest known implementation, its technique, the gap to KS, and how KS can get the technique.

- **Rule:** many top programs use intrinsics and `unsafe`. KS bench code must keep the same algorithm in idiomatic KS, so a technique enters KS through the compiler or the standard library, written in KS (not by importing C/asm modules). Techniques that change the algorithm are listed for library use only.
- **Numbers:** KS values are 1t x Rust-safe, recent runs (approximate). "Same-run" gaps come from bench/results/results.csv. Benchmarks Game (BG) times are from the BG 4-core machine and are not directly comparable to the laptop.
- **Reporting:** for every problem worked on, report the ratio vs Rust-safe, vs Rust-best, and the gap to the best known implementation below.

## Priority

| Rank | Problem | KS on Dec 20 (x Rust-safe, 1t) | Gap to fastest known | Why |
| --- | --- | --- | --- | --- |
| 1 | #1 nbody | ~0.84-0.87 | same run: Rust-best 1.26x faster than KS | only bench below the 0.90 floor; rsqrt technique helps numeric code |
| 2 | #8 matmul | ~1.06 (6t ~0.52) | BLIS-class reaches 70-80% of peak; gap to simple blocking unmeasured (likely large) | largest headroom; register tiling helps every loop nest |
| 3 | #6 JSON | 1.095 | sonic-rs 2.2-2.8x serde_json (their numbers) | >2x headroom; SIMD text scanning helps all text code |
| 4 | #9 parallel sort | ~1.0 | vqsort up to 20x std sort, 1.59x geomean inside ips4o | sorting is everywhere; ARM NEON support is required |
| 5 | #3 fannkuch | 1.13 | same run: Rust-best (SIMD shuffle) 2.15x faster than KS | largest same-run gap; byte-shuffle specific |
| 6 | #2 spectral-norm | 1.6 | BG C #6 1.8x faster than fastest Rust | reuses the rank-1 approx+refine idea for reciprocals |
| 7 | #4 k-nucleotide | 1.04 | BG C++ #2 1.27x faster than fastest Rust | integer-key hash maps are common |
| 8 | #14 Arc | ~1.0 | biased RC makes RC ops >2x faster (Swift thesis) | small bench gain, every Arc user gains |
| 9 | #11 graph BFS | 0.97 | best technique (direction-optimizing BFS) changes the algorithm | headroom within the same algorithm unknown |
| 10 | #5 fasta + revcomp | 0.99 | revcomp BG C #7 1.25x faster than fastest Rust | SIMD byte reverse/translate as one library function |
| 11 | #7 mandelbrot | 1.01 | BG C++ #4 only 1.07x faster than Rust #4 (= our Rust-safe) | edge target 1.1 not met; little headroom anywhere |
| 12 | #13 Mutex/Atomic | 1.0 | 1t is a single atomic fast path | matters only under 6t contention |
| 13 | #12 aliasing | 1.04 | no external reference; KS already beats 1t Rust-best | nothing to do |
| 14 | #10 binary-trees | 1.13-1.29 | BG C++ #7 only 6% faster than fastest Rust | already uses region (same technique) |
| 15 | #15 struct-buffers | 1.58 | KS already faster than Rust-best | done |
| 16 | #16 particles | 2.02 | KS 1.13x faster than manual-SoA Rust-best | done |
| 17 | #17 float-reduce | 4.4 | KS at 0.97x of Rust-best (8 mul_add accumulators) | nearly done |

## Done since

x Rust-safe on 1 thread unless said otherwise, from the messages of the commits. Each compares two programs in the same run, but they are not a full run of the suite. Programs with `-simd`, `-packed`, `-dir` or `-prefetch` use the technique named below and stand beside the problem.

| Rank | Problem | State |
| --- | --- | --- |
| 1 | #1 nbody | 1.015x since `8816702`; `nbody-simd` 1.06x faster with `approx_recip_sqrt` (`d3e669a`) |
| 2 | #8 matmul | `matmul-packed` with `matmul_add` of std: 3.25x, one thread for both (`74856f9`); 1.10x of `gemm` (`614d2b3`) |
| 3 | #6 JSON | 1.69x `serde_json` (`10b531c`), real files 1.61x to 1.77x (`6e33899`) |
| 4 | #9 parallel sort | 1.34x at 1 thread, 1.03x at 6, **0.92x** on 4 E-cores (`645281d`); no NEON |
| 5 | #3 fannkuch | `fannkuch-simd` 5.28x (`aa6fa6b`), then 1.09x faster (`2390a79`); **0.91x** of a Rust-best with the same method (`bc6ab7e`) |
| 6 | #2 spectral-norm | `spectral-norm-simd` 7.2x, 1.02x Rust-best (`bcb8adc`) |
| 7 | #4 k-nucleotide | counting 1.07x faster with `TrustedKey` (`a78e9f5`); **0.87x** Rust-best (`bc6ab7e`) |
| 9 | #11 graph BFS | **0.992x** (`016cae7`), **0.26x** of a Rust-best at the same levels (`bc6ab7e`); `graph-bfs-dir` 7.1x, **0.93x** Rust-best (`8e37a03`) |
| 10 | #5 fasta + revcomp | `fasta-revcomp-simd` 29x, **0.86x** Rust-best (`8489527`), then 1.17x faster (`49d3076`) |
| 13 | #12 aliasing | `aliasing-kernel-prefetch` 1.45x the plain program, 1.03x Rust-best (`c9cfea3`) |
| 14 | #10 binary-trees | at depth 18 1.62x, **0.73x** Rust-best (`d991c22`) |

Open: biased reference counting (#14), a smaller `Mutex` (#13), more for mandelbrot (#7), sorts for ARM NEON.

## Details (by rank)

### 1. #1 nbody
- **Fastest:** BG #1 C gcc #9 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/nbody-gcc-9.html) 2.10 s; best Rust is Rust #9 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/nbody-rust-9.html) 2.19 s, which is our Rust-best.
- **Technique:** one body's x, y, z in one 256-bit register, four pairs at once; 1/sqrt via f32 hardware rsqrt, widened to f64 and refined once; arrays padded to multiples of 4 to drop tail code.
- **Intrinsics/unsafe:** both (Rust #9 even warns of UB in its unsafe block).
- **Gap:** same run Rust-best 1.75 s, Rust-safe 1.86 s, KS 2.21 s. KS must first catch Rust-safe.
- **KS path:** first compare KS vs Rust-safe asm to find the cause. Then under `@fast_math` lower 1/sqrt to rsqrt + one refinement automatically. Layout via the compiler or later `Simd[T, N]`. Note: an earlier f32 rsqrt trial was slower (0.677x), so diagnose first.

### 2. #8 matmul
- **Fastest:** BLAS libraries (BLIS, OpenBLAS). BLIS paper (https://www.cs.utexas.edu/~flame/pubs/sc13.pdf) reports ~76% of peak on 60-core Xeon Phi.
- **Technique:** pack blocks of A and B into contiguous buffers sized to half of L2/L3; innermost microkernel keeps an m_r x n_r block of C in registers and runs a single k loop; only the microkernel is per-CPU.
- **Intrinsics/unsafe:** microkernels are usually inline asm.
- **Gap:** our Rust-safe and KS use simple 64x64 blocking, so the BLAS gap is likely large (not measured on the laptop).
- **KS path:** compiler register tiling (unroll-and-jam) first, the most general. Packing copies data, so whether it fits the "same algorithm" rule is J's call. A BLAS-class std `matmul` kernel is possible for non-bench use.

### 3. #6 JSON
- **Fastest:** simdjson (https://arxiv.org/abs/1902.08318): GB/s per core, under a quarter of RapidJSON's instructions. In Rust, sonic-rs (https://github.com/cloudwego/sonic-rs) is 2.2-2.8x serde_json on direct struct parsing (their numbers).
- **Technique:** SIMD finds structural characters, whitespace and string ends in one pass; SIMD UTF-8 validation. sonic-rs parses straight into structs with no tape and one arena per document.
- **Gap:** KS 1.095x serde_json; sonic-rs level leaves >2x.
- **KS path:** standard library. Add structural-character scanning, whitespace skipping and string scanning next to SIMD UTF-8. The HTTP parser's SIMD scans (56b0c5a) can be reused.

### 4. #9 parallel sort
- **Fastest:** vqsort (https://arxiv.org/abs/2205.05982, Google Highway); inside ips4o (https://arxiv.org/abs/1705.02257) 1.59x geomean, up to 20x std sort; same code on 7 instruction sets and 4 platforms.
- **Technique:** vqsort vectorizes quicksort with SIMD sorting networks and SIMD partitioning. ips4o is a sample sort with branchless classification and block-wise in-place redistribution.
- **Gap:** KS ~1.0x. Our problem is top-byte radix + per-bucket sort; a vqsort-class in-bucket sort may gain a lot (unmeasured).
- **KS path:** std sort. AVX2 SIMD sort exists but is off by default. NEON support is required (J).

### 5. #3 fannkuch-redux
- **Fastest:** BG #1 C gcc #6 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/fannkuchredux-gcc-6.html) 2.14 s, C# naot #5 2.16 s; best Rust is Rust #6 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/fannkuchredux-rust-6.html) 3.81 s, our Rust-best.
- **Technique:** one permutation in a 16-byte register; prefix reversal with one byte shuffle (pshufb); next position via SIMD compare + bitmask; block start computed in factorial base.
- **Gap:** same run (n=12, 1t) Rust-best 12.3 s, KS 26.5 s: 2.15x, the largest of the 17.
- **KS path:** hard to do automatically. A shuffle op on `Simd[u8, 16]` allows idiomatic code; a compiler pattern lowering prefix reversal of fixed arrays to a shuffle is a candidate.

### 6. #2 spectral-norm
- **Fastest:** BG #1 C gcc #6 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/spectralnorm-gcc-6.html) 0.40 s; next C and Rust programs tie at 0.72 s (~1.8x behind).
- **Technique:** build A(i, j) four at a time with 32-bit integer math, convert to double; division via f32 reciprocal approx (rcp) + f64 refinement; 4x4 block kernel; padding.
- **Gap:** KS 1.6x Rust-safe and 1.23x faster than our Rust-best; C #6 likely still well ahead (not measured).
- **KS path:** under `@fast_math`, lower division to reciprocal approx + refinement; same framework as nbody rsqrt.

### 7. #4 k-nucleotide
- **Fastest:** BG #1 C++ g++ #2 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/knucleotide-gpp-2.html) 2.02 s; best Rust #7 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/knucleotide-rust-7.html) 2.57 s (1.27x).
- **Technique:** 2 bits per base, u32 key for k <= 16 else u64; keys updated by shift + mask; identity hash (GCC pb_ds cc_hash_table); k as a template parameter.
- **Gap:** KS 1.04x. Our Rust-safe already encodes bases, so the rest is likely table layout and hash function (to verify).
- **KS path:** std Map fast path for integer keys (identity or very cheap hash, open addressing); check whether k can be a comptime parameter today.

### 8. #14 Arc
- **Fastest:** biased reference counting (Choi PhD thesis ch. 4, https://core.ac.uk/download/186334775.pdf, in the Swift runtime).
- **Technique:** each object has an owner thread that updates its own counter without atomics; other threads use a second atomic counter.
- **Gap:** thesis reports >2x faster RC ops in the common case and 22.5% lower average client run time. Bench: KS 1.0x at 1t.
- **KS path:** runtime/std `Arc`; no conflict with the same-algorithm rule; general code benefits more than the contended bench.

### 9. #11 graph BFS
- **Fastest:** GAP suite reference (https://arxiv.org/abs/1508.03619, code README https://github.com/lushl9301/gapbs): direction-optimizing BFS.
- **Technique:** top-down for small frontiers, bottom-up (unvisited nodes look for a parent) for large ones.
- **Gap:** a different algorithm, not allowed in the bench. Headroom within level-synchronous BFS: no source found.
- **KS path:** bench n/a; future std graph library only. Bench is 0.97x, above the floor.

### 10. #5 fasta + reverse-complement
- **Fastest:** fasta Rust #7 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/fasta-rust-7.html) 0.78 s (tied BG #1); revcomp C gcc #7 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/revcomp-gcc-7.html) 0.44 s vs best Rust 0.55 s (1.25x).
- **Technique:** fasta counts the cumulative table with 16 SIMD compares at once and splits RNG and output across two threads; revcomp reverses 16 bytes with a shuffle and picks complements with two 16-entry tables.
- **Gap:** KS 0.99x.
- **KS path:** std `Bytes` SIMD reverse/translate. Thread count must match Rust-safe, so fasta's thread split doesn't affect the 1t verdict.

### 11. #7 mandelbrot
- **Fastest:** BG #1 C++ g++ #4 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/mandelbrot-gpp-4.html) 0.89 s; Rust #4 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/mandelbrot-rust-4.html) 0.95 s, our Rust-safe and Rust-best.
- **Technique:** 8 points at once; escape check every 5 iterations, stop only when all 8 escaped; skip the check when the previous pixel was inside the set.
- **Gap:** the best is only 1.07x Rust #4, so the 1.1 edge target means beating the best known.
- **KS path:** compiler `vector for`. Check batching is how the program is written; whether it stays within Rust-safe's algorithm needs a call.

### 12. #13 Mutex/Atomic
- **Fastest:** parking_lot (https://docs.rs/crate/parking_lot/latest/source/README.md): 1-byte Mutex, one atomic op uncontended, brief spin then park.
- **Rust std:** futex on Linux, SRW lock on Windows (https://github.com/rust-lang/rust/issues/93740); no clear benchmark gap to parking_lot.
- **Gap:** at 1t it is one atomic op; KS 1.0x.
- **KS path:** std `Mutex` as 1 byte + short spin; matters only at 6t; low rank since the verdict is 1t.

### 13. #12 aliasing
- Our own problem; Rust-best builds two disjoint `&mut` with unsafe. KS 1.04x, already faster than Rust-best at 1t via noalias. Nothing to do.

### 14. #10 binary-trees
- **Fastest:** BG #1 C++ g++ #7 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/binarytrees-gpp-7.html) 1.01 s; best Rust #5 (https://benchmarksgame-team.pages.debian.net/benchmarksgame/program/binarytrees-rust-5.html) 1.07 s.
- **Technique:** `std::pmr::monotonic_buffer_resource` bump allocation, freed per tree; nodes hold two child pointers only.
- **Gap:** KS 1.13-1.29x, already uses the same technique (region). Nothing to do.

### 15. #15 struct-buffers
- No external reference; our Rust-best (per-field slice split, 100% safe) is the reference and KS is already faster (1.14 s vs 1.18 s).

### 16. #16 particles
- Fastest is manual SoA; the ISPC perf guide (https://ispc.github.io/perfguide.html) recommends `soa<8>`, the same idea as KS `@soa`. KS 1.13x faster than manual-SoA Rust-best.

### 17. #17 float-reduce
- Fastest is our Rust-best (safe, 8 accumulators + `f64::mul_add`): multiple accumulators break the add dependency chain, plus FMA + SIMD. KS at 0.97x of Rust-best via `@fast_math` + `vector for`.

## Sources
- BG rankings: nbody, spectral-norm, fannkuch-redux, k-nucleotide, fasta, reverse-complement, mandelbrot, binary-trees under https://benchmarksgame-team.pages.debian.net/benchmarksgame/performance/
- Papers and projects linked in each section above.
- KS numbers: docs/BENCH.md and bench/results/results.csv as of commit 124d95f.
