use inkwell::module::Linkage;
use inkwell::types::{BasicMetadataTypeEnum, BasicType, StructType};
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue, PointerValue};
use inkwell::AddressSpace;

use ks_sema::{HirExpr, HirExprKind, Ty};

use crate::CodegenError;

use super::{b_err, Lowerer};

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn boxed_fn_type(&self) -> StructType<'ctx> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        self.ctx
            .struct_type(&[ptr_t.into(), ptr_t.into(), ptr_t.into()], false)
    }

    /// Gets or emits a cached `__ks_drop_env_<sid>(ptr)` function that drops the
    /// closure environment in place and frees it via `__ks_dealloc`.
    pub(super) fn get_or_emit_env_drop_fn(
        &mut self,
        env_struct_id: usize,
    ) -> Result<FunctionValue<'ctx>, CodegenError> {
        if let Some(&fv) = self.env_drop_fns.get(&env_struct_id) {
            return Ok(fv);
        }
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let i64_t = self.ctx.i64_type();
        let fn_name = format!("__ks_drop_env_{env_struct_id}");
        let drop_fn = self.module.add_function(
            &fn_name,
            self.ctx.void_type().fn_type(&[ptr_t.into()], false),
            Some(Linkage::Private),
        );
        self.env_drop_fns.insert(env_struct_id, drop_fn);

        let saved_bb = self.builder.get_insert_block();
        let saved_dbg = self.builder.get_current_debug_location();
        self.builder.unset_current_debug_location();
        let entry = self.ctx.append_basic_block(drop_fn, "entry");
        self.builder.position_at_end(entry);
        let env_ptr = drop_fn.get_nth_param(0).unwrap().into_pointer_value();
        let env_ty = Ty::Struct(env_struct_id);
        self.emit_drop_in_place(env_ptr, &env_ty)?;
        let env_sz = self.ty_size_i64(&env_ty);
        let align = i64_t.const_int(self.ty_align(&env_ty).max(16), false);
        self.builder
            .build_call(
                self.alloc_fns.dealloc,
                &[env_ptr.into(), env_sz.into(), align.into()],
                "",
            )
            .map_err(b_err)?;
        self.builder.build_return(None).map_err(b_err)?;

        if let Some(bb) = saved_bb {
            self.builder.position_at_end(bb);
        }
        if let Some(loc) = saved_dbg {
            self.builder.set_current_debug_location(loc);
        }
        Ok(drop_fn)
    }

    pub(super) fn lower_box_closure(
        &mut self,
        closure_id: usize,
        closure_expr: &'a HirExpr,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let c = &self.hir.closures[closure_id];
        let env_sid = c.env_struct_id;
        let call_fn = self.resolve_mv_helper(c.call_fn_id);
        let drop_fn = self.get_or_emit_env_drop_fn(env_sid)?;

        let env_ty = Ty::Struct(env_sid);
        let env_sz = self.ty_size_i64(&env_ty);
        let align = self.ctx.i64_type().const_int(self.ty_align(&env_ty).max(16), false);
        let env_ptr = self
            .builder
            .build_call(
                self.alloc_fns.alloc,
                &[env_sz.into(), align.into()],
                "boxfn.env",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        self.lower_expr_into(closure_expr, env_ptr)?;

        let call_ptr = call_fn.as_global_value().as_pointer_value();
        let drop_ptr = drop_fn.as_global_value().as_pointer_value();
        let mut bf = self.boxed_fn_type().get_undef();
        bf = self
            .builder
            .build_insert_value(bf, call_ptr, 0, "bf.call")
            .map_err(b_err)?
            .into_struct_value();
        bf = self
            .builder
            .build_insert_value(bf, drop_ptr, 1, "bf.drop")
            .map_err(b_err)?
            .into_struct_value();
        bf = self
            .builder
            .build_insert_value(bf, env_ptr, 2, "bf.env")
            .map_err(b_err)?
            .into_struct_value();
        Ok(Some(bf.into()))
    }

    pub(super) fn lower_call_boxed_fn(
        &mut self,
        callee: &'a HirExpr,
        args: &'a [HirExpr],
        ret_ty: &Ty,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let bf = self.lower_expr(callee)?.unwrap().into_struct_value();
        let call_ptr = self
            .builder
            .build_extract_value(bf, 0, "bf.call")
            .map_err(b_err)?
            .into_pointer_value();
        let env_ptr = self
            .builder
            .build_extract_value(bf, 2, "bf.env")
            .map_err(b_err)?
            .into_pointer_value();

        let has_sret = super::types::ty_uses_sret(ret_ty, self.hir);
        let sret_slot = if has_sret {
            Some(self.build_entry_alloca_for_ty(ret_ty, "bf.sret")?)
        } else {
            None
        };
        let mut param_tys: Vec<BasicMetadataTypeEnum<'ctx>> =
            Vec::with_capacity(args.len() + 1 + usize::from(has_sret));
        let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
            Vec::with_capacity(args.len() + 1 + usize::from(has_sret));
        if let Some(slot) = sret_slot {
            param_tys.push(ptr_t.into());
            llvm_args.push(slot.into());
        }
        param_tys.push(ptr_t.into());
        llvm_args.push(env_ptr.into());

        for arg in args {
            if arg.ty.is_aggregate() {
                param_tys.push(ptr_t.into());
                let is_soa_whole_elem = matches!(
                    &arg.kind,
                    HirExprKind::Place(ks_sema::HirPlace {
                        kind: ks_sema::HirPlaceKind::Index { base, .. },
                        ..
                    }) if matches!(base.ty, Ty::Struct(sid) if self.hir.structs[sid].soa_elem.is_some())
                );
                if let HirExprKind::Place(p) = &arg.kind && !is_soa_whole_elem {
                    let p_ptr = self.lower_place_ptr(p)?;
                    llvm_args.push(p_ptr.into());
                } else {
                    let tmp = self.build_entry_alloca_for_ty(&arg.ty, "bf.arg")?;
                    let needs_tmp_drop = !is_soa_whole_elem && self.hir.ty_needs_drop(&arg.ty);
                    let flag_ptr = if needs_tmp_drop {
                        let fn_val = self.current_fn();
                        let entry = fn_val.get_first_basic_block().unwrap();
                        let tmp_b = self.ctx.create_builder();
                        if let Some(first_inst) = entry.get_first_instruction() {
                            tmp_b.position_before(&first_inst);
                        } else {
                            tmp_b.position_at_end(entry);
                        }
                        let fp = tmp_b
                            .build_alloca(self.ctx.bool_type(), "bf.arg.live")
                            .map_err(b_err)?;
                        tmp_b
                            .build_store(fp, self.ctx.bool_type().const_zero())
                            .map_err(b_err)?;
                        Some(fp)
                    } else {
                        None
                    };
                    self.lower_expr_into(arg, tmp)?;
                    if let Some(fp) = flag_ptr
                        && let Some(frame) = self.scope_stack.last_mut()
                    {
                        self.builder
                            .build_store(fp, self.ctx.bool_type().const_int(1, false))
                            .map_err(b_err)?;
                        frame
                            .cleanups
                            .push(super::CleanupItem::DropTemp(tmp, fp, arg.ty.clone()));
                    }
                    llvm_args.push(tmp.into());
                }
            } else {
                param_tys.push(self.lower_ty(&arg.ty).into());
                let v = self
                    .lower_expr(arg)?
                    .unwrap_or_else(|| self.ctx.i8_type().const_zero().into());
                llvm_args.push(v.into());
            }
        }

        let fn_ty = if has_sret || *ret_ty == Ty::Unit {
            self.ctx.void_type().fn_type(&param_tys, false)
        } else {
            self.lower_ty(ret_ty).fn_type(&param_tys, false)
        };
        let call = self
            .builder
            .build_indirect_call(fn_ty, call_ptr, &llvm_args, "")
            .map_err(b_err)?;
        if let Some(slot) = sret_slot {
            let val = self
                .builder
                .build_load(self.lower_ty(ret_ty), slot, "bf.sret.v")
                .map_err(b_err)?;
            Ok(Some(val))
        } else if *ret_ty == Ty::Unit {
            Ok(None)
        } else {
            Ok(call.try_as_basic_value().basic())
        }
    }

    pub(super) fn emit_drop_boxed_fn(
        &mut self,
        ptr: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let bf_ty = self.boxed_fn_type();
        let bf = self
            .builder
            .build_load(bf_ty, ptr, "drop.bf")
            .map_err(b_err)?
            .into_struct_value();
        let drop_ptr = self
            .builder
            .build_extract_value(bf, 1, "drop.bf.fn")
            .map_err(b_err)?
            .into_pointer_value();
        let env_ptr = self
            .builder
            .build_extract_value(bf, 2, "drop.bf.env")
            .map_err(b_err)?
            .into_pointer_value();
        let not_null = self
            .builder
            .build_is_not_null(drop_ptr, "drop.bf.nn")
            .map_err(b_err)?;

        let fn_val = self.current_fn();
        let do_bb = self.ctx.append_basic_block(fn_val, "drop.bf.do");
        let done_bb = self.ctx.append_basic_block(fn_val, "drop.bf.done");
        self.builder
            .build_conditional_branch(not_null, do_bb, done_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(do_bb);
        let drop_fn_ty = self.ctx.void_type().fn_type(&[ptr_t.into()], false);
        self.builder
            .build_indirect_call(drop_fn_ty, drop_ptr, &[env_ptr.into()], "")
            .map_err(b_err)?;
        self.builder
            .build_unconditional_branch(done_bb)
            .map_err(b_err)?;

        self.builder.position_at_end(done_bb);
        Ok(())
    }
}
