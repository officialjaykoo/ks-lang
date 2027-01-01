// Tests of `check/decl/heads.ks`. `ksc test` takes only a file of the folder in which the `use` lines start.

use base.ids.RowId
use base.names
use base.names.Names
use check.ty.abilities.Answer
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files
use parse.loader
use parse.loader.Program
use parse.std_files.StdFile

@test
fn results_when_asked() {
    var all = Names.new()
    var std = List[StdFile].new()
    let core = "pub type Pair[A, B] { a: A, b: B }\npub type Other { a: i64 }\n"
    std.push(StdFile(module: names.CORE, name: "core".to_string(), file: files.parse_file(core.to_string(), &all)))
    let text = "type P[T] { x: Both[T, i64], y: Both[T, i64] }\nfn f(p: P[u8]) -> bool { true }\nfn g(n: Gone) {}\nfn h[T](p: P[T], n: Gone) {}\ntype Both[A, B] { a: A, b: B }\n"
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "m".to_string(), package: 0, path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let program = Program(modules: modules, packages: List.new(), errors: List.new())
    let found = decls.enter(std, program)
    let sources = Sources(std: std, program: program)
    var heads = Heads.new(move found)

    // The rows are `Pair`, `Other`, `P`, `f`, `g`, `h`, `Both`. Only what is reached has a result.
    assert(heads.ask(sources, RowId(n: 3)) == State.Right)
    assert(heads.state(RowId(n: 0)) == State.New && heads.state(RowId(n: 1)) == State.New && heads.state(RowId(n: 4)) == State.New)
    let f = (heads.of(RowId(n: 3))[checked 0], heads.of(RowId(n: 3))[checked 1])
    assert(f.0 == check_types.BOOL && heads.pool.item(f.1).kind == Kind.Declared && heads.pool.item(f.1).a == 2)

    // The fields of `P` have its parameter, and equal types are one.
    assert(heads.state(RowId(n: 2)) == State.Right)
    let field = heads.of(RowId(n: 2))[checked 0]
    assert(field == heads.of(RowId(n: 2))[checked 1] && heads.has_param(field))
    match heads.replaced(sources, field, f.1) {
        Some(ty) => {
            assert(!heads.has_param(ty) && heads.pool.list(heads.pool.item(ty))[checked 0] == check_types.U8)
            // Made once: nothing is added the second time.
            let (count, lists) = (heads.pool.len(), heads.lists.len())
            assert(heads.replaced(sources, field, f.1).unwrap_or(check_types.ERROR) == ty)
            assert(heads.ask(sources, RowId(n: 3)) == State.Right && heads.ask(sources, RowId(n: 2)) == heads.state(RowId(n: 2)))
            assert(heads.pool.len() == count && heads.lists.len() == lists)
        }
        None => assert(false),
    }

    // An error is there once, and that of a head with parameters is left to the bodies.
    heads.check(sources, all)
    let _ = heads.ask(sources, RowId(n: 4))
    let _ = heads.ask(sources, RowId(n: 5))
    assert(heads.state(RowId(n: 4)) == State.Wrong && heads.state(RowId(n: 5)) != State.Right && heads.state(RowId(n: 1)) == State.New)
    let reports = heads.reports(sources, all, List.new(), List.new())
    assert(reports.len() == 1 && reports[checked 0].1.message.as_str() == "unknown type `Gone`")
}

// What is known of `Copy` and drops without the impls.
@test
fn copies_and_drops() {
    var all = Names.new()
    var std = List[StdFile].new()
    std.push(StdFile(module: names.CORE, name: "core".to_string(), file: files.parse_file("pub type Cell[T] { a: T }\n".to_string(), &all)))
    let text = "type P { a: i64 }\n@derive(Copy)\ntype Q[T] { a: T }\ntype All {\n    a: (i64, Str)\n    b: P\n    c: Q[i64]\n    d: Q[P]\n    e: (i64, P)\n    f: Cell[P]\n    g: Array[P, 2]\n    h: *P\n}\n"
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "m".to_string(), package: 0, path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let program = Program(modules: modules, packages: List.new(), errors: List.new())
    let found = decls.enter(std, program)
    let sources = Sources(std: std, program: program)
    var heads = Heads.new(move found)
    assert(heads.ask(sources, RowId(n: 3)) == State.Right)

    // `P` has no `@derive(Copy)`, and all that holds one is not `Copy`. No type has an own `Drop`.
    let copies = [Answer.Yes, Answer.No, Answer.Yes, Answer.No, Answer.No, Answer.No, Answer.No, Answer.Yes]
    let drops = [Answer.No, Answer.No, Answer.No, Answer.No, Answer.No, Answer.No, Answer.No, Answer.No]
    assert(heads.of(RowId(n: 3)).len() == 8)
    let count = heads.pool.len()
    for i in 0..8usize {
        let ty = heads.of(RowId(n: 3))[checked i]
        assert(heads.is_copy(sources, ty) == copies[i] && heads.needs_drop(sources, ty) == drops[i])
    }
    // All of them were made with `All`.
    assert(heads.pool.len() == count)
}

// With so many rows, what is known of each is noted first. An impl has type arguments where a function has parameters.
@test
fn many_rows() {
    var all = Names.new()
    var many = "pub type E { a: i64 }\n".to_string()
    for i in 0..1000 { many.write_format(f"fn g{i}(x: i64) -> i64 {{ x }}\n") }
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "far".to_string(), package: 0, path: "far.ks".to_string(), file: files.parse_file(move many, &all), uses: List.new()))
    // The name `last` has a number above that of all nodes in its file.
    let text = "type P[T] { a: T }\nimpl P[last.E] { fn go(self) {} }\n"
    modules.push(loader.Module(name: "m".to_string(), package: 0, path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let program = Program(modules: modules, packages: List.new(), errors: List.new())
    let sources = Sources(std: List.new(), program: program)
    var heads = Heads.new(decls.enter(List.new(), sources.program))
    heads.start(sources, all)
    // `E` and all functions of the first file, and `P` in front of the impl.
    assert(heads.own_params(sources, RowId(n: 1002)) == (0, 0))
}
