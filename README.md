# KS-Lang

A native language whose only goal is runtime speed: beat Rust, measured as x-times Rust in the same run.

It uses the same LLVM backend as Rust. Its wins come from language rules that let the compiler prove what Rust can't: no aliasing anywhere (mutable value semantics), bounds checks removed by proof, `@soa` layout, guaranteed `vector for` / `par for`, opt-in `@fast_math` floats, guaranteed pipeline fusion, regions, and `panic=abort`.

**Status:** Stage 1 complete (native LLVM compiler, full primitives, structs/enums/tuples/arrays, mutable value semantics, monomorphized generics, traits with associated types & operator traits, `Option`/`Result`/`?`, multi-file modules, `Io`/`BlockingIo`, `@test`, diagnostics with `ksc explain`, and user guide). Ready to begin Stage 2.

### Documentation
- **[User Guide](docs/guide/README.md)** — 12 short, example-driven chapters (every example is verified by `cargo test -p ksc --test doc_examples`)
- **[Error Code Index](docs/errors.md)** — all compiler error codes (`E0001`–`E0022`, also available via `ksc explain <code>`)
- [docs/DESIGN.md](docs/DESIGN.md): goals, what "beat Rust" means, core decisions
- [docs/SPEC.md](docs/SPEC.md): syntax, naming rules, memory model
- [docs/DECISIONS.md](docs/DECISIONS.md): confirmed decision record
- [docs/ROADMAP.md](docs/ROADMAP.md): stages, gates, benchmark suite
- [docs/SETUP.md](docs/SETUP.md): dev environment
- [docs/HANDOFF.md](docs/HANDOFF.md): current state and next steps
- [AGENTS.md](AGENTS.md): working rules

```powershell
. .\scripts\devenv.ps1
cargo test -p ksc --test smoke
```

The compiler is `ksc`, and source files use the `.ks` extension.
