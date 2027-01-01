// Errors in bodies as they are shown: the text and the fixes of what `mistakes.ks` has the kinds of.

use base.errors
use base.errors.Code
use base.errors.one_edit
use base.errors.Report
use base.errors.Span
use base.errors.TextEdit
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.body.check_bodies.Bodies
use check.body.check_bodies.BodyState
use check.ty.by_bounds
use check.body.check_casts
use check.decl.coherence.Coherence
use check.decl.decls.STD
use check.eval.compile_time_eval
use check.body.check_exprs
use check.body.formats
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.diag.lane_reports
use check.body.check_matches
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.EQUAL
use check.diag.mistakes.IGNORED
use check.diag.mistakes.Wrong
use check.body.raw
use check.body.references
use check.diag.similar
use check.ty.check_types
use check.body.vector_loops
use check.body.check_columns
use check.ty.check_types.Kind
use parse.files
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

comptime let WHAT: Array[Str, 3] = ["type mismatch", "return type mismatch", "argument type mismatch"]

// By the number of an `AtComptime`, which `mistakes.ks` has names for.
comptime let AT_COMPTIME: Array[Str, 16] = [
    "comptime evaluation limit exceeded (1000000 steps)", "comptime evaluation limit exceeded (64 nested calls)",
    "comptime error: borrowed iteration is not supported in `comptime`", "comptime error: `defer`/`errdefer` is not supported at comptime",
    "comptime error: indexing non-array at comptime", "comptime error: place results are not supported at comptime",
    "comptime error: cannot write through a place result or closure capture at comptime",
    "comptime error: expression is not supported at comptime (closures/slices/raw pointers are runtime-only)",
    "comptime error: non-exhaustive `match`", "comptime error: division by zero", "comptime error: remainder by zero",
    "comptime error: calling `extern \"C\" fn` is not allowed at compile time", "comptime error: called function body is not available at comptime",
    "comptime error: unsupported `inout` builtin argument at comptime", "comptime assertion failed", "comptime error: `__abort()` reached at comptime",
]
comptime let KNOWN_VALUES: Str = "ensure all values used at comptime are compile-time constants and do not perform I/O or heap allocation"

// Functions with other names in Rust than their own.
comptime let BUILTINS: Array[(Str, Str), 11] = [
    ("null", "PtrNull"), ("from_addr", "PtrFromAddr"), ("is_null", "PtrIsNull"), ("addr", "PtrAddr"), ("cast", "PtrCast"), ("read", "PtrRead"),
    ("write", "PtrWrite"), ("offset", "PtrOffset"), ("__ptr_write", "PtrWriteAt"),
    ("__atomic_cmpxchg", "AtomicCmpXchg"), ("__copies_bits", "TyIsCopy"),
]

// As Rust names them, from `Add` on.
comptime let OPERATORS: Array[Str, 18] = [
    "Add", "Sub", "Mul", "Div", "Rem", "BitAnd", "BitOr", "BitXor", "Shl", "Shr", "Eq", "Ne", "Lt", "Le", "Gt", "Ge", "And", "Or",
]

// The errors of all bodies, those of each function together, without those that follow from a wrong declaration. Where an impl
// that is not checked yet may hide one, the body becomes open.
pub fn push_reports(inout of_bodies: Bodies, of_impls: Coherence, h: Heads, s: Sources, all: Names, inout reports: List[(usize, Report)]) {
    var errors = List[BodyError].new()
    swap(&errors, &of_bodies.errors)
    var from = 0usize
    while from < errors.len() {
        let row = errors[from].row
        var end = from
        var found = List[(Report, u32)].new()
        while end < errors.len() && errors[end].row == row {
            let e = errors[end]
            end += 1
            let plain = report(e, of_bodies.missing[..], h, s, all)
            let made = if e.is_of_instance { plain } else { h.with_bounds(move plain, row, by_bounds.derived_trait(e.from, e.to), s, all) }
            let lists_methods = match made.hint {
                Some(hint) => made.code == Code.E0004 && of_impls.may_hide(all, hint.as_str()),
                None => false,
            }
            if lists_methods || of_impls.may_hide(all, made.message.as_str()) || h.says_unsure(all, made.message.as_str()) {
                of_bodies.states[checked row] = BodyState.Open
                continue
            }
            if !h.decls.broken.is_empty() {
                if h.says_broken(all, made.message.as_str()) { continue }
                if e.from == NONE {
                    found.push((move made, names.NO_NAME))
                    continue
                }
                let at = h.spot(s, row)
                if h.uses_broken(s.file(at.which), at.part, e.from, e.to, all) { continue }
            }
            found.push((made, if e.kind == Wrong.Undefined || e.kind == Wrong.CapturesUndefined { e.name * 2 } else if e.kind == Wrong.Immutable || e.kind == Wrong.ImmutableTarget || e.kind == Wrong.ImmutableReceiver || e.kind == Wrong.CapturesImmutable || e.kind == Wrong.PassedOn { e.name * 2 + 1 } else { names.NO_NAME }))
        }
        // The same name once in each function, for each of these mistakes.
        found.sort_by_key(fn(e) => (e.0.span.start, e.0.span.end))
        var seen = List[u32].new()
        var last = (NONE, NONE)
        for (made, name) in found.into_iter() {
            let key = (made.span.start, made.span.end)
            if key == last { continue }
            last = key
            if name != names.NO_NAME {
                if seen.contains(name) { continue }
                seen.push(name)
            }
            reports.push((h.decls.shown_in(row), made))
        }
        from = end
    }
}

fn is_string(h: Heads, s: Sources, ty: u32) -> bool {
    let item = h.pool.item(ty)
    item.kind == Kind.Declared && h.lang(s, item.row()).0 == names.STRING
}

// Says how to get from a `String` to a `Str` and back, where one stands for the other.
fn with_text_hint(move made: Report, e: BodyError, wanted: u32, found: u32, h: Heads, s: Sources, all: Names) -> Report {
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

fn range_report(e: BodyError, text: Str, span: Span, h: Heads, s: Sources, all: Names) -> Report {
    var hint = "a range of a `".to_string()
    h.push_type(e.range_of, NO_ROW, s, all, &hint)
    hint.push_str("` can only be read; one to write in is `xs.as_slice_mut()[a..b]`")
    if !e.is_mutable { hint.push_str(", where the list is a `var` or an `inout` parameter") }
    let made = Report.hinted(Code.E0006, text, hint.as_str(), span)
    let at = h.spot(s, e.row)
    let base = s.file(at.which).tree.node(at.part, s.file(at.which).tree.node(at.part, e.node).a)
    // An element of a variable may be behind a view that can only be read.
    var root = base
    while root.kind == NodeKind.Field { root = s.file(at.which).tree.node(at.part, root.a) }
    if !e.is_mutable || root.kind != NodeKind.Name { return made }
    let end = s.file(at.which).span(at.part, base.first, base.last, all).end
    made.replacing_at(Span(start: end, end: end), "take the range of `.as_slice_mut()`", ".as_slice_mut()")
}

comptime let OF_FORMATS: Str = "ensure placeholder types implement `Show` (or `Debug` for `:?`), integer types for `:x`/`:X`/`:b`, and float types for `:.N`"
comptime let DECLARE_VAR: Str = "declare the binding with `var` instead of `let`; a parameter has to be `inout`"
// By the `number` of a `NoIter`.
comptime let ITERATORS: Array[Str, 5] = [
    "add `impl Trait for Type { ... }` for this type",
    "say what to go through: `.chars()`, `.bytes()`, `.lines()` or `.split(..)`",
    "go through a view of the array, `a[..]`, where `a` is a variable",
    "this value has no name, so the loop has to take its elements: add `.into_iter()`",
    "this value has no name, so the loop has to take its elements: add `.into_iter()`",
]
pub comptime let DROP_WAITS: Str = "do the work that waits in a method like `fn close(move self, io: Io)` and call it; `drop` only gives back what needs no wait"
comptime let IN_REGION: Str = "keep region-allocated values and views inside their `region` block, copy out plain values, and use `Pool[T]` for types with `Drop`"
comptime let FOR_THREADS: Str = "use `move` captures of `Sendable` values for `thread_spawn`, or share via `Mutex[T]`, `RwLock[T]`, or `Atomic*` inside `thread_scope`/`task_group`"
comptime let OF_PAR: Str = "write only to disjoint indices (`out[i]` or `out[i * stride + j]`), use `reduce(+: init)` for reductions, or use `Atomic*`/`Mutex[T]`"
comptime let SHARES: Str = "use the value through the closure or through the argument, not both: drop it from the closure and pass it in as a parameter, copy it first with `.clone()`, or make two separate calls"
comptime let OF_CLOSURES: Str = "capture outer variables with `move` for escaping `Box[fn(..)]` closures, or add parameter type annotations"
comptime let FOR_C: Str = "use C-ABI-compatible types (`*T`, primitives, `@c` structs by `*S`, `extern \"C\" fn(...)`), and pass `Str`/`Bytes`/`Slice` via `.as_ptr()` and `.len()`"
comptime let MARKERS: Array[Str, 2] = ["Sendable", "Sync"]
comptime let IN_DEFER: Str = "keep `defer`/`errdefer` blocks free of `return` and `?`"
comptime let LEAVES_DEFER: Str = "the block has to run to its end: only a loop that is in it too can be left"
comptime let ONLY_OPTIONS: Str = "use `?` only on `Option`/`Result` inside a function returning a matching `Option`/`Result`"
comptime let NEEDS_NUMBER: Str = "use a numeric type or implement the corresponding operator trait"
comptime let ON_COLUMNS: Str = "`@soa` is supported on non-`@c`, non-empty `type` structs; `@soa` `List[T]` stores one array per field and does not support contiguous slice/pointer views"
comptime let TYPE_ARGS: Str = "specify explicit type arguments in brackets, e.g. `f[i64](...)`"
comptime let IN_UNSAFE: Str = "wrap the call or raw pointer operation in an `unsafe { ... }` block or mark the enclosing function `unsafe fn`"
comptime let REQUIRES: Str = "use comparisons joined by `&&`, of `usize` parameters, their `usize` fields, `len()`, `byte_len()` and numbers, with `+`, `-` and `*` by a number, or `n != 0` for an integer parameter; check anything else in the body"

comptime let COPY_FIRST: Str = "call `.clone()` before moving, or re-assign the `var` (or moved field) before reusing it"
comptime let WHOLE_FIRST: Str = "move the whole struct or call `.clone()` on the field instead of moving a field on only some paths"
// By the `other` of a `MovesPart`.
comptime let PARTS_ON: Array[Str, 8] = [
    "on only one branch of `if`", "on only some `match` arms", "on the right-hand side of short-circuit `And`",
    "on the right-hand side of short-circuit `Or`", "inside a loop without re-initializing it",
    "at only some of the places that leave the loop", "inside `defer`", "inside `errdefer`",
]

// The place whose fields are in `missing` from `at` on, and the end of that.
fn path_at(at: u32, name: Str, missing: Slice[u32], all: Names) -> (String, u32) {
    var text = name.to_string()
    let count = missing[checked at.to_usize()]
    for i in 0..count {
        let field = missing[checked (at + 1 + i).to_usize()]
        if field & mistakes.IS_NUMBER != 0 { text.write_format(f".{field & !mistakes.IS_NUMBER}") } else { text.write_format(f".{all.name(field)}") }
    }
    (text, at + 1 + count)
}

// The place, and what of it has moved.
fn paths_of(e: BodyError, name: Str, missing: Slice[u32], all: Names) -> (String, String) {
    let (whole, next) = path_at(e.number, name, missing, all)
    (whole, path_at(next, name, missing, all).0)
}

// An error about a type that would be right if it were `Copy`.
fn moved_report(e: BodyError, text: Str, own: Str, h: Heads, s: Sources, all: Names, span: Span) -> Report {
    var hint = String.new()
    if e.node != NONE {
        hint.push_str(h.derive_label(e.node, all).as_str())
        hint.push_str("; or: ")
    }
    hint.push_str(if own.is_empty() { COPY_FIRST } else { own })
    h.with_copy_fix(Report.hinted(Code.E0011, text, hint.as_str(), span), e.node, s, all)
}

// `form` with what stands for the marks in it: see `columns.TEXTS`.
fn push_filled(form: Str, name: Str, ty: Str, other: Str, count: u32, inout out: String) {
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
fn value_start(e: BodyError, h: Heads, s: Sources, all: Names) -> Span {
    let at = h.spot(s, e.row)
    let node = s.file(at.which).tree.node(at.part, e.node)
    let start = s.file(at.which).span(at.part, node.first, node.last, all).start
    Span(start: start, end: start)
}

// An f-string whose `f` was forgotten: a bit of `number` says for each `{..}` whether it is one. Other braces have to be doubled then.
fn in_plain_string(e: BodyError, file: File, part: tree.Part, span: Span) -> Report {
    let text = files.text_at(file, part, e.last)
    let bytes = text.as_bytes()
    var is_one = List[bool].filled(bytes.len(), false)
    var (from, bits, whole) = (0usize, e.number, "")
    loop {
        let (first, last) = match formats.next_braces(text, from) {
            Some(braces) => braces,
            None => break,
        }
        from = first + 1
        if bits & 1 != 0 {
            if whole.is_empty() { whole = text[checked first..last + 1] }
            for i in first..last + 1 { is_one[checked i] = true }
            from = last + 1
        }
        bits = bits >> 1
    }
    var edits = one_edit(Span(start: span.start, end: span.start), TO_FSTR, "f")
    for i in 0..bytes.len() {
        if is_one[checked i] || (bytes[i] != 123u8 && bytes[i] != 125u8) { continue }
        let at = span.start + 1 + i.wrapping_to_u32()
        edits.push(TextEdit(span: Span(start: at, end: at), replacement: (if bytes[i] == 123u8 { "{" } else { "}" }).to_string(), label: TO_FSTR.to_string()))
    }
    let made = Report.hinted(Code.E0057, f"`{whole}` stands in a plain string, so it is not replaced by a value".to_string().as_str(), "write `f\"...\"` to put the value there; to have the braces in the text on purpose, double them in an f-string: `f\"{{x}}\"`", span)
    // Where the braces are is known only without escapes, and `{{` may be meant as one or as two.
    let is_plain = (span.end - span.start).to_usize() == bytes.len() + 2
    if edits.len() == 1 || (is_plain && !text.contains("{{")) { made.fixed("make it an f-string", move edits) } else { made }
}

comptime let TO_FSTR: Str = "write `f` and double the other braces"

// `x: .., y: ..` for the values of a variant.
fn push_value_names(h: Heads, s: Sources, e: BodyError, all: Names, inout hint: String) {
    let at = h.spot(s, RowId(n: e.number))
    let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
    for v in 0..count {
        let variant = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + v))
        if variant.a != e.name { continue }
        for i in 0..s.file(at.which).tree.number(at.part, variant.b) {
            if i > 0 { hint.push_str(", ") }
            let name = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, variant.b + 1 + i)).a
            if name == names.NO_NAME { hint.write_format(f"_{i}: ..") } else { hint.write_format(f"{all.name(name)}: ..") }
        }
        return
    }
}

// The names of functions that `name` is probably a mistake for: those of the module, what `use` lines bring in, and those of std.
fn push_close_functions(h: Heads, module: ModuleId, name: Str, all: Names, inout hint: String) {
    var close = List[Str].new()
    var best = !0usize
    for row in h.decls.rows.as_slice() {
        let is_std = h.decls.module(row) == STD
        let is_use = row.kind == NodeKind.Use && h.decls.module(row) == module && is_item(h.decls.uses[checked row.owner.index()])
        let is_fn = row.kind == NodeKind.Fn && row.owner == NO_ROW && (if is_std { row.flags & decls.PUB != 0 } else { h.decls.module(row) == module })
        if !is_use && !is_fn { continue }
        let known = all.name(row.name)
        if known.starts_with("__") { continue }
        let d = errors.name_distance(name, known)
        if d > known.byte_len().max(name.byte_len()) / 3 || d > best { continue }
        if d < best { close.clear() }
        best = d
        close.push(move known)
    }
    if close.is_empty() { return }
    close.sort()
    hint.push_str("did you mean ")
    for (i, known) in close.iter().enumerate() {
        if i > 0 && known == close[checked i - 1] { continue }
        if i > 0 { hint.push_str(" or ") }
        hint.write_format(f"`{known}`")
    }
    hint.push('?')
}

fn is_item(target: decls.Target) -> bool {
    match target {
        decls.Target.Row(_) => true,
        _ => false,
    }
}

// The arguments of a function have names. If these are right, a fix takes them away.
fn named_args(e: BodyError, span: Span, h: Heads, s: Sources, all: Names) -> Report {
    let at = h.spot(s, e.row)
    let name = all.name(e.name)
    let text = f"the arguments of `{name}` have no names: only the fields of a struct or an enum variant do".to_string()
    var hint = "write only the values, in the order of the parameters".to_string()
    let node = s.file(at.which).tree.node(at.part, e.node)
    // `StructLit` or `MethodCall`.
    let counts = if node.kind == NodeKind.StructLit { node.b } else { node.b + 1 }
    let from = counts + 2 + s.file(at.which).tree.number(at.part, counts)
    let count = s.file(at.which).tree.number(at.part, counts + 1)
    // Without a row nobody knows what is called.
    let has_params = e.number != NONE
    let of = h.spot(s, if has_params { RowId(n: e.number) } else { e.row })
    var (params_from, params) = s.file(of.which).tree.inside(of.part, of.decl)
    if !has_params {
        params = 0
    } else if params > 0 && decls.is_self(s.file(of.which).tree.node(of.part, s.file(of.which).tree.number(of.part, params_from)).kind) {
        params_from += 1
        params -= 1
    }
    // Names in between belong to no parameter for sure.
    var (is_right, has_names, in_order) = (params == count, false, true)
    var edits = List[TextEdit].new()
    for i in 0..count {
        let arg = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + i))
        let given = if arg.kind == NodeKind.FieldInit { arg.a } else if arg.kind == NodeKind.NamedArg || arg.kind == NodeKind.InoutArg || arg.kind == NodeKind.MoveArg { arg.b } else { names.NO_NAME }
        if given == names.NO_NAME {
            if has_names { in_order = false }
            continue
        }
        has_names = true
        if is_right && s.file(of.which).tree.node(of.part, s.file(of.which).tree.number(of.part, params_from + i)).a != given { is_right = false }
        // Behind the name and its `:`.
        let start = s.file(at.which).span(at.part, arg.first, arg.first, all).start
        let end = s.file(at.which).span(at.part, arg.first + 2, arg.first + 2, all).start
        edits.push(TextEdit(span: Span(start: start, end: end), replacement: String.new(), label: f"remove `{all.name(given)}:`".to_string()))
    }
    if in_order && params > 0 {
        hint.write_format(f": `{name}(")
        for p in 0..params {
            if p > 0 { hint.push_str(", ") }
            hint.push_str(all.name(s.file(of.which).tree.node(of.part, s.file(of.which).tree.number(of.part, params_from + p)).a))
        }
        hint.push_str(")`")
    }
    let made = Report.hinted(Code.E0009, text.as_str(), hint.as_str(), span)
    if is_right && in_order { made.fixed("remove the names of the arguments", move edits) } else { made }
}

// Of a `par for`.
fn par_report(e: BodyError, name: Str, other: Str, ty: Str, ty2: Str, h: Heads, s: Sources, all: Names, span: Span) -> Report {
    var (text, hint) = ("par for error: ".to_string(), OF_PAR.to_string())
    match e.kind {
        Wrong.ParPair => text.push_str("range `par for` binds a single index variable, not `(idx, elem)`"),
        Wrong.ParBounds => text.push_str("range bounds must both be `i64` or both be `usize`"),
        Wrong.ParGrain => text.push_str("`grain` must be an `i64` or `usize`"),
        Wrong.ParBind => text.push_str("bind the array/list to a `let` variable before iterating it with `par for`"),
        Wrong.ParOver => text.write_format(f"cannot iterate `{ty}` in `par for` (expected range `a..b`, `Slice[T]`, `SliceMut[T]`, `Array[T, N]`, or `List[T]`)"),
        Wrong.ParElement => text.write_format(f"element type `{ty}` is not `Sync` and cannot be shared across `par for` iterations"),
        Wrong.ParPartsCount => text.write_format(f"`.{name}()` expects {e.number} argument, got {e.other}"),
        Wrong.ParPartsMark => text.write_format(f"`.{name}()` argument cannot use `&` or `move`"),
        Wrong.ParPartsOf => text.write_format(f"`.{name}()` receiver must be a mutable local variable (`var` or `inout`)"),
        Wrong.ParPartsFixed => text.write_format(f"cannot mutably chunk immutable variable `{name}` (declare it with `var` or `inout`)"),
        Wrong.ParPartsType => text.write_format(f"`.{name}()` requires `List[T]`, `SliceMut[T]`, or `Array[T, N]`, found `{ty}`"),
        Wrong.ParPartsSend => text.write_format(f"element type `{ty}` is not `Sendable` and cannot be mutably chunked across threads"),
        Wrong.ParChunkSize => text.write_format(f"`.chunks_mut()` expects a `usize` chunk size, found `{ty}`"),
        Wrong.ParOffsets => text.write_format(f"`.split_at_offsets_mut()` expects `Slice[usize]`, `Array[usize, K]`, or `List[usize]`, found `{ty}`"),
        Wrong.ParOffsetsBind => text.push_str("bind the offsets array to a local variable before calling `.split_at_offsets_mut()`"),
        Wrong.ParPartsUsed => text.write_format(f"cannot access `{name}` directly inside `par for` while iterating its mutable chunks (use `{other}` instead)"),
        Wrong.ParReduceSend => text.write_format(f"reduction type `{ty}` is not `Sendable`"),
        Wrong.ParReduceCopy => {
            text.write_format(f"reduction type `{ty}` is not `Copy`, and `reduce` copies it")
            if e.number != NONE { hint = f"{h.derive_label(e.number, all)}; or: {OF_PAR}".to_string() }
            return h.with_copy_fix(Report.hinted(Code.E0034, text.as_str(), hint.as_str(), span), e.number, s, all)
        }
        Wrong.ParNumeric => text.write_format(f"built-in reduction requires a numeric type, found `{ty}`"),
        Wrong.ParOperator => text.write_format(f"custom reduction op must have signature `fn({ty}, {ty}) -> {ty}`"),
        Wrong.ParOperatorTakes => text.push_str("custom reduction op cannot capture outer variables"),
        Wrong.ParOperatorKind => text.push_str("custom reduction op must be a function or non-capturing closure"),
        Wrong.ParYields => text.write_format(f"reduction body yields `{ty}`, expected `{ty2}`"),
        Wrong.ParBreak => text.push_str("`break` is not allowed to exit a `par for` loop"),
        Wrong.ParReturn => text.push_str("`return` is not allowed inside `par for`"),
        Wrong.ParTry => text.push_str("`?` is not allowed inside `par for`"),
        Wrong.ParAddress => {
            text.write_format(f"captured variable `{name}` holds the address of a `*T`, so like `*T` it is not `Sync`")
            hint = "share the value through `Arc`, `Mutex` or a slice, or wrap the address in a type with `unsafe impl Sync`".to_string()
        }
        Wrong.ParEvery => text.write_format(f"every iteration may change `{name}`; use `reduce(+: init)` for reductions, or `Atomic*`/`Mutex[T]`"),
        Wrong.ParOwn => text.write_format(f"cannot prove that each iteration writes its own elements of `{name}` (use `{name}[{other}]`, or `{name}[{other} * stride + j]` with `j < stride` and a stride made outside the loop)"),
        Wrong.ParNoIndex => text.write_format(f"this loop has no index to write its own elements of `{name}` with; loop over an index range `par for i in 0..n`"),
        Wrong.ParStrides => text.write_format(f"`{name}` is indexed with two different strides, so iterations can reach each other's elements"),
        Wrong.ParReaches => {
            let does = if e.number != 0 { "writes" } else { "reads" }
            text.write_format(f"this {does} `{name}` at elements that other iterations write")
        }
        _ => if e.number != 0 { text.write_format(f"cannot write disjointly to `{name}` of type `{ty}`") } else {
            text.write_format(f"captured variable `{name}` of type `{ty}` is not `Sync` and cannot be shared across `par for` iterations")
        },
    }
    Report.hinted(Code.E0034, text.as_str(), hint.as_str(), span)
}

pub fn report(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names) -> Report {
    let at = h.spot(s, e.row)
    // Some errors have no place in Rust.
    let span = if e.first == NONE { Span(start: 0, end: 0) } else { s.file(at.which).span(at.part, e.first, e.last, all) }
    if mistakes.is_of_loans(e.kind) { return loan_report(e, all, span) }
    let start = Span(start: span.start, end: span.start)
    // Not every `other` is a name.
    let (name, other) = (all.name(e.name), if e.other.to_usize() < all.len() { all.name(e.other) } else { "" })
    var (text, hint, ty, ty2) = (String.new(), String.new(), String.new(), String.new())
    if e.ty != check_types.ERROR && e.kind != Wrong.TooFar && e.kind != Wrong.EmptyRange { h.push_type(e.ty, NO_ROW, s, all, &ty) }
    if e.ty2 != check_types.ERROR && compile_time_eval.has_types(e.kind) { h.push_type(e.ty2, NO_ROW, s, all, &ty2) }
    // What a call calls may have no name.
    let called = if e.name == names.NO_NAME { "fn value" } else { name }
    var code = Code.E0006
    let module = h.decls.module(h.decls.rows[checked e.row])
    let done = match report_group(e.kind) {
        ReportGroup.Loans => return loan_report(e, all, span),
        ReportGroup.Par => return par_report(e, name, other, ty.as_str(), ty2.as_str(), h, s, all, span),
        ReportGroup.Types => report_types(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Values => report_values(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Calls => report_calls(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Moves => report_moves(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Parallel => report_parallel(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Formats => report_formats(e, missing, h, s, all, at, span, start, name, other, called, module, &ty, ty2, &code, &text, &hint),
        ReportGroup.Proofs => {
            report_proofs(e, ty.as_str(), &code, &text, &hint)
            None
        }
    }
    match done {
        Some(made) => return made,
        None => {}
    }
    // Rust goes by the words of the message.
    if code == Code.E0006 && hint.is_empty() {
        match place_hint(text.as_str()) {
            Some(of_place) => { hint = of_place }
            None => {
                if !text.contains("type mismatch: expected") && names_closure(text.as_str()) {
                    code = Code.E0026
                    hint.push_str(OF_CLOSURES)
                }
            }
        }
    }
    if (code == Code.E0029 || code == Code.E0027) && names_closure(text.as_str()) {
        code = Code.E0026
        if e.kind != Wrong.Allocates {
            hint.clear()
            hint.push_str(OF_CLOSURES)
        }
    }
    if hint.is_empty() { Report.new(code, text.as_str(), None, span) } else { Report.hinted(code, text.as_str(), hint.as_str(), span) }
}

// The name that Rust has for a function which only the compiler knows: `PtrAlloc` for `__ptr_alloc`.
fn push_builtin(name: Str, inout text: String) {
    for (known, of) in BUILTINS[..].iter() { if known == name { return text.push_str(of) } }
    var is_first = true
    for c in name.chars() {
        if c == '_' {
            is_first = true
            continue
        }
        if is_first { text.push(if c >= 'a' && c <= 'z' { (c.to_u32() - 32).try_to_char().unwrap() } else { c }) } else { text.push(c) }
        is_first = false
    }
}

fn names_closure(text: Str) -> bool {
    text.contains("Box[fn") || text.contains("closure")
}

// For an element that an iterator lends, in the types of the message.
// The value in `missing` from `at` on, as a pattern. Gives where the next one is. `growing` is the first `enum` in it that std may add
// variants to.
fn push_missing(missing: Slice[u32], at: usize, all: Names, inout text: String, inout growing: u32) -> usize {
    let kind = missing[checked at]
    let first = if kind == check_matches.ANY || kind == check_matches.FALSE || kind == check_matches.TRUE { 0u32 } else { missing[checked at + 1] }
    if kind == check_matches.ANY || kind == check_matches.LATER {
        text.push('_')
        if kind == check_matches.ANY { return at + 1 }
        if growing == names.NO_NAME { growing = first }
        return at + 2
    }
    if kind == check_matches.FALSE || kind == check_matches.TRUE {
        text.push_str(if kind == check_matches.TRUE { "true" } else { "false" })
        return at + 1
    }
    var (count, next) = (first, at + 2)
    if kind == check_matches.STRUCT {
        text.push_str(all.name(first))
        count = missing[checked at + 2]
        next = at + 3 + count.to_usize()
    } else if kind == check_matches.VARIANT {
        if first != names.NO_NAME { text.write_format(f"{all.name(first)}.") }
        text.push_str(all.name(missing[checked at + 2]))
        count = missing[checked at + 3]
        next = at + 4
        if count == 0 { return next }
    }
    text.push('(')
    for i in 0..count.to_usize() {
        if i > 0 { text.push_str(", ") }
        if kind == check_matches.STRUCT { text.write_format(f"{all.name(missing[checked at + 3 + i])}: ") }
        next = push_missing(missing, next, all, &text, &growing)
    }
    text.push(')')
    next
}

fn place_hint(text: Str) -> Option[String] {
    if text.contains("[let ") {
        return Some("`let T` is an element that stays in its container; to get a value of your own, take it out with `match` and copy it: `Some(x) => Some(x.clone())`".to_string())
    }
    if text.contains("(let ") || text.contains(", let ") {
        return Some("`let T` is an element that stays in its container; use the parts of the tuple, or make a new tuple with a copy: `(p.0, p.1.clone())`".to_string())
    }
    None
}

// The number of the literal at a token.
// The integer without a type that stands where a float is needed, with a `-` or without.
fn int_for_float(file: File, part: tree.Part, id: u32, ty: u32) -> Option[tree.Node] {
    if id == NONE || !check_exprs.is_float(ty) { return None }
    let node = file.tree.node(part, id)
    match node.kind {
        NodeKind.Int => if files.int_at(file, part, node.last).suffix == names.NO_NAME { Some(node) } else { None },
        NodeKind.Neg => int_for_float(file, part, node.a, ty),
        _ => None,
    }
}

fn literal(file: File, part: tree.Part, token: u32) -> u128 {
    if token & tree.INNER != 0 {
        let t = file.inner.list[checked files.inner_index(part, token)]
        return file.inner.ints[checked t.value.to_usize()].value
    }
    file.tokens.ints[checked file.tokens.list[checked (part.token + token).to_usize()].value.to_usize()].value
}

// A type parameter of a function that nothing says. `on` is what stands in front of the `.`.
fn push_unknown(h: Heads, s: Sources, e: BodyError, all: Names, on: Str, inout text: String) {
    let of = h.spot(s, RowId(n: e.other))
    let id = h.generic(s.file(of.which), of, e.number)
    let param = if id == NONE { "Io" } else { all.name(s.file(of.which).tree.node(of.part, id).a) }
    let name = all.name(e.name)
    text.write_format(f"cannot infer type parameter `{param}` for `{name}`; specify it explicitly (e.g. `{on}")
    if on != "" { text.push_str(".") }
    text.write_format(f"{name}[T](...)`)")
}

// ---- threads ----

fn starter(how: u32) -> Str {
    if how == names.THREAD_SPAWN { "`thread_spawn`" } else if how == names.SPAWN { "`ThreadScope.spawn`" } else { "`TaskGroup.start`" }
}

// What is wrong with a closure that is started on another thread.
fn spawn_report(e: BodyError, name: Str, ty: Str, inout code: Code, inout text: String, inout hint: String) {
    code = Code.E0033
    hint.push_str(FOR_THREADS)
    text.push_str("data-race error: ")
    let by = starter(e.other)
    let (is_thread, is_scope) = (e.other == names.THREAD_SPAWN, e.other == names.SPAWN)
    let task = if is_scope { "scoped thread" } else { "`task_group` task" }
    match e.kind {
        Wrong.SpawnNoClosure => {
            let form = if is_thread { "fn[move ...]() { ... }" } else { "fn() { ... }" }
            text.write_format(f"{by} expects a zero-parameter closure `{form}`")
        }
        Wrong.SpawnInout => text.write_format(f"{task} cannot mutably capture `&{name}`; wrap shared mutable state in `Mutex[T]`, `RwLock[T]`, or an `Atomic*` type"),
        Wrong.SpawnParams => {
            let what = if is_thread || is_scope { by } else { task }
            text.write_format(f"{what} closure must take 0 parameters, got {e.number}")
        }
        Wrong.SpawnReturns => text.write_format(f"{by} closure must return `()`, found `{ty}`"),
        Wrong.SpawnBorrows => text.push_str("`thread_spawn` closure cannot borrow outer variables; capture with `move` or use `thread_scope`"),
        Wrong.SpawnResult => {
            if is_thread { text.write_format(f"`thread_spawn` return type `{ty}` is not `Sendable`") } else { text.write_format(f"the result of a task has the type `{ty}`, which is not `Sendable`") }
        }
        Wrong.SpawnAddress => {
            let marker = MARKERS[checked e.number.to_usize()]
            text.write_format(f"captured variable `{name}` holds the address of a `*T`, so like `*T` it is not `{marker}`")
            hint.clear()
            hint.write_format(f"share the value through `Arc`, `Mutex` or a slice, or wrap the address in a type with `unsafe impl {marker}`")
        }
        Wrong.SpawnInner => {
            let scope = if is_scope { "thread_scope" } else { "task_group" }
            let inside = if is_scope { "`thread_scope`" } else { "the `task_group`" }
            let end = if is_scope { "thread joins" } else { "task finishes" }
            text.write_format(f"{task} cannot borrow `{name}` declared inside {inside} or an inner block (it would be dropped before the {end}; declare `{name}` outside `{scope}` or capture with `move {name}`)")
        }
        _ => {
            let other = if is_thread || is_scope { "thread" } else { "task" }
            if e.number != 0 { text.write_format(f"captured variable `{name}` of type `{ty}` is not `Sync` and cannot be shared across {other}s") } else { text.write_format(f"captured variable `{name}` of type `{ty}` is not `Sendable` and cannot be moved to another {other}") }
        }
    }
}

// ---- loans ----

// What a value of an error about loans is called.
fn push_source(inout out: String, kind: u32, name: Str) {
    if kind == mistakes.A_NAME { out.write_format(f"`{name}`") } else if kind == mistakes.A_PLACE {
        let shown = if name.is_empty() { "?" } else { name }
        out.write_format(f"the place that `{shown}` returned")
    } else if kind == mistakes.AN_ELEMENT { out.push_str("the place that `[i]` returned") } else if kind == mistakes.A_PARAM { out.push_str("a parameter") } else { out.push_str("a temporary value") }
}

comptime let ENDS: Array[Str, 6] = ["was used again", "changed", "changed", "was moved", "was dropped", "changed"]
comptime let AFTER_CHANGE: Str = "make the view again after the change, finish using it before the change, or copy the data out first"
comptime let ONE_CLOSURE: Str = "let only one closure capture the value, and pass it to the other one as a parameter"
comptime let MAKE_AGAIN: Str = "make the closure again after the change, let this closure make the change itself, or pass the value to it as a parameter instead of capturing it"
comptime let HOW_TO_LIVE: Array[Str, 6] = [
    "a mutable view is exclusive: finish using it before using what it borrows from, or make it again afterwards", AFTER_CHANGE,
    MAKE_AGAIN, AFTER_CHANGE, "keep the value it borrows from in a variable that lives longer, or copy the data out", MAKE_AGAIN,
]

fn loan_report(e: BodyError, all: Names, span: Span) -> Report {
    let user_name = if e.name == names.NO_NAME { "" } else { all.name(e.name) }
    let other_name = if e.other == names.NO_NAME { "" } else { all.name(e.other) }
    let (user, source_kind, how) = (e.number >> mistakes.USER & 15, e.number >> mistakes.SOURCE & 15, (e.number & 15).to_usize())
    var (used, source, text) = (String.new(), String.new(), String.new())
    push_source(&used, user, user_name)
    push_source(&source, source_kind, other_name)
    let ended = ENDS[checked how]
    var hint = HOW_TO_LIVE[checked how]
    var code = Code.E0040
    match e.kind {
        Wrong.StaleView => {
            code = Code.E0041
            if user == mistakes.A_HIDDEN {
                text.write_format(f"this loop iterates over a view of {source}, but {source} {ended} during the loop")
            } else {
                let shown = if user == 0 { "a view" } else { used.as_str() }
                text.write_format(f"use of {shown} after {source} {ended}: it borrows from {source}")
            }
        }
        Wrong.StaleLoop => {
            code = Code.E0041
            text.write_format(f"this loop iterates over a view of {source}, but {source} {ended} during the loop")
        }
        Wrong.DropsStale => {
            code = Code.E0041
            text.write_format(f"{used} is dropped after {source} {ended}: it borrows from {source}, and its `drop` uses it")
            hint = "declare the value it borrows from first, so that it is dropped last"
        }
        Wrong.LeavesView => {
            code = Code.E0024
            if user == 0 { text.write_format(f"cannot return a second-class view of {source}") } else { text.write_format(f"cannot leave a second-class view of {source} in `{user_name}`") }
            text.write_format(f": {source} is dropped when the function returns")
            hint = "return an owned value such as `String` or `List[T]`, or borrow from a parameter"
        }
        Wrong.SharesArgument => {
            code = Code.E0010
            text.write_format(f"exclusivity violation: {source} can be changed through one argument of this call and is used or viewed by another")
            hint = "make two separate calls, or copy the viewed data out first"
        }
        Wrong.SharesWithClosure => {
            text.write_format(f"exclusivity violation: {source} is used by an argument of this call and also captured by a closure this call can run")
            hint = "use the value through the closure or through the argument, not both"
        }
        Wrong.ParShares => {
            code = Code.E0034
            text.write_format(f"par for error: the loop body writes {source}, and also uses a view of it that other iterations may be writing to")
            hint = OF_PAR
        }
        Wrong.TwoClosures => {
            text.write_format(f"exclusivity violation: this call can run two closures that captured {source}, and one of them can change it")
            hint = ONE_CLOSURE
        }
        Wrong.ChangesCaptured => {
            text.write_format(f"exclusivity violation: a closure changes {source} while another closure that captured {source} is running")
            hint = ONE_CLOSURE
        }
        Wrong.InPlace => {
            text.write_format(f"exclusivity violation: {source} is used inside a closure that is accessing it in place")
            hint = "use the closure parameter instead, or move this use before or after the access"
        }
        Wrong.TaskSees => {
            code = Code.E0033
            text.write_format(f"data-race error: {source} {ended} while a task started earlier may still be using it")
            hint = FOR_THREADS
        }
        Wrong.LockedCall => {
            code = Code.E0043
            text.push_str(if how == 0 { "a `Mutex` is still locked" } else { "an `RwLock` is still locked" })
            if user == mistakes.A_NAME && !user_name.starts_with("__") { text.write_format(f" by `{user_name}`") }
            text.push_str(" during a call that gets an `Io`, which may wait")
            hint = "copy or move what the call needs out of the lock first, and end the lock before the call: put it in a block of its own"
        }
        Wrong.DropWaits => {
            code = Code.E0044
            text.push_str("`drop` calls a function that gets an `Io`, which may wait")
            hint = DROP_WAITS
        }
        Wrong.KeepsParam => {
            code = Code.E0026
            text.write_format(f"a closure passed to another function cannot store a view of its parameter {used} in {source}: {used} may be dropped or changed right after the call")
            hint = "use a `for` loop, or store a copy such as `s.to_string()`"
        }
        Wrong.BoxLends => {
            code = Code.E0026
            text.push_str("escaping `Box[fn(..)]` closure cannot return a view of a value it captured with `move`")
            hint = "return an owned value (`.clone()`), or call the closure without boxing it"
        }
        Wrong.ThreadLends => {
            code = Code.E0033
            text.push_str("data-race error: `thread_spawn` closure cannot return a view of a value it captured with `move`: the value dies with the thread")
            hint = "return an owned value (`.clone()`)"
        }
        _ => {
            let is_thread = e.kind == Wrong.ThreadBorrowsStr
            code = if is_thread { Code.E0033 } else { Code.E0026 }
            text.push_str(if is_thread { "data-race error: `thread_spawn` closure" } else { "escaping `Box[fn(..)]` closure" })
            let shown = if source_kind == 0 { "a view that its body stores in a captured value" } else { source.as_str() }
            text.write_format(f" cannot borrow outer variables: it captured a `Str` that borrows from {shown}")
            hint = if is_thread { "capture owned values with `move`, such as `s.to_string()`, or a string literal, or use `thread_scope`" } else { "capture owned values with `move`, such as `s.to_string()`, or a string literal" }
        }
    }
    if e.number & 15 == mistakes.CHANGED_COPY && source_kind == mistakes.A_NAME && (e.kind == Wrong.StaleView || e.kind == Wrong.StaleLoop) {
        let keep = f"write `[move {other_name}]` in front of the parameters of the closure to keep the old value; for the new one, make the closure again after the change, or pass the value to it as a parameter".to_string()
        return Report.hinted(code, text.as_str(), keep.as_str(), span)
    }
    Report.hinted(code, text.as_str(), hint, span)
}

enum ReportGroup {
    Loans,
    Par,
    Types,
    Values,
    Calls,
    Moves,
    Parallel,
    Formats,
    Proofs,
}

fn report_group(kind: Wrong) -> ReportGroup {
    match kind {
        Wrong.IntSuffix => ReportGroup.Types,
        Wrong.FloatSuffix => ReportGroup.Types,
        Wrong.TooLarge => ReportGroup.Types,
        Wrong.FStr => ReportGroup.Formats,
        Wrong.Undefined => ReportGroup.Types,
        Wrong.Unqualified => ReportGroup.Types,
        Wrong.StdVariant => ReportGroup.Values,
        Wrong.Twice => ReportGroup.Types,
        Wrong.OpTypes => ReportGroup.Values,
        Wrong.Arithmetic => ReportGroup.Types,
        Wrong.Bitwise => ReportGroup.Types,
        Wrong.ShiftLeft => ReportGroup.Types,
        Wrong.ShiftAmount => ReportGroup.Types,
        Wrong.Logical => ReportGroup.Types,
        Wrong.NoBool => ReportGroup.Types,
        Wrong.Branches => ReportGroup.Types,
        Wrong.Mismatch => ReportGroup.Types,
        Wrong.ReturnInDefer => ReportGroup.Types,
        Wrong.ReturnNever => ReportGroup.Types,
        Wrong.NoReturnValue => ReportGroup.Types,
        Wrong.FnReturns => ReportGroup.Calls,
        Wrong.FnEnds => ReportGroup.Calls,
        Wrong.Endless => ReportGroup.Types,
        Wrong.NoTuple => ReportGroup.Values,
        Wrong.TupleCount => ReportGroup.Values,
        Wrong.Unused => ReportGroup.Types,
        Wrong.UnusedResult => ReportGroup.Values,
        Wrong.UnusedFn => ReportGroup.Calls,
        Wrong.GuardDropped => ReportGroup.Moves,
        Wrong.NeverRuns => ReportGroup.Types,
        Wrong.SameCondition => ReportGroup.Types,
        Wrong.ComparedWithItself => ReportGroup.Types,
        Wrong.TooFar => ReportGroup.Types,
        Wrong.UselessChecked => ReportGroup.Types,
        Wrong.Hides => ReportGroup.Types,
        Wrong.NeverRead => ReportGroup.Moves,
        Wrong.NoPlace => ReportGroup.Types,
        Wrong.NoStruct => ReportGroup.Values,
        Wrong.NoField => ReportGroup.Values,
        Wrong.PrivateField => ReportGroup.Values,
        Wrong.CellField => ReportGroup.Values,
        Wrong.PartOfTemporary => ReportGroup.Types,
        Wrong.NoTupleIndex => ReportGroup.Values,
        Wrong.TupleEnds => ReportGroup.Values,
        Wrong.Immutable => ReportGroup.Moves,
        Wrong.ReadOnlyPlace => ReportGroup.Moves,
        Wrong.ChangesTemporary => ReportGroup.Types,
        Wrong.ReadOnlySlice => ReportGroup.Moves,
        Wrong.WholeElement => ReportGroup.Types,
        Wrong.ImmutableTarget => ReportGroup.Moves,
        Wrong.NoIndex => ReportGroup.Values,
        Wrong.BuiltInArgs => ReportGroup.Calls,
        Wrong.IndexType => ReportGroup.Values,
        Wrong.NoSlice => ReportGroup.Values,
        Wrong.BoundType => ReportGroup.Calls,
        Wrong.IdType => ReportGroup.Values,
        Wrong.IdField => ReportGroup.Values,
        Wrong.PartOfData => ReportGroup.Types,
        Wrong.AssignsItself => ReportGroup.Moves,
        Wrong.AssignType => ReportGroup.Moves,
        Wrong.CompoundNumber => ReportGroup.Types,
        Wrong.CompoundBits => ReportGroup.Types,
        Wrong.CompoundShift => ReportGroup.Types,
        Wrong.NoCompound => ReportGroup.Types,
        Wrong.CastArgs => ReportGroup.Calls,
        Wrong.NoCast => ReportGroup.Types,
        Wrong.CastToChar => ReportGroup.Types,
        Wrong.LossyCast => ReportGroup.Types,
        Wrong.RangeType => ReportGroup.Values,
        Wrong.EmptyRange => ReportGroup.Values,
        Wrong.NoIter => ReportGroup.Types,
        Wrong.NoTupleItem => ReportGroup.Values,
        Wrong.ItemCount => ReportGroup.Types,
        Wrong.NoLoopToBreak => ReportGroup.Types,
        Wrong.NoLoopToContinue => ReportGroup.Types,
        Wrong.BreakInDefer => ReportGroup.Types,
        Wrong.ContinueInDefer => ReportGroup.Types,
        Wrong.ErrDeferResult => ReportGroup.Values,
        Wrong.ReadOnlyBinding => ReportGroup.Moves,
        Wrong.NoColumnView => ReportGroup.Values,
        Wrong.Columns => ReportGroup.Values,
        Wrong.Pointer => ReportGroup.Values,
        Wrong.Reference => ReportGroup.Moves,
        Wrong.TryInDefer => ReportGroup.Types,
        Wrong.NoTry => ReportGroup.Types,
        Wrong.TryOption => ReportGroup.Values,
        Wrong.TryResult => ReportGroup.Values,
        Wrong.TryFailure => ReportGroup.Types,
        Wrong.NoArms => ReportGroup.Values,
        Wrong.Arms => ReportGroup.Values,
        Wrong.TwiceInPattern => ReportGroup.Values,
        Wrong.NoBoolValue => ReportGroup.Types,
        Wrong.NoIntValue => ReportGroup.Types,
        Wrong.PatternSuffix => ReportGroup.Values,
        Wrong.NoCharValue => ReportGroup.Types,
        Wrong.PatternRange => ReportGroup.Values,
        Wrong.NoTupleValue => ReportGroup.Values,
        Wrong.PatternParts => ReportGroup.Values,
        Wrong.NoEnumValue => ReportGroup.Values,
        Wrong.NoModule => ReportGroup.Types,
        Wrong.OtherModule => ReportGroup.Types,
        Wrong.OtherEnum => ReportGroup.Values,
        Wrong.OtherType => ReportGroup.Values,
        Wrong.RestOfVariant => ReportGroup.Values,
        Wrong.NamedInVariant => ReportGroup.Values,
        Wrong.VariantParts => ReportGroup.Values,
        Wrong.NoPatternName => ReportGroup.Values,
        Wrong.FieldTwice => ReportGroup.Values,
        Wrong.LeavesOut => ReportGroup.Types,
        Wrong.NotCovered => ReportGroup.Types,
        Wrong.ArmNotReached => ReportGroup.Values,
        Wrong.UsesMoved => ReportGroup.Moves,
        Wrong.UsesMovedPart => ReportGroup.Moves,
        Wrong.UsesMovedField => ReportGroup.Moves,
        Wrong.AssignsMoved => ReportGroup.Moves,
        Wrong.MovesPart => ReportGroup.Moves,
        Wrong.MovedBeforeDefer => ReportGroup.Moves,
        Wrong.MovesLent => ReportGroup.Moves,
        Wrong.MovesFromDrop => ReportGroup.Moves,
        Wrong.MovesCapture => ReportGroup.Moves,
        Wrong.MovesPartOfLent => ReportGroup.Moves,
        Wrong.MovesPlace => ReportGroup.Moves,
        Wrong.MovesIndexed => ReportGroup.Moves,
        Wrong.StaleView => ReportGroup.Loans,
        Wrong.StaleLoop => ReportGroup.Loans,
        Wrong.DropsStale => ReportGroup.Loans,
        Wrong.LeavesView => ReportGroup.Loans,
        Wrong.SharesArgument => ReportGroup.Loans,
        Wrong.SharesWithClosure => ReportGroup.Loans,
        Wrong.ParShares => ReportGroup.Loans,
        Wrong.TwoClosures => ReportGroup.Loans,
        Wrong.ChangesCaptured => ReportGroup.Loans,
        Wrong.KeepsParam => ReportGroup.Loans,
        Wrong.BoxLends => ReportGroup.Loans,
        Wrong.BoxBorrowsStr => ReportGroup.Loans,
        Wrong.ThreadLends => ReportGroup.Loans,
        Wrong.ThreadBorrowsStr => ReportGroup.Loans,
        Wrong.InsideCount => ReportGroup.Types,
        Wrong.NoClosureInside => ReportGroup.Calls,
        Wrong.NoCopyInside => ReportGroup.Moves,
        Wrong.InPlace => ReportGroup.Loans,
        Wrong.TaskSees => ReportGroup.Loans,
        Wrong.LockedCall => ReportGroup.Loans,
        Wrong.DropWaits => ReportGroup.Loans,
        Wrong.RegionCount => ReportGroup.Types,
        Wrong.RegionTypeArg => ReportGroup.Calls,
        Wrong.RegionDrops => ReportGroup.Moves,
        Wrong.RegionNoId => ReportGroup.Types,
        Wrong.RegionMoves => ReportGroup.Moves,
        Wrong.RegionLeaves => ReportGroup.Types,
        Wrong.RegionKeeps => ReportGroup.Types,
        Wrong.SpawnCount => ReportGroup.Parallel,
        Wrong.SpawnNoClosure => ReportGroup.Parallel,
        Wrong.SpawnInout => ReportGroup.Parallel,
        Wrong.SpawnParams => ReportGroup.Parallel,
        Wrong.SpawnReturns => ReportGroup.Parallel,
        Wrong.SpawnBorrows => ReportGroup.Parallel,
        Wrong.SpawnResult => ReportGroup.Parallel,
        Wrong.TaskLends => ReportGroup.Parallel,
        Wrong.SpawnAddress => ReportGroup.Parallel,
        Wrong.SpawnInner => ReportGroup.Parallel,
        Wrong.SpawnCaptures => ReportGroup.Parallel,
        Wrong.ParPair => ReportGroup.Par,
        Wrong.ParBounds => ReportGroup.Par,
        Wrong.ParGrain => ReportGroup.Par,
        Wrong.ParBind => ReportGroup.Par,
        Wrong.ParOver => ReportGroup.Par,
        Wrong.ParElement => ReportGroup.Par,
        Wrong.ParPartsCount => ReportGroup.Par,
        Wrong.ParPartsMark => ReportGroup.Par,
        Wrong.ParPartsOf => ReportGroup.Par,
        Wrong.ParPartsFixed => ReportGroup.Par,
        Wrong.ParPartsType => ReportGroup.Par,
        Wrong.ParPartsSend => ReportGroup.Par,
        Wrong.ParChunkSize => ReportGroup.Par,
        Wrong.ParOffsets => ReportGroup.Par,
        Wrong.ParOffsetsBind => ReportGroup.Par,
        Wrong.ParPartsUsed => ReportGroup.Par,
        Wrong.ParReduceSend => ReportGroup.Par,
        Wrong.ParReduceCopy => ReportGroup.Par,
        Wrong.ParNumeric => ReportGroup.Par,
        Wrong.ParOperator => ReportGroup.Par,
        Wrong.ParOperatorTakes => ReportGroup.Par,
        Wrong.ParOperatorKind => ReportGroup.Par,
        Wrong.ParYields => ReportGroup.Par,
        Wrong.ParBreak => ReportGroup.Par,
        Wrong.ParReturn => ReportGroup.Par,
        Wrong.ParTry => ReportGroup.Par,
        Wrong.ParAddress => ReportGroup.Par,
        Wrong.ParShared => ReportGroup.Par,
        Wrong.ParEvery => ReportGroup.Par,
        Wrong.ParOwn => ReportGroup.Par,
        Wrong.ParNoIndex => ReportGroup.Par,
        Wrong.ParStrides => ReportGroup.Par,
        Wrong.ParReaches => ReportGroup.Par,
        Wrong.CapturesElement => ReportGroup.Calls,
        Wrong.NoVariant => ReportGroup.Values,
        Wrong.NeedsValues => ReportGroup.Types,
        Wrong.UnknownArgs => ReportGroup.Calls,
        Wrong.UnknownArg => ReportGroup.Calls,
        Wrong.UnknownStruct => ReportGroup.Values,
        Wrong.HidesType => ReportGroup.Values,
        Wrong.CannotMake => ReportGroup.Types,
        Wrong.FieldCount => ReportGroup.Values,
        Wrong.ValueCount => ReportGroup.Types,
        Wrong.SomeNamed => ReportGroup.Values,
        Wrong.NoFieldOn => ReportGroup.Values,
        Wrong.NoFieldOnVariant => ReportGroup.Values,
        Wrong.DuplicateField => ReportGroup.Values,
        Wrong.FieldType => ReportGroup.Values,
        Wrong.PartMismatch => ReportGroup.Types,
        Wrong.EmptyArray => ReportGroup.Values,
        Wrong.UndefinedFn => ReportGroup.Calls,
        Wrong.NamedArgs => ReportGroup.Calls,
        Wrong.ArgCount => ReportGroup.Calls,
        Wrong.NeedsInout => ReportGroup.Moves,
        Wrong.NeedsMove => ReportGroup.Moves,
        Wrong.UnexpectedInout => ReportGroup.Moves,
        Wrong.ProgramStart => ReportGroup.Types,
        Wrong.UnsafeCall => ReportGroup.Calls,
        Wrong.UnsafeC => ReportGroup.Types,
        Wrong.UnsafeUnion => ReportGroup.Types,
        Wrong.UnsafeGlobal => ReportGroup.Types,
        Wrong.CTypeArgs => ReportGroup.Calls,
        Wrong.NoTypeArgs => ReportGroup.Calls,
        Wrong.FnTypeArgs => ReportGroup.Calls,
        Wrong.UnknownFnArg => ReportGroup.Calls,
        Wrong.PtrOf => ReportGroup.Types,
        Wrong.UselessForCall => ReportGroup.Calls,
        Wrong.CallsDrop => ReportGroup.Moves,
        Wrong.NoFunctionOn => ReportGroup.Types,
        Wrong.OldFromUtf8 => ReportGroup.Types,
        Wrong.FilledCount => ReportGroup.Types,
        Wrong.FilledType => ReportGroup.Values,
        Wrong.FilledElement => ReportGroup.Types,
        Wrong.MakesIo => ReportGroup.Types,
        Wrong.UnknownTypeArg => ReportGroup.Calls,
        Wrong.PrivateMethod => ReportGroup.Calls,
        Wrong.Ambiguous => ReportGroup.Types,
        Wrong.UnknownMethod => ReportGroup.Calls,
        Wrong.NoLenOfText => ReportGroup.Types,
        Wrong.NotIterator => ReportGroup.Types,
        Wrong.UnsafeMethod => ReportGroup.Calls,
        Wrong.MethodCount => ReportGroup.Calls,
        Wrong.MethodTypeArgs => ReportGroup.Calls,
        Wrong.UnknownMethodArg => ReportGroup.Calls,
        Wrong.WholeReceiver => ReportGroup.Types,
        Wrong.ImmutableReceiver => ReportGroup.Moves,
        Wrong.CopyArgs => ReportGroup.Moves,
        Wrong.NoCopyMethod => ReportGroup.Moves,
        Wrong.ReadOnlyElement => ReportGroup.Moves,
        Wrong.ReadOnlyLent => ReportGroup.Moves,
        Wrong.TakesColumn => ReportGroup.Values,
        Wrong.NoOperator => ReportGroup.Types,
        Wrong.NoUnary => ReportGroup.Types,
        Wrong.IndexTraitType => ReportGroup.Calls,
        Wrong.NewValueReturned => ReportGroup.Types,
        Wrong.PlaceType => ReportGroup.Values,
        Wrong.WholeReturned => ReportGroup.Moves,
        Wrong.ByValue => ReportGroup.Moves,
        Wrong.PassedOn => ReportGroup.Types,
        Wrong.RequiresBool => ReportGroup.Proofs,
        Wrong.RequiresUsize => ReportGroup.Proofs,
        Wrong.NoProof => ReportGroup.Proofs,
        Wrong.NoProofNotEqual => ReportGroup.Proofs,
        Wrong.NoProofValue => ReportGroup.Proofs,
        Wrong.NoProofElement => ReportGroup.Proofs,
        Wrong.NoParam => ReportGroup.Proofs,
        Wrong.NoNumber => ReportGroup.Proofs,
        Wrong.NoLen => ReportGroup.Proofs,
        Wrong.TooLargeToProve => ReportGroup.Proofs,
        Wrong.NeedsParamType => ReportGroup.Values,
        Wrong.ClosureForC => ReportGroup.Calls,
        Wrong.TwiceParam => ReportGroup.Types,
        Wrong.TwiceCaptured => ReportGroup.Calls,
        Wrong.CapturesUndefined => ReportGroup.Calls,
        Wrong.CapturesImmutable => ReportGroup.Moves,
        Wrong.CapturesFrozen => ReportGroup.Calls,
        Wrong.ReadOnlyCapture => ReportGroup.Moves,
        Wrong.MovesBorrowed => ReportGroup.Moves,
        Wrong.MovesCaptured => ReportGroup.Moves,
        Wrong.CapturesCaptured => ReportGroup.Calls,
        Wrong.ClosureReturns => ReportGroup.Calls,
        Wrong.NoCallable => ReportGroup.Calls,
        Wrong.InoutCallable => ReportGroup.Moves,
        Wrong.OtherCallable => ReportGroup.Calls,
        Wrong.NoFunction => ReportGroup.Types,
        Wrong.BoxedArgCount => ReportGroup.Calls,
        Wrong.RequiresValue => ReportGroup.Types,
        Wrong.UnsafeValue => ReportGroup.Types,
        Wrong.NeverValue => ReportGroup.Types,
        Wrong.PlaceValue => ReportGroup.Types,
        Wrong.CallbackType => ReportGroup.Calls,
        Wrong.BoxesOther => ReportGroup.Calls,
        Wrong.BoxBorrows => ReportGroup.Moves,
        Wrong.BoxInout => ReportGroup.Moves,
        Wrong.BoxKeepsIo => ReportGroup.Calls,
        Wrong.MayChange => ReportGroup.Types,
        Wrong.NotSureMarker => ReportGroup.Types,
        Wrong.CapturedNoMarker => ReportGroup.Calls,
        Wrong.IterCount => ReportGroup.Types,
        Wrong.IterNumber => ReportGroup.Types,
        Wrong.IterInout => ReportGroup.Moves,
        Wrong.IterParams => ReportGroup.Types,
        Wrong.IterParamType => ReportGroup.Values,
        Wrong.NoOtherIter => ReportGroup.Types,
        Wrong.ChainItem => ReportGroup.Types,
        Wrong.NoSum => ReportGroup.Types,
        Wrong.NoOption => ReportGroup.Values,
        Wrong.CollectArgs => ReportGroup.Calls,
        Wrong.CollectUnknown => ReportGroup.Types,
        Wrong.CollectLent => ReportGroup.Types,
        Wrong.CollectNoList => ReportGroup.Types,
        Wrong.VectorLoop => ReportGroup.Values,
        Wrong.Lanes => ReportGroup.Values,
        Wrong.AtComptime => ReportGroup.Types,
        Wrong.OutOfArray => ReportGroup.Values,
        Wrong.OutOfTable => ReportGroup.Types,
        Wrong.SaysError => ReportGroup.Values,
        Wrong.RuntimeOnly => ReportGroup.Types,
        Wrong.RuntimeVar => ReportGroup.Types,
        Wrong.ConstantCircle => ReportGroup.Moves,
        Wrong.ConstantType => ReportGroup.Moves,
        Wrong.ParamValue => ReportGroup.Types,
        Wrong.LengthValue => ReportGroup.Types,
        Wrong.AppliedName => ReportGroup.Calls,
        Wrong.CollectOther => ReportGroup.Types,
        Wrong.FStrMethod => ReportGroup.Formats,
        Wrong.FormatCount => ReportGroup.Formats,
        Wrong.FormatArg => ReportGroup.Formats,
        Wrong.NotInteger => ReportGroup.Formats,
        Wrong.NotFloat => ReportGroup.Formats,
        Wrong.NoFormat => ReportGroup.Formats,
        Wrong.NoFormatTrait => ReportGroup.Formats,
        Wrong.Allocates => ReportGroup.Formats,
        Wrong.Placeholder => ReportGroup.Formats,
        Wrong.RegionTypes => ReportGroup.Values,
        Wrong.FormatTuple => ReportGroup.Formats,
        Wrong.FormatInout => ReportGroup.Formats,
        Wrong.FormatTarget => ReportGroup.Formats,
    }
}

fn report_types(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.IntSuffix => text.write_format(f"unsupported integer suffix `{name}`"),
        Wrong.FloatSuffix => text.write_format(f"unknown float literal suffix `{name}` (expected `f32` or `f64`)"),
        Wrong.TooLarge => {
            code = Code.E0053
            text.push_str(if e.number != 0 { "`-" } else { "`" })
            text.write_format(f"{literal(s.file(at.which), at.part, e.last)}` does not fit in `{ty}`")
            hint.push_str("use a type that holds it: write the type at the variable, or behind the number, as in `300u16`")
        }
        Wrong.Undefined => {
            code = Code.E0003
            text.write_format(f"undefined variable `{name}`")
            hint.push_str(if e.name == names.ENV { "the arguments of the program are `io.args()`, with `let io = BlockingIo.new()`" } else { "check the spelling or declare the binding with `let` / `var`" })
        }
        Wrong.Unqualified => {
            code = Code.E0013
            text.write_format(f"enum variant `{name}` must be qualified as `{other}.{name}`")
            hint.push_str("prefix user enum variants with their enum name (`Enum.Variant`)")
            return Some(Report.hinted(code, text.as_str(), hint.as_str(), span) .replacing_at(start, f"qualify variant as `{other}.{name}`".to_string().as_str(), f"{other}.".to_string().as_str()))
        }
        Wrong.Twice => {
            code = Code.E0007
            text.write_format(f"duplicate name `{name}`")
            hint.push_str("rename one of the duplicate definitions")
        }
        Wrong.Arithmetic => {
            code = Code.E0022
            text.push_str("arithmetic operator requires numeric operands")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.Bitwise => text.push_str("bitwise operator requires integer or `bool` operands"),
        Wrong.ShiftLeft => text.push_str("shift operator requires an integer left operand"),
        Wrong.ShiftAmount => text.write_format(f"shift amount must be an integer, found `{ty}`"),
        Wrong.Logical => text.push_str("logical operator requires `bool` operands"),
        Wrong.NoBool => text.push_str(if e.number == 0 { "`if` condition must be `bool`" } else { "`while` condition must be `bool`" }),
        Wrong.Branches => text.write_format(f"`if`/`else` branch mismatch: `{ty}` vs `{ty2}`"),
        Wrong.Mismatch => {
            text.write_format(f"{WHAT[checked e.number.to_usize()]}: expected `{ty}`, found `{ty2}`")
            if e.range_of != check_types.ERROR { return Some(range_report(e, text.as_str(), span, h, s, all)) }
            return Some(with_text_hint(Report.new(code, text.as_str(), place_hint(text.as_str()), span), e, e.ty, e.ty2, h, s, all))
        }
        Wrong.ReturnInDefer => {
            code = Code.E0023
            text.push_str("`return` is not allowed inside `defer` or `errdefer`")
            hint.push_str(IN_DEFER)
        }
        Wrong.ReturnNever => text.push_str("`return` in a function that returns `Never`"),
        Wrong.NoReturnValue => text.push_str("missing return value"),
        Wrong.Endless => {
            code = Code.E0064
            let how = if e.number == 0 { "larger types" } else { "other values" }
            text.write_format(f"`{name}` needs itself with {how} each time, without an end")
            if e.number == 0 {
                hint.write_format(f"call `{name}` with the same types inside of itself, or use a loop")
            } else {
                hint.push_str("end it with an `if` about the values: the branch that is not taken is not compiled; or use a loop")
            }
        }
        Wrong.Unused => {
            code = Code.E0049
            text.write_format(f"this value of type `{ty}` is not used")
            hint.push_str(if e.number == EQUAL { "`==` only compares; `=` assigns" } else { "use the value, or ignore it on purpose with `let _ = ...`" })
            let made = Report.hinted(code, text.as_str(), hint.as_str(), span)
            return Some(if e.number == IGNORED { made.replacing_at(start, "ignore the value", "let _ = ") } else { made })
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
            h.push_type(e.ty, NO_ROW, s, all, &ty)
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
        Wrong.NoPlace => text.push_str("expression is not a mutable place"),
        Wrong.PartOfTemporary => {
            text.write_format(f"cannot take a part of a temporary `{ty}`: it must be dropped, but no variable owns it")
            hint.push_str("put it in a variable first: `let x = ...`")
        }
        Wrong.ChangesTemporary => text.push_str("cannot mutate a temporary value; put it in a `var` first"),
        Wrong.WholeElement => {
            code = Code.E0037
            text.push_str("cannot pass whole element of `@soa` `List[T]` as `inout` (fields are stored in separate arrays; pass a field like `&ps[i].field` or copy out and assign back)")
            hint.push_str(ON_COLUMNS)
        }
        Wrong.PartOfData => {
            code = Code.E0028
            text.write_format(f"`@derive({name})` needs `{name}` for each part, and `{ty}` does not have it")
            if e.ty == check_types.STR {
                hint.push_str("a `Str` only looks at a text that somebody else has; use `String`")
            } else {
                hint.write_format(f"a type has it by `@derive({name})` or an `impl {name}`, and a list, map or tuple if all in it have it")
            }
        }
        Wrong.CompoundNumber => {
            code = Code.E0022
            text.push_str("compound assignment requires a numeric type")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.CompoundBits => {
            code = Code.E0022
            text.push_str("bitwise compound assignment requires an integer or `bool` type")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.CompoundShift => {
            code = Code.E0022
            text.push_str("shift compound assignment requires an integer target")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.NoCompound => {
            code = Code.E0022
            text.write_format(f"compound assignment `{name}Assign` is not implemented for `{ty}` (implement trait `{name}`)")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.NoIter => {
            code = Code.E0015
            text.write_format(f"type `{ty}` does not implement trait `Iter` (required by `for ... in`)")
            let made = Report.hinted(code, text.as_str(), ITERATORS[checked e.number.to_usize()], span)
            return Some(if e.number == 4 { made.replacing_at(Span(start: span.end, end: span.end), "add `.into_iter()`", ".into_iter()") } else { made })
        }
        Wrong.ItemCount => text.write_format(f"`for` tuple pattern has {e.number} bindings, expected {e.other}"),
        Wrong.NoLoopToBreak => {
            code = Code.E0062
            text.push_str("`break` outside of a loop")
            hint.push_str(if e.number != 0 { "a closure is a function of its own: `break` cannot reach a loop around it; return a value and check it there" } else { "remove it, or write `return` to leave the function" })
        }
        Wrong.NoLoopToContinue => {
            code = Code.E0062
            text.push_str("`continue` outside of a loop")
            hint.push_str(if e.number != 0 { "a closure is a function of its own: `continue` cannot reach a loop around it; return a value and check it there" } else { "remove it, or write `return` to leave the function" })
        }
        Wrong.BreakInDefer => {
            code = Code.E0023
            text.push_str("`break` is not allowed inside `defer` or `errdefer`")
            hint.push_str(LEAVES_DEFER)
        }
        Wrong.ContinueInDefer => {
            code = Code.E0023
            text.push_str("`continue` is not allowed inside `defer` or `errdefer`")
            hint.push_str(LEAVES_DEFER)
        }
        Wrong.TryInDefer => {
            code = Code.E0019
            text.push_str("`?` is not allowed inside `defer` or `errdefer`")
            hint.push_str(ONLY_OPTIONS)
        }
        Wrong.NoTry => {
            code = Code.E0019
            text.push_str("`?` requires `Option[T]` or `Result[T, E]`, found `")
            text.push_str(if e.ty == check_types.ERROR { name } else { ty.as_str() })
            text.push('`')
            hint.push_str(ONLY_OPTIONS)
        }
        Wrong.TryFailure => {
            code = Code.E0019
            text.write_format(f"`?` error type mismatch: expression has `{ty}`, function returns `{ty2}`")
            hint.push_str(ONLY_OPTIONS)
        }
        Wrong.NoBoolValue => text.push_str("bool pattern on non-`bool` scrutinee"),
        Wrong.NoIntValue => text.push_str("integer pattern on non-integer scrutinee"),
        Wrong.NoCharValue => text.push_str("char pattern on non-`char` scrutinee"),
        Wrong.NoModule => {
            code = Code.E0020
            text.write_format(f"unknown module `{name}`")
            hint.push_str("verify the `.ks` file path and exported item name")
        }
        Wrong.OtherModule => text.write_format(f"pattern module `{name}` does not match scrutinee enum `{other}`"),
        Wrong.LeavesOut => {
            text.write_format(f"pattern for `{name}` leaves out ")
            for i in 0..e.other {
                if i > 0 { text.push_str(", ") }
                text.write_format(f"`{all.name(missing[checked (e.number + i).to_usize()])}`")
            }
            hint.push_str("give every field a pattern, or end the pattern with `..`")
        }
        Wrong.NotCovered => {
            code = Code.E0012
            let at = e.number.to_usize()
            let unnamed = missing[checked at].to_usize()
            var (value, growing) = (String.new(), e.name)
            let _ = push_missing(missing, at + 1 + unnamed, all, &value, &growing)
            if e.ty == check_types.BOOL {
                text.push_str("non-exhaustive `match` on `bool`")
            } else if e.other != names.NO_NAME {
                text.write_format(f"non-exhaustive `match` on `{ty}`: missing ")
                for i in 0..unnamed {
                    if i > 0 { text.push_str(", ") }
                    text.push_str(all.name(missing[checked at + 1 + i]))
                }
                if unnamed == 0 { text.write_format(f"`{value}`") }
            } else if value.as_str() != "_" {
                text.write_format(f"non-exhaustive `match`: missing `{value}`")
            } else {
                text.push_str("non-exhaustive `match`: add a wildcard `_ => ...` arm")
            }
            if growing == names.NO_NAME {
                hint.push_str("add arms for the missing cases or a catch-all `_ => ...` arm")
            } else {
                hint.write_format(f"a later std can have more kinds of `{all.name(growing)}`: write an arm for all others, as in `_ => ...`")
            }
        }
        Wrong.NoCast => {
            code = Code.E0022
            text.write_format(f"cannot call `.{name}()` on `{ty}`")
            hint.push_str(if e.ty == check_types.BOOL { "write `if b { 1 } else { 0 }`" } else { NEEDS_NUMBER })
        }
        Wrong.CastToChar => {
            code = Code.E0022
            text.write_format(f"cannot call `.{name}()`: the result could be a number that is no `char`")
            hint.push_str("write `.try_to_char()`, which is `None` if there is no such `char`")
        }
        Wrong.LossyCast => {
            text.write_format(f"`.{name}()` on `{ty}` can change the value: not every `{ty}` fits in `{ty2}`")
            check_casts.push_hint(e.number, ty2.as_str(), &hint)
        }
        Wrong.NeedsValues => text.write_format(f"enum variant `{other}.{name}` requires field arguments"),
        Wrong.CannotMake => {
            code = Code.E0021
            let row = h.decls.rows[checked RowId(n: e.number)]
            let of = all.name(row.name)
            let id = h.decls.module(row)
            let module = s.module(id).name.as_str()
            text.write_format(f"`{of}` in module `{module}` cannot be created here: its field `{name}` is private")
            hint.write_format(f"call a function of `{module}` that returns a `{of}`, or write `pub` in front of the fields of `{of}`")
        }
        Wrong.ValueCount => text.write_format(f"variant `{name}` expects {e.number} arguments, got {e.other}"),
        Wrong.PartMismatch => {
            text.push_str(if e.number == 0 { "variant field type mismatch" } else { "array element mismatch" })
            text.write_format(f": expected `{ty}`, found `{ty2}`")
        }
        Wrong.ProgramStart => {
            code = Code.E0042
            text.write_format(f"`{name}` starts a program or a test, so other code cannot call it")
            hint.push_str("move what both need into a function that takes `io: Io`")
        }
        Wrong.UnsafeC => {
            code = Code.E0031
            text.push_str("unsafe operation: calling `extern \"C\" fn ")
            text.write_format(f"{name}` requires an `unsafe` block or `unsafe fn`")
            hint.push_str(IN_UNSAFE)
        }
        Wrong.UnsafeUnion => {
            code = Code.E0031
            text.write_format(f"unsafe operation: reading field `{name}` of `@union` requires an `unsafe` block or `unsafe fn`")
            hint.push_str(IN_UNSAFE)
        }
        Wrong.UnsafeGlobal => {
            code = Code.E0031
            text.write_format(f"unsafe operation: accessing `extern \"C\" let {name}` requires an `unsafe` block or `unsafe fn`")
            hint.push_str(IN_UNSAFE)
        }
        Wrong.PtrOf => text.push_str("`ptr_of` expects a single `&place` argument (e.g. `ptr_of(&x)`)"),
        Wrong.NoFunctionOn => {
            code = Code.E0004
            text.push_str("undefined function `")
            similar.push_head(h, e.other, all, &text)
            text.write_format(f".{name}`")
            similar.push_function_hint(h, s, module, e.other, name, all, &hint)
        }
        Wrong.TwiceParam => {
            code = Code.E0007
            text.write_format(f"duplicate parameter `{name}`")
            hint.push_str("rename one of the duplicate definitions")
        }
        Wrong.NoFunction => text.write_format(f"cannot call a value of type `{ty}`"),
        Wrong.RequiresValue => {
            code = Code.E0047
            text.write_format(f"`{name}` has `requires`, so it cannot be a function value")
            hint.push_str("call it in a closure that makes sure of the condition")
        }
        Wrong.UnsafeValue => {
            code = Code.E0031
            text.write_format(f"unsafe operation: cannot use `unsafe fn {name}` as a safe function value (wrap it in a closure with an `unsafe` block instead)")
            hint.push_str(IN_UNSAFE)
        }
        Wrong.NeverValue => {
            text.write_format(f"`{name}` never returns, so it is no function value")
            hint.push_str("call it in a closure")
        }
        Wrong.PlaceValue => {
            code = Code.E0024
            text.write_format(f"`{name}` returns a second-class place (`{ty}`) and cannot be used as a function value")
            hint.push_str("use an owned type such as `List[T]` or `String` when storing in fields or returning")
        }
        Wrong.MayChange => {
            code = Code.E0033
            text.push_str("data-race error: this closure may change its captured values, so it is not `Sync`")
            hint.push_str("write the closure directly in `Box.new(...)`, where the type `Box[fn(..) + Sync]` is known")
        }
        Wrong.NotSureMarker => {
            code = Code.E0033
            text.write_format(f"data-race error: cannot tell if this closure is `{MARKERS[checked e.number.to_usize()]}`")
            hint.push_str("write the closure directly in `Box.new(...)`")
        }
        Wrong.RegionCount => text.write_format(f"`Region.{name}` expects {e.number} argument(s), got {e.other}"),
        Wrong.RegionNoId => text.write_format(f"`Region.{name}` expects a `RegionId[T]` as its first argument"),
        Wrong.RegionLeaves => {
            code = Code.E0035
            text.write_format(f"region escape: a value that may point into region `{all.name(e.other)}` cannot leave the region block")
            hint.push_str(IN_REGION)
        }
        Wrong.RegionKeeps => {
            code = Code.E0035
            let of_region = all.name(e.other)
            text.push_str("region escape: ")
            if e.name == names.NO_NAME || name.starts_with("__") { text.push_str("a temporary value") } else { text.write_format(f"`{name}`") }
            text.write_format(f" is declared outside region `{of_region}`, so it cannot keep a value that may point into `{of_region}`")
            hint.push_str(IN_REGION)
        }
        Wrong.IterCount => text.write_format(f"`Iter.{name}` expects {e.number} argument(s), got {e.other}"),
        Wrong.IterNumber => text.write_format(f"`Iter.{name}` expects `usize`, found `{ty}`"),
        Wrong.IterParams => {
            text.write_format(f"callable signature mismatch: this closure has {e.number} parameter(s), but gets {e.other}")
            return Some(Report.new(code, text.as_str(), None, span))
        }
        Wrong.NoOtherIter => {
            code = Code.E0015
            text.write_format(f"type `{ty}` does not implement trait `Iter` (required by `Iter.{name}`)")
            hint.push_str("add `impl Trait for Type { ... }` for this type")
        }
        Wrong.ChainItem => text.write_format(f"`Iter.chain` item type mismatch: expected `{ty}`, found `{ty2}`"),
        Wrong.NoSum => text.write_format(f"`Iter.sum` is not supported for item type `{ty}`"),
        Wrong.CollectUnknown => text.push_str("cannot infer target collection type for `.collect()`; specify e.g. `.collect[List[i64]]()` or annotate the binding"),
        Wrong.CollectLent => {
            code = Code.E0011
            text.write_format(f"`.collect()` needs elements it can own, but this iterator only borrows each `{ty}`")
            hint.push_str("copy them first with `.map(fn(x) => x.clone())`, or take them out of the container with `.into_iter()`")
        }
        Wrong.CollectNoList => text.push_str("`collect` target must be `List`, `Set`, `Map`, or `String`"),
        Wrong.CollectOther => text.write_format(f"`collect` does not support target type `{name}`"),
        Wrong.OldFromUtf8 => text.push_str("`Str.from_utf8` was renamed to `Str.try_from_utf8` (`try_` prefix for functions that may fail)"),
        Wrong.FilledCount => text.push_str("`Array.filled` expects 1 argument"),
        Wrong.FilledElement => text.write_format(f"`Array.filled` element mismatch: expected `{ty}`, found `{ty2}`"),
        Wrong.MakesIo => {
            code = Code.E0042
            text.write_format(f"`{name}.new()` is only allowed in `main` and in `@test` functions")
            hint.push_str("take `io: Io` as a parameter and pass it on from `main`")
        }
        Wrong.Ambiguous => {
            let traits = similar.traits_with(h, s, module, e.ty, e.name, all)
            text.write_format(f"ambiguous trait method `{name}` on `{ty}`: implemented by multiple traits (")
            for (i, of) in traits.iter().enumerate() {
                if i > 0 { text.push_str(", ") }
                text.push_str(of.as_str())
            }
            text.push(')')
            hint.write_format(f"rename one of the methods, or call it in a function with only one of the bounds: `fn f[T: {traits[checked 0]}](x: T) {{ x.{name}(..) }}`")
        }
        Wrong.NoLenOfText => {
            text.push_str("unknown method `.len()`")
            let made = Report.hinted(Code.E0004, text.as_str(), "KS strings have no len(); byte_len() is the byte count (same as Rust's String::len), count_chars() counts characters", span)
            let node = s.file(at.which).tree.node(at.part, e.node)
            if s.file(at.which).tree.number(at.part, node.b + 1) + s.file(at.which).tree.number(at.part, node.b + 2) > 0 { return Some(made) }
            let base = s.file(at.which).tree.node(at.part, node.a)
            let end = s.file(at.which).span(at.part, base.first, base.last, all).end
            return Some(made.replacing_at(Span(start: end, end: span.end), "rename `.len()` to `.byte_len()`", ".byte_len()"))
        }
        Wrong.NotIterator => {
            code = Code.E0015
            text.write_format(f"type `{ty}` does not implement trait `Iter` (required by `.{name}()`)")
            hint.write_format(f"call `.iter()` first: `.iter().{name}(...)`")
        }
        Wrong.InsideCount => {
            code = Code.E0026
            let takes = if e.other == names.POOL { "a handle and a closure" } else { "a closure" }
            text.write_format(f"`{other}.{name}` takes {takes}, got {e.number} argument(s)")
            hint.push_str(OF_CLOSURES)
        }
        Wrong.WholeReceiver => {
            code = Code.E0037
            text.write_format(f"cannot call `inout` method `{name}` on whole element of `@soa` `List[T]` (fields are stored in separate arrays; mutate fields directly or copy out and assign back)")
            hint.push_str(ON_COLUMNS)
        }
        Wrong.NoOperator => {
            code = Code.E0022
            text.write_format(f"binary operator `{OPERATORS[checked e.number.to_usize()]}` is not implemented for `{ty}` (implement trait `{name}`)")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.NoUnary => {
            code = Code.E0022
            let sign = if e.name == names.NEG { "-" } else { "!" }
            text.write_format(f"cannot apply unary `{sign}` to `{ty}` (implement trait `{name}`)")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.NewValueReturned => {
            code = Code.E0024
            text.write_format(f"this function returns a second-class place (`{ty}`), but this is a new value")
            hint.push_str("end the body in a variable, field, element or place result that belongs to a parameter, or return the type without `let` or `inout`")
        }
        Wrong.PassedOn => {
            code = Code.E0008
            text.write_format(f"cannot pass immutable `{name}` on as an `inout` place")
            hint.push_str("take the parameter as `inout`, or return `let T`")
        }
        Wrong.AtComptime => {
            code = if e.number <= mistakes.CALLS { Code.E0030 } else { Code.E0029 }
            text.push_str(AT_COMPTIME[checked e.number.to_usize()])
            hint.push_str(if e.number <= mistakes.CALLS { "check for infinite loops or unbounded recursion inside `comptime` code" } else { KNOWN_VALUES })
        }
        Wrong.OutOfTable => {
            code = Code.E0029
            text.write_format(f"comptime error: array index {h.pool.int_bits(h.pool.item(e.ty2))} out of bounds")
            if e.name != names.NO_NAME { text.write_format(f" for `{name}`") }
            text.write_format(f" (len {e.number})")
            hint.push_str(KNOWN_VALUES)
        }
        Wrong.RuntimeOnly => {
            code = Code.E0029
            text.push_str("comptime error: `")
            push_builtin(name, &text)
            text.push_str("` is not allowed at comptime (I/O and raw heap memory are runtime-only)")
            hint.push_str(KNOWN_VALUES)
        }
        Wrong.RuntimeVar => {
            code = Code.E0029
            text.write_format(f"comptime error: runtime variable `{name}` cannot be used at comptime")
            hint.push_str(KNOWN_VALUES)
        }
        Wrong.ParamValue => {
            code = Code.E0029
            text.write_format(f"comptime parameter `{name}` expects `{ty}`, found `{ty2}`")
            hint.push_str(KNOWN_VALUES)
        }
        Wrong.LengthValue => {
            code = Code.E0029
            if e.name == names.NO_NAME {
                text.push_str("comptime error: `Array` length must evaluate to a non-negative integer")
            } else {
                text.write_format(f"comptime error: `Array` length `{name}` must be a non-negative integer")
            }
            hint.push_str(KNOWN_VALUES)
        }
        _ => assert(false),
    }
    None
}

fn report_values(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.StdVariant => {
            code = Code.E0007
            let owner = if e.name <= names.NONE_VARIANT { "Option" } else { "Result" }
            text.write_format(f"duplicate definition of `{name}`: it is a variant of `{owner}` everywhere")
            hint.push_str("choose another name; only a variant of an `enum` can have this one")
        }
        Wrong.OpTypes => {
            text.write_format(f"binary operator `{OPERATORS[checked e.number.to_usize()]}` type mismatch: `{ty}` vs `{ty2}`")
            let other = if e.ty == check_types.STR { e.ty2 } else if e.ty2 == check_types.STR { e.ty } else { NONE }
            if other != NONE && is_string(h, s, other) {
                // The `String` becomes a `Str`, which copies nothing.
                return Some(with_text_hint(Report.new(code, text.as_str(), None, span), e, check_types.STR, other, h, s, all))
            }
            match int_for_float(s.file(at.which), at.part, e.node, e.ty2) {
                Some(number) => {
                    let suffix = if e.ty2 == check_types.F64 { ".0" } else { ".0f32" }
                    text.push_str(": a number without a point is an integer")
                    let end = s.file(at.which).span(at.part, number.first, number.last, all).end
                    let made = Report.hinted(code, text.as_str(), f"write `{literal(s.file(at.which), at.part, number.last)}{suffix}`".to_string().as_str(), span)
                    return Some(made.replacing_at(Span(start: end, end: end), f"add `{suffix}`".to_string().as_str(), suffix))
                }
                None => {}
            }
        }
        Wrong.NoTuple => text.write_format(f"cannot destructure non-tuple type `{ty}`"),
        Wrong.TupleCount => text.write_format(f"tuple destructuring has {e.number} bindings, expected {e.other}"),
        Wrong.UnusedResult => {
            code = Code.E0049
            text.write_format(f"this `{ty}` is not used: a failure would be lost")
            hint.push_str("pass a failure on with `?`, handle both cases with `match`, or ignore it on purpose with `let _ = ...`")
        }
        Wrong.NoStruct => text.write_format(f"field access `.{name}` on non-struct type `{ty}`"),
        Wrong.NoField => text.write_format(f"no field `{name}` on type `{ty}`"),
        Wrong.PrivateField => {
            code = Code.E0021
            let row = h.decls.rows[checked RowId(n: e.number)]
            let (of, module) = (all.name(row.name), h.decls.module(row))
            if module == STD {
                text.write_format(f"field `{name}` of the std type `{of}` is private")
                hint.write_format(f"create and use `{of}` only through its functions and methods")
            } else {
                text.write_format(f"field `{name}` of `{of}` in module `{s.module(module).name}` is private")
                hint.write_format(f"write `pub {name}: ...` in the declaration of `{of}`, or use a method of `{of}`")
            }
        }
        Wrong.CellField => {
            code = Code.E0031
            text.write_format(f"unsafe operation: field `{name}` of `UnsafeCell` is not checked for races")
            hint.push_str("use the pointer that `.get()` returns, inside an `unsafe` block")
        }
        Wrong.NoTupleIndex => text.write_format(f"tuple index `.{e.number}` on non-tuple type `{ty}`"),
        Wrong.TupleEnds => text.write_format(f"tuple index `.{e.number}` out of bounds for tuple of length {e.other}"),
        Wrong.NoIndex => {
            code = Code.E0022
            text.write_format(f"cannot index type `{ty}`")
            if e.number != 0 { text.push_str(" (implement trait `Index`)") }
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.IndexType => text.write_format(f"array index must be `usize`, found `{ty}`"),
        Wrong.NoSlice => {
            code = Code.E0022
            text.write_format(f"cannot slice type `{ty}`")
            hint.push_str(NEEDS_NUMBER)
        }
        Wrong.IdType => {
            text.push_str(["index", "slice start", "slice end"][checked e.number.to_usize()])
            text.write_format(f" type mismatch: expected `{ty}`, found `{ty2}`")
            hint.write_format(f"the index of a `Table[{ty}, ..]` is a `{ty}`, which `push` and `ids` give")
        }
        Wrong.IdField => {
            code = Code.E0028
            text.write_format(f"`{ty}` cannot be an `Id`: it needs to be a `type` with one field, a `u8`, `u16`, `u32`, `u64` or `usize`")
        }
        Wrong.RangeType => text.write_format(f"`for` range bounds must both have type `{ty}`"),
        Wrong.EmptyRange => {
            code = Code.E0051
            let (a, b) = (h.pool.int_bits(h.pool.item(e.ty)).wrapping_to_i128(), h.pool.int_bits(h.pool.item(e.ty2)).wrapping_to_i128())
            text.write_format(f"this loop never runs: `{a}..{b}` is empty")
            hint.write_format(f"a range goes up, from the smaller number; to count down, use `for i in {b}..{a}` and `{a + b - 1} - i`")
        }
        Wrong.NoTupleItem => text.write_format(f"cannot destructure non-tuple `for` item type `{ty}`"),
        Wrong.ErrDeferResult => {
            code = Code.E0023
            text.push_str("`errdefer` may only be used in a function returning `Result[T, E]`")
            hint.push_str(IN_DEFER)
        }
        Wrong.NoColumnView => {
            code = Code.E0037
            text.write_format(f"`@soa` `{ty}` stores each field in a separate array and cannot produce a contiguous view via `.{name}()`")
            hint.push_str(ON_COLUMNS)
        }
        Wrong.TryOption => {
            code = Code.E0019
            text.push_str("`?` on `Option` requires enclosing function to return `Option`")
            hint.push_str(ONLY_OPTIONS)
        }
        Wrong.TryResult => {
            code = Code.E0019
            text.push_str("`?` on `Result` requires enclosing function to return `Result`")
            hint.push_str(ONLY_OPTIONS)
        }
        Wrong.NoArms => text.push_str("`match` must have at least one arm"),
        Wrong.Arms => text.write_format(f"`match` arm type mismatch: expected `{ty}`, found `{ty2}`"),
        Wrong.TwiceInPattern => {
            code = Code.E0007
            text.write_format(f"duplicate name `{name}` in pattern")
            hint.push_str("rename one of the duplicate definitions")
        }
        Wrong.PatternSuffix => text.write_format(f"integer pattern `{tree.join_u64(e.number, e.node).wrapping_to_i64()}{name}` on a value of type `{ty}`"),
        Wrong.PatternRange => text.write_format(f"integer pattern `{tree.join_u64(e.number, e.node).wrapping_to_i64()}` is out of range for type `{ty}`"),
        Wrong.NoTupleValue => text.write_format(f"tuple pattern on non-tuple type `{ty}`"),
        Wrong.PatternParts => text.write_format(f"tuple pattern has {e.number} elements, expected {e.other}"),
        Wrong.NoEnumValue => text.write_format(f"variant pattern `{name}` on non-enum type `{ty}`"),
        Wrong.OtherEnum => text.write_format(f"pattern enum `{name}` does not match scrutinee `{other}`"),
        Wrong.OtherType => text.write_format(f"pattern `{name}` does not match scrutinee `{other}`"),
        Wrong.RestOfVariant => {
            text.write_format(f"`..` in a pattern for variant `{name}`")
            hint.push_str("give every field of the variant a pattern; `_` ignores one")
        }
        Wrong.NamedInVariant => {
            text.write_format(f"field name in a pattern for variant `{name}`")
            hint.push_str("the fields of a variant are matched by position: write only the pattern")
        }
        Wrong.VariantParts => text.write_format(f"variant `{name}` has {e.number} fields, pattern has {e.other}"),
        Wrong.NoPatternName => {
            text.write_format(f"pattern for `{name}` without a field name")
            hint.push_str("write `field: pattern`, or just `field` to bind the field to its own name")
        }
        Wrong.FieldTwice => {
            code = Code.E0007
            text.write_format(f"duplicate field `{name}` in pattern")
            hint.push_str("rename one of the duplicate definitions")
        }
        Wrong.ArmNotReached => {
            code = Code.E0051
            text.push_str("this arm is never reached: ")
            text.push_str(if e.number == 1 { "an arm before it matches everything" } else { "the arms before it match all of its values" })
            hint.push_str(if e.number == 1 { "put the arm that matches everything last" } else { "remove it, or correct its pattern" })
        }
        Wrong.NoVariant => text.write_format(f"no variant `{name}` on enum `{other}`"),
        Wrong.UnknownStruct => {
            code = Code.E0005
            text.write_format(f"unknown struct `{name}`")
            hint.push_str("import the type/trait with `use` or check its spelling")
        }
        Wrong.HidesType => {
            code = Code.E0005
            text.write_format(f"`{name}` is a type parameter here, not the type `{name}`")
            hint.push_str("rename the type parameter")
        }
        Wrong.FieldCount => text.write_format(f"`{name}` expects {e.number} fields, got {e.other}"),
        Wrong.SomeNamed => {
            code = Code.E0009
            text.write_format(f"some values of variant `{name}` have a name and some have none")
            hint.write_format(f"name all of them, `{name}(")
            push_value_names(h, s, e, all, &hint)
            hint.push_str(")`, or none")
        }
        Wrong.NoFieldOn => text.write_format(f"no field `{name}` on `{other}`"),
        Wrong.NoFieldOnVariant => text.write_format(f"no field `{name}` on variant `{other}`"),
        Wrong.DuplicateField => {
            code = Code.E0007
            text.write_format(f"duplicate field `{name}`")
            hint.push_str("rename one of the duplicate definitions")
        }
        Wrong.FieldType => text.write_format(f"field `{name}` expects `{ty}`, found `{ty2}`"),
        Wrong.EmptyArray => text.push_str("empty array literals are not supported"),
        Wrong.NeedsParamType => {
            code = Code.E0039
            text.write_format(f"closure parameter `{name}` requires a type annotation in KS-Lang")
            hint.push_str("KS-Lang does not infer closure parameter types without an expected function type; write `fn(x: T) -> R => ...`")
        }
        Wrong.RegionTypes => text.write_format(f"`Region.{name}` expects 1 type argument, got {e.other}"),
        Wrong.IterParamType => {
            text.write_format(f"type mismatch: closure parameter `{name}` gets a `{ty}`, not a `{ty2}`")
            hint.write_format(f"write `{name}: {ty}`, or leave the type out")
        }
        Wrong.NoOption => text.write_format(f"the function that `filter_map` gets has to return an `Option`, not `{ty}`"),
        Wrong.FilledType => text.push_str("`Array.filled` requires a known `Array[T, N]` type from context"),
        Wrong.TakesColumn => {
            code = Code.E0011
            text.push_str("cannot move an element out of a temporary `List` by index")
            hint.push_str("put it in a variable first, then take the element out with a method or copy it with `.clone()`")
        }
        Wrong.PlaceType => text.write_format(f"return type mismatch: expected `{ty}`, found `{ty2}`"),
        Wrong.OutOfArray => {
            code = Code.E0029
            text.write_format(f"comptime error: array index {h.pool.int_bits(h.pool.item(e.ty2))} out of bounds (len {e.number})")
            hint.push_str(KNOWN_VALUES)
        }
        Wrong.SaysError => {
            code = Code.E0029
            text.write_format(f"comptime error: {h.pool.str_text(h.pool.item(e.ty2))}")
            hint.push_str(KNOWN_VALUES)
        }
        Wrong.Pointer => {
            let row = raw.TEXTS[checked e.number.to_usize()]
            code = row.0
            push_filled(row.1, name, ty.as_str(), "", 0, &text)
            hint.push_str(row.2)
        }
        Wrong.Columns => {
            let row = check_columns.TEXTS[checked e.number.to_usize()]
            code = row.0
            push_filled(row.1, name, ty.as_str(), ty2.as_str(), e.other, &text)
            if row.2.is_empty() {
                hint.push_str(if row.0 == Code.E0026 { OF_CLOSURES } else if row.0 == Code.E0037 { ON_COLUMNS } else if row.0 == Code.E0040 { SHARES } else { "" })
            } else {
                push_filled(row.2, name, "", "", 0, &hint)
            }
            if e.node != NONE {
                let whole = f"{h.derive_label(e.node, all)}; or: {hint}".to_string()
                return Some(h.with_copy_fix(Report.hinted(code, text.as_str(), whole.as_str(), span), e.node, s, all))
            }
        }
        Wrong.VectorLoop => {
            code = Code.E0036
            text.push_str("`vector for` ")
            hint.push_str("`vector for` requires primitive lanes, unit-stride memory accesses, and no loop-carried dependencies or calls")
            var is_first = true
            for part in vector_loops.TEXTS[checked e.number.to_usize()].split("%") {
                if is_first { text.push_str(part) } else {
                    text.push_str(if part.starts_with("n") { name } else if part.starts_with("t") { ty.as_str() } else { all.name(e.other) })
                    text.push_str(part[checked 1..])
                }
                is_first = false
            }
        }
        Wrong.Lanes => {
            let of = if e.number == lane_reports.OPERANDS || e.number == lane_reports.NO_OPERATOR { OPERATORS[checked e.other.to_usize()] } else { name }
            if e.number == lane_reports.DERIVED { code = Code.E0028 }
            lane_reports.push(e, of, ty.as_str(), ty2.as_str(), h, &text, &hint)
        }
        _ => assert(false),
    }
    None
}

fn report_calls(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.FnReturns => {
            text.write_format(f"function `{name}` returns `{ty2}`, expected `{ty}`")
            if e.number == 1 { return Some(Report.hinted(code, text.as_str(), "write `loop` instead of `while true`: a `while` can end, whatever its condition is, and then there is no value here", span)) }
            if place_hint(text.as_str()).is_some() || !names_closure(text.as_str()) {
                let made = Report.new(code, text.as_str(), place_hint(text.as_str()), span)
                return Some(if e.node == NONE { made } else { with_text_hint(move made, e, e.ty, e.ty2, h, s, all) })
            }
        }
        Wrong.FnEnds => {
            text.write_format(f"function `{name}` returns `Never`, but its end can be reached")
            hint.push_str("end it with a call that never returns, `assert(false)` or a `loop` without `break`")
        }
        Wrong.UnusedFn => {
            code = Code.E0049
            text.push_str("this function is not used, and not called")
            hint.push_str("`f` only names a function; `f()` calls it")
        }
        Wrong.BuiltInArgs => text.write_format(f"built-in type `{name}` does not take type arguments"),
        Wrong.BoundType => {
            text.push_str(if e.number == 0 { "slice start" } else { "slice end" })
            text.write_format(f" index must be `usize`, found `{ty}`")
        },
        Wrong.CastArgs => text.write_format(f"`.{name}()` takes no arguments"),
        Wrong.UnknownArgs => {
            code = Code.E0014
            text.write_format(f"cannot infer type arguments for `{other}.{name}`; specify them explicitly (e.g. `{other}[T].{name}`)")
            hint.push_str(TYPE_ARGS)
        }
        Wrong.UnknownArg => {
            code = Code.E0014
            let of = h.spot(s, RowId(n: e.other))
            let param = s.file(of.which).tree.node(of.part, h.generic(s.file(of.which), of, e.number)).a
            text.write_format(f"cannot infer type parameter `{all.name(param)}` for `{all.name(h.decls.rows[checked RowId(n: e.other)].name)}")
            if e.name != names.NO_NAME { text.write_format(f".{name}") }
            text.push_str("`; specify it explicitly")
            hint.push_str(TYPE_ARGS)
        }
        Wrong.UndefinedFn => {
            code = Code.E0004
            text.write_format(f"undefined function `{name}`")
            push_close_functions(h, h.decls.module(h.decls.rows[checked e.row]), name, all, &hint)
            if hint.is_empty() { hint.push_str("check the name, receiver type, or `use` imports") }
        }
        Wrong.NamedArgs => return Some(named_args(e, span, h, s, all)),
        Wrong.ArgCount => text.write_format(f"`{called}` expects {e.number} arguments, got {e.other}"),
        Wrong.UnsafeCall => {
            code = Code.E0031
            text.write_format(f"unsafe operation: calling `unsafe fn {name}` requires an `unsafe` block or `unsafe fn`")
            hint.push_str(IN_UNSAFE)
        }
        Wrong.CTypeArgs => {
            code = Code.E0032
            text.push_str("FFI error: `extern \"C\" fn ")
            text.write_format(f"{name}` does not take generic type arguments")
            hint.push_str(FOR_C)
        }
        Wrong.NoTypeArgs => text.write_format(f"`{name}` does not take type arguments"),
        Wrong.FnTypeArgs => {
            code = Code.E0014
            text.write_format(f"function `{name}` expects {e.number} type argument(s), got {e.other}")
            hint.push_str(TYPE_ARGS)
        }
        Wrong.UnknownFnArg => {
            code = Code.E0014
            push_unknown(h, s, e, all, "", &text)
            hint.push_str(TYPE_ARGS)
        }
        Wrong.UnknownMethodArg => {
            code = Code.E0014
            push_unknown(h, s, e, all, if e.node == NONE { "x" } else { all.name(h.decls.rows[checked RowId(n: e.node)].name) }, &text)
            hint.push_str(TYPE_ARGS)
        }
        Wrong.UselessForCall => {
            code = Code.E0047
            text.push_str("`checked` means nothing here: the function requires nothing of this argument")
            hint.push_str("remove `checked`")
        }
        Wrong.ClosureForC => {
            code = Code.E0032
            text.push_str("FFI error: closures cannot be passed as `extern \"C\" fn` callbacks; use a top-level `fn`")
            hint.push_str(FOR_C)
        }
        Wrong.TwiceCaptured => {
            code = Code.E0007
            text.write_format(f"duplicate capture `{name}` in closure")
            hint.push_str("rename one of the duplicate definitions")
        }
        Wrong.CapturesUndefined => {
            code = Code.E0003
            text.write_format(f"undefined variable `{name}` in closure capture list")
            hint.push_str("check the spelling or declare the binding with `let` / `var`")
        }
        Wrong.CapturesElement => {
            code = Code.E0026
            text.write_format(f"cannot capture `{name}`: it is an element of an `@soa` list, whose fields are in arrays of their own")
            hint.write_format(f"read the fields that are needed into variables first, as in `let x = {name}.x`, and capture those")
        }
        Wrong.CapturesFrozen => {
            code = Code.E0033
            text.write_format(f"data-race error: a closure in a `Box[fn(..) + Sync]` cannot change its captured `{name}`: several threads may call it at once")
            hint.push_str("use an `Atomic*` or a `Mutex[T]` for it, or leave out `+ Sync`")
        }
        Wrong.CapturesCaptured => {
            text.write_format(f"cannot capture non-Copy value `{name}` from enclosing closure; call `.clone()` or pass it as a parameter")
            if e.number != NONE { hint.write_format(f"{h.derive_label(e.number, all)}; or: ") }
            hint.push_str(OF_CLOSURES)
            return Some(h.with_copy_fix(Report.hinted(Code.E0026, text.as_str(), hint.as_str(), span), e.number, s, all))
        }
        Wrong.ClosureReturns => {
            code = Code.E0026
            text.write_format(f"closure returns `{ty2}`, expected `{ty}`")
            hint.push_str(OF_CLOSURES)
        }
        Wrong.NoCallable => {
            text.write_format(f"expected callable `{ty}`, found `{ty2}`")
            if e.other == 1 {
                hint.push_str("a part of this tuple stays in its container; pass a closure that hands over the parts, as in `fn(p) => f(p.0, p.1)`")
            }
        }
        Wrong.OtherCallable => {
            text.write_format(f"callable signature mismatch: expected `{ty}`, found `{ty2}`")
            if e.other == 1 {
                hint.push_str("a part of this tuple stays in its container; pass a closure that hands over the parts, as in `fn(p) => f(p.0, p.1)`")
            }
        }
        Wrong.BoxedArgCount => text.write_format(f"`{called}` expects {e.number} argument(s), got {e.other}"),
        Wrong.CallbackType => {
            code = Code.E0032
            text.write_format(f"FFI error: function `{name}` signature does not match callback type `{ty}`")
            hint.push_str(FOR_C)
        }
        Wrong.BoxesOther => text.write_format(f"`Box[fn(..)]` expects a closure, found `{ty}`"),
        Wrong.BoxKeepsIo => {
            code = Code.E0045
            text.push_str("a closure in a `Box[fn(..)]` keeps an `Io`: a call of the box may wait, and its type does not say so")
            hint.push_str("give the closure an `Io` parameter, as in `Box[fn(BlockingIo) -> ()]`, and pass it in each call")
        }
        Wrong.CapturedNoMarker => {
            code = Code.E0033
            text.write_format(f"data-race error: captured variable `{name}` of type `{ty}` is not `{MARKERS[checked e.number.to_usize()]}`, so the boxed closure is not either")
            hint.push_str(FOR_THREADS)
        }
        Wrong.RegionTypeArg => text.write_format(f"`Region.{name}` expects a type argument, not a comptime expression"),
        Wrong.CollectArgs => text.push_str("`collect` expects 1 target collection type argument"),
        Wrong.UnknownTypeArg => {
            code = Code.E0014
            let of = h.spot(s, RowId(n: e.other))
            let param = s.file(of.which).tree.node(of.part, h.generic(s.file(of.which), of, e.number)).a
            let owner = all.name(h.decls.rows[checked RowId(n: e.node)].name)
            text.write_format(f"cannot infer type parameter `{all.name(param)}` for `{owner}.{name}`; specify `{owner}[T].{name}(...)`")
            hint.push_str(TYPE_ARGS)
        }
        Wrong.PrivateMethod => {
            code = Code.E0021
            let owner = h.decls.module(h.decls.rows[checked RowId(n: e.number)])
            text.write_format(f"method `{name}` on `")
            similar.push_head(h, similar.head_of(h, e.ty), all, &text)
            let of = if owner == decls.STD { "prelude" } else { s.module(owner).name.as_str() }
            text.write_format(f"` in module `{of}` is private")
            hint.push_str("mark the item or method with `pub` in its defining module")
        }
        Wrong.UnknownMethod => {
            code = Code.E0004
            if h.pool.item(e.ty).kind == Kind.Ptr { text.write_format(f"unknown method `{name}` on `{ty}`") } else { text.write_format(f"unknown method `.{name}()`") }
            similar.push_method_hint(h, s, module, e.ty, ty.as_str(), name, e.number != 0, all, &hint)
        }
        Wrong.UnsafeMethod => {
            code = Code.E0031
            text.write_format(f"unsafe operation: calling the `unsafe fn` method `{name}` requires an `unsafe` block or `unsafe fn`")
            hint.push_str(IN_UNSAFE)
        }
        Wrong.NoClosureInside => {
            code = Code.E0026
            let form = if e.name == names.WITH_REF { "fn(x) { ... }" } else { "fn(inout x) { ... }" }
            text.write_format(f"`{other}.{name}` expects a closure with one parameter, as in `{form}`")
            if e.name != names.WITH_REF {
                hint.write_format(f"write the closure in the call; `{name}` changes the value through its `inout` parameter")
            } else {
                let changing = if e.other == names.RC || e.other == names.ARC { "`get_mut` or `make_mut`" } else { "`with_mut`" }
                hint.write_format(f"`with_ref` only reads: to change the value, use {changing}")
            }
        }
        Wrong.MethodCount => text.write_format(f"method `{name}` expects {e.number} arguments, got {e.other}"),
        Wrong.MethodTypeArgs => {
            code = Code.E0014
            text.write_format(f"method `{name}` expects {e.number} type argument(s), got {e.other}")
            hint.push_str(TYPE_ARGS)
        }
        Wrong.IndexTraitType => text.write_format(f"index type mismatch: expected `{ty}`, found `{ty2}`"),
        Wrong.AppliedName => text.write_format(f"unexpected type application `{name}[...]` as value"),
        _ => assert(false),
    }
    None
}

fn report_moves(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.GuardDropped => {
            code = Code.E0056
            text.write_format(f"this `{ty}` is dropped at once, which ends the lock")
            hint.push_str("give the guard a name, and it holds the lock until the end of the block: `let guard = m.lock()`")
        }
        Wrong.NeverRead => {
            code = Code.E0052
            text.write_format(f"`{name}` is assigned, but never read")
            if e.number != 0 { hint.write_format(f"`{name}` is a copy; to change the original, assign to it directly") } else { hint.write_format(f"use `{name}`, or remove it") }
        }
        Wrong.Immutable => {
            code = Code.E0008
            text.write_format(f"cannot pass immutable `{name}` as `inout` (`&`)")
            hint.push_str(if e.number != 0 { "this needs a `SliceMut` that is a `var`: after `var w = v`, `w` writes to the same elements" } else { DECLARE_VAR })
        }
        Wrong.ReadOnlyPlace => {
            code = Code.E0008
            text.write_format(f"cannot mutate immutable place: `{name}` returns `{ty}`")
            hint.push_str("call a function that returns `inout T`, or copy the value into a `var`")
        }
        Wrong.ReadOnlySlice => text.push_str("cannot mutate through read-only `Slice[T]`; use `SliceMut[T]`"),
        Wrong.ImmutableTarget => {
            code = Code.E0008
            text.write_format(f"cannot mutate immutable binding `{name}` (declare it with `var`)")
            hint.push_str(DECLARE_VAR)
        }
        Wrong.AssignsItself => {
            code = Code.E0054
            text.push_str("this assigns a value to itself")
            hint.push_str("one side should be something else, as in `self.x = x`")
        }
        Wrong.AssignType => text.write_format(f"assignment type mismatch: expected `{ty}`, found `{ty2}`"),
        Wrong.ReadOnlyBinding => text.write_format(f"cannot mutate through read-only iterator binding `{name}`"),
        Wrong.NeedsInout => {
            let value = value_start(e, h, s, all)
            return Some(Report.hinted(Code.E0009, "parameter is `inout`; call site must mark the argument with `&`", "prefix the argument with `&` at the call site", span) .replacing_at(value, "prefix argument with `&`", "&"))
        }
        Wrong.NeedsMove => {
            let value = value_start(e, h, s, all)
            return Some(Report.hinted(Code.E0009, "parameter is `move`; call site must mark moved variable with `move`", "prefix the argument with `move` (or pass `x.clone()`)", span) .replacing_at(value, "insert `move ` before argument", "move "))
        }
        Wrong.UnexpectedInout => {
            let made = Report.hinted(Code.E0009, "unexpected `&` on argument for non-`inout` parameter", "remove `&` from this argument", span)
            if e.name != names.NO_NAME { return Some(made) }
            return Some(made.replacing_at(Span(start: span.start, end: value_start(e, h, s, all).start), "remove `&` from argument", ""))
        }
        Wrong.CallsDrop => {
            code = Code.E0025
            text.push_str("`Drop.drop` is called automatically at scope exit and cannot be called directly")
            hint.push_str("let scope exit call `Drop.drop` automatically; do not call internal intrinsics from user code")
        }
        Wrong.CapturesImmutable => {
            code = Code.E0008
            text.write_format(f"cannot capture immutable `{name}` by `&` (declare it with `var`)")
            hint.push_str(DECLARE_VAR)
        }
        Wrong.ReadOnlyCapture => {
            code = Code.E0026
            text.write_format(f"cannot mutate `{name}` in a closure that captured it read-only")
            hint.write_format(f"capture it by `&`: `fn[&{name}](...)`")
        }
        Wrong.UsesMoved => {
            code = Code.E0011
            text.write_format(f"use of moved value `{name}`")
            if e.other != 0 {
                text.push_str(": an earlier iteration of the loop moved it")
                hint.write_format(f"move `{name}.clone()`, or give `{name}` a new value before the next iteration")
            }
            return Some(moved_report(e, text.as_str(), hint.as_str(), h, s, all, span))
        }
        Wrong.UsesMovedPart => {
            let (whole, part) = paths_of(e, name, missing, all)
            text.write_format(f"use of partially moved value `{whole}` (field `{part}` was moved)")
            return Some(moved_report(e, text.as_str(), WHOLE_FIRST, h, s, all, span))
        }
        Wrong.UsesMovedField => {
            text.write_format(f"use of moved field `{paths_of(e, name, missing, all).1}`")
            return Some(moved_report(e, text.as_str(), "", h, s, all, span))
        }
        Wrong.AssignsMoved => {
            code = Code.E0011
            text.write_format(f"cannot assign to field of moved value `{paths_of(e, name, missing, all).1}`")
            hint.push_str(COPY_FIRST)
        }
        Wrong.MovesPart => {
            code = Code.E0011
            text.write_format(f"cannot partially move field of `{name}` {PARTS_ON[checked e.other.to_usize()]}")
            hint.push_str(WHOLE_FIRST)
        }
        Wrong.MovedBeforeDefer => {
            code = Code.E0011
            let what = if e.other == 1 { "an `errdefer`" } else { "a `defer`" }
            text.write_format(f"`{name}` is moved here, but {what} above uses it when its block ends")
            hint.push_str("move a `.clone()` of it, or do what the `defer` does where it is needed")
        }
        Wrong.MovesLent => {
            text.write_format(f"cannot move out of borrowed value `{name}`; call `.clone()` or declare parameter as `move`")
            return Some(moved_report(e, text.as_str(), "", h, s, all, span))
        }
        Wrong.MovesFromDrop => {
            code = Code.E0011
            text.write_format(f"cannot move out of field of type `{ty}` because it implements `Drop`")
            hint.push_str(if e.other == 1 { "put the matched value in a local and only read the parts in the arms" } else { "types implementing `Drop` cannot be partially moved; move the whole struct or call `.clone()` on the field" })
        }
        Wrong.MovesCapture => {
            code = Code.E0011
            text.write_format(f"cannot move out of borrowed value `{name}`: the closure captured it and may run more than once")
            hint.push_str("call `.clone()`, or move it inside a closure given directly to `thread_spawn`, `s.spawn` or `g.start`")
        }
        Wrong.MovesPartOfLent => {
            if e.other <= mistakes.OF_INDEX { text.push_str("cannot move an element out by index") }
            if e.other == mistakes.OF_PATH { text.write_format(f"cannot move out of borrowed value `{path_at(e.number, name, missing, all).0}`") }
            if e.other == mistakes.OF_PLACE { text.push_str("cannot move out of borrowed place") }
            text.write_format(f": `{ty}` is not `Copy`")
            hint.push_str("use it in place, ")
            if e.ty2 == check_types.ERROR { hint.write_format(f"implement `Clone` for `{ty}` and ") }
            hint.push_str("copy it with `.clone()`")
            if e.other == mistakes.OF_LIST { hint.push_str(", or take it out of the list with `.swap_remove(i)`, `.remove(i)` or `.pop()`") }
            return Some(moved_report(e, text.as_str(), hint.as_str(), h, s, all, span))
        }
        Wrong.MovesPlace => {
            if e.other == 1 {
                text.write_format(f"cannot move an element out by index: `{ty}` is not `Copy`")
                return Some(moved_report(e, text.as_str(), "use it in place, copy it with `.clone()`, or take it out with `.pop_front()` or `.pop_back()`", h, s, all, span))
            }
            text.push_str("cannot move out of borrowed place: ")
            let of = if e.name == names.NO_NAME { "?" } else { name }
            if e.other == 0 { text.write_format(f"`{ty}` is not `Copy`, and this view only borrows it") } else { text.write_format(f"`{of}` returns `{ty2}`, and `{ty}` is not `Copy`") }
            return Some(moved_report(e, text.as_str(), "use the place directly, or copy it with `.clone()`", h, s, all, span))
        }
        Wrong.MovesIndexed => text.push_str("cannot move out of indexed or captured place; call `.clone()`"),
        Wrong.MovesBorrowed => {
            code = Code.E0011
            text.write_format(f"cannot move out of borrowed capture `{name}`")
            hint.push_str(COPY_FIRST)
        }
        Wrong.MovesCaptured => {
            text.write_format(f"cannot move non-Copy captured value `{name}` out of enclosing closure; call `.clone()`")
            if e.number != NONE { hint.write_format(f"{h.derive_label(e.number, all)}; or: ") }
            hint.push_str(OF_CLOSURES)
            return Some(h.with_copy_fix(Report.hinted(Code.E0026, text.as_str(), hint.as_str(), span), e.number, s, all))
        }
        Wrong.InoutCallable => {
            text.push_str(if e.number == 1 { "function" } else { "callable" })
            text.push_str(" with `inout` parameter cannot be passed where `fn(...)` is expected")
            if e.other == 1 {
                hint.push_str("a part of this tuple stays in its container; pass a closure that hands over the parts, as in `fn(p) => f(p.0, p.1)`")
            }
        }
        Wrong.BoxBorrows => text.push_str("escaping `Box[fn(..)]` closure cannot borrow outer variables; capture owned values with `move`, not views"),
        Wrong.BoxInout => text.push_str("escaping `Box[fn(..)]` closure cannot have `inout` parameters"),
        Wrong.RegionDrops => {
            code = Code.E0035
            text.write_format(f"cannot allocate type with `Drop` in a region (`{ty}`); regions bulk-free memory without running per-object destructors (use `Pool[T]` for types with `Drop`)")
            hint.push_str(IN_REGION)
        }
        Wrong.RegionMoves => {
            code = Code.E0035
            text.write_format(f"region escape: region `{name}` cannot be moved: its memory is freed when its block ends")
            hint.push_str("lend it with `&`, to a parameter `inout r: Region`")
        }
        Wrong.IterInout => text.push_str("iterator adapter closure cannot have `inout` parameters"),
        Wrong.NoCopyInside => {
            code = Code.E0015
            text.write_format(f"type `{ty}` does not implement trait `Clone` (required by `{other}.make_mut`)")
            hint.push_str("add `impl Trait for Type { ... }` for this type")
        }
        Wrong.ImmutableReceiver => {
            code = Code.E0008
            text.write_format(f"cannot call mutating method `{other}` on immutable `{name}` (declare with `var`)")
            hint.push_str(if e.number != 0 { "this needs a `SliceMut` that is a `var`: after `var w = v`, `w` writes to the same elements" } else { DECLARE_VAR })
        }
        Wrong.CopyArgs => text.push_str("`.clone()` takes no arguments"),
        Wrong.NoCopyMethod => {
            text.write_format(f"type `{ty}` does not implement trait `Clone` (required by `.clone()`)")
            if e.number != NONE { hint.write_format(f"{h.derive_label(e.number, all)}; or: ") }
            let item = h.pool.item(e.ty)
            let of_program = item.kind == Kind.Declared && h.decls.module(h.decls.rows[checked item.row()]) != decls.STD
            hint.push_str(if of_program { "add `@derive(Clone)` to the type, or write an `impl Clone`" } else { "add `impl Trait for Type { ... }` for this type" })
            return Some(h.with_copy_fix(Report.hinted(Code.E0015, text.as_str(), hint.as_str(), span), e.number, s, all))
        }
        Wrong.ReadOnlyLent => {
            code = Code.E0008
            text.push_str("cannot mutate an element that an iterator lends: it only reads the element")
            hint.push_str("write to the container by its index or key, or change a `.clone()` in a `var`")
        }
        Wrong.ReadOnlyElement => {
            code = Code.E0008
            text.push_str("cannot mutate immutable place: `q[i]` only reads an element of a `Deque`")
            hint.push_str("use `q.value_mut(i)`")
        }
        Wrong.WholeReturned => {
            code = Code.E0037
            text.push_str("cannot return a whole element of `@soa` `List[T]` as a place (fields are stored in separate arrays; return a field such as `ps[i].field`)")
            hint.push_str(ON_COLUMNS)
        }
        Wrong.ByValue => {
            code = Code.E0024
            text.write_format(f"cannot return a second-class place inside `{name}`: a parameter of type `{ty}` is passed by value")
            hint.push_str("return the value itself, or take the parameter as `inout`")
        }
        Wrong.ConstantCircle => {
            code = Code.E0029
            text.write_format(f"comptime error: constant `{name}` needs its own value")
            let count = e.other.to_usize()
            if count > 1 {
                text.push_str(": ")
                for i in 0..count {
                    if i == 5 && count > 8 { text.write_format(f"{count - 6} more -> ") }
                    if i >= 5 && i + 1 < count && count > 8 { continue }
                    text.write_format(f"`{all.name(missing[checked e.number.to_usize() + i])}` -> ")
                }
                text.write_format(f"`{name}`")
            }
            hint.push_str(if count > 1 { "give one of them a value that needs none of the others" } else { "give it a value that does not need it, also not in a function that it calls" })
        }
        Wrong.ConstantType => {
            code = Code.E0029
            text.write_format(f"comptime error: constant `{name}` has type `{ty}`, expected `{ty2}`")
            hint.push_str(KNOWN_VALUES)
        }
        Wrong.Reference => {
            let row = references.TEXTS[checked e.number.to_usize()]
            code = row.0
            let other = if e.number == references.CASE_COUNT || e.ty2 != check_types.ERROR { ty2.as_str() } else { all.name(e.other) }
            push_filled(row.1, name, ty.as_str(), other, e.other, &text)
            if e.number == references.CASE_COUNT { text.write_format(f"{e.node}") }
            if e.number == references.HEADS {
                text.write_format(f"`{name}` has `")
                h.push_signature(e.row, s, all, &text)
                text.write_format(f"` but `{all.name(e.other)}` has `")
                h.push_signature(RowId(n: e.node), s, all, &text)
                text.push('`')
            }
        }
        _ => assert(false),
    }
    None
}

fn report_parallel(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.SpawnCount => {
            code = Code.E0026
            text.write_format(f"{starter(e.other)} expects 1 closure argument, got {e.number}")
            hint.push_str(OF_CLOSURES)
        }
        Wrong.TaskLends => text.write_format(f"the result of a task may not borrow, and `{ty}` does: return a value of its own, such as a `String` instead of a `Str`"),
        Wrong.SpawnNoClosure => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnInout => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnParams => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnReturns => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnBorrows => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnResult => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnAddress => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnInner => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        Wrong.SpawnCaptures => spawn_report(e, name, ty.as_str(), &code, &text, &hint),
        _ => assert(false),
    }
    None
}

fn report_formats(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.FStr => {
            code = Code.E0027
            text.push_str("format string cannot be used directly as a value; call `.to_string()`, print it with `io.println(f\"...\")`, or pass to `buf.write_format(f\"...\")`")
            hint.push_str(OF_FORMATS)
        }
        Wrong.FStrMethod => {
            code = Code.E0027
            text.write_format(f"format string only supports `.to_string()` (or pass directly to `buf.write_format(f\"...\")`), not `.{name}()`")
            hint.push_str(OF_FORMATS)
        }
        Wrong.FormatCount => {
            code = Code.E0027
            text.write_format(f"`write_format` expects 1 format string argument, got {e.other}")
            hint.push_str(OF_FORMATS)
        }
        Wrong.FormatArg => {
            code = Code.E0027
            text.push_str("format argument to `write_format` must be an f-string literal (`f\"...\"`)")
            hint.push_str(OF_FORMATS)
        }
        Wrong.NotInteger => {
            code = Code.E0027
            let letter = if e.number & tree.BINARY != 0 { "b" } else if e.number & tree.UPPER_HEX != 0 { "X" } else { "x" }
            text.write_format(f"format specifier `:{letter}` requires an integer type, found `{ty}`")
            hint.push_str(OF_FORMATS)
        }
        Wrong.NotFloat => {
            code = Code.E0027
            text.write_format(f"format precision `.{e.number}` requires a floating-point type (`f32` or `f64`), found `{ty}`")
            hint.push_str(OF_FORMATS)
        }
        Wrong.NoFormat => {
            code = Code.E0027
            text.write_format(f"format placeholder of type `{ty}` does not implement `{name}` (implement `{name}` or add `@derive({name})`)")
            hint.push_str(OF_FORMATS)
        }
        Wrong.NoFormatTrait => {
            code = Code.E0015
            text.write_format(f"format placeholder of type `{ty}` does not implement trait `{name}`")
            hint.push_str("add `impl Trait for Type { ... }` for this type")
        }
        Wrong.Allocates => {
            code = Code.E0027
            text.write_format(f"format placeholder of type `{ty}` cannot be printed without allocating its text")
            hint.push_str("make the allocation visible: `io.println(f\"...\".to_string().as_str())`, or print its fields")
        }
        Wrong.Placeholder => return Some(in_plain_string(e, s.file(at.which), at.part, span)),
        Wrong.FormatTuple => text.write_format(f"method `{name}` expects 1 argument, got {e.other}"),
        Wrong.FormatInout => {
            let value = value_start(e, h, s, all)
            text.write_format(f"argument 1 of `{name}`: parameter is `inout` (prefix with `&`)")
            return Some(Report.hinted(Code.E0009, text.as_str(), "prefix the argument with `&` at the call site", span).replacing_at(value, "prefix argument with `&`", "&"))
        }
        Wrong.FormatTarget => text.write_format(f"method `{name}` expects `inout String`, found `{ty}`"),
        _ => assert(false),
    }
    None
}

fn report_proofs(e: BodyError, ty: Str, inout code: Code, inout text: String, inout hint: String) {
    if e.kind == Wrong.RequiresBool {
        text.write_format(f"type mismatch: `requires` needs a `bool`, found `{ty}`")
        return
    }
    code = Code.E0047
    hint.push_str(REQUIRES)
    match e.kind {
        Wrong.RequiresUsize => text.write_format(f"`requires` compares `usize` values, found `{ty}`"),
        Wrong.NoProof => text.push_str("the compiler cannot prove this kind of condition"),
        Wrong.NoProofNotEqual => text.push_str("`!=` can only be proven for `0`"),
        Wrong.NoProofElement => text.push_str("the compiler cannot prove anything about an element"),
        Wrong.NoParam => text.push_str("`requires` can only be about parameters"),
        Wrong.NoNumber => text.push_str("one side of `*` in `requires` must be a number"),
        Wrong.NoLen => text.push_str("only `len()` of a list or slice, or `byte_len()` of a text, can be called in `requires`"),
        Wrong.TooLargeToProve => text.push_str("a number in this condition is too large"),
        Wrong.NoProofValue => text.push_str("the compiler cannot prove anything about this value"),
        _ => assert(false),
    }
}

