// Tests of `check/decl/decls.ks`. `ksc test` takes only a file of the folder in which the `use` lines start.

use base.ids.FileId
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls.enter
use check.decl.decls.is_named
use check.decl.decls.PUB
use check.decl.decls.STD
use check.decl.decls.Target
use parse.files
use parse.loader
use parse.loader.Program
use parse.std_files
use parse.std_files.StdFile
use parse.tree.NodeKind
use parse.tree.NONE

@test
fn rows_and_targets() {
    var all = Names.new()
    var std = List[StdFile].new()
    let list = "pub type List { pub len: i64 }\nimpl List {\n    pub fn new() -> List { List(len: 0) }\n    fn grow(self) {}\n}\nextern \"C\" fn c()\n"
    std.push(StdFile(module: names.CORE, name: "core".to_string(), file: files.parse_file(list.to_string(), &all)))
    let (sync, _) = all.intern("sync ".as_bytes(), 0)
    let arc = "pub type Arc { pub count: i64 }\ntype Hidden { x: i64 }\nextern \"C\" fn c()\n"
    std.push(StdFile(module: sync, name: "sync".to_string(), file: files.parse_file(arc.to_string(), &all)))

    let root = "use a.f\nuse a\nuse std.sync\nuse std.sync.Arc\nuse std.sync.Hidden\ntrait T {\n    type Item\n    fn g(self)\n}\nfn after() {}\n"
    var modules = List[loader.Module].new()
    var uses = List[loader.UseTarget].new()
    uses.push(loader.UseTarget(module: 1, is_whole: false))
    uses.push(loader.UseTarget(module: 1, is_whole: true))
    for _ in 0..3usize { uses.push(loader.UseTarget(module: NONE, is_whole: false)) }
    modules.push(loader.Module(name: "m".to_string(), package: 0, path: "m.ks".to_string(), file: files.parse_file(root.to_string(), &all), uses: uses))
    let other = files.parse_file("extern \"C\" fn f()\npub extern \"C\" fn f()\n".to_string(), &all)
    modules.push(loader.Module(name: "a".to_string(), package: 0, path: "a.ks".to_string(), file: other, uses: List.new()))
    let program = Program(modules: modules, packages: List.new(), errors: List.new())
    let found = enter(std, program)

    // Std is in front: `List`, the impl, two members, `c`, `Arc`, `Hidden`, `c`.
    assert(found.rows.len() == 19 && found.files[checked FileId(n: 2)].first == RowId(n: 8))
    let (new, _) = all.intern("new ".as_bytes(), 0)
    assert(found.rows[checked RowId(n: 2)].name == new && found.rows[checked RowId(n: 2)].owner == RowId(n: 1) && found.rows[checked RowId(n: 2)].flags == PUB)
    assert(found.rows[checked RowId(n: 3)].owner == RowId(n: 1) && found.rows[checked RowId(n: 3)].flags == 0 && found.rows[checked RowId(n: 4)].owner == NO_ROW)
    // Members are found through their type and not by name; both `c` are there.
    let (c, _) = all.intern("c ".as_bytes(), 0)
    assert(found.first(STD, new) == NO_ROW && found.first(STD, c) == RowId(n: 4) && found.next_same(RowId(n: 4)) == RowId(n: 7) && found.next_same(RowId(n: 7)) == NO_ROW)
    // `Item` and `g` are of the trait, `after` is not.
    assert(found.rows[checked RowId(n: 14)].owner == RowId(n: 13) && found.rows[checked RowId(n: 15)].owner == RowId(n: 13) && found.rows[checked RowId(n: 16)].owner == NO_ROW)
    assert(found.part(RowId(n: 16)) == 8 && found.module(found.rows[checked RowId(n: 16)]) == ROOT)
    // The last `f` counts: it is public.
    assert(found.uses[checked 0] == Target.Row(RowId(n: 18)) && found.uses[checked 1] == Target.Module(ModuleId.of_program(1)))
    assert(found.uses[checked 2] == Target.StdModule(sync) && found.uses[checked 3] == Target.Row(RowId(n: 5)) && found.uses[checked 4] == Target.Nothing)
    let reports = found.reports(program, all)
    assert(reports.len() == 1 && reports[checked 0].0 == 0)
    assert(reports[checked 0].1.message.as_str() == "no item `Hidden` in module `std.sync`")
    match reports[checked 0].1.hint {
        Some(hint) => assert(hint.as_str() == "`std.sync` has `Arc`"),
        None => assert(false),
    }

    // The same rows for std in every program.
    let none = Program(modules: List.new(), packages: List.new(), errors: List.new())
    let alone = enter(std, none)
    assert(alone.rows.len() == 8)
    for i in alone.rows.ids() { assert(alone.rows[checked i].name == found.rows[checked i].name && alone.rows[checked i].file == found.rows[checked i].file) }
}

// All of std, with names that are there only once.
@test
fn all_of_std() {
    var all = Names.new()
    let std = std_files.load(BlockingIo.new(), "std", "windows", &all)
    let none = Program(modules: List.new(), packages: List.new(), errors: List.new())
    let found = enter(std, none)
    let (list, _) = all.intern("List ".as_bytes(), 0)
    assert(found.std_name(found.std_item(list)) == names.CORE)
    for id in found.rows.ids() {
        let row = found.rows[checked id]
        let is_item = is_named(row.kind) && row.owner == NO_ROW && row.kind != NodeKind.Use && row.kind != NodeKind.ExternFn
        if is_item && row.flags & PUB != 0 { assert(found.std_item(row.name) == id && found.item(STD, row.name) == id) }
    }
}
