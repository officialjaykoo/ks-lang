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

pub trait Index {
    type Idx
    type Output
    fn index(self, idx: Idx) -> Output
}

pub enum IoError {
    NotFound,
    PermissionDenied,
    Failed,
}

pub trait Io {
    fn print(self, s: Str)
    fn println(self, s: Str)
    fn write_file(self, path: Str, content: Str) -> Result[(), IoError]
    fn read_file(self, path: Str) -> Result[Str, IoError]
    fn read_line(self) -> Result[Str, IoError]
}

pub type BlockingIo {
    _tag: u8,
}

impl BlockingIo {
    pub fn new() -> BlockingIo {
        BlockingIo(_tag: 0u8)
    }
}

impl Io for BlockingIo {
    fn print(self, s: Str) {
        print_str(s)
    }

    fn println(self, s: Str) {
        __io_println(s)
    }

    fn write_file(self, path: Str, content: Str) -> Result[(), IoError] {
        if __io_write_file(path, content) {
            Ok(())
        } else {
            Err(IoError.Failed)
        }
    }

    fn read_file(self, path: Str) -> Result[Str, IoError] {
        __io_read_file(path)
    }

    fn read_line(self) -> Result[Str, IoError] {
        __io_read_line()
    }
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
        "Add" | "Sub" | "Mul" | "Div" | "Rem" => ty.is_numeric(),
        "Neg" => ty.is_signed_int() || ty.is_float(),
        "Eq" => ty.is_numeric() || matches!(ty, Ty::Bool | Ty::Char),
        "Ord" => ty.is_numeric() || matches!(ty, Ty::Char),
        _ => false,
    }
}
