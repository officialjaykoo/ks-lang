use crate::lexer::Span;

#[derive(Debug, Clone)]
pub struct Module {
    pub items: Vec<Item>,
}

#[derive(Debug, Clone)]
pub struct Attr {
    pub name: String,
    pub args: Vec<String>,
    /// Expression arguments (used by `@reference_case(e1, e2, ...)`).
    pub expr_args: Vec<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Item {
    pub attrs: Vec<Attr>,
    pub is_pub: bool,
    pub kind: ItemKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum ItemKind {
    Fn(FnDef),
    ExternFn(ExternFnDef),
    Type(TypeDef),
    Enum(EnumDef),
    Trait(TraitDef),
    Impl(ImplDef),
    Use(Vec<String>),
    ComptimeConst {
        name: String,
        ty: Option<TypeExpr>,
        value: Expr,
    },
    ComptimeBlock(Block),
}

#[derive(Debug, Clone)]
pub struct ExternFnDef {
    pub abi: String,
    pub name: String,
    pub params: Vec<Param>,
    pub ret_ty: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TraitMethod {
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub params: Vec<Param>,
    pub ret_ty: Option<TypeExpr>,
    pub default_body: Option<Block>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TraitDef {
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub assoc_types: Vec<String>,
    pub methods: Vec<TraitMethod>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct VariantDef {
    pub name: String,
    pub fields: Vec<FieldDef>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct EnumDef {
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub variants: Vec<VariantDef>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ImplMethod {
    pub is_pub: bool,
    pub def: FnDef,
}

#[derive(Debug, Clone)]
pub struct ImplDef {
    pub is_unsafe: bool,
    pub generics: Vec<GenericParam>,
    pub trait_mod: Option<String>,
    pub trait_name: Option<String>,
    pub target_mod: Option<String>,
    pub target: String,
    pub target_args: Vec<TypeArg>,
    pub assoc_types: Vec<(String, TypeExpr, Span)>,
    pub methods: Vec<ImplMethod>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct GenericParam {
    pub is_comptime: bool,
    pub name: String,
    pub const_ty: Option<TypeExpr>,
    pub bounds: Vec<String>,
    /// What the rest of the list says about associated types: `I.Item: Show` or `I.Item = i64`.
    pub assoc: Vec<AssocBound>,
    pub span: Span,
}

/// What a generic parameter list asks of an associated type of one of its parameters.
#[derive(Debug, Clone)]
pub struct AssocBound {
    pub name: String,
    pub bounds: Vec<String>,
    pub equals: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParamConv {
    Let,
    Inout,
    Sink,
    Comptime,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub conv: ParamConv,
    pub name: String,
    pub is_self: bool,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FnDef {
    pub is_unsafe: bool,
    pub is_relaxed: bool,
    pub is_cold: bool,
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub params: Vec<Param>,
    pub ret_ty: Option<TypeExpr>,
    /// Set for `-> let T` and `-> inout T`: the function returns a place, not a value.
    pub ret_place: Option<RetPlace>,
    pub body: Block,
    pub span: Span,
}

impl FnDef {
    /// The condition after `requires`.
    pub fn requires(&self) -> Option<&Expr> {
        self.body.requires()
    }
}

/// The access a function that returns a place gives to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RetPlace {
    /// `-> let T`: read-only.
    Let,
    /// `-> inout T`: the caller may change it.
    Inout,
}

#[derive(Debug, Clone)]
pub struct FieldDef {
    /// Never set for the payload of a variant: that is as public as its enum.
    pub is_pub: bool,
    pub name: String,
    pub ty: TypeExpr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TypeDef {
    pub name: String,
    pub generics: Vec<GenericParam>,
    pub fields: Vec<FieldDef>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    pub span: Span,
}

/// The marker traits that a `Box[fn() + Sendable + Sync]` promises for the closure in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct FnMarks {
    pub sendable: bool,
    pub sync: bool,
}

impl FnMarks {
    /// As written in the type: ` + Sendable + Sync`.
    pub fn text(self) -> String {
        let marks = [(self.sendable, " + Sendable"), (self.sync, " + Sync")];
        marks.iter().filter(|(on, _)| *on).map(|(_, s)| *s).collect()
    }
}

#[derive(Debug, Clone)]
pub enum TypeExprKind {
    Unit,
    Named {
        qualifier: Option<String>,
        name: String,
        args: Vec<TypeArg>,
    },
    Tuple(Vec<TypeExpr>),
    Ptr(Box<TypeExpr>),
    Fn {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
        marks: FnMarks,
    },
    CFn {
        params: Vec<TypeExpr>,
        ret: Box<TypeExpr>,
    },
}

#[derive(Debug, Clone)]
pub enum TypeArg {
    Type(TypeExpr),
    ConstInt(u64, Span),
    ConstExpr(Expr),
}

impl TypeArg {
    pub fn span(&self) -> Span {
        match self {
            TypeArg::Type(t) => t.span,
            TypeArg::ConstInt(_, span) => *span,
            TypeArg::ConstExpr(e) => e.span,
        }
    }

    /// The same source text read as an index: `fs[i](x)` calls an element if `fs` is a variable.
    pub fn as_index(&self) -> Option<Expr> {
        match self {
            TypeArg::ConstInt(v, span) => Some(Expr { kind: ExprKind::IntLit((*v).into(), None), span: *span }),
            TypeArg::ConstExpr(e) => Some(e.clone()),
            TypeArg::Type(TypeExpr { kind: TypeExprKind::Named { qualifier, name, args }, span }) => {
                let span = *span;
                let kind = match qualifier {
                    Some(q) => {
                        let base = Expr { kind: ExprKind::Ident(q.clone()), span };
                        ExprKind::Field { base: Box::new(base), field: name.clone() }
                    }
                    None => ExprKind::Ident(name.clone()),
                };
                let base = Expr { kind, span };
                match args.as_slice() {
                    [] => Some(base),
                    [i] => Some(Expr { kind: ExprKind::Index { base: Box::new(base), index: Box::new(i.as_index()?) }, span }),
                    _ => None,
                }
            }
            TypeArg::Type(_) => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub tail: Option<Box<Expr>>,
    pub span: Span,
}

impl Block {
    /// The condition after `requires`, if this is the body of a function that has one.
    pub fn requires(&self) -> Option<&Expr> {
        match self.stmts.first()?.kind {
            StmtKind::Requires(ref cond) => Some(cond),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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

#[derive(Debug, Clone)]
pub enum StmtKind {
    Binding {
        mutable: bool,
        name: String,
        ty: Option<TypeExpr>,
        value: Expr,
    },
    TupleBinding {
        mutable: bool,
        names: Vec<String>,
        ty: Option<TypeExpr>,
        value: Expr,
    },
    Assign {
        target: Expr,
        op: AssignOp,
        value: Expr,
    },
    For {
        var: String,
        start: Expr,
        end: Expr,
        body: Block,
    },
    ForIter {
        bindings: Vec<String>,
        is_tuple: bool,
        iter: Expr,
        body: Block,
    },
    While {
        cond: Expr,
        body: Block,
    },
    Loop {
        body: Block,
    },
    Defer(Block),
    ErrDefer(Block),
    /// What the function asks of its callers. Only the first statement of a function body, where
    /// the parser puts the `requires` of its head. It never runs.
    Requires(Expr),
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgMark {
    None,
    Inout,
    Move,
}

#[derive(Debug, Clone)]
pub struct CallArg {
    pub name: Option<String>,
    /// Where the source goes on after the name and its `:`.
    pub value_at: usize,
    pub mark: ArgMark,
    pub expr: Expr,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Inout,
    Move,
}

#[derive(Debug, Clone)]
pub struct ClosureCapture {
    pub mode: CaptureMode,
    pub name: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ClosureParam {
    pub is_inout: bool,
    pub name: String,
    pub ty: Option<TypeExpr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct FieldInit {
    pub name: String,
    /// Where the source goes on after the name and its `:`.
    pub value_at: usize,
    pub value: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub body: Expr,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct Pattern {
    pub kind: PatternKind,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum PatternKind {
    Wildcard,
    Ident(String),
    /// With its suffix, as in `1u8`.
    IntLit(i64, Option<String>),
    BoolLit(bool),
    CharLit(char),
    /// `Shape.Circle(r)`, `Some(x)` or, on a struct, `Point(x: a, ..)`: the types tell them apart.
    Variant {
        mod_name: Option<String>,
        enum_name: Option<String>,
        variant: String,
        fields: Vec<FieldPattern>,
        /// Where `..` leaves out the other fields of a struct.
        rest: Option<Span>,
    },
    Tuple(Vec<Pattern>),
}

/// `pattern` or `field: pattern`.
#[derive(Debug, Clone)]
pub struct FieldPattern {
    pub field: Option<String>,
    pub pattern: Pattern,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FmtAlign {
    Default,
    Left,
    Right,
    Center,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FmtSpec {
    pub debug: bool,
    pub lower_hex: bool,
    pub upper_hex: bool,
    pub binary: bool,
    pub align: FmtAlign,
    pub fill: char,
    pub width: Option<usize>,
    pub precision: Option<usize>,
}

impl Default for FmtSpec {
    fn default() -> Self {
        Self {
            debug: false,
            lower_hex: false,
            upper_hex: false,
            binary: false,
            align: FmtAlign::Default,
            fill: ' ',
            width: None,
            precision: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum FStrPart {
    Literal(String),
    Placeholder {
        expr: Expr,
        spec: FmtSpec,
        span: Span,
    },
}

#[derive(Debug, Clone)]
pub enum ParReduceOp {
    Add,
    Mul,
    Min,
    Max,
    Custom(Box<Expr>),
}

#[derive(Debug, Clone)]
pub struct ParReduce {
    pub op: ParReduceOp,
    pub init: Box<Expr>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum ParIter {
    Range {
        start: Box<Expr>,
        end: Box<Expr>,
    },
    Slice(Box<Expr>),
}

#[derive(Debug, Clone)]
pub enum ExprKind {
    IntLit(u128, Option<String>),
    FloatLit(f64, Option<String>),
    BoolLit(bool),
    StrLit(String),
    FStr(Vec<FStrPart>),
    CharLit(char),
    UnitLit,
    Ident(String),
    /// `List[i64]` and `math.Vec2[i64]`, in front of a `.`.
    TypeApp {
        qualifier: Option<String>,
        name: String,
        type_args: Vec<TypeArg>,
    },
    Move(Box<Expr>),
    Try(Box<Expr>),
    ArrayLit(Vec<Expr>),
    TupleLit(Vec<Expr>),
    TupleIndex {
        base: Box<Expr>,
        index: usize,
    },
    StructLit {
        name: String,
        type_args: Vec<TypeArg>,
        fields: Vec<FieldInit>,
    },
    Field {
        base: Box<Expr>,
        field: String,
    },
    MethodCall {
        base: Box<Expr>,
        method: String,
        type_args: Vec<TypeArg>,
        args: Vec<CallArg>,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
    /// `checked` in front of an index or a range, only there: the check at run time is meant.
    Checked(Box<Expr>),
    Slice {
        base: Box<Expr>,
        start: Option<Box<Expr>>,
        end: Option<Box<Expr>>,
    },
    Call {
        callee: String,
        type_args: Vec<TypeArg>,
        args: Vec<CallArg>,
    },
    /// A call of a value that has no name of its own, as in `rows[0][i](x)`. `fs[i](x)` parses as
    /// `Call` with a type argument.
    CallValue {
        callee: Box<Expr>,
        args: Vec<CallArg>,
    },
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_branch: Option<Box<Expr>>,
    },
    Match {
        scrutinee: Box<Expr>,
        arms: Vec<MatchArm>,
    },
    Closure {
        captures: Vec<ClosureCapture>,
        params: Vec<ClosureParam>,
        ret_ty: Option<TypeExpr>,
        body: Box<Expr>,
    },
    Block(Block),
    Unsafe(Block),
    Relaxed(Block),
    Comptime(Block),
    ParFor {
        idx_var: Option<String>,
        var: String,
        iter: ParIter,
        grain: Option<Box<Expr>>,
        reduce: Option<ParReduce>,
        body: Block,
    },
    VectorFor {
        var: String,
        start: Box<Expr>,
        end: Box<Expr>,
        width: Option<usize>,
        body: Block,
    },
    TaskGroup {
        name: String,
        body: Block,
    },
    Region {
        name: String,
        body: Block,
    },
    /// `cancel_shield { ... }`: a wait in it goes on although the task is canceled.
    CancelShield(Block),
    Return(Option<Box<Expr>>),
    Break,
    Continue,
}
