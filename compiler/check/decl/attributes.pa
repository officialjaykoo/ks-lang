// What the attributes of a declaration say, and what is wrong with them.

use base.errors.Code
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.is_type
use check.decl.heads.Sources
use check.decl.heads.Spot
use parse.files
use parse.files.File
use parse.lexer.TokenKind
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

impl Heads {
    // Whether a row was not wrong before its types.
    pub fn is_whole(self, id: RowId) -> bool {
        self.decls.rows[checked id].flags & decls.WRONG == 0
    }

    pub fn has_attribute(self, s: Sources, id: RowId, name: u32) -> bool {
        self.attribute(s, id, name) != NONE
    }

    // Its node, or `NONE`.
    pub fn attribute(self, s: Sources, id: RowId, name: u32) -> u32 {
        let at = self.spot(s, id)
        find(s.file(at.which), at.part, name)
    }

    // What `@lang` says of a type of std: its name for the compiler, and whether it is second-class.
    pub fn lang(self, s: Sources, row: RowId) -> (u32, bool) {
        match self.facts_of(row) {
            Some(facts) => return (facts.lang, facts.is_second_class),
            None => {}
        }
        let (at, attr) = self.lang_attribute(s, row)
        if attr == NONE { return (names.NO_NAME, false) }
        let node = s.file(at.which).tree.node(at.part, attr)
        (argument(s.file(at.which), at.part, node, 0), self.has_flag(s, row, names.SECOND_CLASS))
    }

    // The name of a trait of std, which is one that a type can derive or not. `NO_NAME` for those of the program.
    pub fn std_trait(self, row: RowId) -> u32 {
        let of = self.decls.rows[checked row]
        if self.decls.module(of) == STD { of.name } else { names.NO_NAME }
    }

    pub fn has_flag(self, s: Sources, row: RowId, name: u32) -> bool {
        let (at, attr) = self.lang_attribute(s, row)
        if attr == NONE { return false }
        let node = s.file(at.which).tree.node(at.part, attr)
        for k in 1..s.file(at.which).tree.number(at.part, node.b) { if argument(s.file(at.which), at.part, node, k) == name { return true } }
        false
    }

    fn lang_attribute(self, s: Sources, row: RowId) -> (Spot, u32) {
        let at = self.spot(s, row)
        if self.decls.module(self.decls.rows[checked row]) != STD { return (at, NONE) }
        let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
        if root.kind != NodeKind.Item { return (at, NONE) }
        for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
            let id = s.file(at.which).tree.number(at.part, root.b + 2 + a)
            if s.file(at.which).tree.node(at.part, id).a == names.LANG { return (at, id) }
        }
        (at, NONE)
    }

    // Whether a type has a trait in its `@derive`.
    pub fn derives(self, s: Sources, id: RowId, name: u32) -> bool {
        let which = self.decls.rows[checked id].file
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let root = s.file(which).tree.node(part, part.node_count - 1)
        for a in 0..s.file(which).tree.number(part, root.b + 1) {
            let attr = s.file(which).tree.node(part, s.file(which).tree.number(part, root.b + 2 + a))
            if attr.a != names.DERIVE { continue }
            for k in 0..s.file(which).tree.number(part, attr.b) { if argument(s.file(which), part, attr, k) == name { return true } }
        }
        false
    }
}

// The name that is argument `k` of an attribute, or no name.
pub fn argument(file: File, part: Part, attr: Node, k: u32) -> u32 {
    if k >= file.tree.number(part, attr.b) { return names.NO_NAME }
    let token = part.token + file.tree.number(part, attr.b + 2 + k)
    file.tokens.list[checked token.to_usize()].value
}

// The first attribute `@name` of a part, or `NONE`.
pub fn find(file: File, part: Part, name: u32) -> u32 {
    let root = file.tree.node(part, part.node_count - 1)
    if root.kind != NodeKind.Item { return NONE }
    for a in 0..file.tree.number(part, root.b + 1) {
        let id = file.tree.number(part, root.b + 2 + a)
        if file.tree.node(part, id).a == name { return id }
    }
    NONE
}

// The token with the text of `@name("text")` in front of a field, or `NONE`. The node of the field begins with the `@`.
pub fn outside_name(file: File, part: Part, field: Node) -> u32 {
    if kind_at(file, part, field.first) == TokenKind.At { field.first + 3 } else { NONE }
}

// The text that is the first argument of an attribute.
pub fn first_text(file: File, part: Part, id: u32, all: Names) -> String {
    let token = first_token(file, part, file.tree.node(part, id), 0)
    (if kind_at(file, part, token) == TokenKind.StrLit { files.text_at(file, part, token) } else { file.text(part, token, token, all) }).to_string()
}

// The name that is the first argument, as a word or a text.
pub fn first_name(file: File, part: Part, id: u32, all: Names) -> u32 {
    let attr = file.tree.node(part, id)
    if kind_at(file, part, first_token(file, part, attr, 0)) != TokenKind.StrLit { return argument(file, part, attr, 0) }
    let text = files.text_at(file, part, first_token(file, part, attr, 0))
    for name in 1..all.len().wrapping_to_u32() { if all.name(name) == text { return name } }
    names.NO_NAME
}

// The places in `TEXTS`. Each group is in the order of its checks.
comptime let C_TYPE: u32 = 0
comptime let SOA_TYPE: u32 = 2
comptime let ALIGN_TYPE: u32 = 4
comptime let ALIGN_ONE: u32 = 5
comptime let ALIGN_NUMBER: u32 = 6
comptime let ALIGN_RANGE: u32 = 7
comptime let EXPORT_FN: u32 = 8
comptime let COLD_FN: u32 = 10
comptime let LINK_NAME: u32 = 12
comptime let REFERENCE_FN: u32 = 13
comptime let REFERENCE_COUNT: u32 = 14
comptime let REFERENCE_NAME: u32 = 15
comptime let NO_TOLERANCE: u32 = 16
comptime let TOLERANCE_RANGE: u32 = 17
comptime let REFERENCE_OPTION: u32 = 18
comptime let CASE_FN: u32 = 19
comptime let VERSIONS_FN: u32 = 20
comptime let VERSIONS_NONE: u32 = 21
comptime let VERSIONS_UNKNOWN: u32 = 22
comptime let VERSIONS_TWICE: u32 = 23
comptime let TEST_FN: u32 = 24
comptime let ONLY_STD: u32 = 26
pub comptime let C_AND_SOA: u32 = 27
pub comptime let VERSIONS_GENERIC: u32 = 28
pub comptime let VERSIONS_EXPORT: u32 = 29
pub comptime let REFERENCE_GENERIC: u32 = 30
pub comptime let CASE_ALONE: u32 = 31
pub comptime let ABI: u32 = 32
comptime let UNION_TYPE: u32 = 33
pub comptime let UNION_NEEDS_C: u32 = 35

pub comptime let C_HINT: Str = "use C-ABI-compatible types (`*T`, primitives, `@c` structs by `*S`, `extern \"C\" fn(...)`), and pass `Str`/`Bytes`/`Slice` via `.as_ptr()` and `.len()`"
pub comptime let SOA_HINT: Str = "`@soa` is supported on non-`@c`, non-empty `type` structs; `@soa` `List[T]` stores one array per field and does not support contiguous slice/pointer views"

// `%n` is the name of the declaration, or of the attribute if there can be more than one, and `%u` the text of an argument.
comptime let TEXTS: Array[(Code, Str, Str), 36] = [
    (Code.E0032, "`@c` is only supported on `type` struct definitions", C_HINT),
    (Code.E0032, "`@c` takes no arguments", C_HINT),
    (Code.E0037, "`@soa` is only supported on `type` struct definitions", SOA_HINT),
    (Code.E0037, "`@soa` takes no arguments", SOA_HINT),
    (Code.E0006, "`@align(N)` is only supported on `type` struct definitions", ""),
    (Code.E0006, "`@align(N)` requires a single power-of-two byte alignment", ""),
    (Code.E0006, "`@align(N)` requires a positive integer power of two", ""),
    (Code.E0006, "`@align(N)` must be a power of two between 1 and 4096", ""),
    (Code.E0032, "`@export` is only supported on top-level `fn` definitions", C_HINT),
    (Code.E0006, "`@export(\"symbol\")` requires a single non-empty symbol name string", ""),
    (Code.E0006, "`@cold` is only supported on `fn` definitions", ""),
    (Code.E0006, "`@cold` takes no arguments", ""),
    (Code.E0006, "`@link(\"lib\")` requires a single non-empty library name string", ""),
    (Code.E0006, "`@reference` is only supported on top-level `fn` definitions", ""),
    (Code.E0006, "`@reference` expects `(plain_fn)` or `(plain_fn, tol = <float>)`", ""),
    (Code.E0006, "`@reference` first argument must be the reference function name", ""),
    (Code.E0006, "`@reference` invalid tolerance `%u`", ""),
    (Code.E0006, "`@reference` tolerance must be finite and non-negative", ""),
    (Code.E0006, "`@reference` unknown option `%u`; expected `tol = <float>`", ""),
    (Code.E0006, "`@reference_case` is only supported on top-level `fn` definitions", ""),
    (Code.E0006, "`@multiversion` is only supported on top-level `fn` definitions", ""),
    (Code.E0006, "`@multiversion` requires at least one target feature set (e.g. `@multiversion(avx2, avx512)`)", ""),
    (Code.E0006, "unknown `@multiversion` target `%u`; supported targets are `avx2`, `avx512`", ""),
    (Code.E0007, "duplicate `@multiversion` target `%u`", "rename one of the duplicate definitions"),
    (Code.E0006, "`@%n` is only supported on `fn` definitions", ""),
    (Code.E0006, "`@%n` takes no arguments", ""),
    (Code.E0006, "only the standard library may use `@%n`", ""),
    (Code.E0037, "`@soa` cannot be used on `@c` struct `%n`: `@c` requires C AoS layout", SOA_HINT),
    (Code.E0006, "`@multiversion` is not supported on generic or `comptime`-parameterized function `%n`", ""),
    (Code.E0032, "`@multiversion` cannot be combined with `@export` on function `%n`", C_HINT),
    (Code.E0006, "`@reference` is not supported on generic function `%n`", ""),
    (Code.E0006, "`@reference_case` requires `@reference(plain_fn)` on the same function", ""),
    (Code.E0032, "FFI error: unsupported extern ABI `\"%u\"`; only `\"C\"` is supported", C_HINT),
    (Code.E0032, "`@union` is only supported on `@c` `type` definitions", C_HINT),
    (Code.E0032, "`@union` takes no arguments", C_HINT),
    (Code.E0032, "`@union` requires `@c` on the same `type` definition", C_HINT),
]

// What is wrong with an attribute: its node, or `NONE` for all of the declaration, the place in `TEXTS`, and the argument
// that the text shows.
@derive(Copy)
pub type Mistake {
    pub node: u32,
    pub which: u32,
    pub arg: u32,
}

fn mistake(node: u32, which: u32, arg: u32) -> Option[Mistake] {
    Some(Mistake(node: node, which: which, arg: arg))
}

// The first attribute of a part that cannot be there, or has wrong arguments. Those of `@derive` were checked before.
pub fn first_mistake(file: File, part: Part) -> Option[Mistake] {
    let root = file.tree.node(part, part.node_count - 1)
    let kind = file.tree.node(part, root.a).kind
    for a in 0..file.tree.number(part, root.b + 1) {
        let id = file.tree.number(part, root.b + 2 + a)
        let found = check(file, part, id, kind)
        if found.is_some() { return found }
    }
    None
}

fn check(file: File, part: Part, id: u32, kind: NodeKind) -> Option[Mistake] {
    let is_type = kind == NodeKind.Type
    let is_fn = kind == NodeKind.Fn
    let attr = file.tree.node(part, id)
    let count = file.tree.number(part, attr.b)
    // Those that have no arguments: on a type (or `@c` on `comptime let`), and on a function.
    if attr.a == names.C {
        return if !(is_type || kind == NodeKind.ComptimeLet) { mistake(id, C_TYPE, 0) } else if count > 0 { mistake(id, C_TYPE + 1, 0) } else { None }
    }
    if attr.a == names.SOA || attr.a == names.UNION {
        let at = if attr.a == names.SOA { SOA_TYPE } else { UNION_TYPE }
        return if !is_type { mistake(id, at, 0) } else if count > 0 { mistake(id, at + 1, 0) } else { None }
    }
    if attr.a == names.COLD || attr.a == names.TEST || attr.a == names.FAST_MATH {
        let at = if attr.a == names.COLD { COLD_FN } else { TEST_FN }
        return if !is_fn { mistake(id, at, 0) } else if count > 0 { mistake(id, at + 1, 0) } else { None }
    }
    if attr.a == names.ALIGN {
        if !is_type { return mistake(id, ALIGN_TYPE, 0) }
        if count != 1 { return mistake(id, ALIGN_ONE, 0) }
        return match align_of(file, part, attr) {
            Some(n) => if n == 0 || n & (n - 1) != 0 || n > 4096 { mistake(id, ALIGN_RANGE, 0) } else { None },
            None => mistake(id, ALIGN_NUMBER, 0),
        }
    }
    if attr.a == names.EXPORT {
        if !is_fn { return mistake(id, EXPORT_FN, 0) }
        return if count == 0 || is_one_text(file, part, attr) { None } else { mistake(id, EXPORT_FN + 1, 0) }
    }
    if attr.a == names.LINK { return if is_one_text(file, part, attr) { None } else { mistake(id, LINK_NAME, 0) } }
    if attr.a == names.NAME && (kind == NodeKind.ExternFn || kind == NodeKind.ExternLet) {
        return if is_one_text(file, part, attr) { None } else { mistake(id, EXPORT_FN + 1, 0) }
    }
    if attr.a == names.REFERENCE { return if is_fn { check_reference(file, part, id) } else { mistake(id, REFERENCE_FN, 0) } }
    if attr.a == names.REFERENCE_CASE { return if is_fn { None } else { mistake(id, CASE_FN, 0) } }
    if attr.a == names.MULTIVERSION { return if is_fn { check_versions(file, part, id) } else { mistake(id, VERSIONS_FN, 0) } }
    if attr.a == names.DERIVE { None } else { mistake(id, ONLY_STD, 0) }
}

fn check_versions(file: File, part: Part, id: u32) -> Option[Mistake] {
    let attr = file.tree.node(part, id)
    let count = file.tree.number(part, attr.b)
    if count == 0 { return mistake(id, VERSIONS_NONE, 0) }
    for k in 0..count {
        let name = version(file, part, attr, k)
        if name == names.NO_NAME { return mistake(id, VERSIONS_UNKNOWN, k) }
        for before in 0..k { if version(file, part, attr, before) == name { return mistake(id, VERSIONS_TWICE, k) } }
    }
    None
}

fn check_reference(file: File, part: Part, id: u32) -> Option[Mistake] {
    let attr = file.tree.node(part, id)
    let count = file.tree.number(part, attr.b)
    if count == 0 || count > 2 { return mistake(id, REFERENCE_COUNT, 0) }
    if has_value(file, part, attr, 0) { return mistake(id, REFERENCE_NAME, 0) }
    if count == 1 { return None }
    if argument(file, part, attr, 1) != names.TOL || !has_value(file, part, attr, 1) { return mistake(id, REFERENCE_OPTION, 1) }
    match tolerance(file, part, attr) {
        Some(value) => if value >= 0.0 && value <= 1.7976931348623157e308 { None } else { mistake(id, TOLERANCE_RANGE, 0) },
        None => mistake(id, NO_TOLERANCE, 1),
    }
}

// What the whole declaration says against its attributes, behind the check of its name.
pub fn late_mistake(file: File, part: Part) -> Option[Mistake] {
    let decl = file.tree.declaration(part)
    if decl.kind == NodeKind.ExternFn || decl.kind == NodeKind.ExternLet {
        let tok = file.tree.number(part, decl.b) & !0x4000_0000
        return if files.text_at(file, part, tok) == "C" { None } else { mistake(NONE, ABI, 0) }
    }
    if decl.kind == NodeKind.Type {
        if find(file, part, names.C) != NONE && find(file, part, names.SOA) != NONE { return mistake(NONE, C_AND_SOA, 0) }
        if find(file, part, names.UNION) != NONE && find(file, part, names.C) == NONE { return mistake(find(file, part, names.UNION), UNION_NEEDS_C, 0) }
        return None
    }
    if decl.kind != NodeKind.Fn { return None }
    let versions = find(file, part, names.MULTIVERSION)
    let has_generics = file.tree.generics(part, decl).1 > 0
    if versions != NONE {
        if has_generics || has_comptime_param(file, part) { return mistake(versions, VERSIONS_GENERIC, 0) }
        if find(file, part, names.EXPORT) != NONE { return mistake(versions, VERSIONS_EXPORT, 0) }
    }
    let of = find(file, part, names.REFERENCE)
    if of != NONE { return if has_generics || has_comptime_param(file, part) || has_fn_param(file, part) { mistake(of, REFERENCE_GENERIC, 0) } else { None } }
    let case = find(file, part, names.REFERENCE_CASE)
    if case != NONE { mistake(case, CASE_ALONE, 0) } else { None }
}

fn has_comptime_param(file: File, part: Part) -> bool {
    let (first, count) = file.tree.inside(part, file.tree.declaration(part))
    for p in 0..count { if file.tree.node(part, file.tree.number(part, first + p)).kind == NodeKind.ComptimeParam { return true } }
    false
}

fn has_fn_param(file: File, part: Part) -> bool {
    let (first, count) = file.tree.inside(part, file.tree.declaration(part))
    for p in 0..count { if file.tree.node(part, file.tree.node(part, file.tree.number(part, first + p)).b).kind == NodeKind.FnType { return true } }
    false
}

// The token at which argument `k` starts, from that of the part on.
fn first_token(file: File, part: Part, attr: Node, k: u32) -> u32 {
    file.tree.number(part, attr.b + 2 + k)
}

fn kind_at(file: File, part: Part, token: u32) -> TokenKind {
    file.tokens.list[checked (part.token + token).to_usize()].kind
}

// Whether it is `name = value`.
fn has_value(file: File, part: Part, attr: Node, k: u32) -> bool {
    let token = first_token(file, part, attr, k)
    let next = kind_at(file, part, token + 1)
    kind_at(file, part, token) != TokenKind.StrLit && (next == TokenKind.Eq || next == TokenKind.Colon)
}

// Whether the only argument is a text that is not empty, or a word.
fn is_one_text(file: File, part: Part, attr: Node) -> bool {
    if file.tree.number(part, attr.b) != 1 { return false }
    let token = first_token(file, part, attr, 0)
    kind_at(file, part, token) != TokenKind.StrLit || !files.text_at(file, part, token).is_empty()
}

// The number in `@align(64)`.
pub fn align_of(file: File, part: Part, attr: Node) -> Option[u64] {
    let token = first_token(file, part, attr, 0)
    if kind_at(file, part, token) != TokenKind.IntLit { return None }
    let n = files.int_at(file, part, token).value
    if n > 0xFFFF_FFFFu128 { None } else { Some(n.wrapping_to_u64()) }
}

fn version(file: File, part: Part, attr: Node, k: u32) -> u32 {
    let token = first_token(file, part, attr, k)
    if kind_at(file, part, token) == TokenKind.StrLit {
        let text = files.text_at(file, part, token)
        return if text == "avx2" { names.AVX2 } else if text == "avx512" { names.AVX512 } else { names.NO_NAME }
    }
    let name = argument(file, part, attr, k)
    if kind_at(file, part, token) == TokenKind.Ident && !has_value(file, part, attr, k) && (name == names.AVX2 || name == names.AVX512) { name } else { names.NO_NAME }
}

// The number in `tol = 1e-9`.
pub fn tolerance(file: File, part: Part, attr: Node) -> Option[f64] {
    if file.tree.number(part, attr.b) < 2 { return None }
    var token = first_token(file, part, attr, 1) + 2
    let is_negative = kind_at(file, part, token) == TokenKind.Minus
    if is_negative { token += 1 }
    let value = match kind_at(file, part, token) {
        TokenKind.FloatLit => files.float_at(file, part, token).value,
        TokenKind.IntLit => files.int_at(file, part, token).value.to_f64(),
        _ => return None,
    }
    Some(if is_negative { -value } else { value })
}

// The error of a mistake, as `(code, text, hint)`.
pub fn report(file: File, part: Part, m: Mistake, all: Names) -> (Code, String, Str) {
    let (code, form, hint) = TEXTS[checked m.which.to_usize()]
    let decl = file.tree.declaration(part)
    let is_of_attribute = m.which >= TEST_FN && m.which <= ONLY_STD
    let name = if m.node != NONE && is_of_attribute { file.tree.node(part, m.node).a } else { decl.a }
    var other = String.new()
    if m.which == ABI { other.push_str(files.text_at(file, part, file.tree.number(part, decl.b) & !0x4000_0000)) } else if m.node != NONE && !is_of_attribute {
        let attr = file.tree.node(part, m.node)
        if attr.a != names.REFERENCE_CASE && m.arg < file.tree.number(part, attr.b) { push_argument(file, part, attr, m, all, &other) }
    }
    var text = String.new()
    for (i, piece) in form.split("%").enumerate() {
        if i == 0 {
            text.push_str(piece)
            continue
        }
        text.push_str(if piece.starts_with("n") { all.name(name) } else { other.as_str() })
        text.push_str(piece[checked 1..])
    }
    (code, text, hint)
}

fn push_argument(file: File, part: Part, attr: Node, m: Mistake, all: Names, inout out: String) {
    var token = first_token(file, part, attr, m.arg)
    if has_value(file, part, attr, m.arg) {
        if m.which != NO_TOLERANCE { out.write_format(f"{all.name(argument(file, part, attr, m.arg))}=") }
        token += 2
    }
    if kind_at(file, part, token) == TokenKind.StrLit { out.push_str(files.text_at(file, part, token)) } else { out.push_str(file.text(part, token, token, all)) }
}
