// Tests of `check/lookup.ks`. `ksc test` takes only a file of the folder in which the `use` lines start.

use base.names
use base.names.Names
use check.coherence
use check.decls
use check.decls.STD
use check.heads.Fail
use check.heads.Heads
use check.heads.Sources
use check.heads.State
use check.lookup.find
use check.lookup.Found
use check.lookup.own
use check.types.Kind
use parse.files
use parse.loader
use parse.std_files.StdFile
use parse.tree.NONE

fn row_of(found: Result[Found, Fail]) -> u32 {
    match found {
        Ok(Found.One(method)) => method.row,
        Ok(Found.Several(method)) => method.of,
        _ => NONE,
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
    let row = fn(h: Heads, name: Str, after: u32) -> u32 {
        // The first one with this name behind a row.
        for id in after + 1..h.decls.rows.len().wrapping_to_u32() { if all.name(h.decls.rows[checked id.to_usize()].name) == name { return id } }
        NONE
    }
    let p = row(h, "P", 0)
    assert(h.ask(s, p) == State.Right)
    let cell = h.of(p)[checked 0]
    h.pool.start()
    let p_type = h.pool.end(Kind.Declared, p)
    let id = fn(name: Str) -> u32 => h.decls.rows[checked row(h, name, 0).to_usize()].name
    let (get, set, own, show, twice, hush, one) = (id("get"), id("set"), id("own"), id("show"), id("twice"), id("hush"), id("one"))

    // That of the program, and std only its own.
    assert(row_of(find(h, s, 1, cell, get)) == row(h, "get", 0) && row_of(find(h, s, 1, cell, set)) == row(h, "set", p))
    assert(row_of(find(h, s, STD, cell, set)) == row(h, "set", 0) && row_of(find(h, s, STD, cell, one)) == NONE)
    // A private one is found, for its error, but not a private trait of std.
    assert(row_of(find(h, s, 1, cell, own)) == row(h, "own", 0) && row_of(find(h, s, 1, cell, hush)) == NONE)
    assert(row_of(find(h, s, STD, cell, hush)) != NONE && row_of(find(h, s, 1, cell, twice)) == row(h, "twice", 0))
    // Two traits of the program, and one that comes before that of std.
    let first = row(h, "One", 0)
    assert(row_of(find(h, s, 1, p_type, one)) == first && row_of(find(h, s, 1, p_type, show)) == h.method_of(h.impls.of_trait(first, p), show))
    // A type parameter has only its bounds.
    let f = row(h, "f", 0)
    let param = h.pool.pair(Kind.Param, f, 0)
    assert(row_of(find(h, s, 1, param, one)) == h.method_of(row(h, "Two", 0), one) && row_of(find(h, s, 1, param, show)) == NONE)
}
