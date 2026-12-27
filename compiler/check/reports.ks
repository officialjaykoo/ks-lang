// Errors in bodies: a kind with places, names and types while a body is checked, and the text at the end.

use decls
use errors.Code
use errors.Report
use files
use files.File
use heads.Heads
use heads.Sources
use lexer.Span
use names
use names.Names
use tree
use tree.NodeKind
use tree.NONE
use types
use types.Kind

@derive(Copy, Eq, Show)
pub enum Wrong {
    // Literals. `name` is the suffix.
    IntSuffix,
    FloatSuffix,
    TooLarge, // for `ty`; `number` is 1 with a `-` in front
    FStr,
    // Names.
    Undefined,
    Unqualified, // `other` is the enum
    StdVariant,
    Twice,
    // Operators. `number` is that of the operator in `OPERATORS`.
    OpTypes, // `ty` and `ty2`
    Arithmetic,
    Bitwise,
    ShiftLeft,
    ShiftAmount, // `ty`
    Logical,
    // What `if` and `while` test.
    NoBool, // `number`: 0 for `if`, 1 for `while`
    Branches, // `ty` and `ty2`
    // A `ty` is needed, and there is a `ty2`. `number` says where.
    Mismatch,
    ReturnInDefer,
    ReturnNever,
    NoReturnValue,
    FnReturns, // `name` returns `ty2` and not `ty`
    FnEnds,
    NoTuple, // `ty`
    TupleCount, // `number` names for `other` parts
    // What would quietly do something else.
    Unused, // `ty`; `number` is `IGNORED`, `EQUAL` or 0
    UnusedResult, // the same
    UnusedFn,
    GuardDropped, // `ty`
    NeverRuns,
    SameCondition,
    ComparedWithItself, // `number` is 1 if that is always true
    TooFar, // a shift of `ty` by the value `ty2`
    UselessChecked,
    Hides,
    NeverRead, // `number` is 1 for a `type`
}

// The `what` of a `Mismatch`.
pub comptime let TYPE: u32 = 0
pub comptime let RETURN: u32 = 1
comptime let WHAT: Array[Str, 2] = ["type mismatch", "return type mismatch"]

// As Rust names them, from `Add` on.
comptime let OPERATORS: Array[Str, 18] = [
    "Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor", "Shl", "Shr", "Eq", "Ne", "Lt", "Le", "Gt", "Ge", "And", "Or",
]

@derive(Copy)
pub type BodyError {
    pub kind: Wrong,
    // The function, and the first and last token of the place, counted from its part.
    pub row: u32,
    pub first: u32,
    pub last: u32,
    pub name: u32,
    pub other: u32,
    pub ty: u32,
    pub ty2: u32,
    pub number: u32,
    // The expression in the tree with the wrong type, or `NONE`.
    pub node: u32,
    // The statement or expression that ends with the error.
    pub from: u32,
    pub to: u32,
}

impl BodyError {
    pub fn new(kind: Wrong, first: u32, last: u32) -> BodyError {
        BodyError(
            kind: kind, row: NONE, first: first, last: last, name: names.NO_NAME, other: names.NO_NAME, ty: types.ERROR, ty2: types.ERROR, number: 0,
            node: NONE, from: first, to: last,
        )
    }
}

// Whether the error may only follow from a type that nobody knows.
pub fn may_follow(kind: Wrong) -> bool {
    match kind {
        Wrong.IntSuffix => true,
        Wrong.FloatSuffix => true,
        Wrong.Unqualified => true,
        Wrong.OpTypes => true,
        Wrong.Bitwise => true,
        Wrong.ShiftLeft => true,
        Wrong.ShiftAmount => true,
        Wrong.Logical => true,
        Wrong.NoBool => true,
        Wrong.Branches => true,
        Wrong.Mismatch => true,
        Wrong.ReturnNever => true,
        Wrong.NoReturnValue => true,
        Wrong.NoTuple => true,
        Wrong.TupleCount => true,
        _ => false,
    }
}

// Whether one of the names of declarations that are wrong is a word of the text.
fn has_broken(h: Heads, all: Names, text: Str) -> bool {
    for name in h.decls.broken.iter() { if has_word(text, all.name(name)) { return true } }
    false
}

fn is_word_byte(b: u8) -> bool {
    b >= 128 || (b >= 48 && b <= 57) || (b >= 65 && b <= 90) || b == 95 || (b >= 97 && b <= 122)
}

fn has_word(text: Str, word: Str) -> bool {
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

// The errors of all bodies, those of each function together. `None` for one that follows from a wrong declaration.
pub fn push_reports(errors: List[BodyError], h: Heads, s: Sources, all: Names, inout reports: List[(usize, Report)]) {
    var from = 0usize
    while from < errors.len() {
        let row = errors[from].row
        var end = from
        var found = List[(Report, u32)].new()
        while end < errors.len() && errors[end].row == row {
            let e = errors[end]
            end += 1
            let made = report(e, h, s, all)
            if !h.decls.broken.is_empty() {
                if has_broken(h, all, made.message.as_str()) { continue }
                if e.from == NONE {
                    found.push((move made, NONE))
                    continue
                }
                let at = h.spot(s, row)
                let span = s.file(at.which).span(at.part, e.from, e.to, all)
                if has_broken(h, all, s.file(at.which).src[checked span.start.to_usize()..span.end.to_usize()]) { continue }
            }
            found.push((made, if e.kind == Wrong.Undefined { e.name } else { names.NO_NAME }))
        }
        // The same name once in each function.
        found.sort_by_key(fn(e) => (e.0.span.start, e.0.span.end))
        var seen = List[u32].new()
        var last = (NONE, NONE)
        for (made, name) in found.into_iter() {
            let key = (made.span.start, made.span.end)
            if key == last { continue }
            last = key
            if name != names.NO_NAME {
                if seen.iter().any(fn(n) => n == name) { continue }
                seen.push(name)
            }
            reports.push(((h.decls.module(h.decls.rows[checked row.to_usize()]) - 1).to_usize(), made))
        }
        from = end
    }
}

fn is_string(h: Heads, s: Sources, ty: u32) -> bool {
    let item = h.pool.item(ty)
    item.kind == Kind.Declared && h.lang(s, item.a).0 == names.STRING
}

// Says how to get from a `String` to a `Str` and back, where one stands for the other.
fn with_text_hint(move made: Report, e: BodyError, wanted: u32, found: u32, h: Heads, s: Sources, all: Names) -> Report {
    let (call, hint) = if wanted == types.STR && is_string(h, s, found) {
        (".as_str()", "`.as_str()` is a view of a `String`; it copies nothing")
    } else if found == types.STR && is_string(h, s, wanted) {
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

fn report(e: BodyError, h: Heads, s: Sources, all: Names) -> Report {
    let at = h.spot(s, e.row)
    let span = s.file(at.which).span(at.part, e.first, e.last, all)
    let start = Span(start: span.start, end: span.start)
    let (name, other) = (all.name(e.name), all.name(e.other))
    var (text, hint, ty, ty2) = (String.new(), String.new(), String.new(), String.new())
    if e.ty != types.ERROR && e.kind != Wrong.TooFar { h.push_type(e.ty, NONE, s, all, &ty) }
    if e.ty2 != types.ERROR && e.kind != Wrong.TooFar { h.push_type(e.ty2, NONE, s, all, &ty2) }
    var code = Code.E0006
    match e.kind {
        Wrong.IntSuffix => text.write_format(f"unsupported integer suffix `{name}`"),
        Wrong.FloatSuffix => text.write_format(f"unknown float literal suffix `{name}` (expected `f32` or `f64`)"),
        Wrong.TooLarge => {
            code = Code.E0053
            text.push_str(if e.number != 0 { "`-" } else { "`" })
            text.write_format(f"{literal(s.file(at.which), at.part, e.last)}` does not fit in `{ty}`")
            hint.push_str("use a type that holds it: write the type at the variable, or behind the number, as in `300u16`")
        }
        Wrong.FStr => {
            code = Code.E0027
            text.push_str("format string cannot be used directly as a value; call `.to_string()`, print it with `io.println(f\"...\")`, or pass to `buf.write_format(f\"...\")`")
            hint.push_str("ensure placeholder types implement `Show` (or `Debug` for `:?`), integer types for `:x`/`:X`/`:b`, and float types for `:.N`")
        }
        Wrong.Undefined => {
            code = Code.E0003
            text.write_format(f"undefined variable `{name}`")
            hint.push_str("check the spelling or declare the binding with `let` / `var`")
        }
        Wrong.Unqualified => {
            code = Code.E0013
            text.write_format(f"enum variant `{name}` must be qualified as `{other}.{name}`")
            hint.push_str("prefix user enum variants with their enum name (`Enum.Variant`)")
            return Report.hinted(code, text.as_str(), hint.as_str(), span)
                .replacing_at(start, f"qualify variant as `{other}.{name}`".to_string().as_str(), f"{other}.".to_string().as_str())
        }
        Wrong.StdVariant => {
            code = Code.E0007
            let owner = if e.name <= names.NONE_VARIANT { "Option" } else { "Result" }
            text.write_format(f"duplicate definition of `{name}`: it is a variant of `{owner}` everywhere")
            hint.push_str("choose another name; only a variant of an `enum` can have this one")
        }
        Wrong.Twice => {
            code = Code.E0007
            text.write_format(f"duplicate name `{name}`")
            hint.push_str("rename one of the duplicate definitions")
        }
        Wrong.OpTypes => {
            text.write_format(f"binary operator `{OPERATORS[checked e.number.to_usize()]}` type mismatch: `{ty}` vs `{ty2}`")
            let made = Report.new(code, text.as_str(), None, span)
            // The `String` becomes a `Str`, which copies nothing.
            return if e.ty == types.STR || e.ty2 == types.STR { with_text_hint(move made, e, types.STR, if e.ty == types.STR { e.ty2 } else { e.ty }, h, s, all) } else { made }
        }
        Wrong.Arithmetic => {
            code = Code.E0022
            text.push_str("arithmetic operator requires numeric operands")
            hint.push_str("use a numeric type or implement the corresponding operator trait")
        }
        Wrong.Bitwise => text.push_str("bitwise operator requires integer or `bool` operands"),
        Wrong.ShiftLeft => text.push_str("shift operator requires an integer left operand"),
        Wrong.ShiftAmount => text.write_format(f"shift amount must be an integer, found `{ty}`"),
        Wrong.Logical => text.push_str("logical operator requires `bool` operands"),
        Wrong.NoBool => text.push_str(if e.number == 0 { "`if` condition must be `bool`" } else { "`while` condition must be `bool`" }),
        Wrong.Branches => text.write_format(f"`if`/`else` branch mismatch: `{ty}` vs `{ty2}`"),
        Wrong.Mismatch => {
            text.write_format(f"{WHAT[checked e.number.to_usize()]}: expected `{ty}`, found `{ty2}`")
            return with_text_hint(Report.new(code, text.as_str(), place_hint(text.as_str()), span), e, e.ty, e.ty2, h, s, all)
        }
        Wrong.ReturnInDefer => {
            code = Code.E0023
            text.push_str("`return` is not allowed inside `defer` or `errdefer`")
            hint.push_str("keep `defer`/`errdefer` blocks free of `return`, `?`, `break`, and `continue`")
        }
        Wrong.ReturnNever => text.push_str("`return` in a function that returns `Never`"),
        Wrong.NoReturnValue => text.push_str("missing return value"),
        Wrong.FnReturns => {
            text.write_format(f"function `{name}` returns `{ty2}`, expected `{ty}`")
            let made = Report.new(code, text.as_str(), place_hint(text.as_str()), span)
            return if e.node == NONE { made } else { with_text_hint(move made, e, e.ty, e.ty2, h, s, all) }
        }
        Wrong.FnEnds => {
            text.write_format(f"function `{name}` returns `Never`, but its end can be reached")
            hint.push_str("end it with a call that never returns, `assert(false)` or a `loop` without `break`")
        }
        Wrong.NoTuple => text.write_format(f"cannot destructure non-tuple type `{ty}`"),
        Wrong.TupleCount => text.write_format(f"tuple destructuring has {e.number} bindings, expected {e.other}"),
        Wrong.Unused => {
            code = Code.E0049
            text.write_format(f"this value of type `{ty}` is not used")
            hint.push_str(if e.number == EQUAL { "`==` only compares; `=` assigns" } else { "use the value, or ignore it on purpose with `let _ = ...`" })
            let made = Report.hinted(code, text.as_str(), hint.as_str(), span)
            return if e.number == IGNORED { made.replacing_at(start, "ignore the value", "let _ = ") } else { made }
        }
        Wrong.UnusedResult => {
            code = Code.E0049
            text.write_format(f"this `{ty}` is not used: a failure would be lost")
            hint.push_str("pass a failure on with `?`, handle both cases with `match`, or ignore it on purpose with `let _ = ...`")
        }
        Wrong.UnusedFn => {
            code = Code.E0049
            text.push_str("this function is not used, and not called")
            hint.push_str("`f` only names a function; `f()` calls it")
        }
        Wrong.GuardDropped => {
            code = Code.E0056
            text.write_format(f"this `{ty}` is dropped at once, which ends the lock")
            hint.push_str("give the guard a name, and it holds the lock until the end of the block: `let guard = m.lock()`")
        }
        Wrong.NeverRuns => {
            code = Code.E0051
            text.push_str("this never runs: the statement before it never ends")
            hint.push_str("remove it, or move it up")
        }
        Wrong.SameCondition => {
            code = Code.E0051
            text.push_str("this branch never runs: the same condition was false before")
            hint.push_str("test something else here, or remove the branch")
        }
        Wrong.ComparedWithItself => {
            code = Code.E0054
            text.push_str("this compares a value with itself, which is always ")
            text.push_str(if e.number != 0 { "true" } else { "false" })
            hint.push_str("one side should be something else")
        }
        Wrong.TooFar => {
            code = Code.E0055
            h.push_type(e.ty, NONE, s, all, &ty)
            let by = h.pool.int_bits(h.pool.item(e.ty2)).wrapping_to_i128()
            text.write_format(f"a shift by {by} is too far for `{ty}`, which has {e.number} bits")
            hint.write_format(f"only the amount modulo {e.number} would count; shift by 0 to {e.number - 1}, or use a wider type")
        }
        Wrong.UselessChecked => {
            code = Code.E0047
            text.push_str("`checked` means nothing here: nothing about this value is checked")
            hint.push_str("remove `checked`; in a call it is for the index of `Simd` loads and stores, and for what a function requires something of, and after `/` and `%` for integers")
        }
        Wrong.Hides => {
            code = Code.E0052
            text.write_format(f"this new variable `{name}` is never read: it hides the `{name}` outside")
            hint.write_format(f"to change the outer `{name}`, declare that one with `var` and write `{name} = ...`")
        }
        Wrong.NeverRead => {
            code = Code.E0052
            text.write_format(f"`{name}` is assigned, but never read")
            if e.number != 0 { hint.write_format(f"`{name}` is a copy; to change the original, assign to it directly") } else { hint.write_format(f"use `{name}`, or remove it") }
        }
    }
    // Rust goes by the words of the message.
    if code == Code.E0006 && (text.contains("Box[fn") || text.contains("closure")) {
        code = Code.E0026
        hint.push_str("capture outer variables with `move` for escaping `Box[fn(..)]` closures, or add parameter type annotations")
    }
    if hint.is_empty() { Report.new(code, text.as_str(), None, span) } else { Report.hinted(code, text.as_str(), hint.as_str(), span) }
}

// The `number` of an `Unused` that may be meant, and for `==`.
pub comptime let IGNORED: u32 = 1
pub comptime let EQUAL: u32 = 2

// For an element that an iterator lends, in the types of the message.
fn place_hint(text: Str) -> Option[String] {
    if text.contains("[let ") {
        return Some("`let T` is an element that stays in its container; to get a value of your own, take it out with `match` and copy it: `Some(x) => Some(x.copy())`".to_string())
    }
    if text.contains("(let ") || text.contains(", let ") {
        return Some("`let T` is an element that stays in its container; use the parts of the tuple, or make a new tuple with a copy: `(p.0, p.1.copy())`".to_string())
    }
    None
}

// The number of the literal at a token.
fn literal(file: File, part: tree.Part, token: u32) -> u128 {
    if token & tree.INNER != 0 {
        let t = file.inner.list[checked files.inner_index(part, token)]
        return file.inner.ints[checked t.value.to_usize()].value
    }
    file.tokens.ints[checked file.tokens.list[checked (part.token + token).to_usize()].value.to_usize()].value
}
