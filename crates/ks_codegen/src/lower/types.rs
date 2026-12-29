use inkwell::context::Context;
use inkwell::targets::TargetData;
use inkwell::types::{AnyType, BasicType, BasicTypeEnum, StructType};
use inkwell::AddressSpace;

use ks_mir::{MirModule, Ty};

use super::layout::Layouts;

pub(super) struct LlvmTypes<'ctx> {
    pub(super) structs: Vec<StructType<'ctx>>,
    pub(super) struct_field_indices: Vec<Vec<u32>>,
    pub(super) enums: Vec<StructType<'ctx>>,
}

pub(super) fn build_llvm_types<'ctx>(ctx: &'ctx Context, layouts: &Layouts<'_>) -> LlvmTypes<'ctx> {
    let mir = layouts.mir;
    let i8_t = ctx.i8_type();

    let mut structs: Vec<StructType<'ctx>> = Vec::with_capacity(mir.structs.len());
    for s in &mir.structs {
        structs.push(ctx.opaque_struct_type(&s.name));
    }
    let mut enums: Vec<StructType<'ctx>> = Vec::with_capacity(mir.enums.len());
    for e in &mir.enums {
        enums.push(ctx.opaque_struct_type(&e.name));
    }
    let mut struct_field_indices: Vec<Vec<u32>> = Vec::with_capacity(mir.structs.len());
    for (idx, s) in mir.structs.iter().enumerate() {
        let mut field_tys: Vec<BasicTypeEnum<'ctx>> = Vec::with_capacity(s.fields.len());
        let mut field_map: Vec<u32> = Vec::with_capacity(s.fields.len());
        let mut cur_offset: u32 = 0;
        let mut max_align: u32 = s.align.unwrap_or(1);
        let mut max_nat_align: u32 = 1;
        for (_, ty) in &s.fields {
            let (f_size, f_align) = ty_abi_size_align(ty, layouts);
            let f_nat_align = llvm_natural_align(ty, layouts);
            max_align = max_align.max(f_align);
            max_nat_align = max_nat_align.max(f_nat_align);
            let target_offset = align_up(cur_offset, f_align);
            let llvm_cur_offset = align_up(cur_offset, f_nat_align);
            if target_offset > llvm_cur_offset {
                let pad = target_offset - cur_offset;
                field_tys.push(i8_t.array_type(pad).into());
            }
            field_map.push(field_tys.len() as u32);
            field_tys.push(lower_basic_ty(ctx, ty, mir, &structs, &enums));
            cur_offset = target_offset.saturating_add(f_size);
        }
        let target_total = align_up(cur_offset, max_align);
        let llvm_total = align_up(cur_offset, max_nat_align);
        if target_total > llvm_total {
            let pad = target_total - cur_offset;
            field_tys.push(i8_t.array_type(pad).into());
        }
        structs[idx].set_body(&field_tys, false);
        struct_field_indices.push(field_map);
    }
    for (eid, e) in enums.iter().enumerate() {
        e.set_body(&layouts.enum_layout(eid).llvm_body(ctx), false);
    }

    let types = LlvmTypes {
        structs,
        struct_field_indices,
        enums,
    };
    if cfg!(debug_assertions) {
        types.check(layouts);
    }
    types
}

impl LlvmTypes<'_> {
    /// LLVM and `Layouts` agree on sizes and alignments.
    fn check(&self, layouts: &Layouts<'_>) {
        let target = TargetData::create("e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128");
        for (id, t) in self.structs.iter().enumerate() {
            let ours = ty_abi_size_align(&Ty::Struct(id), layouts).0;
            assert_eq!(target.get_abi_size(t), u64::from(ours), "the size of `{}`", layouts.mir.structs[id].shown);
        }
        for (id, t) in self.enums.iter().enumerate() {
            let ours = ty_abi_size_align(&Ty::Enum(id), layouts);
            let llvm = (target.get_abi_size(t) as u32, target.get_abi_alignment(t));
            assert_eq!(llvm, ours, "the size and alignment of `{}`: {}", layouts.mir.enums[id].shown, t.print_to_string());
        }
    }
}

/// Maximum byte size of an aggregate returned directly in registers for internal KS functions
/// (non-`@export`, non-`extern "C"`, non-C-callback). Matches rustc's `Scalar`/`ScalarPair`
/// two-pointer-size (`16 B`) limit on x86-64: 8 B `RegionId[T]`, 16 B `Option[T]` / `(T, U)` /
/// 2-word structs return directly in registers, while 24 B+ aggregates (`List`, `String`,
/// large structs, arrays) keep `sret` for zero-copy `lower_expr_into` placement.
pub(super) const MAX_REG_RET_BYTES: u32 = 16;

/// Maximum leaf scalar fields allowed for direct register return so LLVM SelectionDAG does
/// not explode byte-array aggregates like `Array[u8, 16]` into 16 scalar registers.
const MAX_REG_RET_SCALARS: u32 = 4;

#[inline]
pub(super) fn align_up(offset: u32, align: u32) -> u32 {
    if align <= 1 {
        offset
    } else {
        let rem = offset % align;
        if rem == 0 {
            offset
        } else {
            offset.saturating_add(align - rem)
        }
    }
}

pub(super) fn llvm_natural_align(ty: &Ty, layouts: &Layouts<'_>) -> u32 {
    match ty {
        Ty::Never => unreachable!("sema gives a call that never returns another type"),
        Ty::Unit
        | Ty::Bool
        | Ty::I8
        | Ty::U8
        | Ty::FnItem(_)
        | Ty::FnSig { .. }
        | Ty::Comptime(_) => 1,
        Ty::I16 | Ty::U16 => 2,
        Ty::I32 | Ty::U32 | Ty::F32 | Ty::Char => 4,
        Ty::I64
        | Ty::U64
        | Ty::Isize
        | Ty::Usize
        | Ty::F64
        | Ty::Ptr(_)
        | Ty::CFn { .. }
        | Ty::CapturePtr { .. }
        | Ty::Str
        | Ty::Slice(_)
        | Ty::SliceMut(_)
        | Ty::BoxedFn { .. } => 8,
        Ty::I128 | Ty::U128 => 16,
        Ty::Closure(cid) => llvm_natural_align(&Ty::Struct(layouts.mir.closures[*cid].env_struct_id), layouts),
        Ty::Struct(id) => {
            let mut max_align = 1u32;
            for (_, fty) in &layouts.mir.structs[*id].fields {
                max_align = max_align.max(llvm_natural_align(fty, layouts));
            }
            max_align
        }
        Ty::Tuple(elems) => elems
            .iter()
            .map(|t| llvm_natural_align(t, layouts))
            .max()
            .unwrap_or(1),
        Ty::Enum(id) => layouts.enum_layout(*id).align,
        Ty::Array { elem, .. } => llvm_natural_align(elem, layouts),
        Ty::Simd { elem, len } => {
            let es = ty_abi_size_align(elem, layouts).0;
            es.saturating_mul(*len as u32).min(64)
        }
        Ty::Mask { len, .. } => (*len as u32).min(64),
    }
}

pub(super) fn ty_abi_size_align(ty: &Ty, layouts: &Layouts<'_>) -> (u32, u32) {
    match ty {
        Ty::Never => unreachable!("sema gives a call that never returns another type"),
        Ty::Unit
        | Ty::Bool
        | Ty::I8
        | Ty::U8
        | Ty::FnItem(_)
        | Ty::FnSig { .. }
        | Ty::Comptime(_) => (1, 1),
        Ty::I16 | Ty::U16 => (2, 2),
        Ty::I32 | Ty::U32 | Ty::F32 | Ty::Char => (4, 4),
        Ty::I64
        | Ty::U64
        | Ty::Isize
        | Ty::Usize
        | Ty::F64
        | Ty::Ptr(_)
        | Ty::CFn { .. }
        | Ty::CapturePtr { .. } => (8, 8),
        Ty::I128 | Ty::U128 => (16, 16),
        Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => (16, 8),
        Ty::BoxedFn { .. } => (24, 8),
        Ty::Closure(cid) => ty_abi_size_align(&Ty::Struct(layouts.mir.closures[*cid].env_struct_id), layouts),
        Ty::Struct(id) => {
            let mut offset = 0u32;
            let mut max_align = layouts.mir.structs[*id].align.unwrap_or(1);
            for (_, fty) in &layouts.mir.structs[*id].fields {
                let (fs, fa) = ty_abi_size_align(fty, layouts);
                max_align = max_align.max(fa);
                offset = align_up(offset, fa).saturating_add(fs);
            }
            (align_up(offset, max_align), max_align)
        }
        Ty::Tuple(elems) => {
            let mut offset = 0u32;
            let mut max_align = 1u32;
            for ety in elems {
                let (fs, fa) = ty_abi_size_align(ety, layouts);
                max_align = max_align.max(fa);
                offset = align_up(offset, fa).saturating_add(fs);
            }
            (align_up(offset, max_align), max_align)
        }
        Ty::Enum(id) => {
            let layout = layouts.enum_layout(*id);
            (layout.size, layout.align)
        }
        Ty::Array { elem, len } => {
            let (es, ea) = ty_abi_size_align(elem, layouts);
            (es.saturating_mul(*len as u32), ea)
        }
        Ty::Simd { elem, len } => {
            let (es, _) = ty_abi_size_align(elem, layouts);
            let sz = es.saturating_mul(*len as u32);
            (sz, sz.min(64))
        }
        Ty::Mask { len, .. } => {
            let sz = *len as u32;
            (sz, sz.min(64))
        }
    }
}

fn ty_leaf_scalar_count(ty: &Ty, layouts: &Layouts<'_>) -> u32 {
    match ty {
        Ty::Never => unreachable!("sema gives a call that never returns another type"),
        Ty::Unit
        | Ty::Bool
        | Ty::I8
        | Ty::U8
        | Ty::I16
        | Ty::U16
        | Ty::I32
        | Ty::U32
        | Ty::F32
        | Ty::Char
        | Ty::I64
        | Ty::U64
        | Ty::Isize
        | Ty::Usize
        | Ty::F64
        | Ty::I128
        | Ty::U128
        | Ty::Ptr(_)
        | Ty::CFn { .. }
        | Ty::CapturePtr { .. }
        | Ty::FnItem(_)
        | Ty::FnSig { .. }
        | Ty::Simd { .. }
        | Ty::Mask { .. }
        | Ty::Comptime(_) => 1,
        Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => 2,
        Ty::BoxedFn { .. } => 3,
        Ty::Closure(cid) => ty_leaf_scalar_count(&Ty::Struct(layouts.mir.closures[*cid].env_struct_id), layouts),
        Ty::Struct(id) => {
            let mut total = 0u32;
            for (_, fty) in &layouts.mir.structs[*id].fields {
                total = total.saturating_add(ty_leaf_scalar_count(fty, layouts));
                if total > MAX_REG_RET_SCALARS {
                    break;
                }
            }
            total
        }
        Ty::Tuple(elems) => {
            let mut total = 0u32;
            for ety in elems {
                total = total.saturating_add(ty_leaf_scalar_count(ety, layouts));
                if total > MAX_REG_RET_SCALARS {
                    break;
                }
            }
            total
        }
        Ty::Enum(id) => layouts.enum_layout(*id).pieces(),
        Ty::Array { elem, len } => {
            let ec = ty_leaf_scalar_count(elem, layouts);
            ec.saturating_mul(*len as u32)
        }
    }
}

/// Returns true if an internal KS function returning `ty` should use a hidden `sret` output
/// pointer instead of returning the value directly in registers.
pub(super) fn ty_uses_sret(ty: &Ty, layouts: &Layouts<'_>) -> bool {
    if !ty.is_aggregate() {
        return goes_by_pointer(ty, layouts);
    }
    let (size, _) = ty_abi_size_align(ty, layouts);
    if size > MAX_REG_RET_BYTES {
        return true;
    }
    ty_leaf_scalar_count(ty, layouts) > MAX_REG_RET_SCALARS
}

/// Whether a KS function gets a parameter of this type as a pointer, without `inout`.
pub(super) fn goes_by_pointer(ty: &Ty, layouts: &Layouts<'_>) -> bool {
    ty.is_aggregate() || (layouts.vectors_by_pointer.get() && matches!(ty, Ty::Simd { .. } | Ty::Mask { .. }))
}

/// Single source of truth for whether `f` uses a hidden `sret` output pointer.
/// C-ABI / `@export` / C-callback functions never use KS `sret`.
pub(super) fn fn_uses_sret(f: &ks_mir::MirFn, layouts: &Layouts<'_>) -> bool {
    !f.is_c_abi && f.export_name.is_none() && ty_uses_sret(&f.ret_ty, layouts)
}

pub(super) fn lower_basic_ty<'ctx>(
    ctx: &'ctx Context,
    ty: &Ty,
    mir: &MirModule,
    struct_types: &[StructType<'ctx>],
    enum_types: &[StructType<'ctx>],
) -> BasicTypeEnum<'ctx> {
    match ty {
        Ty::Never => unreachable!("sema gives a call that never returns another type"),
        Ty::Unit | Ty::FnItem(_) | Ty::FnSig { .. } => ctx.i8_type().into(),
        Ty::Bool => ctx.bool_type().into(),
        Ty::I8 | Ty::U8 => ctx.i8_type().into(),
        Ty::I16 | Ty::U16 => ctx.i16_type().into(),
        Ty::I32 | Ty::U32 | Ty::Char => ctx.i32_type().into(),
        Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize => ctx.i64_type().into(),
        Ty::I128 | Ty::U128 => ctx.i128_type().into(),
        Ty::F32 => ctx.f32_type().into(),
        Ty::F64 => ctx.f64_type().into(),
        Ty::Ptr(_) | Ty::CFn { .. } | Ty::CapturePtr { .. } => {
            ctx.ptr_type(AddressSpace::default()).into()
        }
        Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => {
            let ptr_t = ctx.ptr_type(AddressSpace::default());
            let i64_t = ctx.i64_type();
            ctx.struct_type(&[ptr_t.into(), i64_t.into()], false).into()
        }
        Ty::BoxedFn { .. } => {
            let ptr_t = ctx.ptr_type(AddressSpace::default());
            ctx.struct_type(&[ptr_t.into(), ptr_t.into(), ptr_t.into()], false)
                .into()
        }
        Ty::Closure(cid) => struct_types[mir.closures[*cid].env_struct_id].into(),
        Ty::Struct(id) => struct_types[*id].into(),
        Ty::Enum(id) => enum_types[*id].into(),
        Ty::Tuple(elems) => {
            let elem_tys: Vec<BasicTypeEnum<'ctx>> = elems
                .iter()
                .map(|t| lower_basic_ty(ctx, t, mir, struct_types, enum_types))
                .collect();
            ctx.struct_type(&elem_tys, false).into()
        }
        Ty::Array { elem, len } => lower_basic_ty(ctx, elem, mir, struct_types, enum_types)
            .array_type(*len as u32)
            .into(),
        Ty::Simd { elem, len } => match lower_basic_ty(ctx, elem, mir, struct_types, enum_types) {
            BasicTypeEnum::FloatType(ft) => ft.vec_type(*len as u32).into(),
            BasicTypeEnum::IntType(it) => it.vec_type(*len as u32).into(),
            _ => unreachable!("non-primitive SIMD element type"),
        },
        Ty::Mask { len, .. } => ctx.i8_type().vec_type(*len as u32).into(),
        Ty::Comptime(_) => ctx.i8_type().into(),
    }
}
