use std::collections::{HashMap, HashSet};

use std::sync::Arc;
use ks_sema::{
    Builtin, CastKind, HirClosure, HirEnum, HirExternFn, HirMultiversion,
    HirReferenceCheck, HirRequires, HirStruct, CellFns, JobFns, LenEffect, LenFn, LangItem, MemoryFns, RcAccessKind, SimdOp, TaskFns, Ty, TyTables,
};
use crate::passes::facts::State;
use crate::passes::suspend::Suspends;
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
    /// `@reference(...)` checks, which only `ksc test` runs.
    pub reference_checks: Vec<HirReferenceCheck>,
    /// `@multiversion(...)` functions.
    pub multiversion_fns: Vec<HirMultiversion>,
    /// The functions that return a length, and which one.
    pub len_fns: HashMap<usize, LenFn>,
    /// Other functions of `List` that say something about lengths.
    pub len_effects: HashMap<usize, LenEffect>,
    /// See `HirModule::bit_ops`.
    pub bit_ops: HashMap<usize, BinOp>,
    /// What each function asks of its callers.
    pub requires: HashMap<usize, Vec<HirRequires>>,
    /// See `alias::exclusive_lists`: for each function and parameter, whether it may exchange the buffers
    /// of lists in it.
    pub trades: Vec<Vec<bool>>,
    /// The functions that may wait without blocking their thread.
    pub suspends: Suspends,
    /// See `HirModule::task_fns`.
    pub task_fns: Option<TaskFns>,
    /// See `HirModule::job_fns`.
    pub job_fns: Option<JobFns>,
    /// See `HirModule::cell_fns`.
    pub cell_fns: Option<CellFns>,
    /// See `HirModule::memory_fns`.
    pub memory_fns: Option<MemoryFns>,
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
    /// Parameter 1 is a reference behind `Rc` or `Arc`, which others may read too.
    pub has_shared_ref_param: bool,
    /// The whole body is `@fast_math`.
    pub relaxed: bool,
    pub is_cold: bool,
    pub noinline: bool,
    pub params: Vec<MirParam>,
    pub ret_ty: Ty,
    pub body: MirBody,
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExclusiveList {
    pub root: ListRoot,
    /// The type of the list.
    pub ty: Ty,
}

/// CFG body of a single monomorphized KS-Lang function.
#[derive(Debug, Clone, Default)]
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
    /// Something else has lowered, proven and changed it already, so nothing here does. For `bench/mir`.
    pub is_finished: bool,
    /// Why the accesses with `Why::Proof` are in bounds.
    pub proofs: Vec<Proof>,
    /// Why the call at the end of a block has what its callee requires, one proof for each fact.
    pub calls: Vec<(BasicBlockId, Vec<Proof>)>,
    /// What the prover knows at the start of each block, so that it does not have to find it again.
    /// `None` after a change to the body. The verifier checks it.
    pub known: Option<Arc<Vec<Option<Arc<State>>>>>,
    /// For the kernel of a `par for`: what holds around the loop, about the parameters. The
    /// verifier finds it again in the functions that start the loop.
    pub given: Vec<Fact>,
    /// The loop nests that check their largest indices before they start.
    pub nests: Vec<Nest>,
    /// The locals that are only an index with `checked` in front.
    pub checked_indices: HashSet<LocalId>,
    /// The results of arithmetic that the compiler adds and that may wrap: no overflow check.
    pub wraps: HashSet<LocalId>,
    /// The slices and vector accesses with `checked` in front of their range or index.
    pub checked_ranges: HashSet<Span>,
    /// The conditions that check, right before a call, what its callee requires. Each is a local
    /// that only one branch reads.
    pub call_checks: HashMap<LocalId, CallCheck>,
}

/// What a condition in `MirBody::call_checks` checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallCheck {
    pub callee: usize,
    /// Which one in `MirModule::requires`, and which of its facts.
    pub requires: usize,
    pub fact: usize,
    /// The program says `checked` there.
    pub is_meant: bool,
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

/// A location in memory. It is aligned to its type, wherever it is; the exceptions, SIMD accesses
/// to elements, say so in `align`.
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

    pub fn for_each_local(&mut self, f: &mut impl FnMut(&mut LocalId)) {
        f(&mut self.local);
        for e in &mut self.projection {
            if let PlaceElem::Index(i) | PlaceElem::IndexUnchecked(i, _) = e {
                f(i);
            }
        }
    }

    pub fn each_local(&self, f: &mut impl FnMut(LocalId)) {
        f(self.local);
        for e in &self.projection {
            if let PlaceElem::Index(i) | PlaceElem::IndexUnchecked(i, _) = e {
                f(*i);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PlaceElem {
    Field(usize),
    TupleIndex(usize),
    Index(LocalId),
    /// An index that is not checked, for this reason.
    IndexUnchecked(LocalId, Why),
    /// After the index of an `@soa` list: the element of the array of this field. Without it, the
    /// index is not a place, which `passes::soa` makes sure of.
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
    /// A struct, tuple, array or variant without fields inside a constant table.
    Aggregate { kind: AggregateKind, parts: Vec<MirConst>, ty: Ty },
}

impl MirConst {
    /// An array of constants with at least this many scalars is copied from static memory; below
    /// it, single stores let LLVM keep the values in registers.
    pub const STATIC_LEAVES: usize = 5;

    /// The number of scalars in the value.
    pub fn leaves(&self) -> usize {
        match self {
            MirConst::Aggregate { kind: AggregateKind::Enum { .. }, .. } => 1,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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
        /// Why an integer division has no check that `rhs` is not 0.
        nonzero: Option<Why>,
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
        /// The range is not checked, for this reason. That a `Str` starts and ends between
        /// characters is.
        unchecked: Option<Why>,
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
        /// Not checked, for this reason.
        unchecked: Option<Why>,
        elem: Ty,
        len: usize,
        /// The address is a multiple of this many bytes, and no more is known.
        align: u32,
    },
    CheckedU64Op {
        op: CheckedU64Op,
        lhs: Operand,
        rhs: Operand,
    },
    ContainerLen(Place),
    /// True if the sum of `factor * number` is at most `max`. No step of it wraps.
    AtMost {
        terms: Vec<(Operand, i64)>,
        max: i128,
    },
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
        /// Not checked, for this reason.
        unchecked: Option<Why>,
        elem: Ty,
        len: usize,
        /// The address is a multiple of this many bytes, and no more is known.
        align: u32,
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
        /// Idle threads take parts of the range, and a part of this many steps is not split.
        grain: Operand,
        env_struct_id: usize,
        /// The captures; the parameters of the kernel are its bounds, these, and those of `reduce`.
        env_fields: Vec<Operand>,
        kernel_fn_id: usize,
        reduce: Option<ParReduce>,
    },
}

/// The grain of a `par for` without `grain:`.
pub const DEFAULT_GRAIN: i128 = 1;

/// The `reduce(..)` of a `par for`: `combine_fn_id` joins `init` and the parts, in order.
#[derive(Debug, Clone)]
pub struct ParReduce {
    pub init: Operand,
    pub combine_fn_id: usize,
    pub ty: Ty,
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
    /// Stops the program, for this reason.
    Abort(String),
}

/// Why an access has no bounds check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Why {
    /// It follows from known facts: an index into `MirBody::proofs`. A range has two proofs there,
    /// one after the other: that it starts before its end, and that it ends in the container.
    Proof(usize),
    /// An access before it, in the same block, is to the same index of the same container.
    SameIndex,
    /// The program says so, in an `unsafe` block.
    Unsafe,
    /// Of a divisor in a body that is finished: it is above zero.
    Positive,
}

/// A number that facts are about.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Term {
    /// Two `usize` locals multiplied, without overflow. The smaller one is first.
    Product(LocalId, LocalId),
    /// The value of a local with an unsigned type of up to 64 bits.
    Local(LocalId),
    Len(Container),
    /// The value of a `usize` field.
    Field(Container),
    /// The value of a local with a signed type of up to 64 bits. The only term that may be below zero.
    Signed(LocalId),
    /// 1 if this local, which is a `Signed` one, is zero, and 0 if not. So `<= 0` says that it is
    /// not zero, whatever its sign.
    IsZero(LocalId),
}

impl Term {
    pub fn is_signed(&self) -> bool {
        matches!(self, Term::Signed(_))
    }

    /// The local that this is the value of.
    pub fn as_local(&self) -> Option<LocalId> {
        match self {
            Term::Local(id) | Term::Signed(id) => Some(*id),
            Term::Product(..) | Term::Len(_) | Term::Field(_) | Term::IsZero(_) => None,
        }
    }

    /// The locals that this is the value of, or that it is in. A single one is there twice.
    pub fn roots(&self) -> [LocalId; 2] {
        match self {
            Term::Product(a, b) => [*a, *b],
            Term::Local(id) | Term::Signed(id) | Term::IsZero(id) => [*id; 2],
            Term::Len(c) | Term::Field(c) => [c.local; 2],
        }
    }

    /// Changes the locals that this is about.
    pub fn for_each_local(&mut self, f: &mut dyn FnMut(&mut LocalId)) {
        match self {
            Term::Product(a, b) => {
                f(a);
                f(b);
                if a > b {
                    std::mem::swap(a, b);
                }
            }
            Term::Local(id) | Term::Signed(id) | Term::IsZero(id) => f(id),
            Term::Len(c) | Term::Field(c) => f(&mut c.local),
        }
    }
}

/// A list or slice with a length that can be followed: a local, or a field inside of one. In
/// `Term::Field`, a `usize` field.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Container {
    pub local: LocalId,
    pub fields: Vec<Part>,
}

/// A step from a value to a part of it that is always there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Field(usize),
    Tuple(usize),
}

impl Part {
    pub fn of(e: &PlaceElem) -> Option<Self> {
        match e {
            PlaceElem::Field(f) => Some(Part::Field(*f)),
            PlaceElem::TupleIndex(i) => Some(Part::Tuple(*i)),
            _ => None,
        }
    }

    pub fn elem(self) -> PlaceElem {
        match self {
            Part::Field(f) => PlaceElem::Field(f),
            Part::Tuple(i) => PlaceElem::TupleIndex(i),
        }
    }
}

/// A linear inequality over the integers: the sum of `factor * term` is at most `max`. The terms
/// are sorted, and no factor is zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fact {
    pub terms: Vec<(Term, i64)>,
    pub max: i128,
}

impl Fact {
    pub fn new(terms: impl IntoIterator<Item = (Term, i64)>, max: i128) -> Self {
        Self { terms: Vec::new(), max }.plus(1, &Fact { terms: terms.into_iter().collect(), max: 0 })
    }

    /// The sum of `self` and `times * other`.
    pub fn plus(&self, times: i64, other: &Fact) -> Self {
        let mut terms = self.terms.clone();
        for (t, factor) in &other.terms {
            match terms.binary_search_by(|(have, _)| have.cmp(t)) {
                Ok(i) => {
                    terms[i].1 += times * factor;
                    if terms[i].1 == 0 {
                        terms.remove(i);
                    }
                }
                Err(i) => terms.insert(i, (t.clone(), times * factor)),
            }
        }
        Self { terms, max: self.max + i128::from(times) * other.max }
    }
}

/// Where a fact comes from. A prover that learns facts in another way adds a variant here; the
/// proofs and their check stay as they are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The condition at the end of this block went the way that leads to the access.
    Branch(BasicBlockId),
    /// The function requires it.
    Requires,
    /// It holds wherever the `par for` that this kernel belongs to starts.
    Outside,
    /// The `assert` at the end of this block passed.
    Assert(BasicBlockId),
    /// A value or a length was assigned in this block.
    Assign(BasicBlockId),
    /// The local is this constant wherever it is used.
    Constant,
    /// No `usize` is below zero.
    NonNegative,
    /// No `usize` is above `usize::MAX`.
    Largest,
    /// The value was computed in this block. Operators wrap, so where the fact needs a result that
    /// did not, these steps show it.
    Computed(BasicBlockId, Arc<[Step]>),
    /// An access in this block had an index that is in bounds.
    Index(BasicBlockId),
    /// The index never gets smaller as the loops of this nest go on, and this is its last value.
    Nest(usize),
    /// This fact, which holds, multiplied with the local.
    Times(LocalId, Box<Fact>),
    /// The number is above zero, or below it, as these steps show, so it is not zero.
    Sign(Arc<[Step]>),
    /// Added up from these, before a variable in them changed.
    Sum(Arc<[Step]>),
}

/// `times * fact`, one line of a proof. `times` is positive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub times: i64,
    pub fact: Fact,
    pub source: Source,
}

/// The steps add up to `goal`, or to more than it says. Each fact holds at the access or call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    /// For an access `index - len <= -1`.
    pub goal: Fact,
    pub steps: Vec<Step>,
}

impl Proof {
    /// True if it shows that a divisor is above zero, and not only that it is not zero.
    pub fn is_positive(&self) -> bool {
        self.goal.max < 0 && matches!(self.goal.terms.as_slice(), [(t, -1)] if !matches!(t, Term::IsZero(_)))
    }

    /// True if it relies on arithmetic, on `requires` or on an index that passed its check. LLVM sees conditions,
    /// but does not follow these around a loop.
    pub fn is_deep(&self) -> bool {
        fn any(steps: &[Step]) -> bool {
            steps.iter().any(|s| match &s.source {
                Source::Index(_) | Source::Computed(..) | Source::Requires | Source::Outside => true,
                Source::Sum(steps) | Source::Sign(steps) => any(steps),
                _ => false,
            })
        }
        any(&self.steps)
    }
}

/// An index that grows with every variable in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum IndexExpr {
    Const(u64),
    /// A local that does not change in the nest.
    Fixed(LocalId),
    LoopVar(LocalId),
    Add(Box<IndexExpr>, Box<IndexExpr>),
    Mul(Box<IndexExpr>, Box<IndexExpr>),
}

/// A copy of a loop nest that only runs if its largest indices are in bounds.
#[derive(Debug, Clone)]
pub struct Nest {
    /// The nest is what this block dominates.
    pub entry: BasicBlockId,
    /// From the outermost to the innermost.
    pub loops: Vec<NestLoop>,
    /// Index expressions, and the locals that hold their value in the last round of every loop.
    pub largest: Vec<(IndexExpr, LocalId)>,
}

/// `for var in ..end`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NestLoop {
    pub header: BasicBlockId,
    /// The first block of the body.
    pub body: BasicBlockId,
    pub var: LocalId,
    pub end: LocalId,
}

/// The alignment that every element of an array, slice or list of `elem` has.
pub fn simd_elem_align(elem: &Ty) -> u32 {
    elem.int_bits().map_or(1, |bits| bits / 8).max(match elem {
        Ty::F64 => 8,
        Ty::F32 => 4,
        _ => 1,
    })
}

/// The walks over operands and places, once for changing them and once for reading them.
macro_rules! walks {
    ($operands:ident, $places:ident, $base:ident, $place:ident $(, $m:tt)?) => {
        fn $base(base: &$($m)? MirSliceBase, f: &mut impl FnMut(&$($m)? Operand)) {
            if let MirSliceBase::Operand(op) = base {
                f(op);
            }
        }

        impl Rvalue {
            pub fn $operands(&$($m)? self, f: &mut impl FnMut(&$($m)? Operand)) {
                match self {
                    Rvalue::Use(op)
                    | Rvalue::UnaryOp { operand: op, .. }
                    | Rvalue::Cast { operand: op, .. }
                    | Rvalue::TryCast { operand: op, .. }
                    | Rvalue::Repeat { operand: op, .. }
                    | Rvalue::BoxClosure { env: op, .. } => f(op),
                    Rvalue::BinaryOp { lhs, rhs, .. } | Rvalue::CheckedU64Op { lhs, rhs, .. } => {
                        f(lhs);
                        f(rhs);
                    }
                    Rvalue::Aggregate { operands, .. } | Rvalue::SimdOp { args: operands, .. } => operands.into_iter().for_each(f),
                    Rvalue::Slice { base, start, end, .. } => {
                        $base(base, f);
                        start.into_iter().chain(end).for_each(f);
                    }
                    Rvalue::SimdLoad { src, idx, .. } => {
                        $base(src, f);
                        f(idx);
                    }
                    Rvalue::Select { cond, on_true, on_false } => [cond, on_true, on_false].into_iter().for_each(f),
                    Rvalue::AtMost { terms, .. } => terms.into_iter().for_each(|(op, _)| f(op)),
                    Rvalue::Ref { .. } | Rvalue::Discriminant(_) | Rvalue::ContainerLen(_) => {}
                }
            }
        }

        impl StatementKind {
            /// The operands, in the order they are evaluated.
            pub fn $operands(&$($m)? self, f: &mut impl FnMut(&$($m)? Operand)) {
                match self {
                    StatementKind::Assign(_, rv) => rv.$operands(f),
                    StatementKind::SimdStore { vec, idx, .. } => {
                        f(vec);
                        f(idx);
                    }
                    StatementKind::BindBorrow { .. }
                    | StatementKind::SetDiscriminant { .. }
                    | StatementKind::StorageLive(_)
                    | StatementKind::StorageDead(_)
                    | StatementKind::Nop => {}
                }
            }
        }

        fn $place(op: &$($m)? Operand, f: &mut impl FnMut(&$($m)? Place)) {
            if let Operand::Copy(p) | Operand::Move(p) = op {
                f(p);
            }
        }

        impl StatementKind {
            /// All places, in the order they are evaluated.
            pub fn $places(&$($m)? self, f: &mut impl FnMut(&$($m)? Place)) {
                if let StatementKind::Assign(
                    _,
                    Rvalue::Ref { place, .. }
                    | Rvalue::Discriminant(place)
                    | Rvalue::ContainerLen(place)
                    | Rvalue::Slice { base: MirSliceBase::Place(place), .. }
                    | Rvalue::SimdLoad { src: MirSliceBase::Place(place), .. },
                ) = self
                {
                    f(place);
                }
                self.$operands(&mut |op| $place(op, f));
                match self {
                    StatementKind::Assign(p, _)
                    | StatementKind::BindBorrow { place: p, .. }
                    | StatementKind::SimdStore { dst: p, .. }
                    | StatementKind::SetDiscriminant { place: p, .. } => f(p),
                    StatementKind::StorageLive(_) | StatementKind::StorageDead(_) | StatementKind::Nop => {}
                }
            }
        }

        impl MirCallee {
            pub fn $operands(&$($m)? self, f: &mut impl FnMut(&$($m)? Operand)) {
                match self {
                    MirCallee::Fn(_) | MirCallee::ExternFn(_) | MirCallee::Builtin(_) => {}
                    MirCallee::BoxedFn(op)
                    | MirCallee::ThreadSpawn { env: op, .. }
                    | MirCallee::ScopeSpawn { env: op, .. }
                    | MirCallee::RcAccess { rc: MirRcTarget::Place(_), env: op, .. } => f(op),
                    MirCallee::MutElemAccess { guard: a, env, .. }
                    | MirCallee::RcAccess { rc: MirRcTarget::Operand(a), env, .. }
                    | MirCallee::AddrAccess { addr: a, env, .. }
                    | MirCallee::TaskGroupSpawn { group: a, env, .. } => {
                        f(a);
                        f(env);
                    }
                    MirCallee::ParFor { start, end, grain, env_fields, reduce, .. } => {
                        [start, end, grain].into_iter().chain(env_fields).for_each(&mut *f);
                        if let Some(r) = reduce {
                            f(&$($m)? r.init);
                        }
                    }
                }
            }
        }

        impl TerminatorKind {
            /// All places, in the order they are evaluated.
            pub fn $places(&$($m)? self, f: &mut impl FnMut(&$($m)? Place)) {
                if let TerminatorKind::Call {
                    callee: MirCallee::RcAccess { rc: MirRcTarget::Place(p), .. } | MirCallee::ScopeSpawn { scope: p, .. },
                    ..
                } = self
                {
                    f(p);
                }
                match self {
                    TerminatorKind::Call { callee, args, destination, .. } => {
                        callee.$operands(&mut |op| $place(op, f));
                        for a in args {
                            match a {
                                MirArg::Operand(op) => $place(op, f),
                                MirArg::Inout(p) => f(p),
                            }
                        }
                        destination.into_iter().for_each(f);
                    }
                    TerminatorKind::Drop { place, .. } => f(place),
                    TerminatorKind::SwitchInt { discr, .. } => $place(discr, f),
                    _ => {}
                }
            }
        }
    };
}

walks!(for_each_operand, for_each_place, slice_base_operand, operand_place, mut);
walks!(each_operand, each_place, slice_base_operand_ref, operand_place_ref);

impl StatementKind {
    pub fn for_each_local(&mut self, f: &mut impl FnMut(&mut LocalId)) {
        self.for_each_place(&mut |p| p.for_each_local(f));
        if let StatementKind::BindBorrow { local, .. }
        | StatementKind::StorageLive(local)
        | StatementKind::StorageDead(local) = self
        {
            f(local);
        }
    }
}

impl TerminatorKind {
    pub fn for_each_target(&mut self, f: &mut impl FnMut(&mut BasicBlockId)) {
        match self {
            TerminatorKind::Goto { target } | TerminatorKind::Drop { target, .. } => f(target),
            TerminatorKind::SwitchInt { targets, otherwise, cold_targets, .. } => {
                targets.iter_mut().map(|(_, t)| t).for_each(&mut *f);
                f(otherwise);
                cold_targets.iter_mut().for_each(f);
            }
            TerminatorKind::Call { target, .. } => target.iter_mut().for_each(f),
            TerminatorKind::Return | TerminatorKind::Unreachable | TerminatorKind::Abort(_) => {}
        }
    }

    pub fn successors(&self) -> Vec<BasicBlockId> {
        match self {
            TerminatorKind::Goto { target } | TerminatorKind::Drop { target, .. } => vec![*target],
            TerminatorKind::SwitchInt { targets, otherwise, .. } => {
                targets.iter().map(|(_, t)| *t).chain([*otherwise]).collect()
            }
            TerminatorKind::Call { target, .. } => target.iter().copied().collect(),
            TerminatorKind::Return | TerminatorKind::Unreachable | TerminatorKind::Abort(_) => Vec::new(),
        }
    }

    /// The operands, in the order they are evaluated.
    pub fn for_each_operand(&mut self, f: &mut impl FnMut(&mut Operand)) {
        match self {
            TerminatorKind::SwitchInt { discr, .. } => f(discr),
            TerminatorKind::Call { callee, args, .. } => {
                callee.for_each_operand(f);
                for a in args {
                    if let MirArg::Operand(op) = a {
                        f(op);
                    }
                }
            }
            TerminatorKind::Goto { .. }
            | TerminatorKind::Drop { .. }
            | TerminatorKind::Return
            | TerminatorKind::Unreachable
            | TerminatorKind::Abort(_) => {}
        }
    }
}
