// Body error reports for types, operators, control flow, and comptime.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.body.check_casts
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.body.check_matches
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.EQUAL
use check.diag.mistakes.IGNORED
use check.diag.mistakes.Wrong
use check.body.raw
use check.diag.similar
use check.ty.check_types
use parse.tree
use parse.tree.NodeKind
use check.diag.report_common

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

// Functions with other names in Rust than their own.
comptime let BUILTINS: Array[(Str, Str), 11] = [
    ("null", "PtrNull"), ("from_addr", "PtrFromAddr"), ("is_null", "PtrIsNull"), ("addr", "PtrAddr"), ("cast", "PtrCast"), ("read", "PtrRead"),
    ("write", "PtrWrite"), ("offset", "PtrOffset"), ("__ptr_write", "PtrWriteAt"),
    ("__atomic_cmpxchg", "AtomicCmpXchg"), ("__copies_bits", "TyIsCopy"),
]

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

// By the `number` of a `NoIter`.
comptime let ITERATORS: Array[Str, 5] = [
    "add `impl Trait for Type { ... }` for this type",
    "say what to go through: `.chars()`, `.bytes()`, `.lines()` or `.split(..)`",
    "go through a view of the array, `a[..]`, where `a` is a variable",
    "this value has no name, so the loop has to take its elements: add `.into_iter()`",
    "this value has no name, so the loop has to take its elements: add `.into_iter()`",
]

comptime let LEAVES_DEFER: Str = "the block has to run to its end: only a loop that is in it too can be left"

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

pub fn report_types(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.IntSuffix => text.write_format(f"unsupported integer suffix `{name}`"),
        Wrong.FloatSuffix => text.write_format(f"unknown float report_common.literal suffix `{name}` (expected `f32` or `f64`)"),
        Wrong.TooLarge => {
            code = Code.E0053
            text.push_str(if e.number != 0 { "`-" } else { "`" })
            text.write_format(f"{report_common.literal(s.file(at.which), at.part, e.last)}` does not fit in `{ty}`")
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
            hint.push_str(report_common.NEEDS_NUMBER)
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
            return Some(report_common.with_text_hint(Report.new(code, text.as_str(), report_common.place_hint(text.as_str()), span), e, e.ty, e.ty2, h, s, all))
        }
        Wrong.ReturnInDefer => {
            code = Code.E0023
            text.push_str("`return` is not allowed inside `defer` or `errdefer`")
            hint.push_str(report_common.IN_DEFER)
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
            hint.push_str(report_common.ON_COLUMNS)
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
            hint.push_str(report_common.NEEDS_NUMBER)
        }
        Wrong.CompoundBits => {
            code = Code.E0022
            text.push_str("bitwise compound assignment requires an integer or `bool` type")
            hint.push_str(report_common.NEEDS_NUMBER)
        }
        Wrong.CompoundShift => {
            code = Code.E0022
            text.push_str("shift compound assignment requires an integer target")
            hint.push_str(report_common.NEEDS_NUMBER)
        }
        Wrong.NoCompound => {
            code = Code.E0022
            text.write_format(f"compound assignment `{name}Assign` is not implemented for `{ty}` (implement trait `{name}`)")
            hint.push_str(report_common.NEEDS_NUMBER)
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
            hint.push_str(report_common.ONLY_OPTIONS)
        }
        Wrong.NoTry => {
            code = Code.E0019
            text.push_str("`?` requires `Option[T]` or `Result[T, E]`, found `")
            text.push_str(if e.ty == check_types.ERROR { name } else { ty.as_str() })
            text.push('`')
            hint.push_str(report_common.ONLY_OPTIONS)
        }
        Wrong.TryFailure => {
            code = Code.E0019
            text.write_format(f"`?` error type mismatch: expression has `{ty}`, function returns `{ty2}`")
            hint.push_str(report_common.ONLY_OPTIONS)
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
            hint.push_str(if e.ty == check_types.BOOL { "write `if b { 1 } else { 0 }`" } else { report_common.NEEDS_NUMBER })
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
            hint.push_str(report_common.IN_UNSAFE)
        }
        Wrong.UnsafeUnion => {
            code = Code.E0031
            text.write_format(f"unsafe operation: reading field `{name}` of `@union` requires an `unsafe` block or `unsafe fn`")
            hint.push_str(report_common.IN_UNSAFE)
        }
        Wrong.UnsafeGlobal => {
            code = Code.E0031
            text.write_format(f"unsafe operation: accessing `extern \"C\" let {name}` requires an `unsafe` block or `unsafe fn`")
            hint.push_str(report_common.IN_UNSAFE)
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
            hint.push_str(report_common.IN_UNSAFE)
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
            text.write_format(f"data-race error: cannot tell if this closure is `{report_common.MARKERS[checked e.number.to_usize()]}`")
            hint.push_str("write the closure directly in `Box.new(...)`")
        }
        Wrong.RegionCount => text.write_format(f"`Region.{name}` expects {e.number} argument(s), got {e.other}"),
        Wrong.RegionNoId => text.write_format(f"`Region.{name}` expects a `RegionId[T]` as its first argument"),
        Wrong.RegionLeaves => {
            code = Code.E0035
            text.write_format(f"region escape: a value that may point into region `{all.name(e.other)}` cannot leave the region block")
            hint.push_str(report_common.IN_REGION)
        }
        Wrong.RegionKeeps => {
            code = Code.E0035
            let of_region = all.name(e.other)
            text.push_str("region escape: ")
            if e.name == names.NO_NAME || name.starts_with("__") { text.push_str("a temporary value") } else { text.write_format(f"`{name}`") }
            text.write_format(f" is declared outside region `{of_region}`, so it cannot keep a value that may point into `{of_region}`")
            hint.push_str(report_common.IN_REGION)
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
            hint.push_str(report_common.OF_CLOSURES)
        }
        Wrong.WholeReceiver => {
            code = Code.E0037
            text.write_format(f"cannot call `inout` method `{name}` on whole element of `@soa` `List[T]` (fields are stored in separate arrays; mutate fields directly or copy out and assign back)")
            hint.push_str(report_common.ON_COLUMNS)
        }
        Wrong.NoOperator => {
            code = Code.E0022
            text.write_format(f"binary operator `{report_common.OPERATORS[checked e.number.to_usize()]}` is not implemented for `{ty}` (implement trait `{name}`)")
            hint.push_str(report_common.NEEDS_NUMBER)
        }
        Wrong.NoUnary => {
            code = Code.E0022
            let sign = if e.name == names.NEG { "-" } else { "!" }
            text.write_format(f"cannot apply unary `{sign}` to `{ty}` (implement trait `{name}`)")
            hint.push_str(report_common.NEEDS_NUMBER)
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
            hint.push_str(if e.number <= mistakes.CALLS { "check for infinite loops or unbounded recursion inside `comptime` code" } else { report_common.KNOWN_VALUES })
        }
        Wrong.OutOfTable => {
            code = Code.E0029
            text.write_format(f"comptime error: array index {h.pool.int_bits(h.pool.item(e.ty2))} out of bounds")
            if e.name != names.NO_NAME { text.write_format(f" for `{name}`") }
            text.write_format(f" (len {e.number})")
            hint.push_str(report_common.KNOWN_VALUES)
        }
        Wrong.RuntimeOnly => {
            code = Code.E0029
            text.push_str("comptime error: `")
            push_builtin(name, &text)
            text.push_str("` is not allowed at comptime (I/O and raw heap memory are runtime-only)")
            hint.push_str(report_common.KNOWN_VALUES)
        }
        Wrong.RuntimeVar => {
            code = Code.E0029
            text.write_format(f"comptime error: runtime variable `{name}` cannot be used at comptime")
            hint.push_str(report_common.KNOWN_VALUES)
        }
        Wrong.ParamValue => {
            code = Code.E0029
            text.write_format(f"comptime parameter `{name}` expects `{ty}`, found `{ty2}`")
            hint.push_str(report_common.KNOWN_VALUES)
        }
        Wrong.LengthValue => {
            code = Code.E0029
            if e.name == names.NO_NAME {
                text.push_str("comptime error: `Array` length must evaluate to a non-negative integer")
            } else {
                text.write_format(f"comptime error: `Array` length `{name}` must be a non-negative integer")
            }
            hint.push_str(report_common.KNOWN_VALUES)
        }
        _ => assert(false),
    }
    None
}
