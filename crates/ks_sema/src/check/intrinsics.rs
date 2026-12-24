use ks_syntax::{CallArg, Expr, ParamConv, Span, TypeArg};

use crate::hir::{Builtin, CastKind, HirArg, HirCallee, HirExpr, HirExprKind, LangItem, Ty};

use super::modules::{TargetKey, PRELUDE_MOD};
use super::{err, FnChecker, SemaError};

pub(super) fn is_prelude_intrinsic(name: &str) -> bool {
    matches!(
        name,
        "__mem_alloc"
            | "__mem_realloc"
            | "__mem_dealloc"
            | "__ptr_alloc"
            | "__ptr_realloc"
            | "__ptr_dealloc"
            | "__ptr_read"
            | "__ptr_write"
            | "__ptr_drop_in_place"
            | "__ptr_copy_nonoverlapping"
            | "__ptr_copy"
            | "__ptr_offset"
            | "__place_at"
            | "__lend"
            | "__str_raw_ptr"
            | "__str_from_raw"
            | "__slice_from_raw"
            | "__slice_mut_from_raw"
            | "__slice_raw_ptr"
            | "__slice_mut_raw_ptr"
            | "__mem_read"
            | "__mem_write"
            | "__mem_drop_in_place"
            | "__mem_forget"
            | "__mem_copy_nonoverlapping"
            | "__mem_copy"
            | "__mem_zero"
            | "__mem_size_of"
            | "__mem_align_of"
            | "__ty_is_copy"
            | "__ty_is_interior"
            | "__ty_sort_kind"
            | "__sort_key_encode"
            | "__sort_dispatch_enabled"
            | "__mem_alloc_raw"
            | "__mem_dealloc_raw"
            | "__alloc_count"
            | "__dealloc_count"
            | "__str_ptr"
            | "__str_len"
            | "__str_from_parts"
            | "__slice_from_parts"
            | "__slice_mut_from_parts"
            | "__slice_ptr"
            | "__slice_len"
            | "__slice_mut_ptr"
            | "__slice_mut_len"
            | "__bit_and_u64"
            | "__bit_or_u64"
            | "__bit_xor_u64"
            | "__bit_shl_u64"
            | "__bit_shr_u64"
            | "__wrapping_mul_u64"
            | "__wrapping_add_u64"
            | "__bit_and_u8"
            | "__bit_or_u8"
            | "__bit_shl_u8"
            | "__bit_shr_u8"
            | "__bit_and_bool"
            | "__bit_or_bool"
            | "__bool_to_u8"
            | "__abort"
            | "__fmt_f64_buf"
            | "__io_argc"
            | "__io_argv_at"
            | "__simd_match_u8x16"
            | "__ctz_u32"
            | "__ctz_u64"
            | "__popcnt_u32"
            | "__simd_has_avx2"
            | "__simd_load_u64x4"
            | "__simd_store_u64x4"
            | "__simd_load_i64x4"
            | "__simd_store_i64x4"
            | "__simd_load_u32x8"
            | "__simd_store_u32x8"
            | "__simd_load_i32x8"
            | "__simd_store_i32x8"
            | "__simd_splat_u64x4"
            | "__simd_splat_i64x4"
            | "__simd_splat_u32x8"
            | "__simd_splat_i32x8"
            | "__simd_cmp_lt_u64x4"
            | "__simd_cmp_lt_i64x4"
            | "__simd_cmp_lt_u32x8"
            | "__simd_cmp_lt_i32x8"
            | "__simd_blend_u64x4"
            | "__simd_blend_i64x4"
            | "__simd_blend_u32x8"
            | "__simd_blend_i32x8"
            | "__simd_permute_u64x4"
            | "__simd_permute_i64x4"
            | "__simd_permute_u32x8"
            | "__simd_permute_i32x8"
            | "__simd_movemask_u64x4"
            | "__simd_movemask_i64x4"
            | "__simd_movemask_u32x8"
            | "__simd_movemask_i32x8"
            | "__simd_min_u64x4"
            | "__simd_max_u64x4"
            | "__simd_min_i64x4"
            | "__simd_max_i64x4"
            | "__simd_min_u32x8"
            | "__simd_max_u32x8"
            | "__simd_min_i32x8"
            | "__simd_max_i32x8"
            | "__simd_compress_store_u64x4"
            | "__simd_compress_store_i64x4"
            | "__simd_compress_store_u32x8"
            | "__simd_compress_store_i32x8"
            | "__simd_compress_store_right_u64x4"
            | "__simd_compress_store_right_i64x4"
            | "__simd_compress_store_right_u32x8"
            | "__simd_compress_store_right_i32x8"
            | "__mem_read_u64_unaligned"
            | "__io_stdin_buf"
            | "__io_write_stderr_bytes"
            | "__hash_seed"
            | "__folded_mul_u64"
            | "__thread_join"
            | "__mutex_lock"
            | "__mutex_trylock"
            | "__mutex_unlock"
            | "__futex_wait"
            | "__futex_wake_one"
            | "__spin_hint"
            | "__thread_yield"
            | "__futex_wake_all"
            | "__rwlock_new"
            | "__rwlock_read"
            | "__rwlock_write"
            | "__rwlock_unlock_read"
            | "__rwlock_unlock_write"
            | "__rwlock_free"
            | "__sync_addr_of"
            | "__atomic_load"
            | "__atomic_fence"
            | "__atomic_store"
            | "__atomic_swap"
            | "__atomic_fetch_add"
            | "__atomic_fetch_sub"
            | "__atomic_cmpxchg"
            | "__tg_create"
            | "__tg_wait"
    )
}

impl<'a, 'm> FnChecker<'a, 'm> {
    pub(super) fn resolve_prelude_intrinsic(
        &mut self,
        callee: &str,
        type_args: &[TypeArg],
        span: Span,
    ) -> Result<(HirCallee, Vec<(ParamConv, Ty)>, Ty), SemaError> {
        if self.mod_id != PRELUDE_MOD {
            return Err(err(
                format!(
                    "compiler intrinsic `{callee}` is internal to the standard library prelude and cannot be called from user code"
                ),
                span,
            ));
        }

        let one_ty = |this: &mut Self| -> Result<Ty, SemaError> {
            let resolved = this.mono.resolve_type_args(this.mod_id, type_args, this.subst)?;
            if resolved.len() != 1 {
                return Err(err(
                    format!("`{callee}` expects 1 type argument, got {}", resolved.len()),
                    span,
                ));
            }
            Ok(resolved.into_iter().next().unwrap())
        };

        let res = match callee {
            "__mem_alloc" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemAlloc(t)),
                    vec![(ParamConv::Let, Ty::Usize)],
                    Ty::Usize,
                )
            }
            "__ptr_alloc" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::PtrAlloc(t.clone())),
                    vec![(ParamConv::Let, Ty::Usize)],
                    Ty::Ptr(Box::new(t)),
                )
            }
            "__ptr_realloc" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrRealloc(t)),
                    vec![
                        (ParamConv::Let, pt.clone()),
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    pt,
                )
            }
            "__ptr_dealloc" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrDealloc(t)),
                    vec![(ParamConv::Let, pt), (ParamConv::Let, Ty::Usize)],
                    Ty::Unit,
                )
            }
            "__ptr_read" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrReadAt(t.clone())),
                    vec![(ParamConv::Let, pt), (ParamConv::Let, Ty::Usize)],
                    t,
                )
            }
            "__ptr_write" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrWriteAt(t.clone())),
                    vec![
                        (ParamConv::Let, pt),
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Sink, t),
                    ],
                    Ty::Unit,
                )
            }
            "__ptr_drop_in_place" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrDropInPlace(t)),
                    vec![(ParamConv::Let, pt), (ParamConv::Let, Ty::Usize)],
                    Ty::Unit,
                )
            }
            "__ptr_copy_nonoverlapping" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrCopyNonoverlapping(t)),
                    vec![
                        (ParamConv::Let, pt.clone()),
                        (ParamConv::Let, pt),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    Ty::Unit,
                )
            }
            "__ptr_copy" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrCopy(t)),
                    vec![
                        (ParamConv::Let, pt.clone()),
                        (ParamConv::Let, pt),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    Ty::Unit,
                )
            }
            // The storage of element `i` as a place, for functions that return `let T` or `inout T`.
            "__place_at" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrOffsetUsize(t.clone())),
                    vec![(ParamConv::Let, pt), (ParamConv::Let, Ty::Usize)],
                    Ty::CapturePtr { ty: Box::new(t), mutable: true },
                )
            }
            // Element `i` as an iterator yields it: the value if it is `Copy`, else a pointer to it.
            "__lend" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                let read = if self.mono.ty_is_copy(&t) { Builtin::PtrReadAt } else { Builtin::PtrOffsetUsize };
                (
                    HirCallee::Builtin(read(t.clone())),
                    vec![(ParamConv::Let, pt), (ParamConv::Let, Ty::Usize)],
                    self.mono.lent_elem(t),
                )
            }
            "__ptr_offset" => {
                let t = one_ty(self)?;
                let pt = Ty::Ptr(Box::new(t.clone()));
                (
                    HirCallee::Builtin(Builtin::PtrOffsetUsize(t)),
                    vec![(ParamConv::Let, pt.clone()), (ParamConv::Let, Ty::Usize)],
                    pt,
                )
            }
            "__str_raw_ptr" => (
                HirCallee::Builtin(Builtin::StrRawPtr),
                vec![(ParamConv::Let, Ty::Str)],
                Ty::Ptr(Box::new(Ty::U8)),
            ),
            "__str_from_raw" => (
                HirCallee::Builtin(Builtin::StrFromRaw),
                vec![
                    (ParamConv::Let, Ty::Ptr(Box::new(Ty::U8))),
                    (ParamConv::Let, Ty::Usize),
                ],
                Ty::Str,
            ),
            "__slice_from_raw" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceFromRaw(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Ptr(Box::new(t.clone()))),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    Ty::Slice(Box::new(t)),
                )
            }
            "__slice_mut_from_raw" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceMutFromRaw(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Ptr(Box::new(t.clone()))),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    Ty::SliceMut(Box::new(t)),
                )
            }
            "__slice_raw_ptr" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceRawPtr(t.clone())),
                    vec![(ParamConv::Let, Ty::Slice(Box::new(t.clone())))],
                    Ty::Ptr(Box::new(t)),
                )
            }
            "__slice_mut_raw_ptr" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceMutRawPtr(t.clone())),
                    vec![(ParamConv::Let, Ty::SliceMut(Box::new(t.clone())))],
                    Ty::Ptr(Box::new(t)),
                )
            }
            "__mem_realloc" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemRealloc(t)),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    Ty::Usize,
                )
            }
            "__mem_dealloc" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemDealloc(t)),
                    vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                    Ty::Unit,
                )
            }
            "__mem_read" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemRead(t.clone())),
                    vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                    t,
                )
            }
            "__mem_write" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemWrite(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Sink, t),
                    ],
                    Ty::Unit,
                )
            }
            "__mem_drop_in_place" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemDropInPlace(t)),
                    vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                    Ty::Unit,
                )
            }
            "__mem_forget" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemForget(t.clone())),
                    vec![(ParamConv::Sink, t)],
                    Ty::Unit,
                )
            }
            "__mem_copy_nonoverlapping" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemCopyNonoverlapping(t)),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    Ty::Unit,
                )
            }
            "__mem_copy" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemCopy(t)),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, Ty::Usize),
                    ],
                    Ty::Unit,
                )
            }
            "__mem_zero" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::MemZero(t)),
                    vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                    Ty::Unit,
                )
            }
            "__mem_size_of" => {
                let t = one_ty(self)?;
                (HirCallee::Builtin(Builtin::MemSizeOf(t)), vec![], Ty::Usize)
            }
            "__mem_align_of" => {
                let t = one_ty(self)?;
                (HirCallee::Builtin(Builtin::MemAlignOf(t)), vec![], Ty::Usize)
            }
            "__ty_is_copy" => {
                let t = one_ty(self)?;
                (HirCallee::Builtin(Builtin::TyIsCopy(t)), vec![], Ty::Bool)
            }
            "__ty_is_interior" => {
                let t = one_ty(self)?;
                (HirCallee::Builtin(Builtin::TyIsInterior(t)), vec![], Ty::Bool)
            }
            "__ty_sort_kind" => {
                let t = one_ty(self)?;
                (HirCallee::Builtin(Builtin::TySortKind(t)), vec![], Ty::I32)
            }
            "__sort_key_encode" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SortKeyEncode(t.clone())),
                    vec![(ParamConv::Let, t)],
                    Ty::U64,
                )
            }
            "__sort_dispatch_enabled" => (
                HirCallee::Builtin(Builtin::SortDispatchEnabled),
                vec![],
                Ty::Bool,
            ),
            "__mem_alloc_raw" => (
                HirCallee::Builtin(Builtin::MemAllocRaw),
                vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                Ty::Ptr(Box::new(Ty::U8)),
            ),
            "__mem_dealloc_raw" => (
                HirCallee::Builtin(Builtin::MemDeallocRaw),
                vec![
                    (ParamConv::Let, Ty::Ptr(Box::new(Ty::U8))),
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Usize),
                ],
                Ty::Unit,
            ),
            "__alloc_count" => (HirCallee::Builtin(Builtin::AllocCount), vec![], Ty::Usize),
            "__dealloc_count" => (HirCallee::Builtin(Builtin::DeallocCount), vec![], Ty::Usize),
            "__str_ptr" => (
                HirCallee::Builtin(Builtin::StrPtr),
                vec![(ParamConv::Let, Ty::Str)],
                Ty::Usize,
            ),
            "__str_len" => (
                HirCallee::Builtin(Builtin::StrLen),
                vec![(ParamConv::Let, Ty::Str)],
                Ty::Usize,
            ),
            "__str_from_parts" => (
                HirCallee::Builtin(Builtin::StrFromParts),
                vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                Ty::Str,
            ),
            "__slice_from_parts" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceFromParts(t.clone())),
                    vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                    Ty::Slice(Box::new(t)),
                )
            }
            "__slice_mut_from_parts" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceMutFromParts(t.clone())),
                    vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                    Ty::SliceMut(Box::new(t)),
                )
            }
            "__slice_ptr" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SlicePtr(t.clone())),
                    vec![(ParamConv::Let, Ty::Slice(Box::new(t)))],
                    Ty::Usize,
                )
            }
            "__slice_len" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceLen(t.clone())),
                    vec![(ParamConv::Let, Ty::Slice(Box::new(t)))],
                    Ty::Usize,
                )
            }
            "__slice_mut_ptr" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceMutPtr(t.clone())),
                    vec![(ParamConv::Let, Ty::SliceMut(Box::new(t)))],
                    Ty::Usize,
                )
            }
            "__slice_mut_len" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SliceMutLen(t.clone())),
                    vec![(ParamConv::Let, Ty::SliceMut(Box::new(t)))],
                    Ty::Usize,
                )
            }
            "__bit_and_u64" => (
                HirCallee::Builtin(Builtin::BitAndU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__bit_or_u64" => (
                HirCallee::Builtin(Builtin::BitOrU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__bit_xor_u64" => (
                HirCallee::Builtin(Builtin::BitXorU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__bit_shl_u64" => (
                HirCallee::Builtin(Builtin::BitShlU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__bit_shr_u64" => (
                HirCallee::Builtin(Builtin::BitShrU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__wrapping_mul_u64" => (
                HirCallee::Builtin(Builtin::WrappingMulU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__wrapping_add_u64" => (
                HirCallee::Builtin(Builtin::WrappingAddU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__bit_and_u8" => (
                HirCallee::Builtin(Builtin::BitAndU8),
                vec![(ParamConv::Let, Ty::U8), (ParamConv::Let, Ty::U8)],
                Ty::U8,
            ),
            "__bit_and_bool" => (
                HirCallee::Builtin(Builtin::BitAndBool),
                vec![(ParamConv::Let, Ty::Bool), (ParamConv::Let, Ty::Bool)],
                Ty::Bool,
            ),
            "__bit_or_bool" => (
                HirCallee::Builtin(Builtin::BitOrBool),
                vec![(ParamConv::Let, Ty::Bool), (ParamConv::Let, Ty::Bool)],
                Ty::Bool,
            ),
            "__bool_to_u8" => (
                HirCallee::Builtin(Builtin::BoolToU8),
                vec![(ParamConv::Let, Ty::Bool)],
                Ty::U8,
            ),
            "__bit_or_u8" => (
                HirCallee::Builtin(Builtin::BitOrU8),
                vec![(ParamConv::Let, Ty::U8), (ParamConv::Let, Ty::U8)],
                Ty::U8,
            ),
            "__bit_shl_u8" => (
                HirCallee::Builtin(Builtin::BitShlU8),
                vec![(ParamConv::Let, Ty::U8), (ParamConv::Let, Ty::U8)],
                Ty::U8,
            ),
            "__bit_shr_u8" => (
                HirCallee::Builtin(Builtin::BitShrU8),
                vec![(ParamConv::Let, Ty::U8), (ParamConv::Let, Ty::U8)],
                Ty::U8,
            ),
            "__abort" => (HirCallee::Builtin(Builtin::Abort), vec![(ParamConv::Let, Ty::Str)], Ty::Unit),
            "__fmt_f64_buf" => (
                HirCallee::Builtin(Builtin::FmtF64Buf),
                vec![
                    (ParamConv::Let, Ty::F64),
                    (ParamConv::Let, Ty::I32),
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Usize),
                ],
                Ty::Usize,
            ),
            "__io_argc" => (HirCallee::Builtin(Builtin::IoArgc), vec![], Ty::Usize),
            "__io_argv_at" => (
                HirCallee::Builtin(Builtin::IoArgvAt),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Str,
            ),
            "__simd_match_u8x16" => (
                HirCallee::Builtin(Builtin::SimdMatchU8x16),
                vec![(ParamConv::Let, Ty::Ptr(Box::new(Ty::U8))), (ParamConv::Let, Ty::U8)],
                Ty::U32,
            ),
            "__ctz_u32" => (
                HirCallee::Builtin(Builtin::CtzU32),
                vec![(ParamConv::Let, Ty::U32)],
                Ty::U32,
            ),
            "__ctz_u64" => (HirCallee::Builtin(Builtin::CtzU64), vec![(ParamConv::Let, Ty::U64)], Ty::U64),
            "__popcnt_u32" => (
                HirCallee::Builtin(Builtin::PopcntU32),
                vec![(ParamConv::Let, Ty::U32)],
                Ty::U32,
            ),
            "__simd_has_avx2" => (HirCallee::Builtin(Builtin::SimdHasAvx2), vec![], Ty::Bool),
            "__simd_load_u64x4" => (
                HirCallee::Builtin(Builtin::SimdLoadU64x4),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Array { elem: Box::new(Ty::U64), len: 4 },
            ),
            "__simd_store_u64x4" => (
                HirCallee::Builtin(Builtin::SimdStoreU64x4),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::U64), len: 4 }),
                ],
                Ty::Unit,
            ),
            "__simd_load_i64x4" => (
                HirCallee::Builtin(Builtin::SimdLoadI64x4),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Array { elem: Box::new(Ty::I64), len: 4 },
            ),
            "__simd_store_i64x4" => (
                HirCallee::Builtin(Builtin::SimdStoreI64x4),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::I64), len: 4 }),
                ],
                Ty::Unit,
            ),
            "__simd_load_u32x8" => (
                HirCallee::Builtin(Builtin::SimdLoadU32x8),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Array { elem: Box::new(Ty::U32), len: 8 },
            ),
            "__simd_store_u32x8" => (
                HirCallee::Builtin(Builtin::SimdStoreU32x8),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::U32), len: 8 }),
                ],
                Ty::Unit,
            ),
            "__simd_load_i32x8" => (
                HirCallee::Builtin(Builtin::SimdLoadI32x8),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Array { elem: Box::new(Ty::I32), len: 8 },
            ),
            "__simd_store_i32x8" => (
                HirCallee::Builtin(Builtin::SimdStoreI32x8),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::I32), len: 8 }),
                ],
                Ty::Unit,
            ),
            "__simd_splat_u64x4" => (
                HirCallee::Builtin(Builtin::SimdSplatU64x4),
                vec![(ParamConv::Let, Ty::U64)],
                Ty::Array { elem: Box::new(Ty::U64), len: 4 },
            ),
            "__simd_splat_i64x4" => (
                HirCallee::Builtin(Builtin::SimdSplatI64x4),
                vec![(ParamConv::Let, Ty::I64)],
                Ty::Array { elem: Box::new(Ty::I64), len: 4 },
            ),
            "__simd_splat_u32x8" => (
                HirCallee::Builtin(Builtin::SimdSplatU32x8),
                vec![(ParamConv::Let, Ty::U32)],
                Ty::Array { elem: Box::new(Ty::U32), len: 8 },
            ),
            "__simd_splat_i32x8" => (
                HirCallee::Builtin(Builtin::SimdSplatI32x8),
                vec![(ParamConv::Let, Ty::I32)],
                Ty::Array { elem: Box::new(Ty::I32), len: 8 },
            ),
            "__simd_cmp_lt_u64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::U64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdCmpLtU64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_cmp_lt_i64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::I64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdCmpLtI64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_cmp_lt_u32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::U32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdCmpLtU32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_cmp_lt_i32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::I32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdCmpLtI32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_blend_u64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::U64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdBlendU64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_blend_i64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::I64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdBlendI64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_blend_u32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::U32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdBlendU32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_blend_i32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::I32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdBlendI32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_permute_u64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::U64), len: 4 };
                let idx = Ty::Array { elem: Box::new(Ty::U32), len: 4 };
                (HirCallee::Builtin(Builtin::SimdPermuteU64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, idx)], v)
            }
            "__simd_permute_i64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::I64), len: 4 };
                let idx = Ty::Array { elem: Box::new(Ty::U32), len: 4 };
                (HirCallee::Builtin(Builtin::SimdPermuteI64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, idx)], v)
            }
            "__simd_permute_u32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::U32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdPermuteU32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_permute_i32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::I32), len: 8 };
                let idx = Ty::Array { elem: Box::new(Ty::U32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdPermuteI32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, idx)], v)
            }
            "__simd_movemask_u64x4" => (
                HirCallee::Builtin(Builtin::SimdMovemaskU64x4),
                vec![(ParamConv::Let, Ty::Array { elem: Box::new(Ty::U64), len: 4 })],
                Ty::U32,
            ),
            "__simd_movemask_i64x4" => (
                HirCallee::Builtin(Builtin::SimdMovemaskI64x4),
                vec![(ParamConv::Let, Ty::Array { elem: Box::new(Ty::I64), len: 4 })],
                Ty::U32,
            ),
            "__simd_movemask_u32x8" => (
                HirCallee::Builtin(Builtin::SimdMovemaskU32x8),
                vec![(ParamConv::Let, Ty::Array { elem: Box::new(Ty::U32), len: 8 })],
                Ty::U32,
            ),
            "__simd_movemask_i32x8" => (
                HirCallee::Builtin(Builtin::SimdMovemaskI32x8),
                vec![(ParamConv::Let, Ty::Array { elem: Box::new(Ty::I32), len: 8 })],
                Ty::U32,
            ),
            "__simd_min_u64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::U64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdMinU64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_max_u64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::U64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdMaxU64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_min_i64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::I64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdMinI64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_max_i64x4" => {
                let v = Ty::Array { elem: Box::new(Ty::I64), len: 4 };
                (HirCallee::Builtin(Builtin::SimdMaxI64x4), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_min_u32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::U32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdMinU32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_max_u32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::U32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdMaxU32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_min_i32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::I32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdMinI32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_max_i32x8" => {
                let v = Ty::Array { elem: Box::new(Ty::I32), len: 8 };
                (HirCallee::Builtin(Builtin::SimdMaxI32x8), vec![(ParamConv::Let, v.clone()), (ParamConv::Let, v.clone())], v)
            }
            "__simd_compress_store_u64x4" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreU64x4),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::U64), len: 4 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__simd_compress_store_i64x4" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreI64x4),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::I64), len: 4 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__simd_compress_store_u32x8" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreU32x8),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::U32), len: 8 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__simd_compress_store_i32x8" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreI32x8),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::I32), len: 8 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__simd_compress_store_right_u64x4" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreRightU64x4),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::U64), len: 4 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__simd_compress_store_right_i64x4" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreRightI64x4),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::I64), len: 4 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__simd_compress_store_right_u32x8" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreRightU32x8),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::U32), len: 8 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__simd_compress_store_right_i32x8" => (
                HirCallee::Builtin(Builtin::SimdCompressStoreRightI32x8),
                vec![
                    (ParamConv::Let, Ty::Usize),
                    (ParamConv::Let, Ty::Array { elem: Box::new(Ty::I32), len: 8 }),
                    (ParamConv::Let, Ty::U32),
                ],
                Ty::Usize,
            ),
            "__mem_read_u64_unaligned" => (
                HirCallee::Builtin(Builtin::MemReadU64Unaligned),
                vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                Ty::U64,
            ),
            "__io_stdin_buf" => (HirCallee::Builtin(Builtin::IoStdinBuf), vec![], Ty::Usize),
            "__io_write_stderr_bytes" => (
                HirCallee::Builtin(Builtin::IoWriteStderrBytes),
                vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__hash_seed" => (HirCallee::Builtin(Builtin::HashSeed), vec![], Ty::U64),
            "__folded_mul_u64" => (
                HirCallee::Builtin(Builtin::FoldedMulU64),
                vec![(ParamConv::Let, Ty::U64), (ParamConv::Let, Ty::U64)],
                Ty::U64,
            ),
            "__thread_join" => (
                HirCallee::Builtin(Builtin::ThreadJoin),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__mutex_lock" => (
                HirCallee::Builtin(Builtin::MutexLock),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__mutex_trylock" => (
                HirCallee::Builtin(Builtin::MutexTryLock),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Bool,
            ),
            "__mutex_unlock" => (
                HirCallee::Builtin(Builtin::MutexUnlock),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__futex_wait" => (
                HirCallee::Builtin(Builtin::FutexWait),
                vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::U32)],
                Ty::Unit,
            ),
            "__futex_wake_one" => (
                HirCallee::Builtin(Builtin::FutexWakeOne),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__futex_wake_all" => (
                HirCallee::Builtin(Builtin::FutexWakeAll),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__spin_hint" => (HirCallee::Builtin(Builtin::SpinHint), vec![], Ty::Unit),
            "__thread_yield" => (HirCallee::Builtin(Builtin::ThreadYield), vec![], Ty::Unit),
            "__rwlock_new" => (HirCallee::Builtin(Builtin::RwLockNew), vec![], Ty::Usize),
            "__rwlock_read" => (
                HirCallee::Builtin(Builtin::RwLockRead),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__rwlock_write" => (
                HirCallee::Builtin(Builtin::RwLockWrite),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__rwlock_unlock_read" => (
                HirCallee::Builtin(Builtin::RwLockUnlockRead),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__rwlock_unlock_write" => (
                HirCallee::Builtin(Builtin::RwLockUnlockWrite),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__rwlock_free" => (
                HirCallee::Builtin(Builtin::RwLockFree),
                vec![(ParamConv::Let, Ty::Usize)],
                Ty::Unit,
            ),
            "__sync_addr_of" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::SyncAddrOf(t.clone())),
                    vec![(ParamConv::Let, t)],
                    Ty::Usize,
                )
            }
            "__atomic_fence" => (
                HirCallee::Builtin(Builtin::AtomicFence),
                vec![(ParamConv::Let, Ty::I32)],
                Ty::Unit,
            ),
            "__atomic_load" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::AtomicLoad(t.clone())),
                    vec![(ParamConv::Let, Ty::Usize), (ParamConv::Let, Ty::I32)],
                    t,
                )
            }
            "__atomic_store" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::AtomicStore(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, t),
                        (ParamConv::Let, Ty::I32),
                    ],
                    Ty::Unit,
                )
            }
            "__atomic_swap" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::AtomicSwap(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, t.clone()),
                        (ParamConv::Let, Ty::I32),
                    ],
                    t,
                )
            }
            "__atomic_fetch_add" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::AtomicFetchAdd(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, t.clone()),
                        (ParamConv::Let, Ty::I32),
                    ],
                    t,
                )
            }
            "__atomic_fetch_sub" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::AtomicFetchSub(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, t.clone()),
                        (ParamConv::Let, Ty::I32),
                    ],
                    t,
                )
            }
            "__atomic_cmpxchg" => {
                let t = one_ty(self)?;
                (
                    HirCallee::Builtin(Builtin::AtomicCmpXchg(t.clone())),
                    vec![
                        (ParamConv::Let, Ty::Usize),
                        (ParamConv::Let, t.clone()),
                        (ParamConv::Let, t.clone()),
                        (ParamConv::Let, Ty::I32),
                        (ParamConv::Let, Ty::I32),
                    ],
                    Ty::Tuple(vec![Ty::Bool, t]),
                )
            }
            "__tg_create" => {
                self.mono.uses_par_pool = true;
                (HirCallee::Builtin(Builtin::TaskGroupNew), vec![], Ty::Usize)
            }
            "__tg_wait" => {
                self.mono.uses_par_pool = true;
                (
                    HirCallee::Builtin(Builtin::TaskGroupWait),
                    vec![(ParamConv::Let, Ty::Usize)],
                    Ty::Unit,
                )
            }
            _ => unreachable!(),
        };
        Ok(res)
    }

    pub(super) fn check_slice_expr(
        &mut self,
        base: &Expr,
        start: Option<&Expr>,
        end: Option<&Expr>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        let base_ty = self.peek_expr_type(base)?;
        let (hir_base, res_ty) = match &base_ty {
            Ty::Array { elem, .. } => {
                let b = self.check_expr(base, Some(&base_ty))?;
                (b, Ty::Slice(elem.clone()))
            }
            Ty::Slice(elem) => {
                let b = self.check_expr(base, Some(&base_ty))?;
                (b, Ty::Slice(elem.clone()))
            }
            Ty::SliceMut(elem) => {
                let b = self.check_expr(base, Some(&base_ty))?;
                (b, Ty::SliceMut(elem.clone()))
            }
            Ty::Str => {
                let b = self.check_expr(base, Some(&Ty::Str))?;
                (b, Ty::Str)
            }
            Ty::Struct(sid) => {
                let view_method = match self.mono.structs[*sid].lang {
                    Some(LangItem::String) => Some("as_str"),
                    Some(LangItem::List | LangItem::Bytes) => Some("as_slice"),
                    _ => None,
                };
                if let Some(mname) = view_method {
                    let tk = TargetKey::from_ty(&base_ty, self.mono).unwrap();
                    let targs = self.mono.target_type_args(&base_ty);
                    let (fid, true) = self
                        .mono
                        .instantiate_inherent_method(
                            self.mod_id,
                            &tk,
                            &base_ty,
                            targs,
                            mname,
                            Vec::new(),
                            span,
                        )?
                        .expect("prelude view method missing")
                    else {
                        unreachable!();
                    };
                    let view_ty = self.mono.fn_sigs[fid].ret_ty.clone();
                    let b = self.check_expr(base, Some(&base_ty))?;
                    let view_expr = HirExpr {
                        kind: HirExprKind::Call {
                            callee: HirCallee::Fn(fid),
                            args: vec![HirArg::Value(b)],
                        },
                        ty: view_ty.clone(),
                        span: base.span,
                    };
                    (view_expr, view_ty)
                } else {
                    return Err(err(
                        format!(
                            "cannot slice type `{}`",
                            base_ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        span,
                    ));
                }
            }
            _ => {
                return Err(err(
                    format!(
                        "cannot slice type `{}`",
                        base_ty.display(&self.mono.structs, &self.mono.enums)
                    ),
                    span,
                ));
            }
        };

        let hir_start = match start {
            Some(s) => {
                let hs = self.check_expr(s, Some(&Ty::Usize))?;
                if hs.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "slice start index must be `usize`, found `{}`",
                            hs.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        s.span,
                    ));
                }
                Some(Box::new(hs))
            }
            None => None,
        };
        let hir_end = match end {
            Some(e) => {
                let he = self.check_expr(e, Some(&Ty::Usize))?;
                if he.ty != Ty::Usize {
                    return Err(err(
                        format!(
                            "slice end index must be `usize`, found `{}`",
                            he.ty.display(&self.mono.structs, &self.mono.enums)
                        ),
                        e.span,
                    ));
                }
                Some(Box::new(he))
            }
            None => None,
        };

        Ok(HirExpr {
            kind: HirExprKind::Slice {
                base: Box::new(hir_base),
                start: hir_start,
                end: hir_end,
            },
            ty: res_ty,
            span,
        })
    }

    pub(super) fn check_array_filled(
        &mut self,
        args: &[CallArg],
        expected: Option<&Ty>,
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if args.len() != 1 {
            return Err(err("`Array.filled` expects 1 argument", span));
        }
        let Some(Ty::Array { elem, len }) = expected else {
            return Err(err(
                "`Array.filled` requires a known `Array[T, N]` type from context",
                span,
            ));
        };
        let val = self.check_expr(&args[0].expr, Some(elem))?;
        if &val.ty != elem.as_ref() {
            return Err(err(
                format!(
                    "`Array.filled` element mismatch: expected `{}`, found `{}`",
                    elem.display(&self.mono.structs, &self.mono.enums),
                    val.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                args[0].span,
            ));
        }
        Ok(HirExpr {
            kind: HirExprKind::ArrayFilled {
                value: Box::new(val),
                len: *len,
            },
            ty: Ty::Array {
                elem: elem.clone(),
                len: *len,
            },
            span,
        })
    }

    pub(super) fn check_numeric_cast(
        &mut self,
        base: &Expr,
        method: &str,
        mode: CastMode,
        to: Ty,
        args: &[CallArg],
        span: Span,
    ) -> Result<HirExpr, SemaError> {
        if !args.is_empty() {
            return Err(err(format!("`.{method}()` takes no arguments"), span));
        }
        let recv = self.check_expr(base, None)?;
        if !(recv.ty.is_numeric() || recv.ty == Ty::Char) {
            return Err(err(
                format!(
                    "cannot call `.{method}()` on `{}`",
                    recv.ty.display(&self.mono.structs, &self.mono.enums)
                ),
                span,
            ));
        }
        if matches!(mode, CastMode::Direct(CastKind::Normal))
            && let Some(prefix) = lossy_cast_prefix(&recv.ty, &to)
        {
            let [from, to] = [&recv.ty, &to].map(|t| t.display(&self.mono.structs, &self.mono.enums));
            let mut e = err(
                format!("`.{method}()` on `{from}` can change the value: not every `{from}` fits in `{to}`"),
                span,
            );
            e.hint = Some(match prefix {
                "truncated_to_" => format!("write `.truncated_to_{to}()`, which rounds toward zero and stops at the limits of `{to}`"),
                "try_to_" => format!("write `.try_to_{to}()`, which is `None` if there is no such `{to}`"),
                _ => format!("write `.wrapping_to_{to}()` to keep the low bits, or `.try_to_{to}()`, which is `None` if the value does not fit"),
            });
            return Err(e);
        }
        match mode {
            CastMode::Try => {
                let opt_id =
                    self.mono
                        .lang_enum(LangItem::Option, vec![to.clone()], span)?;
                Ok(HirExpr {
                    kind: HirExprKind::TryCast {
                        expr: Box::new(recv),
                        to,
                        option_enum_id: opt_id,
                    },
                    ty: Ty::Enum(opt_id),
                    span,
                })
            }
            CastMode::Direct(kind) => Ok(HirExpr {
                kind: HirExprKind::Cast {
                    expr: Box::new(recv),
                    to: to.clone(),
                    kind,
                },
                ty: to,
                span,
            }),
        }
    }
}

/// The conversion to write instead of `to_T` if some value of `from` has no equal in `to`.
/// Conversions to a float round to nearest and are always allowed.
fn lossy_cast_prefix(from: &Ty, to: &Ty) -> Option<&'static str> {
    if from == to || to.is_float() {
        return None;
    }
    if from.is_float() {
        return Some("truncated_to_");
    }
    if *to == Ty::Char {
        return (*from != Ty::U8).then_some("try_to_");
    }
    // The bits that hold a value: a `char` is at most 0x10FFFF.
    let value_bits = |t: &Ty| match t {
        Ty::Char => 21,
        t => t.int_bits().expect("an integer") - u32::from(t.is_signed_int()),
    };
    let fits = value_bits(from) <= value_bits(to) && (to.is_signed_int() || !from.is_signed_int());
    (!fits).then_some("wrapping_to_")
}

pub(super) enum CastMode {
    Direct(CastKind),
    Try,
}

pub(super) fn parse_numeric_cast(method: &str) -> Option<(CastMode, Ty)> {
    let (mode, suf) = if let Some(s) = method.strip_prefix("try_to_") {
        (CastMode::Try, s)
    } else if let Some(s) = method.strip_prefix("wrapping_to_") {
        (CastMode::Direct(CastKind::Wrapping), s)
    } else if let Some(s) = method.strip_prefix("truncated_to_") {
        (CastMode::Direct(CastKind::Truncated), s)
    } else if let Some(s) = method.strip_prefix("to_") {
        (CastMode::Direct(CastKind::Normal), s)
    } else {
        return None;
    };
    let ty = Ty::from_primitive_name(suf)?;
    if ty.is_numeric() || ty == Ty::Char {
        Some((mode, ty))
    } else {
        None
    }
}
