// Shared hint texts and formatting helpers for body error reports.

use base.errors.Report
use base.errors.Span
use base.names
use base.names.Names
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.diag.mistakes.BodyError
use check.body.raw
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files
use parse.files.File
use parse.tree
use parse.tree.NodeKind

pub comptime let KNOWN_VALUES: Str = "ensure all values used at comptime are compile-time constants and do not perform I/O or heap allocation"

// As Rust names them, from `Add` on.
pub comptime let OPERATORS: Array[Str, 18] = [
    "Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor", "Shl", "Shr", "Eq", "Ne", "Lt", "Le", "Gt", "Ge", "And", "Or",
]

pub fn is_string(h: Heads, s: Sources, ty: u32) -> bool {
    let item = h.pool.item(ty)
    item.kind == Kind.Declared && h.lang(s, item.row()).0 == names.STRING
}

// Says how to get from a `String` to a `Str` and back, where one stands for the other.
pub fn with_text_hint(move made: Report, e: BodyError, wanted: u32, found: u32, h: Heads, s: Sources, all: Names) -> Report {
    let (call, hint) = if wanted == check_types.STR && is_string(h, s, found) {
        (".as_str()", "`.as_str()` is a view of a `String`; it copies nothing")
    } else if found == check_types.STR && is_string(h, s, wanted) {
        (".to_string()", "`.to_string()` makes a `String` with a copy of the text")
    } else {
        return made
    }
    var with_hint = made
    with_hint.hint = Some(hint.to_string())
    let at = h.spot(s, e.row)
    let node = s.file(at.which).tree.node(at.part, e.node)
    // A view of a value without a name may not live long enough.
    let has_name = node.kind == NodeKind.Name || node.kind == NodeKind.Field
    let is_value = node.kind == NodeKind.Str || node.kind == NodeKind.Call || node.kind == NodeKind.MethodCall
    if !has_name && (call != ".to_string()" || !is_value) { return with_hint }
    let end = s.file(at.which).span(at.part, node.first, node.last, all).end
    with_hint.replacing_at(Span(start: end, end: end), f"add `{call}`".to_string().as_str(), call)
}

pub comptime let DROP_WAITS: Str = "do the work that waits in a method like `fn close(move self, io: Io)` and call it; `drop` only gives back what needs no wait"

pub comptime let IN_REGION: Str = "keep region-allocated values and views inside their `region` block, copy out plain values, and use `Pool[T]` for types with `Drop`"

pub comptime let FOR_THREADS: Str = "use `move` captures of `Sendable` values for `thread_spawn`, or share via `Mutex[T]`, `RwLock[T]`, or `Atomic*` inside `thread_scope`/`task_group`"


pub comptime let OF_CLOSURES: Str = "capture outer variables with `move` for escaping `Box[fn(..)]` closures, or add parameter type annotations"

pub comptime let MARKERS: Array[Str, 2] = ["Sendable", "Sync"]

pub comptime let IN_DEFER: Str = "keep `defer`/`errdefer` blocks free of `return` and `?`"

pub comptime let ONLY_OPTIONS: Str = "use `?` only on `Option`/`Result` inside a function returning a matching `Option`/`Result`"

pub comptime let NEEDS_NUMBER: Str = "use a numeric type or implement the corresponding operator trait"

pub comptime let ON_COLUMNS: Str = "`@soa` is supported on non-`@c`, non-empty `type` structs; `@soa` `List[T]` stores one array per field and does not support contiguous slice/pointer views"

pub comptime let IN_UNSAFE: Str = "wrap the call or raw pointer operation in an `unsafe { ... }` block or mark the enclosing function `unsafe fn`"

// `form` with what stands for the marks in it: see `columns.TEXTS`.
pub fn push_filled(form: Str, name: Str, ty: Str, other: Str, count: u32, inout out: String) {
    var is_first = true
    for part in form.split("%") {
        if is_first {
            is_first = false
            out.push_str(part)
            continue
        }
        if part.starts_with("n") { out.push_str(name) } else if part.starts_with("t") { out.push_str(ty) } else if part.starts_with("u") { out.push_str(other) } else { out.write_format(f"{count}") }
        out.push_str(part[checked 1..])
    }
}

// In front of the value of an argument.
pub fn value_start(e: BodyError, h: Heads, s: Sources, all: Names) -> Span {
    let at = h.spot(s, e.row)
    let node = s.file(at.which).tree.node(at.part, e.node)
    let start = s.file(at.which).span(at.part, node.first, node.last, all).start
    Span(start: start, end: start)
}

pub fn names_closure(text: Str) -> bool {
    text.contains("Box[fn") || text.contains("closure")
}

pub fn place_hint(text: Str) -> Option[String] {
    if text.contains("[let ") {
        return Some("`let T` is an element that stays in its container; to get a value of your own, take it out with `match` and copy it: `Some(x) => Some(x.clone())`".to_string())
    }
    if text.contains("(let ") || text.contains(", let ") {
        return Some("`let T` is an element that stays in its container; use the parts of the tuple, or make a new tuple with a copy: `(p.0, p.1.clone())`".to_string())
    }
    None
}

pub fn literal(file: File, part: tree.Part, token: u32) -> u128 {
    if token & tree.INNER != 0 {
        let t = file.inner.list[checked files.inner_index(part, token)]
        return file.inner.ints[checked t.value.to_usize()].value
    }
    file.tokens.ints[checked file.tokens.list[checked (part.token + token).to_usize()].value.to_usize()].value
}
