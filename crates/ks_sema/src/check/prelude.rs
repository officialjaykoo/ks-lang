/// Built-in prelude parsed as ordinary KS-Lang generic enums and impl blocks.
/// Only `Some`, `None`, `Ok`, `Err` may be written unqualified in expressions and patterns.
pub(super) const PRELUDE_SRC: &str = r#"
enum Option[T] {
    Some(T),
    None,
}

enum Result[T, E] {
    Ok(T),
    Err(E),
}

impl[T] Option[T] {
    fn is_some(self) -> bool {
        match self {
            Some(_) => true,
            None => false,
        }
    }

    fn is_none(self) -> bool {
        match self {
            Some(_) => false,
            None => true,
        }
    }

    fn unwrap(self) -> T {
        match self {
            Some(v) => v,
            None => {
                assert(false)
                self.unwrap()
            }
        }
    }

    fn unwrap_or(self, default: T) -> T {
        match self {
            Some(v) => v,
            None => default,
        }
    }
}

impl[T, E] Result[T, E] {
    fn is_ok(self) -> bool {
        match self {
            Ok(_) => true,
            Err(_) => false,
        }
    }

    fn is_err(self) -> bool {
        match self {
            Ok(_) => false,
            Err(_) => true,
        }
    }

    fn unwrap(self) -> T {
        match self {
            Ok(v) => v,
            Err(_) => {
                assert(false)
                self.unwrap()
            }
        }
    }

    fn unwrap_or(self, default: T) -> T {
        match self {
            Ok(v) => v,
            Err(_) => default,
        }
    }

    fn ok(self) -> Option[T] {
        match self {
            Ok(v) => Some(v),
            Err(_) => None,
        }
    }

    fn err(self) -> Option[E] {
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
