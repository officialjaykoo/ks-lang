use std::ffi::c_char;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::context::AsContextRef;
use inkwell::module::Linkage;
use inkwell::types::{BasicMetadataTypeEnum, BasicType, FunctionType};
use inkwell::values::{AsValueRef, BasicMetadataValueEnum, BasicValue, FunctionValue};
use inkwell::{AddressSpace, AtomicOrdering, IntPredicate};

use ks_sema::{HirFn, HirModule, MvTarget, Ty};
use ks_syntax::ParamConv;

use crate::{CodegenError, TargetCpu};

use super::{b_err, ty_can_alias, ty_has_interior_mutability, types, Lowerer};

/// x86-64-v3 feature set (AVX2 + FMA + BMI1/2 + F16C + LZCNT + MOVBE + POPCNT + SSE4.2).
pub(crate) const MV_AVX2_FEATURES: &str =
    "+sse4.2,+popcnt,+avx,+avx2,+fma,+bmi,+bmi2,+f16c,+lzcnt,+movbe,+xsave";

/// x86-64-v4 feature set (x86-64-v3 + AVX-512 F/BW/CD/DQ/VL).
pub(crate) const MV_AVX512_FEATURES: &str =
    "+sse4.2,+popcnt,+avx,+avx2,+fma,+bmi,+bmi2,+f16c,+lzcnt,+movbe,+xsave,+avx512f,+avx512bw,+avx512cd,+avx512dq,+avx512vl";

#[derive(Clone)]
pub(in crate::lower) struct MvCloneCtx {
    pub(in crate::lower) suffix: String,
    pub(in crate::lower) cpu: String,
    pub(in crate::lower) features: String,
    pub(in crate::lower) has_avx2: bool,
}

pub(in crate::lower) fn is_simd_or_mask(ty: &Ty) -> bool {
    matches!(ty, Ty::Simd { .. } | Ty::Mask { .. })
}

/// Returns the runtime-dispatched feature sets needed above `target_cpu` in priority order
/// (`Avx512` before `Avx2`). Returns empty when targeting `Native`, non-x86-64, or when the
/// baseline CPU already guarantees every requested feature set.
pub(in crate::lower) fn active_mv_targets(
    requested: &[MvTarget],
    target_cpu: TargetCpu,
    is_x86_64: bool,
) -> Vec<MvTarget> {
    if !is_x86_64 || target_cpu == TargetCpu::Native {
        return Vec::new();
    }
    let mut out = Vec::new();
    if requested.contains(&MvTarget::Avx512) && !target_cpu.has_avx512() {
        out.push(MvTarget::Avx512);
    }
    if requested.contains(&MvTarget::Avx2) && !target_cpu.has_avx2() {
        out.push(MvTarget::Avx2);
    }
    out
}

fn build_fn_type<'ctx>(
    lowerer: &Lowerer<'_, 'ctx>,
    f: &HirFn,
    indirect_vec: bool,
) -> (FunctionType<'ctx>, bool) {
    let ctx = lowerer.ctx;
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let has_sret = types::fn_uses_sret(f, lowerer.hir)
        || (indirect_vec && !f.is_c_abi && is_simd_or_mask(&f.ret_ty));
    let mut param_tys: Vec<BasicMetadataTypeEnum<'ctx>> =
        Vec::with_capacity(f.params.len() + usize::from(has_sret));
    if has_sret {
        param_tys.push(ptr_t.into());
    }
    for p in &f.params {
        if !f.is_c_abi
            && (matches!(p.conv, ParamConv::Inout)
                || p.ty.is_aggregate()
                || (indirect_vec && is_simd_or_mask(&p.ty)))
        {
            param_tys.push(ptr_t.into());
        } else {
            param_tys.push(lowerer.lower_ty(&p.ty).into());
        }
    }
    let fn_ty = if has_sret || f.ret_ty == Ty::Unit {
        ctx.void_type().fn_type(&param_tys, false)
    } else {
        lowerer.lower_ty(&f.ret_ty).fn_type(&param_tys, false)
    };
    (fn_ty, has_sret)
}

fn copy_ks_fn_param_attrs<'ctx>(
    ctx: &'ctx inkwell::context::Context,
    hir: &HirModule,
    f: &HirFn,
    fn_val: FunctionValue<'ctx>,
    has_sret: bool,
    indirect_vec: bool,
) {
    let noalias_id = Attribute::get_named_enum_kind_id("noalias");
    let readonly_id = Attribute::get_named_enum_kind_id("readonly");
    let nounwind_id = Attribute::get_named_enum_kind_id("nounwind");
    fn_val.add_attribute(
        AttributeLoc::Function,
        ctx.create_enum_attribute(nounwind_id, 0),
    );
    if !f.is_c_abi && f.export_name.is_none() {
        let p_off = u32::from(has_sret);
        if has_sret {
            fn_val.add_attribute(
                AttributeLoc::Param(0),
                ctx.create_enum_attribute(noalias_id, 0),
            );
        }
        for (i, p) in f.params.iter().enumerate() {
            let pidx = i as u32 + p_off;
            if f.has_shared_ref_param && i == 1 {
                continue;
            }
            if matches!(p.conv, ParamConv::Inout) {
                if !ty_can_alias(&p.ty, hir) {
                    fn_val.add_attribute(
                        AttributeLoc::Param(pidx),
                        ctx.create_enum_attribute(noalias_id, 0),
                    );
                }
            } else if p.ty.is_aggregate() {
                if !ty_can_alias(&p.ty, hir) {
                    fn_val.add_attribute(
                        AttributeLoc::Param(pidx),
                        ctx.create_enum_attribute(noalias_id, 0),
                    );
                }
                if matches!(p.conv, ParamConv::Let) && !ty_has_interior_mutability(&p.ty, hir) {
                    fn_val.add_attribute(
                        AttributeLoc::Param(pidx),
                        ctx.create_enum_attribute(readonly_id, 0),
                    );
                }
            } else if indirect_vec && is_simd_or_mask(&p.ty) {
                fn_val.add_attribute(
                    AttributeLoc::Param(pidx),
                    ctx.create_enum_attribute(noalias_id, 0),
                );
                fn_val.add_attribute(
                    AttributeLoc::Param(pidx),
                    ctx.create_enum_attribute(readonly_id, 0),
                );
            }
        }
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Resolves an outlined internal helper (`__par_kernel_*`, `__par_combine_*`, `__closure_*`)
    /// to a clone carrying the active multiversion clone's `target-cpu`/`target-features`,
    /// queuing it to be lowered once the enclosing clone finishes.
    pub(in crate::lower) fn resolve_mv_helper(&mut self, fid: usize) -> FunctionValue<'ctx> {
        let Some(mv) = self.cur_mv_clone.clone() else {
            return self.fn_values[fid];
        };
        let key = (fid, mv.suffix.clone());
        if let Some(&existing) = self.mv_helper_clones.get(&key) {
            return existing;
        }
        let f = &self.hir.functions[fid];
        let (fn_ty, has_sret) = build_fn_type(self, f, false);
        let clone_name = format!("{}.__mv_{}", f.name, mv.suffix);
        let helper_fn = self
            .module
            .add_function(&clone_name, fn_ty, Some(Linkage::Private));
        copy_ks_fn_param_attrs(self.ctx, self.hir, f, helper_fn, has_sret, false);
        helper_fn.add_attribute(
            AttributeLoc::Function,
            self.ctx.create_string_attribute("target-cpu", &mv.cpu),
        );
        helper_fn.add_attribute(
            AttributeLoc::Function,
            self.ctx
                .create_string_attribute("target-features", &mv.features),
        );
        self.mv_helper_clones.insert(key, helper_fn);
        self.pending_mv_helpers.push((fid, helper_fn, mv));
        helper_fn
    }

    pub(in crate::lower) fn mv_trampoline_name(&self, base: String) -> String {
        if let Some(ref mv) = self.cur_mv_clone {
            format!("{base}.__mv_{}", mv.suffix)
        } else {
            base
        }
    }

    pub(in crate::lower) fn stamp_mv_attrs_if_active(&self, fn_val: FunctionValue<'ctx>) {
        if let Some(ref mv) = self.cur_mv_clone {
            fn_val.add_attribute(
                AttributeLoc::Function,
                self.ctx.create_string_attribute("target-cpu", &mv.cpu),
            );
            fn_val.add_attribute(
                AttributeLoc::Function,
                self.ctx
                    .create_string_attribute("target-features", &mv.features),
            );
        }
    }

    pub(in crate::lower) fn flush_pending_mv_helpers(&mut self) -> Result<(), CodegenError> {
        let saved_has_avx2 = self.has_avx2;
        let saved_mv = self.cur_mv_clone.take();
        while let Some((fid, helper_fn, mv_ctx)) = self.pending_mv_helpers.pop() {
            let f = &self.hir.functions[fid];
            let clone_name = helper_fn.get_name().to_string_lossy().into_owned();
            self.has_avx2 = mv_ctx.has_avx2;
            self.cur_mv_clone = Some(mv_ctx);
            match &self.mir.functions[fid].body {
                ks_mir::MirFnBody::Mir(mir_body) => {
                    self.lower_mir_fn_with_opts(f, mir_body, helper_fn, Some(&clone_name), false)?;
                }
                ks_mir::MirFnBody::Unlowered { reason } => {
                    return Err(CodegenError(format!(
                        "MIR lowering unsupported for multiversion helper `{}`: {reason}",
                        f.name
                    )));
                }
            }
        }
        self.has_avx2 = saved_has_avx2;
        self.cur_mv_clone = saved_mv;
        Ok(())
    }
}

/// Emits `define private { i32, i32, i32, i32 } @__ks_x86_cpuid(i32 %leaf, i32 %subleaf)`.
fn emit_x86_cpuid_fn<'ctx>(lowerer: &Lowerer<'_, 'ctx>) -> FunctionValue<'ctx> {
    if let Some(existing) = lowerer.module.get_function("__ks_x86_cpuid") {
        return existing;
    }
    let ctx = lowerer.ctx;
    let i32_t = ctx.i32_type();
    let ret_st = ctx.struct_type(&[i32_t.into(), i32_t.into(), i32_t.into(), i32_t.into()], false);
    let fn_ty = ret_st.fn_type(&[i32_t.into(), i32_t.into()], false);
    let fn_val = lowerer
        .module
        .add_function("__ks_x86_cpuid", fn_ty, Some(Linkage::Private));
    unsafe {
        use llvm_sys::core::*;
        let ctx_ref = ctx.as_ctx_ref();
        let i32_ref = LLVMInt32TypeInContext(ctx_ref);
        let mut fields = [i32_ref, i32_ref, i32_ref, i32_ref];
        let ret_ref = LLVMStructTypeInContext(ctx_ref, fields.as_mut_ptr(), 4, 0);
        let mut params = [i32_ref, i32_ref];
        let asm_fn_ty = LLVMFunctionType(ret_ref, params.as_mut_ptr(), 2, 0);
        let asm_str = "cpuid";
        let constraints = "={eax},={ebx},={ecx},={edx},{eax},{ecx},~{dirflag},~{fpsr},~{flags}";
        let asm_val = LLVMGetInlineAsm(
            asm_fn_ty,
            asm_str.as_ptr() as *const c_char,
            asm_str.len(),
            constraints.as_ptr() as *const c_char,
            constraints.len(),
            0,
            0,
            llvm_sys::LLVMInlineAsmDialect::LLVMInlineAsmDialectATT,
            0,
        );
        let fn_ref = fn_val.as_value_ref();
        let entry = LLVMAppendBasicBlockInContext(ctx_ref, fn_ref, c"entry".as_ptr());
        let b = LLVMCreateBuilderInContext(ctx_ref);
        LLVMPositionBuilderAtEnd(b, entry);
        let mut call_args = [LLVMGetParam(fn_ref, 0), LLVMGetParam(fn_ref, 1)];
        let res = LLVMBuildCall2(
            b,
            asm_fn_ty,
            asm_val,
            call_args.as_mut_ptr(),
            2,
            c"cpuid".as_ptr(),
        );
        LLVMBuildRet(b, res);
        LLVMDisposeBuilder(b);
    }
    fn_val
}

/// Emits `define private i32 @__ks_x86_xgetbv(i32 %xcr)` (returns XCR0 low 32 bits in EAX).
fn emit_x86_xgetbv_fn<'ctx>(lowerer: &Lowerer<'_, 'ctx>) -> FunctionValue<'ctx> {
    if let Some(existing) = lowerer.module.get_function("__ks_x86_xgetbv") {
        return existing;
    }
    let ctx = lowerer.ctx;
    let i32_t = ctx.i32_type();
    let fn_ty = i32_t.fn_type(&[i32_t.into()], false);
    let fn_val = lowerer
        .module
        .add_function("__ks_x86_xgetbv", fn_ty, Some(Linkage::Private));
    unsafe {
        use llvm_sys::core::*;
        let ctx_ref = ctx.as_ctx_ref();
        let i32_ref = LLVMInt32TypeInContext(ctx_ref);
        let mut params = [i32_ref];
        let asm_fn_ty = LLVMFunctionType(i32_ref, params.as_mut_ptr(), 1, 0);
        let asm_str = "xgetbv";
        let constraints = "={eax},{ecx},~{edx},~{dirflag},~{fpsr},~{flags}";
        let asm_val = LLVMGetInlineAsm(
            asm_fn_ty,
            asm_str.as_ptr() as *const c_char,
            asm_str.len(),
            constraints.as_ptr() as *const c_char,
            constraints.len(),
            0,
            0,
            llvm_sys::LLVMInlineAsmDialect::LLVMInlineAsmDialectATT,
            0,
        );
        let fn_ref = fn_val.as_value_ref();
        let entry = LLVMAppendBasicBlockInContext(ctx_ref, fn_ref, c"entry".as_ptr());
        let b = LLVMCreateBuilderInContext(ctx_ref);
        LLVMPositionBuilderAtEnd(b, entry);
        let mut call_args = [LLVMGetParam(fn_ref, 0)];
        let res = LLVMBuildCall2(
            b,
            asm_fn_ty,
            asm_val,
            call_args.as_mut_ptr(),
            1,
            c"xgetbv".as_ptr(),
        );
        LLVMBuildRet(b, res);
        LLVMDisposeBuilder(b);
    }
    fn_val
}

/// Emits `define private i32 @__ks_cpu_level()` returning:
/// - `0`: baseline (x86-64)
/// - `1`: AVX2 (`x86-64-v3`: CPUID + OSXSAVE + XGETBV XMM/YMM + AVX2/FMA/BMI1/BMI2/F16C/MOVBE/POPCNT/LZCNT)
/// - `2`: AVX-512 (`x86-64-v4`: AVX2 + XGETBV opmask/ZMM + AVX512F/BW/CD/DQ/VL)
/// Cached in `@__ks_cpu_level_cache` via monotonic atomic load/store (benign race on init).
pub(in crate::lower) fn emit_x86_cpu_level_fn<'ctx>(
    lowerer: &Lowerer<'_, 'ctx>,
) -> Result<FunctionValue<'ctx>, CodegenError> {
    if let Some(existing) = lowerer.module.get_function("__ks_cpu_level") {
        return Ok(existing);
    }
    let ctx = lowerer.ctx;
    let b = lowerer.builder;
    let i32_t = ctx.i32_type();

    let cpuid_fn = emit_x86_cpuid_fn(lowerer);
    let xgetbv_fn = emit_x86_xgetbv_fn(lowerer);

    let cache = lowerer.module.add_global(i32_t, None, "__ks_cpu_level_cache");
    cache.set_linkage(Linkage::Internal);
    cache.set_initializer(&i32_t.const_int((-1i32) as u64, true));
    cache.set_alignment(4);

    let fn_val = lowerer.module.add_function(
        "__ks_cpu_level",
        i32_t.fn_type(&[], false),
        Some(Linkage::Private),
    );
    let cold_id = Attribute::get_named_enum_kind_id("cold");
    let noinline_id = Attribute::get_named_enum_kind_id("noinline");
    let nounwind_id = Attribute::get_named_enum_kind_id("nounwind");
    fn_val.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(cold_id, 0));
    fn_val.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(noinline_id, 0));
    fn_val.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(nounwind_id, 0));

    let entry = ctx.append_basic_block(fn_val, "entry");
    let cached_bb = ctx.append_basic_block(fn_val, "cached");
    let detect_bb = ctx.append_basic_block(fn_val, "detect");
    let check_xcr_bb = ctx.append_basic_block(fn_val, "check_xcr");
    let check_l7_bb = ctx.append_basic_block(fn_val, "check_l7");
    let check_ext_bb = ctx.append_basic_block(fn_val, "check_ext");
    let store_bb = ctx.append_basic_block(fn_val, "store");

    b.unset_current_debug_location();
    b.position_at_end(entry);
    let cached_v = b
        .build_load(i32_t, cache.as_pointer_value(), "lvl.c")
        .map_err(b_err)?;
    if let Some(iv) = cached_v.as_instruction_value() {
        let _ = iv.set_alignment(4);
        iv.set_atomic_ordering(AtomicOrdering::Monotonic).map_err(b_err)?;
    }
    let cached_i = cached_v.into_int_value();
    let is_cached = b
        .build_int_compare(IntPredicate::SGE, cached_i, i32_t.const_zero(), "is.c")
        .map_err(b_err)?;
    b.build_conditional_branch(is_cached, cached_bb, detect_bb)
        .map_err(b_err)?;

    b.position_at_end(cached_bb);
    b.build_return(Some(&cached_i)).map_err(b_err)?;

    // detect: check max_leaf >= 7 and leaf 1 ECX bits (OSXSAVE, AVX, FMA, SSE4.1, SSE4.2, MOVBE, POPCNT, F16C)
    b.position_at_end(detect_bb);
    let zero = i32_t.const_zero();
    let l0 = b
        .build_call(cpuid_fn, &[zero.into(), zero.into()], "l0")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_struct_value();
    let max_leaf = b
        .build_extract_value(l0, 0, "max_leaf")
        .map_err(b_err)?
        .into_int_value();
    let has_l7 = b
        .build_int_compare(IntPredicate::UGE, max_leaf, i32_t.const_int(7, false), "has.l7")
        .map_err(b_err)?;

    let l1 = b
        .build_call(cpuid_fn, &[i32_t.const_int(1, false).into(), zero.into()], "l1")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_struct_value();
    let l1_ecx = b
        .build_extract_value(l1, 2, "l1.ecx")
        .map_err(b_err)?
        .into_int_value();
    // Bits: 12(FMA) | 19(SSE4.1) | 20(SSE4.2) | 22(MOVBE) | 23(POPCNT) | 27(OSXSAVE) | 28(AVX) | 29(F16C)
    let l1_req = i32_t.const_int(0x38D8_1000, false);
    let l1_masked = b.build_and(l1_ecx, l1_req, "l1.m").map_err(b_err)?;
    let l1_ok = b
        .build_int_compare(IntPredicate::EQ, l1_masked, l1_req, "l1.ok")
        .map_err(b_err)?;
    let can_xgetbv = b.build_and(has_l7, l1_ok, "can.xgetbv").map_err(b_err)?;
    b.build_conditional_branch(can_xgetbv, check_xcr_bb, store_bb)
        .map_err(b_err)?;

    // check_xcr: XGETBV(0) to verify OS saves XMM+YMM (0x6) and optionally opmask+ZMM (0xE6)
    b.position_at_end(check_xcr_bb);
    let xcr0 = b
        .build_call(xgetbv_fn, &[zero.into()], "xcr0")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();
    let ymm_mask = i32_t.const_int(0x6, false);
    let os_ymm = b
        .build_int_compare(
            IntPredicate::EQ,
            b.build_and(xcr0, ymm_mask, "xcr.y").map_err(b_err)?,
            ymm_mask,
            "os.ymm",
        )
        .map_err(b_err)?;
    let zmm_mask = i32_t.const_int(0xE6, false);
    let os_zmm = b
        .build_int_compare(
            IntPredicate::EQ,
            b.build_and(xcr0, zmm_mask, "xcr.z").map_err(b_err)?,
            zmm_mask,
            "os.zmm",
        )
        .map_err(b_err)?;
    b.build_conditional_branch(os_ymm, check_ext_bb, store_bb)
        .map_err(b_err)?;

    // check_ext: verify LZCNT (leaf 0x80000001 ECX bit 5) for full x86-64-v3
    b.position_at_end(check_ext_bb);
    let lext0 = b
        .build_call(
            cpuid_fn,
            &[i32_t.const_int(0x8000_0000, false).into(), zero.into()],
            "lext0",
        )
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_struct_value();
    let max_ext = b
        .build_extract_value(lext0, 0, "max_ext")
        .map_err(b_err)?
        .into_int_value();
    let has_ext1 = b
        .build_int_compare(
            IntPredicate::UGE,
            max_ext,
            i32_t.const_int(0x8000_0001, false),
            "has.ext1",
        )
        .map_err(b_err)?;
    let lext1 = b
        .build_call(
            cpuid_fn,
            &[i32_t.const_int(0x8000_0001, false).into(), zero.into()],
            "lext1",
        )
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_struct_value();
    let ext1_ecx = b
        .build_extract_value(lext1, 2, "ext1.ecx")
        .map_err(b_err)?
        .into_int_value();
    let lzcnt_bit = i32_t.const_int(1 << 5, false);
    let has_lzcnt = b
        .build_int_compare(
            IntPredicate::NE,
            b.build_and(ext1_ecx, lzcnt_bit, "lz.m").map_err(b_err)?,
            zero,
            "has.lzcnt",
        )
        .map_err(b_err)?;
    let ext_ok = b.build_and(has_ext1, has_lzcnt, "ext.ok").map_err(b_err)?;
    b.build_conditional_branch(ext_ok, check_l7_bb, store_bb)
        .map_err(b_err)?;

    // check_l7: CPUID leaf 7 subleaf 0 EBX for AVX2+BMI1+BMI2 (0x0128) and AVX-512 F/DQ/CD/BW/VL (0xD003_0128)
    b.position_at_end(check_l7_bb);
    let l7 = b
        .build_call(cpuid_fn, &[i32_t.const_int(7, false).into(), zero.into()], "l7")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_struct_value();
    let l7_ebx = b
        .build_extract_value(l7, 1, "l7.ebx")
        .map_err(b_err)?
        .into_int_value();
    let v3_req = i32_t.const_int(0x0128, false);
    let has_v3 = b
        .build_int_compare(
            IntPredicate::EQ,
            b.build_and(l7_ebx, v3_req, "v3.m").map_err(b_err)?,
            v3_req,
            "has.v3",
        )
        .map_err(b_err)?;
    let v4_req = i32_t.const_int(0xD003_0128, false);
    let cpu_v4 = b
        .build_int_compare(
            IntPredicate::EQ,
            b.build_and(l7_ebx, v4_req, "v4.m").map_err(b_err)?,
            v4_req,
            "cpu.v4",
        )
        .map_err(b_err)?;
    let has_v4 = b.build_and(cpu_v4, os_zmm, "has.v4").map_err(b_err)?;
    let lvl_v3 = b
        .build_select(has_v3, i32_t.const_int(1, false), zero, "lvl.v3")
        .map_err(b_err)?
        .into_int_value();
    let lvl_final = b
        .build_select(has_v4, i32_t.const_int(2, false), lvl_v3, "lvl.v4")
        .map_err(b_err)?
        .into_int_value();
    b.build_unconditional_branch(store_bb).map_err(b_err)?;

    // store: merge level, atomic store to cache, return
    b.position_at_end(store_bb);
    let phi = b.build_phi(i32_t, "lvl").map_err(b_err)?;
    phi.add_incoming(&[
        (&zero, detect_bb),
        (&zero, check_xcr_bb),
        (&zero, check_ext_bb),
        (&lvl_final, check_l7_bb),
    ]);
    let res = phi.as_basic_value().into_int_value();
    let st = b
        .build_store(cache.as_pointer_value(), res)
        .map_err(b_err)?;
    let _ = st.set_alignment(4);
    st.set_atomic_ordering(AtomicOrdering::Monotonic).map_err(b_err)?;
    b.build_return(Some(&res)).map_err(b_err)?;

    Ok(fn_val)
}

/// Lowers a `@multiversion(...)` function into:
/// - `<name>.__mv_base` (baseline target-cpu/target-features)
/// - `<name>.__mv_avx2` / `<name>.__mv_avx512` (per-clone target-features)
/// - `@__ks_mv_ptr_<name>` (global fn pointer initialized to `@<name>.__mv_resolve`)
/// - `@<name>.__mv_resolve` (one-time CPUID+XGETBV resolver + monotonic atomic store)
/// - `@<name>` (thin dispatcher: monotonic atomic load + indirect call)
#[allow(clippy::too_many_arguments)]
pub(in crate::lower) fn lower_multiversion_fn<'a, 'ctx>(
    lowerer: &mut Lowerer<'a, 'ctx>,
    fn_id: usize,
    f: &'a HirFn,
    dispatcher_fn: FunctionValue<'ctx>,
    active_targets: &[MvTarget],
    base_cpu: &str,
    base_features: &str,
    cpu_level_fn: FunctionValue<'ctx>,
) -> Result<(), CodegenError> {
    let ctx = lowerer.ctx;
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i32_t = ctx.i32_type();
    let i8_t = ctx.i8_type();
    // Pass/return Simd & Mask values via aligned pointers across the internal dispatch boundary
    // so baseline x86-64 (SSE2 ABI) and AVX2/AVX-512 clones never disagree on vector registers.
    let indirect_vec = !f.is_c_abi
        && (is_simd_or_mask(&f.ret_ty)
            || f.params
                .iter()
                .any(|p| !matches!(p.conv, ParamConv::Inout) && is_simd_or_mask(&p.ty)));
    let (fn_ty, has_sret) = build_fn_type(lowerer, f, indirect_vec);
    let is_void_ret = has_sret || f.ret_ty == Ty::Unit;
    let saved_has_avx2 = lowerer.has_avx2;
    let saved_mv = lowerer.cur_mv_clone.take();

    // Helper to declare + stamp + lower one clone (plus any outlined helpers it creates).
    let mut make_clone = |suffix: &str,
                          cpu_str: &str,
                          feat_str: &str,
                          clone_has_avx2: bool|
     -> Result<FunctionValue<'ctx>, CodegenError> {
        let clone_name = format!("{}.__mv_{suffix}", f.name);
        let clone_fn = lowerer
            .module
            .add_function(&clone_name, fn_ty, Some(Linkage::Private));
        copy_ks_fn_param_attrs(ctx, lowerer.hir, f, clone_fn, has_sret, indirect_vec);
        let noinline_id = Attribute::get_named_enum_kind_id("noinline");
        clone_fn.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(noinline_id, 0),
        );
        clone_fn.add_attribute(
            AttributeLoc::Function,
            ctx.create_string_attribute("target-cpu", cpu_str),
        );
        clone_fn.add_attribute(
            AttributeLoc::Function,
            ctx.create_string_attribute("target-features", feat_str),
        );
        lowerer.has_avx2 = clone_has_avx2;
        lowerer.cur_mv_clone = Some(MvCloneCtx {
            suffix: suffix.to_string(),
            cpu: cpu_str.to_string(),
            features: feat_str.to_string(),
            has_avx2: clone_has_avx2,
        });
        match &lowerer.mir.functions[fn_id].body {
            ks_mir::MirFnBody::Mir(mir_body) => {
                lowerer.lower_mir_fn_with_opts(
                    f,
                    mir_body,
                    clone_fn,
                    Some(&clone_name),
                    indirect_vec,
                )?;
            }
            ks_mir::MirFnBody::Unlowered { reason } => {
                return Err(CodegenError(format!(
                    "MIR lowering unsupported for multiversion fn `{}`: {reason}",
                    f.name
                )));
            }
        }
        lowerer.flush_pending_mv_helpers()?;
        Ok(clone_fn)
    };

    let base_clone = make_clone("base", base_cpu, base_features, saved_has_avx2)?;
    let avx2_clone = if active_targets.contains(&MvTarget::Avx2) {
        Some(make_clone("avx2", base_cpu, MV_AVX2_FEATURES, true)?)
    } else {
        None
    };
    let avx512_clone = if active_targets.contains(&MvTarget::Avx512) {
        Some(make_clone("avx512", base_cpu, MV_AVX512_FEATURES, true)?)
    } else {
        None
    };
    lowerer.has_avx2 = saved_has_avx2;
    lowerer.cur_mv_clone = saved_mv;

    // Declare resolver function and global dispatch pointer.
    let resolve_name = format!("{}.__mv_resolve", f.name);
    let resolve_fn = lowerer
        .module
        .add_function(&resolve_name, fn_ty, Some(Linkage::Private));
    copy_ks_fn_param_attrs(ctx, lowerer.hir, f, resolve_fn, has_sret, indirect_vec);
    let cold_id = Attribute::get_named_enum_kind_id("cold");
    let noinline_id = Attribute::get_named_enum_kind_id("noinline");
    resolve_fn.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(cold_id, 0));
    resolve_fn.add_attribute(
        AttributeLoc::Function,
        ctx.create_enum_attribute(noinline_id, 0),
    );
    resolve_fn.add_attribute(
        AttributeLoc::Function,
        ctx.create_string_attribute("target-cpu", base_cpu),
    );
    resolve_fn.add_attribute(
        AttributeLoc::Function,
        ctx.create_string_attribute("target-features", base_features),
    );

    let ptr_global = lowerer
        .module
        .add_global(ptr_t, None, &format!("__ks_mv_ptr_{}", f.name));
    ptr_global.set_linkage(Linkage::Internal);
    ptr_global.set_initializer(&resolve_fn.as_global_value().as_pointer_value());
    ptr_global.set_alignment(8);

    // Emit resolver body.
    let b = lowerer.builder;
    b.unset_current_debug_location();
    let r_entry = ctx.append_basic_block(resolve_fn, "entry");
    b.position_at_end(r_entry);

    let lvl = b
        .build_call(cpu_level_fn, &[], "cpu.lvl")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();

    let mut chosen_ptr = base_clone.as_global_value().as_pointer_value();
    let mut chosen_label = b
        .build_global_string_ptr("baseline", "mv.lbl.base")
        .map_err(b_err)?
        .as_pointer_value();

    if let Some(avx2_fn) = avx2_clone {
        let is_v3 = b
            .build_int_compare(IntPredicate::SGE, lvl, i32_t.const_int(1, false), "is.avx2")
            .map_err(b_err)?;
        chosen_ptr = b
            .build_select(
                is_v3,
                avx2_fn.as_global_value().as_pointer_value(),
                chosen_ptr,
                "mv.p.avx2",
            )
            .map_err(b_err)?
            .into_pointer_value();
        let lbl = b
            .build_global_string_ptr("avx2", "mv.lbl.avx2")
            .map_err(b_err)?
            .as_pointer_value();
        chosen_label = b
            .build_select(is_v3, lbl, chosen_label, "mv.l.avx2")
            .map_err(b_err)?
            .into_pointer_value();
    }
    if let Some(avx512_fn) = avx512_clone {
        let is_v4 = b
            .build_int_compare(
                IntPredicate::SGE,
                lvl,
                i32_t.const_int(2, false),
                "is.avx512",
            )
            .map_err(b_err)?;
        chosen_ptr = b
            .build_select(
                is_v4,
                avx512_fn.as_global_value().as_pointer_value(),
                chosen_ptr,
                "mv.p.avx512",
            )
            .map_err(b_err)?
            .into_pointer_value();
        let lbl = b
            .build_global_string_ptr("avx512", "mv.lbl.avx512")
            .map_err(b_err)?
            .as_pointer_value();
        chosen_label = b
            .build_select(is_v4, lbl, chosen_label, "mv.l.avx512")
            .map_err(b_err)?
            .into_pointer_value();
    }

    // Optional debug trace when KS_MV_DEBUG is set (and not "" or "0").
    let getenv_fn = lowerer.module.get_function("getenv").unwrap_or_else(|| {
        lowerer
            .module
            .add_function("getenv", ptr_t.fn_type(&[ptr_t.into()], false), None)
    });
    let env_key = b
        .build_global_string_ptr("KS_MV_DEBUG", "mv.env")
        .map_err(b_err)?;
    let env_val = b
        .build_call(getenv_fn, &[env_key.as_pointer_value().into()], "mv.dbg")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_pointer_value();
    let is_non_null = b
        .build_is_not_null(env_val, "mv.nn")
        .map_err(b_err)?;
    let dbg_chk_bb = ctx.append_basic_block(resolve_fn, "dbg.chk");
    let dbg_print_bb = ctx.append_basic_block(resolve_fn, "dbg.print");
    let dbg_done_bb = ctx.append_basic_block(resolve_fn, "dbg.done");
    b.build_conditional_branch(is_non_null, dbg_chk_bb, dbg_done_bb)
        .map_err(b_err)?;

    b.position_at_end(dbg_chk_bb);
    let ch0 = b
        .build_load(i8_t, env_val, "mv.c0")
        .map_err(b_err)?
        .into_int_value();
    let not_nul = b
        .build_int_compare(IntPredicate::NE, ch0, i8_t.const_zero(), "mv.n0")
        .map_err(b_err)?;
    let not_zero = b
        .build_int_compare(IntPredicate::NE, ch0, i8_t.const_int(b'0' as u64, false), "mv.nz")
        .map_err(b_err)?;
    let do_print = b.build_and(not_nul, not_zero, "mv.dp").map_err(b_err)?;
    b.build_conditional_branch(do_print, dbg_print_bb, dbg_done_bb)
        .map_err(b_err)?;

    b.position_at_end(dbg_print_bb);
    let fmt = b
        .build_global_string_ptr(&format!("[ks-mv] {} -> %s\n", f.name), "mv.fmt")
        .map_err(b_err)?;
    b.build_call(
        lowerer.printf,
        &[fmt.as_pointer_value().into(), chosen_label.into()],
        "",
    )
    .map_err(b_err)?;
    b.build_call(lowerer.flush_before_trap, &[], "")
        .map_err(b_err)?;
    b.build_unconditional_branch(dbg_done_bb).map_err(b_err)?;

    b.position_at_end(dbg_done_bb);
    let st = b
        .build_store(ptr_global.as_pointer_value(), chosen_ptr)
        .map_err(b_err)?;
    let _ = st.set_alignment(8);
    st.set_atomic_ordering(AtomicOrdering::Monotonic)
        .map_err(b_err)?;

    let r_args: Vec<BasicMetadataValueEnum<'ctx>> = resolve_fn
        .get_param_iter()
        .map(BasicMetadataValueEnum::from)
        .collect();
    let r_call = b
        .build_indirect_call(fn_ty, chosen_ptr, &r_args, "")
        .map_err(b_err)?;
    if is_void_ret {
        b.build_return(None).map_err(b_err)?;
    } else {
        let rv = r_call.try_as_basic_value().basic().unwrap();
        b.build_return(Some(&rv)).map_err(b_err)?;
    }

    // Emit thin dispatcher body on `dispatcher_fn` (`@<name>`).
    let d_entry = ctx.append_basic_block(dispatcher_fn, "entry");
    b.position_at_end(d_entry);
    let fp_val = b
        .build_load(ptr_t, ptr_global.as_pointer_value(), "mv.fp")
        .map_err(b_err)?;
    if let Some(iv) = fp_val.as_instruction_value() {
        let _ = iv.set_alignment(8);
        iv.set_atomic_ordering(AtomicOrdering::Monotonic)
            .map_err(b_err)?;
    }
    let fp = fp_val.into_pointer_value();
    if !indirect_vec {
        let d_args: Vec<BasicMetadataValueEnum<'ctx>> = dispatcher_fn
            .get_param_iter()
            .map(BasicMetadataValueEnum::from)
            .collect();
        let d_call = b
            .build_indirect_call(fn_ty, fp, &d_args, "")
            .map_err(b_err)?;
        if is_void_ret {
            b.build_return(None).map_err(b_err)?;
        } else {
            let rv = d_call.try_as_basic_value().basic().unwrap();
            b.build_return(Some(&rv)).map_err(b_err)?;
        }
    } else {
        let ext_has_sret = types::fn_uses_sret(f, lowerer.hir);
        let mut d_args: Vec<BasicMetadataValueEnum<'ctx>> =
            Vec::with_capacity(f.params.len() + usize::from(has_sret));
        let vec_sret_slot = if !ext_has_sret && is_simd_or_mask(&f.ret_ty) {
            let ret_llvm_ty = lowerer.lower_ty(&f.ret_ty);
            let slot = b.build_alloca(ret_llvm_ty, "mv.sret").map_err(b_err)?;
            let align = lowerer.ty_align(&f.ret_ty) as u32;
            if align > 1 {
                if let Some(iv) = slot.as_instruction() {
                    let _ = iv.set_alignment(align);
                }
            }
            d_args.push(slot.into());
            Some((slot, ret_llvm_ty, align))
        } else {
            if ext_has_sret {
                d_args.push(dispatcher_fn.get_nth_param(0).unwrap().into());
            }
            None
        };
        let ext_p_off = u32::from(ext_has_sret);
        for (i, p) in f.params.iter().enumerate() {
            let pv = dispatcher_fn.get_nth_param(i as u32 + ext_p_off).unwrap();
            if !matches!(p.conv, ParamConv::Inout) && is_simd_or_mask(&p.ty) {
                let p_llvm_ty = lowerer.lower_ty(&p.ty);
                let slot = b.build_alloca(p_llvm_ty, "mv.varg").map_err(b_err)?;
                let align = lowerer.ty_align(&p.ty) as u32;
                if align > 1 {
                    if let Some(iv) = slot.as_instruction() {
                        let _ = iv.set_alignment(align);
                    }
                }
                let st = b.build_store(slot, pv).map_err(b_err)?;
                if align > 1 {
                    let _ = st.set_alignment(align);
                }
                d_args.push(slot.into());
            } else {
                d_args.push(pv.into());
            }
        }
        let d_call = b
            .build_indirect_call(fn_ty, fp, &d_args, "")
            .map_err(b_err)?;
        if let Some((slot, ret_llvm_ty, align)) = vec_sret_slot {
            let rv = b.build_load(ret_llvm_ty, slot, "mv.vret").map_err(b_err)?;
            if align > 1 {
                if let Some(iv) = rv.as_instruction_value() {
                    let _ = iv.set_alignment(align);
                }
            }
            b.build_return(Some(&rv)).map_err(b_err)?;
        } else if ext_has_sret || f.ret_ty == Ty::Unit {
            b.build_return(None).map_err(b_err)?;
        } else {
            let rv = d_call.try_as_basic_value().basic().unwrap();
            b.build_return(Some(&rv)).map_err(b_err)?;
        }
    }

    Ok(())
}
