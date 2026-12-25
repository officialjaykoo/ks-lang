use crate::hir::{LangItem, Ty};

/// The files of the standard library with their text.
pub fn prelude_files() -> &'static [(&'static str, &'static str)] {
    crate::std_index::files()
}

/// All of them, with a line break between two. Spans of the standard library count from its start.
pub fn prelude_source() -> &'static str {
    crate::std_index::SOURCE
}

/// Returns `(enum, variant_idx)` if `name` is one of the four prelude variants
/// allowed to be written unqualified (`Some`, `None`, `Ok`, `Err`).
pub(super) fn prelude_variant(name: &str) -> Option<(LangItem, usize)> {
    match name {
        "Some" => Some((LangItem::Option, 0)),
        "None" => Some((LangItem::Option, 1)),
        "Ok" => Some((LangItem::Result, 0)),
        "Err" => Some((LangItem::Result, 1)),
        _ => None,
    }
}

/// Returns true if a primitive `Ty` natively satisfies the given prelude operator trait.
pub(super) fn primitive_implements_prelude_trait(item: LangItem, ty: &Ty) -> bool {
    use LangItem::*;
    match item {
        Add | Sub | Mul | Div | Rem => ty.is_numeric(),
        BitAnd | BitOr | BitXor | Not => ty.is_int() || matches!(ty, Ty::Bool),
        Shl | Shr => ty.is_int(),
        Neg => ty.is_signed_int() || ty.is_float(),
        Eq => ty.is_numeric() || matches!(ty, Ty::Bool | Ty::Char),
        Ord => ty.is_numeric() || matches!(ty, Ty::Char | Ty::Bool),
        _ => false,
    }
}
