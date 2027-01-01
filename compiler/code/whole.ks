// What all threads of code generation read: the program with its finished units, where values are in memory, and what is known of each function.
//
//     let whole = Whole.of(move p, move middle, move sources, move names, options)

use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls
use check.decl.decls.STD
use check.body.check_exprs.is_number
use check.decl.heads.Sources
use check.ty.check_types
use check.ty.check_types.Item
use check.ty.check_types.Kind
use code.constants
use code.layouts
use code.layouts.Layouts
use code.modules
use code.modules.Modules
use code.shown_names
use code.stops
use code.emit_versions
use code.emit_waits
use code.emit_waits.Plan
use code.stops.Stops
use code.target.Abilities
use code.target.SystemKind
use code.tests
use code.tests.Check
use finish.compile_pipeline.Middle
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Unit
use mir.known
use mir.lower_program.Program
use prove.unproven
use parse.files
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// The number of the module that has `main`.

// What a program does when a number is too large for its type.
@derive(Copy, Eq)
pub enum Overflow {
    Wrap,
    // It stops, but not in std.
    Stop,
    StopInStd,
}

// What the program is made for.
pub type Target {
    pub system: SystemKind,
    // The texts of LLVM for the CPU and what it can do.
    pub cpu: String,
    pub features: String,
    pub can: Abilities,
    // The CPU is the one that the compiler runs on.
    pub is_host: bool,
    // How large a module is, or 0 for the usual size, and one module for a program that is not large. `modules.WHOLE` splits none.
    pub module_size: u32,
    pub overflow: Overflow,
    // Whether the program counts what it allocates and frees.
    pub counts: bool,
    // Each value has memory of its own, to look for mistakes of `in_place.ks`.
    pub copies: bool,
    // What it says of its lines and variables: see `debug.ks`.
    pub debug: u32,
    // Without the sorts of std for AVX2.
    pub sorts_plainly: bool,
    // The functions get their names, for people who read the text of LLVM.
    pub is_named: bool,
    // Whether it runs the tests, and not `main`.
    pub tests: bool,
    // Those of all modules, not only of the first.
    pub tests_all: bool,
    // Keep runtime checks for proven goals (`KSC_CHECK_PROOFS=1`).
    pub check_proofs: bool,
    // Building a library (`--lib` or `--lib=static`): no `main`, only `@export pub fn` visible.
    pub is_lib: bool,
    pub is_shared: bool,
    // Memory checking (`--check-memory`: ASan on Linux, guard-page allocator on Windows).
    pub check_memory: bool,
}

// What a call has to know of a function.
@derive(Copy)
pub type Head {
    // The row that declares it, or `NO_ROW` for one that the compiler made.
    pub row: RowId,
    // C knows it by a name.
    pub is_export: bool,
    // It gives its result by memory of the caller: the first parameter.
    pub gives_memory: bool,
    // The last parameter is the place of the caller: see `stops.ks`.
    pub has_caller: bool,
    pub is_cold: bool,
    pub is_never_inline: bool,
    pub is_always_inline: bool,
}

pub type Whole {
    pub p: Program,
    pub middle: Middle,
    pub s: Sources,
    pub all: Names,
    pub layouts: Layouts,
    pub options: Target,
    pub heads: List[Head],
    pub stops: Stops,
    // Those that wait.
    pub plans: List[Plan],
    // By unit: its number in `plans`, or `NONE`.
    pub plan_of: List[u32],
    // The units of the functions of std that the compiler calls: `PUSH_HANDLE`, and those from `BLOCK_ON` to `CELL_GIVE` and from `MEMORY_ALLOC` to `MEMORY_DEALLOC`.
    pub own_units: Map[u32, u32],
    // The constants that kernels of `par for` capture: see `constants.ks`.
    pub captured: Map[u64, (u32, u32)],
    // The units with versions, and which: see `versions.ks`.
    pub versions: Map[u32, u32],
    // Which module each unit is in.
    pub modules: Modules,
    // The unit that starts the program, or `NONE`.
    pub main: u32,
    // For `ksc test`: the units with `@test`, and what `@reference` compares.
    pub tests: List[u32],
    pub checks: List[Check],
}

impl Whole {
    pub fn of(move p: Program, move middle: Middle, move s: Sources, move all: Names, move options: Target) -> Whole {
        let layouts = Layouts.of(p, s)
        var whole = Whole(p: p, middle: middle, s: s, all: all, layouts: layouts, options: options, heads: List.new(), stops: Stops.new(), plans: List.new(), plan_of: List.new(), own_units: Map.new(), captured: Map.new(), versions: Map.new(), modules: Modules.empty(), main: NONE, tests: List.new(), checks: List.new())
        whole.find_versions()
        for i in 0..whole.unit_count() {
            let head = whole.new_head(i.wrapping_to_u32())
            whole.heads.push(move head)
        }
        let found = Stops.of(whole)
        for i in 0..whole.heads.len() { whole.heads[i].has_caller = found.has_caller[checked i] }
        whole.stops = found
        whole.find_own()
        if whole.options.tests {
            whole.main = NONE
            whole.tests = tests.functions(whole)
            whole.checks = tests.find(whole)
        }
        whole.captured = constants.find(whole)
        whole.plan_of = List[u32].filled(whole.unit_count(), NONE)
        for i in 0..whole.unit_count().wrapping_to_u32() { if emit_waits.does_wait(whole, i) { emit_waits.plan(&whole, i) } }
        whole.modules = modules.plan(whole, whole.options.module_size)
        whole
    }

    pub fn unit_count(self) -> usize {
        self.middle.made.units.len()
    }

    // The finished unit, and its lists.
    pub fn unit(self, number: u32) -> Unit {
        self.middle.done[checked number.to_usize()].last
    }

    pub fn lists(self, number: u32) -> let Lists {
        self.middle.lists_of(number.to_usize())
    }

    // Whether the program can start at the unit, or C can call it.
    pub fn is_start(self, unit: u32) -> bool {
        // The runner of `@reference` makes lists.
        unit == self.main || self.head(unit).is_export || self.is_tested(unit) || (!self.checks.is_empty() && unit == self.own(names.MEMORY_ALLOC))
    }

    pub fn is_tested(self, unit: u32) -> bool {
        self.tests.contains(unit) || self.checks.iter().any(fn(check) => check.fast == unit || check.plain == unit)
    }

    // Whether the unit stops if a number is too large for its type.
    pub fn stops_overflow(self, unit: u32) -> bool {
        if self.options.overflow == Overflow.Wrap { return false }
        let row = self.head(unit).row
        if row == NO_ROW { return false }
        if self.options.overflow == Overflow.Stop { return !self.is_in_std(row) }
        self.all.name(self.p.checked_program.heads.decls.rows[checked row].name).find("wrapping_").is_none()
    }

    fn find_versions(inout self) {
        // On ARM there is one version of each function.
        if self.options.is_host || self.options.system.platform().cpu.is_arm { return }
        for unit in 0..self.unit_count().wrapping_to_u32() {
            let row = self.row_of(unit)
            if row == NO_ROW || self.unit(unit).inner != NONE { continue }
            let which = emit_versions.of_row(self.p.checked_program.heads, self.s, row, self.options.can)
            if which != 0 { let _ = self.versions.insert(unit, which) }
        }
        self.layouts.has_versions = !self.versions.is_empty()
    }

    fn find_own(inout self) {
        for unit in 0..self.unit_count().wrapping_to_u32() {
            let row = self.head(unit).row
            if row == NO_ROW || !self.is_in_std(row) || self.unit(unit).inner != NONE { continue }
            let name = self.p.checked_program.heads.decls.rows[checked row].name
            if name == names.PUSH_HANDLE || (name >= names.BLOCK_ON && name <= names.CELL_GIVE) || (name >= names.MEMORY_ALLOC && name <= names.MEMORY_DEALLOC) { let _ = self.own_units.insert(name, unit) }
        }
    }

    // The unit of a function of std by its name.
    pub fn own(self, name: u32) -> u32 {
        self.own_units.get(name).unwrap()
    }

    pub fn plan(self, unit: u32) -> let Plan {
        self.plans[checked self.plan_of[checked unit.to_usize()].to_usize()]
    }

    // What is known about a parameter: see `alias.ks`.
    pub fn facts_of(self, unit: u32, number: u32) -> u8 {
        let first = if unit == 0 { 0u32 } else { self.middle.facts.param_ends[checked unit.to_usize() - 1] }
        self.middle.facts.params[checked (first + number).to_usize()]
    }

    pub fn item(self, ty: u32) -> Item {
        self.p.checked_program.heads.pool.item(ty)
    }

    pub fn is_enum(self, ty: u32) -> bool {
        let of = self.item(ty)
        of.kind == Kind.Declared && self.p.checked_program.heads.decls.rows[checked of.row()].kind == NodeKind.Enum
    }

    // Whether it is the type of std with this name.
    pub fn is_std(self, ty: u32, name: u32) -> bool {
        let of = self.item(ty)
        of.kind == Kind.Declared && of.row() == self.p.checked_program.heads.decls.std_item(name)
    }

    pub fn head(self, unit: u32) -> Head {
        self.heads[checked unit.to_usize()]
    }

    // The type of the result.
    pub fn result(self, unit: u32) -> u32 {
        let u = self.unit(unit)
        self.lists(unit).ty(u, self.lists(unit).local(u, mir_types.RESULT).ty)
    }

    // The type and the flags of a parameter.
    pub fn param(self, unit: u32, number: u32) -> (u32, u32) {
        let u = self.unit(unit)
        let of = self.lists(unit).local(u, number + 1)
        (self.lists(unit).ty(u, of.ty), of.flags)
    }

    // The declaration that the code of a unit is in, or `NO_ROW`.
    pub fn row_of(self, unit: u32) -> RowId {
        let body = self.unit(unit).body
        if body == NONE { NO_ROW } else { self.p.checked_program.bodies.bodies[checked body.to_usize()].row }
    }

    pub fn is_in_std(self, row: RowId) -> bool {
        self.p.checked_program.heads.decls.module(self.p.checked_program.heads.decls.rows[checked row]) == STD
    }

    fn new_head(inout self, number: u32) -> Head {
        let u = self.unit(number)
        let row = self.row_of(number)
        let is_function = u.body != NONE && u.inner == NONE
        let has_export = is_function && self.p.checked_program.heads.has_attribute(self.s, row, names.EXPORT)
        let is_export = if has_export && self.options.is_lib {
            self.p.checked_program.heads.decls.rows[checked row].flags & decls.PUB != 0
        } else { has_export }
        let result = self.result(number)
        if !self.options.is_lib && is_function && self.p.checked_program.heads.decls.module(self.p.checked_program.heads.decls.rows[checked row]) == ROOT && self.p.checked_program.heads.decls.rows[checked row].owner == NO_ROW && self.p.checked_program.heads.decls.rows[checked row].name == names.MAIN { self.main = number }
        Head(
            row: row, is_export: is_export, gives_memory: !is_export && self.layouts.is_returned_in_memory(self.p, result), has_caller: false,
            is_cold: is_function && self.is_cold(row),
            is_never_inline: is_function && (self.p.checked_program.heads.has_attribute(self.s, row, names.NOINLINE) || self.compares_much(u.item)),
            is_always_inline: u.body == NONE && self.drop_steps(u.item) <= stops.FEW_STEPS,
        )
    }

    // `@cold` of a method is only a flag of it.
    fn is_cold(self, row: RowId) -> bool {
        let at = self.p.checked_program.heads.spot(self.s, row)
        at.decl.kind == NodeKind.Fn && self.s.file(at.which).tree.number(at.part, at.decl.b) & tree.COLD != 0
    }

    // Whether it compares the fields of an enum, for `eq` by `@derive`, and they are more than four numbers. With so much code in it `eq` would no
    // longer be inlined, not even for a variant without fields.
    fn compares_much(self, item: u32) -> bool {
        // The method of the trait: the body is that of the type.
        let row = self.item(item).row()
        if self.item(item).kind != Kind.FnItem || row == NO_ROW { return false }
        let of = self.p.checked_program.heads.decls.rows[checked row]
        if of.owner == NO_ROW || of.owner != self.p.checked_program.heads.decls.std_item(names.EQ) { return false }
        let args = self.p.checked_program.heads.pool.list(self.item(item))
        if args.len() != 2 || !self.is_enum(args[checked 0]) { return false }
        let fields = self.p.known.fields(args[checked 0])
        fields.len() > 4 || !fields.iter().all(fn(ty) => is_number(ty) || ty == check_types.BOOL || ty == check_types.CHAR)
    }

    // About how many calls and branches it takes to drop a value, if all of them stand in one function. Rust writes few of them out at each place.
    fn drop_steps(self, ty: u32) -> u32 {
        if !self.p.has(ty, known.DROPS) { return 0 }
        var steps = if self.is_enum(ty) { 1u32 } else { 0 }
        if self.p.has(ty, known.OWN_DROP) { steps += 1 }
        let of = self.item(ty)
        if of.kind == Kind.BoxedFn { return 1 }
        if of.kind == Kind.Array { return self.drop_steps(of.a) + 1 }
        for field in self.p.known.fields(ty) {
            steps += self.drop_steps(field)
            if steps > stops.FEW_STEPS { return steps }
        }
        steps
    }

    // The text in the attribute `name` of a declaration.
    pub fn name_in(self, row: RowId, name: u32) -> String {
        let at = self.p.checked_program.heads.spot(self.s, row)
        files.text_at(self.s.file(at.which), at.part, self.s.file(at.which).tree.node(at.part, self.p.checked_program.heads.attribute(self.s, row, name)).last - 1).to_string()
    }

    pub fn export_name(self, row: RowId) -> String {
        self.p.checked_program.heads.export_name(self.s, row, self.all)
    }

    // The condition with this number that a function requires, as it is written.
    pub fn requirement(self, item: u32, fact: u32) -> String {
        let row = if self.item(item).kind == Kind.FnItem { self.item(item).row() } else { self.row_of(self.middle.summaries.unit_of(item)) }
        let at = self.p.checked_program.heads.spot(self.s, row)
        unproven.condition(self.s.file(at.which), at.part, self.s.file(at.which).tree.number(at.part, at.decl.b + 2), self.all, fact)
    }

    // Whether `.clone()` does no more than copy a value: it has nothing to drop, and nobody wrote a `clone` for a part of it.
    pub fn copies_bits(self, ty: u32) -> bool {
        if self.p.has(ty, known.DROPS) { return false }
        !self.any_part(ty, fn(whole: Whole, row: RowId) -> bool {
            whole.p.checked_program.heads.impls.of_trait(whole.p.checked_program.heads.decls.std_item(names.CLONE), row.n) != NO_ROW && !whole.p.checked_program.heads.derives(whole.s, row, names.CLONE) && !whole.p.checked_program.heads.derives(whole.s, row, names.COPY)
        })
    }

    // Whether others may write a part of a value while it is lent.
    pub fn has_cell(self, ty: u32) -> bool {
        self.any_part(ty, fn(whole: Whole, row: RowId) -> bool => row == whole.p.checked_program.heads.decls.std_item(names.UNSAFE_CELL))
    }

    // Whether `is_so` holds for the declaration of the type or of a part of it.
    fn any_part(self, ty: u32, is_so: fn(Whole, RowId) -> bool) -> bool {
        var todo = List[u32].new()
        todo.push(ty)
        var i = 0usize
        while i < todo.len() {
            let of = self.item(todo[i])
            i += 1
            if of.kind == Kind.Declared && is_so(self, of.row()) { return true }
            if of.kind == Kind.Array {
                if !todo.contains(of.a) { todo.push(of.a) }
                continue
            }
            if of.kind != Kind.Declared && of.kind != Kind.Tuple && of.kind != Kind.Closure { continue }
            for field in self.p.known.fields(todo[i - 1]) { if !todo.contains(field) { todo.push(field) } }
        }
        false
    }

    // Numbers, `bool`, `char`, and types, tuples and short arrays of them. Not an `enum`, whose fields may have no value.
    pub fn is_plain(self, ty: u32) -> bool {
        if ty < check_types.FIXED_COUNT { return ty >= check_types.BOOL && ty <= check_types.F64 }
        let of = self.item(ty)
        if of.kind == Kind.Simd { return true }
        if of.kind == Kind.Array { return layouts.length_of(self.p, of.b) <= 8 && self.is_plain(of.a) }
        if self.is_enum(ty) || (of.kind != Kind.Declared && of.kind != Kind.Tuple) { return false }
        self.p.known.fields(ty).iter().all(fn(field) => self.is_plain(field))
    }
}
