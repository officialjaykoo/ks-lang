use ks_sema::{
    Builtin, CastKind, HirClosure, HirEnum, HirExternFn, HirMultiversion,
    HirReferenceCheck, HirStruct, LangItem, RcAccessKind, SimdOp, Ty, TyTables,
};
use ks_syntax::{BinOp, ParamConv, Span, UnaryOp};

/// Index into `MirBody::locals`. `_0` is always the return place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

pub const RETURN_PLACE: LocalId = LocalId(0);

/// Index into `MirBody::blocks`. `bb0` is always the entry block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BasicBlockId(pub u32);

pub const START_BLOCK: BasicBlockId = BasicBlockId(0);

/// A whole program, with everything code generation needs. Functions, structs, enums and closures
/// have the same indices as in `HirModule`.
#[derive(Debug, Clone)]
pub struct MirModule {
    pub functions: Vec<MirFn>,
    pub structs: Vec<HirStruct>,
    pub enums: Vec<HirEnum>,
    pub closures: Vec<HirClosure>,
    /// The `Drop.drop` function of each struct.
    pub struct_drops: Vec<Option<usize>>,
    /// The `Drop.drop` function of each enum.
    pub enum_drops: Vec<Option<usize>>,
    pub extern_fns: Vec<HirExternFn>,
    pub link_libs: Vec<String>,
    /// The program needs the thread pool runtime.
    pub uses_par_pool: bool,
    /// `@reference(...)` checks, which only `ksc test` runs.
    pub reference_checks: Vec<HirReferenceCheck>,
    /// `@multiversion(...)` functions.
    pub multiversion_fns: Vec<HirMultiversion>,
}

impl MirModule {
    pub fn tables(&self) -> TyTables<'_> {
        TyTables {
            structs: &self.structs,
            enums: &self.enums,
            closures: &self.closures,
            struct_drops: &self.struct_drops,
            enum_drops: &self.enum_drops,
        }
    }

    /// True for `List[T]`, also when `T` is `@soa`.
    pub fn is_list(&self, sid: usize) -> bool {
        self.structs[sid].lang == Some(LangItem::List)
    }

    pub fn ty_needs_drop(&self, ty: &Ty) -> bool {
        self.tables().ty_needs_drop(ty)
    }
}

/// One function: its signature, what is known about it, and its body.
#[derive(Debug, Clone)]
pub struct MirFn {
    pub fn_id: usize,
    pub name: String,
    /// The source module; `None` for std.
    pub mod_idx: Option<usize>,
    pub span: Span,
    pub is_test: bool,
    pub export_name: Option<String>,
    pub is_c_abi: bool,
    /// The whole body is `@fast_math`.
    pub relaxed: bool,
    pub is_cold: bool,
    pub noinline: bool,
    pub params: Vec<MirParam>,
    pub ret_ty: Ty,
    pub body: MirFnBody,
}

#[derive(Debug, Clone)]
pub struct MirParam {
    pub conv: ParamConv,
    pub name: String,
    pub ty: Ty,
    /// Nothing else reaches the memory of this parameter while the function runs.
    pub noalias: bool,
    /// The function does not write the memory of this parameter.
    pub readonly: bool,
}

/// A `List` in a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ListRoot {
    pub local: LocalId,
    pub part: ListPart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ListPart {
    /// The parameter is the list.
    Whole,
    /// The list is this field of the parameter.
    Field(usize),
    /// The array of this element field, in a list of `@soa` elements.
    SoaField(usize),
}

impl ListRoot {
    /// Equal for the arrays of one `@soa` list.
    pub fn list(self) -> (LocalId, Option<usize>) {
        match self.part {
            ListPart::Field(f) => (self.local, Some(f)),
            ListPart::Whole | ListPart::SoaField(_) => (self.local, None),
        }
    }
}

/// See `MirBody::exclusive_lists`.
#[derive(Debug, Clone)]
pub struct ExclusiveList {
    pub root: ListRoot,
    /// The type of the list.
    pub ty: Ty,
}

/// Either a lowered CFG `MirBody`, or a recorded unsupported construct during incremental migration.
#[derive(Debug, Clone)]
pub enum MirFnBody {
    Mir(MirBody),
    Unlowered { reason: String },
}

/// CFG body of a single monomorphized KS-Lang function.
#[derive(Debug, Clone)]
pub struct MirBody {
    pub fn_id: usize,
    pub name: String,
    /// Parameter locals (`_1..=_P`), in source declaration order.
    pub params: Vec<LocalId>,
    /// All locals in the function: `_0` is return place, `_1..=_P` are params, rest are user locals & temps.
    pub locals: Vec<LocalDecl>,
    /// Basic blocks in the CFG (`bb0` is entry).
    pub blocks: Vec<BasicBlockData>,
    /// Lists whose buffers stay apart: an element access in one never touches the buffer of
    /// another, at any two points of the body. Empty or at least two.
    pub exclusive_lists: Vec<ExclusiveList>,
}

impl MirBody {
    pub fn ret_ty(&self) -> &Ty {
        &self.locals[RETURN_PLACE.0 as usize].ty
    }
}

#[derive(Debug, Clone)]
pub struct LocalDecl {
    pub ty: Ty,
    pub name: Option<String>,
    pub mutable: bool,
    pub conv: Option<ParamConv>,
    pub is_param_ptr: bool,
    pub needs_drop: bool,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct BasicBlockData {
    pub label: Option<&'static str>,
    pub statements: Vec<Statement>,
    pub terminator: Option<Terminator>,
    pub is_cleanup: bool,
}

impl BasicBlockData {
    pub fn new(is_cleanup: bool) -> Self {
        Self {
            label: None,
            statements: Vec::new(),
            terminator: None,
            is_cleanup,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub local: LocalId,
    pub projection: Vec<PlaceElem>,
    pub ty: Ty,
}

impl Place {
    pub fn from_local(local: LocalId, ty: Ty) -> Self {
        Self {
            local,
            projection: Vec::new(),
            ty,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaceElem {
    Field(usize),
    TupleIndex(usize),
    Index(LocalId),
    IndexUnchecked(LocalId),
    SoaField(usize),
    Deref,
    DerefCapture,
    Downcast(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operand {
    Copy(Place),
    Move(Place),
    Const(MirConst),
}

impl Operand {
    pub fn ty(&self) -> &Ty {
        match self {
            Operand::Copy(p) | Operand::Move(p) => &p.ty,
            Operand::Const(c) => match c {
                MirConst::Int { ty, .. } | MirConst::UInt { ty, .. } | MirConst::Float { ty, .. } => ty,
                MirConst::Bool(_) => &Ty::Bool,
                MirConst::Char(_) => &Ty::Char,
                MirConst::Str(_) => &Ty::Str,
                MirConst::Aggregate { ty, .. } => ty,
                MirConst::Unit | MirConst::FnItem(_) | MirConst::CFnPtr(_) => &Ty::Unit,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirConst {
    Int { val: i128, ty: Ty },
    UInt { val: u128, ty: Ty },
    Float { bits: u64, ty: Ty },
    Bool(bool),
    Char(u32),
    Str(String),
    Unit,
    FnItem(usize),
    CFnPtr(usize),
    /// A struct, tuple or array inside a constant table.
    Aggregate { kind: AggregateKind, parts: Vec<MirConst>, ty: Ty },
}

impl MirConst {
    /// An array of constants with at least this many scalars is copied from static memory; below
    /// it, single stores let LLVM keep the values in registers.
    pub const STATIC_LEAVES: usize = 5;

    /// The number of scalars in the value.
    pub fn leaves(&self) -> usize {
        match self {
            MirConst::Aggregate { parts, .. } => parts.iter().map(MirConst::leaves).sum(),
            _ => 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AggregateKind {
    Struct(usize),
    Enum { enum_id: usize, variant_idx: usize },
    Tuple,
    Array(Ty),
    Closure(usize),
}

#[derive(Debug, Clone)]
pub enum MirSliceBase {
    Place(Place),
    Operand(Operand),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckedU64Op {
    Add,
    Sub,
    Mul,
}

#[derive(Debug, Clone)]
pub enum Rvalue {
    Use(Operand),
    BinaryOp {
        op: BinOp,
        lhs: Operand,
        rhs: Operand,
        relaxed: bool,
    },
    UnaryOp {
        op: UnaryOp,
        operand: Operand,
        relaxed: bool,
    },
    Cast {
        kind: CastKind,
        operand: Operand,
        to: Ty,
    },
    TryCast {
        operand: Operand,
        to: Ty,
        option_enum_id: usize,
    },
    Ref {
        place: Place,
        mutable: bool,
    },
    Aggregate {
        kind: AggregateKind,
        operands: Vec<Operand>,
    },
    Repeat {
        operand: Operand,
        len: usize,
    },
    Slice {
        base: MirSliceBase,
        start: Option<Operand>,
        end: Option<Operand>,
    },
    Discriminant(Place),
    BoxClosure {
        closure_id: usize,
        env: Operand,
    },
    SimdOp {
        op: SimdOp,
        args: Vec<Operand>,
        relaxed: bool,
    },
    SimdLoad {
        src: MirSliceBase,
        idx: Operand,
        unchecked: bool,
        elem: Ty,
        len: usize,
    },
    CheckedU64Op {
        op: CheckedU64Op,
        lhs: Operand,
        rhs: Operand,
    },
    ContainerLen(Place),
    /// `cond ? on_true : on_false`, both already computed. A `Simd[bool, W]` picks in each lane.
    Select {
        cond: Operand,
        on_true: Operand,
        on_false: Operand,
    },
}

#[derive(Debug, Clone)]
pub enum MirRcTarget {
    Operand(Operand),
    Place(Place),
}

#[derive(Debug, Clone)]
pub struct Statement {
    pub kind: StatementKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum StatementKind {
    Assign(Place, Rvalue),
    BindBorrow { local: LocalId, place: Place },
    SimdStore {
        vec: Operand,
        dst: Place,
        idx: Operand,
        unchecked: bool,
        elem: Ty,
        len: usize,
    },
    StorageLive(LocalId),
    StorageDead(LocalId),
    SetDiscriminant { place: Place, variant_idx: usize },
    Nop,
}

#[derive(Debug, Clone)]
pub enum MirCallee {
    Fn(usize),
    ExternFn(usize),
    Builtin(Builtin),
    BoxedFn(Operand),
    MutElemAccess {
        guard: Operand,
        closure_id: usize,
        env: Operand,
    },
    RcAccess {
        rc: MirRcTarget,
        kind: RcAccessKind,
        closure_id: usize,
        env: Operand,
        inner_ty: Ty,
    },
    AddrAccess {
        addr: Operand,
        closure_id: usize,
        env: Operand,
        inner_ty: Ty,
        option_enum_id: Option<usize>,
    },
    ThreadSpawn {
        closure_id: usize,
        env: Operand,
        handle_struct_id: usize,
        ret_ty: Ty,
    },
    ScopeSpawn {
        scope: Place,
        push_fn_id: usize,
        closure_id: usize,
        env: Operand,
    },
    TaskGroupSpawn {
        group: Operand,
        closure_id: usize,
        env: Operand,
    },
    ParFor {
        start: Operand,
        end: Operand,
        grain: Option<Operand>,
        env_struct_id: usize,
        env_fields: Vec<Operand>,
        kernel_fn_id: usize,
        reduce_init: Option<Operand>,
        combine_fn_id: Option<usize>,
        acc_ty: Option<Ty>,
    },
}

#[derive(Debug, Clone)]
pub enum MirArg {
    Operand(Operand),
    Inout(Place),
}

#[derive(Debug, Clone)]
pub struct Terminator {
    pub kind: TerminatorKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TerminatorKind {
    Goto {
        target: BasicBlockId,
    },
    SwitchInt {
        discr: Operand,
        targets: Vec<(u128, BasicBlockId)>,
        otherwise: BasicBlockId,
        /// Targets marked cold (e.g. `cold_path()`), mapped to LLVM `!prof` branch weights.
        cold_targets: Vec<BasicBlockId>,
    },
    Call {
        callee: MirCallee,
        args: Vec<MirArg>,
        destination: Option<Place>,
        target: Option<BasicBlockId>,
        /// Call sits inside `@fast_math` (function- or block-level): FP work it lowers to
        /// (`sqrt`, ...) gets `reassoc contract`.
        relaxed: bool,
    },
    Drop {
        place: Place,
        target: BasicBlockId,
    },
    Return,
    Unreachable,
    Abort,
}
