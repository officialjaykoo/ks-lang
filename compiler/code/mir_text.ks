// `ksc check --emit-mir`: the finished MIR of all functions, for people.

use base.ids.NO_ROW
use base.names
use check.ty.check_types
use code.whole.Whole
use code.writer.Writer
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Ins
use mir.mir_types.Op
use mir.mir_types.Step
use parse.tree.NONE

pub fn text(w: Whole) -> String {
    var writer = Writer.new(w.options.system.platform())
    var made = String.new()
    for unit in 0..w.unit_count().wrapping_to_u32() {
        writer.unit = unit
        writer.u = w.unit(unit)
        writer.push_unit(w, &made)
        made.push('\n')
    }
    made
}

fn push_ty(w: Whole, ty: u32, inout to: String) {
    w.p.checked_program.heads.push_type(ty, NO_ROW, w.s, w.all, &to)
}

// Between the two values of an operation, or nothing.
fn sign(op: Op) -> Str {
    match op {
        Op.Add => "+",
        Op.Sub => "-",
        Op.Mul => "*",
        Op.Div => "/",
        Op.Rem => "%",
        Op.BitAnd => "&",
        Op.BitOr => "|",
        Op.BitXor => "^",
        Op.Shl => "<<",
        Op.Shr => ">>",
        Op.EqualTo => "==",
        Op.NotEqual => "!=",
        Op.Less => "<",
        Op.LessEq => "<=",
        Op.Greater => ">",
        Op.GreaterEq => ">=",
        _ => "",
    }
}

fn cast_word(op: Op) -> Str {
    match op {
        Op.Cast => "as",
        Op.WrappingCast => "wrapping_as",
        Op.TruncatedCast => "truncated_as",
        Op.TryCast => "try_as",
        _ => "",
    }
}

impl Writer {
    fn push_unit(self, w: Whole, inout to: String) {
        let head = w.head(self.unit)
        if head.row != NO_ROW && w.p.checked_program.heads.has_attribute(w.s, head.row, names.FAST_MATH) { to.push_str("@fast_math\n") }
        if head.is_cold { to.push_str("@cold\n") }
        to.write_format(f"fn {w.shown_name(self.unit)}(")
        for i in 0..self.u.params {
            let (ty, flags) = w.param(self.unit, i)
            let how = if flags & mir_types.IS_INOUT != 0 { "inout " } else if flags & mir_types.IS_MOVE != 0 { "move " } else { "" }
            if i > 0 { to.push_str(", ") }
            to.write_format(f"{how}_{i + 1}: ")
            push_ty(w, ty, &to)
        }
        to.push_str(") -> ")
        push_ty(w, w.result(self.unit), &to)
        to.push_str(" {\n")
        for local in 0..self.u.locals.count {
            if local > 0 && local <= self.u.params { continue }
            let of = w.lists(self.unit).local(self.u, local)
            to.push_str(if of.flags & mir_types.IS_VAR != 0 { "    var" } else { "    let" })
            to.write_format(f" _{local}: ")
            push_ty(w, self.type_of_local(w, local), &to)
            if of.from != NONE {
                let name = w.p.nodes_of(self.u.body, self.u.inner).locals[checked of.from.to_usize()].name
                if name != names.NO_NAME { to.write_format(f" // {w.all.name(name)}") }
            }
            to.push('\n')
        }
        for number in 0..self.u.blocks.count {
            let block = w.lists(self.unit).block(self.u, number)
            to.write_format(f"    bb{number}: {{\n")
            for i in block.first..block.end {
                to.push_str("        ")
                self.push_ins(w, w.lists(self.unit).instruction(self.u, i), &to)
                to.push('\n')
            }
            to.push_str("    }\n")
        }
        to.push_str("}\n")
    }

    fn push_place(self, w: Whole, number: u32, inout to: String) {
        let of = self.place(w, number)
        to.write_format(f"_{of.local}")
        var steps = List[(Step, u32)].new()
        var at = of.path
        while w.lists(self.unit).path(self.u, at).step != Step.Start {
            let path = w.lists(self.unit).path(self.u, at)
            steps.push((path.step, path.number))
            at = path.before
        }
        steps.reverse()
        for (step, n) in steps.iter() {
            match step {
                Step.Start => {}
                Step.Field => to.write_format(f".{n}"),
                Step.Index => to.write_format(f"[_{n}]"),
                Step.CheckedIndex => to.write_format(f"[checked _{n}]"),
                Step.SureIndex => to.write_format(f"[unchecked _{n}]"),
                Step.Variant => to.write_format(f" as variant#{n}"),
                Step.Deref => to.push_str(".*"),
            }
        }
    }

    fn push_const(self, w: Whole, number: u32, inout to: String) {
        let of = w.lists(self.unit).constant(self.u, number)
        let ty = w.lists(self.unit).ty(self.u, of.ty)
        to.push_str("const ")
        match of.kind {
            ConstKind.Unit => to.push_str("()"),
            ConstKind.Int => {
                let bits = of.high.to_u128() << 64 | of.low.to_u128()
                if ty == check_types.U128 { to.write_format(f"{bits}_") } else { to.write_format(f"{bits.wrapping_to_i128()}_") }
                push_ty(w, ty, &to)
            }
            ConstKind.Float => {
                let bits = List[u64].filled(1, of.low)
                // SAFETY: both have 8 bytes.
                let value = unsafe { bits.as_ptr().cast[f64]().read() }
                to.write_format(f"{value}_")
                push_ty(w, ty, &to)
            }
            ConstKind.Bool => to.push_str(if of.low != 0 { "true" } else { "false" }),
            ConstKind.Char => to.write_format(f"char({of.low.wrapping_to_u32().try_to_char().unwrap()})"),
            ConstKind.Text => {
                let shown = self.source_text(w, of.low.wrapping_to_u32()).replaced("\\", "\\\\").replaced("\"", "\\\"").replaced("\n", "\\n")
                to.write_format(f"\"{shown}\"")
            }
            ConstKind.Reason => to.write_format(f"\"{mir_types.REASONS[checked of.low.to_usize()]}\""),
            ConstKind.Value => push_ty(w, of.low.wrapping_to_u32(), &to),
            ConstKind.Function => self.push_function(w, of.low.wrapping_to_u32(), &to),
            ConstKind.Make => {
                to.write_format(f"variant {of.high} {{")
                for (i, part) in w.lists(self.unit).list(self.u, of.low.wrapping_to_u32()).iter().enumerate() {
                    to.push_str(if i == 0 { " " } else { ", " })
                    self.push_const(w, mir_types.number_of(part), &to)
                }
                to.push_str(" }")
            }
        }
    }

    fn push_operand(self, w: Whole, operand: u32, inout to: String) {
        let kind = mir_types.kind_of(operand)
        if kind == mir_types.CONST { return self.push_const(w, mir_types.number_of(operand), &to) }
        to.push_str(if kind == mir_types.MOVE { "move " } else if kind == mir_types.INOUT { "&inout " } else { "copy " })
        self.push_place(w, mir_types.number_of(operand), &to)
    }

    // `count` operands from `first` on, in `extra`.
    fn push_operands(self, w: Whole, first: u32, count: u32, inout to: String) {
        for i in 0..count {
            if i > 0 { to.push_str(", ") }
            self.push_operand(w, self.number(w, first + i), &to)
        }
    }

    // One that is maybe not there.
    fn push_maybe(self, w: Whole, operand: u32, inout to: String) {
        if operand != NONE { self.push_operand(w, operand, &to) }
    }

    fn push_function(self, w: Whole, number: u32, inout to: String) {
        let item = w.lists(self.unit).function(self.u, number)
        let unit = w.middle.summaries.unit_of(item)
        if unit != NONE { to.push_str(w.shown_name(unit).as_str()) } else if item & mir_types.INNER == 0 { to.write_format(f"extern {w.all.name(w.p.checked_program.heads.decls.rows[checked w.item(item).row()].name)}") } else { to.push_str("<fn>") }
    }

    fn push_ins(self, w: Whole, ins: Ins, inout to: String) {
        // Of those that end a block and give a value, the place can be missing.
        let gives = ins.op != Op.Switch && ins.op != Op.Check && ins.op != Op.Goto && ins.op != Op.Choose && ins.op != Op.Stop && ins.op != Op.Return && ins.op != Op.Unreachable && ins.op != Op.Store && ins.op != Op.Lend && ins.op != Op.Drop && ins.op != Op.DropIf && ins.op != Op.Gone
        if gives && ins.a != NONE {
            self.push_place(w, ins.a, &to)
            to.push_str(" = ")
        }
        if ins.flags & mir_types.RELAXED != 0 { to.push_str("@fast_math ") }
        let (between, cast) = (sign(ins.op), cast_word(ins.op))
        let sure = if ins.flags & mir_types.IS_SURE != 0 { "; unchecked" } else if ins.flags & mir_types.CHECKED != 0 { "; checked" } else { "" }
        if !between.is_empty() {
            to.write_format(f"{between} (")
            self.push_operand(w, ins.b, &to)
            to.push_str(", ")
            self.push_operand(w, ins.c, &to)
            return to.write_format(f"{sure})")
        }
        if !cast.is_empty() {
            self.push_operand(w, ins.b, &to)
            to.write_format(f" {cast} ")
            return push_ty(w, self.type_at(w, ins.a), &to)
        }
        match ins.op {
            Op.Use => self.push_operand(w, ins.b, &to),
            Op.Neg => self.push_call(w, "-", ins.b, &to),
            Op.Not => self.push_call(w, "!", ins.b, &to),
            Op.Make => self.push_list(w, "make", ins.b, &to),
            Op.Array => self.push_list(w, "array", ins.b, &to),
            Op.Tuple => self.push_list(w, "tuple", ins.b, &to),
            Op.Variant => self.push_list(w, f"variant#{ins.c}".to_string().as_str(), ins.b, &to),
            Op.Filled => self.push_call(w, "filled", ins.b, &to),
            Op.Slice => {
                self.push_operand(w, ins.b, &to)
                to.push('[')
                self.push_maybe(w, self.number(w, ins.c), &to)
                to.push_str("..")
                self.push_maybe(w, self.number(w, ins.c + 1), &to)
                to.write_format(f"{sure}]")
            }
            Op.Len => self.push_at("len", w, ins.b, &to),
            Op.Tag => self.push_at("discriminant", w, ins.b, &to),
            Op.AtMost => {
                let count = self.number(w, ins.b)
                for i in 0..count {
                    if i > 0 { to.push_str(" + ") }
                    to.write_format(f"{self.wide(w, ins.c + 4 + 4 * i)} * ")
                    self.push_operand(w, self.number(w, ins.b + 1 + i), &to)
                }
                to.write_format(f" <= {self.wide(w, ins.c)}")
            }
            Op.Simd => self.push_list(w, f"simd::{w.all.name(ins.b)}".to_string().as_str(), ins.c, &to),
            Op.Load => {
                to.push_str("simd_load(")
                self.push_operand(w, ins.b, &to)
                to.push_str(", ")
                self.push_operand(w, ins.c, &to)
                to.write_format(f"{sure})")
            }
            Op.Store => {
                to.push_str("simd_store(")
                self.push_place(w, ins.a, &to)
                to.push_str(", ")
                self.push_operand(w, ins.c, &to)
                to.push_str(", ")
                self.push_operand(w, ins.b, &to)
                to.write_format(f"{sure})")
            }
            Op.Select => {
                to.push_str("select(")
                self.push_operand(w, ins.b, &to)
                to.push_str(", ")
                self.push_operands(w, ins.c, 2, &to)
                to.push(')')
            }
            Op.Lanes => {
                to.push_str("lanes(")
                self.push_operand(w, ins.b, &to)
                to.push_str(", ")
                self.push_operand(w, self.number(w, ins.c), &to)
                to.write_format(f", {self.number(w, ins.c + 1)})")
            }
            Op.Address => self.push_at("&", w, ins.b, &to),
            Op.ExternGlobal => to.write_format(f"extern_global #{ins.b}"),
            Op.Box => self.push_call(w, "box", ins.b, &to),
            Op.Lend => {
                to.write_format(f"_{ins.a} = &borrow ")
                self.push_place(w, ins.b, &to)
            }
            Op.Drop => self.push_at("drop", w, ins.a, &to),
            Op.DropIf => {
                self.push_at("drop", w, ins.a, &to)
                to.push_str(" if ")
                self.push_place(w, ins.b, &to)
            }
            Op.Gone => self.push_at("gone", w, ins.a, &to),
            Op.Goto => to.write_format(f"goto -> bb{ins.a}"),
            Op.Switch => {
                to.push_str("switchInt(")
                self.push_operand(w, ins.a, &to)
                let (yes, no) = (if ins.flags & mir_types.COLD_TRUE != 0 { " [cold]" } else { "" }, if ins.flags & mir_types.COLD_FALSE != 0 { " [cold]" } else { "" })
                to.write_format(f") -> [true: bb{ins.b}{yes}, otherwise: bb{ins.c}{no}]")
            }
            Op.Choose => {
                let count = self.number(w, ins.c)
                to.push_str("switchInt(")
                self.push_place(w, ins.a, &to)
                to.push_str(") -> [")
                for i in 0..count {
                    if i + 1 < count {
                        let at = ins.c + 1 + 2 * count + 2 * i
                        to.write_format(f"{(self.number(w, at).to_u64() | self.number(w, at + 1).to_u64() << 32).wrapping_to_i64()}")
                    } else { to.push_str("otherwise") }
                    let cold = if self.number(w, ins.c + 1 + count + i) != 0 { " [cold]" } else { "" }
                    to.write_format(f": bb{self.number(w, ins.c + 1 + i)}{cold}")
                    if i + 1 < count { to.push_str(", ") }
                }
                to.push(']')
            }
            Op.Check => {
                self.push_call(w, "require", ins.a, &to)
                to.write_format(f" -> bb{ins.b}")
            }
            Op.Call => {
                self.push_function(w, ins.b, &to)
                self.push_args(w, ins.c, 1, &to)
            }
            Op.CallBuiltin => {
                to.write_format(f"builtin::{w.all.name(ins.b)}")
                self.push_args(w, ins.c, 3, &to)
            }
            Op.CallBoxed => {
                self.push_call(w, "boxed_fn", ins.b, &to)
                self.push_args(w, ins.c, 1, &to)
            }
            Op.Inside => {
                self.push_call(w, "inside", ins.b, &to)
                to.push('#')
                self.push_function(w, self.number(w, ins.c + 3), &to)
                to.push('(')
                self.push_operand(w, self.number(w, ins.c + 4), &to)
                to.write_format(f") -> bb{self.number(w, ins.c)}")
            }
            Op.Spawn => {
                to.push_str("spawn#")
                self.push_function(w, self.number(w, ins.c + 1), &to)
                to.push('(')
                self.push_maybe(w, ins.b, &to)
                if ins.b != NONE { to.push_str(", ") }
                self.push_operand(w, self.number(w, ins.c + 2), &to)
                to.write_format(f") -> bb{self.number(w, ins.c)}")
            }
            Op.ParFor => {
                to.push_str("par_for#")
                self.push_function(w, ins.b, &to)
                to.push('(')
                self.push_operand(w, self.number(w, ins.c + 2), &to)
                to.push_str("..")
                self.push_operand(w, self.number(w, ins.c + 3), &to)
                if self.number(w, ins.c + 4) != NONE {
                    to.push_str("; grain ")
                    self.push_operand(w, self.number(w, ins.c + 4), &to)
                }
                if self.number(w, ins.c + 6) > 0 { to.push_str("; ") }
                self.push_operands(w, ins.c + 7, self.number(w, ins.c + 6), &to)
                if self.number(w, ins.c + 5) != NONE {
                    to.push_str("; reduce ")
                    self.push_operand(w, self.number(w, ins.c + 5), &to)
                    to.push_str(" with ")
                    self.push_function(w, self.number(w, ins.c + 1), &to)
                }
                to.write_format(f") -> bb{self.number(w, ins.c)}")
            }
            Op.Return => to.push_str("return"),
            Op.Stop => {
                to.push_str("abort ")
                self.push_maybe(w, ins.a, &to)
            }
            _ => to.push_str("unreachable"),
        }
    }

    // Of a call, whose number of arguments stands `behind` the block that comes next.
    fn push_args(self, w: Whole, at: u32, behind: u32, inout to: String) {
        to.push('(')
        self.push_operands(w, at + behind + 1, self.number(w, at + behind), &to)
        to.write_format(f") -> bb{self.number(w, at)}")
    }

    fn push_call(self, w: Whole, name: Str, operand: u32, inout to: String) {
        to.write_format(f"{name}(")
        self.push_operand(w, operand, &to)
        to.push(')')
    }

    fn push_at(self, name: Str, w: Whole, place: u32, inout to: String) {
        to.write_format(f"{name}(")
        self.push_place(w, place, &to)
        to.push(')')
    }

    fn push_list(self, w: Whole, name: Str, at: u32, inout to: String) {
        to.write_format(f"{name}(")
        self.push_operands(w, at + 1, self.number(w, at), &to)
        to.push(')')
    }

    // An `i128` in 4 parts.
    fn wide(self, w: Whole, at: u32) -> i128 {
        var made = 0u128
        for i in 0..4u32 { made = made | self.number(w, at + i).to_u128() << (i * 32).to_u128() }
        made.wrapping_to_i128()
    }
}
