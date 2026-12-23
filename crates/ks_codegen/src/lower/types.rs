use inkwell::context::Context;
use inkwell::types::{BasicType, BasicTypeEnum, StructType};
use inkwell::AddressSpace;

use ks_mir::{MirModule, Ty};

pub(super) struct LlvmTypes<'ctx> {
    pub(super) structs: Vec<StructType<'ctx>>,
    pub(super) struct_field_indices: Vec<Vec<u32>>,
    pub(super) enums: Vec<StructType<'ctx>>,
    pub(super) variants: Vec<Vec<StructType<'ctx>>>,
}

pub(super) fn build_llvm_types<'ctx>(ctx: &'ctx Context, mir: &MirModule) -> LlvmTypes<'ctx> {
    let i8_t = ctx.i8_type();
    let i32_t = ctx.i32_type();
    let i64_t = ctx.i64_type();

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
            let (f_size, f_align) = ty_abi_size_align(ty, mir);
            let f_nat_align = llvm_natural_align(ty, mir);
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
    let mut variants: Vec<Vec<StructType<'ctx>>> = Vec::with_capacity(mir.enums.len());
    for (eid, e) in mir.enums.iter().enumerate() {
        let mut v_tys = Vec::with_capacity(e.variants.len());
        for v in &e.variants {
            let f_tys: Vec<BasicTypeEnum<'ctx>> = v
                .fields
                .iter()
                .map(|(_, ty)| lower_basic_ty(ctx, ty, mir, &structs, &enums))
                .collect();
            let v_struct = ctx.struct_type(&f_tys, false);
            v_tys.push(v_struct);
        }
        let (words, align) = enum_payload(eid, mir, &mut Vec::new(), &mut Vec::new());
        let payload: BasicTypeEnum<'ctx> = match (words, align) {
            (0, _) => {
                enums[eid].set_body(&[i32_t.into()], false);
                variants.push(v_tys);
                continue;
            }
            (1, 8) => i64_t.into(),
            (w, 8) => i64_t.array_type(w).into(),
            // LLVM aligns a vector to its size, and with it the payload and the enum.
            (w, a) => i64_t.vec_type(a / 8).array_type(w / (a / 8)).into(),
        };
        enums[eid].set_body(&[i32_t.into(), payload], false);
        variants.push(v_tys);
    }

    LlvmTypes {
        structs,
        struct_field_indices,
        enums,
        variants,
    }
}

fn estimate_ty_bytes_inner(
    ty: &Ty,
    mir: &MirModule,
    active_s: &mut Vec<usize>,
    active_e: &mut Vec<usize>,
) -> u32 {
    match ty {
        Ty::Never => unreachable!("sema gives a call that never returns another type"),
        Ty::Unit | Ty::Bool | Ty::I8 | Ty::U8 => 1,
        Ty::I16 | Ty::U16 => 2,
        Ty::I32 | Ty::U32 | Ty::F32 | Ty::Char => 4,
        Ty::I64
        | Ty::U64
        | Ty::Isize
        | Ty::Usize
        | Ty::F64
        | Ty::Ptr(_)
        | Ty::CFn { .. }
        | Ty::CapturePtr { .. } => 8,
        Ty::I128 | Ty::U128 | Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => 16,
        Ty::BoxedFn { .. } => 24,
        Ty::FnItem(_) | Ty::FnSig { .. } => 1,
        Ty::Closure(cid) => estimate_ty_bytes_inner(
            &Ty::Struct(mir.closures[*cid].env_struct_id),
            mir,
            active_s,
            active_e,
        ),
        Ty::Struct(_) => ty_abi_size_align_inner(ty, mir, active_s, active_e).0,
        Ty::Tuple(elems) => elems
            .iter()
            .map(|t| ((estimate_ty_bytes_inner(t, mir, active_s, active_e) + 7) / 8) * 8)
            .sum(),
        Ty::Enum(_) => ty_abi_size_align_inner(ty, mir, active_s, active_e).0,
        Ty::Array { elem, len } => {
            let eb = estimate_ty_bytes_inner(elem, mir, active_s, active_e);
            eb * (*len as u32)
        }
        Ty::Simd { elem, len } => {
            let eb = estimate_ty_bytes_inner(elem, mir, active_s, active_e);
            eb * (*len as u32)
        }
        Ty::Mask { len, .. } => *len as u32,
        Ty::Comptime(_) => 0,
    }
}

/// The size of the payload of an enum in 8-byte words and its alignment, which is at least 8. The
/// payload starts at the first multiple of the alignment after the tag.
fn enum_payload(id: usize, mir: &MirModule, active_s: &mut Vec<usize>, active_e: &mut Vec<usize>) -> (u32, u32) {
    if active_e.contains(&id) {
        return (0, 8);
    }
    active_e.push(id);
    let (mut words, mut align) = (0, 8);
    for v in &mir.enums[id].variants {
        words = estimate_ty_words_inner(&v.fields, mir, active_s, active_e).max(words);
        for (_, t) in &v.fields {
            let natural = llvm_natural_align_inner(t, mir, active_s, active_e);
            align = align.max(natural).max(ty_abi_size_align_inner(t, mir, active_s, active_e).1);
        }
    }
    active_e.pop();
    (align_up(words, align / 8), align)
}

fn estimate_ty_words_inner(
    fields: &[(String, Ty)],
    mir: &MirModule,
    active_s: &mut Vec<usize>,
    active_e: &mut Vec<usize>,
) -> u32 {
    let has_overaligned = fields
        .iter()
        .any(|(_, t)| llvm_natural_align_inner(t, mir, active_s, active_e) > 8);
    if has_overaligned {
        let mut offset = 0u32;
        let mut max_align = 1u32;
        for (_, t) in fields {
            let (fs, fa) = ty_abi_size_align_inner(t, mir, active_s, active_e);
            let na = llvm_natural_align_inner(t, mir, active_s, active_e).max(fa);
            max_align = max_align.max(na);
            offset = align_up(offset, na).saturating_add(fs);
        }
        let total = align_up(offset, max_align);
        return total.div_ceil(8);
    }
    let bytes: u32 = fields
        .iter()
        .map(|(_, t)| ((estimate_ty_bytes_inner(t, mir, active_s, active_e) + 7) / 8) * 8)
        .sum();
    (bytes + 7) / 8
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
fn align_up(offset: u32, align: u32) -> u32 {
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

pub(super) fn ty_abi_size_align(ty: &Ty, mir: &MirModule) -> (u32, u32) {
    let mut active_s = Vec::new();
    let mut active_e = Vec::new();
    ty_abi_size_align_inner(ty, mir, &mut active_s, &mut active_e)
}

pub(super) fn llvm_natural_align(ty: &Ty, mir: &MirModule) -> u32 {
    let mut active_s = Vec::new();
    let mut active_e = Vec::new();
    llvm_natural_align_inner(ty, mir, &mut active_s, &mut active_e)
}

fn llvm_natural_align_inner(
    ty: &Ty,
    mir: &MirModule,
    active_s: &mut Vec<usize>,
    active_e: &mut Vec<usize>,
) -> u32 {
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
        Ty::Closure(cid) => llvm_natural_align_inner(
            &Ty::Struct(mir.closures[*cid].env_struct_id),
            mir,
            active_s,
            active_e,
        ),
        Ty::Struct(id) => {
            if active_s.contains(id) {
                return 1;
            }
            active_s.push(*id);
            let mut max_align = 1u32;
            for (_, fty) in &mir.structs[*id].fields {
                max_align = max_align.max(llvm_natural_align_inner(fty, mir, active_s, active_e));
            }
            active_s.pop();
            max_align
        }
        Ty::Tuple(elems) => elems
            .iter()
            .map(|t| llvm_natural_align_inner(t, mir, active_s, active_e))
            .max()
            .unwrap_or(1),
        Ty::Enum(id) => match enum_payload(*id, mir, active_s, active_e) {
            (0, _) if !active_e.contains(id) => 4,
            (_, align) => align,
        },
        Ty::Array { elem, .. } => llvm_natural_align_inner(elem, mir, active_s, active_e),
        Ty::Simd { elem, len } => {
            let es = ty_abi_size_align_inner(elem, mir, active_s, active_e).0;
            es.saturating_mul(*len as u32).min(64)
        }
        Ty::Mask { len, .. } => (*len as u32).min(64),
    }
}

fn ty_abi_size_align_inner(
    ty: &Ty,
    mir: &MirModule,
    active_s: &mut Vec<usize>,
    active_e: &mut Vec<usize>,
) -> (u32, u32) {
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
        Ty::Closure(cid) => ty_abi_size_align_inner(
            &Ty::Struct(mir.closures[*cid].env_struct_id),
            mir,
            active_s,
            active_e,
        ),
        Ty::Struct(id) => {
            if active_s.contains(id) {
                return (0, 1);
            }
            active_s.push(*id);
            let mut offset = 0u32;
            let mut max_align = mir.structs[*id].align.unwrap_or(1);
            for (_, fty) in &mir.structs[*id].fields {
                let (fs, fa) = ty_abi_size_align_inner(fty, mir, active_s, active_e);
                max_align = max_align.max(fa);
                offset = align_up(offset, fa).saturating_add(fs);
            }
            active_s.pop();
            (align_up(offset, max_align), max_align)
        }
        Ty::Tuple(elems) => {
            let mut offset = 0u32;
            let mut max_align = 1u32;
            for ety in elems {
                let (fs, fa) = ty_abi_size_align_inner(ety, mir, active_s, active_e);
                max_align = max_align.max(fa);
                offset = align_up(offset, fa).saturating_add(fs);
            }
            (align_up(offset, max_align), max_align)
        }
        Ty::Enum(id) => match enum_payload(*id, mir, active_s, active_e) {
            // A recursive enum, which is behind a pointer.
            _ if active_e.contains(id) => (8, 8),
            (0, _) => (4, 4),
            (words, align) => (align.saturating_add(words.saturating_mul(8)), align),
        },
        Ty::Array { elem, len } => {
            let (es, ea) = ty_abi_size_align_inner(elem, mir, active_s, active_e);
            (es.saturating_mul(*len as u32), ea)
        }
        Ty::Simd { elem, len } => {
            let (es, _) = ty_abi_size_align_inner(elem, mir, active_s, active_e);
            let sz = es.saturating_mul(*len as u32);
            (sz, sz.min(64))
        }
        Ty::Mask { len, .. } => {
            let sz = *len as u32;
            (sz, sz.min(64))
        }
    }
}

fn ty_leaf_scalar_count_inner(
    ty: &Ty,
    mir: &MirModule,
    active_s: &mut Vec<usize>,
    active_e: &mut Vec<usize>,
) -> u32 {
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
        Ty::Closure(cid) => ty_leaf_scalar_count_inner(
            &Ty::Struct(mir.closures[*cid].env_struct_id),
            mir,
            active_s,
            active_e,
        ),
        Ty::Struct(id) => {
            if active_s.contains(id) {
                return 0;
            }
            active_s.push(*id);
            let mut total = 0u32;
            for (_, fty) in &mir.structs[*id].fields {
                total = total.saturating_add(ty_leaf_scalar_count_inner(
                    fty, mir, active_s, active_e,
                ));
                if total > MAX_REG_RET_SCALARS {
                    break;
                }
            }
            active_s.pop();
            total
        }
        Ty::Tuple(elems) => {
            let mut total = 0u32;
            for ety in elems {
                total = total.saturating_add(ty_leaf_scalar_count_inner(
                    ety, mir, active_s, active_e,
                ));
                if total > MAX_REG_RET_SCALARS {
                    break;
                }
            }
            total
        }
        Ty::Enum(id) => {
            if active_e.contains(id) {
                return 2;
            }
            active_e.push(*id);
            let max_words = mir.enums[*id]
                .variants
                .iter()
                .map(|v| estimate_ty_words_inner(&v.fields, mir, active_s, active_e))
                .max()
                .unwrap_or(0);
            active_e.pop();
            1u32.saturating_add(max_words)
        }
        Ty::Array { elem, len } => {
            let ec = ty_leaf_scalar_count_inner(elem, mir, active_s, active_e);
            ec.saturating_mul(*len as u32)
        }
    }
}

/// Returns true if an internal KS function returning `ty` should use a hidden `sret` output
/// pointer instead of returning the value directly in registers.
pub(super) fn ty_uses_sret(ty: &Ty, mir: &MirModule) -> bool {
    if !ty.is_aggregate() {
        return false;
    }
    let mut active_s = Vec::new();
    let mut active_e = Vec::new();
    let (size, _) = ty_abi_size_align_inner(ty, mir, &mut active_s, &mut active_e);
    if size > MAX_REG_RET_BYTES {
        return true;
    }
    active_s.clear();
    active_e.clear();
    ty_leaf_scalar_count_inner(ty, mir, &mut active_s, &mut active_e) > MAX_REG_RET_SCALARS
}

/// Single source of truth for whether `f` uses a hidden `sret` output pointer.
/// C-ABI / `@export` / C-callback functions never use KS `sret`.
pub(super) fn fn_uses_sret(f: &ks_mir::MirFn, mir: &MirModule) -> bool {
    !f.is_c_abi && f.export_name.is_none() && ty_uses_sret(&f.ret_ty, mir)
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
