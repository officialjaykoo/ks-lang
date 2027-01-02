// Body error reports for calls, methods, arguments, and FFI.

use base.errors
use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.errors.TextEdit
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls.STD
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.diag.similar
use check.ty.check_types.Kind
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE
use check.diag.report_common

comptime let FOR_C: Str = "use C-ABI-compatible types (`*T`, primitives, `@c` structs by `*S`, `extern \"C\" fn(...)`), and pass `Str`/`Bytes`/`Slice` via `.as_ptr()` and `.len()`"

comptime let TYPE_ARGS: Str = "specify explicit type arguments in brackets, e.g. `f[i64](...)`"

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

pub fn report_calls(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.FnReturns => {
            text.write_format(f"function `{name}` returns `{ty2}`, expected `{ty}`")
            if e.number == 1 { return Some(Report.hinted(code, text.as_str(), "write `loop` instead of `while true`: a `while` can end, whatever its condition is, and then there is no value here", span)) }
            if report_common.place_hint(text.as_str()).is_some() || !report_common.names_closure(text.as_str()) {
                let made = Report.new(code, text.as_str(), report_common.place_hint(text.as_str()), span)
                return Some(if e.node == NONE { made } else { report_common.with_text_hint(move made, e, e.ty, e.ty2, h, s, all) })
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
            hint.push_str(report_common.IN_UNSAFE)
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
            hint.push_str(report_common.OF_CLOSURES)
            return Some(h.with_copy_fix(Report.hinted(Code.E0026, text.as_str(), hint.as_str(), span), e.number, s, all))
        }
        Wrong.ClosureReturns => {
            code = Code.E0026
            text.write_format(f"closure returns `{ty2}`, expected `{ty}`")
            hint.push_str(report_common.OF_CLOSURES)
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
            text.write_format(f"data-race error: captured variable `{name}` of type `{ty}` is not `{report_common.MARKERS[checked e.number.to_usize()]}`, so the boxed closure is not either")
            hint.push_str(report_common.FOR_THREADS)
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
            hint.push_str(report_common.IN_UNSAFE)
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
