use std::collections::{HashMap, HashSet};

use ks_syntax::{AssignOp, BinOp, FnMarks, ParamConv, Span, UnaryOp};

pub use crate::lang::{BuiltinType, LangItem, LangKind, TypeFlags};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    Unit,
    /// Only the return type of a function that never returns, and of the calls to it until
    /// `check_expr` gives them the type their place needs.
    Never,
    Bool,
    Char,
    I8,
    I16,
    I32,
    I64,
    I128,
    Isize,
    U8,
    U16,
    U32,
    U64,
    U128,
    Usize,
    F32,
    F64,
    Str,
    Slice(Box<Ty>),
    SliceMut(Box<Ty>),
    /// Raw pointer `*T` (unsafe to dereference or offset).
    Ptr(Box<Ty>),
    /// C-ABI function pointer `extern "C" fn(A, B) -> R`.
    CFn {
        params: Vec<Ty>,
        ret: Box<Ty>,
    },
    /// Compiler-internal pointer to a captured outer local (never user-nameable).
    CapturePtr {
        ty: Box<Ty>,
        mutable: bool,
    },
    /// Unique monomorphized closure type (index into `HirModule::closures`).
    Closure(usize),
    /// Zero-sized reference to a concrete top-level function (`fn_id`).
    FnItem(usize),
    /// Second-class callable parameter type `fn(A, B) -> R` (monomorphized per call).
    FnSig {
        params: Vec<Ty>,
        ret: Box<Ty>,
    },
    /// First-class heap-allocated escaping closure `Box[fn(A, B) -> R]`.
    BoxedFn {
        params: Vec<Ty>,
        ret: Box<Ty>,
        marks: FnMarks,
    },
    Struct(usize),
    Enum(usize),
    Tuple(Vec<Ty>),
    Array { elem: Box<Ty>, len: usize },
    /// Portable SIMD vector value `Simd[T, N]` (lowers to LLVM `<N x T>`).
    Simd { elem: Box<Ty>, len: usize },
    /// Portable SIMD mask value `Mask[T, N]` (lowers to LLVM `<N x i1>`).
    Mask { elem: Box<Ty>, len: usize },
    /// Compile-time value used in generic/monomorphization substitutions (`comptime N: usize`).
    Comptime(Box<crate::comptime::ComptimeVal>),
}

impl Ty {
    pub fn from_primitive_name(name: &str) -> Option<Self> {
        Some(match name {
            "bool" => Ty::Bool,
            "char" => Ty::Char,
            "i8" => Ty::I8,
            "i16" => Ty::I16,
            "i32" => Ty::I32,
            "i64" => Ty::I64,
            "i128" => Ty::I128,
            "isize" => Ty::Isize,
            "u8" => Ty::U8,
            "u16" => Ty::U16,
            "u32" => Ty::U32,
            "u64" => Ty::U64,
            "u128" => Ty::U128,
            "usize" => Ty::Usize,
            "f32" => Ty::F32,
            "f64" => Ty::F64,
            "Str" => Ty::Str,
            _ => return None,
        })
    }

    pub fn primitive_name(&self) -> Option<&'static str> {
        Some(match self {
            Ty::Bool => "bool",
            Ty::Char => "char",
            Ty::I8 => "i8",
            Ty::I16 => "i16",
            Ty::I32 => "i32",
            Ty::I64 => "i64",
            Ty::I128 => "i128",
            Ty::Isize => "isize",
            Ty::U8 => "u8",
            Ty::U16 => "u16",
            Ty::U32 => "u32",
            Ty::U64 => "u64",
            Ty::U128 => "u128",
            Ty::Usize => "usize",
            Ty::F32 => "f32",
            Ty::F64 => "f64",
            Ty::Str => "Str",
            _ => return None,
        })
    }

    pub fn is_signed_int(&self) -> bool {
        matches!(
            self,
            Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::I128 | Ty::Isize
        )
    }

    pub fn is_unsigned_int(&self) -> bool {
        matches!(
            self,
            Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::U128 | Ty::Usize
        )
    }

    pub fn is_int(&self) -> bool {
        self.is_signed_int() || self.is_unsigned_int()
    }

    pub fn is_float(&self) -> bool {
        matches!(self, Ty::F32 | Ty::F64)
    }

    pub fn is_numeric(&self) -> bool {
        self.is_int() || self.is_float()
    }

    /// What `__ty_sort_kind` says: which sort of std fits keys of this type. 0 for none.
    pub fn sort_kind(&self) -> u8 {
        match self {
            Ty::Bool => 1,
            Ty::U8 => 2,
            Ty::I8 => 3,
            Ty::U16 => 4,
            Ty::I16 => 5,
            Ty::U32 => 6,
            Ty::I32 => 7,
            Ty::U64 | Ty::Usize => 8,
            Ty::I64 | Ty::Isize => 9,
            Ty::F32 => 10,
            Ty::F64 => 11,
            _ => 0,
        }
    }

    pub fn is_simd_elem(&self) -> bool {
        matches!(
            self,
            Ty::I8
                | Ty::I16
                | Ty::I32
                | Ty::I64
                | Ty::U8
                | Ty::U16
                | Ty::U32
                | Ty::U64
                | Ty::F32
                | Ty::F64
        )
    }

    pub fn is_simd(&self) -> bool {
        matches!(self, Ty::Simd { .. })
    }

    pub fn is_mask(&self) -> bool {
        matches!(self, Ty::Mask { .. })
    }

    pub fn int_bits(&self) -> Option<u32> {
        Some(match self {
            Ty::I8 | Ty::U8 => 8,
            Ty::I16 | Ty::U16 => 16,
            Ty::I32 | Ty::U32 | Ty::Char => 32,
            Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize => 64,
            Ty::I128 | Ty::U128 => 128,
            _ => return None,
        })
    }

    /// The floats that fit in this integer type or in `char`, once cut off toward zero: from the first
    /// one to before the second one. Both are exact. For `char` the surrogates in between do not fit.
    pub fn float_range(&self) -> Option<(f64, f64)> {
        let two_to = |bits: u32| 2f64.powi(bits as i32);
        Some(match self {
            Ty::Char => (0.0, 0x110000 as f64),
            _ if self.is_signed_int() => (-two_to(self.int_bits()? - 1), two_to(self.int_bits()? - 1)),
            _ if self.is_unsigned_int() => (0.0, two_to(self.int_bits()?)),
            _ => return None,
        })
    }

    pub fn is_aggregate(&self) -> bool {
        matches!(
            self,
            Ty::Struct(_) | Ty::Enum(_) | Ty::Tuple(_) | Ty::Array { .. } | Ty::Closure(_)
        )
    }

    pub fn is_slice_view(&self) -> bool {
        matches!(self, Ty::Slice(_) | Ty::SliceMut(_))
    }

    pub fn is_second_class(&self) -> bool {
        matches!(
            self,
            Ty::Str
                | Ty::Slice(_)
                | Ty::SliceMut(_)
                | Ty::FnSig { .. }
                | Ty::CapturePtr { .. }
        )
    }

    pub fn display(&self, structs: &[HirStruct], enums: &[HirEnum]) -> String {
        if let Some(p) = self.primitive_name() {
            return p.into();
        }
        match self {
            Ty::Unit => "()".into(),
            Ty::Never => "Never".into(),
            Ty::Struct(id) => structs[*id].shown.clone(),
            Ty::Enum(id) => enums[*id].shown.clone(),
            Ty::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|e| e.display(structs, enums)).collect();
                format!("({})", parts.join(", "))
            }
            Ty::Array { elem, len } => {
                format!("Array[{}, {}]", elem.display(structs, enums), len)
            }
            Ty::Simd { elem, len } => {
                format!("Simd[{}, {}]", elem.display(structs, enums), len)
            }
            Ty::Mask { elem, len } => {
                format!("Mask[{}, {}]", elem.display(structs, enums), len)
            }
            Ty::Slice(elem) => format!("Slice[{}]", elem.display(structs, enums)),
            Ty::SliceMut(elem) => format!("SliceMut[{}]", elem.display(structs, enums)),
            Ty::Ptr(inner) => format!("*{}", inner.display(structs, enums)),
            Ty::CFn { params, ret } => {
                let ps: Vec<String> = params.iter().map(|p| p.display(structs, enums)).collect();
                format!(
                    "extern \"C\" fn({}) -> {}",
                    ps.join(", "),
                    ret.display(structs, enums)
                )
            }
            Ty::CapturePtr { ty, mutable } => {
                let conv = if *mutable { "inout" } else { "let" };
                format!("{conv} {}", ty.display(structs, enums))
            }
            Ty::Closure(id) => format!("closure#{id}"),
            Ty::FnItem(id) => format!("fn#{id}"),
            Ty::FnSig { params, ret } => {
                let ps: Vec<String> = params.iter().map(|p| p.display(structs, enums)).collect();
                format!("fn({}) -> {}", ps.join(", "), ret.display(structs, enums))
            }
            Ty::BoxedFn { params, ret, marks } => {
                let ps: Vec<String> = params.iter().map(|p| p.display(structs, enums)).collect();
                format!(
                    "Box[fn({}) -> {}{}]",
                    ps.join(", "),
                    ret.display(structs, enums),
                    marks.text()
                )
            }
            Ty::Comptime(v) => format!("comptime({})", v.mangle_suffix()),
            _ => unreachable!(),
        }
    }
}

/// What the numbers of types and functions stand for: module (0 is std), name and arguments. For
/// tools that compare; the compiler does not read it.
#[derive(Debug, Clone, Default)]
pub struct Origins {
    pub structs: Vec<(usize, String, Vec<Ty>)>,
    pub enums: Vec<(usize, String, Vec<Ty>)>,
    pub functions: HashMap<(usize, String, Vec<Ty>), usize>,
    /// The functions that are methods of traits.
    pub trait_methods: HashMap<usize, OfTrait>,
    /// Each `comptime let` of a module, with whether it is `pub`.
    pub constants: HashMap<(usize, String), (bool, Ty, crate::comptime::ComptimeVal)>,
    /// By function, the text of its access list. Only `check_modules_with_accesses` fills it.
    pub accesses: HashMap<usize, String>,
}

/// The method that a trait has for a type.
#[derive(Debug, Clone)]
pub struct OfTrait {
    pub of: (usize, String),
    pub ty: Ty,
    pub name: String,
    pub args: Vec<Ty>,
    /// Where the `impl` is.
    pub module: usize,
    /// The body is that of the trait.
    pub is_default: bool,
}

#[derive(Debug, Clone)]
pub struct HirClosure {
    pub env_struct_id: usize,
    pub call_fn_id: usize,
    pub params: Vec<Ty>,
    pub ret_ty: Ty,
    pub is_non_escaping: bool,
    /// The body cannot change the captured values.
    pub is_frozen: bool,
    /// The environment owns values that hold a `Str`. The loan check tells what it points at.
    pub holds_str: bool,
    /// The body calls `BlockingIo.new()`.
    pub makes_io: bool,
    /// The variables that it uses without a capture list and has a copy of. The loan check reads this.
    pub copied: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct HirExternFn {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret_ty: Ty,
}

/// Supported parameter/return type for `@reference(plain_fn)` light equivalence tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HirRefTy {
    Scalar(Ty),
    /// Prelude `List[elem]` with its concrete `HirStruct` id.
    List { elem: Ty, struct_id: usize },
    /// `Slice[elem]`.
    Slice { elem: Ty },
}

/// Compile-time constant input value for `@reference` equivalence tests.
#[derive(Debug, Clone)]
pub enum HirRefVal {
    Int(i128),
    UInt(u128),
    F32Bits(u32),
    F64Bits(u64),
    Seq(Vec<HirRefVal>),
}

/// Supported x86-64 target feature sets for `@multiversion(...)` runtime CPU dispatch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MvTarget {
    Avx2,
    Avx512,
}

/// A `@multiversion(...)` function entry recorded for runtime CPU dispatch in codegen.
#[derive(Debug, Clone)]
pub struct HirMultiversion {
    pub fn_id: usize,
    pub targets: Vec<MvTarget>,
}

/// An `@reference(plain_fn [, tol = ...])` equivalence check run under `ksc test`.
/// Ignored by `ksc build` / `ksc run` (zero codegen when `!test_mode`).
#[derive(Debug, Clone)]
pub struct HirReferenceCheck {
    pub fast_fn_id: usize,
    pub ref_fn_id: usize,
    pub fast_name: String,
    pub ref_name: String,
    pub params: Vec<(ParamConv, HirRefTy)>,
    pub ret: HirRefTy,
    /// `None` => bitwise float equality (`NaN == NaN`); `Some(tol)` => `|a - b| <= tol` (required for `@fast_math`).
    pub tol: Option<f64>,
    /// Author-added `@reference_case(...)` inputs.
    pub extra_cases: Vec<Vec<HirRefVal>>,
}

#[derive(Debug, Clone)]
pub struct HirModule {
    pub structs: Vec<HirStruct>,
    pub enums: Vec<HirEnum>,
    pub functions: Vec<HirFn>,
    pub extern_fns: Vec<HirExternFn>,
    pub link_libs: Vec<String>,
    pub closures: Vec<HirClosure>,
    /// Optional `Drop.drop` function id for each concrete `HirStruct`.
    pub struct_drops: Vec<Option<usize>>,
    /// Optional `Drop.drop` function id for each concrete `HirEnum`.
    pub enum_drops: Vec<Option<usize>>,
    /// True if the program uses `par for`, `task_group`, or `par_set_threads`/`par_num_threads`.
    /// `@reference(...)` equivalence checks from the root module (only lowered in `test_mode`).
    pub reference_checks: Vec<HirReferenceCheck>,
    /// `@multiversion(...)` functions lowered with runtime CPU dispatch when baseline lacks targets.
    pub multiversion_fns: Vec<HirMultiversion>,
    /// Instances of `len` in std, and what they return.
    pub len_fns: HashMap<usize, LenFn>,
    /// Other functions of `List` with a length that follows from the arguments.
    pub len_effects: HashMap<usize, LenEffect>,
    /// The methods of `u64` in std that are an operator.
    pub bit_ops: HashMap<usize, BinOp>,
    /// `Region.__new` and `Region.__reset`, if the program opens a region.
    pub region_fns: Option<(usize, usize)>,
    /// Functions that std keeps out of line.
    pub noinline_fns: HashSet<usize>,
    /// What std needs to run tasks that wait, if the program has any.
    pub task_fns: Option<TaskFns>,
    /// What std needs for `par for` and task groups, if the program has any.
    pub job_fns: Option<JobFns>,
    /// Set if a thread or a task has a result.
    pub cell_fns: Option<CellFns>,
    /// Something in the program cancels tasks: `Builtin::Cancels`.
    pub cancels: bool,
    /// The indices, bounds of ranges and arguments with `checked` in front: the module as in `HirFn::mod_idx`,
    /// and where the expression behind the mark is.
    pub checked: HashSet<(Option<usize>, Span)>,
    /// What each function asks of its callers.
    pub requires: HashMap<usize, Vec<HirRequires>>,
    pub origins: Origins,
}

/// The number that a `len` method returns: a `usize` in its receiver, or the length of a list there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LenFn {
    /// The way from the receiver to it.
    pub fields: Vec<usize>,
    pub is_len: bool,
    /// It only says whether that is zero.
    pub is_empty: bool,
}

/// What a function of `List`, `Bytes`, `Str` or `String` says about lengths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LenEffect {
    /// The result is as long as the list, which stays as it is.
    View,
    /// The result is empty.
    Empty,
    /// The result is as long as the first argument says.
    Filled,
    /// The list gets one more element.
    Push,
    /// The list, which is not empty, gets one element less.
    Remove,
    /// The list gets one element less, if it has any.
    Pop,
    /// The list stays as long as it is.
    Keep,
    /// The list is empty afterwards.
    Clear,
}

impl LenEffect {
    /// That of the method of a list with this name.
    pub(crate) fn of(method: &str) -> Option<Self> {
        match method {
            "as_slice" | "as_slice_mut" => Some(LenEffect::View),
            "new" | "with_capacity" => Some(LenEffect::Empty),
            "filled" => Some(LenEffect::Filled),
            "push" | "insert" => Some(LenEffect::Push),
            "remove" | "swap_remove" => Some(LenEffect::Remove),
            "pop" => Some(LenEffect::Pop),
            "set" | "swap" | "reverse" | "sort" | "sort_unstable" | "sort_by" | "sort_unstable_by" | "sort_by_key" => {
                Some(LenEffect::Keep)
            }
            "clear" => Some(LenEffect::Clear),
            _ => None,
        }
    }

    /// The same for a `Str` or a `String`, about their bytes.
    pub(crate) fn of_text(method: &str) -> Option<Self> {
        match method {
            "as_str" | "as_bytes" | "to_string" | "from_str" => Some(LenEffect::View),
            "new" | "with_capacity" => Some(LenEffect::Empty),
            "clear" => Some(LenEffect::Clear),
            _ => None,
        }
    }

    /// The same for a `Deque`.
    pub(crate) fn of_deque(method: &str) -> Option<Self> {
        match method {
            "new" | "with_capacity" => Some(LenEffect::Empty),
            "push_back" | "push_front" => Some(LenEffect::Push),
            "pop_back" | "pop_front" => Some(LenEffect::Pop),
            "reserve" => Some(LenEffect::Keep),
            "clear" => Some(LenEffect::Clear),
            _ => None,
        }
    }
}

/// One condition after `requires`. It holds if all of `facts` do.
#[derive(Debug, Clone)]
pub struct HirRequires {
    /// As the program could write it.
    pub text: String,
    pub facts: Vec<HirFact>,
}

impl HirRequires {
    /// True if it asks something of the parameter itself, not only of something in it.
    pub fn is_about(&self, param: usize) -> bool {
        let is_it = |t: &HirTerm| t.param == param && t.fields.is_empty() && !t.is_len;
        self.facts.iter().any(|f| f.terms.iter().any(|(t, _)| is_it(t)))
    }
}

/// The sum of `factor * term` is at most `max`, without overflow. No factor is zero.
#[derive(Debug, Clone)]
pub struct HirFact {
    pub terms: Vec<(HirTerm, i64)>,
    pub max: i128,
}

impl HirFact {
    /// `a - b <= max` as the terms `a` and `b`, if one comparison without arithmetic can check it.
    pub fn comparison(&self) -> Option<(Option<&HirTerm>, Option<&HirTerm>)> {
        let one = |factor: i64| {
            let mut all = self.terms.iter().filter(move |(_, f)| f.signum() == factor);
            match (all.next(), all.next()) {
                (None, _) => Some(None),
                (Some((t, f)), None) if *f == factor => Some(Some(t)),
                _ => None,
            }
        };
        let (a, b) = (one(1)?, one(-1)?);
        let largest = i128::from(u64::MAX);
        let fits = match (a, b) {
            (Some(_), Some(_)) => (-1..=0).contains(&self.max),
            (Some(_), None) => (0..=largest).contains(&self.max),
            (None, Some(_)) => (-largest..=0).contains(&self.max),
            (None, None) => false,
        };
        fits.then_some((a, b))
    }
}

/// A `usize` in a parameter, the length of a list or slice there, or whether a parameter is zero.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct HirTerm {
    /// Which parameter.
    pub param: usize,
    /// The way from the parameter to it.
    pub fields: Vec<usize>,
    pub is_len: bool,
    /// 1 if the parameter, which is any integer, is zero, and 0 if not.
    pub is_zero: bool,
}

impl HirModule {
    /// True for `List[T]`, also when `T` is `@soa`.
    pub fn is_list(&self, sid: usize) -> bool {
        self.structs[sid].lang == Some(LangItem::List)
    }

    pub fn tables(&self) -> TyTables<'_> {
        TyTables {
            structs: &self.structs,
            enums: &self.enums,
            closures: &self.closures,
            struct_drops: &self.struct_drops,
            enum_drops: &self.enum_drops,
        }
    }

    pub fn ty_needs_drop(&self, ty: &Ty) -> bool {
        self.tables().ty_needs_drop(ty)
    }
}

/// The definitions that a `Ty` refers to by index.
#[derive(Clone, Copy)]
pub struct TyTables<'a> {
    pub structs: &'a [HirStruct],
    pub enums: &'a [HirEnum],
    pub closures: &'a [HirClosure],
    pub struct_drops: &'a [Option<usize>],
    pub enum_drops: &'a [Option<usize>],
}

impl TyTables<'_> {
    pub fn ty_needs_drop(&self, ty: &Ty) -> bool {
        let mut visited_s = Vec::new();
        let mut visited_e = Vec::new();
        self.ty_needs_drop_inner(ty, &mut visited_s, &mut visited_e)
    }

    fn ty_needs_drop_inner(
        &self,
        ty: &Ty,
        visited_s: &mut Vec<usize>,
        visited_e: &mut Vec<usize>,
    ) -> bool {
        match ty {
            Ty::BoxedFn { .. } => true,
            Ty::Closure(cid) => {
                let sid = self.closures[*cid].env_struct_id;
                self.ty_needs_drop_inner(&Ty::Struct(sid), visited_s, visited_e)
            }
            Ty::Struct(id) => {
                if self.struct_drops.get(*id).copied().flatten().is_some() {
                    return true;
                }
                if visited_s.contains(id) {
                    return false;
                }
                visited_s.push(*id);
                self.structs[*id]
                    .fields
                    .iter()
                    .any(|(_, fty)| self.ty_needs_drop_inner(fty, visited_s, visited_e))
            }
            Ty::Enum(id) => {
                if self.enum_drops.get(*id).copied().flatten().is_some() {
                    return true;
                }
                if visited_e.contains(id) {
                    return false;
                }
                visited_e.push(*id);
                self.enums[*id].variants.iter().any(|v| {
                    v.fields
                        .iter()
                        .any(|(_, fty)| self.ty_needs_drop_inner(fty, visited_s, visited_e))
                })
            }
            Ty::Tuple(elems) => elems
                .iter()
                .any(|t| self.ty_needs_drop_inner(t, visited_s, visited_e)),
            Ty::Array { elem, len } => {
                *len > 0 && self.ty_needs_drop_inner(elem, visited_s, visited_e)
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct HirStruct {
    pub name: String,
    /// The name in messages.
    pub shown: String,
    pub fields: Vec<(String, Ty)>,
    pub is_repr_c: bool,
    pub is_soa: bool,
    /// When this struct is `List[T]` for an `@soa` struct `T`, holds `Some(elem_struct_id)`.
    /// Its fields are `(__soa_0: *F0, ..., __soa_{K-1}: *F_{K-1}, len: usize, cap: usize)`.
    pub soa_elem: Option<usize>,
    pub align: Option<u32>,
    /// The std type this is an instance of, if the compiler knows it.
    pub lang: Option<LangItem>,
    pub flags: TypeFlags,
}

#[derive(Debug, Clone)]
pub struct HirVariant {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
}

#[derive(Debug, Clone)]
pub struct HirEnum {
    pub name: String,
    /// The name in messages.
    pub shown: String,
    pub lang: Option<LangItem>,
    pub variants: Vec<HirVariant>,
}

#[derive(Debug, Clone)]
pub struct HirParam {
    pub conv: ParamConv,
    pub name: String,
    pub ty: Ty,
    pub local_id: usize,
}

#[derive(Debug, Clone)]
pub struct HirLocal {
    pub name: String,
    pub ty: Ty,
    pub mutable: bool,
    pub is_param_ptr: bool,
    pub needs_drop: bool,
}

#[derive(Debug, Clone)]
pub struct HirFn {
    pub name: String,
    pub mod_idx: Option<usize>,
    pub span: Span,
    pub is_test: bool,
    pub export_name: Option<String>,
    pub is_c_abi: bool,
    pub has_shared_ref_param: bool,
    pub relaxed: bool,
    pub is_cold: bool,
    pub params: Vec<HirParam>,
    pub ret_ty: Ty,
    pub locals: Vec<HirLocal>,
    pub body: HirBlock,
}

/// Snapshot of partially-moved locals at a scope or control-flow exit:
/// `(local_id, moved field-index paths from that local)`. Empty when no locals are partially moved.
pub type PartialDrops = Vec<(usize, Vec<Vec<usize>>)>;

/// How an assignment statement drops the target's previous value before storing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssignDrop {
    /// Normal full drop of the target.
    Full,
    /// Target was already moved; skip dropping the old value.
    Skip,
    /// Target is a struct with some sub-fields already moved; drop only live sub-fields.
    Partial(Vec<Vec<usize>>),
}

#[derive(Debug, Clone)]
pub struct HirBlock {
    pub stmts: Vec<HirStmt>,
    pub tail: Option<Box<HirExpr>>,
    pub ty: Ty,
    pub partial_drops: PartialDrops,
}

/// What a loop needs to stay the same in the container it goes over. Replacing or resizing the
/// container always changes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldPart {
    Len,
    Elements,
    /// The elements but the one at the index in this local, which the loop may write.
    OtherElements(usize),
    /// No hold: the elements change here, by code that is made from raw pointers.
    Changes,
}

#[derive(Debug, Clone)]
pub enum HirStmt {
    Let {
        local_id: usize,
        value: HirExpr,
    },
    BindBorrow {
        local_id: usize,
        place: HirPlace,
    },
    /// Until the enclosing block ends, nothing may change `part` of the container in this place.
    /// Only the loan check reads this; it generates no code.
    Hold {
        place: HirPlace,
        part: HoldPart,
    },
    Assign {
        target: HirPlace,
        op: AssignOp,
        value: HirExpr,
        drop_old: AssignDrop,
    },
    For {
        var_local: usize,
        start: HirExpr,
        end: HirExpr,
        body: HirBlock,
    },
    While {
        cond: HirExpr,
        body: HirBlock,
    },
    Loop {
        body: HirBlock,
        /// False if no `break` leaves the loop, so nothing after it runs.
        breaks: bool,
        span: Span,
    },
    Defer(HirBlock, Span),
    ErrDefer(HirBlock, Span),
    Expr(HirExpr),
}

#[derive(Debug, Clone)]
pub struct HirPlace {
    pub kind: HirPlaceKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum HirPlaceKind {
    Local(usize),
    Field {
        base: Box<HirPlace>,
        field_idx: usize,
    },
    TupleIndex {
        base: Box<HirPlace>,
        index: usize,
    },
    Index {
        base: Box<HirPlace>,
        index: Box<HirExpr>,
    },
    /// Dereferences a `Ty::CapturePtr`: one stored inside a closure environment struct, or the
    /// result of a `-> let T` or `-> inout T` call.
    DerefCapture(Box<HirPlace>),
    /// Runs `call`, which returns a place, and stores the pointer in `local`. Only appears as the
    /// base of a `DerefCapture`. The call runs each time the place is evaluated, so a place that
    /// is needed twice names `local` the second time (`HirPlace::evaluated`).
    Call {
        local: usize,
        call: Box<HirExpr>,
    },
}

impl HirPlace {
    /// The call this place starts at, if a function returned it.
    pub fn root_call(&self) -> Option<&HirExpr> {
        match &self.kind {
            HirPlaceKind::Local(_) => None,
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. }
            | HirPlaceKind::DerefCapture(base) => base.root_call(),
            HirPlaceKind::Call { call, .. } => Some(call),
        }
    }

    /// The local this place starts at. For a place that a call returned, the hidden local that
    /// holds the pointer.
    pub fn root_local(&self) -> usize {
        match &self.kind {
            HirPlaceKind::Local(id) | HirPlaceKind::Call { local: id, .. } => *id,
            HirPlaceKind::Field { base, .. }
            | HirPlaceKind::TupleIndex { base, .. }
            | HirPlaceKind::Index { base, .. }
            | HirPlaceKind::DerefCapture(base) => base.root_local(),
        }
    }

    /// The same place, for use after `self` was evaluated: the call does not run again.
    pub fn evaluated(&self) -> HirPlace {
        let inner = |base: &HirPlace| Box::new(base.evaluated());
        let kind = match &self.kind {
            HirPlaceKind::Local(id) | HirPlaceKind::Call { local: id, .. } => {
                HirPlaceKind::Local(*id)
            }
            HirPlaceKind::Field { base, field_idx } => {
                HirPlaceKind::Field { base: inner(base), field_idx: *field_idx }
            }
            HirPlaceKind::TupleIndex { base, index } => {
                HirPlaceKind::TupleIndex { base: inner(base), index: *index }
            }
            HirPlaceKind::Index { base, index } => {
                HirPlaceKind::Index { base: inner(base), index: index.clone() }
            }
            HirPlaceKind::DerefCapture(base) => HirPlaceKind::DerefCapture(inner(base)),
        };
        HirPlace { kind, ty: self.ty.clone(), span: self.span }
    }
}

/// The order in which the fields of a literal are evaluated: their indices, as written in the
/// source. Empty: declaration order.
pub type FieldOrder = Vec<usize>;

/// `fields` with their indices, in evaluation order.
pub fn in_order<'a>(fields: &'a [HirExpr], order: &[usize]) -> Vec<(usize, &'a HirExpr)> {
    if order.is_empty() {
        return fields.iter().enumerate().collect();
    }
    order.iter().map(|&i| (i, &fields[i])).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CastKind {
    Normal,
    Wrapping,
    Truncated,
}

#[derive(Debug, Clone)]
pub enum Builtin {
    Sqrt,
    Assert,
    ColdPath,
    IoPrint,
    IoPrintln,
    // Prelude-only raw memory & allocator intrinsics (Stage 2 M1)
    MemAlloc(Ty),
    MemRealloc(Ty),
    MemDealloc(Ty),
    MemRead(Ty),
    MemWrite(Ty),
    MemDropInPlace(Ty),
    MemForget(Ty),
    MemCopyNonoverlapping(Ty),
    MemCopy(Ty),
    MemZero(Ty),
    MemSizeOf(Ty),
    MemAlignOf(Ty),
    /// False if the `bool` is, or if a value of the type has to be dropped.
    TyIsCopy(Ty, bool),
    /// Whether all bits of a value are 0, but for padding. False if its type does not tell.
    IsZeroBits(Ty),
    /// A shared value of the type may change: it has a `Mutex`, an atomic or the like in it.
    TyIsInterior(Ty),
    TySortKind(Ty),
    SortKeyEncode(Ty),
    SortDispatchEnabled,
    MemAllocRaw,
    MemDeallocRaw,
    AllocCount,
    DeallocCount,
    // Prelude-only provenance-preserving pointer intrinsics (Stage 3 M1)
    PtrAlloc(Ty),
    /// Loads the cache line of element `i` of a pointer, which may lie anywhere: it never faults.
    PtrPrefetch(Ty),
    /// `PtrAlloc` with every byte 0.
    PtrAllocZeroed(Ty),
    PtrRealloc(Ty),
    PtrDealloc(Ty),
    PtrReadAt(Ty),
    PtrWriteAt(Ty),
    PtrDropInPlace(Ty),
    PtrCopyNonoverlapping(Ty),
    PtrCopy(Ty),
    PtrOffsetUsize(Ty),
    StrRawPtr,
    StrFromRaw,
    SliceFromRaw(Ty),
    SliceMutFromRaw(Ty),
    SliceRawPtr(Ty),
    SliceMutRawPtr(Ty),
    // Prelude-only fat-pointer view intrinsics
    StrPtr,
    StrLen,
    StrFromParts,
    SliceFromParts(Ty),
    SliceMutFromParts(Ty),
    SlicePtr(Ty),
    SliceLen(Ty),
    SliceMutPtr(Ty),
    SliceMutLen(Ty),
    // Prelude-only bitwise & wrapping arithmetic intrinsics
    BitAndU64,
    BitOrU64,
    BitXorU64,
    BitShlU64,
    BitShrU64,
    WrappingMulU64,
    WrappingAddU64,
    BitAndU8,
    BitOrU8,
    BitShlU8,
    BitShrU8,
    BitAndBool,
    BitOrBool,
    BoolToU8,
    Abort,
    // Formatting & CLI args intrinsics (Stage 2 M3)
    IoArgc,
    IoArgvAt,
    // Comptime assertion/error builtin (Stage 2 M4)
    CompileError,
    // Performance tuning intrinsics (Stage 2 bench point 1 tuning)
    SimdMatchU8x16,
    CtzU32,
    /// 64 for 0.
    CtzU64,
    ClzU64,
    PopcntU32,
    // Internal AVX2 SIMD builtins for stdlib (Stage 3.6; prelude-only)
    SimdHasAvx2,
    SimdLoadU32x8,
    SimdStoreU32x8,
    SimdPermuteU32x8,
    MemReadU64Unaligned,
    /// A number of this type from the bytes at a `*u8` and an offset in bytes, at any address.
    PtrReadUnaligned(Ty),
    /// The number of the variant that an enum has. MIR has `Rvalue::Discriminant` for it.
    VariantOf(Ty),
    IoStdinBuf,
    IoWriteStderrBytes,
    // Seeded foldhash intrinsics (Stage 2)
    HashSeed,
    FoldedMulU64,
    // Raw pointer & FFI builtins (Stage 2 M5)
    PtrNull(Ty),
    PtrFromAddr(Ty),
    PtrAddr(Ty),
    PtrIsNull(Ty),
    PtrCast(Ty, Ty),
    PtrRead(Ty),
    PtrWrite(Ty),
    PtrOffset(Ty),
    PtrOf(Ty),
    // Concurrency & synchronization prelude intrinsics (Stage 2 M6)
    ThreadJoin,
    MutexLock,
    MutexTryLock,
    MutexUnlock,
    FutexWait,
    FutexWakeOne,
    /// Tells the CPU that this is a spin loop.
    SpinHint,
    /// Lets the OS run another thread.
    ThreadYield,
    FutexWakeAll,
    RwLockNew,
    RwLockRead,
    RwLockWrite,
    RwLockUnlockRead,
    RwLockUnlockWrite,
    RwLockFree,
    SyncAddrOf(Ty),
    AtomicLoad(Ty),
    AtomicFence,
    AtomicStore(Ty),
    AtomicSwap(Ty),
    AtomicFetchAdd(Ty),
    AtomicFetchSub(Ty),
    AtomicCmpXchg(Ty),
    // Work-stealing pool & task_group builtins (Stage 2 M7)
    TaskGroupNew,
    // Tasks that wait without a thread (Stage 4.4)
    /// The task that runs waits until something wakes it, or sooner. The only place where a function
    /// that may wait gives up its thread.
    TaskPark,
    /// The address of the task that runs. Only in functions that may wait.
    TaskCurrent,
    /// True if the program can cancel a task. Known when it is built, so that it costs the others nothing.
    Cancels,
    /// Calls the code at an address with a frame and its task: true if it is done.
    TaskRun,
    /// Calls a C function at an address with eight words. Its result is an `i32`.
    CallC,
    /// The address of the memory of the scheduler, which is zero at the start.
    SchedState,
    /// Does nothing. What calls it may block its thread for long, so a function that may wait without a
    /// thread must not (E0060).
    ThreadBlocks,
}

impl Builtin {
    /// The types it is for.
    pub fn tys(&self) -> Vec<&Ty> {
        match self {
            Builtin::PtrCast(from, to) => vec![from, to],
            Builtin::MemAlloc(ty) | Builtin::MemRealloc(ty) | Builtin::MemDealloc(ty) | Builtin::MemRead(ty) | Builtin::MemWrite(ty)
            | Builtin::MemDropInPlace(ty) | Builtin::MemForget(ty) | Builtin::MemCopyNonoverlapping(ty) | Builtin::MemCopy(ty)
            | Builtin::MemZero(ty) | Builtin::MemSizeOf(ty) | Builtin::MemAlignOf(ty) | Builtin::TyIsCopy(ty, _)
            | Builtin::IsZeroBits(ty) | Builtin::TyIsInterior(ty) | Builtin::TySortKind(ty) | Builtin::SortKeyEncode(ty)
            | Builtin::PtrAlloc(ty) | Builtin::PtrPrefetch(ty) | Builtin::PtrAllocZeroed(ty) | Builtin::PtrRealloc(ty)
            | Builtin::PtrDealloc(ty) | Builtin::PtrReadAt(ty) | Builtin::PtrWriteAt(ty) | Builtin::PtrDropInPlace(ty)
            | Builtin::PtrReadUnaligned(ty) | Builtin::VariantOf(ty)
            | Builtin::PtrCopyNonoverlapping(ty) | Builtin::PtrCopy(ty) | Builtin::PtrOffsetUsize(ty) | Builtin::SliceFromRaw(ty)
            | Builtin::SliceMutFromRaw(ty) | Builtin::SliceRawPtr(ty) | Builtin::SliceMutRawPtr(ty) | Builtin::SliceFromParts(ty)
            | Builtin::SliceMutFromParts(ty) | Builtin::SlicePtr(ty) | Builtin::SliceLen(ty) | Builtin::SliceMutPtr(ty)
            | Builtin::SliceMutLen(ty) | Builtin::PtrNull(ty) | Builtin::PtrFromAddr(ty) | Builtin::PtrAddr(ty)
            | Builtin::PtrIsNull(ty) | Builtin::PtrRead(ty) | Builtin::PtrWrite(ty) | Builtin::PtrOffset(ty) | Builtin::PtrOf(ty)
            | Builtin::SyncAddrOf(ty) | Builtin::AtomicLoad(ty) | Builtin::AtomicStore(ty) | Builtin::AtomicSwap(ty)
            | Builtin::AtomicFetchAdd(ty) | Builtin::AtomicFetchSub(ty) | Builtin::AtomicCmpXchg(ty) => vec![ty],
            Builtin::Sqrt | Builtin::Assert | Builtin::ColdPath | Builtin::IoPrint | Builtin::IoPrintln
            | Builtin::SortDispatchEnabled | Builtin::MemAllocRaw | Builtin::MemDeallocRaw | Builtin::AllocCount
            | Builtin::DeallocCount | Builtin::StrRawPtr | Builtin::StrFromRaw | Builtin::StrPtr | Builtin::StrLen
            | Builtin::StrFromParts | Builtin::BitAndU64 | Builtin::BitOrU64 | Builtin::BitXorU64 | Builtin::BitShlU64
            | Builtin::BitShrU64 | Builtin::WrappingMulU64 | Builtin::WrappingAddU64 | Builtin::BitAndU8 | Builtin::BitOrU8
            | Builtin::BitShlU8 | Builtin::BitShrU8 | Builtin::BitAndBool | Builtin::BitOrBool | Builtin::BoolToU8 | Builtin::Abort
            | Builtin::IoArgc | Builtin::IoArgvAt | Builtin::CompileError | Builtin::SimdMatchU8x16
            | Builtin::CtzU32 | Builtin::CtzU64 | Builtin::ClzU64 | Builtin::PopcntU32 | Builtin::SimdHasAvx2 | Builtin::SimdLoadU32x8
            | Builtin::SimdStoreU32x8 | Builtin::SimdPermuteU32x8 | Builtin::MemReadU64Unaligned | Builtin::IoStdinBuf
            | Builtin::IoWriteStderrBytes | Builtin::HashSeed | Builtin::FoldedMulU64 | Builtin::ThreadJoin | Builtin::MutexLock
            | Builtin::MutexTryLock | Builtin::MutexUnlock | Builtin::FutexWait | Builtin::FutexWakeOne | Builtin::SpinHint
            | Builtin::ThreadYield | Builtin::FutexWakeAll | Builtin::RwLockNew | Builtin::RwLockRead | Builtin::RwLockWrite
            | Builtin::RwLockUnlockRead | Builtin::RwLockUnlockWrite | Builtin::RwLockFree | Builtin::AtomicFence
            | Builtin::TaskGroupNew | Builtin::TaskPark | Builtin::TaskCurrent | Builtin::Cancels | Builtin::TaskRun | Builtin::CallC
            | Builtin::SchedState | Builtin::ThreadBlocks => Vec::new(),
        }
    }
}

/// The functions of `std/core/tasks.ks` that code generation calls.
#[derive(Debug, Clone, Copy)]
pub struct TaskFns {
    /// Runs a frame and blocks the thread until it is done.
    pub block_on: usize,
    pub group_new: usize,
    /// Waits, as a task, for the tasks of a group.
    pub group_wait: usize,
}

/// The functions of `std/core/jobs.ks` that code generation calls, and the two for the start of any task.
#[derive(Debug, Clone, Copy)]
pub struct JobFns {
    pub par_for: usize,
    pub par_reduce: usize,
    pub group_new: usize,
    pub task_new: usize,
    pub task_start: usize,
}

/// The functions of `std/core/cells.ks` that code generation calls for the results of tasks and threads.
#[derive(Debug, Clone, Copy)]
pub struct CellFns {
    pub new: usize,
    /// True if nobody wants the result any more.
    pub done: usize,
    pub give: usize,
}

#[derive(Debug, Clone)]
pub enum HirCallee {
    Fn(usize),
    ExternFn(usize),
    Builtin(Builtin),
}

#[derive(Debug, Clone)]
pub enum HirArg {
    Value(HirExpr),
    Inout(HirPlace),
}

#[derive(Debug, Clone)]
pub struct HirMatchArm {
    pub pattern: HirPattern,
    pub body: HirExpr,
    pub partial_drops: PartialDrops,
}

#[derive(Debug, Clone)]
pub enum HirPattern {
    Wildcard,
    Bind(usize),
    IntLit(i64),
    BoolLit(bool),
    CharLit(u32),
    Variant {
        enum_id: usize,
        variant_idx: usize,
        fields: Vec<HirPattern>,
    },
    Tuple(Vec<HirPattern>),
    /// One pattern for each field, in declaration order.
    Struct(Vec<HirPattern>),
}

#[derive(Debug, Clone)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum RcAccessKind {
    WithRef,
    GetMut {
        is_unique_fn: usize,
        option_enum_id: usize,
    },
    MakeMut {
        make_unique_fn: usize,
    },
}

#[derive(Debug, Clone)]
pub enum HirExprKind {
    IntLit(i64),
    U8Lit(u8),
    UsizeLit(u64),
    IntVal(u128),
    FloatLit(f64),
    BoolLit(bool),
    CharLit(u32),
    StrLit(String),
    UnitLit,
    Place(HirPlace),
    /// Moves a local variable out of its slot, clearing its drop flag.
    MoveLocal(usize),
    /// Moves a field (or nested field) out of an owned struct local without copying.
    MoveField(HirPlace),
    /// Compiler-internal: takes the address of a local variable for closure capture.
    AddrOfLocal(usize),
    /// Compiler-internal: the address of a place, as returned by a `-> let T` or `-> inout T`
    /// function. The type is a `Ty::CapturePtr`.
    AddrOf(HirPlace),
    /// Constructs a closure environment struct value of type `Ty::Closure(cid)`.
    ClosureLit {
        closure_id: usize,
        fields: Vec<HirExpr>,
    },
    /// Zero-sized function item value of type `Ty::FnItem(fn_id)`.
    FnItemLit(usize),
    /// C-ABI function pointer to a concrete top-level function (`fn_id`).
    CFnPtr(usize),
    /// Boxes a move-only closure into a heap-allocated `Box[fn(..)]`.
    BoxClosure {
        closure_id: usize,
        closure_expr: Box<HirExpr>,
    },
    /// Calls a `Box[fn(..)]` value indirectly through its function pointer.
    CallBoxedFn {
        callee: Box<HirExpr>,
        args: Vec<HirExpr>,
    },
    /// Spawns an OS thread running a `move`-only `Sendable` closure, returning `JoinHandle[R]`.
    ThreadSpawn {
        closure_id: usize,
        closure_expr: Box<HirExpr>,
        handle_struct_id: usize,
        ret_ty: Ty,
    },
    /// Spawns a scoped OS thread borrowing `Sync` locals, appending its handle to `scope`.
    ScopeSpawn {
        scope_expr: Box<HirExpr>,
        push_fn_id: usize,
        closure_id: usize,
        closure_expr: Box<HirExpr>,
    },
    /// Starts a task of a `task_group`. The type is `Task[T]`, or `()` if the closure returns nothing.
    TaskGroupSpawn {
        group_expr: Box<HirExpr>,
        closure_id: usize,
        closure_expr: Box<HirExpr>,
    },
    /// In-place access to the element of a `MutElem[T]` (`with_mut`, `with_ref`).
    MutElemAccess {
        elem_expr: Box<HirExpr>,
        closure_id: usize,
        closure_expr: Box<HirExpr>,
    },
    /// Shared or unique-mutable access to `Rc[T]` / `Arc[T]` contents (`with_ref`, `get_mut`, `make_mut`).
    RcAccess {
        rc_expr: Box<HirExpr>,
        kind: RcAccessKind,
        closure_id: usize,
        closure_expr: Box<HirExpr>,
        inner_ty: Ty,
    },
    /// Address-based closure access used by `Pool[T].{with_ref,with_mut}` (returns `Option[R]` when
    /// `option_enum_id` is `Some`, returning `None` if `addr_expr` is null) and
    /// `RegionBox[T].{with_ref,with_mut}` (`option_enum_id: None`, non-null pointer).
    AddrAccess {
        addr_expr: Box<HirExpr>,
        closure_id: usize,
        closure_expr: Box<HirExpr>,
        inner_ty: Ty,
        option_enum_id: Option<usize>,
    },
    /// Parallel `par for` loop (optionally with reduction) running on the shared work-stealing pool.
    ParFor {
        start: Box<HirExpr>,
        end: Box<HirExpr>,
        grain: Option<Box<HirExpr>>,
        env_struct_id: usize,
        env_fields: Vec<HirExpr>,
        /// Which of `env_fields` the kernel writes through.
        env_written: Vec<bool>,
        kernel_fn_id: usize,
        reduce_init: Option<Box<HirExpr>>,
        combine_fn_id: Option<usize>,
        acc_ty: Option<Ty>,
    },
    VectorFor {
        var_local: usize,
        start: Box<HirExpr>,
        end: Box<HirExpr>,
        width: usize,
        body: HirBlock,
    },
    /// Sub-slicing a slice, array, `List`, `String`, `Bytes`, or `Str`.
    Slice {
        base: Box<HirExpr>,
        start: Option<Box<HirExpr>>,
        end: Option<Box<HirExpr>>,
    },
    ArrayLit(Vec<HirExpr>),
    TupleLit(Vec<HirExpr>),
    TupleIndex {
        base: Box<HirExpr>,
        index: usize,
    },
    Try {
        expr: Box<HirExpr>,
        ok_variant: usize,
        err_variant: usize,
        ret_enum_id: usize,
        is_result: bool,
        partial_drops: PartialDrops,
    },
    ArrayFilled {
        value: Box<HirExpr>,
        len: usize,
    },
    Cast {
        expr: Box<HirExpr>,
        to: Ty,
        kind: CastKind,
    },
    TryCast {
        expr: Box<HirExpr>,
        to: Ty,
        option_enum_id: usize,
    },
    StructLit {
        struct_id: usize,
        fields: Vec<HirExpr>,
        order: FieldOrder,
    },
    EnumLit {
        enum_id: usize,
        variant_idx: usize,
        fields: Vec<HirExpr>,
        order: FieldOrder,
    },
    Call {
        callee: HirCallee,
        args: Vec<HirArg>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<HirExpr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<HirExpr>,
        rhs: Box<HirExpr>,
    },
    If {
        cond: Box<HirExpr>,
        then_block: HirBlock,
        else_branch: Option<Box<HirExpr>>,
    },
    Match {
        scrutinee: Box<HirExpr>,
        arms: Vec<HirMatchArm>,
    },
    Block(HirBlock),
    Relaxed(HirBlock),
    Return {
        value: Option<Box<ExprOrNone>>,
        partial_drops: PartialDrops,
    },
    Break {
        partial_drops: PartialDrops,
    },
    Continue {
        partial_drops: PartialDrops,
    },
    /// Portable SIMD operation lowered directly to LLVM `<N x T>` / `<N x i1>` vector IR.
    SimdOp {
        op: SimdOp,
        args: Vec<HirExpr>,
    },
    /// Vector load from `Slice[T]`, `SliceMut[T]`, `List[T]`, or `Array[T, M]` at element index `idx`.
    SimdLoad {
        src: Box<HirExpr>,
        idx: Box<HirExpr>,
        unchecked: bool,
        elem: Ty,
        len: usize,
    },
    /// Vector store into `inout List[T]`, `inout SliceMut[T]`, or `inout Array[T, M]` at element index `idx`.
    SimdStore {
        vec: Box<HirExpr>,
        dst_place: HirPlace,
        idx: Box<HirExpr>,
        unchecked: bool,
        elem: Ty,
        len: usize,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SimdOp {
    Splat,
    From,
    Get(usize),
    Set(usize),
    Min,
    Max,
    /// `b < a ? b : a`, so a NaN in `a` stays. Floats only.
    MinFast,
    MaxFast,
    Abs,
    Sqrt,
    /// `1 / sqrt(x)` to about 10 digits, `f64` lanes only.
    ApproxRecipSqrt,
    ApproxRecip,
    MulAdd,
    Floor,
    Ceil,
    Round,
    Sum,
    Product,
    ReduceMin,
    ReduceMax,
    Shuffle(Vec<usize>),
    TableLookup,
    /// `pshufb`: 0 for an index with the highest bit set, and else its lowest 4 bits count.
    TableLookupFast,
    MaskAny,
    MaskAll,
    MaskSelect,
    MaskToBitmask,
}

pub type ExprOrNone = HirExpr;
