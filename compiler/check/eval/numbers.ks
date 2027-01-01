// Numbers that are known before the program runs, as 128 bits: an integer with its sign in all upper ones, a float as the bits of the
// `f64` with its value, and 0 or 1 for a `bool`.

use check.body.check_exprs
use check.body.hir.Op
use check.ty.check_types

// The bits of an integer of this type, cut off as the type does, with the sign in all upper ones.
pub fn wrapped(bits: u128, ty: u32) -> u128 {
    let rest = (128u32 - check_exprs.int_width(ty)).to_u128()
    if check_exprs.is_signed(ty) { ((bits << rest).wrapping_to_i128() >> rest.wrapping_to_i128()).wrapping_to_u128() } else { bits << rest >> rest }
}

fn is_less(a: u128, b: u128, ty: u32) -> bool {
    if check_exprs.is_signed(ty) { a.wrapping_to_i128() < b.wrapping_to_i128() } else { a < b }
}

pub fn to_float(bits: u128) -> f64 {
    let low = bits.wrapping_to_u64()
    unsafe { ptr_of(&low).cast[f64]().read() }
}

// The same for a value of type `ty`, which rounds.
pub fn of_float(value: f64, ty: u32) -> u128 {
    let rounded = if ty == check_types.F32 { value.to_f32().to_f64() } else { value }
    unsafe { ptr_of(&rounded).cast[u64]().read() }.to_u128()
}

// What an operator other than `&&` and `||` gives for two values of type `ty`. `None` for a division by zero, and for what `ty` does not
// have.
pub fn calculated(op: Op, a: u128, b: u128, ty: u32) -> Option[u128] {
    if check_exprs.is_float(ty) { return calculated_float(op, to_float(a), to_float(b), ty) }
    let truth = match op {
        Op.EqualTo => a == b,
        Op.NotEqual => a != b,
        Op.Less => is_less(a, b, ty),
        Op.LessEq => !is_less(b, a, ty),
        Op.Greater => is_less(b, a, ty),
        Op.GreaterEq => !is_less(a, b, ty),
        _ => return calculated_int(op, a, b, ty),
    }
    if ty == check_types.BOOL && op != Op.EqualTo && op != Op.NotEqual { return None }
    Some(if truth { 1 } else { 0 })
}

fn calculated_int(op: Op, a: u128, b: u128, ty: u32) -> Option[u128] {
    if ty == check_types.BOOL {
        return match op {
            Op.BitAnd => Some(a & b),
            Op.BitOr => Some(a | b),
            Op.BitXor => Some(a ^ b),
            _ => None,
        }
    }
    if !check_exprs.is_int(ty) { return None }
    let is_signed = check_exprs.is_signed(ty)
    let shift = b & (check_exprs.int_width(ty) - 1).to_u128()
    if (op == Op.Div || op == Op.Rem) && b == 0 { return None }
    // The smallest number by -1.
    let wraps = is_signed && b == !0u128
    Some(wrapped(match op {
        Op.Add => a + b,
        Op.Sub => a - b,
        Op.Mul => a * b,
        Op.Div => if wraps { 0u128 - a } else if is_signed { (a.wrapping_to_i128() / checked b.wrapping_to_i128()).wrapping_to_u128() } else { a / checked b },
        Op.Rem => if wraps { 0u128 } else if is_signed { (a.wrapping_to_i128() % checked b.wrapping_to_i128()).wrapping_to_u128() } else { a % checked b },
        Op.BitAnd => a & b,
        Op.BitOr => a | b,
        Op.BitXor => a ^ b,
        Op.Shl => a << shift,
        Op.Shr => if is_signed { (a.wrapping_to_i128() >> shift.wrapping_to_i128()).wrapping_to_u128() } else { a >> shift },
        _ => return None,
    }, ty))
}

fn calculated_float(op: Op, a: f64, b: f64, ty: u32) -> Option[u128] {
    // Rounded twice, a result is the same as calculated with 32 bits.
    let value = match op {
        Op.Add => a + b,
        Op.Sub => a - b,
        Op.Mul => a * b,
        Op.Div => a / b,
        Op.Rem => a % b,
        _ => {
            let truth = match op {
                Op.EqualTo => a == b,
                Op.NotEqual => a != b,
                Op.Less => a < b,
                Op.LessEq => a <= b,
                Op.Greater => a > b,
                Op.GreaterEq => a >= b,
                _ => return None,
            }
            return Some(if truth { 1 } else { 0 })
        }
    }
    Some(of_float(value, ty))
}

// A conversion that takes every value: it cuts off, rounds, or stops at the limits of an integer.
pub fn cast(bits: u128, from: u32, to: u32) -> Option[u128] {
    if check_exprs.is_float(from) {
        let value = to_float(bits)
        if check_exprs.is_float(to) { return Some(of_float(value, to)) }
        if !check_exprs.is_int(to) { return None }
        let rest = 128u32 - check_exprs.int_width(to)
        if !check_exprs.is_signed(to) {
            let (whole, most) = (value.truncated_to_u128(), !0u128 >> rest.to_u128())
            return Some(if whole > most { most } else { whole })
        }
        let most = (!0u128 >> (rest + 1).to_u128()).wrapping_to_i128()
        let whole = value.truncated_to_i128()
        return Some((if whole > most { most } else if whole < -most - 1 { -most - 1 } else { whole }).wrapping_to_u128())
    }
    if check_exprs.is_int(to) { return Some(wrapped(bits, to)) }
    if to == check_types.CHAR || to == check_types.BOOL { return Some(bits.wrapping_to_u32().to_u128()) }
    if !check_exprs.is_float(to) { return None }
    let is_signed = check_exprs.is_signed(from)
    // Straight to `f32`: through `f64` it would be rounded twice.
    Some(of_float(if to == check_types.F64 {
        if is_signed { bits.wrapping_to_i128().to_f64() } else { bits.to_f64() }
    } else {
        (if is_signed { bits.wrapping_to_i128().to_f32() } else { bits.to_f32() }).to_f64()
    }, to))
}

// Whether `try_to_..` gives the value.
pub fn fits(bits: u128, from: u32, to: u32) -> bool {
    if to == check_types.F64 { return true }
    if check_exprs.is_float(from) {
        let value = to_float(bits)
        if to == check_types.F32 { return !is_finite(value) || is_finite(value.to_f32().to_f64()) }
        if to == check_types.CHAR { return value >= 0.0 && value < 1114112.0 && !(value >= 55296.0 && value < 57344.0) }
        let end = two_to(if check_exprs.is_signed(to) { check_exprs.int_width(to) - 1 } else { check_exprs.int_width(to) })
        return value >= (if check_exprs.is_signed(to) { -end } else { 0.0 }) && value < end
    }
    let is_negative = check_exprs.is_signed(from) && bits.wrapping_to_i128() < 0
    if to == check_types.F32 { return is_negative || is_finite(bits.to_f32().to_f64()) }
    if to == check_types.CHAR { return bits < 0x11_0000 && !(bits >= 0xD800 && bits < 0xE000) }
    // An `i128` and a `u128` with the same bits are only the same number without the upper one.
    if check_exprs.is_signed(from) != check_exprs.is_signed(to) && bits >> 127u128 != 0 { return false }
    wrapped(bits, to) == bits
}

fn is_finite(value: f64) -> bool {
    value - value == 0.0
}

fn two_to(n: u32) -> f64 {
    var value = 1.0
    for _ in 0..n { value = value * 2.0 }
    value
}
