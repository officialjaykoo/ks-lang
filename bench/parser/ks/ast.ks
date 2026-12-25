// The syntax tree: `crates/ks_syntax/src/ast.rs`. Every node owns its children, as there.

use lexer.Span
use lexer.Suffix

@derive(Debug)
pub type Module {
    pub items: List[Item],
}

pub type Attr {
    pub name: String,
    pub args: List[String],
    // Expression arguments (used by `@reference_case(e1, e2, ...)`).
    pub expr_args: List[Expr],
    pub span: Span,
}

@derive(Debug)
pub type Item {
    pub attrs: List[Attr],
    pub is_pub: bool,
    pub kind: ItemKind,
    pub span: Span,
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
    pub abi: String,
    pub name: String,
    pub params: List[Param],
    pub ret_ty: Option[TypeExpr],
    pub span: Span,
}

@derive(Debug)
pub type TraitMethod {
    pub name: String,
    pub generics: List[GenericParam],
    pub params: List[Param],
    pub ret_ty: Option[TypeExpr],
    pub default_body: Option[Block],
    pub span: Span,
}

@derive(Debug)
pub type TraitDef {
    pub name: String,
    pub generics: List[GenericParam],
    pub assoc_types: List[String],
    pub methods: List[TraitMethod],
    pub span: Span,
}

@derive(Debug)
pub type VariantDef {
    pub name: String,
    pub fields: List[FieldDef],
    pub span: Span,
}

@derive(Debug)
pub type EnumDef {
    pub name: String,
    pub generics: List[GenericParam],
    pub variants: List[VariantDef],
    pub span: Span,
}

@derive(Debug)
pub type ImplMethod {
    pub is_pub: bool,
    pub def: FnDef,
}

@derive(Debug)
pub type ImplDef {
    pub is_unsafe: bool,
    pub generics: List[GenericParam],
    pub trait_mod: Option[String],
    pub trait_name: Option[String],
    pub target_mod: Option[String],
    pub target: String,
    pub target_args: List[TypeArg],
    pub assoc_types: List[(String, TypeExpr, Span)],
    pub methods: List[ImplMethod],
    pub span: Span,
}

@derive(Debug)
pub type GenericParam {
    pub is_comptime: bool,
    pub name: String,
    pub const_ty: Option[TypeExpr],
    pub bounds: List[String],
    // What the rest of the list says about associated types: `I.Item: Show` or `I.Item = i64`.
    pub assoc: List[AssocBound],
    pub span: Span,
}

// What a generic parameter list asks of an associated type of one of its parameters.
@derive(Debug)
pub type AssocBound {
    pub name: String,
    pub bounds: List[String],
    pub equals: Option[TypeExpr],
    pub span: Span,
}

@derive(Eq, Show)
pub enum ParamConv { Let, Inout, Sink, Comptime }

@derive(Debug)
pub type Param {
    pub conv: ParamConv,
    pub name: String,
    pub is_self: bool,
    pub ty: TypeExpr,
    pub span: Span,
}

@derive(Debug)
pub type FnDef {
    pub is_unsafe: bool,
    pub is_relaxed: bool,
    pub is_cold: bool,
    pub name: String,
    pub generics: List[GenericParam],
    pub params: List[Param],
    pub ret_ty: Option[TypeExpr],
    // Set for `-> let T` and `-> inout T`: the function returns a place, not a value.
    pub ret_place: Option[RetPlace],
    pub body: Block,
    pub span: Span,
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
    // Never set for the payload of a variant: that is as public as its enum.
    pub is_pub: bool,
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

@derive(Debug)
pub type TypeDef {
    pub name: String,
    pub generics: List[GenericParam],
    pub fields: List[FieldDef],
    pub span: Span,
}

@derive(Debug)
pub type TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

// The marker traits that a `Box[fn() + Sendable + Sync]` promises for the closure in it.
@derive(Debug)
pub type FnMarks {
    pub sendable: bool,
    pub sync: bool,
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
    pub stmts: List[Stmt],
    pub tail: Option[Box[Expr]],
    pub span: Span,
}

@derive(Debug)
pub type Stmt {
    pub kind: StmtKind,
    pub span: Span,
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
    pub kind: ExprKind,
    pub span: Span,
}

@derive(Eq, Show)
pub enum UnaryOp { Neg, Not }

@derive(Eq, Show)
pub enum BinOp { Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor, Shl, Shr, Eq, Ne, Lt, Le, Gt, Ge, And, Or }

@derive(Eq, Show)
pub enum ArgMark { None, Inout, Move }

@derive(Debug)
pub type CallArg {
    pub name: Option[String],
    // Where the source goes on after the name and its `:`.
    pub value_at: usize,
    pub mark: ArgMark,
    pub expr: Expr,
    pub span: Span,
}

@derive(Eq, Show)
pub enum CaptureMode { Inout, Move }

@derive(Debug)
pub type ClosureCapture {
    pub mode: CaptureMode,
    pub name: String,
    pub span: Span,
}

@derive(Debug)
pub type ClosureParam {
    pub is_inout: bool,
    pub name: String,
    pub ty: Option[TypeExpr],
    pub span: Span,
}

@derive(Debug)
pub type FieldInit {
    pub name: String,
    // Where the source goes on after the name and its `:`.
    pub value_at: usize,
    pub value: Expr,
    pub span: Span,
}

@derive(Debug)
pub type MatchArm {
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

@derive(Debug)
pub type Pattern {
    pub kind: PatternKind,
    pub span: Span,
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
    pub field: Option[String],
    pub pattern: Pattern,
}

@derive(Eq, Show)
pub enum FmtAlign { Default, Left, Right, Center }

pub type FmtSpec {
    pub debug: bool,
    pub lower_hex: bool,
    pub upper_hex: bool,
    pub binary: bool,
    pub align: FmtAlign,
    pub fill: char,
    pub width: Option[usize],
    pub precision: Option[usize],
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
    pub op: ParReduceOp,
    pub init: Box[Expr],
    pub span: Span,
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
    CancelShield(Block),
    Return(Option[Box[Expr]]),
    Break,
    Continue,
}
