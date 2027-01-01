// Body error reports for values, structs, formats, and proofs.

use base.errors.Code
use base.errors.one_edit
use base.errors.Report
use base.errors.Span
use base.errors.TextEdit
use base.ids.ModuleId
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls.STD
use check.body.check_exprs
use check.body.formats
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.diag.lane_reports
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.body.raw
use check.ty.check_types
use check.body.vector_loops
use check.body.check_columns
use parse.files
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE
use check.diag.report_common

comptime let OF_FORMATS: Str = "ensure placeholder types implement `Show` (or `Debug` for `:?`), integer types for `:x`/`:X`/`:b`, and float types for `:.N`"

comptime let SHARES: Str = "use the value through the closure or through the argument, not both: drop it from the closure and pass it in as a parameter, copy it first with `.clone()`, or make two separate calls"

comptime let REQUIRES: Str = "use comparisons joined by `&&`, of `usize` parameters, their `usize` fields, `len()`, `byte_len()` and numbers, with `+`, `-` and `*` by a number, or `n != 0` for an integer parameter; check anything else in the body"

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

// The number of the report_common.literal at a token.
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

pub fn report_values(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
    match e.kind {
        Wrong.StdVariant => {
            code = Code.E0007
            let owner = if e.name <= names.NONE_VARIANT { "Option" } else { "Result" }
            text.write_format(f"duplicate definition of `{name}`: it is a variant of `{owner}` everywhere")
            hint.push_str("choose another name; only a variant of an `enum` can have this one")
        }
        Wrong.OpTypes => {
            text.write_format(f"binary operator `{report_common.OPERATORS[checked e.number.to_usize()]}` type mismatch: `{ty}` vs `{ty2}`")
            let other = if e.ty == check_types.STR { e.ty2 } else if e.ty2 == check_types.STR { e.ty } else { NONE }
            if other != NONE && report_common.is_string(h, s, other) {
                // The `String` becomes a `Str`, which copies nothing.
                return Some(report_common.with_text_hint(Report.new(code, text.as_str(), None, span), e, check_types.STR, other, h, s, all))
            }
            match int_for_float(s.file(at.which), at.part, e.node, e.ty2) {
                Some(number) => {
                    let suffix = if e.ty2 == check_types.F64 { ".0" } else { ".0f32" }
                    text.push_str(": a number without a point is an integer")
                    let end = s.file(at.which).span(at.part, number.first, number.last, all).end
                    let made = Report.hinted(code, text.as_str(), f"write `{report_common.literal(s.file(at.which), at.part, number.last)}{suffix}`".to_string().as_str(), span)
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
            hint.push_str(report_common.NEEDS_NUMBER)
        }
        Wrong.IndexType => text.write_format(f"array index must be `usize`, found `{ty}`"),
        Wrong.NoSlice => {
            code = Code.E0022
            text.write_format(f"cannot slice type `{ty}`")
            hint.push_str(report_common.NEEDS_NUMBER)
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
            hint.push_str(report_common.IN_DEFER)
        }
        Wrong.NoColumnView => {
            code = Code.E0037
            text.write_format(f"`@soa` `{ty}` stores each field in a separate array and cannot produce a contiguous view via `.{name}()`")
            hint.push_str(report_common.ON_COLUMNS)
        }
        Wrong.TryOption => {
            code = Code.E0019
            text.push_str("`?` on `Option` requires enclosing function to return `Option`")
            hint.push_str(report_common.ONLY_OPTIONS)
        }
        Wrong.TryResult => {
            code = Code.E0019
            text.push_str("`?` on `Result` requires enclosing function to return `Result`")
            hint.push_str(report_common.ONLY_OPTIONS)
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
            hint.push_str(report_common.KNOWN_VALUES)
        }
        Wrong.SaysError => {
            code = Code.E0029
            text.write_format(f"comptime error: {h.pool.str_text(h.pool.item(e.ty2))}")
            hint.push_str(report_common.KNOWN_VALUES)
        }
        Wrong.Pointer => {
            let row = raw.TEXTS[checked e.number.to_usize()]
            code = row.0
            report_common.push_filled(row.1, name, ty.as_str(), "", 0, &text)
            hint.push_str(row.2)
        }
        Wrong.Columns => {
            let row = check_columns.TEXTS[checked e.number.to_usize()]
            code = row.0
            report_common.push_filled(row.1, name, ty.as_str(), ty2.as_str(), e.other, &text)
            if row.2.is_empty() {
                hint.push_str(if row.0 == Code.E0026 { report_common.OF_CLOSURES } else if row.0 == Code.E0037 { report_common.ON_COLUMNS } else if row.0 == Code.E0040 { SHARES } else { "" })
            } else {
                report_common.push_filled(row.2, name, "", "", 0, &hint)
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
            let of = if e.number == lane_reports.OPERANDS || e.number == lane_reports.NO_OPERATOR { report_common.OPERATORS[checked e.other.to_usize()] } else { name }
            if e.number == lane_reports.DERIVED { code = Code.E0028 }
            lane_reports.push(e, of, ty.as_str(), ty2.as_str(), h, &text, &hint)
        }
        _ => assert(false),
    }
    None
}

pub fn report_formats(e: BodyError, missing: Slice[u32], h: Heads, s: Sources, all: Names, at: Spot, span: Span, start: Span, name: Str, other: Str, called: Str, module: ModuleId, inout ty: String, ty2: String, inout code: Code, inout text: String, inout hint: String) -> Option[Report] {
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
            text.push_str("format argument to `write_format` must be an f-string report_common.literal (`f\"...\"`)")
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
            let value = report_common.value_start(e, h, s, all)
            text.write_format(f"argument 1 of `{name}`: parameter is `inout` (prefix with `&`)")
            return Some(Report.hinted(Code.E0009, text.as_str(), "prefix the argument with `&` at the call site", span).replacing_at(value, "prefix argument with `&`", "&"))
        }
        Wrong.FormatTarget => text.write_format(f"method `{name}` expects `inout String`, found `{ty}`"),
        _ => assert(false),
    }
    None
}

pub fn report_proofs(e: BodyError, ty: Str, inout code: Code, inout text: String, inout hint: String) {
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
