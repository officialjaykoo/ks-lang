# Handoff

Each session rewrites "Current state" and "Next steps" and appends one entry to "Session log". Newest entries go first.

## Current state (2026-12-17)

- **Stage 0, partly done.** The repo, docs (draft v0) and toolchain are done. The benchmark harness and allocator choice are not started.
- `ksc` has no language features. `ksc version` prints the LLVM version. `ksc smoke -o x.exe [--emit-llvm]` builds a fixed module through LLVM 23.1.8, runs O3, emits an object, and links a native exe that prints `5050`.
- Only test: `cargo test -p ksc --test smoke` (passes).
- `docs/SPEC.md` is updated with J's spec decisions (primitive types, `Array[T, N]`, tuples, `Slice[T]`/`SliceMut[T]`/`Str` second-class rules, method receivers, `Drop`, `defer`/`errdefer`, and stage 2 FFI). Strings, async (`io: Io`, `task_group`, Io names, backends) and closures are decided; only benchmark-decided details and a few syntax proposals remain.
- Toolchain: Rust 1.99.1 `x86_64-pc-windows-gnu`, LLVM/clang/lld 23.1.8 from MSYS2 MINGW64 at `C:\msys64`, inkwell 0.11 (`llvm23-1-force-static`), hyperfine 2.0.0. See `docs/SETUP.md`.

## Next steps

1. **Benchmark harness (stage 0 gate).** Create `bench/` per ROADMAP "Harness design". Write Rust safe, Rust fast and C versions of the stage 1 benchmarks first (n-body, spectral-norm, mandelbrot, fannkuch-redux, matmul, sieve), then the rest of the suite. Build the interleaved runner and its report. Use Tree Borrows (PLDI 2025, SPEC §12) as the criterion for picking extra problems where Rust cannot apply `noalias`.
2. Allocator benchmark: mimalloc vs. the system allocator, using binary-trees and the hashmap benchmark in Rust and C.
3. Stage 1 front end: `ks_syntax` (lexer with the newline rule, LL(1) parser, AST), then `ks_sema`, then lowering to LLVM through `ks_codegen`. Get J's answers on the SPEC proposals first, since they shape the parser.
4. Later polish: a fully static `ksc.exe` (no MSYS2 DLLs at runtime), and an embedded lld instead of the `clang` link driver.

## Open questions for J

1. **Gate baseline.** Do gates compare against idiomatic safe Rust or the fastest known Rust? Proposal: gate on safe Rust and always report both.
2. **Data-parallel group.** Which benchmarks count toward the ≥ 1.20× target? Proposal: spectral-norm, mandelbrot, matmul, SoA particles, histogram/prefix sum, parallel reduce/sort (ROADMAP table).
3. **SPEC proposals:** `//` comments only; the Go-style newline rule; construction with `Point(x: 1.0, y: 2.0)`; the postfix `[...]` disambiguated by name resolution; numeric conversions as `to_f64()` / `try_to_i32()`; the keyword list.
4. **License** for the public repo (none chosen; MIT OR Apache-2.0 would match Rust).
5. **Regression threshold** for flagging: proposal 3%.

The string API, async syntax and closure syntax were decided in spec rev 22.

## Known issues

- `ksc.exe` loads MSYS2 DLLs (`libstdc++-6`, `libffi-8`, `libz-1`, `libzstd`, `libwinpthread-1`), so it must run inside the dev env.
- MSYS2's `llvm-config` omits `-lffi` for static links; `crates/ks_codegen/build.rs` works around it.
- The user PATH contains the Android NDK clang and a WinLibs UCRT gcc. Always use `scripts/devenv.*` so MSYS2 tools win.

## Session log

### 2026-12-17: spec decisions (types, slices, receivers, Drop, defer/errdefer, FFI)
- Updated `docs/SPEC.md` with confirmed decisions: `i32` in closure examples (no `Int`); lowercase `Copy` primitive types (`i8`–`i128`, `u8`–`u128`, `isize`/`usize`, `f32`/`f64` with `@relaxed`, `bool`, `char`, `()`), `Array[T, N]`, tuples `(A, B)`, and literal defaults (`i64`, `f64`); second-class `Slice[T]`, `SliceMut[T]`, and `Str` (struct fields use `String`); method receiver conventions (`self`, `inout self`, `sink self`) and `list.push(x)` without `&`; `Drop` destructors (reverse declaration order, not `Copy`); `defer` and `errdefer` semantics; stage 2 FFI (`extern "C" fn` inside `unsafe`, `@export("name")`).
- Removed the `defer` open question from `docs/HANDOFF.md` and updated remaining proposals.
- Added `GEMINI.md` at the repo root directing Gemini to follow `AGENTS.md`.

### 2026-12-17: spec sync to rev 22
- Synced `docs/SPEC.md` to the owner's spec doc rev 22, read directly: memory items 12 (structured concurrency), 13 (regions and parallelism) and 15 (cache layout, stage 3); new sections §9 Async (with Io names and backends), §10 Strings, §11 Closures and §12 Research references; §13 lists the remaining benchmark-decided details. The region example now follows the source (`Tree.new() in r`). Closure examples use `i32` where the source writes `Int`.
- Fixed contradictions: DESIGN async row; ROADMAP stages 1, 2, 3 and 5 (Io backends, SSO and cache-layout benchmarks, WasiIo); AGENTS.md (open items are closed).
- Extended `.gitignore`.

### 2026-12-17: stage 0 setup
- Created the repo (`git init`, public GitHub `officialjaykoo/ks-lang`), a Cargo workspace with `crates/ksc` (CLI) and `crates/ks_codegen` (LLVM via inkwell), plus `scripts/devenv.{ps1,sh}`.
- Wrote DESIGN, SPEC, ROADMAP, SETUP, HANDOFF and AGENTS from the owner's two Korean docs and decision list.
- Chose LLVM 23.1 because it is current and matches rustc 1.99's LLVM 23.1.1. Chose inkwell 0.11 for typed builders and LLVM 23 support, with llvm-sys as the escape hatch. Chose MSYS2 MINGW64 because it needs no admin and uses the same msvcrt CRT as Rust's GNU target.
- Installed MSYS2 (2026-12-16 base, checksum verified) with llvm, clang, lld and gcc; installed hyperfine via winget (user scope).
- The smoke test passes.
