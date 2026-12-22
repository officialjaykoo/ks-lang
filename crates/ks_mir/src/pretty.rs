use std::fmt::Write;

use ks_sema::{CastKind, HirModule, Ty};
use ks_syntax::{BinOp, ParamConv, UnaryOp};

use crate::ir::*;

pub fn format_mir_module(mir: &MirModule, hir: &HirModule) -> String {
    let mut out = String::new();
    for f in &mir.functions {
        match &f.body {
            MirFnBody::Mir(body) => {
                format_mir_body(&mut out, body, hir);
                out.push('\n');
            }
            MirFnBody::Unlowered { reason } => {
                let _ = writeln!(out, "// fn {} [unlowered: {}]\n", f.name, reason);
            }
        }
    }
    out
}

pub fn format_mir_body(out: &mut String, body: &MirBody, hir: &HirModule) {
    if body.relaxed {
        let _ = writeln!(out, "@fast_math");
    }
    if body.is_cold {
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
            decl.ty.display(&hir.structs, &hir.enums)
        );
    }
    let _ = writeln!(
        out,
        ") -> {} {{",
        body.ret_ty().display(&hir.structs, &hir.enums)
    );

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
            decl.ty.display(&hir.structs, &hir.enums)
        );
    }

    for (bi, bb) in body.blocks.iter().enumerate() {
        let tag = if bb.is_cleanup { " (cleanup)" } else { "" };
        let _ = writeln!(out, "    bb{bi}{tag}: {{");
        for stmt in &bb.statements {
            out.push_str("        ");
            format_stmt(out, stmt, hir);
            out.push('\n');
        }
        out.push_str("        ");
        match &bb.terminator {
            Some(t) => format_terminator(out, t, hir),
            None => out.push_str("<missing terminator>"),
        }
        out.push_str("\n    }\n");
    }
    out.push_str("}\n");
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
            PlaceElem::IndexUnchecked(idx) => {
                let _ = write!(out, "[unchecked _{}]", idx.0);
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

fn format_const(out: &mut String, c: &MirConst, hir: &HirModule) {
    match c {
        MirConst::Int { val, ty } => {
            let _ = write!(out, "const {val}_{}", ty.display(&hir.structs, &hir.enums));
        }
        MirConst::UInt { val, ty } => {
            let _ = write!(out, "const {val}_{}", ty.display(&hir.structs, &hir.enums));
        }
        MirConst::Float { bits, ty } => {
            let f = if *ty == Ty::F32 {
                f32::from_bits(*bits as u32) as f64
            } else {
                f64::from_bits(*bits)
            };
            let _ = write!(out, "const {f}_{}", ty.display(&hir.structs, &hir.enums));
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
        MirConst::Aggregate { parts, .. } => {
            out.push_str("const {");
            for (i, part) in parts.iter().enumerate() {
                out.push_str(if i == 0 { " " } else { ", " });
                format_const(out, part, hir);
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

fn format_operand(out: &mut String, op: &Operand, hir: &HirModule) {
    match op {
        Operand::Copy(p) => {
            out.push_str("copy ");
            format_place(out, p);
        }
        Operand::Move(p) => {
            out.push_str("move ");
            format_place(out, p);
        }
        Operand::Const(c) => format_const(out, c, hir),
    }
}

fn binop_str(op: BinOp) -> &'static str {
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

fn format_stmt(out: &mut String, stmt: &Statement, hir: &HirModule) {
    match &stmt.kind {
        StatementKind::Assign(dst, rv) => {
            format_place(out, dst);
            out.push_str(" = ");
            match rv {
                Rvalue::Use(op) => format_operand(out, op, hir),
                Rvalue::BinaryOp {
                    op,
                    lhs,
                    rhs,
                    relaxed,
                } => {
                    if *relaxed {
                        out.push_str("@fast_math ");
                    }
                    let _ = write!(out, "{} (", binop_str(*op));
                    format_operand(out, lhs, hir);
                    out.push_str(", ");
                    format_operand(out, rhs, hir);
                    out.push(')');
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
                    format_operand(out, operand, hir);
                    out.push(')');
                }
                Rvalue::Cast { kind, operand, to } => {
                    let k = match kind {
                        CastKind::Normal => "as",
                        CastKind::Wrapping => "wrapping_as",
                        CastKind::Truncated => "truncated_as",
                    };
                    format_operand(out, operand, hir);
                    let _ = write!(out, " {k} {}", to.display(&hir.structs, &hir.enums));
                }
                Rvalue::TryCast { operand, to, .. } => {
                    format_operand(out, operand, hir);
                    let _ = write!(out, " try_as {}", to.display(&hir.structs, &hir.enums));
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
                        format_operand(out, op, hir);
                    }
                    out.push(')');
                }
                Rvalue::Repeat { operand, len } => {
                    out.push('[');
                    format_operand(out, operand, hir);
                    let _ = write!(out, "; {len}]");
                }
                Rvalue::Slice { base, start, end } => {
                    match base {
                        MirSliceBase::Place(p) => format_place(out, p),
                        MirSliceBase::Operand(op) => format_operand(out, op, hir),
                    }
                    out.push('[');
                    if let Some(s) = start {
                        format_operand(out, s, hir);
                    }
                    out.push_str("..");
                    if let Some(e) = end {
                        format_operand(out, e, hir);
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
                    format_operand(out, env, hir);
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
                        format_operand(out, a, hir);
                    }
                    out.push(')');
                }
                Rvalue::SimdLoad { src, idx, unchecked, len, .. } => {
                    let tag = if *unchecked { "simd_load_unchecked" } else { "simd_load" };
                    let _ = write!(out, "{tag}#{len}(");
                    match src {
                        MirSliceBase::Place(p) => format_place(out, p),
                        MirSliceBase::Operand(op) => format_operand(out, op, hir),
                    }
                    out.push_str(", ");
                    format_operand(out, idx, hir);
                    out.push(')');
                }
                Rvalue::CheckedU64Op { op, lhs, rhs } => {
                    let _ = write!(out, "checked_u64::{op:?}(");
                    format_operand(out, lhs, hir);
                    out.push_str(", ");
                    format_operand(out, rhs, hir);
                    out.push(')');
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
        StatementKind::SimdStore { vec, dst, idx, unchecked, len, .. } => {
            let tag = if *unchecked { "simd_store_unchecked" } else { "simd_store" };
            let _ = write!(out, "{tag}#{len}(");
            format_place(out, dst);
            out.push_str(", ");
            format_operand(out, idx, hir);
            out.push_str(", ");
            format_operand(out, vec, hir);
            out.push(')');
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

fn format_terminator(out: &mut String, term: &Terminator, hir: &HirModule) {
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
            format_operand(out, discr, hir);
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
                    let name = hir
                        .functions
                        .get(*id)
                        .map(|f| f.name.as_str())
                        .unwrap_or("<fn>");
                    let _ = write!(out, "{name}(");
                }
                MirCallee::ExternFn(id) => {
                    let name = hir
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
                    format_operand(out, op, hir);
                    out.push_str(")(");
                }
                MirCallee::MutElemAccess {
                    guard,
                    closure_id,
                    env,
                } => {
                    let _ = write!(out, "mut_elem_access#{closure_id}(");
                    format_operand(out, guard, hir);
                    out.push_str(", ");
                    format_operand(out, env, hir);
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
                        MirRcTarget::Operand(op) => format_operand(out, op, hir),
                        MirRcTarget::Place(p) => format_place(out, p),
                    }
                    out.push_str(", ");
                    format_operand(out, env, hir);
                    out.push_str("; ");
                }
                MirCallee::AddrAccess {
                    addr,
                    closure_id,
                    env,
                    ..
                } => {
                    let _ = write!(out, "addr_access#{closure_id}(");
                    format_operand(out, addr, hir);
                    out.push_str(", ");
                    format_operand(out, env, hir);
                    out.push_str("; ");
                }
                MirCallee::ThreadSpawn {
                    closure_id, env, ..
                } => {
                    let _ = write!(out, "thread_spawn#{closure_id}(");
                    format_operand(out, env, hir);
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
                    format_operand(out, env, hir);
                    out.push_str("; ");
                }
                MirCallee::TaskGroupSpawn {
                    group,
                    closure_id,
                    env,
                } => {
                    let _ = write!(out, "task_group_spawn#{closure_id}(");
                    format_operand(out, group, hir);
                    out.push_str(", ");
                    format_operand(out, env, hir);
                    out.push_str("; ");
                }
                MirCallee::ParFor { start, end, kernel_fn_id, .. } => {
                    let _ = write!(out, "par_for#fn{kernel_fn_id}(");
                    format_operand(out, start, hir);
                    out.push_str("..");
                    format_operand(out, end, hir);
                    out.push_str("; ");
                }
                MirCallee::VectorFor { vf_index, var_local, start, end, width } => {
                    let _ = write!(out, "vector_for#{vf_index}[w={width}](_{} in ", var_local.0);
                    format_operand(out, start, hir);
                    out.push_str("..");
                    format_operand(out, end, hir);
                    out.push_str("; ");
                }
            }
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                match a {
                    MirArg::Operand(op) => format_operand(out, op, hir),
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
        TerminatorKind::Abort => out.push_str("abort"),
    }
}
