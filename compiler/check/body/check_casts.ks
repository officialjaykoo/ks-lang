// Conversions of numbers: `.to_i32()`, `.wrapping_to_u8()`, `.truncated_to_i64()`, `.try_to_u16()`.

use base.names
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Op
use check.decl.lookup
use check.decl.lookup.Found
use check.body.methods.Written
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use parse.files.File
use parse.tree
use parse.tree.NONE

// The prefixes in the order of their names.
comptime let NORMAL: u32 = 0
comptime let WRAPPING: u32 = 1
comptime let TRUNCATED: u32 = 2
comptime let TRYING: u32 = 3

// The bits that hold a value: a `char` is at most 0x10FFFF.
fn value_bits(ty: u32) -> u32 {
    if ty == check_types.CHAR { return 21 }
    check_exprs.int_width(ty) - (if check_exprs.is_signed(ty) { 1 } else { 0 })
}

// The prefix to write instead of `to_` if some value of `from` has no equal in `to`, or `NORMAL`. A conversion to a float rounds to
// nearest and is always allowed.
fn needed(from: u32, to: u32) -> u32 {
    if from == to || check_exprs.is_float(to) { return NORMAL }
    if to == check_types.CHAR { return if from == check_types.U8 { NORMAL } else { TRYING } }
    if check_exprs.is_float(from) { return TRUNCATED }
    if value_bits(from) <= value_bits(to) && (check_exprs.is_signed(to) || !check_exprs.is_signed(from)) { NORMAL } else { WRAPPING }
}

impl Checker {
    // `x.name()` with one of these names.
    pub fn cast(inout self, inout h: Heads, s: Sources, f: File, c: Written, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let (name, count) = (c.name, c.count)
        let number = name - names.FIRST_CAST
        let (mode, to) = (number / names.CAST_TYPES, check_types.CHAR + number % names.CAST_TYPES)
        let before = self.counts()
        let made = self.expr(&h, s, f, node.a, NONE)?
        let from = self.ty(made)
        // A method of the program with this name comes first.
        let is_method = match lookup.find(h, s, self.module, from, name)? {
            Found.Nothing => false,
            Found.One(method) => h.decls.module(h.decls.rows[checked method.row]) != STD || from == check_types.BOOL,
            Found.Several(_) => true,
        }
        if is_method { return self.on_value(&h, s, f, c, made, before, want) }
        var e = BodyError.new(Wrong.CastArgs, node.first, node.last)
        e.name = name
        e.ty = from
        e.ty2 = to
        if count > 0 { return Err(self.fail(e)) }
        if !check_exprs.is_number(from) && from != check_types.CHAR {
            e.kind = Wrong.NoCast
            return Err(self.fail(e))
        }
        // The numbers that are no character are free for `Option` and other enums.
        if to == check_types.CHAR && (mode == WRAPPING || mode == TRUNCATED) {
            e.kind = Wrong.CastToChar
            return Err(self.fail(e))
        }
        if mode == NORMAL && needed(from, to) != NORMAL {
            e.kind = Wrong.LossyCast
            e.number = needed(from, to)
            return Err(self.fail(e))
        }
        if mode == TRYING {
            let ty = h.with_types(s, self.place(), c.id, self.std.option, [to][..])?
            if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, name)) }
            return Ok(self.add(Op.TryCast, made, 0, ty, node))
        }
        if c.types > 0 { return Err(self.wrong_name(Wrong.NoTypeArgs, node, name)) }
        Ok(self.add(if mode == NORMAL { Op.Cast } else if mode == WRAPPING { Op.WrappingCast } else { Op.TruncatedCast }, made, 0, to, node))
    }
}

// What to write instead of `to_`, for a `number` of `Wrong.LossyCast`.
pub fn push_hint(number: u32, to: Str, inout hint: String) {
    match number {
        2 => hint.write_format(f"write `.truncated_to_{to}()`, which rounds toward zero and stops at the limits of `{to}`"),
        3 => hint.write_format(f"write `.try_to_{to}()`, which is `None` if there is no such `{to}`"),
        _ => hint.write_format(f"write `.wrapping_to_{to}()` to keep the low bits, or `.try_to_{to}()`, which is `None` if the value does not fit"),
    }
}
