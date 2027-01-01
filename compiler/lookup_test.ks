// Tests of `check/decl/lookup.ks`. `ksc test` takes only a file of the folder in which the `use` lines start.

use base.ids
use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.coherence
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.decl.lookup.find
use check.decl.lookup.Found
use check.decl.lookup.own
use check.ty.check_types.Kind
use parse.files
use parse.loader
use parse.std_files.StdFile

fn row_of(found: Result[Found, Fail]) -> RowId {
    match found {
        Ok(Found.One(method)) => method.row,
        Ok(Found.Several(method)) => method.of,
        _ => NO_ROW,
    }
}

@test
fn finds_in_order() {
    var all = Names.new()
    var std = List[StdFile].new()
    let core = "pub type Cell[T] { a: T }\nimpl[T] Cell[T] { pub fn get(self) {}\n pub fn set(self) {}\n fn own(self) {} }\npub trait Show { fn show(self)\n fn twice(self) {} }\nimpl[T] Show for Cell[T] { fn show(self) {} }\ntrait Quiet { fn hush(self) }\nimpl[T] Quiet for Cell[T] { fn hush(self) {} }\npub trait Drop { fn drop(inout self) }\n"
    std.push(StdFile(module: names.CORE, name: "core".to_string(), file: files.parse_file(core.to_string(), &all)))
    let text = "type P { a: Cell[i64] }\nimpl[T] Cell[T] { fn set(self) {} }\ntrait One { fn one(self)\n fn show(self) }\ntrait Two { fn one(self) }\nimpl One for P { fn one(self) {}\n fn show(self) {} }\nimpl Two for P { fn one(self) {} }\nimpl Show for P { fn show(self) {} }\nimpl[T] Two for Cell[T] { fn one(self) {} }\nfn f[T: Two](a: T) {}\n"
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "m".to_string(), package: 0, path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let program = loader.Program(modules: modules, packages: List.new(), errors: List.new())
    let found = decls.enter(std, program)
    let s = Sources(std: std, program: program)
    var h = Heads.new(move found)
    let _ = coherence.check(&h, s)
    let row = fn(h: Heads, name: Str, after: RowId) -> RowId {
        // The first one with this name behind a row.
        for id in ids.rows(after.plus(1), h.decls.end()) { if all.name(h.decls.rows[checked id].name) == name { return id } }
        NO_ROW
    }
    let p = row(h, "P", RowId(n: 0))
    assert(h.ask(s, p) == State.Right)
    let cell = h.of(p)[checked 0]
    h.pool.start()
    let p_type = h.pool.end_row(Kind.Declared, p)
    let id = fn(name: Str) -> u32 => h.decls.rows[checked row(h, name, RowId(n: 0))].name
    let (get, set, own, show, twice, hush, one) = (id("get"), id("set"), id("own"), id("show"), id("twice"), id("hush"), id("one"))

    // That of the program, and std only its own.
    assert(row_of(find(h, s, ROOT, cell, get)) == row(h, "get", RowId(n: 0)) && row_of(find(h, s, ROOT, cell, set)) == row(h, "set", p))
    assert(row_of(find(h, s, STD, cell, set)) == row(h, "set", RowId(n: 0)) && row_of(find(h, s, STD, cell, one)) == NO_ROW)
    // A private one is found, for its error, but not a private trait of std.
    assert(row_of(find(h, s, ROOT, cell, own)) == row(h, "own", RowId(n: 0)) && row_of(find(h, s, ROOT, cell, hush)) == NO_ROW)
    assert(row_of(find(h, s, STD, cell, hush)) != NO_ROW && row_of(find(h, s, ROOT, cell, twice)) == row(h, "twice", RowId(n: 0)))
    // Two traits of the program, and one that comes before that of std.
    let first = row(h, "One", RowId(n: 0))
    assert(row_of(find(h, s, ROOT, p_type, one)) == first && row_of(find(h, s, ROOT, p_type, show)) == h.method_of(h.impls.of_trait(first, p.n), show))
    // A type parameter has only its bounds.
    let f = row(h, "f", RowId(n: 0))
    let param = h.pool.param(f, 0)
    assert(row_of(find(h, s, ROOT, param, one)) == h.method_of(row(h, "Two", RowId(n: 0)), one) && row_of(find(h, s, ROOT, param, show)) == NO_ROW)
}
