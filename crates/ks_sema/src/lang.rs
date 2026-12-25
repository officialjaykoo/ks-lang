//! Std items the compiler knows by id.
//!
//! Std marks them with `@lang(Item, flag, ...)`, which only std may use. The compiler finds and
//! recognises them by [`LangItem`] and [`TypeFlags`], never by comparing names.

/// What a `@lang` item is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LangKind {
    Struct,
    Enum,
    Trait,
}

macro_rules! lang_items {
    ($($kind:ident { $($item:ident)* })*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum LangItem {
            $($($item,)*)*
        }

        impl LangItem {
            pub const ALL: &[LangItem] = &[$($(LangItem::$item,)*)*];

            /// The item written as `text` in a `@lang` attribute.
            pub fn parse(text: &str) -> Option<LangItem> {
                LangItem::ALL.iter().copied().find(|i| i.text() == text)
            }

            pub fn text(self) -> &'static str {
                match self {
                    $($(LangItem::$item => stringify!($item),)*)*
                }
            }

            pub fn kind(self) -> LangKind {
                match self {
                    $($(LangItem::$item => LangKind::$kind,)*)*
                }
            }
        }
    };
}

lang_items! {
    Struct {
        UnsafeCell
        Box List Deque Bytes String CString Map Set Pool Handle
        Region RegionBox RegionId
        Rc RcWeak Arc ArcWeak
        Mutex MutexGuard RwLock RwLockReadGuard RwLockWriteGuard Condvar
        AtomicI64 AtomicU64 AtomicUsize AtomicBool AtomicPtr
        JoinHandle ThreadScope TaskGroup Task Sender Receiver
        MutElem DequeIter SliceIter SliceRevIter SliceMutIter SoaIter SoaRevIter
        Chars Lines Split
        MapIter MapIterMut MapKeys MapValues MapIntoIter
        SetIter SetIntoIter UnionIter IntersectionIter DifferenceIter
        MapAdapter FilterAdapter EnumerateAdapter ZipAdapter TakeAdapter SkipAdapter ChainAdapter
    }
    Enum { Option Result IoError }
    Trait {
        Add Sub Mul Div Rem BitAnd BitOr BitXor Shl Shr Neg Not Eq Ord
        Index Iter Copyable Drop Show Debug
        Sendable Sync Copy SimdElem
    }
}

impl LangItem {
    /// A trait that the compiler decides alone, so that no `impl` can give it.
    pub fn is_built_in(self) -> bool {
        matches!(self, LangItem::Copy | LangItem::SimdElem)
    }

    /// A trait that a type has because its fields have it, or by `unsafe impl`.
    pub fn is_marker(self) -> bool {
        matches!(self, LangItem::Sendable | LangItem::Sync)
    }
}

/// What the compiler may assume about a struct beyond its fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct TypeFlags {
    /// May change behind a shared reference. Only `UnsafeCell`; other types get it from their fields.
    pub interior: bool,
    /// A view of something else: cannot be stored or returned.
    pub second_class: bool,
    /// The only owner of the memory its pointers name.
    pub owns_memory: bool,
    /// May hold the address of region memory, so it is not `Sendable` or `Sync` without an impl.
    pub region_ref: bool,
}

impl TypeFlags {
    pub const NAMES: &[&str] = &["interior", "second_class", "owns_memory", "region_ref"];

    /// The flag called `name`.
    pub fn get_mut(&mut self, name: &str) -> Option<&mut bool> {
        match name {
            "interior" => Some(&mut self.interior),
            "second_class" => Some(&mut self.second_class),
            "owns_memory" => Some(&mut self.owns_memory),
            "region_ref" => Some(&mut self.region_ref),
            _ => None,
        }
    }
}

/// Generic types built into the compiler, which have no std declaration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuiltinType {
    Slice,
    SliceMut,
    Array,
    Simd,
    Mask,
    Ptr,
}

impl BuiltinType {
    pub fn parse(name: &str) -> Option<BuiltinType> {
        Some(match name {
            "Slice" => BuiltinType::Slice,
            "SliceMut" => BuiltinType::SliceMut,
            "Array" => BuiltinType::Array,
            "Simd" => BuiltinType::Simd,
            "Mask" => BuiltinType::Mask,
            "Ptr" => BuiltinType::Ptr,
            _ => return None,
        })
    }
}
