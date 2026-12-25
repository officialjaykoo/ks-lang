// The syntax tree: `crates/ks_syntax/src/ast.rs`. Every node owns its children, as there.

use lexer.Span
use lexer.Suffix

@derive(Debug)
pub type Module {
    items: List[Item],
}

pub type Attr {
    name: String,
    args: List[String],
    // Expression arguments (used by `@reference_case(e1, e2, ...)`).
    expr_args: List[Expr],
    span: Span,
}

@derive(Debug)
pub type Item {
    attrs: List[Attr],
    is_pub: bool,
    kind: ItemKind,
    span: Span,
}

pub enum ItemKind {
    Fn(FnDef),
    ExternFn(ExternFnDef),
    Type(TypeDef),
    Enum(EnumDef),
    Trait(TraitDef),
    Impl(ImplDef),
    Use(List[String]),
    ComptimeConst(name: String, ty: Option[TypeExpr], value: Expr),
    ComptimeBlock(Block),
}

@derive(Debug)
pub type ExternFnDef {
    abi: String,
    name: String,
    params: List[Param],
    ret_ty: Option[TypeExpr],
    span: Span,
}

@derive(Debug)
pub type TraitMethod {
    name: String,
    generics: List[GenericParam],
    params: List[Param],
    ret_ty: Option[TypeExpr],
    default_body: Option[Block],
    span: Span,
}

@derive(Debug)
pub type TraitDef {
    name: String,
    generics: List[GenericParam],
    assoc_types: List[String],
    methods: List[TraitMethod],
    span: Span,
}

@derive(Debug)
pub type VariantDef {
    name: String,
    fields: List[FieldDef],
    span: Span,
}

@derive(Debug)
pub type EnumDef {
    name: String,
    generics: List[GenericParam],
    variants: List[VariantDef],
    span: Span,
}

@derive(Debug)
pub type ImplMethod {
    is_pub: bool,
    def: FnDef,
}

@derive(Debug)
pub type ImplDef {
    is_unsafe: bool,
    generics: List[GenericParam],
    trait_mod: Option[String],
    trait_name: Option[String],
    target_mod: Option[String],
    target: String,
    target_args: List[TypeArg],
    assoc_types: List[(String, TypeExpr, Span)],
    methods: List[ImplMethod],
    span: Span,
}

@derive(Debug)
pub type GenericParam {
    is_comptime: bool,
    name: String,
    const_ty: Option[TypeExpr],
    bounds: List[String],
    // What the rest of the list says about associated types: `I.Item: Show` or `I.Item = i64`.
    assoc: List[AssocBound],
    span: Span,
}

// What a generic parameter list asks of an associated type of one of its parameters.
@derive(Debug)
pub type AssocBound {
    name: String,
    bounds: List[String],
    equals: Option[TypeExpr],
    span: Span,
}

@derive(Eq, Show)
pub enum ParamConv { Let, Inout, Sink, Comptime }

@derive(Debug)
pub type Param {
    conv: ParamConv,
    name: String,
    is_self: bool,
    ty: TypeExpr,
    span: Span,
}

@derive(Debug)
pub type FnDef {
    is_unsafe: bool,
    is_relaxed: bool,
    is_cold: bool,
    name: String,
    generics: List[GenericParam],
    params: List[Param],
    ret_ty: Option[TypeExpr],
    // Set for `-> let T` and `-> inout T`: the function returns a place, not a value.
    ret_place: Option[RetPlace],
    body: Block,
    span: Span,
}

impl FnDef {
    // The place of the condition after `requires`.
    pub fn requires_span(self) -> Option[Span] {
        match self.body.stmts.first()?.kind {
            StmtKind.Requires(cond) => Some(cond.span),
            _ => None,
        }
    }
}

// The access a function that returns a place gives to it.
@derive(Eq, Show)
pub enum RetPlace {
    // `-> let T`: read-only.
    Let,
    // `-> inout T`: the caller may change it.
    Inout,
}

@derive(Debug)
pub type FieldDef {
    name: String,
    ty: TypeExpr,
    span: Span,
}

@derive(Debug)
pub type TypeDef {
    name: String,
    generics: List[GenericParam],
    fields: List[FieldDef],
    span: Span,
}

@derive(Debug)
pub type TypeExpr {
    kind: TypeExprKind,
    span: Span,
}

// The marker traits that a `Box[fn() + Sendable + Sync]` promises for the closure in it.
@derive(Debug)
pub type FnMarks {
    sendable: bool,
    sync: bool,
}

pub enum TypeExprKind {
    Unit,
    Named(qualifier: Option[String], name: String, args: List[TypeArg]),
    Tuple(List[TypeExpr]),
    Ptr(Box[TypeExpr]),
    Fn(params: List[TypeExpr], ret: Box[TypeExpr], marks: FnMarks),
    CFn(params: List[TypeExpr], ret: Box[TypeExpr]),
}

pub enum TypeArg {
    Type(TypeExpr),
    ConstInt(u64, Span),
    ConstExpr(Expr),
}

pub type Block {
    stmts: List[Stmt],
    tail: Option[Box[Expr]],
    span: Span,
}

@derive(Debug)
pub type Stmt {
    kind: StmtKind,
    span: Span,
}

@derive(Eq, Show)
pub enum AssignOp {
    Assign,
    AddAssign,
    SubAssign,
    MulAssign,
    DivAssign,
    RemAssign,
    BitAndAssign,
    BitOrAssign,
    BitXorAssign,
    ShlAssign,
    ShrAssign,
}

pub enum StmtKind {
    Binding(mutable: bool, name: String, ty: Option[TypeExpr], value: Expr),
    TupleBinding(mutable: bool, names: List[String], ty: Option[TypeExpr], value: Expr),
    Assign(target: Expr, op: AssignOp, value: Expr),
    For(variable: String, start: Expr, end: Expr, body: Block),
    ForIter(bindings: List[String], is_tuple: bool, iter: Expr, body: Block),
    While(cond: Expr, body: Block),
    Loop(body: Block),
    Defer(Block),
    ErrDefer(Block),
    // What the function asks of its callers. Only the first statement of a function body, where
    // the parser puts the `requires` of its head. It never runs.
    Requires(Expr),
    Expr(Expr),
}

@derive(Debug)
pub type Expr {
    kind: ExprKind,
    span: Span,
}

@derive(Eq, Show)
pub enum UnaryOp { Neg, Not }

@derive(Eq, Show)
pub enum BinOp { Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor, Shl, Shr, Eq, Ne, Lt, Le, Gt, Ge, And, Or }

@derive(Eq, Show)
pub enum ArgMark { None, Inout, Move }

@derive(Debug)
pub type CallArg {
    name: Option[String],
    mark: ArgMark,
    expr: Expr,
    span: Span,
}

@derive(Eq, Show)
pub enum CaptureMode { Inout, Move }

@derive(Debug)
pub type ClosureCapture {
    mode: CaptureMode,
    name: String,
    span: Span,
}

@derive(Debug)
pub type ClosureParam {
    is_inout: bool,
    name: String,
    ty: Option[TypeExpr],
    span: Span,
}

@derive(Debug)
pub type FieldInit {
    name: String,
    value: Expr,
    span: Span,
}

@derive(Debug)
pub type MatchArm {
    pattern: Pattern,
    body: Expr,
    span: Span,
}

@derive(Debug)
pub type Pattern {
    kind: PatternKind,
    span: Span,
}

pub enum PatternKind {
    Wildcard,
    Ident(String),
    IntLit(i64),
    BoolLit(bool),
    CharLit(char),
    // `Shape.Circle(r)`, `Some(x)` or, on a struct, `Point(x: a, ..)`: the types tell them apart.
    // `rest` is where `..` leaves out the other fields of a struct.
    Variant(mod_name: Option[String], enum_name: Option[String], variant: String, fields: List[FieldPattern], rest: Option[Span]),
    Tuple(List[Pattern]),
}

// `pattern` or `field: pattern`.
@derive(Debug)
pub type FieldPattern {
    field: Option[String],
    pattern: Pattern,
}

@derive(Eq, Show)
pub enum FmtAlign { Default, Left, Right, Center }

pub type FmtSpec {
    debug: bool,
    lower_hex: bool,
    upper_hex: bool,
    binary: bool,
    align: FmtAlign,
    fill: char,
    width: Option[usize],
    precision: Option[usize],
}

impl FmtSpec {
    pub fn plain() -> FmtSpec {
        FmtSpec(
            debug: false,
            lower_hex: false,
            upper_hex: false,
            binary: false,
            align: FmtAlign.Default,
            fill: ' ',
            width: None,
            precision: None,
        )
    }
}

pub enum FStrPart {
    Literal(String),
    Placeholder(expr: Expr, spec: FmtSpec, span: Span),
}

pub enum ParReduceOp {
    Add,
    Mul,
    Min,
    Max,
    Custom(Box[Expr]),
}

pub type ParReduce {
    op: ParReduceOp,
    init: Box[Expr],
    span: Span,
}

pub enum ParIter {
    Range(start: Box[Expr], end: Box[Expr]),
    Slice(Box[Expr]),
}

pub enum ExprKind {
    IntLit(u128, Suffix),
    FloatLit(f64, Suffix),
    BoolLit(bool),
    StrLit(String),
    FStr(List[FStrPart]),
    CharLit(char),
    UnitLit,
    Ident(String),
    // `List[i64]` and `math.Vec2[i64]`, in front of a `.`.
    TypeApp(qualifier: Option[String], name: String, type_args: List[TypeArg]),
    Move(Box[Expr]),
    Try(Box[Expr]),
    ArrayLit(List[Expr]),
    TupleLit(List[Expr]),
    TupleIndex(base: Box[Expr], index: usize),
    StructLit(name: String, type_args: List[TypeArg], fields: List[FieldInit]),
    Field(base: Box[Expr], field: String),
    MethodCall(base: Box[Expr], method: String, type_args: List[TypeArg], args: List[CallArg]),
    Index(base: Box[Expr], index: Box[Expr]),
    // `checked` in front of an index or a range, only there: the check at run time is meant.
    Checked(Box[Expr]),
    Slice(base: Box[Expr], start: Option[Box[Expr]], end: Option[Box[Expr]]),
    Call(callee: String, type_args: List[TypeArg], args: List[CallArg]),
    // A call of a value that has no name of its own, as in `rows[0][i](x)`. `fs[i](x)` parses as
    // `Call` with a type argument.
    CallValue(callee: Box[Expr], args: List[CallArg]),
    Unary(op: UnaryOp, expr: Box[Expr]),
    Binary(op: BinOp, lhs: Box[Expr], rhs: Box[Expr]),
    If(cond: Box[Expr], then_block: Block, else_branch: Option[Box[Expr]]),
    Match(scrutinee: Box[Expr], arms: List[MatchArm]),
    Closure(captures: List[ClosureCapture], params: List[ClosureParam], ret_ty: Option[TypeExpr], body: Box[Expr]),
    Block(Block),
    Unsafe(Block),
    Relaxed(Block),
    Comptime(Block),
    ParFor(idx_var: Option[String], variable: String, iter: ParIter, grain: Option[Box[Expr]], reduce: Option[ParReduce], body: Block),
    VectorFor(variable: String, start: Box[Expr], end: Box[Expr], width: Option[usize], body: Block),
    TaskGroup(name: String, body: Block),
    Region(name: String, body: Block),
    Return(Option[Box[Expr]]),
    Break,
    Continue,
}
