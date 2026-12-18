/// Built-in prelude parsed as ordinary KS-Lang generic types, enums, traits, and impl blocks.
/// Only `Some`, `None`, `Ok`, `Err` may be written unqualified in expressions and patterns.
pub(super) fn prelude_source() -> String {
    let mut out = String::new();
    out.push_str(include_str!("../std/core.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/box.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/list.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/bytes_string.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/map_set.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/iter.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/iter_containers.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/sort.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/sort_simd.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/fmt.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/sync.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/rc.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/region.ks"));
    out.push('\n');
    out.push_str(include_str!("../std/pool.ks"));
    out
}

/// Returns `(enum_name, variant_idx)` if `name` is one of the four prelude variants
/// allowed to be written unqualified (`Some`, `None`, `Ok`, `Err`).
pub(super) fn prelude_variant(name: &str) -> Option<(&'static str, usize)> {
    match name {
        "Some" => Some(("Option", 0)),
        "None" => Some(("Option", 1)),
        "Ok" => Some(("Result", 0)),
        "Err" => Some(("Result", 1)),
        _ => None,
    }
}

/// Returns true if a primitive `Ty` natively satisfies the given prelude operator trait.
pub(super) fn primitive_implements_prelude_trait(trait_name: &str, ty: &crate::hir::Ty) -> bool {
    use crate::hir::Ty;
    match trait_name {
        "Add" | "Sub" | "Mul" | "Div" | "Rem" => ty.is_numeric(),
        "BitAnd" | "BitOr" | "BitXor" | "Not" => ty.is_int() || matches!(ty, Ty::Bool),
        "Shl" | "Shr" => ty.is_int(),
        "Neg" => ty.is_signed_int() || ty.is_float(),
        "Eq" => ty.is_numeric() || matches!(ty, Ty::Bool | Ty::Char),
        "Ord" => ty.is_numeric() || matches!(ty, Ty::Char),
        _ => false,
    }
}
