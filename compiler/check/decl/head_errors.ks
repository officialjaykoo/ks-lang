// Errors in the heads of declarations: a kind with a place, names and types while they are checked, and the text at the end.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.errors.TextEdit
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.attributes
use check.decl.c_calls
use check.ty.check_copies
use check.decl.decls
use check.decl.decls.STD
use check.decl.decls.Target
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.diag.shown_types.push_marks
use check.diag.reports
use check.ty.abilities.is_value
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.lexer.TokenKind
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy, Eq, Show)
pub enum ErrorKind {
    UnknownType, // `other` is the qualifier
    UnknownTrait,
    UnknownModule,
    ParamArgs,
    MemberArgs,
    BuiltInArgs,
    Never,
    // `Slice` and `SliceMut` without one argument, and `Array`, `Simd` and `Mask` without two.
    OneArg,
    TwoArgs,
    // The first argument of one of these is a value.
    NoType,
    // A view in `Slice` or `Array`.
    ViewInView,
    ViewInArray,
    Length,
    Element,
    Lanes, // `ty` is the number
    Marks, // `other` are the marks
    ArgCount, // `other` is the row
    NoStdItem, // `other` is the module of std
    NoTypeIn, // `other` is the module
    NoTraitIn, // the same
    Private, // `other` is the row
    NoMember, // `ty` has no associated type `name`
    NoTrait, // `ty` lacks the trait `other`, which type parameter `name` asks for
    NoTraitPart, // the same for part `name` of a tuple
    NoIo, // the same for parameter `name: Io`
    NoMarker, // the same for `Sendable` and `Sync`
    NotSendable, // `name` is `Mutex` or `RwLock`
    NoValue, // `ty` for `comptime` parameter `name`
    GotValue, // a value for type parameter `name`
    // About `T.Item` of `name`, with `other` for the rest in `assocs`.
    AssocNoTrait,
    AssocOther,
    // `@derive(Copy)`: part `name` has the type `ty`, or one that is called `other`, or the type has a `Drop`.
    NotCopy,
    PartNotCopy,
    CopyDrops,
    MemberCycle, // `name` of `ty` stands for itself
    NoBound, // `other` is the type parameter
    ElementOf, // `name` is an associated type of the parameter `other`, and has the bound `SimdElem`
    MissingUse, // `other` is the row
    NoFnIn, // `other` is the module
    // `other` is the row, and `name` its field or variant.
    InField,
    InVariant,
    InResult,
    TestHead,
    TakesFn, // the function `name` of a type
    TakesBoth, // the function `name`
    // A type that contains itself: `ty` through `other`. With an `enum` in between, which can end it, or without.
    NoSize,
    NoEnd,
    Endless,
    // An expression that runs at compile time: `other` is the place in `Early.faults`.
    InValue,
    NoColumns, // the `@soa` type `name` has no fields
    // `ty` cannot be in a C function: `other` is one of the places in `c_calls.ks`.
    CType,
    // The function `name` has `@export`.
    ExportGeneric,
    ExportMarks,
    // The C function `name` is known with other types: from the row `other`, or as `RUNTIME[ty]`.
    CNames,
    // `other` is the function that has the name for C before it.
    TwoExports,
    CRuntime,
}

@derive(Copy)
pub type HeadError {
    // In a body, the first and last token of the statement that ends with it, or `NONE`; `HIDDEN` for one that is not shown.
    pub from: u32,
    pub to: u32,
    pub kind: ErrorKind,
    // Its part has the node, or it is about all of the row if that is `NO_ROW`.
    pub row: RowId,
    pub node: u32,
    pub name: u32,
    pub other: u32,
    pub ty: u32,
    // Where in `fixes` the types are that need `@derive(Copy)`, or `NONE`.
    pub fix: u32,
    // It is about the types of an instance, and not about what the bounds say.
    pub is_of_instance: bool,
}

// The rest of an error about a bound of `T.Item`.
@derive(Copy)
pub type AssocError {
    // `Item`.
    pub name: u32,
    // The trait, or the type that the bound asks for and the one that has the associated type.
    pub wanted: u32,
    pub of: u32,
}

comptime let HIDDEN: u32 = 0xFFFF_FFFE

// Whether it is about the attribute `@derive(Copy)`.
pub fn is_of_copy(kind: ErrorKind) -> bool {
    kind == ErrorKind.CopyDrops || kind == ErrorKind.NotCopy || kind == ErrorKind.PartNotCopy
}

comptime let RACE_HINT: Str = "use `move` captures of `Sendable` values for `thread_spawn`, or share via `Mutex[T]`, `RwLock[T]`, or `Atomic*` inside `thread_scope`/`task_group`"

impl Heads {
    // How many errors there are, for `end_errors`.
    pub fn error_count(self) -> usize {
        self.errors.len()
    }

    // Whether there is one of `row` since there were `count`.
    pub fn has_error(self, count: usize, row: RowId) -> bool {
        self.errors[checked count..].iter().any(fn(e) => e.row == row)
    }

    // The errors of a statement of `row` from `count` on: they end with it, from token `from` to `to`. They go away if it uses
    // something that failed before.
    pub fn end_errors(inout self, count: usize, row: RowId, from: u32, to: u32, is_shown: bool) {
        for i in count..self.errors.len() {
            if self.errors[i].row != row || self.errors[i].from != NONE { continue }
            self.errors[i].from = if is_shown { from } else { HIDDEN }
            self.errors[i].to = to
        }
    }

    // Hides the errors at the node since there were `count`: one that the check of the body found there comes first.
    pub fn hide_errors(inout self, count: usize, row: RowId, node: u32) {
        for i in count..self.errors.len() { if self.errors[i].row == row && self.errors[i].node == node { self.errors[i].from = HIDDEN } }
    }

    // Hides all errors of a row since there were `count`.
    pub fn hide_from(inout self, count: usize, row: RowId) {
        for i in count..self.errors.len() { if self.errors[i].row == row { self.errors[i].from = HIDDEN } }
    }

    pub fn fail(inout self, s: Sources, at: Place, kind: ErrorKind, node: u32, name: u32, other: u32, ty: u32) -> Result[u32, Fail] {
        if at.is_shown {
            let e = HeadError(from: NONE, to: NONE, kind: kind, row: at.row, node: node, name: name, other: other, ty: ty, fix: NONE, is_of_instance: self.by.is_some())
            if !self.unsure.is_empty() && self.mentions(e, fn(n: u32) -> bool => self.unsure.contains(n)) { return Err(Fail.Open) }
            if self.mentions(e, fn(n: u32) -> bool => self.decls.is_broken(n)) { return Err(Fail.Reported) }
            let bound = if kind == ErrorKind.NoTrait || kind == ErrorKind.NoTraitPart { self.decls.rows[checked RowId(n: other)].name } else { NONE }
            var fix = NONE
            if kind == ErrorKind.NotCopy || ((bound == names.COPY || bound == names.CLONE) && self.lang(s, RowId(n: other)).0 == bound) {
                fix = self.copy_fix(s, at.module, ty)?
            }
            self.errors.push(HeadError(from: NONE, to: NONE, kind: kind, row: at.row, node: node, name: name, other: other, ty: ty, fix: fix, is_of_instance: self.by.is_some()))
        }
        Err(Fail.Reported)
    }

    // The same where a row is asked for.
    pub fn fail_row(inout self, s: Sources, at: Place, kind: ErrorKind, node: u32, name: u32, other: u32, ty: u32) -> Result[RowId, Fail] {
        let _ = self.fail(s, at, kind, node, name, other, ty)?
        Ok(NO_ROW)
    }

    // Which types of the program need `@derive(Copy)` so that `ty` is `Copy`, for `with_copy_fix`. `NONE` if that is not enough.
    pub fn copy_fix(inout self, s: Sources, module: ModuleId, ty: u32) -> Result[u32, Fail] {
        let rows = check_copies.lacking(&self, s, module, ty)?
        if rows.is_empty() { return Ok(NONE) }
        let fix = self.fixes.len().wrapping_to_u32()
        self.fixes.push(rows.len().wrapping_to_u32())
        for row in rows { self.fixes.push(row) }
        Ok(fix)
    }

    // Whether one of the names in the message is such a name.
    fn mentions(self, e: HeadError, is_one: fn(u32) -> bool) -> bool {
        if is_one(e.name) || (e.ty != check_types.ERROR && e.kind != ErrorKind.Lanes && e.kind != ErrorKind.CRuntime && self.has_name(e.ty, is_one)) { return true }
        match e.kind {
            ErrorKind.InField => is_one(self.decls.rows[checked RowId(n: e.other)].name),
            ErrorKind.InVariant => is_one(self.decls.rows[checked RowId(n: e.other)].name),
            ErrorKind.NoTrait => is_one(self.decls.rows[checked RowId(n: e.other)].name),
            ErrorKind.NoTraitPart => is_one(self.decls.rows[checked RowId(n: e.other)].name),
            ErrorKind.NoMarker => is_one(self.decls.rows[checked RowId(n: e.other)].name),
            ErrorKind.NotCopy => is_one(self.decls.rows[checked e.row].name),
            ErrorKind.CType => (e.other == c_calls.PARAM || e.other == c_calls.RESULT || e.other == c_calls.FIELD) && is_one(self.decls.rows[checked e.row].name),
            ErrorKind.PartNotCopy => is_one(e.other) || is_one(self.decls.rows[checked e.row].name),
            _ => false,
        }
    }

    // Whether the text of a type has the name of a declaration that is wrong.
    pub fn names_broken(self, ty: u32) -> bool {
        self.has_name(ty, fn(name: u32) -> bool => self.decls.is_broken(name))
    }

    // Whether one of the names in the text of the type is such a name.
    pub fn has_name(self, ty: u32, is_one: fn(u32) -> bool) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => {
                if ty == check_types.STR { return is_one(names.STR_TYPE) }
                ty >= check_types.BOOL && ty <= check_types.F64 && is_one(ty - check_types.BOOL + names.BOOL)
            }
            Kind.Slice => is_one(names.SLICE) || self.has_name(item.a, is_one),
            Kind.SliceMut => is_one(names.SLICE + 1) || self.has_name(item.a, is_one),
            Kind.Array => is_one(names.SLICE + 2) || self.has_name(item.a, is_one),
            Kind.Simd => is_one(names.SLICE + 3) || self.has_name(item.a, is_one),
            Kind.Mask => is_one(names.SLICE + 4) || self.has_name(item.a, is_one),
            Kind.Ptr => self.has_name(item.a, is_one),
            Kind.LetPlace => self.has_name(item.a, is_one),
            Kind.InoutPlace => self.has_name(item.a, is_one),
            Kind.Lent => self.has_name(item.a, is_one),
            Kind.Param => false,
            Kind.Member => self.has_name(item.a, is_one),
            _ => {
                if is_value(item.kind) { return false }
                if item.kind == Kind.Declared && is_one(self.decls.rows[checked item.row()].name) { return true }
                if item.kind == Kind.BoxedFn && is_one(names.BOX) { return true }
                for part in self.pool.list(item) { if self.has_name(part, is_one) { return true } }
                false
            }
        }
    }

    // Whether one of the names of declarations that are wrong is a word of the text.
    pub fn says_broken(self, all: Names, text: Str) -> bool {
        for name in self.decls.broken.iter() { if has_word(text, all.name(name)) { return true } }
        false
    }

    // Whether tokens `first..=last` name one of them. What a string or a comment says is no use of it.
    pub fn uses_broken(self, file: File, part: tree.Part, first: u32, last: u32, all: Names) -> bool {
        if (first | last) & (tree.INNER | tree.PIECE) != 0 { return self.says_broken(all, file.text(part, first, last, all)) }
        for i in first..last + 1 {
            let token = file.tokens.list[checked (part.token + i).to_usize()]
            if token.kind == TokenKind.Ident && self.decls.is_broken(token.value) { return true }
            if token.kind == TokenKind.FStrLit && self.says_broken(all, file.text(part, i, i, all)) { return true }
        }
        false
    }

    // The same for those that can be wrong.
    pub fn says_unsure(self, all: Names, text: Str) -> bool {
        for name in self.unsure.iter() { if has_word(text, all.name(name)) { return true } }
        false
    }

    // All errors of the program as Rust shows them: in the order of the files, the first one of each place, and what is
    // missing once in each file.
    // `of_impls` are those of `coherence.ks`, and `of_bodies` those of `check`.
    pub fn reports(self, s: Sources, all: Names, move of_impls: List[(usize, Report)], move of_bodies: List[(usize, Report)]) -> List[(usize, Report)] {
        var reports = self.decls.reports(s.program, all)
        for r in of_impls.into_iter() { reports.push(move r) }
        // The names that are missing outside of functions.
        var outside = Set[u64].new()
        // Those of generic heads come first, so that an error is about `T` and not about one of its types.
        let count = self.errors.len()
        for i in 0..count {
            let e = self.errors[checked (i + self.first_by_bounds) % count]
            if e.from == HIDDEN || (!self.all_declared && self.is_of_generic(s, e)) { continue }
            if e.from != NONE && !self.decls.broken.is_empty() {
                let at = self.spot(s, e.row)
                if self.uses_broken(s.file(at.which), at.part, e.from, e.to, all) { continue }
            }
            let row = self.decls.rows[checked e.row]
            let made = self.report(e, s, all)
            if (i + self.first_by_bounds) % count >= self.first_by_bounds && !self.decls.broken.is_empty() && self.says_broken(all, made.message.as_str()) { continue }
            let module = self.decls.shown_in(e.row)
            if made.code == Code.E0003 && row.kind != NodeKind.Fn { let _ = outside.insert(module.to_u64() << 32u64 | made.span.start.to_u64()) }
            reports.push((module, self.with_bounds_of(move made, e, s, all)))
        }
        for r in of_bodies.into_iter() { reports.push(move r) }
        // Sorting is stable, so the first one that was found stays in front.
        reports.sort_by_key(fn(r) => (r.0, r.1.span.start, r.1.span.end))
        var kept = List[(usize, Report)].with_capacity(reports.len())
        var seen = Set[String].new()
        var has_unknown = false
        var last = (!0usize, 0u32, 0u32)
        for (module, report) in reports.into_iter() {
            let key = (module, report.span.start, report.span.end)
            if key == last { continue }
            last = key
            let is_missing = report.code == Code.E0004 || report.code == Code.E0005 || report.message.starts_with("no field") || report.message.starts_with("no variant") ||
                (report.code == Code.E0003 && outside.contains(module.to_u64() << 32u64 | report.span.start.to_u64()))
            if is_missing && !seen.insert(f"{module} {report.message}".to_string()) { continue }
            if report.code == Code.E0005 { has_unknown = true }
            kept.push((module, report))
        }
        // Such a type cannot be inferred where it is used.
        if has_unknown { kept.retain(fn(r) => r.1.code != Code.E0014) }
        kept
    }

    // Whether it is in a generic head or body: these are only checked if no declaration has an error.
    fn is_of_generic(self, s: Sources, e: HeadError) -> bool {
        let row = self.decls.rows[checked e.row]
        if row.kind == NodeKind.Impl { return false }
        // These are about a use with other types, or `i64` in place of the parameters.
        if (e.is_of_instance && (e.kind == ErrorKind.InField || e.kind == ErrorKind.InVariant)) || is_of_copy(e.kind) { return false }
        let is_of_trait = row.owner != NO_ROW && self.decls.rows[checked row.owner].kind == NodeKind.Trait
        (!is_of_trait || e.from != NONE) && !is_size(e.kind) && self.is_by_bounds(s, e.row)
    }

    // Whether a type has itself in it with ever larger arguments.
    pub fn has_endless(self) -> bool { self.errors.iter().any(fn(e) => e.kind == ErrorKind.Endless) }

    // Where a node is, or all of a row. An impl or trait goes on to its `}`, behind the members.
    pub fn span(self, s: Sources, row: RowId, id: u32, all: Names) -> Span {
        let at = self.spot(s, row)
        let node = if id == NONE { at.decl } else { s.file(at.which).tree.node(at.part, id) }
        let is_open = id == NONE && (at.decl.kind == NodeKind.Impl || at.decl.kind == NodeKind.Trait)
        s.file(at.which).span(at.part, node.first, if is_open { at.part.close } else { node.last }, all)
    }

    // That the type `ty` of `e` lacks a trait, which `of` asks for.
    fn push_lacking(self, s: Sources, all: Names, e: HeadError, ty: Str, of: Str, inout text: String, inout hint: String) {
        text.write_format(f"type `{ty}` does not implement trait `{all.name(self.decls.rows[checked RowId(n: e.other)].name)}` (required by bound on {of})")
        var own = String.new()
        push_trait_hint(self.lang(s, RowId(n: e.other)).0, &own)
        if e.fix != NONE {
            hint.push_str(self.derive_label(e.fix, all).as_str())
            if !own.is_empty() { hint.push_str("; or: ") }
        }
        hint.push_str(own.as_str())
    }

    fn report(self, e: HeadError, s: Sources, all: Names) -> Report {
        if e.kind == ErrorKind.InValue { return reports.report(self.early.faults[checked e.other.to_usize()], self.early.missing[..], self, s, all) }
        let row = self.decls.rows[checked e.row]
        let span = self.span(s, e.row, e.node, all)
        let name = all.name(e.name)
        let part = if row.kind == NodeKind.Enum { "variant" } else { "field" }
        var (text, hint, ty) = (String.new(), String.new(), String.new())
        if e.ty != check_types.ERROR && e.kind != ErrorKind.CRuntime { self.push_type(e.ty, NO_ROW, s, all, &ty) }
        var code = Code.E0006
        match e.kind {
            ErrorKind.UnknownType => {
                code = Code.E0005
                text.push_str("unknown type `")
                if e.other != names.NO_NAME { text.write_format(f"{all.name(e.other)}.") }
                text.write_format(f"{name}`")
                hint.push_str("import the type/trait with `use` or check its spelling")
            }
            ErrorKind.UnknownTrait => {
                code = Code.E0005
                text.write_format(f"unknown trait `{name}`")
                hint.push_str(if e.name == names.COPYABLE { "in KS-Lang this is `Clone`" } else { "import the type/trait with `use` or check its spelling" })
            }
            ErrorKind.UnknownModule => {
                code = Code.E0020
                text.write_format(f"unknown module `{name}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.ParamArgs => text.write_format(f"type parameter `{name}` does not take type arguments"),
            ErrorKind.MemberArgs => text.write_format(f"associated type `{name}` does not take type arguments"),
            ErrorKind.BuiltInArgs => text.write_format(f"built-in type `{name}` does not take type arguments"),
            ErrorKind.Never => {
                text.push_str("`Never` is not the type of a value")
                hint.push_str("only a KS function that never returns can have it, as its return type")
            }
            ErrorKind.OneArg => text.write_format(f"`{name}` expects 1 type argument: `{name}[T]`"),
            ErrorKind.TwoArgs => text.write_format(f"`{name}` expects 2 arguments: `{name}[T, N]`"),
            ErrorKind.NoType => {
                text.push_str(if e.name <= names.SLICE + 1 { "argument to `" } else { "first argument to `" })
                text.write_format(f"{name}` must be a type")
            }
            ErrorKind.ViewInView => {
                code = Code.E0024
                text.write_format(f"`{ty}` is second-class and cannot be nested inside `{name}`")
            }
            ErrorKind.ViewInArray => {
                code = Code.E0024
                text.write_format(f"`{ty}` is second-class and cannot be stored in an `Array`")
            }
            ErrorKind.Length => text.push_str("second argument to `Array` must be a constant integer or comptime value"),
            ErrorKind.Element => {
                if self.pool.item(e.ty).kind == Kind.Param || self.pool.item(e.ty).kind == Kind.Member {
                    hint.push_str("only types with the bound `SimdElem` can be in a `Simd`: write `[T: SimdElem]`")
                }
                // Rust finds the code by the text, and this one is in it.
                if ty.contains("Box[fn") {
                    code = Code.E0026
                    hint.push_str("capture outer variables with `move` for escaping `Box[fn(..)]` closures, or add parameter type annotations")
                }
                text.write_format(f"`{name}` element type `{ty}` is not supported; use `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32`, or `f64`")
            }
            ErrorKind.Lanes => text.write_format(f"`{name}` lane count must be a compile-time power of two in 2..=64, got {ty}"),
            ErrorKind.Marks => {
                code = Code.E0033
                text.push_str("data-race error: only a `Box[fn(..)]` can promise `")
                push_marks(e.other, "", &text)
                text.push('`')
                hint.push_str(RACE_HINT)
            }
            ErrorKind.ArgCount => {
                code = Code.E0014
                let of = self.decls.rows[checked RowId(n: e.other)]
                let there_file = of.file
                let there = s.file(there_file).tree.parts[checked self.decls.part(RowId(n: e.other))]
                text.write_format(f"`{name}` expects {self.param_count(s.file(there_file), there, s.file(there_file).tree.declaration(there))} type argument(s), got {ty}")
                hint.push_str("specify explicit type arguments in brackets, e.g. `f[i64](...)`")
            }
            ErrorKind.NoStdItem => {
                code = Code.E0020
                let module = all.name(e.other)
                text.write_format(f"no item `{name}` in module `std.{module}`")
                let found = self.decls.std_item(e.name)
                if found == NO_ROW {
                    self.decls.push_std_names(e.other, all, &hint)
                } else if self.decls.std_name(found) == names.CORE {
                    // The alias of a module of std is its name.
                    hint.write_format(f"`{name}` is always there: write it without `{module}.`")
                } else {
                    hint.write_format(f"it is `std.{all.name(self.decls.std_name(found))}.{name}`")
                }
            }
            ErrorKind.NoTraitIn => {
                code = Code.E0020
                let id = ModuleId(n: e.other)
                let module = if id == STD { "prelude" } else { s.module(id).name.as_str() }
                text.write_format(f"no trait `{name}` in module `{module}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.NoTypeIn => {
                code = Code.E0020
                let id = ModuleId(n: e.other)
                let module = if id == STD { "prelude" } else { s.module(id).name.as_str() }
                text.write_format(f"no type `{name}` in module `{module}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.NoFnIn => {
                code = Code.E0020
                let id = ModuleId(n: e.other)
                let module = if id == STD { "prelude" } else { s.module(id).name.as_str() }
                text.write_format(f"no function `{name}` in module `{module}`")
                hint.push_str("verify the `.ks` file path and exported item name")
            }
            ErrorKind.Private => {
                code = Code.E0021
                let item = self.decls.rows[checked RowId(n: e.other)]
                let id = self.decls.module(item)
                let module = s.module(id).name.as_str()
                text.write_format(f"{decls.kind_text(item.kind)} `{name}` in module `{module}` is private")
                hint.push_str("mark the item or method with `pub` in its defining module")
            }
            ErrorKind.NoMember => {
                code = Code.E0016
                text.write_format(f"type `{ty}` has no associated type `{name}`")
                hint.push_str("check the trait definition and implement all required methods and associated types")
            }
            ErrorKind.NoTrait => {
                code = Code.E0015
                let of = f"`{name}`".to_string()
                self.push_lacking(s, all, e, ty.as_str(), of.as_str(), &text, &hint)
            }
            ErrorKind.NoTraitPart => {
                code = Code.E0015
                let of = f"`T{e.name}`".to_string()
                self.push_lacking(s, all, e, ty.as_str(), of.as_str(), &text, &hint)
            }
            ErrorKind.NoIo => {
                code = Code.E0015
                text.write_format(f"type `{ty}` does not implement trait `Io` (required by bound on `Io({name})`)")
            }
            ErrorKind.NotCopy => {
                code = Code.E0063
                text.write_format(f"`{all.name(row.name)}` cannot be `Copy`: the {part} `{name}` has the type `{ty}`, which is not")
                if e.fix != NONE {
                    hint = self.derive_label(e.fix, all)
                    hint.push_str(", or remove `Copy` from the `@derive`")
                } else {
                    hint.push_str("remove `Copy` from the `@derive`; `@derive(Clone)` gives the type a `.clone()`")
                }
            }
            ErrorKind.PartNotCopy => {
                code = Code.E0063
                let of = all.name(e.other)
                text.write_format(f"`{all.name(row.name)}` cannot be `Copy`: the {part} `{name}` has the type `{of}`, which is not")
                hint.write_format(f"add `@derive(Copy)` to `{of}`, or remove `Copy` from the `@derive`")
            }
            ErrorKind.CopyDrops => {
                code = Code.E0063
                text.write_format(f"`{name}` cannot be `Copy`: it implements `Drop`")
                hint.push_str("each copy would be dropped; remove `Copy` from the `@derive`")
            }
            ErrorKind.AssocNoTrait => {
                code = Code.E0015
                let rest = self.assocs[checked e.other.to_usize()]
                text.write_format(f"type `{ty}` does not implement trait `{all.name(self.decls.rows[checked RowId(n: rest.wanted)].name)}` (required by bound on `{name}.{all.name(rest.name)}`)")
                push_trait_hint(self.lang(s, RowId(n: rest.wanted)).0, &hint)
            }
            ErrorKind.AssocOther => {
                code = Code.E0015
                let rest = self.assocs[checked e.other.to_usize()]
                let item = all.name(rest.name)
                var (of, wanted) = (String.new(), String.new())
                self.push_type(rest.of, NO_ROW, s, all, &of)
                self.push_type(rest.wanted, NO_ROW, s, all, &wanted)
                text.write_format(f"`{name}.{item}` is `{ty}` for `{of}`, but the bound `{name}.{item} = {wanted}` asks for `{wanted}`")
            }
            ErrorKind.NoMarker => {
                code = Code.E0033
                let marker = all.name(self.decls.rows[checked RowId(n: e.other)].name)
                text.write_format(f"data-race error: `{ty}` is not `{marker}` and cannot be used for `{name}: {marker}`")
                hint.push_str(RACE_HINT)
            }
            ErrorKind.NotSendable => {
                code = Code.E0033
                text.write_format(f"data-race error: `{ty}` is not `Sendable` and cannot be wrapped in `{name}[T]`")
                hint.push_str(RACE_HINT)
            }
            ErrorKind.NoValue => {
                code = Code.E0029
                hint.push_str("ensure all values used at comptime are compile-time constants and do not perform I/O or heap allocation")
                text.write_format(f"comptime generic parameter `{name}` requires a compile-time value, found type `{ty}`")
            }
            ErrorKind.GotValue => { text.write_format(f"generic parameter `{name}` requires a type, found a value") }
            ErrorKind.MemberCycle => {
                code = Code.E0016
                text.write_format(f"associated type `{name}` of `{ty}` stands for itself")
                hint.push_str("write the type that it stands for")
            }
            ErrorKind.NoBound => {
                code = Code.E0015
                text.write_format(f"no bound of `{all.name(e.other)}` has an associated type `{name}`")
            }
            ErrorKind.ElementOf => {
                code = Code.E0015
                text.write_format(f"`SimdElem` needs a type parameter, not `{all.name(e.other)}.{name}`")
                hint.write_format(f"write `[T: SimdElem, ..., {all.name(e.other)}.{name} = T]`")
            }
            ErrorKind.MissingUse => return self.missing_use(e, s, all, span),
            ErrorKind.InField => {
                code = Code.E0024
                let item = self.pool.item(e.ty)
                let lang = if item.kind == Kind.Declared { self.lang(s, item.row()).0 } else { names.NO_NAME }
                text.write_format(f"`{ty}` is second-class and cannot be stored in struct `{all.name(self.decls.rows[checked RowId(n: e.other)].name)}` field `{name}`")
                if lang >= names.MUTEX_GUARD && lang <= names.WRITE_GUARD {
                    hint.push_str("a guard borrows its lock, and a struct could outlive that lock; store the lock itself (or an `Arc` of it), and call `.lock()`, `.read()` or `.write()` where you need the value")
                }
            }
            ErrorKind.InVariant => {
                code = Code.E0024
                text.write_format(f"`{ty}` is second-class and cannot be stored in enum `{all.name(self.decls.rows[checked RowId(n: e.other)].name)}` variant `{name}`")
            }
            ErrorKind.InResult => {
                code = Code.E0024
                let what = if row.owner == NO_ROW { "function" } else { "method" }
                text.write_format(f"`{ty}` is second-class and cannot be returned from {what} `{name}`")
            }
            ErrorKind.TakesFn => {
                code = Code.E0009
                text.write_format(f"`{name}` has no `self`, so it cannot take `fn(..)` parameters")
                hint.write_format(f"write it as a free function, `fn {name}(..)`, or as a method with `self`")
            }
            ErrorKind.TakesBoth => {
                code = Code.E0009
                text.write_format(f"`{name}` cannot be called: no function takes both `comptime` and `fn(..)` parameters")
                hint.push_str("write the comptime value as a type parameter, as in `[comptime N: usize]`")
            }
            ErrorKind.NoColumns => {
                code = Code.E0037
                text.write_format(f"`@soa` struct `{name}` must have at least one field")
                hint.push_str(attributes.SOA_HINT)
            }
            ErrorKind.CType => {
                code = Code.E0032
                self.push_c_type(e, ty.as_str(), s, all, &text)
                hint.push_str(attributes.C_HINT)
            }
            ErrorKind.ExportGeneric => text.write_format(f"`@export(\"{self.export_name(s, e.row, all)}\")` cannot be applied to generic function `{name}`"),
            ErrorKind.ExportMarks => text.write_format(f"`@export(\"{self.export_name(s, e.row, all)}\")` function `{name}` cannot have `inout`, `move`, or `comptime` parameters; use `*T` for pointers"),
            ErrorKind.CNames => {
                code = Code.E0038
                self.push_conflict(e, s, all, &text)
                hint.push_str(c_calls.CONFLICT)
            }
            ErrorKind.TwoExports => {
                code = Code.E0007
                let id = self.decls.module(self.decls.rows[checked RowId(n: e.other)])
                let module = s.module(id).name.as_str()
                text.write_format(f"duplicate `@export(\"{self.export_name(s, e.row, all)}\")`: `{all.name(self.decls.rows[checked RowId(n: e.other)].name)}` in module `{module}` has it too")
                hint.push_str("a program has each name for C once: change one of them")
            }
            ErrorKind.CRuntime => {
                code = Code.E0038
                self.push_conflict(e, s, all, &text)
                hint.push_str(c_calls.CONFLICT)
            }
            ErrorKind.TestHead => { text.push_str("`@test` functions must take no parameters, no generics, and return `()`") }
            ErrorKind.Endless => {
                text.write_format(f"`{name}` contains itself with larger type arguments each time, without an end")
                hint.write_format(f"use `{name}` with the same type arguments inside of itself")
            }
            _ => {
                var other = String.new()
                self.push_type(e.other, NO_ROW, s, all, &other)
                text.write_format(f"`{ty}` contains itself")
                if e.other != e.ty { text.write_format(f" (through `{other}`)") }
                text.push_str(", so it has no size")
                hint.push_str("write `")
                if e.kind == ErrorKind.NoEnd { hint.write_format(f"Option[Box[{other}]]") } else { hint.write_format(f"Box[{other}]") }
                hint.write_format(f"` in place of `{other}`: a `Box` holds a pointer, so its size is known")
            }
        }
        if is_size(e.kind) { code = Code.E0061 }
        if code == Code.E0024 && hint.is_empty() { hint.push_str("use an owned type such as `List[T]` or `String` when storing in fields or returning") }
        if hint.is_empty() { return Report.new(code, text.as_str(), None, span) }
        let made = Report.hinted(code, text.as_str(), hint.as_str(), span)
        self.with_copy_fix(move made, e.fix, s, all)
    }

    pub fn with_copy_fix(self, move made: Report, fix: u32, s: Sources, all: Names) -> Report {
        if fix == NONE { made } else { made.fixed(self.derive_label(fix, all).as_str(), self.derive_edits(fix, s, all)) }
    }

    pub fn derive_label(self, fix: u32, all: Names) -> String {
        var label = "add `@derive(Copy)` to `".to_string()
        for i in 0..self.fixes[checked fix.to_usize()] {
            if i > 0 { label.push_str("` and `") }
            label.push_str(all.name(self.decls.rows[checked RowId(n: self.fixes[checked (fix + 1 + i).to_usize()])].name))
        }
        label.push('`')
        label
    }

    // In front of the `)` of the last `@derive`, or a new one.
    fn derive_edits(self, fix: u32, s: Sources, all: Names) -> List[TextEdit] {
        var edits = List[TextEdit].new()
        for i in 0..self.fixes[checked fix.to_usize()] {
            let id = RowId(n: self.fixes[checked (fix + 1 + i).to_usize()])
            let at = self.spot(s, id)
            let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
            var (place, text) = (self.span(s, id, NONE, all).start, "@derive(Copy)\n")
            if root.kind == NodeKind.Item {
                place = s.file(at.which).span(at.part, root.first, root.last, all).start
                for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
                    let attr = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, root.b + 2 + a))
                    if attr.a != names.DERIVE { continue }
                    place = s.file(at.which).span(at.part, attr.first, attr.last, all).end - 1
                    text = ", Copy"
                }
            }
            edits.push(TextEdit(span: Span(start: place, end: place), replacement: text.to_string(), label: f"make `{all.name(self.decls.rows[checked id].name)}` `Copy`".to_string()))
        }
        edits
    }

    fn missing_use(self, e: HeadError, s: Sources, all: Names, span: Span) -> Report {
        let row = self.decls.rows[checked e.row]
        let (name, module) = (all.name(e.name), self.decls.std_name(RowId(n: e.other)))
        let line = f"use std.{all.name(module)}.{name}".to_string()
        var hint = f"add the line `{line}` at the top of the file".to_string()
        match self.decls.used(self.decls.module(row), module) {
            Target.StdModule(_) => hint.write_format(f", or write `{all.name(module)}.{name}`"),
            _ => {}
        }
        // In front of the first `use` line, or of all.
        let which = row.file
        var at = 0u32
        for part in s.file(which).tree.parts {
            if s.file(which).tree.root_kind(part) != NodeKind.Use { continue }
            let root = s.file(which).tree.node(part, part.node_count - 1)
            at = s.file(which).span(part, root.first, root.last, all).start
            break
        }
        let text = f"`{name}` is in the module `std.{all.name(module)}`, and no `use` line of this file names it".to_string()
        let label = f"add `{line}`".to_string()
        Report.hinted(Code.E0020, text.as_str(), hint.as_str(), span).replacing_at(Span(start: at, end: at), label.as_str(), f"{line}\n".to_string().as_str())
    }
}

// Only for the traits that no `impl` can give.
fn push_trait_hint(lang: u32, inout hint: String) {
    if lang == names.COPY {
        hint.push_str("a `type` or `enum` is `Copy` with `@derive(Copy)`, if all its parts are; pass a `Copy` value, or let the function take it by `move`")
    } else if lang == names.SIMD_ELEM {
        hint.push_str("only `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32` and `f64` are `SimdElem`")
    } else if lang == names.ID {
        hint.push_str("a `type` with one field, a `u8`, `u16`, `u32`, `u64` or `usize`, is an `Id` with `@derive(Id)`")
    }
}

pub fn is_size(kind: ErrorKind) -> bool {
    kind == ErrorKind.NoSize || kind == ErrorKind.NoEnd || kind == ErrorKind.Endless
}

pub fn is_word_byte(b: u8) -> bool {
    b >= 128 || (b >= 48 && b <= 57) || (b >= 65 && b <= 90) || b == 95 || (b >= 97 && b <= 122)
}

pub fn has_word(text: Str, word: Str) -> bool {
    // An impl can be for a type without a name.
    if word.is_empty() { return false }
    let bytes = text.as_bytes()
    var from = 0usize
    loop {
        let at = match text[checked from..].find(word) {
            Some(at) => from + at,
            None => return false,
        }
        let end = at + word.byte_len()
        if (at == 0 || !is_word_byte(bytes[checked at - 1])) && (end == bytes.len() || !is_word_byte(bytes[checked end])) { return true }
        from = end
    }
}
