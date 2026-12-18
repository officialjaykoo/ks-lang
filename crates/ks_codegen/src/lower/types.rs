use inkwell::context::Context;
use inkwell::types::{BasicType, BasicTypeEnum, StructType};
use inkwell::AddressSpace;

use ks_sema::{HirModule, Ty};

pub(super) struct LlvmTypes<'ctx> {
    pub(super) structs: Vec<StructType<'ctx>>,
    pub(super) enums: Vec<StructType<'ctx>>,
    pub(super) variants: Vec<Vec<StructType<'ctx>>>,
}

pub(super) fn build_llvm_types<'ctx>(ctx: &'ctx Context, hir: &HirModule) -> LlvmTypes<'ctx> {
    let i32_t = ctx.i32_type();
    let i64_t = ctx.i64_type();

    let mut structs: Vec<StructType<'ctx>> = Vec::with_capacity(hir.structs.len());
    for s in &hir.structs {
        structs.push(ctx.opaque_struct_type(&s.name));
    }
    let mut enums: Vec<StructType<'ctx>> = Vec::with_capacity(hir.enums.len());
    for e in &hir.enums {
        enums.push(ctx.opaque_struct_type(&e.name));
    }
    for (idx, s) in hir.structs.iter().enumerate() {
        let field_tys: Vec<BasicTypeEnum<'ctx>> = s
            .fields
            .iter()
            .map(|(_, ty)| lower_basic_ty(ctx, ty, hir, &structs, &enums))
            .collect();
        structs[idx].set_body(&field_tys, false);
    }
    let mut variants: Vec<Vec<StructType<'ctx>>> = Vec::with_capacity(hir.enums.len());
    for (eid, e) in hir.enums.iter().enumerate() {
        let mut v_tys = Vec::with_capacity(e.variants.len());
        let mut max_words: u32 = 0;
        for v in &e.variants {
            let f_tys: Vec<BasicTypeEnum<'ctx>> = v
                .fields
                .iter()
                .map(|(_, ty)| lower_basic_ty(ctx, ty, hir, &structs, &enums))
                .collect();
            let v_struct = ctx.struct_type(&f_tys, false);
            let words = estimate_ty_words(&v.fields, hir);
            if words > max_words {
                max_words = words;
            }
            v_tys.push(v_struct);
        }
        if max_words == 0 {
            enums[eid].set_body(&[i32_t.into()], false);
        } else if max_words == 1 {
            enums[eid].set_body(&[i32_t.into(), i64_t.into()], false);
        } else {
            enums[eid].set_body(&[i32_t.into(), i64_t.array_type(max_words).into()], false);
        }
        variants.push(v_tys);
    }

    LlvmTypes {
        structs,
        enums,
        variants,
    }
}

pub(super) fn estimate_ty_bytes(ty: &Ty, hir: &HirModule) -> u32 {
    let mut active_s = Vec::new();
    let mut active_e = Vec::new();
    estimate_ty_bytes_inner(ty, hir, &mut active_s, &mut active_e)
}

fn estimate_ty_bytes_inner(
    ty: &Ty,
    hir: &HirModule,
    active_s: &mut Vec<usize>,
    active_e: &mut Vec<usize>,
) -> u32 {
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
        | Ty::CFn { .. }
        | Ty::CapturePtr { .. } => 8,
        Ty::I128 | Ty::U128 | Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => 16,
        Ty::BoxedFn { .. } => 24,
        Ty::FnItem(_) | Ty::FnSig { .. } => 1,
        Ty::Closure(cid) => estimate_ty_bytes_inner(
            &Ty::Struct(hir.closures[*cid].env_struct_id),
            hir,
            active_s,
            active_e,
        ),
        Ty::Struct(id) => {
            if active_s.contains(id) {
                return 0;
            }
            active_s.push(*id);
            let total: u32 = hir.structs[*id]
                .fields
                .iter()
                .map(|(_, t)| ((estimate_ty_bytes_inner(t, hir, active_s, active_e) + 7) / 8) * 8)
                .sum();
            active_s.pop();
            total
        }
        Ty::Tuple(elems) => elems
            .iter()
            .map(|t| ((estimate_ty_bytes_inner(t, hir, active_s, active_e) + 7) / 8) * 8)
            .sum(),
        Ty::Enum(id) => {
            if active_e.contains(id) {
                return 8;
            }
            active_e.push(*id);
            let max_v = hir.enums[*id]
                .variants
                .iter()
                .map(|v| estimate_ty_words_inner(&v.fields, hir, active_s, active_e) * 8)
                .max()
                .unwrap_or(0);
            active_e.pop();
            8 + max_v
        }
        Ty::Array { elem, len } => {
            let eb = estimate_ty_bytes_inner(elem, hir, active_s, active_e);
            eb * (*len as u32)
        }
        Ty::Comptime(_) => 0,
    }
}

pub(super) fn estimate_ty_words(fields: &[(String, Ty)], hir: &HirModule) -> u32 {
    let mut active_s = Vec::new();
    let mut active_e = Vec::new();
    estimate_ty_words_inner(fields, hir, &mut active_s, &mut active_e)
}

fn estimate_ty_words_inner(
    fields: &[(String, Ty)],
    hir: &HirModule,
    active_s: &mut Vec<usize>,
    active_e: &mut Vec<usize>,
) -> u32 {
    let bytes: u32 = fields
        .iter()
        .map(|(_, t)| ((estimate_ty_bytes_inner(t, hir, active_s, active_e) + 7) / 8) * 8)
        .sum();
    (bytes + 7) / 8
}

pub(super) fn lower_basic_ty<'ctx>(
    ctx: &'ctx Context,
    ty: &Ty,
    hir: &HirModule,
    struct_types: &[StructType<'ctx>],
    enum_types: &[StructType<'ctx>],
) -> BasicTypeEnum<'ctx> {
    match ty {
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
        Ty::Closure(cid) => struct_types[hir.closures[*cid].env_struct_id].into(),
        Ty::Struct(id) => struct_types[*id].into(),
        Ty::Enum(id) => enum_types[*id].into(),
        Ty::Tuple(elems) => {
            let elem_tys: Vec<BasicTypeEnum<'ctx>> = elems
                .iter()
                .map(|t| lower_basic_ty(ctx, t, hir, struct_types, enum_types))
                .collect();
            ctx.struct_type(&elem_tys, false).into()
        }
        Ty::Array { elem, len } => lower_basic_ty(ctx, elem, hir, struct_types, enum_types)
            .array_type(*len as u32)
            .into(),
        Ty::Comptime(_) => ctx.i8_type().into(),
    }
}
