// The declarations of a program: one row for each part of all its files, those of std too, and a lookup by module and
// name. It checks what needs only names: names declared twice or not allowed, and what `use` lines bring in.
//
// The number of a row is the first of its file plus the number of its part, and types have it in them. Std comes
// first, so its rows are the same in all programs. `File.parse_part` keeps the parts, and so the rows.
//
// The checks run in the order of Rust, because a name with an error hides the later errors that name it: first each
// declaration alone, in all modules; then for each module the names that come in twice, and what its `use` lines find.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.ids
use base.ids.FileId
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.attributes
use check.decl.head_errors.is_word_byte
use check.decl.impls
use parse.files
use parse.files.File
use parse.loader
use parse.loader.Program
use parse.std_files.StdFile
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Tree
use std.collections.Table

// Bits of `Row.flags`.
pub comptime let PUB: u32 = 1
// It has an error, so nothing finds it.
pub comptime let WRONG: u32 = 2
// Of an impl: it is in no table, as another check of it failed.
pub comptime let LEFT_OUT: u32 = 4
// An impl whose bounds are not enough for its type, so nobody looks at its methods.
pub comptime let UNFIT: u32 = 16
// Of an impl: something that a check of it needs is not checked yet, so it may be wrong.
pub comptime let OPEN: u32 = 8

@derive(Copy)
pub type Row {
    pub kind: NodeKind,
    pub flags: u32,
    // For an impl that of its target, for a `use` line the one it brings in, for a `comptime` block none.
    pub name: u32,
    pub file: FileId,
    // Of a member: the row of its impl or trait. Of a `use` line: its place in `Decls.uses`. Else `NO_ROW`.
    pub owner: RowId,
    // The next one with this name in this module, or `NO_ROW`.
    next: RowId,
}

impl Row {
    // Of a `use` line: its place in `Decls.uses`.
    fn use_line(self) -> usize {
        self.owner.index()
    }
}

// The rows of one file.
@derive(Copy)
pub type FileRows {
    // `STD`, or one more than its number in `Program.modules`.
    pub module: ModuleId,
    // Its module in std, as `sync`, or no name.
    pub std_name: u32,
    pub first: RowId,
}

// All of std is one module: its files need no `use` for each other, and no two have the same public name.
pub comptime let STD: ModuleId = ModuleId(n: 0)
// Where reports are: the place of a module, or behind this a file of std.
pub comptime let IN_STD: usize = 0xF000_0000

// How far the package of a module is from that of a call, which looks for methods in this order: see `Decls.distance`.
pub comptime let OWN: u32 = 0
pub comptime let NEEDED: u32 = 1
pub comptime let OF_STD: u32 = 2
// It is not seen.
pub comptime let FAR: u32 = 3

comptime let DERIVED: Str = "supported `@derive` traits on `type`/`enum` are `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Clone`, `Encode`, `Decode`, and `Id` on a `type` with one unsigned number"

// What a `use` line brings in.
@derive(Copy, Eq, Show)
pub enum Target {
    // There is an error.
    Nothing,
    Row(RowId),
    Module(ModuleId),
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
    // Twice in one list of the declaration: `other` is the kind of the node.
    Twice,
    // `main` has a parameter or a result, or a trait a type parameter.
    Main,
    TraitGeneric,
    // A trait has a method `clone` or `drop`.
    Word,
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
    // `@derive` without a name, with one that is no trait to derive, and in front of something else than a type.
    DerivesNothing,
    DerivesUnknown,
    DerivesNoType,
    // `@name` on a field of a type that does not derive what it is for, with a text that is no name, and one that another field has.
    NameUseless,
    NameText,
    NameTwice,
    // `other` is the place in `Decls.mistakes`.
    Attribute,
}

@derive(Copy)
type DeclError {
    kind: ErrorKind,
    row: RowId,
    other: u32,
    // The name it is about, and where: a node of the part of row `at`, or `NONE` for all of `row`.
    name: u32,
    at: RowId,
    node: u32,
}

// An error in the names of a declaration.
@derive(Copy)
type NameError {
    kind: ErrorKind,
    part: usize,
    other: u32,
    name: u32,
    node: u32,
}

// Names of one list, to find one that is there twice.
@derive(Clone)
type Seen {
    few: List[u32],
    // All of them, if there are many.
    many: Set[u32],
}

impl Seen {
    fn clear(inout self) {
        self.few.clear()
        self.many.clear()
    }

    // Whether it is new. `_` always is.
    fn add(inout self, name: u32) -> bool {
        if name == names.UNDERSCORE { return true }
        if self.few.len() < 16 {
            if self.few.contains(name) { return false }
            self.few.push(name)
            return true
        }
        if self.many.is_empty() {
            for known in self.few { let _ = self.many.insert(known) }
        }
        self.many.insert(name)
    }
}

@derive(Clone)
pub type Decls {
    pub rows: Table[RowId, Row],
    pub files: Table[FileId, FileRows],
    // For each module of the program, the number of its package.
    packages: List[u32],
    // `impls.key` of two packages, where the first one has the second in its `ks.toml`.
    needs: Set[u64],
    // For each `use` line, in order.
    pub uses: List[Target],
    // The first row of each name in each module, or `NONE`; a power of two, at most half of them full.
    slots: List[RowId],
    // Rows whose name was there before, with the last row that has it.
    again: List[(RowId, RowId)],
    errors: List[DeclError],
    mistakes: List[attributes.Mistake],
    // The names of rows with an error.
    pub broken: Set[u32],
    seen: Seen,
}

pub fn is_named(kind: NodeKind) -> bool {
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
        NodeKind.ExternLet => 3,
        _ => 4,
    }
}

fn check_name(kind: NodeKind, name: u32) -> Option[ErrorKind] {
    if kind == NodeKind.Use { return None }
    if name >= names.SOME && name <= names.ERR { return Some(ErrorKind.Variant) }
    if kind == NodeKind.ExternFn || kind == NodeKind.ExternLet { return None }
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
        rows: Table.with_capacity(parts),
        files: Table.with_capacity(std.len() + program.modules.len()),
        packages: List.new(),
        needs: Set.new(),
        uses: List.new(),
        slots: List[RowId].filled(size, NO_ROW),
        again: List.new(),
        errors: List.new(),
        mistakes: List.new(),
        broken: Set.new(),
        seen: Seen(few: List.new(), many: Set.new()),
    )
    for m in program.modules { all.packages.push(m.package) }
    for i in 0..program.packages.len() { for other in program.packages[i].dependencies[..] { let _ = all.needs.insert(impls.key(i.wrapping_to_u32(), other.package)) } }
    for f in std { all.enter_file(f.file, STD, f.module) }
    let std_uses = all.uses.len()
    all.check_derives(program)
    for (i, m) in program.modules.iter().enumerate() { all.enter_file(m.file, ModuleId.of_program(i), names.NO_NAME) }
    all.check_modules(program, std_uses)
    all
}

impl Decls {
    pub fn module(self, row: Row) -> ModuleId {
        self.files[checked row.file].module
    }

    // The number of the package of a module that is not of std: 0 for the one that is built.
    pub fn package(self, module: ModuleId) -> u32 {
        self.packages[checked module.place()]
    }

    // From a call in the module `from` to something in `to`: `OWN`, `NEEDED`, `OF_STD` or `FAR`.
    pub fn distance(self, from: ModuleId, to: ModuleId) -> u32 {
        if to == STD { return if from == STD { OWN } else { OF_STD } }
        if from == STD { return FAR }
        let (a, b) = (self.package(from), self.package(to))
        if a == b { OWN } else if self.needs.contains(impls.key(a, b)) { NEEDED } else { FAR }
    }

    // Behind the last row.
    pub fn end(self) -> RowId {
        RowId(n: self.rows.len().wrapping_to_u32())
    }

    // Where a report about the row is shown: the place of its module, or for std `IN_STD` and its file.
    pub fn shown_in(self, id: RowId) -> usize {
        let row = self.rows[checked id]
        let module = self.module(row)
        if module == STD { IN_STD + row.file.index() } else { module.place() }
    }

    // The first row that is not of std, or `end`.
    pub fn first_of_program(self, std_files: usize) -> RowId {
        match self.files.get(FileId(n: std_files.wrapping_to_u32())) {
            Some(file) => file.first,
            None => self.end(),
        }
    }

    // The number of its part in its file.
    pub fn part(self, id: RowId) -> usize {
        let row = self.rows[checked id]
        id.behind(self.files[checked row.file].first)
    }

    // The attributes `@derive` of a program, before all else, as in Rust. The rows of its modules are not there yet.
    fn check_derives(inout self, program: Program) {
        var first = self.rows.len()
        for m in program.modules {
            var members = 0u32
            for (i, part) in m.file.tree.parts.iter().enumerate() {
                if members > 0 {
                    members -= 1
                    continue
                }
                members = part.members
                let root = m.file.tree.node(part, part.node_count - 1)
                self.check_names(m.file, i, first)
                for a in 0..m.file.tree.number(part, root.b + 1) {
                    let id = m.file.tree.number(part, root.b + 2 + a)
                    let attr = m.file.tree.node(part, id)
                    if attr.a != names.DERIVE { continue }
                    let count = m.file.tree.number(part, attr.b)
                    let decl = m.file.tree.node(part, root.a)
                    var found = if count == 0 { Some((ErrorKind.DerivesNothing, names.NO_NAME)) } else { None }
                    for k in 0..count {
                        let name = attributes.argument(m.file, part, attr, k)
                        let is_known = names.is_derived(name) || name == names.COPY
                        if is_known && (decl.kind == NodeKind.Type || decl.kind == NodeKind.Enum) { continue }
                        found = Some((if is_known { ErrorKind.DerivesNoType } else { ErrorKind.DerivesUnknown }, name))
                        break
                    }
                    match found {
                        Some((kind, name)) => self.fail_derive(m.file, i, first, id, kind, name),
                        None => {}
                    }
                }
            }
            first += m.file.tree.parts.len()
        }
    }

    // The names outside of the program that `@name` gives to the fields of a type or variants of an enum.
    fn check_names(inout self, file: File, i: usize, first: usize) {
        let part = file.tree.parts[checked i]
        let root = file.tree.node(part, part.node_count - 1)
        let decl = file.tree.declaration(part)
        if decl.kind != NodeKind.Type && decl.kind != NodeKind.Enum { return }
        let (from, count) = file.tree.inside(part, decl)
        var is_data = false
        for a in 0..file.tree.number(part, root.b + 1) {
            let attr = file.tree.node(part, file.tree.number(part, root.b + 2 + a))
            if attr.a != names.DERIVE { continue }
            for k in 0..file.tree.number(part, attr.b) { if names.is_data(attributes.argument(file, part, attr, k)) { is_data = true } }
        }
        for f in 0..count {
            let id = file.tree.number(part, from + f)
            let node = file.tree.node(part, id)
            let given = attributes.outside_name(file, part, node)
            if given == NONE { continue }
            let text = files.text_at(file, part, given)
            var found = if !is_data { Some(ErrorKind.NameUseless) } else if !is_outside_name(text) { Some(ErrorKind.NameText) } else { None }
            for other in 0..count {
                if other == f || found.is_some() { continue }
                let of = file.tree.node(part, file.tree.number(part, from + other))
                let its = attributes.outside_name(file, part, of)
                // Of two with an attribute, the second is wrong.
                if its != NONE && other > f { continue }
                if its != NONE && files.text_at(file, part, its) == text { found = Some(ErrorKind.NameTwice) }
                if its == NONE && is_called(file, part, of, text) { found = Some(ErrorKind.NameTwice) }
            }
            match found {
                Some(kind) => {
                    let row = RowId(n: (first + i).wrapping_to_u32())
                    self.errors.push(DeclError(kind: kind, row: row, other: NONE, name: node.a, at: row, node: id))
                }
                None => {}
            }
        }
    }

    fn fail_derive(inout self, file: File, i: usize, first: usize, node: u32, kind: ErrorKind, name: u32) {
        // The message names the traits.
        var is_hidden = self.broken.contains(name)
        for n in names.DERIVED[..] { if self.broken.contains(n) { is_hidden = true } }
        if self.broken.contains(names.COPY) { is_hidden = true }
        if !is_hidden || kind == ErrorKind.DerivesNoType {
            let row = RowId(n: (first + i).wrapping_to_u32())
            self.errors.push(DeclError(kind: kind, row: row, other: NONE, name: name, at: row, node: node))
        }
        let part = file.tree.parts[checked i]
        let decl = file.tree.node(part, file.tree.node(part, part.node_count - 1).a)
        if decl.kind == NodeKind.ComptimeBlock { return }
        if decl.kind != NodeKind.Impl {
            let _ = self.broken.insert(if decl.kind == NodeKind.Use { file.tree.number(part, decl.a + decl.b - 1) } else { decl.a })
            return
        }
        if !names.is_primitive(decl.a) && decl.a != names.STR_TYPE { let _ = self.broken.insert(decl.a) }
        let trait_name = file.tree.number(part, decl.b + 1)
        if trait_name != names.NO_NAME { let _ = self.broken.insert(trait_name) }
        for m in i + 1..i + 1 + part.members.to_usize() {
            let member = file.tree.parts[checked m]
            let root = file.tree.node(member, member.node_count - 1)
            if root.kind == NodeKind.Fn { let _ = self.broken.insert(root.a) }
        }
    }

    // The slot of a name in a module: the one that has it, or an empty one.
    fn slot(self, module: ModuleId, name: u32) -> usize {
        let mask = self.slots.len() - 1
        var i = names.mix_all(name.to_u64(), module.n.to_u64()).wrapping_to_usize() & mask
        loop {
            let id = self.slots[checked i]
            if id == NO_ROW { return i }
            let row = self.rows[checked id]
            if row.name == name && self.module(row) == module { return i }
            i = (i + 1) & mask
        }
    }

    // The first row with this name in the module, or `NO_ROW`. `next_same` gives the others. It has `use` lines and rows
    // that are wrong too.
    pub fn first(self, module: ModuleId, name: u32) -> RowId {
        self.slots[checked self.slot(module, name)]
    }

    pub fn next_same(self, id: RowId) -> RowId {
        self.rows[checked id].next
    }

    // What a `use` line of `module` brings in with this name: the last one, if there are two after an error.
    pub fn used(self, module: ModuleId, name: u32) -> Target {
        var found = Target.Nothing
        var id = self.first(module, name)
        while id != NO_ROW {
            let row = self.rows[checked id]
            if row.kind == NodeKind.Use && self.uses[checked row.use_line()] != Target.Nothing { found = self.uses[checked row.use_line()] }
            id = row.next
        }
        found
    }

    // The item that `module` declares with this name, or `NO_ROW`.
    pub fn item(self, module: ModuleId, name: u32) -> RowId {
        var found = NO_ROW
        var id = self.first(module, name)
        while id != NO_ROW {
            let row = self.rows[checked id]
            if row.kind != NodeKind.Use && row.flags & WRONG == 0 {
                // There are two only after an error, or if a C function is declared again: the last one counts.
                if found == NO_ROW || space_of(row.kind) <= space_of(self.rows[checked found].kind) { found = id }
            }
            id = row.next
        }
        found
    }

    // The same for a function, also where a type has the name too.
    pub fn fn_item(self, module: ModuleId, name: u32) -> RowId {
        var found = NO_ROW
        var id = self.first(module, name)
        while id != NO_ROW {
            let row = self.rows[checked id]
            if (row.kind == NodeKind.Fn || row.kind == NodeKind.ExternFn) && row.flags & WRONG == 0 { found = id }
            id = row.next
        }
        found
    }

    // The public item of std with this name, or `NO_ROW`.
    pub fn std_item(self, name: u32) -> RowId {
        self.of_std(name, PUB)
    }

    // The same for one that programs cannot use.
    pub fn std_own(self, name: u32) -> RowId {
        self.of_std(name, 0)
    }

    fn of_std(self, name: u32, flags: u32) -> RowId {
        var id = self.first(STD, name)
        while id != NO_ROW {
            let row = self.rows[checked id]
            if row.kind != NodeKind.Use && row.flags & flags == flags { return id }
            id = row.next
        }
        NO_ROW
    }

    pub fn std_name(self, id: RowId) -> u32 {
        self.files[checked self.rows[checked id].file].std_name
    }

    fn enter_file(inout self, file: File, module: ModuleId, std_name: u32) {
        let which = FileId(n: self.files.len().wrapping_to_u32())
        let first = self.end()
        let _ = self.files.push(FileRows(module: module, std_name: std_name, first: first))
        var owner = NO_ROW
        var members = 0u32
        for (i, part) in file.tree.parts.iter().enumerate() {
            let id = self.end()
            let root = file.tree.node(part, part.node_count - 1)
            if members > 0 {
                members -= 1
                let is_pub = root.kind == NodeKind.Fn && file.tree.number(part, root.b) & tree.PUB != 0
                let _ = self.rows.push(Row(kind: root.kind, flags: if is_pub { PUB } else { 0 }, name: root.a, file: which, owner: owner, next: NO_ROW))
                let above = self.rows[checked owner]
                if above.kind == NodeKind.Impl && above.flags & WRONG != 0 && root.kind == NodeKind.Fn { let _ = self.broken.insert(root.a) }
                continue
            }
            let decl = file.tree.node(part, root.a)
            let is_pub = file.tree.number(part, root.b) != 0
            var row = Row(kind: decl.kind, flags: if is_pub { PUB } else { 0 }, name: decl.a, file: which, owner: NO_ROW, next: NO_ROW)
            if decl.kind == NodeKind.Use {
                row.name = file.tree.number(part, decl.a + decl.b - 1)
                row.owner = RowId(n: self.uses.len().wrapping_to_u32())
                self.uses.push(Target.Nothing)
            }
            if decl.kind == NodeKind.ComptimeBlock { row.name = names.NO_NAME }
            let _ = self.rows.push(row.clone())
            if part.members > 0 {
                owner = id
                members = part.members
            }
            let is_checked = module != STD
            if is_checked && is_pub && (decl.kind == NodeKind.Use || !is_named(decl.kind)) {
                self.fail(ErrorKind.UselessPub, id, NONE)
            }
            var is_wrong_impl = decl.kind == NodeKind.Impl && self.rows[checked id].flags & WRONG != 0
            if is_checked && self.rows[checked id].flags & WRONG == 0 {
                match self.find_name_error(file, i, module == ROOT) {
                    Some(e) => {
                        self.fail_at(e.kind, id, e.other, e.name, id.plus((e.part - i).wrapping_to_u32()), e.node)
                        is_wrong_impl = decl.kind == NodeKind.Impl
                        // It means the same without its attribute.
                        if e.kind == ErrorKind.Attribute && decl.kind == NodeKind.Impl { self.rows[checked id].flags ^= WRONG }
                    }
                    None => {}
                }
            }
            if is_wrong_impl {
                if !names.is_primitive(row.name) && row.name != names.STR_TYPE { let _ = self.broken.insert(row.name) }
                let trait_name = file.tree.number(part, decl.b + 1)
                if trait_name != names.NO_NAME { let _ = self.broken.insert(trait_name) }
            }
            if is_named(decl.kind) { self.enter_name(id, row, module, is_checked) }
            if is_checked && self.rows[checked id].flags & WRONG == 0 {
                match attributes.late_mistake(file, part) {
                    Some(m) => self.fail_attribute(m, id),
                    None => {}
                }
            }
        }
    }

    fn fail_attribute(inout self, m: attributes.Mistake, id: RowId) {
        self.mistakes.push(m.clone())
        self.fail_at(ErrorKind.Attribute, id, self.mistakes.len().wrapping_to_u32() - 1, self.rows[checked id].name, id, m.node)
    }

    fn enter_name(inout self, id: RowId, row: Row, module: ModuleId, is_checked: bool) {
        let slot = self.slot(module, row.name)
        var other = self.slots[checked slot]
        if other == NO_ROW {
            self.slots[checked slot] = id
            return
        }
        var same = NO_ROW
        loop {
            let before = self.rows[checked other]
            let is_same = before.flags & WRONG == 0 && row.kind != NodeKind.Use && space_of(before.kind) == space_of(row.kind)
            // C functions can be declared again.
            if is_same && !(before.kind == NodeKind.ExternFn && row.kind == NodeKind.ExternFn) { same = other }
            if before.next == NO_ROW { break }
            other = before.next
        }
        self.rows[checked other].next = id
        if !is_checked { return }
        if same != NO_ROW && self.rows[checked id].flags & WRONG == 0 { self.fail(ErrorKind.Duplicate, id, same.n) }
        self.again.push((id, other))
    }

    // The first error in the names that a declaration has in its head, and an impl or trait in its members: all that are
    // of a built-in type, and then all that are there twice. It is part `i` of the file.
    fn find_name_error(inout self, file: File, i: usize, is_root: bool) -> Option[NameError] {
        let part = file.tree.parts[checked i]
        let kind = file.tree.declaration(part).kind
        if kind != NodeKind.Use && kind != NodeKind.ComptimeBlock {
            let found = self.find_wrong_name(file.tree, i)
            if found.is_some() { return found }
        }
        match attributes.first_mistake(file, part) {
            Some(m) => {
                self.mistakes.push(m.clone())
                return Some(NameError(kind: ErrorKind.Attribute, part: i, other: self.mistakes.len().wrapping_to_u32() - 1, name: names.NO_NAME, node: m.node))
            }
            None => {}
        }
        find_head_error(file.tree, i, is_root)
    }

    fn find_wrong_name(inout self, t: Tree, i: usize) -> Option[NameError] {
        let part = t.parts[checked i]
        let decl = t.declaration(part)
        if decl.kind != NodeKind.Impl {
            match check_name(decl.kind, decl.a) {
                Some(kind) => return Some(NameError(kind: kind, part: i, other: NONE, name: decl.a, node: NONE)),
                None => {}
            }
        }
        let end = i + 1 + part.members.to_usize()
        let has_generics = t.generics(part, decl).1 > 0
        if has_generics {
            match built_in_generic(t, i) { Some(e) => return Some(e), None => {} }
        }
        if decl.kind == NodeKind.Trait {
            for k in i + 1..end {
                let member = t.declaration(t.parts[checked k])
                if member.kind != NodeKind.AssocType { continue }
                match check_name(NodeKind.Type, member.a) {
                    Some(ErrorKind.Variant) => {}
                    Some(kind) => return Some(NameError(kind: kind, part: i, other: NONE, name: member.a, node: NONE)),
                    None => {}
                }
            }
        }
        for k in i + 1..end {
            match built_in_generic(t, k) { Some(e) => return Some(e), None => {} }
        }
        // In a trait, the place of an associated type is all of the trait.
        for kind in [NodeKind.AssocType, NodeKind.Fn][..] {
            if part.members == 0 || (kind == NodeKind.Fn && decl.kind == NodeKind.Impl) { continue }
            self.seen.clear()
            for k in i + 1..end {
                let member = t.declaration(t.parts[checked k])
                if member.kind != kind || self.seen.add(member.a) { continue }
                let is_whole = kind == NodeKind.AssocType && decl.kind == NodeKind.Trait
                let node = t.parts[checked k].node_count - 1
                return Some(NameError(kind: ErrorKind.Twice, part: if is_whole { i } else { k }, other: twice_of(kind), name: member.a, node: if is_whole { NONE } else { node }))
            }
        }
        if decl.kind == NodeKind.Impl || decl.kind == NodeKind.Trait {
            for k in i + 1..end {
                if t.root_kind(t.parts[checked k]) != NodeKind.Fn { continue }
                match self.find_twice(t, i, k) { Some(e) => return Some(e), None => {} }
            }
        } else {
            match self.find_twice(t, i, i) { Some(e) => return Some(e), None => {} }
        }
        None
    }

    // Generics, variants and parameters that are there twice in part `k`, with those of the impl or trait `i` it is in.
    fn find_twice(inout self, t: Tree, i: usize, k: usize) -> Option[NameError] {
        let (above, part) = (t.parts[checked i], t.parts[checked k])
        let (head, decl) = (t.declaration(above), t.declaration(part))
        let outer = if i == k || head.kind == NodeKind.Trait { (0u32, 0u32) } else { t.generics(above, head) }
        let own = t.generics(part, decl)
        let twice = fn(which: usize, node: u32, name: u32, kind: NodeKind) -> Option[NameError] =>
            Some(NameError(kind: ErrorKind.Twice, part: which, other: twice_of(kind), name: name, node: node))
        if outer.1 + own.1 > 0 {
            // First with the generics of the impl, then with the associated types.
            self.seen.clear()
            for g in 0..outer.1 {
                let node = t.number(above, outer.0 + g)
                let generic = t.node(above, node)
                if generic.kind != NodeKind.AssocBound && !self.seen.add(generic.a) { return twice(i, node, generic.a, NodeKind.Generic) }
            }
            for g in 0..own.1 {
                let node = t.number(part, own.0 + g)
                let generic = t.node(part, node)
                if generic.kind != NodeKind.AssocBound && !self.seen.add(generic.a) { return twice(k, node, generic.a, NodeKind.Generic) }
            }
            if i != k {
                self.seen.clear()
                for m in i + 1..i + 1 + above.members.to_usize() {
                    let member = t.declaration(t.parts[checked m])
                    if member.kind == NodeKind.AssocType { let _ = self.seen.add(member.a) }
                }
                for g in 0..own.1 {
                    let node = t.number(part, own.0 + g)
                    let generic = t.node(part, node)
                    if generic.kind != NodeKind.AssocBound && !self.seen.add(generic.a) { return twice(k, node, generic.a, NodeKind.Generic) }
                }
            }
        }
        let inside = t.inside(part, decl)
        if inside.1 == 0 || (decl.kind != NodeKind.Fn && decl.kind != NodeKind.Enum) { return None }
        self.seen.clear()
        if decl.kind == NodeKind.Fn {
            // `comptime` ones are values too.
            for g in 0..outer.1 {
                let generic = t.node(above, t.number(above, outer.0 + g))
                if generic.kind == NodeKind.ComptimeGeneric { let _ = self.seen.add(generic.a) }
            }
            for g in 0..own.1 {
                let generic = t.node(part, t.number(part, own.0 + g))
                if generic.kind == NodeKind.ComptimeGeneric { let _ = self.seen.add(generic.a) }
            }
        }
        for p in 0..inside.1 {
            let node = t.number(part, inside.0 + p)
            let inner = t.node(part, node)
            let name = if is_self(inner.kind) { names.SELF } else { inner.a }
            if decl.kind == NodeKind.Fn && name >= names.SOME && name <= names.ERR {
                return Some(NameError(kind: ErrorKind.Variant, part: k, other: NONE, name: name, node: node))
            }
            if !self.seen.add(name) { return twice(k, node, name, if decl.kind == NodeKind.Fn { NodeKind.Param } else { NodeKind.Variant }) }
        }
        None
    }

    // An error that makes the row wrong.
    fn fail(inout self, kind: ErrorKind, id: RowId, other: u32) {
        let name = self.rows[checked id].name
        self.fail_at(kind, id, other, name, id, NONE)
    }

    fn fail_at(inout self, kind: ErrorKind, id: RowId, other: u32, name: u32, at: RowId, node: u32) {
        self.record_at(kind, id, other, name, at, node)
        self.rows[checked id].flags |= WRONG
        self.break_name(id)
    }

    // Marks the name of a declaration that is wrong: later errors that name it are hidden.
    pub fn break_name(inout self, id: RowId) {
        let row = self.rows[checked id]
        if is_named(row.kind) { let _ = self.broken.insert(row.name) }
    }

    // The same for a name alone.
    pub fn hide(inout self, name: u32) {
        let _ = self.broken.insert(name)
    }

    pub fn mark(inout self, id: RowId, flags: u32) {
        self.rows[checked id].flags |= flags
    }

    pub fn unmark(inout self, id: RowId, flags: u32) {
        self.rows[checked id].flags &= !flags
    }

    pub fn is_broken(self, name: u32) -> bool {
        self.broken.contains(name)
    }

    fn record(inout self, kind: ErrorKind, id: RowId, other: u32) {
        let name = self.rows[checked id].name
        self.record_at(kind, id, other, name, id, NONE)
    }

    // An error that names something wrong comes only from that.
    fn record_at(inout self, kind: ErrorKind, id: RowId, other: u32, name: u32, at: RowId, node: u32) {
        if !self.broken.is_empty() {
            let has_name = kind != ErrorKind.UselessPub && kind != ErrorKind.OnlyStd && kind != ErrorKind.Core && kind != ErrorKind.NoStdModule
            if has_name && self.broken.contains(name) { return }
        }
        self.errors.push(DeclError(kind: kind, row: id, other: other, name: name, at: at, node: node))
    }

    // The same, for a message that has the names of `path` too.
    fn record_path(inout self, kind: ErrorKind, id: RowId, other: u32, path: Slice[u32]) {
        for name in path { if self.broken.contains(name) { return } }
        self.record(kind, id, other)
    }

    fn check_modules(inout self, program: Program, std_uses: usize) {
        var again = List[(RowId, RowId)].new()
        swap(&again, &self.again)
        var at = 0usize
        var first_line = std_uses
        let std_count = self.files.len() - program.modules.len()
        for (i, m) in program.modules.iter().enumerate() {
            let first = self.files[checked FileId(n: (std_count + i).wrapping_to_u32())].first
            let end = first.plus(m.file.tree.parts.len().wrapping_to_u32())
            while at < again.len() && again[at].0 < end {
                self.check_again(again[at].0, again[at].1, m.file, first)
                at += 1
            }
            for id in ids.rows(first, end) {
                let row = self.rows[checked id]
                if row.kind != NodeKind.Use { continue }
                let path = path_of(m.file, id.behind(first))
                let line = row.use_line()
                let found = m.uses[checked line - first_line]
                let target = if path[checked 0] == names.STD { self.find_std(id, path) } else { self.find(id, found, path) }
                self.uses[checked line] = target
            }
            first_line += m.uses.len()
        }
    }

    // The name of `id` was there before, in `other`.
    fn check_again(inout self, id: RowId, other: RowId, file: File, first: RowId) {
        let (row, before) = (self.rows[checked id], self.rows[checked other])
        if row.kind == NodeKind.ExternFn && before.kind == NodeKind.ExternFn { return }
        let is_use = row.kind == NodeKind.Use
        if before.kind == NodeKind.Use {
            let path = path_of(file, other.behind(first))
            if !is_use { return self.record_path(ErrorKind.UseAndItem, other, id.n, path) }
            let kind = if path == path_of(file, id.behind(first)) { ErrorKind.SameUse } else { ErrorKind.TwoUses }
            return self.record_path(kind, id, other.n, path)
        }
        if is_use { return self.record_path(ErrorKind.UseAndItem, id, other.n, path_of(file, id.behind(first))) }
        self.record(ErrorKind.TwoItems, id, other.n)
    }

    // An error of a `use` line about what it names.
    fn fail_use(inout self, kind: ErrorKind, id: RowId, other: u32, path: Slice[u32]) -> Target {
        self.record_path(kind, id, other, path)
        self.rows[checked id].flags |= WRONG
        let _ = self.broken.insert(self.rows[checked id].name)
        Target.Nothing
    }

    fn find(inout self, id: RowId, found: loader.UseTarget, path: Slice[u32]) -> Target {
        let module = ModuleId.of_program(found.module.to_usize())
        if found.is_whole { return Target.Module(module) }
        let item = self.item(module, self.rows[checked id].name)
        if item == NO_ROW { return self.fail_use(ErrorKind.NoItem, id, module.n, path) }
        let is_visible = self.rows[checked item].flags & PUB != 0 || self.module(self.rows[checked id]) == module
        if is_visible { Target.Row(item) } else { self.fail_use(ErrorKind.Private, id, item.n, path) }
    }

    fn find_std(inout self, id: RowId, path: Slice[u32]) -> Target {
        if path.len() < 2 { return self.fail_use(ErrorKind.OnlyStd, id, NONE, path) }
        let module = path[1]
        if module == names.CORE { return self.fail_use(ErrorKind.Core, id, NONE, path[..2]) }
        let item = self.std_item(path[checked path.len() - 1])
        let is_module = self.is_std_module(module)
        if is_module && path.len() == 2 { return Target.StdModule(module) }
        if is_module && path.len() == 3 && item != NO_ROW && self.std_name(item) == module { return Target.Row(item) }
        if item != NO_ROW && self.std_name(item) == names.CORE { return self.fail_use(ErrorKind.AlwaysThere, id, item.n, path[..0]) }
        if is_module { self.fail_use(ErrorKind.NoStdItem, id, item.n, path) } else { self.fail_use(ErrorKind.NoStdModule, id, item.n, path[..2]) }
    }

    pub fn is_std_module(self, name: u32) -> bool {
        for f in self.files.as_slice() {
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
        for f in self.files.as_slice() {
            if f.module != STD { break }
            if f.std_name == last || f.std_name == names.CORE { continue }
            if !is_first { buf.push_str(", ") }
            buf.write_format(f"`std.{all.name(f.std_name)}`")
            last = f.std_name
            is_first = false
        }
    }

    pub fn push_std_names(self, module: u32, all: Names, inout buf: String) {
        buf.write_format(f"`std.{all.name(module)}` has ")
        var is_first = true
        // In the order of Rust, by the names of its kinds.
        for kind in STD_KINDS[..] {
            var found = List[Str].new()
            for row in self.rows.as_slice() {
                let f = self.files[checked row.file]
                if f.module != STD { break }
                if f.std_name == module && row.kind == kind && row.owner == NO_ROW && row.flags & PUB != 0 { found.push(all.name(row.name)) }
            }
            found.sort()
            for name in found {
                if !is_first { buf.push_str(", ") }
                buf.write_format(f"`{name}`")
                is_first = false
            }
        }
    }

    // The errors as they are shown, in the order in which they were found, each with the number of its module in
    // `Program.modules`. `heads.reports` sorts them.
    pub fn reports(self, program: Program, all: Names) -> List[(usize, Report)] {
        var reports = List[(usize, Report)].with_capacity(self.errors.len())
        for e in self.errors {
            let module = self.module(self.rows[checked e.row]).place()
            reports.push((module, self.report(e, program, program.modules[checked module].file, all)))
        }
        reports
    }

    fn report(self, e: DeclError, program: Program, file: File, all: Names) -> Report {
        let row = self.rows[checked e.row]
        let name = all.name(e.name)
        let span = if e.node == NONE {
            span_of(file, self.part(e.at), all)
        } else {
            let part = file.tree.parts[checked self.part(e.at)]
            let node = file.tree.node(part, e.node)
            file.span(part, node.first, node.last, all)
        }
        var path = List[u32].new()
        if row.kind == NodeKind.Use {
            for name in path_of(file, self.part(e.row)) { path.push(name) }
        }
        var (text, hint) = (String.new(), String.new())
        var code = Code.E0007
        match e.kind {
            ErrorKind.Attribute => {
                let made = attributes.report(file, file.tree.parts[checked self.part(e.at)], self.mistakes[checked e.other.to_usize()], all)
                code = made.0
                text.push_str(made.1.as_str())
                if made.2.is_empty() { return Report.new(code, text.as_str(), None, span) }
                hint.push_str(made.2)
            }
            ErrorKind.DerivesNothing => {
                code = Code.E0028
                text.push_str("`@derive` requires at least one trait name (e.g. `@derive(Eq, Debug)`)")
                hint.push_str(DERIVED)
            }
            ErrorKind.DerivesUnknown => {
                code = Code.E0028
                text.write_format(f"unknown `@derive` trait `{name}` (supported: `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Clone`, `Copy`, `Encode`, `Decode`, `Id`)")
                hint.push_str(if e.name == names.COPYABLE { "in KS-Lang this is `Clone`" } else { DERIVED })
            }
            ErrorKind.DerivesNoType => {
                code = Code.E0028
                text.push_str("`@derive` is only supported on `type` structs and `enum` definitions")
                hint.push_str(DERIVED)
            }
            ErrorKind.NameUseless => {
                code = Code.E0028
                let what = if row.kind == NodeKind.Enum { "variant" } else { "field" }
                text.write_format(f"`@name` of the {what} `{name}` does nothing: the type derives neither `Encode` nor `Decode`")
                hint.push_str("write `@derive(Encode, Decode)` in front of the type, or remove `@name`")
            }
            ErrorKind.NameText => {
                code = Code.E0028
                let what = if row.kind == NodeKind.Enum { "variant" } else { "field" }
                text.write_format(f"the name outside of the {what} `{name}` is empty, or has a `\"`, a `\\` or a control character in it")
                hint.push_str("every format writes the name as it is; use other characters")
            }
            ErrorKind.NameTwice => {
                code = Code.E0028
                let what = if row.kind == NodeKind.Enum { "variant" } else { "field" }
                text.write_format(f"another {what} has the name that `@name` gives to `{name}`")
                hint.push_str(if row.kind == NodeKind.Enum { "give each variant another name" } else { "give each field another name" })
            }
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
                let owner = if e.name <= names.NONE_VARIANT { "Option" } else { "Result" }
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
                let first = path_of(file, self.part(RowId(n: e.other)))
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
            ErrorKind.Twice => {
                text.write_format(f"duplicate {TWICE[checked e.other.to_usize()]} `{name}`")
                hint.push_str("rename one of the duplicate definitions")
            }
            ErrorKind.Main => {
                code = Code.E0006
                text.push_str("`main` has no parameters and returns nothing")
                hint.push_str("write `fn main() { ... }`; read the arguments with `io.args()`, and handle an error in `main`")
            }
            ErrorKind.TraitGeneric => {
                code = Code.E0014
                text.write_format(f"trait `{name}` cannot have type parameters")
                hint.write_format(f"write `type {all.name(e.other)}` in the trait: each `impl` gives it a type")
            }
            ErrorKind.Word => {
                let of = if e.name == names.CLONE_METHOD { "Clone" } else { "Drop" }
                text.write_format(f"duplicate name `{name}`: `x.{name}()` always means the `{name}` of the trait `{of}`")
                hint.write_format(f"write `impl {of} for ...`, or choose another name")
            }
            ErrorKind.Private => {
                code = Code.E0021
                let item = self.rows[checked RowId(n: e.other)]
                let module = program.modules[checked self.module(item).place()].name.as_str()
                text.write_format(f"{kind_text(item.kind)} `{name}` in module `{module}` is private")
                hint.push_str("mark the item or method with `pub` in its defining module")
            }
            ErrorKind.NoItem => {
                code = Code.E0020
                let mp = ModuleId(n: e.other).place()
                if e.other != NONE && mp < program.modules.len() {
                    text.write_format(f"no item `{name}` in module `{program.modules[checked mp].name}`")
                } else {
                    text.write_format(f"no item `{name}` in unknown module")
                }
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
                if e.other != NONE { return self.elsewhere(text.as_str(), RowId(n: e.other), span, all) }
                self.push_std_modules(all, &hint)
                hint.push_str("; everything else in it needs no `use`")
            }
            ErrorKind.NoStdItem => {
                code = Code.E0020
                text.write_format(f"no item `{joined(path[checked 2..], all)}` in module `std.{all.name(path[checked 1])}`")
                if e.other != NONE { return self.elsewhere(text.as_str(), RowId(n: e.other), span, all) }
                self.push_std_names(path[checked 1], all, &hint)
            }
        }
        Report.hinted(code, text.as_str(), hint.as_str(), span)
    }

    // The name is in another module of std.
    fn elsewhere(self, text: Str, item: RowId, span: Span, all: Names) -> Report {
        let line = f"use std.{all.name(self.std_name(item))}.{all.name(self.rows[checked item].name)}".to_string()
        let hint = f"write `{line}`".to_string()
        Report.hinted(Code.E0020, text, hint.as_str(), span).replacing(hint.as_str(), line.as_str())
    }
}

// Type parameters of a trait, and all that `main` cannot have.
fn find_head_error(t: Tree, i: usize, is_root: bool) -> Option[NameError] {
    let part = t.parts[checked i]
    let decl = t.declaration(part)
    if decl.kind != NodeKind.Trait && (!is_root || decl.kind != NodeKind.Fn || decl.a != names.MAIN) { return None }
    let has_generics = t.generics(part, decl).1 > 0
    if decl.kind == NodeKind.Trait {
        if !has_generics {
            for k in i + 1..i + 1 + part.members.to_usize() {
                let method = t.parts[checked k]
                let of = t.declaration(method)
                if of.kind != NodeKind.Fn || (of.a != names.CLONE_METHOD && of.a != names.DROP_METHOD) { continue }
                let (from, count) = t.inside(method, of)
                if count == 0 || !is_self(t.node(method, t.number(method, from)).kind) { continue }
                return Some(NameError(kind: ErrorKind.Word, part: k, other: NONE, name: of.a, node: method.node_count - 1))
            }
            return None
        }
        let first = t.number(part, t.generics(part, decl).0)
        return Some(NameError(kind: ErrorKind.TraitGeneric, part: i, other: t.node(part, first).a, name: decl.a, node: first))
    }
    let result = t.number(part, decl.b + 1)
    var is_result = false
    if result != NONE {
        let ty = t.node(part, result)
        is_result = ty.kind != NodeKind.UnitType && !((ty.kind == NodeKind.NameType || ty.kind == NodeKind.AppType) && ty.a == names.NEVER)
    }
    if !is_result && !has_generics && t.inside(part, decl).1 == 0 { return None }
    Some(NameError(kind: ErrorKind.Main, part: i, other: NONE, name: decl.a, node: if is_result { result } else { NONE }))
}

// What can be there twice, for `twice_of`.
comptime let TWICE: Array[Str, 5] = ["type parameter", "parameter", "variant", "associated type", "method"]

fn twice_of(kind: NodeKind) -> u32 {
    match kind {
        NodeKind.Generic => 0,
        NodeKind.Param => 1,
        NodeKind.Variant => 2,
        NodeKind.AssocType => 3,
        _ => 4,
    }
}

pub fn is_self(kind: NodeKind) -> bool {
    kind == NodeKind.SelfParam || kind == NodeKind.InoutSelfParam || kind == NodeKind.MoveSelfParam || kind == NodeKind.ComptimeSelfParam
}

// The first type parameter in part `i` with the name of a built-in type.
fn built_in_generic(t: Tree, i: usize) -> Option[NameError] {
    let part = t.parts[checked i]
    let (at, count) = t.generics(part, t.declaration(part))
    for g in 0..count {
        let node = t.number(part, at + g)
        let generic = t.node(part, node)
        if generic.kind == NodeKind.AssocBound { continue }
        match check_name(NodeKind.Type, generic.a) {
            // These may have the name of a variant.
            Some(ErrorKind.Variant) => {}
            Some(kind) => return Some(NameError(kind: kind, part: i, other: NONE, name: generic.a, node: node)),
            None => {}
        }
    }
    None
}

comptime let STD_KINDS: Array[NodeKind, 6] = [NodeKind.ComptimeLet, NodeKind.Enum, NodeKind.ExternFn, NodeKind.Fn, NodeKind.Trait, NodeKind.Type]

pub fn kind_text(kind: NodeKind) -> Str {
    match kind {
        NodeKind.Type => "type",
        NodeKind.Enum => "enum",
        NodeKind.Trait => "trait",
        NodeKind.Fn => "function",
        NodeKind.ExternFn => "extern function",
        NodeKind.ExternLet => "extern global",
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

// Whether a text can be a name outside of the program: every format writes it as it is.
fn is_outside_name(text: Str) -> bool {
    for b in text.as_bytes() { if b < 32 || b == 127 || b == 34 || b == 92 { return false } }
    !text.is_empty()
}

// Whether a field without attributes has this name in the source.
fn is_called(file: File, part: tree.Part, field: tree.Node, text: Str) -> bool {
    let token = part.token + field.first + (if field.kind == NodeKind.PubFieldDef { 1 } else { 0 })
    let rest = file.src.as_bytes()[checked file.tokens.list[checked token.to_usize()].start.to_usize()..]
    let is_there = rest.len() > text.byte_len() && rest[checked ..text.byte_len()] == text.as_bytes()
    is_there && !is_word_byte(rest[checked text.byte_len()])
}
