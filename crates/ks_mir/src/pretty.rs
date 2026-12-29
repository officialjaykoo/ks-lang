use std::fmt::{self, Write};

use ks_sema::{CastKind, Ty};
use ks_syntax::{BinOp, ParamConv, UnaryOp};

use crate::ir::*;

pub fn format_mir_module(mir: &MirModule) -> String {
    let mut out = String::new();
    for f in &mir.functions {
        format_mir_body(&mut out, f, &f.body, mir);
        out.push('\n');
    }
    out
}

pub fn format_mir_body(out: &mut String, f: &MirFn, body: &MirBody, mir: &MirModule) {
    if f.relaxed {
        let _ = writeln!(out, "@fast_math");
    }
    if f.is_cold {
        let _ = writeln!(out, "@cold");
    }
    let _ = write!(out, "fn {}(", body.name);
    for (i, &pid) in body.params.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        let decl = &body.locals[pid.0 as usize];
        let conv = match decl.conv {
            Some(ParamConv::Inout) => "inout ",
            Some(ParamConv::Sink) => "move ",
            _ => "",
        };
        let _ = write!(
            out,
            "{conv}_{}: {}",
            pid.0,
            decl.ty.display(&mir.structs, &mir.enums)
        );
    }
    let _ = writeln!(
        out,
        ") -> {} {{",
        body.ret_ty().display(&mir.structs, &mir.enums)
    );
    if !body.exclusive_lists.is_empty() {
        let names = body.exclusive_lists.iter().map(|l| match l.root.part {
            ListPart::Whole => format!("_{}", l.root.local.0),
            ListPart::Field(f) => format!("_{}.{f}", l.root.local.0),
            ListPart::SoaField(f) => format!("_{}[*].{f}", l.root.local.0),
        });
        let _ = writeln!(out, "    // separate lists: {}", names.collect::<Vec<_>>().join(", "));
    }

    for (i, p) in body.proofs.iter().enumerate() {
        let steps: Vec<String> = p.steps.iter().map(Step::to_string).collect();
        let _ = writeln!(out, "    // proof {i}: {} from {}", p.goal, steps.join(", "));
    }

    // Local declarations (excluding params, starting with _0 return place and locals/temps).
    let param_set: std::collections::HashSet<u32> = body.params.iter().map(|p| p.0).collect();
    for (i, decl) in body.locals.iter().enumerate() {
        let id = i as u32;
        if param_set.contains(&id) {
            continue;
        }
        let mut_kw = if decl.mutable { "var " } else { "let " };
        let name_comment = decl
            .name
            .as_deref()
            .map(|n| format!(" // {n}"))
            .unwrap_or_default();
        let _ = writeln!(
            out,
            "    {mut_kw}_{id}: {}{name_comment}",
            decl.ty.display(&mir.structs, &mir.enums)
        );
    }

    for (bi, bb) in body.blocks.iter().enumerate() {
        let tag = if bb.is_cleanup { " (cleanup)" } else { "" };
        let _ = writeln!(out, "    bb{bi}{tag}: {{");
        for stmt in &bb.statements {
            out.push_str("        ");
            format_stmt(out, stmt, mir);
            out.push('\n');
        }
        out.push_str("        ");
        match &bb.terminator {
            Some(t) => format_terminator(out, t, mir),
            None => out.push_str("<missing terminator>"),
        }
        out.push_str("\n    }\n");
    }
    out.push_str("}\n");
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Why::Proof(i) => write!(f, "proof {i}"),
            Why::SameIndex => f.write_str("same index"),
            Why::Unsafe => f.write_str("unsafe"),
            Why::Positive => f.write_str("positive"),
        }
    }
}

impl fmt::Display for Container {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "_{}", self.local.0)?;
        self.fields.iter().try_for_each(|(Part::Field(x) | Part::Tuple(x))| write!(f, ".{x}"))
    }
}

impl fmt::Display for Fact {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, (term, factor)) in self.terms.iter().enumerate() {
            f.write_str(match (i, *factor < 0) {
                (0, false) => "",
                (0, true) => "-",
                (_, false) => " + ",
                (_, true) => " - ",
            })?;
            if factor.abs() != 1 {
                write!(f, "{} * ", factor.abs())?;
            }
            match term {
                Term::Product(a, b) => write!(f, "_{} * _{}", a.0, b.0)?,
                Term::Local(id) | Term::Signed(id) => write!(f, "_{}", id.0)?,
                Term::IsZero(id) => write!(f, "zero(_{})", id.0)?,
                Term::Len(c) => write!(f, "len({c})")?,
                Term::Field(c) => write!(f, "{c}")?,
            }
        }
        write!(f, " <= {}", self.max)
    }
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.times != 1 {
            write!(f, "{} * ", self.times)?;
        }
        write!(f, "({}) by ", self.fact)?;
        let list = |steps: &[Step]| steps.iter().map(Step::to_string).collect::<Vec<_>>().join(", ");
        match &self.source {
            Source::Branch(b) => write!(f, "branch in bb{}", b.0),
            Source::Assert(b) => write!(f, "assert in bb{}", b.0),
            Source::Assign(b) => write!(f, "assignment in bb{}", b.0),
            Source::Requires => f.write_str("requires"),
            Source::Outside => f.write_str("what holds around the loop"),
            Source::Constant => f.write_str("constant"),
            Source::NonNegative => f.write_str("usize"),
            Source::Nest(n) => write!(f, "nest {n}"),
            Source::Times(by, fact) => write!(f, "_{} * ({fact})", by.0),
            Source::Largest => f.write_str("usize"),
            Source::Computed(b, steps) if steps.is_empty() => write!(f, "arithmetic in bb{}", b.0),
            Source::Computed(b, steps) => write!(f, "arithmetic in bb{} without overflow [{}]", b.0, list(steps)),
            Source::Index(b) => write!(f, "index in bb{}", b.0),
            Source::Sign(steps) => write!(f, "sign [{}]", list(steps)),
            Source::Sum(steps) => write!(f, "[{}]", list(steps)),
        }
    }
}

fn format_place(out: &mut String, p: &Place) {
    let _ = write!(out, "_{}", p.local.0);
    for elem in &p.projection {
        match elem {
            PlaceElem::Field(i) => {
                let _ = write!(out, ".{i}");
            }
            PlaceElem::TupleIndex(i) => {
                let _ = write!(out, ".{i}");
            }
            PlaceElem::Index(idx) => {
                let _ = write!(out, "[_{}]", idx.0);
            }
            PlaceElem::IndexUnchecked(idx, why) => {
                let _ = write!(out, "[unchecked _{}: {why}]", idx.0);
            }
            PlaceElem::SoaField(i) => {
                let _ = write!(out, ".@soa.{i}");
            }
            PlaceElem::Deref => out.push_str(".*"),
            PlaceElem::DerefCapture => out.push_str(".*cap"),
            PlaceElem::Downcast(v) => {
                let _ = write!(out, " as variant#{v}");
            }
        }
    }
}

fn format_const(out: &mut String, c: &MirConst, mir: &MirModule) {
    match c {
        MirConst::Int { val, ty } => {
            let _ = write!(out, "const {val}_{}", ty.display(&mir.structs, &mir.enums));
        }
        MirConst::UInt { val, ty } => {
            let _ = write!(out, "const {val}_{}", ty.display(&mir.structs, &mir.enums));
        }
        MirConst::Float { bits, ty } => {
            let f = if *ty == Ty::F32 {
                f32::from_bits(*bits as u32) as f64
            } else {
                f64::from_bits(*bits)
            };
            let _ = write!(out, "const {f}_{}", ty.display(&mir.structs, &mir.enums));
        }
        MirConst::Bool(b) => {
            let _ = write!(out, "const {b}");
        }
        MirConst::Char(ch) => {
            let _ = write!(out, "const char({ch})");
        }
        MirConst::Str(s) => {
            let _ = write!(out, "const {s:?}");
        }
        MirConst::Unit => out.push_str("const ()"),
        MirConst::Aggregate { kind: AggregateKind::Enum { variant_idx, .. }, .. } => {
            let _ = write!(out, "const variant {variant_idx}");
        }
        MirConst::Aggregate { parts, .. } => {
            out.push_str("const {");
            for (i, part) in parts.iter().enumerate() {
                out.push_str(if i == 0 { " " } else { ", " });
                format_const(out, part, mir);
            }
            out.push_str(" }");
        }
        MirConst::FnItem(id) => {
            let _ = write!(out, "const fn#{id}");
        }
        MirConst::CFnPtr(id) => {
            let _ = write!(out, "const cfn#{id}");
        }
    }
}

fn format_operand(out: &mut String, op: &Operand, mir: &MirModule) {
    match op {
        Operand::Copy(p) => {
            out.push_str("copy ");
            format_place(out, p);
        }
        Operand::Move(p) => {
            out.push_str("move ");
            format_place(out, p);
        }
        Operand::Const(c) => format_const(out, c, mir),
    }
}

pub(crate) fn binop_str(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
    }
}

fn unop_str(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Neg => "-",
        UnaryOp::Not => "!",
    }
}

fn format_stmt(out: &mut String, stmt: &Statement, mir: &MirModule) {
    match &stmt.kind {
        StatementKind::Assign(dst, rv) => {
            format_place(out, dst);
            out.push_str(" = ");
            match rv {
                Rvalue::Use(op) => format_operand(out, op, mir),
                Rvalue::BinaryOp {
                    op,
                    lhs,
                    rhs,
                    relaxed,
                    nonzero,
                } => {
                    if *relaxed {
                        out.push_str("@fast_math ");
                    }
                    let _ = write!(out, "{} (", binop_str(*op));
                    format_operand(out, lhs, mir);
                    out.push_str(", ");
                    format_operand(out, rhs, mir);
                    out.push(')');
                    if let Some(why) = nonzero {
                        let _ = write!(out, " unchecked({why})");
                    }
                }
                Rvalue::UnaryOp {
                    op,
                    operand,
                    relaxed,
                } => {
                    if *relaxed {
                        out.push_str("@fast_math ");
                    }
                    let _ = write!(out, "{}(", unop_str(*op));
                    format_operand(out, operand, mir);
                    out.push(')');
                }
                Rvalue::Cast { kind, operand, to } => {
                    let k = match kind {
                        CastKind::Normal => "as",
                        CastKind::Wrapping => "wrapping_as",
                        CastKind::Truncated => "truncated_as",
                    };
                    format_operand(out, operand, mir);
                    let _ = write!(out, " {k} {}", to.display(&mir.structs, &mir.enums));
                }
                Rvalue::TryCast { operand, to, .. } => {
                    format_operand(out, operand, mir);
                    let _ = write!(out, " try_as {}", to.display(&mir.structs, &mir.enums));
                }
                Rvalue::Ref { place, mutable } => {
                    out.push_str(if *mutable { "&inout " } else { "&" });
                    format_place(out, place);
                }
                Rvalue::Aggregate { kind, operands } => {
                    let _ = write!(out, "{kind:?}(");
                    for (i, op) in operands.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        format_operand(out, op, mir);
                    }
                    out.push(')');
                }
                Rvalue::Repeat { operand, len } => {
                    out.push('[');
                    format_operand(out, operand, mir);
                    let _ = write!(out, "; {len}]");
                }
                Rvalue::Slice { base, start, end, unchecked } => {
                    match base {
                        MirSliceBase::Place(p) => format_place(out, p),
                        MirSliceBase::Operand(op) => format_operand(out, op, mir),
                    }
                    out.push('[');
                    if let Some(s) = start {
                        format_operand(out, s, mir);
                    }
                    out.push_str("..");
                    if let Some(e) = end {
                        format_operand(out, e, mir);
                    }
                    if let Some(why) = unchecked {
                        let _ = write!(out, "; unchecked: {why}");
                    }
                    out.push(']');
                }
                Rvalue::Discriminant(p) => {
                    out.push_str("discriminant(");
                    format_place(out, p);
                    out.push(')');
                }
                Rvalue::BoxClosure { closure_id, env } => {
                    let _ = write!(out, "box_closure#{closure_id}(");
                    format_operand(out, env, mir);
                    out.push(')');
                }
                Rvalue::SimdOp { op, args, relaxed } => {
                    if *relaxed {
                        out.push_str("@fast_math ");
                    }
                    let _ = write!(out, "simd::{op:?}(");
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            out.push_str(", ");
                        }
                        format_operand(out, a, mir);
                    }
                    out.push(')');
                }
                Rvalue::SimdLoad { src, idx, unchecked, len, align, .. } => {
                    let _ = write!(out, "simd_load#{len}(");
                    match src {
                        MirSliceBase::Place(p) => format_place(out, p),
                        MirSliceBase::Operand(op) => format_operand(out, op, mir),
                    }
                    out.push_str(", ");
                    format_operand(out, idx, mir);
                    if let Some(why) = unchecked {
                        let _ = write!(out, "; unchecked: {why}");
                    }
                    let _ = write!(out, "; align {align})");
                }
                Rvalue::CheckedU64Op { op, lhs, rhs } => {
                    let _ = write!(out, "checked_u64::{op:?}(");
                    format_operand(out, lhs, mir);
                    out.push_str(", ");
                    format_operand(out, rhs, mir);
                    out.push(')');
                }
                Rvalue::Select { cond, on_true, on_false } => {
                    out.push_str("select(");
                    format_operand(out, cond, mir);
                    out.push_str(", ");
                    format_operand(out, on_true, mir);
                    out.push_str(", ");
                    format_operand(out, on_false, mir);
                    out.push(')');
                }
                Rvalue::AtMost { terms, max } => {
                    for (i, (op, factor)) in terms.iter().enumerate() {
                        let _ = write!(out, "{}{factor} * ", if i > 0 { " + " } else { "" });
                        format_operand(out, op, mir);
                    }
                    let _ = write!(out, " <= {max}");
                }
                Rvalue::ContainerLen(p) => {
                    out.push_str("len(");
                    format_place(out, p);
                    out.push(')');
                }
            }
        }
        StatementKind::BindBorrow { local, place } => {
            let _ = write!(out, "_{} = &borrow ", local.0);
            format_place(out, place);
        }
        StatementKind::SimdStore { vec, dst, idx, unchecked, len, align, .. } => {
            let _ = write!(out, "simd_store#{len}(");
            format_place(out, dst);
            out.push_str(", ");
            format_operand(out, idx, mir);
            out.push_str(", ");
            format_operand(out, vec, mir);
            if let Some(why) = unchecked {
                let _ = write!(out, "; unchecked: {why}");
            }
            let _ = write!(out, "; align {align})");
        }
        StatementKind::StorageLive(l) => {
            let _ = write!(out, "StorageLive(_{})", l.0);
        }
        StatementKind::StorageDead(l) => {
            let _ = write!(out, "StorageDead(_{})", l.0);
        }
        StatementKind::SetDiscriminant { place, variant_idx } => {
            out.push_str("discriminant(");
            format_place(out, place);
            let _ = write!(out, ") = {variant_idx}");
        }
        StatementKind::Nop => out.push_str("nop"),
    }
}

fn format_terminator(out: &mut String, term: &Terminator, mir: &MirModule) {
    match &term.kind {
        TerminatorKind::Goto { target } => {
            let _ = write!(out, "goto -> bb{}", target.0);
        }
        TerminatorKind::SwitchInt {
            discr,
            targets,
            otherwise,
            cold_targets,
        } => {
            out.push_str("switchInt(");
            format_operand(out, discr, mir);
            out.push_str(") -> [");
            for (v, t) in targets {
                let cold = if cold_targets.contains(t) { " [cold]" } else { "" };
                let _ = write!(out, "{v}: bb{}{cold}, ", t.0);
            }
            let cold_ow = if cold_targets.contains(otherwise) {
                " [cold]"
            } else {
                ""
            };
            let _ = write!(out, "otherwise: bb{}{cold_ow}]", otherwise.0);
        }
        TerminatorKind::Call {
            callee,
            args,
            destination,
            target,
            relaxed,
        } => {
            if let Some(dst) = destination {
                format_place(out, dst);
                out.push_str(" = ");
            }
            if *relaxed {
                out.push_str("@fast_math ");
            }
            match callee {
                MirCallee::Fn(id) => {
                    let name = mir
                        .functions
                        .get(*id)
                        .map(|f| f.name.as_str())
                        .unwrap_or("<fn>");
                    let _ = write!(out, "{name}(");
                }
                MirCallee::ExternFn(id) => {
                    let name = mir
                        .extern_fns
                        .get(*id)
                        .map(|f| f.name.as_str())
                        .unwrap_or("<extern>");
                    let _ = write!(out, "extern {name}(");
                }
                MirCallee::Builtin(b) => {
                    let _ = write!(out, "builtin::{b:?}(");
                }
                MirCallee::BoxedFn(op) => {
                    out.push_str("boxed_fn(");
                    format_operand(out, op, mir);
                    out.push_str(")(");
                }
                MirCallee::MutElemAccess {
                    guard,
                    closure_id,
                    env,
                } => {
                    let _ = write!(out, "mut_elem_access#{closure_id}(");
                    format_operand(out, guard, mir);
                    out.push_str(", ");
                    format_operand(out, env, mir);
                    out.push_str("; ");
                }
                MirCallee::RcAccess {
                    rc,
                    closure_id,
                    env,
                    ..
                } => {
                    let _ = write!(out, "rc_access#{closure_id}(");
                    match rc {
                        MirRcTarget::Operand(op) => format_operand(out, op, mir),
                        MirRcTarget::Place(p) => format_place(out, p),
                    }
                    out.push_str(", ");
                    format_operand(out, env, mir);
                    out.push_str("; ");
                }
                MirCallee::AddrAccess {
                    addr,
                    closure_id,
                    env,
                    ..
                } => {
                    let _ = write!(out, "addr_access#{closure_id}(");
                    format_operand(out, addr, mir);
                    out.push_str(", ");
                    format_operand(out, env, mir);
                    out.push_str("; ");
                }
                MirCallee::ThreadSpawn {
                    closure_id, env, ..
                } => {
                    let _ = write!(out, "thread_spawn#{closure_id}(");
                    format_operand(out, env, mir);
                    out.push_str("; ");
                }
                MirCallee::ScopeSpawn {
                    scope,
                    closure_id,
                    env,
                    ..
                } => {
                    let _ = write!(out, "scope_spawn#{closure_id}(");
                    format_place(out, scope);
                    out.push_str(", ");
                    format_operand(out, env, mir);
                    out.push_str("; ");
                }
                MirCallee::TaskGroupSpawn {
                    group,
                    closure_id,
                    env,
                } => {
                    let _ = write!(out, "task_group_spawn#{closure_id}(");
                    format_operand(out, group, mir);
                    out.push_str(", ");
                    format_operand(out, env, mir);
                    out.push_str("; ");
                }
                MirCallee::ParFor { start, end, grain, env_fields, kernel_fn_id, reduce, .. } => {
                    let _ = write!(out, "par_for#fn{kernel_fn_id}(");
                    format_operand(out, start, mir);
                    out.push_str("..");
                    format_operand(out, end, mir);
                    out.push_str("; grain ");
                    format_operand(out, grain, mir);
                    for op in env_fields {
                        out.push_str(", ");
                        format_operand(out, op, mir);
                    }
                    if let Some(r) = reduce {
                        out.push_str("; reduce ");
                        format_operand(out, &r.init, mir);
                        let _ = write!(out, " with fn{}", r.combine_fn_id);
                    }
                }
            }
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                match a {
                    MirArg::Operand(op) => format_operand(out, op, mir),
                    MirArg::Inout(p) => {
                        out.push_str("&inout ");
                        format_place(out, p);
                    }
                }
            }
            match target {
                Some(t) => {
                    let _ = write!(out, ") -> bb{}", t.0);
                }
                None => out.push_str(") -> diverge"),
            }
        }
        TerminatorKind::Drop { place, target } => {
            out.push_str("drop(");
            format_place(out, place);
            let _ = write!(out, ") -> bb{}", target.0);
        }
        TerminatorKind::Return => out.push_str("return"),
        TerminatorKind::Unreachable => out.push_str("unreachable"),
        TerminatorKind::Abort(reason) => {
            let _ = write!(out, "abort {reason:?}");
        }
    }
}
