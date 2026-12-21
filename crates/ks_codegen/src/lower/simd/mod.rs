mod intrinsics;
mod multiversion;
mod values;
mod vec_for;

use super::{b_err, ty_can_alias, ty_has_interior_mutability, types, BuiltinArgs, Lowerer};

pub(super) use self::multiversion::{
    active_mv_targets, emit_x86_cpu_level_fn, is_simd_or_mask, lower_multiversion_fn, MvCloneCtx,
};
