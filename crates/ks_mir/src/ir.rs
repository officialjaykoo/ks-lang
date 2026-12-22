use ks_sema::{Builtin, CastKind, RcAccessKind, SimdOp, Ty};
use ks_syntax::{BinOp, ParamConv, Span, UnaryOp};

/// Index into `MirBody::locals`. `_0` is always the return place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LocalId(pub u32);

pub const RETURN_PLACE: LocalId = LocalId(0);

/// Index into `MirBody::blocks`. `bb0` is always the entry block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BasicBlockId(pub u32);

pub const START_BLOCK: BasicBlockId = BasicBlockId(0);

/// A complete MIR module corresponding 1-to-1 with `HirModule::functions`.
#[derive(Debug, Clone)]
pub struct MirModule {
    pub functions: Vec<MirFn>,
}

/// One function entry in `MirModule`.
#[derive(Debug, Clone)]
pub struct MirFn {
    pub fn_id: usize,
    pub name: String,
    pub body: MirFnBody,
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
    pub mod_idx: Option<usize>,
    pub span: Span,
    pub relaxed: bool,
    pub is_cold: bool,
    pub is_c_abi: bool,
    pub export_name: Option<String>,
    /// Parameter locals (`_1..=_P`), in source declaration order.
    pub params: Vec<LocalId>,
    /// All locals in the function: `_0` is return place, `_1..=_P` are params, rest are user locals & temps.
    pub locals: Vec<LocalDecl>,
    /// Basic blocks in the CFG (`bb0` is entry).
    pub blocks: Vec<BasicBlockData>,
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
    VectorFor {
        vf_index: usize,
        var_local: LocalId,
        start: Operand,
        end: Operand,
        width: usize,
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
        /// (`sqrt`, `vector for` bodies, ...) gets `reassoc contract`.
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
