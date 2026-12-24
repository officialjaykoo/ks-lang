use crate::hir::{LangItem, Ty};

pub const PRELUDE_FILES: &[(&str, &str)] = &[
    ("std/core.ks", include_str!("../std/core.ks")),
    ("std/box.ks", include_str!("../std/box.ks")),
    ("std/list.ks", include_str!("../std/list.ks")),
    ("std/deque.ks", include_str!("../std/deque.ks")),
    ("std/bytes_string.ks", include_str!("../std/bytes_string.ks")),
    ("std/bytes_simd.ks", include_str!("../std/bytes_simd.ks")),
    ("std/text.ks", include_str!("../std/text.ks")),
    ("std/map_set.ks", include_str!("../std/map_set.ks")),
    ("std/iter.ks", include_str!("../std/iter.ks")),
    ("std/iter_containers.ks", include_str!("../std/iter_containers.ks")),
    ("std/sort_unstable.ks", include_str!("../std/sort_unstable.ks")),
    ("std/sort_stable.ks", include_str!("../std/sort_stable.ks")),
    ("std/sort_radix.ks", include_str!("../std/sort_radix.ks")),
    ("std/sort.ks", include_str!("../std/sort.ks")),
    ("std/sort_vq.ks", include_str!("../std/sort_vq.ks")),
    ("std/matmul.ks", include_str!("../std/matmul.ks")),
    ("std/fmt.ks", include_str!("../std/fmt.ks")),
    ("std/cells.ks", include_str!("../std/cells.ks")),
    ("std/sync.ks", include_str!("../std/sync.ks")),
    ("std/rc.ks", include_str!("../std/rc.ks")),
    ("std/region.ks", include_str!("../std/region.ks")),
    ("std/pool.ks", include_str!("../std/pool.ks")),
    ("std/io.ks", include_str!("../std/io.ks")),
    #[cfg(windows)]
    ("std/io_windows.ks", include_str!("../std/io_windows.ks")),
    #[cfg(not(windows))]
    ("std/io_other.ks", include_str!("../std/io_other.ks")),
    ("std/jobs.ks", include_str!("../std/jobs.ks")),
    ("std/tasks.ks", include_str!("../std/tasks.ks")),
    #[cfg(windows)]
    ("std/tasks_windows.ks", include_str!("../std/tasks_windows.ks")),
    #[cfg(not(windows))]
    ("std/tasks_other.ks", include_str!("../std/tasks_other.ks")),
    ("std/time.ks", include_str!("../std/time.ks")),
    ("std/evented.ks", include_str!("../std/evented.ks")),
    ("std/net.ks", include_str!("../std/net.ks")),
    #[cfg(windows)]
    ("std/net_windows.ks", include_str!("../std/net_windows.ks")),
    #[cfg(windows)]
    ("std/iocp.ks", include_str!("../std/iocp.ks")),
    #[cfg(not(windows))]
    ("std/net_other.ks", include_str!("../std/net_other.ks")),
];

/// Returns the individual `(name, source)` entries that make up the builtin prelude.
pub fn prelude_files() -> &'static [(&'static str, &'static str)] {
    PRELUDE_FILES
}

/// Built-in prelude parsed as ordinary KS-Lang generic types, enums, traits, and impl blocks.
/// Only `Some`, `None`, `Ok`, `Err` may be written unqualified in expressions and patterns.
pub fn prelude_source() -> String {
    let mut out = String::new();
    for (idx, (_, src)) in PRELUDE_FILES.iter().enumerate() {
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(src);
    }
    out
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
