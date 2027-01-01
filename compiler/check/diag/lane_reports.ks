// What is wrong with a use of `Simd` or `Mask`: the texts for the `number` of a `Wrong.Lanes`.

use base.names
use check.decl.heads.Heads
use check.body.check_lanes
use check.diag.mistakes.BodyError
use check.diag.similar
use check.ty.check_types
use check.ty.check_types.Kind

// About a call of the function or method `name` of the type `ty`. `ty2` is what it got, and `other` the number of arguments.
pub comptime let COUNT: u32 = 1
pub comptime let OTHER_TYPE: u32 = 2
pub comptime let OTHER_ELEMENTS: u32 = 3
pub comptime let NO_SOURCE: u32 = 4
pub comptime let NO_TARGET: u32 = 5
pub comptime let INDEX_TYPE: u32 = 6
pub comptime let NOT_TWO: u32 = 7
pub comptime let NO_MARK: u32 = 8
pub comptime let UNSAFE: u32 = 9
pub comptime let NO_FUNCTION: u32 = 10
pub comptime let NO_METHOD: u32 = 11
pub comptime let ONLY_FAST: u32 = 12
pub comptime let NEEDS_F64: u32 = 13
pub comptime let NEEDS_FLOAT: u32 = 14
pub comptime let NEEDS_BYTES: u32 = 15
// About the number of a lane, which is `ty2`.
pub comptime let UNKNOWN_LANE: u32 = 16
pub comptime let NEGATIVE_LANE: u32 = 17
pub comptime let LARGE_LANE: u32 = 18
pub comptime let NO_LANE: u32 = 19
// About an operator, whose number is `other`, between `ty` and `ty2`.
pub comptime let NO_NEG: u32 = 20
pub comptime let NO_NOT: u32 = 21
pub comptime let SHIFTS_NO_INT: u32 = 22
pub comptime let SHIFT_BY: u32 = 23
pub comptime let OPERANDS: u32 = 24
pub comptime let NO_OPERATOR: u32 = 25
// About a field of type `ty`.
pub comptime let DERIVED: u32 = 26

comptime let METHODS: Array[Str, 22] = [
    "get", "set", "store", "min", "max", "min_fast", "max_fast", "abs", "sqrt", "approx_recip_sqrt", "approx_recip", "floor", "ceil", "round",
    "mul_add", "sum", "product", "reduce_min", "reduce_max", "shuffle", "table_lookup_16", "table_lookup_16_fast",
]
comptime let FUNCTIONS: Array[Str, 3] = ["splat", "from", "load"]
comptime let OF_MASKS: Array[Str, 4] = ["any", "all", "to_bitmask", "select"]

comptime let ELEMENTS: Array[Str, 14] = ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"]

// By these numbers, from 1 on. `%n` is the name, `%t` and `%u` are `ty` and `ty2`, `%e` is the type of a lane and `%l` how many there are, `%k`
// is `Simd` or `Mask`, and `%s` the name without what is behind its first three letters. The first two are made below.
comptime let TEXTS: Array[Str, 26] = [
    "",
    "",
    "`Simd.%n` element type mismatch: expected `%e`, found `%u`",
    "`Simd.%n` expects `List[T]`, `Slice[T]`, `SliceMut[T]`, or `Array[T, M]`, found `%u`",
    "`Simd.%n` expects `inout List[T]`, `inout SliceMut[T]`, or `inout Array[T, M]`, found `%u`",
    "`Simd.%n` index must be `usize`, found `%u`",
    "`%k.%n` expects two `%u` arguments",
    "`Simd.%n` first argument must be marked `&` (inout)",
    "`Simd.%n` requires an `unsafe` block",
    "no associated function `%n` on `%t`",
    "no method `%n` on `%t`",
    "`Simd.%n` is for floats: `%s` of integers is as fast",
    "`Simd.%n` requires the element type `f64`, found `%e`",
    "`Simd.%n` requires a floating-point element type (`f32` or `f64`), found `%e`",
    "`Simd.%n` is only supported on `Simd[u8, 16]` and `Simd[u8, 32]`, found `%t`",
    "`Simd.%n` index must be a compile-time integer constant",
    "`Simd.%n` index must be a non-negative integer constant",
    "`Simd.%n` index %u out of range for lane count %l",
    "`Simd.%n` lane index %u out of range for length %l (expected 0..%l)",
    "unary operator `Neg` is not supported on `%t`",
    "unary operator `Not` is not supported on `%t`",
    "SIMD shift operator requires an integer element type",
    "SIMD shift amount must be `%t` or an integer scalar, found `%u`",
    "%K binary operator `%n` type mismatch: `%t` vs `%u`",
    "binary operator `%n` is not supported on `%t`",
    "`@derive` cannot compare a field of type `%t`",
]

fn push_known(name: Str, on: Str, names_of: Slice[Str], inout hint: String) {
    var known = List[String].new()
    for of in names_of { known.push(of.to_string()) }
    similar.push_hint(name, on, &known, &hint)
}

// The arguments that the function `id` takes.
fn push_expected(id: u32, name: Str, len: u128, inout text: String) {
    let two = if id == names.LOAD || id == names.LOAD_UNCHECKED { "source, index" } else if id == names.STORE || id == names.STORE_UNCHECKED { "&dst, index" } else if id == names.SET_METHOD { "const_index, value" } else if id == names.MUL_ADD { "b, c" } else if id == names.SELECT { "a, b" } else { "" }
    if two != "" {
        text.write_format(f"2 arguments ({two})")
    } else if id == names.FROM {
        text.write_format(f"{len} lane arguments")
    } else if id == names.SHUFFLE {
        text.write_format(f"{len} constant lane indices")
    } else if id == names.GET {
        text.push_str("1 constant index argument")
    } else {
        text.push_str(if name.starts_with("table_lookup") { "1 index vector argument" } else { "1 argument" })
    }
}

// The text and hint of `e`. `name` is that of the method or operator.
pub fn push(e: BodyError, name: Str, ty: Str, ty2: Str, h: Heads, inout text: String, inout hint: String) {
    let item = h.pool.item(e.ty)
    let is_mask = item.kind == Kind.Mask
    let on = if is_mask { "Mask" } else { "Simd" }
    let len = h.pool.int_bits(h.pool.item(item.b))
    if e.number == COUNT { return push_count(e, name, on, ty, len, &text) }
    if e.number == OTHER_TYPE {
        text.write_format(f"`{on}.{name}` expects ")
        if e.name == names.FROM { text.push_str("lane type ") }
        if e.name == names.SET_METHOD { text.push_str("value of type ") }
        let wanted = if e.name == names.FROM || e.name == names.SET_METHOD || e.name == names.SPLAT { element_name(item.a) } else { ty }
        return text.write_format(f"`{wanted}`, found `{ty2}`")
    }
    var is_first = true
    for part in TEXTS[checked e.number.to_usize() - 1].split("%") {
        if is_first {
            text.push_str(part)
            is_first = false
            continue
        }
        match part.chars().next().unwrap_or(' ') {
            'n' => text.push_str(name),
            't' => text.push_str(ty),
            'u' => text.push_str(ty2),
            'e' => text.push_str(element_name(item.a)),
            'l' => text.write_format(f"{len}"),
            'k' => text.push_str(on),
            'K' => text.push_str(if is_mask { on } else { "SIMD" }),
            _ => text.push_str(name[checked ..3]),
        }
        text.push_str(part[checked 1..])
    }
    if e.number == DERIVED { hint.push_str("write the `impl` for the type: `(a == b).all()` says whether all lanes are equal") }
    if e.number == NO_FUNCTION { push_known(name, ty, FUNCTIONS[..], &hint) }
    if e.number == NO_METHOD && is_mask { push_known(name, ty, OF_MASKS[..], &hint) }
    if e.number == NO_METHOD && !is_mask { push_known(name, ty, METHODS[..], &hint) }
}

fn push_count(e: BodyError, name: Str, on: Str, ty: Str, len: u128, inout text: String) {
    if e.name == names.FROM { text.write_format(f"`{ty}.from`") } else { text.write_format(f"`{on}.{name}`") }
    if check_lanes.count_of(e.name, 1) == 0 { return text.push_str(" takes no arguments") }
    text.push_str(" expects ")
    push_expected(e.name, name, len, &text)
    text.write_format(f", got {e.other}")
}

// The type of a lane, which is a number.
fn element_name(ty: u32) -> Str {
    ELEMENTS[checked (ty - check_types.I8).to_usize()]
}
