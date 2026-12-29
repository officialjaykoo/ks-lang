use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::BasicType;
use inkwell::values::{BasicValue, BasicValueEnum, GlobalValue, IntValue};
use inkwell::{AddressSpace, AtomicOrdering, AtomicRMWBinOp, IntPredicate};

use ks_mir::{Builtin, Ty};

use crate::CodegenError;

use super::{b_err, Lowerer};

/// The size of the buffer of the standard input: 128 bytes of state, and `__io_stdin_size` in `std/core/io.ks`.
const STDIN_BUF: u32 = 128 + 65536;

/// How often the program asked for memory and gave some back, if it counts that.
pub(in crate::lower) struct Counts<'ctx> {
    pub(in crate::lower) allocs: GlobalValue<'ctx>,
    pub(in crate::lower) deallocs: GlobalValue<'ctx>,
}

impl<'ctx> Counts<'ctx> {
    pub(in crate::lower) fn new(ctx: &'ctx Context, module: &Module<'ctx>) -> Self {
        let i64_t = ctx.i64_type();
        let [allocs, deallocs] = ["__ks_alloc_calls", "__ks_dealloc_calls"].map(|name| {
            let count = module.add_global(i64_t, None, name);
            count.set_linkage(Linkage::Internal);
            count.set_initializer(&i64_t.const_zero());
            count
        });
        Counts { allocs, deallocs }
    }
}

/// From this many bytes on, a buffer of elements starts at a cache line, so that no vector of its elements
/// lies in two lines. `malloc` gives an alignment of 16, which made the plain matmul up to 1.8x
/// slower. Measured: an allocation and its end cost 4 ns more; one pass of `y += a * x` over a
/// block that is off by 16 bytes loses 4 ns for 2 KB, 22 ns for 4 KB.
const LARGE_BLOCK: u64 = 4096;
const CACHE_LINE: u64 = 64;
/// The alignment of a buffer of `size` bytes for elements of a type with `align`. Every
/// allocation, growth and end of such a buffer takes it from the size, so they agree. `__align_for` in `std/core/alloc.ks` is the same.
pub(in crate::lower) fn elems_align<'ctx>(
    builder: &Builder<'ctx>,
    size: IntValue<'ctx>,
    align: IntValue<'ctx>,
) -> Result<IntValue<'ctx>, CodegenError> {
    let int = |n: u64| size.get_type().const_int(n, false);
    let large = builder
        .build_int_compare(IntPredicate::UGE, size, int(LARGE_BLOCK), "is_large")
        .map_err(b_err)?;
    let less = builder
        .build_int_compare(IntPredicate::ULT, align, int(CACHE_LINE), "below_line")
        .map_err(b_err)?;
    let raise = builder.build_and(large, less, "raise").map_err(b_err)?;
    Ok(builder
        .build_select(raise, int(CACHE_LINE), align, "elems_align")
        .map_err(b_err)?
        .into_int_value())
}

/// Whether `is_zero_bits` can look at a value of `ty`: numbers, `bool`, `char`, and structs,
/// tuples and short arrays of them. Not an enum, whose payload may be undefined.
fn zero_bits_known(ty: &Ty, mir: &ks_mir::MirModule) -> bool {
    match ty {
        Ty::Bool | Ty::Char => true,
        Ty::Simd { elem, .. } => zero_bits_known(elem, mir),
        Ty::Array { elem, len } => *len <= 8 && zero_bits_known(elem, mir),
        Ty::Tuple(elems) => elems.iter().all(|t| zero_bits_known(t, mir)),
        Ty::Struct(id) => mir.structs[*id].fields.iter().all(|(_, t)| zero_bits_known(t, mir)),
        _ => ty.is_int() || ty.is_float(),
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Whether all bits of `v` are 0, but for padding. So `-0.0` is not.
    fn is_zero_bits(&self, v: BasicValueEnum<'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let b = &self.builder;
        let is_zero = |n: IntValue<'ctx>| {
            b.build_int_compare(IntPredicate::EQ, n, n.get_type().const_zero(), "zero.bits").map_err(b_err)
        };
        let as_bits = |v: BasicValueEnum<'ctx>, bits: u32| {
            let int = std::num::NonZeroU32::new(bits).expect("a size above 0");
            let int = self.ctx.custom_width_int_type(int).expect("a valid width");
            b.build_bit_cast(v, int, "bits").map(|v| v.into_int_value()).map_err(b_err)
        };
        let mut all = self.ctx.bool_type().const_all_ones();
        match v {
            BasicValueEnum::IntValue(n) => return is_zero(n),
            BasicValueEnum::FloatValue(f) => {
                let bits = if f.get_type() == self.ctx.f32_type() { 32 } else { 64 };
                return is_zero(as_bits(v, bits)?);
            }
            BasicValueEnum::VectorValue(x) => {
                for i in 0..x.get_type().get_size() {
                    let at = self.ctx.i32_type().const_int(u64::from(i), false);
                    let lane = b.build_extract_element(x, at, "lane").map_err(b_err)?;
                    all = b.build_and(all, self.is_zero_bits(lane)?, "zero.all").map_err(b_err)?;
                }
            }
            BasicValueEnum::StructValue(s) => {
                for i in 0..s.get_type().count_fields() {
                    let field = b.build_extract_value(s, i, "field").map_err(b_err)?;
                    all = b.build_and(all, self.is_zero_bits(field)?, "zero.all").map_err(b_err)?;
                }
            }
            BasicValueEnum::ArrayValue(a) => {
                for i in 0..a.get_type().len() {
                    let elem = b.build_extract_value(a, i, "elem").map_err(b_err)?;
                    all = b.build_and(all, self.is_zero_bits(elem)?, "zero.all").map_err(b_err)?;
                }
            }
            _ => return Ok(self.ctx.bool_type().const_zero()),
        }
        Ok(all)
    }

    pub(in crate::lower) fn ty_align(&self, ty: &Ty) -> u64 {
        u64::from(super::types::ty_abi_size_align(ty, self.layouts).1)
    }

    pub(in crate::lower) fn ty_size_i64(&self, ty: &Ty) -> IntValue<'ctx> {
        let lty = self.lower_ty(ty);
        lty.size_of()
            .unwrap_or_else(|| self.ctx.i64_type().const_int(1, false))
    }

    /// `count * size` for an allocation. Stops the program above `i64::MAX`: such a size wraps, or
    /// is more than an object can have.
    fn emit_alloc_bytes(&mut self, count: IntValue<'ctx>, size: IntValue<'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let total = self.builder.build_int_mul(count, size, "alloc.bytes").map_err(b_err)?;
        // A size of 0 allows any count.
        let one = i64_t.const_int(1, false);
        let is_zero = self.builder.build_int_compare(IntPredicate::EQ, size, i64_t.const_zero(), "alloc.zst").map_err(b_err)?;
        let by = self.builder.build_select(is_zero, one, size, "alloc.elem").map_err(b_err)?.into_int_value();
        let most = self.builder.build_int_unsigned_div(i64_t.const_int(i64::MAX as u64, false), by, "alloc.most").map_err(b_err)?;
        let most = self.builder.build_select(is_zero, i64_t.const_all_ones(), most, "alloc.max").map_err(b_err)?.into_int_value();
        let fits = self.builder.build_int_compare(IntPredicate::ULE, count, most, "alloc.fits").map_err(b_err)?;
        if fits.get_zero_extended_constant() == Some(1) {
            return Ok(total);
        }
        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "alloc.ok");
        let big_bb = self.ctx.append_basic_block(fn_val, "alloc.big");
        let br = self.builder.build_conditional_branch(fits, ok_bb, big_bb).map_err(b_err)?;
        self.attach_branch_weights(br, &[2000, 1]);
        self.builder.position_at_end(big_bb);
        self.emit_stop("an allocation of %llu elements with %llu bytes each is too large", &[count, size])?;
        self.builder.position_at_end(ok_bb);
        Ok(total)
    }

    pub(in crate::lower) fn lower_stage2_builtin(
        &mut self,
        builtin: &Builtin,
        args: super::BuiltinArgs<'_, 'ctx>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());

        match builtin {
            Builtin::MemSizeOf(ty) => Ok(Some(self.ty_size_i64(ty).into())),
            Builtin::MemAlignOf(ty) => {
                Ok(Some(i64_t.const_int(self.ty_align(ty), false).into()))
            }
            Builtin::TyIsCopy(ty, may) => Ok(Some(
                self.ctx
                    .bool_type()
                    .const_int(u64::from(*may && !self.mir.ty_needs_drop(ty)), false)
                    .into(),
            )),
            Builtin::IsZeroBits(ty) => {
                let zero = match self.eval_builtin_val_opt(args, 0)? {
                    Some(v) if zero_bits_known(ty, self.mir) => self.is_zero_bits(v)?,
                    _ => self.ctx.bool_type().const_zero(),
                };
                Ok(Some(zero.into()))
            }
            Builtin::TyIsInterior(ty) => {
                let is = ks_mir::ty_has_interior_mutability(ty, self.mir.tables());
                Ok(Some(self.ctx.bool_type().const_int(u64::from(is), false).into()))
            }
            Builtin::TySortKind(ty) => {
                let kind = u64::from(ty.sort_kind());
                Ok(Some(self.ctx.i32_type().const_int(kind, false).into()))
            }
            Builtin::SortDispatchEnabled => Ok(Some(
                self.ctx
                    .bool_type()
                    .const_int(u64::from(self.sort_dispatch), false)
                    .into(),
            )),
            Builtin::SortKeyEncode(ty) => {
                let val = self.eval_builtin_val_opt(args, 0)?;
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
                let sz = self.eval_builtin_val(args, 0)?.into_int_value();
                let sz = self.emit_alloc_bytes(sz, i64_t.const_int(1, false))?;
                let al = self.eval_builtin_val(args, 1)?.into_int_value();
                let ptr = self.call_std_fn(self.memory_fns().alloc, &[sz.into(), al.into()])?.expect("an address");
                Ok(Some(ptr))
            }
            Builtin::MemDeallocRaw => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let sz = self.eval_builtin_val(args, 1)?.into_int_value();
                let al = self.eval_builtin_val(args, 2)?.into_int_value();
                self.call_std_fn(self.memory_fns().dealloc, &[ptr.into(), sz.into(), al.into()])?;
                Ok(None)
            }
            Builtin::CountAlloc | Builtin::CountDealloc => {
                if let Some(counts) = &self.counts {
                    let count = if matches!(builtin, Builtin::CountAlloc) { counts.allocs } else { counts.deallocs };
                    self.builder
                        .build_atomicrmw(AtomicRMWBinOp::Add, count.as_pointer_value(), i64_t.const_int(1, false), AtomicOrdering::Monotonic)
                        .map_err(b_err)?;
                }
                Ok(None)
            }
            Builtin::OutOfMemory => {
                let bytes = self.eval_builtin_val(args, 0)?.into_int_value();
                // The trap ends the program: what follows is never run.
                self.emit_stop_and_go_on("out of memory: an allocation of %llu bytes failed", &[bytes])?;
                Ok(None)
            }
            Builtin::PtrAlloc(ty) | Builtin::PtrAllocZeroed(ty) => {
                let zeroed = matches!(builtin, Builtin::PtrAllocZeroed(_));
                let fns = self.memory_fns();
                let alloc_fn = if zeroed { fns.alloc_zeroed } else { fns.alloc };
                let count = self.eval_builtin_val(args, 0)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self.emit_alloc_bytes(count, elem_sz)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                let ptr = self.call_std_fn(alloc_fn, &[total.into(), ty_al.into()])?.expect("an address");
                Ok(Some(ptr))
            }
            Builtin::PtrRealloc(ty) => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let old_c = self.eval_builtin_val(args, 1)?.into_int_value();
                let new_c = self.eval_builtin_val(args, 2)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let old_b = self
                    .builder
                    .build_int_mul(old_c, elem_sz, "old.bytes")
                    .map_err(b_err)?;
                let new_b = self.emit_alloc_bytes(new_c, elem_sz)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let np = self.call_std_fn(self.memory_fns().realloc, &[ptr.into(), old_b.into(), new_b.into(), ty_al.into()])?.expect("an address");
                Ok(Some(np))
            }
            Builtin::PtrDealloc(ty) => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let count = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self
                    .builder
                    .build_int_mul(count, elem_sz, "free.bytes")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                self.call_std_fn(self.memory_fns().dealloc, &[ptr.into(), total.into(), ty_al.into()])?;
                Ok(None)
            }
            Builtin::PtrReadAt(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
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
            Builtin::PtrReadUnaligned(ty) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let at = self.eval_builtin_val(args, 1)?.into_int_value();
                let p = unsafe { self.builder.build_in_bounds_gep(self.ctx.i8_type(), p, &[at], "up").map_err(b_err)? };
                let val = self.builder.build_load(self.lower_ty(ty), p, "uread").map_err(b_err)?;
                if let Some(load) = val.as_instruction_value() {
                    load.set_alignment(1).map_err(|e| CodegenError(e.to_string()))?;
                }
                Ok(Some(val))
            }
            Builtin::VariantOf(_) => Err(CodegenError("MIR has no call of `VariantOf`".into())),
            Builtin::PtrWriteAt(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                self.eval_builtin_store_into(args, 2, elem_ptr)?;
                Ok(None)
            }
            Builtin::PtrDropInPlace(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                if self.mir.ty_needs_drop(ty) {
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
                let s_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let d_ptr = self.eval_builtin_val(args, 1)?.into_pointer_value();
                let count = self.eval_builtin_val(args, 2)?.into_int_value();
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
            Builtin::PtrPrefetch(ty) => {
                let base = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_ty = self.lower_ty(ty);
                // Not `inbounds`: the index may be out of range, and the address may wrap.
                let at = unsafe { self.builder.build_gep(elem_ty, base, &[idx], "pf.at").map_err(b_err)? };
                let i32_t = self.ctx.i32_type();
                let prefetch = self.module.get_function("llvm.prefetch.p0").unwrap_or_else(|| {
                    let params = [ptr_t.into(), i32_t.into(), i32_t.into(), i32_t.into()];
                    self.module.add_function("llvm.prefetch.p0", self.ctx.void_type().fn_type(&params, false), None)
                });
                // To read, into all caches, data.
                let how = [0, 3, 1].map(|n| i32_t.const_int(n, false).into());
                self.builder.build_call(prefetch, &[at.into(), how[0], how[1], how[2]], "").map_err(b_err)?;
                Ok(None)
            }
            Builtin::PtrOffsetUsize(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_ty = self.lower_ty(ty);
                let out_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "poff")
                        .map_err(b_err)?
                };
                Ok(Some(out_ptr.into()))
            }
            Builtin::StrRawPtr | Builtin::SliceRawPtr(_) | Builtin::SliceMutRawPtr(_) => {
                let fat = self.eval_builtin_val(args, 0)?.into_struct_value();
                let ptr = self
                    .builder
                    .build_extract_value(fat, 0, "fat.ptr")
                    .map_err(b_err)?;
                Ok(Some(ptr))
            }
            Builtin::StrFromRaw | Builtin::SliceFromRaw(_) | Builtin::SliceMutFromRaw(_) => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let len = self.eval_builtin_val(args, 1)?.into_int_value();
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
                let count = self.eval_builtin_val(args, 0)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self.emit_alloc_bytes(count, elem_sz)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                let ptr = self.call_std_fn(self.memory_fns().alloc, &[total.into(), ty_al.into()])?.expect("an address")
                    .into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::MemRealloc(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let old_c = self.eval_builtin_val(args, 1)?.into_int_value();
                let new_c = self.eval_builtin_val(args, 2)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let old_b = self
                    .builder
                    .build_int_mul(old_c, elem_sz, "old.bytes")
                    .map_err(b_err)?;
                let new_b = self.emit_alloc_bytes(new_c, elem_sz)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let np = self.call_std_fn(self.memory_fns().realloc, &[ptr.into(), old_b.into(), new_b.into(), ty_al.into()])?.expect("an address")
                    .into_pointer_value();
                let naddr = self
                    .builder
                    .build_ptr_to_int(np, i64_t, "naddr")
                    .map_err(b_err)?;
                Ok(Some(naddr.into()))
            }
            Builtin::MemDealloc(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let count = self.eval_builtin_val(args, 1)?.into_int_value();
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
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                self.call_std_fn(self.memory_fns().dealloc, &[ptr.into(), total.into(), ty_al.into()])?;
                Ok(None)
            }
            Builtin::MemRead(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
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
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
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
                self.eval_builtin_store_into(args, 2, elem_ptr)?;
                Ok(None)
            }
            Builtin::MemDropInPlace(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                if self.mir.ty_needs_drop(ty) {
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
                let _ = self.eval_builtin_val_opt(args, 0)?;
                Ok(None)
            }
            Builtin::MemCopyNonoverlapping(ty) | Builtin::MemCopy(ty) => {
                let s_addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let d_addr = self.eval_builtin_val(args, 1)?.into_int_value();
                let count = self.eval_builtin_val(args, 2)?.into_int_value();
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
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let count = self.eval_builtin_val(args, 1)?.into_int_value();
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
                let fat = self.eval_builtin_val(args, 0)?.into_struct_value();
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
                let fat = self.eval_builtin_val(args, 0)?.into_struct_value();
                let len = self
                    .builder
                    .build_extract_value(fat, 1, "fat.len")
                    .map_err(b_err)?;
                Ok(Some(len))
            }
            Builtin::StrFromParts
            | Builtin::SliceFromParts(_)
            | Builtin::SliceMutFromParts(_) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let len = self.eval_builtin_val(args, 1)?.into_int_value();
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
                let v = self.eval_builtin_val(args, 0)?.into_int_value();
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
                self.emit_stop("aborted", &[])?;
                Ok(None)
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
                let idx = self.eval_builtin_val(args, 0)?.into_int_value();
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
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let byte = self.eval_builtin_val(args, 1)?.into_int_value();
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
            Builtin::CtzU32 | Builtin::CtzU64 | Builtin::ClzU64 => {
                let x = self.eval_builtin_val(args, 0)?.into_int_value();
                let (cttz, zero_is_poison) = match builtin {
                    Builtin::ClzU64 => (self.llvm_ctlz_i64, false),
                    Builtin::CtzU64 => (self.llvm_cttz_i64, false),
                    _ => (self.llvm_cttz_i32, true),
                };
                let res = self
                    .builder
                    .build_call(
                        cttz,
                        &[x.into(), self.ctx.bool_type().const_int(zero_is_poison as u64, false).into()],
                        "ctz",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(res))
            }
            Builtin::MemReadU64Unaligned => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let off = self.eval_builtin_val(args, 1)?.into_int_value();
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
            Builtin::IoStdout => Ok(Some(super::stdout(self.ctx, self.module, self.builder)?.into())),
            Builtin::IoStdinBuf => {
                let name = "__ks_stdin";
                let buf = self.module.get_global(name).unwrap_or_else(|| {
                    let ty = self.ctx.i8_type().array_type(STDIN_BUF);
                    let g = self.module.add_global(ty, None, name);
                    g.set_linkage(Linkage::Private);
                    g.set_alignment(64);
                    g.set_initializer(&ty.const_zero());
                    g
                });
                let addr = self.builder.build_ptr_to_int(buf.as_pointer_value(), i64_t, "stdin.a").map_err(b_err)?;
                Ok(Some(addr.into()))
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
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let p = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "ptr.fa")
                    .map_err(b_err)?;
                Ok(Some(p.into()))
            }
            Builtin::PtrAddr(_) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(p, i64_t, "ptr.addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::PtrIsNull(_) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let is_null = self
                    .builder
                    .build_is_null(p, "ptr.null")
                    .map_err(b_err)?;
                Ok(Some(is_null.into()))
            }
            Builtin::PtrCast(_, _) => {
                // LLVM opaque pointers: cast is a no-op at IR level.
                let p = self.eval_builtin_val(args, 0)?;
                Ok(Some(p))
            }
            Builtin::PtrRead(elem_ty) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let llvm_t = self.lower_ty(elem_ty);
                let val = self.builder.build_load(llvm_t, p, "ptr.rd").map_err(b_err)?;
                Ok(Some(val))
            }
            Builtin::PtrWrite(_) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let v = self
                    .eval_builtin_val_opt(args, 1)?
                    .unwrap_or_else(|| self.ctx.i8_type().const_zero().into());
                self.builder.build_store(p, v).map_err(b_err)?;
                Ok(None)
            }
            Builtin::PtrOffset(elem_ty) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let n = self.eval_builtin_val(args, 1)?.into_int_value();
                let llvm_t = self.lower_ty(elem_ty);
                let out = unsafe {
                    self.builder
                        .build_in_bounds_gep(llvm_t, p, &[n], "ptr.off")
                        .map_err(b_err)?
                };
                Ok(Some(out.into()))
            }
            Builtin::PtrOf(_) => {
                let p = self.eval_builtin_ptr(args, 0)?;
                Ok(Some(p.into()))
            }
            Builtin::ThreadJoin
            | Builtin::SpinHint
            | Builtin::TaskPark
            | Builtin::TaskCurrent
            | Builtin::Cancels
            | Builtin::TaskRun
            | Builtin::SchedState
            | Builtin::ThreadBlocks
            | Builtin::CallC
            | Builtin::ThreadYield
            | Builtin::SyncAddrOf(_)
            | Builtin::AtomicLoad(_)
            | Builtin::AtomicFence
            | Builtin::AtomicStore(_)
            | Builtin::AtomicSwap(_)
            | Builtin::AtomicFetchAdd(_)
            | Builtin::AtomicFetchSub(_)
            | Builtin::AtomicCmpXchg(_) => self.lower_sync_builtin(builtin, args),
            Builtin::TaskGroupNew => unreachable!("a call of its own"),
            Builtin::SimdHasAvx2
            | Builtin::PopcntU32
            | Builtin::SimdLoadU32x8
            | Builtin::SimdStoreU32x8
            | Builtin::SimdPermuteU32x8 => self.lower_simd_builtin(builtin, args),
            _ => unreachable!("unexpected builtin in lower_stage2_builtin: {builtin:?}"),
        }
    }

    fn lower_two_ints(
        &mut self,
        args: super::BuiltinArgs<'_, 'ctx>,
    ) -> Result<(IntValue<'ctx>, IntValue<'ctx>), CodegenError> {
        let l = self.eval_builtin_val(args, 0)?.into_int_value();
        let r = self.eval_builtin_val(args, 1)?.into_int_value();
        Ok((l, r))
    }
}
