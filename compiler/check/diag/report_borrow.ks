// Body error reports for moves, loans, regions, threads, and parallel loops.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.ids.ModuleId
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls.STD
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.body.references
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NONE
use check.diag.report_common

comptime let DECLARE_VAR: Str = "declare the binding with `var` instead of `let`; a parameter has to be `inout`"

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

comptime let OF_PAR: Str = "write only to disjoint indices (`out[i]` or `out[i * stride + j]`), use `reduce(+: init)` for reductions, or use `Atomic*`/`Mutex[T]`"

// Of a `par for`.
pub fn par_report(e: BodyError, name: Str, other: Str, ty: Str, ty2: Str, h: Heads, s: Sources, all: Names, span: Span) -> Report {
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

// ---- threads ----

fn starter(how: u32) -> Str {
    if how == names.THREAD_SPAWN { "`thread_spawn`" } else if how == names.SPAWN { "`ThreadScope.spawn`" } else { "`TaskGroup.start`" }
}

// What is wrong with a closure that is started on another thread.
fn spawn_report(e: BodyError, name: Str, ty: Str, inout code: Code, inout text: String, inout hint: String) {
    code = Code.E0033
    hint.push_str(report_common.FOR_THREADS)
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
            let marker = report_common.MARKERS[checked e.number.to_usize()]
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

pub fn loan_report(e: BodyError, all: Names, span: Span) -> Report {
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
            hint = report_common.FOR_THREADS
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
            hint = report_common.DROP_WAITS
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
            hint = if is_thread { "capture owned values with `move`, such as `s.to_string()`, or a string report_common.literal, or use `thread_scope`" } else { "capture owned values with `move`, such as `s.to_string()`, or a string report_common.literal" }
        }
    }
    if e.number & 15 == mistakes.CHANGED_COPY && source_kind == mistakes.A_NAME && (e.kind == Wrong.StaleView || e.kind == Wrong.StaleLoop) {
        let keep = f"write `[move {other_name}]` in front of the parameters of the closure to keep the old value; for the new one, make the closure again after the change, or pass the value to it as a parameter".to_string()
        return Report.hinted(code, text.as_str(), keep.as_str(), span)
    }
    Report.hinted(code, text.as_str(), hint, span)
}

pub fn report_moves(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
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
            let value = report_common.value_start(e, h, s, all)
            return Some(Report.hinted(Code.E0009, "parameter is `inout`; call site must mark the argument with `&`", "prefix the argument with `&` at the call site", span) .replacing_at(value, "prefix argument with `&`", "&"))
        }
        Wrong.NeedsMove => {
            let value = report_common.value_start(e, h, s, all)
            return Some(Report.hinted(Code.E0009, "parameter is `move`; call site must mark moved variable with `move`", "prefix the argument with `move` (or pass `x.clone()`)", span) .replacing_at(value, "insert `move ` before argument", "move "))
        }
        Wrong.UnexpectedInout => {
            let made = Report.hinted(Code.E0009, "unexpected `&` on argument for non-`inout` parameter", "remove `&` from this argument", span)
            if e.name != names.NO_NAME { return Some(made) }
            return Some(made.replacing_at(Span(start: span.start, end: report_common.value_start(e, h, s, all).start), "remove `&` from argument", ""))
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
            hint.push_str(report_common.OF_CLOSURES)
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
            hint.push_str(report_common.IN_REGION)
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
            hint.push_str(report_common.ON_COLUMNS)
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
            hint.push_str(report_common.KNOWN_VALUES)
        }
        Wrong.Reference => {
            let row = references.TEXTS[checked e.number.to_usize()]
            code = row.0
            let other = if e.number == references.CASE_COUNT || e.ty2 != check_types.ERROR { ty2.as_str() } else { all.name(e.other) }
            report_common.push_filled(row.1, name, ty.as_str(), other, e.other, &text)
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

pub fn report_parallel(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.SpawnCount => {
            code = Code.E0026
            text.write_format(f"{starter(e.other)} expects 1 closure argument, got {e.number}")
            hint.push_str(report_common.OF_CLOSURES)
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
