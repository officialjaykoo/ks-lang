use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, PointerValue};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_sema::{
    Builtin, HirArg, HirCallee, HirExpr, HirExprKind, HirPlace, HirPlaceKind, Ty,
};
use ks_syntax::{BinOp, UnaryOp};

use crate::CodegenError;

use super::control::is_index_proven_in_bounds;
use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn lower_place_ptr(
        &mut self,
        place: &HirPlace,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        match &place.kind {
            HirPlaceKind::Local(id) => Ok(self.locals[*id]),
            HirPlaceKind::Field { base, field_idx } => {
                let base_ptr = self.lower_place_ptr(base)?;
                let Ty::Struct(sid) = base.ty else {
                    unreachable!();
                };
                self.builder
                    .build_struct_gep(self.struct_types[sid], base_ptr, *field_idx as u32, "field")
                    .map_err(b_err)
            }
            HirPlaceKind::TupleIndex { base, index } => {
                let base_ptr = self.lower_place_ptr(base)?;
                let tup_ty = self.lower_ty(&base.ty).into_struct_type();
                self.builder
                    .build_struct_gep(tup_ty, base_ptr, *index as u32, "tup")
                    .map_err(b_err)
            }
            HirPlaceKind::Index { base, index } => {
                let base_ptr = self.lower_place_ptr(base)?;
                let Ty::Array { len, .. } = base.ty else {
                    unreachable!();
                };
                let arr_ty = self.lower_ty(&base.ty);
                let idx_val = self.lower_expr(index)?.unwrap().into_int_value();

                // SPEC §7: emit a bounds check (panic=abort) unless statically proven in range.
                if !is_index_proven_in_bounds(index, len, &self.loop_upper_bounds) {
                    let i64_t = self.ctx.i64_type();
                    let in_bounds = self
                        .builder
                        .build_int_compare(
                            IntPredicate::ULT,
                            idx_val,
                            i64_t.const_int(len as u64, false),
                            "in_bounds",
                        )
                        .map_err(b_err)?;
                    let fn_val = self.current_fn();
                    let ok_bb = self.ctx.append_basic_block(fn_val, "idx.ok");
                    let oob_bb = self.ctx.append_basic_block(fn_val, "idx.oob");
                    self.builder
                        .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(oob_bb);
                    self.builder
                        .build_call(self.llvm_trap, &[], "")
                        .map_err(b_err)?;
                    self.builder.build_unreachable().map_err(b_err)?;

                    self.builder.position_at_end(ok_bb);
                }

                let zero = self.ctx.i64_type().const_zero();
                unsafe {
                    self.builder
                        .build_in_bounds_gep(arr_ty, base_ptr, &[zero, idx_val], "elem")
                        .map_err(b_err)
                }
            }
        }
    }

    pub(super) fn lower_expr_into(
        &mut self,
        expr: &HirExpr,
        dst: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match &expr.kind {
            HirExprKind::StructLit { struct_id, fields } => {
                let sty = self.struct_types[*struct_id];
                for (i, f) in fields.iter().enumerate() {
                    let fptr = self
                        .builder
                        .build_struct_gep(sty, dst, i as u32, "f")
                        .map_err(b_err)?;
                    self.lower_expr_into(f, fptr)?;
                }
                Ok(())
            }
            HirExprKind::EnumLit {
                enum_id,
                variant_idx,
                fields,
            } => self.lower_enum_lit_into(*enum_id, *variant_idx, fields, dst),
            HirExprKind::TupleLit(elems) => {
                let tup_ty = self.lower_ty(&expr.ty).into_struct_type();
                for (i, e) in elems.iter().enumerate() {
                    let eptr = self
                        .builder
                        .build_struct_gep(tup_ty, dst, i as u32, "t")
                        .map_err(b_err)?;
                    self.lower_expr_into(e, eptr)?;
                }
                Ok(())
            }
            HirExprKind::ArrayLit(elems) => {
                let arr_ty = self.lower_ty(&expr.ty);
                let zero = self.ctx.i64_type().const_zero();
                for (i, e) in elems.iter().enumerate() {
                    let idx = self.ctx.i64_type().const_int(i as u64, false);
                    let eptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(arr_ty, dst, &[zero, idx], "e")
                            .map_err(b_err)?
                    };
                    self.lower_expr_into(e, eptr)?;
                }
                Ok(())
            }
            HirExprKind::ArrayFilled { value, len } => {
                let val = self.lower_expr(value)?.unwrap();
                let arr_ty = self.lower_ty(&expr.ty);
                let i64_t = self.ctx.i64_type();
                let idx_ptr = self.build_entry_alloca(i64_t.into(), "fill.i")?;
                self.builder
                    .build_store(idx_ptr, i64_t.const_zero())
                    .map_err(b_err)?;

                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "fill.hdr");
                let body = self.ctx.append_basic_block(fn_val, "fill.body");
                let exit = self.ctx.append_basic_block(fn_val, "fill.exit");

                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;
                self.builder.position_at_end(hdr);
                let cur = self
                    .builder
                    .build_load(i64_t, idx_ptr, "fi")
                    .map_err(b_err)?
                    .into_int_value();
                let cond = self
                    .builder
                    .build_int_compare(
                        IntPredicate::ULT,
                        cur,
                        i64_t.const_int(*len as u64, false),
                        "fcond",
                    )
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(cond, body, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body);
                let eptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(arr_ty, dst, &[i64_t.const_zero(), cur], "fe")
                        .map_err(b_err)?
                };
                self.builder.build_store(eptr, val).map_err(b_err)?;
                let next = self
                    .builder
                    .build_int_add(cur, i64_t.const_int(1, false), "fi.next")
                    .map_err(b_err)?;
                self.builder.build_store(idx_ptr, next).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(hdr)
                    .map_err(b_err)?;

                self.builder.position_at_end(exit);
                Ok(())
            }
            _ => {
                if let Some(v) = self.lower_expr(expr)?
                    && expr.ty != Ty::Unit
                {
                    self.builder.build_store(dst, v).map_err(b_err)?;
                }
                Ok(())
            }
        }
    }

    pub(super) fn lower_expr(
        &mut self,
        expr: &HirExpr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => {
                Ok(Some(self.ctx.i64_type().const_int(*v as u64, true).into()))
            }
            HirExprKind::U8Lit(v) => {
                Ok(Some(self.ctx.i8_type().const_int(*v as u64, false).into()))
            }
            HirExprKind::UsizeLit(v) => Ok(Some(self.ctx.i64_type().const_int(*v, false).into())),
            HirExprKind::FloatLit(v) => Ok(Some(self.ctx.f64_type().const_float(*v).into())),
            HirExprKind::BoolLit(v) => Ok(Some(
                self.ctx.bool_type().const_int(*v as u64, false).into(),
            )),
            HirExprKind::StrLit(s) => {
                let g = self
                    .builder
                    .build_global_string_ptr(s, "str")
                    .map_err(b_err)?;
                Ok(Some(g.as_pointer_value().into()))
            }
            HirExprKind::UnitLit => Ok(None),
            HirExprKind::Place(p) => {
                let ptr = self.lower_place_ptr(p)?;
                let ty = self.lower_ty(&p.ty);
                let val = self.builder.build_load(ty, ptr, "ld").map_err(b_err)?;
                Ok(Some(val))
            }
            HirExprKind::StructLit { .. }
            | HirExprKind::EnumLit { .. }
            | HirExprKind::TupleLit(_)
            | HirExprKind::ArrayLit(_)
            | HirExprKind::ArrayFilled { .. } => {
                let ty = self.lower_ty(&expr.ty);
                let tmp = self.build_entry_alloca(ty, "lit")?;
                self.lower_expr_into(expr, tmp)?;
                let val = self.builder.build_load(ty, tmp, "lit.val").map_err(b_err)?;
                Ok(Some(val))
            }
            HirExprKind::TupleIndex { base, index } => {
                let base_ty = self.lower_ty(&base.ty).into_struct_type();
                let tmp = self.build_entry_alloca(base_ty.into(), "tup.tmp")?;
                self.lower_expr_into(base, tmp)?;
                let eptr = self
                    .builder
                    .build_struct_gep(base_ty, tmp, *index as u32, "tup.e")
                    .map_err(b_err)?;
                let ety = self.lower_ty(&expr.ty);
                let val = self.builder.build_load(ety, eptr, "tup.val").map_err(b_err)?;
                Ok(Some(val))
            }
            HirExprKind::Try {
                expr: inner,
                ok_variant,
                err_variant,
                ret_enum_id,
                is_result,
            } => self.lower_try(&expr.ty, inner, *ok_variant, *err_variant, *ret_enum_id, *is_result),
            HirExprKind::Cast { expr: inner, to } => self.lower_cast(inner, to),
            HirExprKind::Unary { op, expr: inner } => {
                let v = self.lower_expr(inner)?.unwrap();
                match op {
                    UnaryOp::Neg => match inner.ty {
                        Ty::F64 => Ok(Some(
                            self.builder
                                .build_float_neg(v.into_float_value(), "fneg")
                                .map_err(b_err)?
                                .into(),
                        )),
                        Ty::I64 => Ok(Some(
                            self.builder
                                .build_int_neg(v.into_int_value(), "ineg")
                                .map_err(b_err)?
                                .into(),
                        )),
                        _ => unreachable!(),
                    },
                    UnaryOp::Not => Ok(Some(
                        self.builder
                            .build_not(v.into_int_value(), "not")
                            .map_err(b_err)?
                            .into(),
                    )),
                }
            }
            HirExprKind::Binary { op, lhs, rhs } => self.lower_binary(*op, lhs, rhs),
            HirExprKind::Call { callee, args } => self.lower_call(callee, args),
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.lower_if(&expr.ty, cond, then_block, else_branch.as_deref()),
            HirExprKind::Match { scrutinee, arms } => self.lower_match(&expr.ty, scrutinee, arms),
            HirExprKind::Block(b) => self.lower_block(b),
            HirExprKind::Return(val) => {
                match val {
                    Some(e) => {
                        let v = self.lower_expr(e)?;
                        if let Some(bv) = v {
                            self.builder.build_return(Some(&bv)).map_err(b_err)?;
                        } else {
                            self.builder.build_return(None).map_err(b_err)?;
                        }
                    }
                    None => {
                        self.builder.build_return(None).map_err(b_err)?;
                    }
                }
                Ok(None)
            }
            HirExprKind::Break => {
                let (_, exit) = *self.loop_stack.last().expect("break outside loop");
                self.builder
                    .build_unconditional_branch(exit)
                    .map_err(b_err)?;
                Ok(None)
            }
            HirExprKind::Continue => {
                let (cont, _) = *self.loop_stack.last().expect("continue outside loop");
                self.builder
                    .build_unconditional_branch(cont)
                    .map_err(b_err)?;
                Ok(None)
            }
        }
    }

    fn lower_cast(
        &mut self,
        inner: &HirExpr,
        to: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let v = self.lower_expr(inner)?.unwrap();
        let res: BasicValueEnum<'ctx> = match (&inner.ty, to) {
            (Ty::I64, Ty::F64) => self
                .builder
                .build_signed_int_to_float(v.into_int_value(), self.ctx.f64_type(), "sitofp")
                .map_err(b_err)?
                .into(),
            (Ty::Usize | Ty::U8, Ty::F64) => self
                .builder
                .build_unsigned_int_to_float(v.into_int_value(), self.ctx.f64_type(), "uitofp")
                .map_err(b_err)?
                .into(),
            (Ty::F64, Ty::I64) => self
                .builder
                .build_float_to_signed_int(v.into_float_value(), self.ctx.i64_type(), "fptosi")
                .map_err(b_err)?
                .into(),
            (Ty::F64, Ty::Usize) => self
                .builder
                .build_float_to_unsigned_int(v.into_float_value(), self.ctx.i64_type(), "fptoui")
                .map_err(b_err)?
                .into(),
            (Ty::F64, Ty::U8) => self
                .builder
                .build_float_to_unsigned_int(v.into_float_value(), self.ctx.i8_type(), "fptoui8")
                .map_err(b_err)?
                .into(),
            (Ty::U8, Ty::I64 | Ty::Usize) => self
                .builder
                .build_int_z_extend(v.into_int_value(), self.ctx.i64_type(), "zext")
                .map_err(b_err)?
                .into(),
            (Ty::I64 | Ty::Usize, Ty::U8) => self
                .builder
                .build_int_truncate(v.into_int_value(), self.ctx.i8_type(), "trunc")
                .map_err(b_err)?
                .into(),
            _ => v,
        };
        Ok(Some(res))
    }

    fn lower_binary(
        &mut self,
        op: BinOp,
        lhs: &HirExpr,
        rhs: &HirExpr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let l = self.lower_expr(lhs)?.unwrap();
        let r = self.lower_expr(rhs)?.unwrap();
        let res: BasicValueEnum<'ctx> = match lhs.ty {
            Ty::F64 => {
                let lf = l.into_float_value();
                let rf = r.into_float_value();
                match op {
                    BinOp::Add => self.builder.build_float_add(lf, rf, "fadd").map_err(b_err)?.into(),
                    BinOp::Sub => self.builder.build_float_sub(lf, rf, "fsub").map_err(b_err)?.into(),
                    BinOp::Mul => self.builder.build_float_mul(lf, rf, "fmul").map_err(b_err)?.into(),
                    BinOp::Div => self.builder.build_float_div(lf, rf, "fdiv").map_err(b_err)?.into(),
                    BinOp::Rem => self.builder.build_float_rem(lf, rf, "frem").map_err(b_err)?.into(),
                    BinOp::Eq => self.builder.build_float_compare(FloatPredicate::OEQ, lf, rf, "feq").map_err(b_err)?.into(),
                    BinOp::Ne => self.builder.build_float_compare(FloatPredicate::ONE, lf, rf, "fne").map_err(b_err)?.into(),
                    BinOp::Lt => self.builder.build_float_compare(FloatPredicate::OLT, lf, rf, "flt").map_err(b_err)?.into(),
                    BinOp::Le => self.builder.build_float_compare(FloatPredicate::OLE, lf, rf, "fle").map_err(b_err)?.into(),
                    BinOp::Gt => self.builder.build_float_compare(FloatPredicate::OGT, lf, rf, "fgt").map_err(b_err)?.into(),
                    BinOp::Ge => self.builder.build_float_compare(FloatPredicate::OGE, lf, rf, "fge").map_err(b_err)?.into(),
                    _ => unreachable!(),
                }
            }
            Ty::I64 | Ty::Usize | Ty::U8 => {
                let li = l.into_int_value();
                let ri = r.into_int_value();
                let unsigned = matches!(lhs.ty, Ty::Usize | Ty::U8);
                match op {
                    BinOp::Add => self.builder.build_int_add(li, ri, "add").map_err(b_err)?.into(),
                    BinOp::Sub => self.builder.build_int_sub(li, ri, "sub").map_err(b_err)?.into(),
                    BinOp::Mul => self.builder.build_int_mul(li, ri, "mul").map_err(b_err)?.into(),
                    BinOp::Div => if unsigned {
                        self.builder.build_int_unsigned_div(li, ri, "udiv")
                    } else {
                        self.builder.build_int_signed_div(li, ri, "sdiv")
                    }
                    .map_err(b_err)?
                    .into(),
                    BinOp::Rem => if unsigned {
                        self.builder.build_int_unsigned_rem(li, ri, "urem")
                    } else {
                        self.builder.build_int_signed_rem(li, ri, "srem")
                    }
                    .map_err(b_err)?
                    .into(),
                    BinOp::Eq => self.builder.build_int_compare(IntPredicate::EQ, li, ri, "eq").map_err(b_err)?.into(),
                    BinOp::Ne => self.builder.build_int_compare(IntPredicate::NE, li, ri, "ne").map_err(b_err)?.into(),
                    BinOp::Lt => self.builder.build_int_compare(if unsigned { IntPredicate::ULT } else { IntPredicate::SLT }, li, ri, "lt").map_err(b_err)?.into(),
                    BinOp::Le => self.builder.build_int_compare(if unsigned { IntPredicate::ULE } else { IntPredicate::SLE }, li, ri, "le").map_err(b_err)?.into(),
                    BinOp::Gt => self.builder.build_int_compare(if unsigned { IntPredicate::UGT } else { IntPredicate::SGT }, li, ri, "gt").map_err(b_err)?.into(),
                    BinOp::Ge => self.builder.build_int_compare(if unsigned { IntPredicate::UGE } else { IntPredicate::SGE }, li, ri, "ge").map_err(b_err)?.into(),
                    _ => unreachable!(),
                }
            }
            Ty::Bool => {
                let lb = l.into_int_value();
                let rb = r.into_int_value();
                match op {
                    BinOp::And => self.builder.build_and(lb, rb, "and").map_err(b_err)?.into(),
                    BinOp::Or => self.builder.build_or(lb, rb, "or").map_err(b_err)?.into(),
                    BinOp::Eq => self.builder.build_int_compare(IntPredicate::EQ, lb, rb, "eq").map_err(b_err)?.into(),
                    BinOp::Ne => self.builder.build_int_compare(IntPredicate::NE, lb, rb, "ne").map_err(b_err)?.into(),
                    _ => unreachable!(),
                }
            }
            _ => unreachable!(),
        };
        Ok(Some(res))
    }

    fn lower_call(
        &mut self,
        callee: &HirCallee,
        args: &[HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match callee {
            HirCallee::Builtin(b) => self.lower_builtin_call(b, args),
            HirCallee::Fn(fid) => {
                let fn_val = self.fn_values[*fid];
                let hir_fn = &self.hir.functions[*fid];
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len());

                for (arg, param) in args.iter().zip(hir_fn.params.iter()) {
                    match arg {
                        HirArg::Inout(place) => {
                            let ptr = self.lower_place_ptr(place)?;
                            llvm_args.push(ptr.into());
                        }
                        HirArg::Value(expr) => {
                            if param.ty.is_aggregate() {
                                if let HirExprKind::Place(p) = &expr.kind {
                                    let ptr = self.lower_place_ptr(p)?;
                                    llvm_args.push(ptr.into());
                                } else {
                                    let ty = self.lower_ty(&param.ty);
                                    let tmp = self.build_entry_alloca(ty, "arg.tmp")?;
                                    self.lower_expr_into(expr, tmp)?;
                                    llvm_args.push(tmp.into());
                                }
                            } else {
                                let v = self
                                    .lower_expr(expr)?
                                    .unwrap_or_else(|| self.ctx.i8_type().const_zero().into());
                                llvm_args.push(v.into());
                            }
                        }
                    }
                }

                let call = self
                    .builder
                    .build_call(fn_val, &llvm_args, "")
                    .map_err(b_err)?;
                if hir_fn.ret_ty == Ty::Unit {
                    Ok(None)
                } else {
                    Ok(call.try_as_basic_value().basic())
                }
            }
        }
    }

    fn lower_builtin_call(
        &mut self,
        builtin: &Builtin,
        args: &[HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match builtin {
            Builtin::Sqrt => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let x = self.lower_expr(e)?.unwrap();
                let call = self
                    .builder
                    .build_call(self.llvm_sqrt_f64, &[x.into()], "sqrt")
                    .map_err(b_err)?;
                Ok(call.try_as_basic_value().basic())
            }
            Builtin::PrintF64 => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let HirArg::Value(dig_e) = &args[1] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let dig = self.lower_expr(dig_e)?.unwrap().into_int_value();
                let dig_i32 = self
                    .builder
                    .build_int_truncate(dig, self.ctx.i32_type(), "prec")
                    .map_err(b_err)?;
                let fmt = match self.fmt_f64 {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%.*f\n", "fmt_f64")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_f64 = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), dig_i32.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::PrintI64 => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let fmt = match self.fmt_i64 {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%lld\n", "fmt_i64")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_i64 = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::PrintI64Inline => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let fmt = match self.fmt_i64_inline {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%lld", "fmt_i64_inline")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_i64_inline = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::PrintStr => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let fmt = match self.fmt_str {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%s", "fmt_str")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_str = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::Assert => {
                let HirArg::Value(cond_e) = &args[0] else { unreachable!() };
                let c = self.lower_expr(cond_e)?.unwrap().into_int_value();
                let fn_val = self.current_fn();
                let ok_bb = self.ctx.append_basic_block(fn_val, "assert.ok");
                let fail_bb = self.ctx.append_basic_block(fn_val, "assert.fail");
                self.builder
                    .build_conditional_branch(c, ok_bb, fail_bb)
                    .map_err(b_err)?;
                self.builder.position_at_end(fail_bb);
                self.builder
                    .build_call(self.llvm_trap, &[], "")
                    .map_err(b_err)?;
                self.builder.build_unreachable().map_err(b_err)?;
                self.builder.position_at_end(ok_bb);
                Ok(None)
            }
            Builtin::ArgI64 => self.lower_arg_i64(args),
        }
    }

    fn lower_arg_i64(&mut self, args: &[HirArg]) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let HirArg::Value(idx_e) = &args[0] else { unreachable!() };
        let HirArg::Value(def_e) = &args[1] else { unreachable!() };
        let idx = self.lower_expr(idx_e)?.unwrap().into_int_value();
        let def = self.lower_expr(def_e)?.unwrap().into_int_value();

        let i32_t = self.ctx.i32_type();
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());

        let argc_i32 = self
            .builder
            .build_load(i32_t, self.g_argc.as_pointer_value(), "argc")
            .map_err(b_err)?
            .into_int_value();
        let argc_i64 = self
            .builder
            .build_int_s_extend(argc_i32, i64_t, "argc64")
            .map_err(b_err)?;
        let has_arg = self
            .builder
            .build_int_compare(IntPredicate::SLT, idx, argc_i64, "has_arg")
            .map_err(b_err)?;

        let fn_val = self.current_fn();
        let parse_bb = self.ctx.append_basic_block(fn_val, "arg.parse");
        let def_bb = self.ctx.append_basic_block(fn_val, "arg.def");
        let merge_bb = self.ctx.append_basic_block(fn_val, "arg.merge");
        let slot = self.build_entry_alloca(i64_t.into(), "arg.res")?;

        self.builder
            .build_conditional_branch(has_arg, parse_bb, def_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(parse_bb);
        let argv = self
            .builder
            .build_load(ptr_t, self.g_argv.as_pointer_value(), "argv")
            .map_err(b_err)?
            .into_pointer_value();
        let arg_ptr_ptr = unsafe {
            self.builder
                .build_in_bounds_gep(ptr_t, argv, &[idx], "argv_i")
                .map_err(b_err)?
        };
        let arg_str = self
            .builder
            .build_load(ptr_t, arg_ptr_ptr, "arg_str")
            .map_err(b_err)?;
        let parsed = self
            .builder
            .build_call(
                self.strtoll,
                &[
                    arg_str.into(),
                    ptr_t.const_null().into(),
                    i32_t.const_int(10, false).into(),
                ],
                "parsed",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap();
        self.builder.build_store(slot, parsed).map_err(b_err)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(def_bb);
        self.builder.build_store(slot, def).map_err(b_err)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(merge_bb);
        let res = self
            .builder
            .build_load(i64_t, slot, "arg.val")
            .map_err(b_err)?;
        Ok(Some(res))
    }
}
