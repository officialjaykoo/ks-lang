// The functions of C: the types that they can have, and what is wrong with their declarations.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.attributes
use check.decl.decls.STD
use check.decl.head_errors.ErrorKind
use check.decl.head_errors.HeadError
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.State
use check.decl.impls
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

// Where a type is that C has to know: the `other` of an `ErrorKind.CType`.
pub comptime let PARAM: u32 = 0
pub comptime let RESULT: u32 = 1
pub comptime let CALLBACK_PARAM: u32 = 2
pub comptime let CALLBACK_RESULT: u32 = 3
pub comptime let EXPORT_PARAM: u32 = 4
pub comptime let EXPORT_RESULT: u32 = 5
pub comptime let FIELD: u32 = 6

pub comptime let CONFLICT: Str = "match the existing or compiler runtime C ABI signature for this symbol"

// The functions of C that the compiler or std declares too: the result and the parameters, as `letter` gives them, and the
// text. Those with `...` have none. `w` in front is only on Windows, `o` only on others.
comptime let RUNTIME: Array[(Str, Str, Str), 20] = [
    ("printf", "", "printf(ptr, ...) -> i32"), ("snprintf", "", "snprintf(ptr, i64, ptr, ...) -> i32"),
    ("clock", "l", "clock() -> i64"), ("time", "lp", "time(*u8) -> i64"), ("strlen", "lp", "strlen(*u8) -> usize"),
    ("fopen", "ppp", "fopen(*u8, *u8) -> *u8"), ("fwrite", "lpllp", "fwrite(*u8, usize, usize, *u8) -> usize"),
    ("fread", "lpllp", "fread(*u8, usize, usize, *u8) -> usize"), ("ferror", "ip", "ferror(*u8) -> i32"),
    ("fclose", "ip", "fclose(*u8) -> i32"), ("fflush", "ip", "fflush(*u8) -> i32"), ("malloc", "pl", "malloc(usize) -> *u8"),
    ("calloc", "pll", "calloc(usize, usize) -> *u8"), ("realloc", "ppl", "realloc(*u8, usize) -> *u8"), ("free", "vp", "free(*u8) -> ()"),
    ("_read", "wiipi", "_read(i32, *u8, u32) -> i32"), ("_write", "wiipi", "_write(i32, *u8, i32) -> i32"),
    ("_setmode", "wiii", "_setmode(i32, i32) -> i32"), ("read", "olipl", "read(i32, *u8, usize) -> isize"),
    ("write", "olipl", "write(i32, *u8, usize) -> isize"),
]

// How C passes a value of a type.
fn letter(ty: u32) -> Str {
    if ty == check_types.UNIT { return "v" }
    if ty == check_types.BOOL { return "b" }
    if ty == check_types.I8 || ty == check_types.U8 { return "c" }
    if ty == check_types.I16 || ty == check_types.U16 { return "s" }
    if ty == check_types.I32 || ty == check_types.U32 || ty == check_types.CHAR { return "i" }
    if ty == check_types.F32 { return "f" }
    if ty == check_types.F64 { return "d" }
    if ty == check_types.I64 || ty == check_types.U64 || ty == check_types.ISIZE || ty == check_types.USIZE { "l" } else { "p" }
}

// Small numbers fill 32 bits by their sign: see `calls.extended`.
fn is_same_for_c(a: Slice[u32], b: Slice[u32]) -> bool {
    if a.len() != b.len() { return false }
    for (x, y) in a.iter().zip(b.iter()) { if letter(x) != letter(y) || (x != y && (letter(x) == "c" || letter(x) == "s")) { return false } }
    true
}

impl Heads {
    pub fn is_c_option_ptr(self, ty: u32) -> bool {
        let item = self.pool.item(ty)
        if item.kind != Kind.Declared || item.row() != self.decls.std_item(names.OPTION) { return false }
        let args = self.pool.list(item)
        if args.len() != 1 { return false }
        let inner = self.pool.item(args[checked 0]).kind
        inner == Kind.Ptr || inner == Kind.CFnType
    }

    pub fn is_c_type(self, ty: u32) -> bool {
        let kind = self.pool.item(ty).kind
        if kind == Kind.Ptr || kind == Kind.CFnType || self.is_c_option_ptr(ty) { return true }
        kind == Kind.Fixed && ty >= check_types.BOOL && ty <= check_types.F64 && ty != check_types.I128 && ty != check_types.U128
    }

    pub fn is_c_struct(self, s: Sources, ty: u32) -> bool {
        let item = self.pool.item(ty)
        item.kind == Kind.Declared && self.has_attribute(s, item.row(), names.C)
    }

    pub fn is_fieldless_enum(self, s: Sources, ty: u32) -> bool {
        let item = self.pool.item(ty)
        if item.kind != Kind.Declared { return false }
        let row = item.row()
        if self.decls.rows[checked row].kind != NodeKind.Enum { return false }
        if !self.pool.list(item).is_empty() { return false }
        let at = self.spot(s, row)
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        if count == 0 { return false }
        for v in 0..count {
            let member = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + v))
            if s.file(at.which).tree.inside(at.part, member).1 > 0 { return false }
        }
        true
    }

    // A type that C has to know, at `place`.
    pub fn check_c_type(inout self, s: Sources, at: Place, ty: u32, node: u32, name: u32, place: u32) -> Result[(), Fail] {
        if self.is_c_type(ty) || (ty == check_types.UNIT && place & 1 == 1) || self.is_c_struct(s, ty) || self.is_fieldless_enum(s, ty) { return Ok(()) }
        if place == FIELD {
            let item = self.pool.item(ty)
            if item.kind == Kind.Array { return self.check_c_type(s, at, item.a, node, name, place) }
        }
        let _ = self.fail(s, at, ErrorKind.CType, node, name, place, ty)?
        Ok(())
    }

    // Whether a C function has the types with which it was declared before: exactly those in the same package, and what C sees as the same
    // in another one or in the compiler.
    pub fn check_c_name(inout self, s: Sources, all: Names, id: RowId) -> State {
        let row = self.decls.rows[checked id]
        let at = Place(row: id, module: self.decls.module(row), part: self.spot(s, id).part, is_shown: true, is_form: false)
        let (is_windows, name) = (self.decls.std_own(names.ERRNO) != NO_ROW, all.name(row.name))
        let is_var = s.file(self.spot(s, id).which).tree.number(self.spot(s, id).part, self.spot(s, id).decl.b) & 0x4000_0000 != 0
        for (i, known) in RUNTIME[..].iter().enumerate() {
            if known.0 != name { continue }
            let is_other = known.1.starts_with(if is_windows { "o" } else { "w" })
            if is_other { break }
            if known.1.is_empty() {
                if is_var { break }
                let _ = self.fail(s, at, ErrorKind.CRuntime, NONE, row.name, NONE, i.wrapping_to_u32())
                return State.Wrong
            }
            var has = String.new()
            if known.1.starts_with("o") { has.push('o') }
            if known.1.starts_with("w") { has.push('w') }
            for ty in self.of(id) { has.push_str(letter(ty)) }
            if !is_var && has.as_str() == known.1 { break }
            let _ = self.fail(s, at, ErrorKind.CRuntime, NONE, row.name, NONE, i.wrapping_to_u32())
            return State.Wrong
        }
        for package in [self.decls.package(at.module), NONE][..] {
            match self.c_names.get(impls.key(package, row.name)) {
                Some(first) => {
                    let fspot = self.spot(s, RowId(n: first))
                    let fvar = s.file(fspot.which).tree.number(fspot.part, fspot.decl.b) & 0x4000_0000 != 0
                    if is_var == fvar && (self.of(RowId(n: first)) == self.of(id) || (package == NONE && is_same_for_c(self.of(RowId(n: first)), self.of(id)))) { continue }
                    let _ = self.fail(s, at, ErrorKind.CNames, NONE, row.name, first, check_types.ERROR)
                    return State.Wrong
                }
                None => { let _ = self.c_names.insert(impls.key(package, row.name), id.n) }
            }
        }
        State.Right
    }

    // Whether no other function has the same name for C.
    pub fn check_export(inout self, s: Sources, all: Names, id: RowId) -> State {
        if !self.has_attribute(s, id, names.EXPORT) { return State.Right }
        let name = self.export_name(s, id, all)
        match self.exports.get(name) {
            Some(first) => {
                let row = self.decls.rows[checked id]
                let at = Place(row: id, module: self.decls.module(row), part: self.spot(s, id).part, is_shown: true, is_form: false)
                let _ = self.fail(s, at, ErrorKind.TwoExports, NONE, row.name, first, check_types.ERROR)
                State.Wrong
            }
            None => {
                let _ = self.exports.insert(move name, id.n)
                State.Right
            }
        }
    }

    pub fn export_name(self, s: Sources, row: RowId, all: Names) -> String {
        let at = self.spot(s, row)
        let id = attributes.find(s.file(at.which), at.part, names.EXPORT)
        if s.file(at.which).tree.number(at.part, s.file(at.which).tree.node(at.part, id).b) == 0 {
            return all.name(self.decls.rows[checked row].name).to_string()
        }
        attributes.first_text(s.file(at.which), at.part, id, all)
    }

    pub fn push_c_type(self, e: HeadError, ty: Str, s: Sources, all: Names, inout text: String) {
        let row = all.name(self.decls.rows[checked e.row].name)
        let what = if e.other == EXPORT_PARAM || e.other == CALLBACK_PARAM { "parameter" } else { "return type" }
        var place = String.new()
        if e.other == PARAM { place.write_format(f"extern \"C\" fn `{row}` parameter `{all.name(e.name)}`") }
        if e.other == RESULT { place.write_format(f"extern \"C\" fn `{row}` return type") }
        if e.other == CALLBACK_PARAM || e.other == CALLBACK_RESULT { place.write_format(f"extern \"C\" fn {what}") }
        if e.other == FIELD { place.write_format(f"`@c` struct `{row}` field `{all.name(e.name)}`") }
        if e.other == EXPORT_PARAM || e.other == EXPORT_RESULT { place.write_format(f"`@export(\"{self.export_name(s, e.row, all)}\")` {what}") }
        let item = self.pool.item(e.ty)
        if self.is_c_struct(s, e.ty) {
            text.write_format(f"FFI error: passing or returning `@c` struct `{ty}` by value in {place} is not yet portable across x86-64 SysV/Win64; pass `*{ty}` instead")
        } else if e.ty == check_types.STR || item.kind == Kind.Slice || item.kind == Kind.SliceMut {
            text.write_format(f"FFI error: `{ty}` is not C-ABI-compatible in {place}; pass `.as_ptr()` and `.len()` across the C boundary instead")
        } else if item.kind == Kind.Simd || item.kind == Kind.Mask {
            text.write_format(f"FFI error: `{ty}` cannot be passed or returned across C ABI / `@export` boundary yet; pass a pointer or scalar array instead")
        } else {
            text.write_format(f"FFI error: `{ty}` is not C-ABI-compatible in {place} (annotate structs with `@c` and pass by `*T`)")
        }
    }

    pub fn push_conflict(self, e: HeadError, s: Sources, all: Names, inout text: String) {
        text.write_format(f"conflicting extern declaration for `{all.name(e.name)}`: declared `")
        self.push_c_head(e.row, s, all, &text)
        if e.kind == ErrorKind.CNames {
            text.push_str("`, previously declared as `")
            self.push_c_head(RowId(n: e.other), s, all, &text)
        } else {
            let known = RUNTIME[checked e.ty.to_usize()]
            let what = if known.1.is_empty() { "variadic " } else { "" }
            text.write_format(f"`, but compiler runtime declares {what}`{known.2}")
        }
        text.push('`')
    }

    fn push_c_head(self, row: RowId, s: Sources, all: Names, inout text: String) {
        let of = self.of(row)
        text.push('(')
        for i in 1..of.len() {
            if i > 1 { text.push_str(", ") }
            self.push_type(of[i], NO_ROW, s, all, &text)
        }
        text.push_str(") -> ")
        self.push_type(of[checked 0], NO_ROW, s, all, &text)
    }
}
