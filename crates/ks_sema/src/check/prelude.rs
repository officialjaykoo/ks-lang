/// Built-in prelude parsed as ordinary KS-Lang generic enums, traits, and impl blocks.
/// Only `Some`, `None`, `Ok`, `Err` may be written unqualified in expressions and patterns.
pub(super) const PRELUDE_SRC: &str = r#"
pub trait Add {
    fn add(self, rhs: Self) -> Self
}

pub trait Sub {
    fn sub(self, rhs: Self) -> Self
}

pub trait Mul {
    fn mul(self, rhs: Self) -> Self
}

pub trait Div {
    fn div(self, rhs: Self) -> Self
}

pub trait Rem {
    fn rem(self, rhs: Self) -> Self
}

pub trait Neg {
    fn neg(self) -> Self
}

pub trait Eq {
    fn eq(self, rhs: Self) -> bool
}

pub trait Ord {
    fn lt(self, rhs: Self) -> bool
}

pub enum Option[T] {
    Some(T),
    None,
}

pub enum Result[T, E] {
    Ok(T),
    Err(E),
}

impl[T] Option[T] {
    pub fn is_some(self) -> bool {
        match self {
            Some(_) => true,
            None => false,
        }
    }

    pub fn is_none(self) -> bool {
        match self {
            Some(_) => false,
            None => true,
        }
    }

    pub fn unwrap(self) -> T {
        match self {
            Some(v) => v,
            None => {
                assert(false)
                self.unwrap()
            }
        }
    }

    pub fn unwrap_or(self, default: T) -> T {
        match self {
            Some(v) => v,
            None => default,
        }
    }
}

impl[T, E] Result[T, E] {
    pub fn is_ok(self) -> bool {
        match self {
            Ok(_) => true,
            Err(_) => false,
        }
    }

    pub fn is_err(self) -> bool {
        match self {
            Ok(_) => false,
            Err(_) => true,
        }
    }

    pub fn unwrap(self) -> T {
        match self {
            Ok(v) => v,
            Err(_) => {
                assert(false)
                self.unwrap()
            }
        }
    }

    pub fn unwrap_or(self, default: T) -> T {
        match self {
            Ok(v) => v,
            Err(_) => default,
        }
    }

    pub fn ok(self) -> Option[T] {
        match self {
            Ok(v) => Some(v),
            Err(_) => None,
        }
    }

    pub fn err(self) -> Option[E] {
        match self {
            Ok(_) => None,
            Err(e) => Some(e),
        }
    }
}
"#;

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
        "Add" | "Sub" | "Mul" | "Div" | "Rem" => matches!(ty, Ty::F64 | Ty::I64 | Ty::Usize | Ty::U8),
        "Neg" => matches!(ty, Ty::F64 | Ty::I64),
        "Eq" => matches!(ty, Ty::F64 | Ty::I64 | Ty::Usize | Ty::U8 | Ty::Bool),
        "Ord" => matches!(ty, Ty::F64 | Ty::I64 | Ty::Usize | Ty::U8),
        _ => false,
    }
}
