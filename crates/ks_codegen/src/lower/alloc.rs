use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::BasicType;
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, IntValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_sema::{Builtin, HirArg, HirExpr, Ty};

use crate::CodegenError;

use super::{b_err, Lowerer};

/// Swappable allocator hooks emitted into the LLVM module.
/// Stage 3 can swap the underlying calls (e.g. mimalloc) in this single place.
pub(super) struct AllocFns<'ctx> {
    pub(super) alloc: FunctionValue<'ctx>,
    pub(super) realloc: FunctionValue<'ctx>,
    pub(super) dealloc: FunctionValue<'ctx>,
    pub(super) alloc_calls: Option<inkwell::values::GlobalValue<'ctx>>,
    pub(super) dealloc_calls: Option<inkwell::values::GlobalValue<'ctx>>,
}

pub(super) fn emit_allocator_fns<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    malloc: FunctionValue<'ctx>,
    realloc: FunctionValue<'ctx>,
    free: FunctionValue<'ctx>,
    flush_before_trap: FunctionValue<'ctx>,
    llvm_trap: FunctionValue<'ctx>,
    count_allocs: bool,
) -> Result<AllocFns<'ctx>, CodegenError> {
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i64_t = ctx.i64_type();
    let void_t = ctx.void_type();

    let (alloc_calls, dealloc_calls) = if count_allocs {
        let ac = module.add_global(i64_t, None, "__ks_alloc_calls");
        ac.set_linkage(Linkage::Internal);
        ac.set_initializer(&i64_t.const_zero());
        let dc = module.add_global(i64_t, None, "__ks_dealloc_calls");
        dc.set_linkage(Linkage::Internal);
        dc.set_initializer(&i64_t.const_zero());
        (Some(ac), Some(dc))
    } else {
        (None, None)
    };

    // __ks_alloc(size: i64, align: i64) -> ptr
    // Fast path for align <= 16: direct malloc(size).
    // Over-aligned path for align > 16: portable over-alloc storing raw ptr right before aligned ptr.
    let alloc_fn = module.add_function(
        "__ks_alloc",
        ptr_t.fn_type(&[i64_t.into(), i64_t.into()], false),
        Some(Linkage::Private),
    );
    let noalias_id = inkwell::attributes::Attribute::get_named_enum_kind_id("noalias");
    alloc_fn.add_attribute(
        inkwell::attributes::AttributeLoc::Return,
        ctx.create_enum_attribute(noalias_id, 0),
    );
    {
        let entry = ctx.append_basic_block(alloc_fn, "entry");
        let zero_bb = ctx.append_basic_block(alloc_fn, "zero");
        let nonzero_bb = ctx.append_basic_block(alloc_fn, "nonzero");
        let std_bb = ctx.append_basic_block(alloc_fn, "std_alloc");
        let aligned_bb = ctx.append_basic_block(alloc_fn, "aligned_alloc");
        let aligned_ok_bb = ctx.append_basic_block(alloc_fn, "aligned_ok");
        let oom_bb = ctx.append_basic_block(alloc_fn, "oom");
        let ok_bb = ctx.append_basic_block(alloc_fn, "ok");

        builder.position_at_end(entry);
        let size = alloc_fn.get_nth_param(0).unwrap().into_int_value();
        let align = alloc_fn.get_nth_param(1).unwrap().into_int_value();
        let is_zero = builder
            .build_int_compare(IntPredicate::EQ, size, i64_t.const_zero(), "is_zero")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_zero, zero_bb, nonzero_bb)
            .map_err(b_err)?;

        builder.position_at_end(zero_bb);
        let dangling = builder
            .build_int_to_ptr(align, ptr_t, "dangling")
            .map_err(b_err)?;
        builder.build_return(Some(&dangling)).map_err(b_err)?;

        builder.position_at_end(nonzero_bb);
        if let Some(ac) = alloc_calls {
            let _ = builder
                .build_atomicrmw(
                    inkwell::AtomicRMWBinOp::Add,
                    ac.as_pointer_value(),
                    i64_t.const_int(1, false),
                    inkwell::AtomicOrdering::Monotonic,
                )
                .map_err(b_err)?;
        }
        let is_over = builder
            .build_int_compare(IntPredicate::UGT, align, i64_t.const_int(16, false), "is_over")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_over, aligned_bb, std_bb)
            .map_err(b_err)?;

        builder.position_at_end(std_bb);
        let p = builder
            .build_call(malloc, &[size.into()], "raw")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let is_null = builder.build_is_null(p, "is_null").map_err(b_err)?;
        builder
            .build_conditional_branch(is_null, oom_bb, ok_bb)
            .map_err(b_err)?;

        builder.position_at_end(ok_bb);
        builder.build_return(Some(&p)).map_err(b_err)?;

        builder.position_at_end(aligned_bb);
        let extra = builder
            .build_int_add(align, i64_t.const_int(8, false), "extra")
            .map_err(b_err)?;
        let total = builder.build_int_add(size, extra, "total").map_err(b_err)?;
        let raw_p = builder
            .build_call(malloc, &[total.into()], "araw")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let raw_null = builder.build_is_null(raw_p, "rnull").map_err(b_err)?;
        builder
            .build_conditional_branch(raw_null, oom_bb, aligned_ok_bb)
            .map_err(b_err)?;

        builder.position_at_end(aligned_ok_bb);
        let raw_i = builder.build_ptr_to_int(raw_p, i64_t, "raw_i").map_err(b_err)?;
        let plus8 = builder
            .build_int_add(raw_i, i64_t.const_int(8, false), "p8")
            .map_err(b_err)?;
        let mask = builder
            .build_int_sub(align, i64_t.const_int(1, false), "mask")
            .map_err(b_err)?;
        let bumped = builder.build_int_add(plus8, mask, "bumped").map_err(b_err)?;
        let not_mask = builder.build_not(mask, "nmask").map_err(b_err)?;
        let aligned_i = builder.build_and(bumped, not_mask, "aligned_i").map_err(b_err)?;
        let back_i = builder
            .build_int_sub(aligned_i, i64_t.const_int(8, false), "back_i")
            .map_err(b_err)?;
        let back_p = builder.build_int_to_ptr(back_i, ptr_t, "back_p").map_err(b_err)?;
        builder.build_store(back_p, raw_p).map_err(b_err)?;
        let aligned_p = builder
            .build_int_to_ptr(aligned_i, ptr_t, "aligned_p")
            .map_err(b_err)?;
        builder.build_return(Some(&aligned_p)).map_err(b_err)?;

        builder.position_at_end(oom_bb);
        super::emit_flush_and_trap_with(builder, flush_before_trap, llvm_trap)?;
    }

    // __ks_dealloc(ptr: ptr, size: i64, align: i64) -> void
    let dealloc_fn = module.add_function(
        "__ks_dealloc",
        void_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into()], false),
        Some(Linkage::Private),
    );
    {
        let entry = ctx.append_basic_block(dealloc_fn, "entry");
        let do_free = ctx.append_basic_block(dealloc_fn, "do_free");
        let std_free = ctx.append_basic_block(dealloc_fn, "std_free");
        let aligned_free = ctx.append_basic_block(dealloc_fn, "aligned_free");
        let done = ctx.append_basic_block(dealloc_fn, "done");

        builder.position_at_end(entry);
        let p = dealloc_fn.get_nth_param(0).unwrap().into_pointer_value();
        let size = dealloc_fn.get_nth_param(1).unwrap().into_int_value();
        let align = dealloc_fn.get_nth_param(2).unwrap().into_int_value();
        let non_zero = builder
            .build_int_compare(IntPredicate::NE, size, i64_t.const_zero(), "nz")
            .map_err(b_err)?;
        let non_null = builder.build_is_not_null(p, "nn").map_err(b_err)?;
        let should_free = builder
            .build_and(non_zero, non_null, "should_free")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(should_free, do_free, done)
            .map_err(b_err)?;

        builder.position_at_end(do_free);
        if let Some(dc) = dealloc_calls {
            let _ = builder
                .build_atomicrmw(
                    inkwell::AtomicRMWBinOp::Add,
                    dc.as_pointer_value(),
                    i64_t.const_int(1, false),
                    inkwell::AtomicOrdering::Monotonic,
                )
                .map_err(b_err)?;
        }
        let is_over = builder
            .build_int_compare(IntPredicate::UGT, align, i64_t.const_int(16, false), "is_over")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_over, aligned_free, std_free)
            .map_err(b_err)?;

        builder.position_at_end(std_free);
        builder.build_call(free, &[p.into()], "").map_err(b_err)?;
        builder.build_unconditional_branch(done).map_err(b_err)?;

        builder.position_at_end(aligned_free);
        let neg8 = i64_t.const_int((-8i64) as u64, true);
        let back_p = unsafe {
            builder
                .build_in_bounds_gep(ctx.i8_type(), p, &[neg8], "back_p")
                .map_err(b_err)?
        };
        let raw_p = builder.build_load(ptr_t, back_p, "raw_p").map_err(b_err)?;
        builder.build_call(free, &[raw_p.into()], "").map_err(b_err)?;
        builder.build_unconditional_branch(done).map_err(b_err)?;

        builder.position_at_end(done);
        builder.build_return(None).map_err(b_err)?;
    }

    // __ks_realloc(ptr: ptr, old_size: i64, new_size: i64, align: i64) -> ptr
    let realloc_fn = module.add_function(
        "__ks_realloc",
        ptr_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), i64_t.into()], false),
        Some(Linkage::Private),
    );
    {
        let entry = ctx.append_basic_block(realloc_fn, "entry");
        let old_zero = ctx.append_basic_block(realloc_fn, "old_zero");
        let check_new = ctx.append_basic_block(realloc_fn, "check_new");
        let new_zero = ctx.append_basic_block(realloc_fn, "new_zero");
        let do_realloc = ctx.append_basic_block(realloc_fn, "do_realloc");
        let std_realloc = ctx.append_basic_block(realloc_fn, "std_realloc");
        let aligned_realloc = ctx.append_basic_block(realloc_fn, "aligned_realloc");
        let oom_bb = ctx.append_basic_block(realloc_fn, "oom");
        let ok_bb = ctx.append_basic_block(realloc_fn, "ok");

        builder.position_at_end(entry);
        let p = realloc_fn.get_nth_param(0).unwrap().into_pointer_value();
        let old_sz = realloc_fn.get_nth_param(1).unwrap().into_int_value();
        let new_sz = realloc_fn.get_nth_param(2).unwrap().into_int_value();
        let align = realloc_fn.get_nth_param(3).unwrap().into_int_value();

        let is_old_zero = builder
            .build_int_compare(IntPredicate::EQ, old_sz, i64_t.const_zero(), "old_z")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_old_zero, old_zero, check_new)
            .map_err(b_err)?;

        builder.position_at_end(old_zero);
        let fresh = builder
            .build_call(alloc_fn, &[new_sz.into(), align.into()], "fresh")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap();
        builder.build_return(Some(&fresh)).map_err(b_err)?;

        builder.position_at_end(check_new);
        let is_new_zero = builder
            .build_int_compare(IntPredicate::EQ, new_sz, i64_t.const_zero(), "new_z")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_new_zero, new_zero, do_realloc)
            .map_err(b_err)?;

        builder.position_at_end(new_zero);
        builder
            .build_call(dealloc_fn, &[p.into(), old_sz.into(), align.into()], "")
            .map_err(b_err)?;
        let dangling = builder
            .build_int_to_ptr(align, ptr_t, "dangling")
            .map_err(b_err)?;
        builder.build_return(Some(&dangling)).map_err(b_err)?;

        builder.position_at_end(do_realloc);
        let is_over = builder
            .build_int_compare(IntPredicate::UGT, align, i64_t.const_int(16, false), "is_over")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_over, aligned_realloc, std_realloc)
            .map_err(b_err)?;

        builder.position_at_end(std_realloc);
        let np = builder
            .build_call(realloc, &[p.into(), new_sz.into()], "raw_r")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let is_null = builder.build_is_null(np, "is_null").map_err(b_err)?;
        builder
            .build_conditional_branch(is_null, oom_bb, ok_bb)
            .map_err(b_err)?;

        builder.position_at_end(aligned_realloc);
        let afresh = builder
            .build_call(alloc_fn, &[new_sz.into(), align.into()], "afresh")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let old_lt_new = builder
            .build_int_compare(IntPredicate::ULT, old_sz, new_sz, "old_lt")
            .map_err(b_err)?;
        let copy_sz = builder
            .build_select(old_lt_new, old_sz, new_sz, "copy_sz")
            .map_err(b_err)?
            .into_int_value();
        builder
            .build_memcpy(afresh, 1, p, 1, copy_sz)
            .map_err(b_err)?;
        builder
            .build_call(dealloc_fn, &[p.into(), old_sz.into(), align.into()], "")
            .map_err(b_err)?;
        builder.build_return(Some(&afresh)).map_err(b_err)?;

        builder.position_at_end(oom_bb);
        super::emit_flush_and_trap_with(builder, flush_before_trap, llvm_trap)?;

        builder.position_at_end(ok_bb);
        builder.build_return(Some(&np)).map_err(b_err)?;
    }

    Ok(AllocFns {
        alloc: alloc_fn,
        realloc: realloc_fn,
        dealloc: dealloc_fn,
        alloc_calls,
        dealloc_calls,
    })
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn ty_align(&self, ty: &Ty) -> u64 {
        let mut active_s = Vec::new();
        let mut active_e = Vec::new();
        self.ty_align_inner(ty, &mut active_s, &mut active_e)
    }

    fn ty_align_inner(
        &self,
        ty: &Ty,
        active_s: &mut Vec<usize>,
        active_e: &mut Vec<usize>,
    ) -> u64 {
        match ty {
            Ty::Unit | Ty::Bool | Ty::I8 | Ty::U8 => 1,
            Ty::I16 | Ty::U16 => 2,
            Ty::I32 | Ty::U32 | Ty::F32 | Ty::Char => 4,
            Ty::I64
            | Ty::U64
            | Ty::Isize
            | Ty::Usize
            | Ty::F64
            | Ty::Ptr(_)
            | Ty::Str
            | Ty::Slice(_)
            | Ty::SliceMut(_)
            | Ty::CFn { .. }
            | Ty::CapturePtr { .. }
            | Ty::BoxedFn { .. } => 8,
            Ty::I128 | Ty::U128 => 16,
            Ty::Array { elem, .. } => self.ty_align_inner(elem, active_s, active_e),
            Ty::Simd { elem, len } => {
                let ea = self.ty_align_inner(elem, active_s, active_e);
                (ea * (*len as u64)).min(64)
            }
            Ty::Mask { len, .. } => (*len as u64).min(64),
            Ty::Tuple(es) => es
                .iter()
                .map(|t| self.ty_align_inner(t, active_s, active_e))
                .max()
                .unwrap_or(1),
            Ty::Struct(sid) => {
                if active_s.contains(sid) {
                    return 1;
                }
                active_s.push(*sid);
                let s = &self.hir.structs[*sid];
                let field_max = s
                    .fields
                    .iter()
                    .map(|(_, ft)| self.ty_align_inner(ft, active_s, active_e))
                    .max()
                    .unwrap_or(1);
                active_s.pop();
                let explicit = s.align.map(u64::from).unwrap_or(1);
                field_max.max(explicit)
            }
            Ty::Enum(eid) => {
                if active_e.contains(eid) {
                    return 4;
                }
                active_e.push(*eid);
                let e = &self.hir.enums[*eid];
                let mut v_max = 4u64;
                for v in &e.variants {
                    for (_, ft) in &v.fields {
                        let a = self.ty_align_inner(ft, active_s, active_e);
                        if a > v_max {
                            v_max = a;
                        }
                    }
                }
                active_e.pop();
                v_max
            }
            _ => 8,
        }
    }

    pub(super) fn ty_size_i64(&self, ty: &Ty) -> IntValue<'ctx> {
        let lty = self.lower_ty(ty);
        lty.size_of()
            .unwrap_or_else(|| self.ctx.i64_type().const_int(1, false))
    }

    pub(super) fn lower_stage2_builtin(
        &mut self,
        builtin: &Builtin,
        args: &'a [HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());

        match builtin {
            Builtin::MemSizeOf(ty) => Ok(Some(self.ty_size_i64(ty).into())),
            Builtin::MemAlignOf(ty) => {
                Ok(Some(i64_t.const_int(self.ty_align(ty), false).into()))
            }
            Builtin::TyIsCopy(ty) => Ok(Some(
                self.ctx
                    .bool_type()
                    .const_int(u64::from(!self.hir.ty_needs_drop(ty)), false)
                    .into(),
            )),
            Builtin::TySortKind(ty) => {
                let kind: u64 = match ty {
                    Ty::Bool => 1,
                    Ty::U8 => 2,
                    Ty::I8 => 3,
                    Ty::U16 => 4,
                    Ty::I16 => 5,
                    Ty::U32 => 6,
                    Ty::I32 => 7,
                    Ty::U64 | Ty::Usize => 8,
                    Ty::I64 | Ty::Isize => 9,
                    Ty::F32 => 10,
                    Ty::F64 => 11,
                    _ => 0,
                };
                Ok(Some(self.ctx.i32_type().const_int(kind, false).into()))
            }
            Builtin::SortDispatchEnabled => Ok(Some(
                self.ctx
                    .bool_type()
                    .const_int(u64::from(self.sort_dispatch), false)
                    .into(),
            )),
            Builtin::SortKeyEncode(ty) => {
                let HirArg::Value(v_e) = &args[0] else {
                    unreachable!();
                };
                let val = self.lower_expr(v_e)?;
                let encoded = match ty {
                    Ty::Bool | Ty::U8 | Ty::U16 | Ty::U32 => self
                        .builder
                        .build_int_z_extend(val.unwrap().into_int_value(), i64_t, "ske.z")
                        .map_err(b_err)?,
                    Ty::U64 | Ty::Usize => val.unwrap().into_int_value(),
                    Ty::I8 => {
                        let iv = val.unwrap().into_int_value();
                        let flipped = self
                            .builder
                            .build_xor(iv, self.ctx.i8_type().const_int(0x80, false), "ske.i8")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(flipped, i64_t, "ske.i8z")
                            .map_err(b_err)?
                    }
                    Ty::I16 => {
                        let iv = val.unwrap().into_int_value();
                        let flipped = self
                            .builder
                            .build_xor(iv, self.ctx.i16_type().const_int(0x8000, false), "ske.i16")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(flipped, i64_t, "ske.i16z")
                            .map_err(b_err)?
                    }
                    Ty::I32 => {
                        let iv = val.unwrap().into_int_value();
                        let flipped = self
                            .builder
                            .build_xor(
                                iv,
                                self.ctx.i32_type().const_int(0x8000_0000, false),
                                "ske.i32",
                            )
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(flipped, i64_t, "ske.i32z")
                            .map_err(b_err)?
                    }
                    Ty::I64 | Ty::Isize => {
                        let iv = val.unwrap().into_int_value();
                        self.builder
                            .build_xor(iv, i64_t.const_int(0x8000_0000_0000_0000, false), "ske.i64")
                            .map_err(b_err)?
                    }
                    Ty::F32 => {
                        let i32_t = self.ctx.i32_type();
                        let bits = self
                            .builder
                            .build_bit_cast(val.unwrap().into_float_value(), i32_t, "ske.f32b")
                            .map_err(b_err)?
                            .into_int_value();
                        let sign_mask = self
                            .builder
                            .build_right_shift(bits, i32_t.const_int(31, false), true, "ske.f32s")
                            .map_err(b_err)?;
                        let flip = self
                            .builder
                            .build_or(
                                sign_mask,
                                i32_t.const_int(0x8000_0000, false),
                                "ske.f32f",
                            )
                            .map_err(b_err)?;
                        let ord = self
                            .builder
                            .build_xor(bits, flip, "ske.f32o")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(ord, i64_t, "ske.f32z")
                            .map_err(b_err)?
                    }
                    Ty::F64 => {
                        let bits = self
                            .builder
                            .build_bit_cast(val.unwrap().into_float_value(), i64_t, "ske.f64b")
                            .map_err(b_err)?
                            .into_int_value();
                        let sign_mask = self
                            .builder
                            .build_right_shift(bits, i64_t.const_int(63, false), true, "ske.f64s")
                            .map_err(b_err)?;
                        let flip = self
                            .builder
                            .build_or(
                                sign_mask,
                                i64_t.const_int(0x8000_0000_0000_0000, false),
                                "ske.f64f",
                            )
                            .map_err(b_err)?;
                        self.builder
                            .build_xor(bits, flip, "ske.f64o")
                            .map_err(b_err)?
                    }
                    _ => i64_t.const_zero(),
                };
                Ok(Some(encoded.into()))
            }
            Builtin::MemAllocRaw => {
                let (HirArg::Value(s_e), HirArg::Value(a_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let sz = self.lower_expr(s_e)?.unwrap().into_int_value();
                let al = self.lower_expr(a_e)?.unwrap().into_int_value();
                let ptr = self
                    .builder
                    .build_call(self.alloc_fns.alloc, &[sz.into(), al.into()], "ralloc")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "raddr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::MemDeallocRaw => {
                let (HirArg::Value(p_e), HirArg::Value(s_e), HirArg::Value(a_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let sz = self.lower_expr(s_e)?.unwrap().into_int_value();
                let al = self.lower_expr(a_e)?.unwrap().into_int_value();
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "rfree.p")
                    .map_err(b_err)?;
                self.builder
                    .build_call(self.alloc_fns.dealloc, &[ptr.into(), sz.into(), al.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::AllocCount => {
                if let Some(ac) = self.alloc_fns.alloc_calls {
                    let inst = self
                        .builder
                        .build_load(i64_t, ac.as_pointer_value(), "acnt")
                        .map_err(b_err)?;
                    let iv = inst.as_instruction_value().unwrap();
                    let _ = iv.set_alignment(8);
                    iv.set_atomic_ordering(inkwell::AtomicOrdering::Acquire)
                        .map_err(b_err)?;
                    Ok(Some(inst))
                } else {
                    Ok(Some(i64_t.const_zero().into()))
                }
            }
            Builtin::DeallocCount => {
                if let Some(dc) = self.alloc_fns.dealloc_calls {
                    let inst = self
                        .builder
                        .build_load(i64_t, dc.as_pointer_value(), "dcnt")
                        .map_err(b_err)?;
                    let iv = inst.as_instruction_value().unwrap();
                    let _ = iv.set_alignment(8);
                    iv.set_atomic_ordering(inkwell::AtomicOrdering::Acquire)
                        .map_err(b_err)?;
                    Ok(Some(inst))
                } else {
                    Ok(Some(i64_t.const_zero().into()))
                }
            }
            Builtin::PtrAlloc(ty) => {
                let HirArg::Value(cnt_e) = &args[0] else {
                    unreachable!();
                };
                let count = self.lower_expr(cnt_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self
                    .builder
                    .build_int_mul(count, elem_sz, "alloc.bytes")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ptr = self
                    .builder
                    .build_call(self.alloc_fns.alloc, &[total.into(), ty_al.into()], "palloc")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(ptr))
            }
            Builtin::PtrRealloc(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(o_e), HirArg::Value(n_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!();
                };
                let ptr = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let old_c = self.lower_expr(o_e)?.unwrap().into_int_value();
                let new_c = self.lower_expr(n_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let old_b = self
                    .builder
                    .build_int_mul(old_c, elem_sz, "old.bytes")
                    .map_err(b_err)?;
                let new_b = self
                    .builder
                    .build_int_mul(new_c, elem_sz, "new.bytes")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let np = self
                    .builder
                    .build_call(
                        self.alloc_fns.realloc,
                        &[ptr.into(), old_b.into(), new_b.into(), ty_al.into()],
                        "prealloc",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(np))
            }
            Builtin::PtrDealloc(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(c_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let ptr = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let count = self.lower_expr(c_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self
                    .builder
                    .build_int_mul(count, elem_sz, "free.bytes")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                self.builder
                    .build_call(
                        self.alloc_fns.dealloc,
                        &[ptr.into(), total.into(), ty_al.into()],
                        "",
                    )
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::PtrReadAt(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(i_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let base_ptr = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                let val = self
                    .builder
                    .build_load(elem_ty, elem_ptr, "pread")
                    .map_err(b_err)?;
                Ok(Some(val))
            }
            Builtin::PtrWriteAt(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(i_e), HirArg::Value(v_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!();
                };
                let base_ptr = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                self.lower_expr_into(v_e, elem_ptr)?;
                Ok(None)
            }
            Builtin::PtrDropInPlace(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(i_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let base_ptr = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                if self.hir.ty_needs_drop(ty) {
                    let elem_ty = self.lower_ty(ty);
                    let elem_ptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "ep")
                            .map_err(b_err)?
                    };
                    self.emit_drop_in_place(elem_ptr, ty)?;
                }
                Ok(None)
            }
            Builtin::PtrCopyNonoverlapping(ty) | Builtin::PtrCopy(ty) => {
                let (HirArg::Value(s_e), HirArg::Value(d_e), HirArg::Value(c_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!();
                };
                let s_ptr = self.lower_expr(s_e)?.unwrap().into_pointer_value();
                let d_ptr = self.lower_expr(d_e)?.unwrap().into_pointer_value();
                let count = self.lower_expr(c_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let bytes = self
                    .builder
                    .build_int_mul(count, elem_sz, "copy.bytes")
                    .map_err(b_err)?;
                if matches!(builtin, Builtin::PtrCopyNonoverlapping(_)) {
                    self.builder
                        .build_memcpy(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                } else {
                    self.builder
                        .build_memmove(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                }
                Ok(None)
            }
            Builtin::PtrOffsetUsize(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(i_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let base_ptr = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                let elem_ty = self.lower_ty(ty);
                let out_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "poff")
                        .map_err(b_err)?
                };
                Ok(Some(out_ptr.into()))
            }
            Builtin::StrRawPtr | Builtin::SliceRawPtr(_) | Builtin::SliceMutRawPtr(_) => {
                let HirArg::Value(v_e) = &args[0] else {
                    unreachable!();
                };
                let fat = self.lower_expr(v_e)?.unwrap().into_struct_value();
                let ptr = self
                    .builder
                    .build_extract_value(fat, 0, "fat.ptr")
                    .map_err(b_err)?;
                Ok(Some(ptr))
            }
            Builtin::StrFromRaw | Builtin::SliceFromRaw(_) | Builtin::SliceMutFromRaw(_) => {
                let (HirArg::Value(p_e), HirArg::Value(l_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let ptr = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let len = self.lower_expr(l_e)?.unwrap().into_int_value();
                let fat_ty = self.fat_ptr_type();
                let mut fat = fat_ty.get_undef();
                fat = self
                    .builder
                    .build_insert_value(fat, ptr, 0, "fat0")
                    .map_err(b_err)?
                    .into_struct_value();
                fat = self
                    .builder
                    .build_insert_value(fat, len, 1, "fat1")
                    .map_err(b_err)?
                    .into_struct_value();
                Ok(Some(fat.into()))
            }
            Builtin::MemAlloc(ty) => {
                let HirArg::Value(cnt_e) = &args[0] else {
                    unreachable!();
                };
                let count = self.lower_expr(cnt_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self
                    .builder
                    .build_int_mul(count, elem_sz, "alloc.bytes")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ptr = self
                    .builder
                    .build_call(self.alloc_fns.alloc, &[total.into(), ty_al.into()], "alloc")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::MemRealloc(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(o_e), HirArg::Value(n_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let old_c = self.lower_expr(o_e)?.unwrap().into_int_value();
                let new_c = self.lower_expr(n_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let old_b = self
                    .builder
                    .build_int_mul(old_c, elem_sz, "old.bytes")
                    .map_err(b_err)?;
                let new_b = self
                    .builder
                    .build_int_mul(new_c, elem_sz, "new.bytes")
                    .map_err(b_err)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let np = self
                    .builder
                    .build_call(
                        self.alloc_fns.realloc,
                        &[ptr.into(), old_b.into(), new_b.into(), ty_al.into()],
                        "realloc",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let naddr = self
                    .builder
                    .build_ptr_to_int(np, i64_t, "naddr")
                    .map_err(b_err)?;
                Ok(Some(naddr.into()))
            }
            Builtin::MemDealloc(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(c_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let count = self.lower_expr(c_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self
                    .builder
                    .build_int_mul(count, elem_sz, "free.bytes")
                    .map_err(b_err)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                self.builder
                    .build_call(
                        self.alloc_fns.dealloc,
                        &[ptr.into(), total.into(), ty_al.into()],
                        "",
                    )
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::MemRead(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(i_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                let base_ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                let val = self
                    .builder
                    .build_load(elem_ty, elem_ptr, "mread")
                    .map_err(b_err)?;
                Ok(Some(val))
            }
            Builtin::MemWrite(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(i_e), HirArg::Value(v_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                let base_ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                self.lower_expr_into(v_e, elem_ptr)?;
                Ok(None)
            }
            Builtin::MemDropInPlace(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(i_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                if self.hir.ty_needs_drop(ty) {
                    let base_ptr = self
                        .builder
                        .build_int_to_ptr(addr, ptr_t, "p")
                        .map_err(b_err)?;
                    let elem_ty = self.lower_ty(ty);
                    let elem_ptr = unsafe {
                        self.builder
                            .build_gep(elem_ty, base_ptr, &[idx], "ep")
                            .map_err(b_err)?
                    };
                    self.emit_drop_in_place(elem_ptr, ty)?;
                }
                Ok(None)
            }
            Builtin::MemForget(_) => {
                let HirArg::Value(v_e) = &args[0] else {
                    unreachable!();
                };
                let _ = self.lower_expr(v_e)?;
                Ok(None)
            }
            Builtin::MemCopyNonoverlapping(ty) | Builtin::MemCopy(ty) => {
                let (HirArg::Value(s_e), HirArg::Value(d_e), HirArg::Value(c_e)) =
                    (&args[0], &args[1], &args[2])
                else {
                    unreachable!();
                };
                let s_addr = self.lower_expr(s_e)?.unwrap().into_int_value();
                let d_addr = self.lower_expr(d_e)?.unwrap().into_int_value();
                let count = self.lower_expr(c_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let bytes = self
                    .builder
                    .build_int_mul(count, elem_sz, "copy.bytes")
                    .map_err(b_err)?;
                let s_ptr = self
                    .builder
                    .build_int_to_ptr(s_addr, ptr_t, "sp")
                    .map_err(b_err)?;
                let d_ptr = self
                    .builder
                    .build_int_to_ptr(d_addr, ptr_t, "dp")
                    .map_err(b_err)?;
                if matches!(builtin, Builtin::MemCopyNonoverlapping(_)) {
                    self.builder
                        .build_memcpy(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                } else {
                    self.builder
                        .build_memmove(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                }
                Ok(None)
            }
            Builtin::MemZero(ty) => {
                let (HirArg::Value(p_e), HirArg::Value(c_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let count = self.lower_expr(c_e)?.unwrap().into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let bytes = self
                    .builder
                    .build_int_mul(count, elem_sz, "zero.bytes")
                    .map_err(b_err)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "zp")
                    .map_err(b_err)?;
                self.builder
                    .build_memset(ptr, 1, self.ctx.i8_type().const_zero(), bytes)
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::StrPtr | Builtin::SlicePtr(_) | Builtin::SliceMutPtr(_) => {
                let HirArg::Value(v_e) = &args[0] else {
                    unreachable!();
                };
                let fat = self.lower_expr(v_e)?.unwrap().into_struct_value();
                let ptr = self
                    .builder
                    .build_extract_value(fat, 0, "fat.ptr")
                    .map_err(b_err)?
                    .into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "fat.addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::StrLen | Builtin::SliceLen(_) | Builtin::SliceMutLen(_) => {
                let HirArg::Value(v_e) = &args[0] else {
                    unreachable!();
                };
                let fat = self.lower_expr(v_e)?.unwrap().into_struct_value();
                let len = self
                    .builder
                    .build_extract_value(fat, 1, "fat.len")
                    .map_err(b_err)?;
                Ok(Some(len))
            }
            Builtin::StrFromParts
            | Builtin::SliceFromParts(_)
            | Builtin::SliceMutFromParts(_) => {
                let (HirArg::Value(p_e), HirArg::Value(l_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let len = self.lower_expr(l_e)?.unwrap().into_int_value();
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "fp")
                    .map_err(b_err)?;
                let fat_ty = self.fat_ptr_type();
                let mut fat = fat_ty.get_undef();
                fat = self
                    .builder
                    .build_insert_value(fat, ptr, 0, "fat0")
                    .map_err(b_err)?
                    .into_struct_value();
                fat = self
                    .builder
                    .build_insert_value(fat, len, 1, "fat1")
                    .map_err(b_err)?
                    .into_struct_value();
                Ok(Some(fat.into()))
            }
            Builtin::BitAndU64 | Builtin::BitAndU8 | Builtin::BitAndBool => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(self.builder.build_and(l, r, "band").map_err(b_err)?.into()))
            }
            Builtin::BitOrU64 | Builtin::BitOrU8 | Builtin::BitOrBool => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(self.builder.build_or(l, r, "bor").map_err(b_err)?.into()))
            }
            Builtin::BoolToU8 => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let v = self.lower_expr(e)?.unwrap().into_int_value();
                Ok(Some(
                    self.builder
                        .build_int_z_extend(v, self.ctx.i8_type(), "b2u8")
                        .map_err(b_err)?
                        .into(),
                ))
            }
            Builtin::BitXorU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(self.builder.build_xor(l, r, "bxor").map_err(b_err)?.into()))
            }
            Builtin::BitShlU64 | Builtin::BitShlU8 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder.build_left_shift(l, r, "shl").map_err(b_err)?.into(),
                ))
            }
            Builtin::BitShrU64 | Builtin::BitShrU8 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder
                        .build_right_shift(l, r, false, "lshr")
                        .map_err(b_err)?
                        .into(),
                ))
            }
            Builtin::WrappingMulU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder.build_int_mul(l, r, "wmul").map_err(b_err)?.into(),
                ))
            }
            Builtin::WrappingAddU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder.build_int_add(l, r, "wadd").map_err(b_err)?.into(),
                ))
            }
            Builtin::Abort => {
                self.emit_flush_and_trap()?;
                Ok(None)
            }
            Builtin::FmtF64Buf => {
                let (HirArg::Value(v_e), HirArg::Value(p_e), HirArg::Value(d_e), HirArg::Value(c_e)) =
                    (&args[0], &args[1], &args[2], &args[3])
                else {
                    unreachable!();
                };
                let val = self.lower_expr(v_e)?.unwrap();
                let prec = self.lower_expr(p_e)?.unwrap().into_int_value();
                let dst_addr = self.lower_expr(d_e)?.unwrap().into_int_value();
                let cap = self.lower_expr(c_e)?.unwrap().into_int_value();
                let dst_ptr = self
                    .builder
                    .build_int_to_ptr(dst_addr, ptr_t, "f64.dst")
                    .map_err(b_err)?;
                let i32_t = self.ctx.i32_type();
                let has_prec = self
                    .builder
                    .build_int_compare(IntPredicate::SGE, prec, i32_t.const_zero(), "has_prec")
                    .map_err(b_err)?;
                let fn_val = self.current_fn();
                let prec_bb = self.ctx.append_basic_block(fn_val, "fmtf.prec");
                let def_bb = self.ctx.append_basic_block(fn_val, "fmtf.def");
                let merge_bb = self.ctx.append_basic_block(fn_val, "fmtf.merge");
                let res_slot = self.build_entry_alloca(i32_t.into(), "fmtf.n")?;
                self.builder
                    .build_conditional_branch(has_prec, prec_bb, def_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(prec_bb);
                let fmt_p = self
                    .builder
                    .build_global_string_ptr("%.*f", "fmt_f64_p")
                    .map_err(b_err)?;
                let n1 = self
                    .builder
                    .build_call(
                        self.snprintf,
                        &[
                            dst_ptr.into(),
                            cap.into(),
                            fmt_p.as_pointer_value().into(),
                            prec.into(),
                            val.into(),
                        ],
                        "sn1",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                self.builder.build_store(res_slot, n1).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(def_bb);
                let fmt_g = self
                    .builder
                    .build_global_string_ptr("%g", "fmt_f64_g")
                    .map_err(b_err)?;
                let n2 = self
                    .builder
                    .build_call(
                        self.snprintf,
                        &[
                            dst_ptr.into(),
                            cap.into(),
                            fmt_g.as_pointer_value().into(),
                            val.into(),
                        ],
                        "sn2",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                self.builder.build_store(res_slot, n2).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(merge_bb);
                let n_i32 = self
                    .builder
                    .build_load(i32_t, res_slot, "fmtf.nv")
                    .map_err(b_err)?
                    .into_int_value();
                let is_neg = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, n_i32, i32_t.const_zero(), "neg")
                    .map_err(b_err)?;
                let clamped_i32 = self
                    .builder
                    .build_select(is_neg, i32_t.const_zero(), n_i32, "nn")
                    .map_err(b_err)?
                    .into_int_value();
                let n_i64 = self
                    .builder
                    .build_int_z_extend(clamped_i32, i64_t, "n64")
                    .map_err(b_err)?;
                Ok(Some(n_i64.into()))
            }
            Builtin::IoArgc => {
                let i32_t = self.ctx.i32_type();
                let argc = self
                    .builder
                    .build_load(i32_t, self.g_argc.as_pointer_value(), "argc")
                    .map_err(b_err)?
                    .into_int_value();
                let is_neg = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, argc, i32_t.const_zero(), "neg")
                    .map_err(b_err)?;
                let safe = self
                    .builder
                    .build_select(is_neg, i32_t.const_zero(), argc, "argc.s")
                    .map_err(b_err)?
                    .into_int_value();
                let out = self
                    .builder
                    .build_int_z_extend(safe, i64_t, "argc.u")
                    .map_err(b_err)?;
                Ok(Some(out.into()))
            }
            Builtin::IoArgvAt => {
                let HirArg::Value(i_e) = &args[0] else {
                    unreachable!();
                };
                let idx = self.lower_expr(i_e)?.unwrap().into_int_value();
                let argv = self
                    .builder
                    .build_load(ptr_t, self.g_argv.as_pointer_value(), "argv")
                    .map_err(b_err)?
                    .into_pointer_value();
                let slot_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(ptr_t, argv, &[idx], "argv.p")
                        .map_err(b_err)?
                };
                let cstr = self
                    .builder
                    .build_load(ptr_t, slot_ptr, "argv.s")
                    .map_err(b_err)?
                    .into_pointer_value();
                let len = self
                    .builder
                    .build_call(self.strlen, &[cstr.into()], "argv.l")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();
                Ok(Some(self.build_fat_ptr(cstr, len)?))
            }
            Builtin::SimdMatchU8x16 => {
                let (HirArg::Value(p_e), HirArg::Value(b_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let byte = self.lower_expr(b_e)?.unwrap().into_int_value();
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "simd.p")
                    .map_err(b_err)?;
                let v16i8 = self.ctx.i8_type().vec_type(16);
                let load_inst = self
                    .builder
                    .build_load(v16i8, ptr, "simd.v")
                    .map_err(b_err)?;
                if let Some(inst) = load_inst.as_instruction_value() {
                    let _ = inst.set_alignment(1);
                }
                let loaded = load_inst.into_vector_value();
                // Splat `byte` into `<16 x i8>`
                let mut splat = v16i8.get_undef();
                let i32_t = self.ctx.i32_type();
                splat = self
                    .builder
                    .build_insert_element(splat, byte, i32_t.const_zero(), "splat0")
                    .map_err(b_err)?;
                let zero_mask = i32_t.vec_type(16).const_zero();
                let splatted = self
                    .builder
                    .build_shuffle_vector(splat, v16i8.get_undef(), zero_mask, "splat")
                    .map_err(b_err)?;
                let cmp = self
                    .builder
                    .build_int_compare(IntPredicate::EQ, loaded, splatted, "simd.eq")
                    .map_err(b_err)?;
                let mask16 = self
                    .builder
                    .build_bit_cast(cmp, self.ctx.i16_type(), "simd.m16")
                    .map_err(b_err)?
                    .into_int_value();
                let mask32 = self
                    .builder
                    .build_int_z_extend(mask16, i32_t, "simd.m32")
                    .map_err(b_err)?;
                Ok(Some(mask32.into()))
            }
            Builtin::CtzU32 => {
                let HirArg::Value(x_e) = &args[0] else {
                    unreachable!();
                };
                let x = self.lower_expr(x_e)?.unwrap().into_int_value();
                let res = self
                    .builder
                    .build_call(
                        self.llvm_cttz_i32,
                        &[x.into(), self.ctx.bool_type().const_all_ones().into()],
                        "ctz",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(res))
            }
            Builtin::MemReadU64Unaligned => {
                let (HirArg::Value(p_e), HirArg::Value(off_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let off = self.lower_expr(off_e)?.unwrap().into_int_value();
                let sum = self
                    .builder
                    .build_int_add(addr, off, "u64.addr")
                    .map_err(b_err)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(sum, ptr_t, "u64.p")
                    .map_err(b_err)?;
                let val = self
                    .builder
                    .build_load(i64_t, ptr, "u64.v")
                    .map_err(b_err)?;
                if let Some(inst) = val.as_instruction_value() {
                    let _ = inst.set_alignment(1);
                }
                Ok(Some(val))
            }
            Builtin::IoWriteBytes | Builtin::IoWriteStderrBytes => {
                let (HirArg::Value(p_e), HirArg::Value(l_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let addr = self.lower_expr(p_e)?.unwrap().into_int_value();
                let total_len = self.lower_expr(l_e)?.unwrap().into_int_value();
                let base_ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "wb.p")
                    .map_err(b_err)?;
                let i32_t = self.ctx.i32_type();
                let fd_num = if matches!(builtin, Builtin::IoWriteStderrBytes) {
                    2
                } else {
                    1
                };
                let fd1 = i32_t.const_int(fd_num, false);
                let fn_val = self.current_fn();
                let entry_bb = self.builder.get_insert_block().unwrap();
                let loop_bb = self.ctx.append_basic_block(fn_val, "wb.loop");
                let done_bb = self.ctx.append_basic_block(fn_val, "wb.done");
                let has_any = self
                    .builder
                    .build_int_compare(IntPredicate::UGT, total_len, i64_t.const_zero(), "wb.any")
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(has_any, loop_bb, done_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(loop_bb);
                let off_phi = self.builder.build_phi(i64_t, "wb.off").map_err(b_err)?;
                off_phi.add_incoming(&[(&i64_t.const_zero(), entry_bb)]);
                let off = off_phi.as_basic_value().into_int_value();
                let rem = self
                    .builder
                    .build_int_sub(total_len, off, "wb.rem")
                    .map_err(b_err)?;
                let max_chunk = i64_t.const_int(1 << 30, false);
                let is_big = self
                    .builder
                    .build_int_compare(IntPredicate::UGT, rem, max_chunk, "wb.big")
                    .map_err(b_err)?;
                let chunk = self
                    .builder
                    .build_select(is_big, max_chunk, rem, "wb.chunk")
                    .map_err(b_err)?
                    .into_int_value();
                let cur_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(self.ctx.i8_type(), base_ptr, &[off], "wb.cp")
                        .map_err(b_err)?
                };
                #[cfg(windows)]
                let written = {
                    let chunk_i32 = self
                        .builder
                        .build_int_truncate(chunk, i32_t, "wb.c32")
                        .map_err(b_err)?;
                    let w32 = self
                        .builder
                        .build_call(
                            self.os_write,
                            &[fd1.into(), cur_ptr.into(), chunk_i32.into()],
                            "wb.w",
                        )
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap()
                        .into_int_value();
                    self.builder
                        .build_int_s_extend(w32, i64_t, "wb.w64")
                        .map_err(b_err)?
                };
                #[cfg(not(windows))]
                let written = self
                    .builder
                    .build_call(
                        self.os_write,
                        &[fd1.into(), cur_ptr.into(), chunk.into()],
                        "wb.w",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();

                let ok = self
                    .builder
                    .build_int_compare(IntPredicate::SGT, written, i64_t.const_zero(), "wb.ok")
                    .map_err(b_err)?;
                let next_off = self
                    .builder
                    .build_int_add(off, written, "wb.next")
                    .map_err(b_err)?;
                let more = self
                    .builder
                    .build_int_compare(IntPredicate::ULT, next_off, total_len, "wb.more")
                    .map_err(b_err)?;
                let cont = self
                    .builder
                    .build_and(ok, more, "wb.cont")
                    .map_err(b_err)?;
                off_phi.add_incoming(&[(&next_off, loop_bb)]);
                self.builder
                    .build_conditional_branch(cont, loop_bb, done_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(done_bb);
                Ok(None)
            }
            Builtin::HashSeed => {
                let seed = self
                    .builder
                    .build_load(i64_t, self.g_hash_seed.as_pointer_value(), "hseed")
                    .map_err(b_err)?;
                Ok(Some(seed))
            }
            Builtin::FoldedMulU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                let i128_t = self.ctx.i128_type();
                let l128 = self
                    .builder
                    .build_int_z_extend(l, i128_t, "fm.l")
                    .map_err(b_err)?;
                let r128 = self
                    .builder
                    .build_int_z_extend(r, i128_t, "fm.r")
                    .map_err(b_err)?;
                let prod = self
                    .builder
                    .build_int_mul(l128, r128, "fm.p")
                    .map_err(b_err)?;
                let lo = self
                    .builder
                    .build_int_truncate(prod, i64_t, "fm.lo")
                    .map_err(b_err)?;
                let hi128 = self
                    .builder
                    .build_right_shift(prod, i128_t.const_int(64, false), false, "fm.hi128")
                    .map_err(b_err)?;
                let hi = self
                    .builder
                    .build_int_truncate(hi128, i64_t, "fm.hi")
                    .map_err(b_err)?;
                let folded = self.builder.build_xor(lo, hi, "fm.x").map_err(b_err)?;
                Ok(Some(folded.into()))
            }
            Builtin::PtrNull(_) => Ok(Some(ptr_t.const_null().into())),
            Builtin::PtrFromAddr(_) => {
                let HirArg::Value(a_e) = &args[0] else {
                    unreachable!();
                };
                let addr = self.lower_expr(a_e)?.unwrap().into_int_value();
                let p = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "ptr.fa")
                    .map_err(b_err)?;
                Ok(Some(p.into()))
            }
            Builtin::PtrAddr(_) => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                let p = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(p, i64_t, "ptr.addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::PtrIsNull(_) => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                let p = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let is_null = self
                    .builder
                    .build_is_null(p, "ptr.null")
                    .map_err(b_err)?;
                Ok(Some(is_null.into()))
            }
            Builtin::PtrCast(_, _) => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                // LLVM opaque pointers: cast is a no-op at IR level.
                let p = self.lower_expr(p_e)?.unwrap();
                Ok(Some(p))
            }
            Builtin::PtrRead(elem_ty) => {
                let HirArg::Value(p_e) = &args[0] else {
                    unreachable!();
                };
                let p = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let llvm_t = self.lower_ty(elem_ty);
                let val = self.builder.build_load(llvm_t, p, "ptr.rd").map_err(b_err)?;
                Ok(Some(val))
            }
            Builtin::PtrWrite(_) => {
                let (HirArg::Value(p_e), HirArg::Value(v_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let p = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let v = self
                    .lower_expr(v_e)?
                    .unwrap_or_else(|| self.ctx.i8_type().const_zero().into());
                self.builder.build_store(p, v).map_err(b_err)?;
                Ok(None)
            }
            Builtin::PtrOffset(elem_ty) => {
                let (HirArg::Value(p_e), HirArg::Value(n_e)) = (&args[0], &args[1]) else {
                    unreachable!();
                };
                let p = self.lower_expr(p_e)?.unwrap().into_pointer_value();
                let n = self.lower_expr(n_e)?.unwrap().into_int_value();
                let llvm_t = self.lower_ty(elem_ty);
                let out = unsafe {
                    self.builder
                        .build_in_bounds_gep(llvm_t, p, &[n], "ptr.off")
                        .map_err(b_err)?
                };
                Ok(Some(out.into()))
            }
            Builtin::PtrOf(_) => {
                let HirArg::Inout(place) = &args[0] else {
                    unreachable!();
                };
                let p = self.lower_place_ptr(place)?;
                Ok(Some(p.into()))
            }
            Builtin::ThreadJoin
            | Builtin::MutexLock
            | Builtin::MutexTryLock
            | Builtin::MutexUnlock
            | Builtin::RwLockNew
            | Builtin::RwLockRead
            | Builtin::RwLockWrite
            | Builtin::RwLockUnlockRead
            | Builtin::RwLockUnlockWrite
            | Builtin::RwLockFree
            | Builtin::SyncAddrOf(_)
            | Builtin::AtomicLoad(_)
            | Builtin::AtomicFence
            | Builtin::AtomicStore(_)
            | Builtin::AtomicSwap(_)
            | Builtin::AtomicFetchAdd(_)
            | Builtin::AtomicFetchSub(_)
            | Builtin::AtomicCmpXchg(_) => self.lower_sync_builtin(builtin, args),
            Builtin::ParSetThreads
            | Builtin::ParNumThreads
            | Builtin::TaskGroupNew
            | Builtin::TaskGroupWait => self.lower_pool_builtin(builtin, args),
            Builtin::SimdHasAvx2
            | Builtin::PopcntU32
            | Builtin::SimdLoadU64x4
            | Builtin::SimdStoreU64x4
            | Builtin::SimdLoadI64x4
            | Builtin::SimdStoreI64x4
            | Builtin::SimdLoadU32x8
            | Builtin::SimdStoreU32x8
            | Builtin::SimdLoadI32x8
            | Builtin::SimdStoreI32x8
            | Builtin::SimdSplatU64x4
            | Builtin::SimdSplatI64x4
            | Builtin::SimdSplatU32x8
            | Builtin::SimdSplatI32x8
            | Builtin::SimdCmpLtU64x4
            | Builtin::SimdCmpLtI64x4
            | Builtin::SimdCmpLtU32x8
            | Builtin::SimdCmpLtI32x8
            | Builtin::SimdBlendU64x4
            | Builtin::SimdBlendI64x4
            | Builtin::SimdBlendU32x8
            | Builtin::SimdBlendI32x8
            | Builtin::SimdPermuteU64x4
            | Builtin::SimdPermuteI64x4
            | Builtin::SimdPermuteU32x8
            | Builtin::SimdPermuteI32x8
            | Builtin::SimdMovemaskU64x4
            | Builtin::SimdMovemaskI64x4
            | Builtin::SimdMovemaskU32x8
            | Builtin::SimdMovemaskI32x8
            | Builtin::SimdMinU64x4
            | Builtin::SimdMaxU64x4
            | Builtin::SimdMinI64x4
            | Builtin::SimdMaxI64x4
            | Builtin::SimdMinU32x8
            | Builtin::SimdMaxU32x8
            | Builtin::SimdMinI32x8
            | Builtin::SimdMaxI32x8
            | Builtin::SimdCompressStoreU64x4
            | Builtin::SimdCompressStoreI64x4
            | Builtin::SimdCompressStoreU32x8
            | Builtin::SimdCompressStoreI32x8
            | Builtin::SimdCompressStoreRightU64x4
            | Builtin::SimdCompressStoreRightI64x4
            | Builtin::SimdCompressStoreRightU32x8
            | Builtin::SimdCompressStoreRightI32x8 => self.lower_simd_builtin(builtin, args),
            _ => unreachable!("unexpected builtin in lower_stage2_builtin: {builtin:?}"),
        }
    }

    fn lower_two_ints(
        &mut self,
        args: &'a [HirArg],
    ) -> Result<(IntValue<'ctx>, IntValue<'ctx>), CodegenError> {
        let (HirArg::Value(le), HirArg::Value(re)) = (&args[0], &args[1]) else {
            unreachable!();
        };
        let l = self.lower_expr(le)?.unwrap().into_int_value();
        let r = self.lower_expr(re)?.unwrap().into_int_value();
        Ok((l, r))
    }

    /// Lowers sub-slicing (`xs[a..b]`) on `Array[T, N]`, `Slice[T]`, `SliceMut[T]`, or `Str`.
    pub(super) fn lower_slice(
        &mut self,
        base: &'a HirExpr,
        start: Option<&'a HirExpr>,
        end: Option<&'a HirExpr>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let i8_t = self.ctx.i8_type();

        let (data_ptr, total_len, elem_ty, is_str) = match &base.ty {
            Ty::Array { elem, len } => {
                let arr_ptr = if let ks_sema::HirExprKind::Place(p) = &base.kind {
                    self.lower_place_ptr(p)?
                } else {
                    let aty = self.lower_ty(&base.ty);
                    let tmp = self.build_entry_alloca(aty, "sarr.tmp")?;
                    self.lower_expr_into(base, tmp)?;
                    tmp
                };
                (
                    arr_ptr,
                    i64_t.const_int(*len as u64, false),
                    self.lower_ty(elem),
                    false,
                )
            }
            Ty::Slice(elem) | Ty::SliceMut(elem) => {
                let fat = self.lower_expr(base)?.unwrap().into_struct_value();
                let p = self
                    .builder
                    .build_extract_value(fat, 0, "sl.p")
                    .map_err(b_err)?
                    .into_pointer_value();
                let l = self
                    .builder
                    .build_extract_value(fat, 1, "sl.l")
                    .map_err(b_err)?
                    .into_int_value();
                (p, l, self.lower_ty(elem), false)
            }
            Ty::Str => {
                let fat = self.lower_expr(base)?.unwrap().into_struct_value();
                let p = self
                    .builder
                    .build_extract_value(fat, 0, "str.p")
                    .map_err(b_err)?
                    .into_pointer_value();
                let l = self
                    .builder
                    .build_extract_value(fat, 1, "str.l")
                    .map_err(b_err)?
                    .into_int_value();
                (p, l, i8_t.into(), true)
            }
            _ => unreachable!("unsupported slice base type"),
        };

        let s_val = match start {
            Some(se) => self.lower_expr(se)?.unwrap().into_int_value(),
            None => i64_t.const_zero(),
        };
        let e_val = match end {
            Some(ee) => self.lower_expr(ee)?.unwrap().into_int_value(),
            None => total_len,
        };

        // Bounds check: s <= e && e <= total_len
        let s_le_e = self
            .builder
            .build_int_compare(IntPredicate::ULE, s_val, e_val, "s_le_e")
            .map_err(b_err)?;
        let e_le_len = self
            .builder
            .build_int_compare(IntPredicate::ULE, e_val, total_len, "e_le_len")
            .map_err(b_err)?;
        let in_bounds = self
            .builder
            .build_and(s_le_e, e_le_len, "slice.ok")
            .map_err(b_err)?;

        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "slice.ok");
        let oob_bb = self.ctx.append_basic_block(fn_val, "slice.oob");
        self.builder
            .build_conditional_branch(in_bounds, ok_bb, oob_bb)
            .map_err(b_err)?;
        self.builder.position_at_end(oob_bb);
        self.emit_flush_and_trap()?;

        self.builder.position_at_end(ok_bb);
        if is_str {
            // SPEC §10.4: abort if start or end is not on a UTF-8 char boundary.
            for bound in [s_val, e_val] {
                let not_end = self
                    .builder
                    .build_int_compare(IntPredicate::ULT, bound, total_len, "utf8.ne")
                    .map_err(b_err)?;
                let chk_bb = self.ctx.append_basic_block(fn_val, "utf8.chk");
                let cont_bb = self.ctx.append_basic_block(fn_val, "utf8.ok");
                let bad_bb = self.ctx.append_basic_block(fn_val, "utf8.bad");
                self.builder
                    .build_conditional_branch(not_end, chk_bb, cont_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(chk_bb);
                let bp = unsafe {
                    self.builder
                        .build_in_bounds_gep(i8_t, data_ptr, &[bound], "utf8.bp")
                        .map_err(b_err)?
                };
                let b = self
                    .builder
                    .build_load(i8_t, bp, "utf8.b")
                    .map_err(b_err)?
                    .into_int_value();
                let masked = self
                    .builder
                    .build_and(b, i8_t.const_int(0xC0, false), "utf8.m")
                    .map_err(b_err)?;
                let is_cont = self
                    .builder
                    .build_int_compare(
                        IntPredicate::EQ,
                        masked,
                        i8_t.const_int(0x80, false),
                        "utf8.cont",
                    )
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(is_cont, bad_bb, cont_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(bad_bb);
                self.emit_flush_and_trap()?;

                self.builder.position_at_end(cont_bb);
            }
        }

        let new_ptr = unsafe {
            self.builder
                .build_in_bounds_gep(elem_ty, data_ptr, &[s_val], "slice.p")
                .map_err(b_err)?
        };
        let new_len = self
            .builder
            .build_int_sub(e_val, s_val, "slice.len")
            .map_err(b_err)?;
        Ok(Some(self.build_fat_ptr(new_ptr, new_len)?))
    }
}
