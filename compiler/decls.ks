// The declarations of a program: one row for each part of all its files, those of std too, and a lookup by module and
// name. It checks what needs only names: names declared twice or not allowed, and what `use` lines bring in.
//
// The number of a row is the first of its file plus the number of its part, and types have it in them. Std comes
// first, so its rows are the same in all programs. `File.parse_part` keeps the parts, and so the rows.
//
// The checks run in the order of Rust, because a name with an error hides the later errors that name it: first each
// declaration alone, in all modules; then for each module the names that come in twice, and what its `use` lines find.

use errors.Code
use errors.Report
use files
use files.File
use lexer.Span
use loader
use loader.Program
use names
use names.Names
use std_files
use std_files.StdFile
use tree
use tree.NodeKind
use tree.NONE

// Bits of `Row.flags`.
pub comptime let PUB: u32 = 1
// It has an error, so nothing finds it.
pub comptime let WRONG: u32 = 2
// It has an error that is shown, and gets no second one.
comptime let REPORTED: u32 = 4

@derive(Copy)
pub type Row {
    pub kind: NodeKind,
    pub flags: u32,
    // For an impl that of its target, for a `use` line the one it brings in, for a `comptime` block none.
    pub name: u32,
    pub file: u32,
    // Of a member: the row of its impl or trait. Of a `use` line: its place in `Decls.uses`. Else `NONE`.
    pub owner: u32,
    // The next one with this name in this module, or `NONE`.
    next: u32,
}

// The rows of one file.
@derive(Copy)
pub type FileRows {
    // `STD`, or one more than its number in `Program.modules`.
    pub module: u32,
    // Its module in std, as `sync`, or no name.
    pub std_name: u32,
    pub first: u32,
}

// All of std is one module: its files need no `use` for each other, and no two have the same public name.
pub comptime let STD: u32 = 0

// What a `use` line brings in.
@derive(Copy, Eq, Show)
pub enum Target {
    // There is an error.
    Nothing,
    Row(u32),
    Module(u32),
    // The module of std with this name.
    StdModule(u32),
}

@derive(Copy, Eq, Show)
enum ErrorKind {
    UselessPub,
    BuiltIn,
    // A built-in type of a later version.
    Later,
    // `Some`, `None`, `Ok` or `Err`.
    Variant,
    // `other` is the one before it, of the same kind.
    Duplicate,
    SameUse,
    // The name is brought in by the line `other` too, or declared by `other`.
    TwoUses,
    UseAndItem,
    TwoItems,
    // `other` is private.
    Private,
    NoItem,
    // `use std`, and `use std.core.x`.
    OnlyStd,
    Core,
    // `other` is the row in std that has the name, or `NONE`.
    NoStdModule,
    NoStdItem,
    AlwaysThere,
}

@derive(Copy)
type DeclError {
    kind: ErrorKind,
    row: u32,
    other: u32,
}

pub type Decls {
    pub rows: List[Row],
    pub files: List[FileRows],
    // For each `use` line, in order.
    pub uses: List[Target],
    // The first row of each name in each module, or `NONE`; a power of two, at most half of them full.
    slots: List[u32],
    // Rows whose name was there before, with the last row that has it.
    again: List[(u32, u32)],
    errors: List[DeclError],
    // The names of rows with an error.
    broken: Set[u32],
}

fn is_named(kind: NodeKind) -> bool {
    kind != NodeKind.Impl && kind != NodeKind.ComptimeBlock
}

// Kinds with the same number share their names.
fn space_of(kind: NodeKind) -> u32 {
    match kind {
        NodeKind.Type => 0,
        NodeKind.Enum => 0,
        NodeKind.Trait => 1,
        NodeKind.Fn => 2,
        NodeKind.ExternFn => 2,
        NodeKind.ComptimeLet => 3,
        _ => 4,
    }
}

fn check_name(kind: NodeKind, name: u32) -> Option[ErrorKind] {
    if kind == NodeKind.Use { return None }
    if name >= names.SOME && name <= names.ERR { return Some(ErrorKind.Variant) }
    if kind == NodeKind.ExternFn { return None }
    if name >= names.F16 && name <= names.U256 { return Some(ErrorKind.Later) }
    let is_built_in = names.is_primitive(name) || (name >= names.SLICE && name <= names.STR_TYPE) || name == names.SELF_TYPE
    if is_built_in { Some(ErrorKind.BuiltIn) } else { None }
}

// Enters std and all modules of a program without errors of the loader, and checks them.
pub fn enter(std: List[StdFile], program: Program) -> Decls {
    var parts = 0usize
    for f in std { parts += f.file.tree.parts.len() }
    for m in program.modules { parts += m.file.tree.parts.len() }
    var size = 16usize
    while size < parts * 2 { size *= 2 }
    var all = Decls(
        rows: List[Row].with_capacity(parts),
        files: List[FileRows].with_capacity(std.len() + program.modules.len()),
        uses: List.new(),
        slots: List[u32].filled(size, NONE),
        again: List.new(),
        errors: List.new(),
        broken: Set.new(),
    )
    for f in std { all.enter_file(f.file, STD, f.module) }
    let std_uses = all.uses.len()
    for (i, m) in program.modules.iter().enumerate() { all.enter_file(m.file, i.wrapping_to_u32() + 1, names.NO_NAME) }
    all.check_modules(program, std_uses)
    all.errors.sort_by_key(fn(e) => e.row)
    all
}

impl Decls {
    pub fn module(self, row: Row) -> u32 {
        self.files[checked row.file.to_usize()].module
    }

    // The number of its part in its file.
    pub fn part(self, id: u32) -> usize {
        let row = self.rows[checked id.to_usize()]
        (id - self.files[checked row.file.to_usize()].first).to_usize()
    }

    // The slot of a name in a module: the one that has it, or an empty one.
    fn slot(self, module: u32, name: u32) -> usize {
        let mask = self.slots.len() - 1
        var i = names.mix_all(name.to_u64(), module.to_u64()).wrapping_to_usize() & mask
        loop {
            let id = self.slots[checked i]
            if id == NONE { return i }
            let row = self.rows[checked id.to_usize()]
            if row.name == name && self.module(row) == module { return i }
            i = (i + 1) & mask
        }
    }

    // The first row with this name in the module, or `NONE`. `next_same` gives the others. It has `use` lines and rows
    // that are wrong too.
    pub fn first(self, module: u32, name: u32) -> u32 {
        self.slots[checked self.slot(module, name)]
    }

    pub fn next_same(self, id: u32) -> u32 {
        self.rows[checked id.to_usize()].next
    }

    // The item that `module` declares with this name, or `NONE`.
    pub fn item(self, module: u32, name: u32) -> u32 {
        var found = NONE
        var id = self.first(module, name)
        while id != NONE {
            let row = self.rows[checked id.to_usize()]
            if row.kind != NodeKind.Use && row.flags & WRONG == 0 {
                // There are two only after an error, or if a C function is declared again: the last one counts.
                if found == NONE || space_of(row.kind) <= space_of(self.rows[checked found.to_usize()].kind) { found = id }
            }
            id = row.next
        }
        found
    }

    // The public item of std with this name, or `NONE`.
    pub fn std_item(self, name: u32) -> u32 {
        var id = self.first(STD, name)
        while id != NONE {
            let row = self.rows[checked id.to_usize()]
            if row.kind != NodeKind.Use && row.flags & PUB != 0 { return id }
            id = row.next
        }
        NONE
    }

    fn std_name(self, id: u32) -> u32 {
        self.files[checked self.rows[checked id.to_usize()].file.to_usize()].std_name
    }

    fn enter_file(inout self, file: File, module: u32, std_name: u32) {
        let which = self.files.len().wrapping_to_u32()
        let first = self.rows.len().wrapping_to_u32()
        self.files.push(FileRows(module: module, std_name: std_name, first: first))
        var owner = NONE
        var members = 0u32
        for part in file.tree.parts {
            let id = self.rows.len().wrapping_to_u32()
            let root = file.tree.node(part, part.node_count - 1)
            if members > 0 {
                members -= 1
                let is_pub = root.kind == NodeKind.Fn && file.tree.number(part, root.b) & tree.PUB != 0
                self.rows.push(Row(kind: root.kind, flags: if is_pub { PUB } else { 0 }, name: root.a, file: which, owner: owner, next: NONE))
                let is_broken = self.rows[checked owner.to_usize()].flags & WRONG != 0
                if is_broken && root.kind == NodeKind.Fn { let _ = self.broken.insert(root.a) }
                continue
            }
            let decl = file.tree.node(part, root.a)
            let is_pub = file.tree.number(part, root.b) != 0
            var row = Row(kind: decl.kind, flags: if is_pub { PUB } else { 0 }, name: decl.a, file: which, owner: NONE, next: NONE)
            if decl.kind == NodeKind.Use {
                row.name = file.tree.number(part, decl.a + decl.b - 1)
                row.owner = self.uses.len().wrapping_to_u32()
                self.uses.push(Target.Nothing)
                // The checks of attributes come later; until then, take the line for a wrong one.
                if file.tree.number(part, root.b + 1) > 0 { let _ = self.broken.insert(row.name) }
            }
            if decl.kind == NodeKind.ComptimeBlock { row.name = names.NO_NAME }
            self.rows.push(row.copy())
            if part.members > 0 {
                owner = id
                members = part.members
            }
            let is_checked = module != STD
            if is_checked && is_pub && (decl.kind == NodeKind.Use || !is_named(decl.kind)) {
                self.fail(ErrorKind.UselessPub, id, NONE)
                if decl.kind == NodeKind.Impl {
                    if !names.is_primitive(row.name) { let _ = self.broken.insert(row.name) }
                    let trait_name = file.tree.number(part, decl.b + 1)
                    if trait_name != names.NO_NAME { let _ = self.broken.insert(trait_name) }
                }
            }
            if is_named(decl.kind) { self.enter_name(id, row, module, is_checked) }
        }
    }

    fn enter_name(inout self, id: u32, row: Row, module: u32, is_checked: bool) {
        if is_checked {
            match check_name(row.kind, row.name) {
                Some(kind) => self.fail(kind, id, NONE),
                None => {}
            }
        }
        let slot = self.slot(module, row.name)
        var other = self.slots[checked slot]
        if other == NONE {
            self.slots[checked slot] = id
            return
        }
        var same = NONE
        loop {
            let before = self.rows[checked other.to_usize()]
            let is_same = before.flags & WRONG == 0 && row.kind != NodeKind.Use && space_of(before.kind) == space_of(row.kind)
            // C functions can be declared again.
            if is_same && !(before.kind == NodeKind.ExternFn && row.kind == NodeKind.ExternFn) { same = other }
            if before.next == NONE { break }
            other = before.next
        }
        self.rows[checked other.to_usize()].next = id
        if !is_checked { return }
        if same != NONE && self.rows[checked id.to_usize()].flags & WRONG == 0 { self.fail(ErrorKind.Duplicate, id, same) }
        self.again.push((id, other))
    }

    // An error that makes the row wrong.
    fn fail(inout self, kind: ErrorKind, id: u32, other: u32) {
        self.record(kind, id, other)
        self.rows[checked id.to_usize()].flags |= WRONG
        let row = self.rows[checked id.to_usize()]
        if is_named(row.kind) { let _ = self.broken.insert(row.name) }
    }

    // An error that names something wrong comes only from that.
    fn record(inout self, kind: ErrorKind, id: u32, other: u32) {
        let row = self.rows[checked id.to_usize()]
        if row.flags & REPORTED != 0 { return }
        if !self.broken.is_empty() {
            let has_name = kind != ErrorKind.UselessPub && kind != ErrorKind.OnlyStd && kind != ErrorKind.Core && kind != ErrorKind.NoStdModule
            if has_name && self.broken.contains(row.name) { return }
        }
        self.rows[checked id.to_usize()].flags |= REPORTED
        self.errors.push(DeclError(kind: kind, row: id, other: other))
    }

    // The same, for a message that has the names of `path` too.
    fn record_path(inout self, kind: ErrorKind, id: u32, other: u32, path: Slice[u32]) {
        for name in path { if self.broken.contains(name) { return } }
        self.record(kind, id, other)
    }

    fn check_modules(inout self, program: Program, std_uses: usize) {
        var again = List[(u32, u32)].new()
        swap(&again, &self.again)
        var at = 0usize
        var first_line = std_uses
        let std_count = self.files.len() - program.modules.len()
        for (i, m) in program.modules.iter().enumerate() {
            let first = self.files[checked std_count + i].first
            let end = first + m.file.tree.parts.len().wrapping_to_u32()
            while at < again.len() && again[at].0 < end {
                self.check_again(again[at].0, again[at].1, m.file, first)
                at += 1
            }
            for id in first..end {
                let row = self.rows[checked id.to_usize()]
                if row.kind != NodeKind.Use { continue }
                let path = path_of(m.file, (id - first).to_usize())
                let line = row.owner.to_usize()
                let found = m.uses[checked line - first_line]
                let target = if path[checked 0] == names.STD { self.find_std(id, path) } else { self.find(id, found, path) }
                self.uses[checked line] = target
            }
            first_line += m.uses.len()
        }
    }

    // The name of `id` was there before, in `other`.
    fn check_again(inout self, id: u32, other: u32, file: File, first: u32) {
        let (row, before) = (self.rows[checked id.to_usize()], self.rows[checked other.to_usize()])
        if row.kind == NodeKind.ExternFn && before.kind == NodeKind.ExternFn { return }
        let is_use = row.kind == NodeKind.Use
        if before.kind == NodeKind.Use {
            let path = path_of(file, (other - first).to_usize())
            if !is_use { return self.record_path(ErrorKind.UseAndItem, other, id, path) }
            let kind = if path == path_of(file, (id - first).to_usize()) { ErrorKind.SameUse } else { ErrorKind.TwoUses }
            return self.record_path(kind, id, other, path)
        }
        if is_use { return self.record_path(ErrorKind.UseAndItem, id, other, path_of(file, (id - first).to_usize())) }
        self.record(ErrorKind.TwoItems, id, other)
    }

    // An error of a `use` line about what it names.
    fn fail_use(inout self, kind: ErrorKind, id: u32, other: u32, path: Slice[u32]) -> Target {
        self.record_path(kind, id, other, path)
        self.rows[checked id.to_usize()].flags |= WRONG
        let _ = self.broken.insert(self.rows[checked id.to_usize()].name)
        Target.Nothing
    }

    fn find(inout self, id: u32, found: loader.UseTarget, path: Slice[u32]) -> Target {
        let module = found.module + 1
        if found.is_whole { return Target.Module(module) }
        let item = self.item(module, self.rows[checked id.to_usize()].name)
        if item == NONE { return self.fail_use(ErrorKind.NoItem, id, module, path) }
        let is_visible = self.rows[checked item.to_usize()].flags & PUB != 0 || self.module(self.rows[checked id.to_usize()]) == module
        if is_visible { Target.Row(item) } else { self.fail_use(ErrorKind.Private, id, item, path) }
    }

    fn find_std(inout self, id: u32, path: Slice[u32]) -> Target {
        if path.len() < 2 { return self.fail_use(ErrorKind.OnlyStd, id, NONE, path) }
        let module = path[1]
        if module == names.CORE { return self.fail_use(ErrorKind.Core, id, NONE, path[..2]) }
        let item = self.std_item(path[checked path.len() - 1])
        let is_module = self.is_std_module(module)
        if is_module && path.len() == 2 { return Target.StdModule(module) }
        if is_module && path.len() == 3 && item != NONE && self.std_name(item) == module { return Target.Row(item) }
        if item != NONE && self.std_name(item) == names.CORE { return self.fail_use(ErrorKind.AlwaysThere, id, item, path[..0]) }
        if is_module { self.fail_use(ErrorKind.NoStdItem, id, item, path) } else { self.fail_use(ErrorKind.NoStdModule, id, item, path[..2]) }
    }

    fn is_std_module(self, name: u32) -> bool {
        for f in self.files {
            if f.module != STD { return false }
            if f.std_name == name { return true }
        }
        false
    }

    // `std.cell`, `std.collections`, ..: all modules of std that need a `use`.
    fn push_std_modules(self, all: Names, inout buf: String) {
        buf.push_str("std has ")
        var last = names.CORE
        var is_first = true
        for f in self.files {
            if f.module != STD { break }
            if f.std_name == last || f.std_name == names.CORE { continue }
            if !is_first { buf.push_str(", ") }
            buf.write_format(f"`std.{all.name(f.std_name)}`")
            last = f.std_name
            is_first = false
        }
    }

    fn push_std_names(self, module: u32, all: Names, inout buf: String) {
        buf.write_format(f"`std.{all.name(module)}` has ")
        var is_first = true
        // In the order of Rust, by the names of its kinds.
        for kind in STD_KINDS[..] {
            var found = List[Str].new()
            for row in self.rows {
                let f = self.files[checked row.file.to_usize()]
                if f.module != STD { break }
                if f.std_name == module && row.kind == kind && row.owner == NONE && row.flags & PUB != 0 { found.push(all.name(row.name)) }
            }
            found.sort()
            for name in found {
                if !is_first { buf.push_str(", ") }
                buf.write_format(f"`{name}`")
                is_first = false
            }
        }
    }

    // The errors as they are shown, in the order of the program, each with the number of its module in `Program.modules`.
    pub fn reports(self, program: Program, all: Names) -> List[(usize, Report)] {
        var reports = List[(usize, Report)].with_capacity(self.errors.len())
        for e in self.errors {
            let module = (self.module(self.rows[checked e.row.to_usize()]) - 1).to_usize()
            reports.push((module, self.report(e, program, program.modules[checked module].file, all)))
        }
        reports
    }

    fn report(self, e: DeclError, program: Program, file: File, all: Names) -> Report {
        let row = self.rows[checked e.row.to_usize()]
        let name = all.name(row.name)
        let span = span_of(file, self.part(e.row), all)
        var path = List[u32].new()
        if row.kind == NodeKind.Use {
            for name in path_of(file, self.part(e.row)) { path.push(name) }
        }
        var (text, hint) = (String.new(), String.new())
        var code = Code.E0007
        match e.kind {
            ErrorKind.UselessPub => {
                code = Code.E0002
                let (what, why) = match row.kind {
                    NodeKind.Impl => ("an `impl`", "write `pub` in front of the methods that other modules may call"),
                    NodeKind.Use => ("a `use` line", "a name can be used only from the module that declares it"),
                    _ => ("a `comptime` block", "remove `pub`"),
                }
                text.write_format(f"`pub` has no meaning in front of {what}")
                hint.push_str(why)
            }
            ErrorKind.BuiltIn => {
                text.write_format(f"duplicate definition of the built-in type `{name}`")
                hint.push_str("choose another name; built-in types cannot be declared again")
            }
            ErrorKind.Later => {
                text.write_format(f"duplicate definition of `{name}`: the name is kept for a built-in type of a later version")
                hint.push_str("choose another name")
            }
            ErrorKind.Variant => {
                let owner = if row.name <= names.NONE_VARIANT { "Option" } else { "Result" }
                text.write_format(f"duplicate definition of `{name}`: it is a variant of `{owner}` everywhere")
                hint.push_str("choose another name; only a variant of an `enum` can have this one")
            }
            ErrorKind.Duplicate => {
                let what = if row.kind == NodeKind.Enum { "type" } else if row.kind == NodeKind.ExternFn { "function" } else { kind_text(row.kind) }
                text.write_format(f"duplicate {what} `{name}`")
                hint.push_str("rename one of the duplicate definitions")
            }
            ErrorKind.SameUse => {
                text.write_format(f"duplicate `use {joined(path[..], all)}`")
                hint.push_str("remove this line")
                return Report.hinted(code, text.as_str(), hint.as_str(), span).replacing("remove this line", "")
            }
            ErrorKind.TwoUses => {
                let first = path_of(file, self.part(e.other))
                text.write_format(f"duplicate name `{name}`: `use {joined(first, all)}` brings it in too")
                hint.push_str("keep one of the two lines")
                if has_module(path[..]) {
                    hint.push_str("; for the other, write ")
                    push_way(path[..], all, &hint)
                } else {
                    hint.push_str(", or rename the module")
                }
            }
            ErrorKind.UseAndItem => {
                text.write_format(f"duplicate name `{name}`: this file declares it, and `use {joined(path[..], all)}` brings it in")
                if has_module(path[..]) {
                    hint.push_str("remove the line; for the other one, write ")
                    push_way(path[..], all, &hint)
                } else {
                    hint.push_str("rename the declaration, or remove the line")
                }
            }
            ErrorKind.TwoItems => {
                text.write_format(f"duplicate name `{name}`: this file declares it twice")
                hint.push_str("rename one of the two")
            }
            ErrorKind.Private => {
                code = Code.E0021
                let item = self.rows[checked e.other.to_usize()]
                let module = program.modules[checked (self.module(item) - 1).to_usize()].name.as_str()
                text.write_format(f"{kind_text(item.kind)} `{name}` in module `{module}` is private")
                hint.push_str("mark the item or method with `pub` in its defining module")
            }
            ErrorKind.NoItem => {
                code = Code.E0020
                text.write_format(f"no item `{name}` in module `{program.modules[checked (e.other - 1).to_usize()].name}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.OnlyStd => {
                code = Code.E0020
                text.push_str("`use std` names no module")
                self.push_std_modules(all, &hint)
            }
            ErrorKind.Core => {
                code = Code.E0020
                text.push_str("the names of `std.core` are always there")
                hint.push_str("remove this line")
            }
            ErrorKind.AlwaysThere => {
                code = Code.E0020
                text.write_format(f"`{name}` is always there, without a `use` line")
                hint.push_str("remove this line")
            }
            ErrorKind.NoStdModule => {
                code = Code.E0020
                text.write_format(f"std has no module `{all.name(path[checked 1])}`")
                if e.other != NONE { return self.elsewhere(text.as_str(), e.other, span, all) }
                self.push_std_modules(all, &hint)
                hint.push_str("; everything else in it needs no `use`")
            }
            ErrorKind.NoStdItem => {
                code = Code.E0020
                text.write_format(f"no item `{joined(path[checked 2..], all)}` in module `std.{all.name(path[checked 1])}`")
                if e.other != NONE { return self.elsewhere(text.as_str(), e.other, span, all) }
                self.push_std_names(path[checked 1], all, &hint)
            }
        }
        Report.hinted(code, text.as_str(), hint.as_str(), span)
    }

    // The name is in another module of std.
    fn elsewhere(self, text: Str, item: u32, span: Span, all: Names) -> Report {
        let line = f"use std.{all.name(self.std_name(item))}.{all.name(self.rows[checked item.to_usize()].name)}".to_string()
        let hint = f"write `{line}`".to_string()
        Report.hinted(Code.E0020, text, hint.as_str(), span).replacing(hint.as_str(), line.as_str())
    }
}

comptime let STD_KINDS: Array[NodeKind, 6] = [NodeKind.ComptimeLet, NodeKind.Enum, NodeKind.ExternFn, NodeKind.Fn, NodeKind.Trait, NodeKind.Type]

fn kind_text(kind: NodeKind) -> Str {
    match kind {
        NodeKind.Type => "type",
        NodeKind.Enum => "enum",
        NodeKind.Trait => "trait",
        NodeKind.Fn => "function",
        NodeKind.ExternFn => "extern function",
        _ => "comptime constant",
    }
}

// The names of the `use` line that this part is.
fn path_of(file: File, which: usize) -> Slice[u32] {
    let part = file.tree.parts[checked which]
    let line = file.tree.node(part, file.tree.node(part, part.node_count - 1).a)
    let start = (part.extra + line.a).to_usize()
    file.tree.extra[checked start..start + line.b.to_usize()]
}

fn joined(path: Slice[u32], all: Names) -> String {
    var text = String.new()
    for (i, name) in path.iter().enumerate() {
        if i > 0 { text.push('.') }
        text.push_str(all.name(name))
    }
    text
}

// Whether the name can be written behind that of its module.
fn has_module(path: Slice[u32]) -> bool {
    path.len() > 2 || (path.len() == 2 && path[0] != names.STD)
}

fn push_way(path: Slice[u32], all: Names, inout buf: String) {
    let count = path.len()
    let module = path[checked ..count - 1]
    buf.write_format(f"`use {joined(module, all)}` and then `{all.name(path[checked count - 2])}.{all.name(path[checked count - 1])}`")
}

// Where errors about a declaration are: without `pub` and attributes, but for the kinds that have no place of their own.
fn span_of(file: File, which: usize, all: Names) -> Span {
    let part = file.tree.parts[checked which]
    let root = file.tree.node(part, part.node_count - 1)
    let decl = file.tree.node(part, root.a)
    let is_whole = !is_named(decl.kind) || decl.kind == NodeKind.Use || decl.kind == NodeKind.ComptimeLet
    let node = if is_whole { root } else { decl }
    // An impl or trait goes on to its `}`, behind the members.
    let last = if decl.kind == NodeKind.Impl || decl.kind == NodeKind.Trait { part.close } else { node.last }
    file.span(part, node.first, last, all)
}

@test
fn rows_and_targets() {
    var all = Names.new()
    var std = List[StdFile].new()
    let list = "pub type List { pub len: i64 }\nimpl List {\n    pub fn new() -> List { List(len: 0) }\n    fn grow(self) {}\n}\nextern \"C\" fn c()\n"
    std.push(StdFile(module: names.CORE, file: files.parse_file(list.to_string(), &all)))
    let (sync, _) = all.intern("sync ".as_bytes(), 0)
    let arc = "pub type Arc { pub count: i64 }\ntype Hidden { x: i64 }\nextern \"C\" fn c()\n"
    std.push(StdFile(module: sync, file: files.parse_file(arc.to_string(), &all)))

    let root = "use a.f\nuse a\nuse std.sync\nuse std.sync.Arc\nuse std.sync.Hidden\ntrait T {\n    type Item\n    fn g(self)\n}\nfn after() {}\n"
    var modules = List[loader.Module].new()
    var uses = List[loader.UseTarget].new()
    uses.push(loader.UseTarget(module: 1, is_whole: false))
    uses.push(loader.UseTarget(module: 1, is_whole: true))
    for _ in 0..3usize { uses.push(loader.UseTarget(module: NONE, is_whole: false)) }
    modules.push(loader.Module(name: "m".to_string(), path: "m.ks".to_string(), file: files.parse_file(root.to_string(), &all), uses: uses))
    let other = files.parse_file("extern \"C\" fn f()\npub extern \"C\" fn f()\n".to_string(), &all)
    modules.push(loader.Module(name: "a".to_string(), path: "a.ks".to_string(), file: other, uses: List.new()))
    let program = Program(modules: modules, errors: List.new())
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
    let none = Program(modules: List.new(), errors: List.new())
    let alone = enter(std, none)
    assert(alone.rows.len() == 8)
    for i in 0..8usize { assert(alone.rows[checked i].name == found.rows[checked i].name && alone.rows[checked i].file == found.rows[checked i].file) }
}

// All of std, with names that are there only once.
@test
fn all_of_std() {
    var all = Names.new()
    let std = std_files.load(BlockingIo.new(), "crates/ks_sema/src/std", true, &all)
    let none = Program(modules: List.new(), errors: List.new())
    let found = enter(std, none)
    let (list, _) = all.intern("List ".as_bytes(), 0)
    assert(found.std_name(found.std_item(list)) == names.CORE)
    for (i, row) in found.rows.iter().enumerate() {
        let is_item = is_named(row.kind) && row.owner == NONE && row.kind != NodeKind.Use && row.kind != NodeKind.ExternFn
        if is_item && row.flags & PUB != 0 { assert(found.std_item(row.name) == i.wrapping_to_u32() && found.item(STD, row.name) == i.wrapping_to_u32()) }
    }
}
