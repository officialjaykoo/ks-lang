// Tests of `check/decls.ks`. `ksc test` takes only a file of the folder in which the `use` lines start.

use base.names
use base.names.Names
use check.decls.enter
use check.decls.is_named
use check.decls.PUB
use check.decls.STD
use check.decls.Target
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
    assert(found.rows.len() == 19 && found.files[checked 2].first == 8)
    let (new, _) = all.intern("new ".as_bytes(), 0)
    assert(found.rows[checked 2].name == new && found.rows[checked 2].owner == 1 && found.rows[checked 2].flags == PUB)
    assert(found.rows[checked 3].owner == 1 && found.rows[checked 3].flags == 0 && found.rows[checked 4].owner == NONE)
    // Members are found through their type and not by name; both `c` are there.
    let (c, _) = all.intern("c ".as_bytes(), 0)
    assert(found.first(STD, new) == NONE && found.first(STD, c) == 4 && found.next_same(4) == 7 && found.next_same(7) == NONE)
    // `Item` and `g` are of the trait, `after` is not.
    assert(found.rows[checked 14].owner == 13 && found.rows[checked 15].owner == 13 && found.rows[checked 16].owner == NONE)
    assert(found.part(16) == 8 && found.module(found.rows[checked 16]) == 1)
    // The last `f` counts: it is public.
    assert(found.uses[checked 0] == Target.Row(18) && found.uses[checked 1] == Target.Module(2))
    assert(found.uses[checked 2] == Target.StdModule(sync) && found.uses[checked 3] == Target.Row(5) && found.uses[checked 4] == Target.Nothing)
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
    for i in 0..8usize { assert(alone.rows[checked i].name == found.rows[checked i].name && alone.rows[checked i].file == found.rows[checked i].file) }
}

// All of std, with names that are there only once.
@test
fn all_of_std() {
    var all = Names.new()
    let std = std_files.load(BlockingIo.new(), "crates/ks_sema/src/std", "windows", &all)
    let none = Program(modules: List.new(), packages: List.new(), errors: List.new())
    let found = enter(std, none)
    let (list, _) = all.intern("List ".as_bytes(), 0)
    assert(found.std_name(found.std_item(list)) == names.CORE)
    for (i, row) in found.rows.iter().enumerate() {
        let is_item = is_named(row.kind) && row.owner == NONE && row.kind != NodeKind.Use && row.kind != NodeKind.ExternFn
        if is_item && row.flags & PUB != 0 { assert(found.std_item(row.name) == i.wrapping_to_u32() && found.item(STD, row.name) == i.wrapping_to_u32()) }
    }
}
