# Working Rules for Pado Sessions

These rules apply to every coding session (human or agent) in this repository.

## Scope
- Work only in this repository. Pado is unrelated to marmot: do not read, modify, or reuse code from `C:\marmot` or any marmot repository.
- One session per folder. Do not send messages to other running sessions.

## Port, don't invent
- This holds for every package, std feature and algorithm, also in the package repositories (C:\pado-json, C:\pado-http, C:\pado-regex, C:\pado-sqlite and later ones).
- Before writing code, find the best existing implementations in any language: one that is proven correct, with its tests, and the fastest one. Read their source, not only their docs.
- Port their logic, edge cases and tests to Pado. Write something of your own only where no good source exists, or where a measurement shows that ours is faster.
- Choose ONE main source per part and translate it function by function with its tests, same names, same order. A second source only for speed, after the translated tests pass. A header that says `ported from` above new code is not a port.
- Check the licence first. Keep the notice in THIRD_PARTY.md, and do not copy from sources whose licence does not fit MIT.
- The report names the source used for each part. If the sources are not on the laptop, stop and ask for them instead of writing from memory.

## Which compiler
- `compiler/` is the compiler, written in Pado.
- `compiler/` is built by the last Pado compiler (`python bench/code/run.py build`), and everything is tested with the Pado compiler only.
- The release that `SEED` in `bench/code/run.py` names has to be able to build `main`: a machine without a Pado compiler starts with it. When `compiler/` or std needs something newer, `SEED` moves to a newer release, or a commit in between is added as a step.
- Std is in `std/`, and the test suite in `tests/`. Std and `compiler/` may use what `SEED` can, or the last commit in `STEPS` of the same file.
- Backend: LLVM 23.1. Never add Cranelift.
- What depends on the CPU or the system is in one place: `compiler/code/target.pa`, `compiler/driver/system_*.pa`, and files of std with the ending `_windows`, `_posix` or `_linux`.

## Before you start
1. Read `docs/HANDOFF.md`: where the project stands, what comes next, open questions, known issues. Then what you need:
   - `docs/SPEC.md` — the language
   - `docs/DESIGN.md` — goals, main decisions, architecture, what was taken from where
   - `docs/design/pado-compiler.md` — the folders of `compiler/`, how to build and test it; next to it `pado-sema.md`, `pado-mir.md` and `pado-codegen.md`
   - `docs/SCOPE.md` — Pado next to Rust, and what is planned
   - `docs/BENCH.md` — how speed is measured, the numbers, gates
   - `docs/DECISIONS.md` — what was decided, and when a decision can be reopened
   - `docs/SETUP.md` — the toolchain on Windows and Linux
   - `docs/TESTS.md` — how to run the tests, and what each one covers
   - `docs/guide/`, `docs/errors/` — for users, and built into `pado`
2. On Windows, set up the shell with `. .\scripts\devenv.ps1` (PowerShell) or `. scripts/devenv.sh` (Git Bash).
3. Research references yourself before designing a feature: rustc, LLVM, Hylo, Zig, Mojo, ISPC, Futhark, Benchmarks Game. Record what you took in DESIGN §8.

## Decisions
- What `docs/SPEC.md`, `docs/DESIGN.md` and `docs/DECISIONS.md` say is decided is fixed. Only J changes it, by the rule in `docs/DECISIONS.md`: a benchmark in `docs/BENCH.md` shows that it costs speed, with numbers from the same run, or it makes a feature in `docs/SCOPE.md` impossible.
- The language is frozen. A change of a rule needs J.
- Mark anything you invent as *proposal* in the docs and list it in HANDOFF under "Open questions for J". The same goes for a place where code and SPEC disagree.
- You choose libraries and code layout. Write down why, next to the code or in DESIGN.

## Performance
- The only goal is runtime speed. Every performance claim is a ratio, **x-times Rust** (`rust_safe_time / pado_time`), measured in the same run as Rust (`Rust-safe` for gates, `Rust-best` as reference), following `docs/BENCH.md`. A comparison of the two compilers says so: it is not one with Rust programs.
- **Never report a slowdown silently.** Name every benchmark below 1.0× and every regression.
- If the compiler cannot prove something the language promises (vectorization, disjointness, region escape), it emits a compile error, never a silent fallback.
- Gates are targets, not blockers: if one is missed, write the result and the likely cause in `docs/BENCH.md` §6 and go on.

## Code
- The binary is `pado`, and source files use `.pa`.
- Std and user-facing names follow the naming rules in SPEC §5.
- Everything in the repository is in English: code, comments, docs, commit messages. Agents reply to the user in English too.
- Before you write a small helper, search whether one that does the same exists.

## Tests and CI
- Run only the tests that your change touches: `docs/TESTS.md`.
- After a change of `compiler/` or std, build the Pado compiler and let it build itself (`python bench/code/run.py build`, then `itself`).
- Do not check or wait for CI; J watches CI.

## End of session
- There is no log of sessions. What was done and why goes into the commit message.
- If the state, the next steps, a question or a known issue changed, change `docs/HANDOFF.md`. Overwrite; it must not grow. If you changed what another doc says, change that doc in the same commit.
- Leave no scratch files. Commit with a clear message and push to `origin main` (https://github.com/officialjaykoo/pado-lang).
- If you cannot run shell commands (`cargo`, `git`), finish the file edits and end your report with the exact PowerShell commands the owner should run in `C:\pado-lang` (related tests, `git add` with explicit paths, `git commit`, `git push`).
