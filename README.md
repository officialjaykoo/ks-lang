# KS-Lang

A native language whose only goal is runtime speed: beat Rust, measured as x-times Rust in the same run.

It uses the same LLVM backend as Rust. Its wins come from language rules that let the compiler prove what Rust can't: no aliasing anywhere (mutable value semantics), bounds checks removed by proof, `@soa` layout, guaranteed `vector for` / `par for`, opt-in `@relaxed` floats, guaranteed pipeline fusion, regions, and `panic=abort`.

**Status:** stage 0. The toolchain works and the docs are drafted. There are no language features yet.

- [docs/DESIGN.md](docs/DESIGN.md): goals, what "beat Rust" means, core decisions
- [docs/SPEC.md](docs/SPEC.md): syntax, naming rules, memory model
- [docs/ROADMAP.md](docs/ROADMAP.md): stages, gates, benchmark suite
- [docs/SETUP.md](docs/SETUP.md): dev environment
- [docs/HANDOFF.md](docs/HANDOFF.md): current state and next steps
- [AGENTS.md](AGENTS.md): working rules

```powershell
. .\scripts\devenv.ps1
cargo test -p ksc --test smoke
```

The compiler is `ksc`, and source files use the `.ks` extension.
