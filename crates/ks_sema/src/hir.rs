use ks_syntax::{AssignOp, BinOp, ParamConv, Span, UnaryOp};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    Unit,
    Bool,
    U8,
    I64,
    Usize,
    F64,
    Str,
    Struct(usize),
    Enum(usize),
    Tuple(Vec<Ty>),
    Array { elem: Box<Ty>, len: usize },
}

impl Ty {
    pub fn is_aggregate(&self) -> bool {
        matches!(
            self,
            Ty::Struct(_) | Ty::Enum(_) | Ty::Tuple(_) | Ty::Array { .. }
        )
    }

    pub fn display(&self, structs: &[HirStruct], enums: &[HirEnum]) -> String {
        match self {
            Ty::Unit => "()".into(),
            Ty::Bool => "bool".into(),
            Ty::U8 => "u8".into(),
            Ty::I64 => "i64".into(),
            Ty::Usize => "usize".into(),
            Ty::F64 => "f64".into(),
            Ty::Str => "Str".into(),
            Ty::Struct(id) => structs[*id].name.clone(),
            Ty::Enum(id) => enums[*id].name.clone(),
            Ty::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|e| e.display(structs, enums)).collect();
                format!("({})", parts.join(", "))
            }
            Ty::Array { elem, len } => {
                format!("Array[{}, {}]", elem.display(structs, enums), len)
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct HirModule {
    pub structs: Vec<HirStruct>,
    pub enums: Vec<HirEnum>,
    pub functions: Vec<HirFn>,
}

#[derive(Debug, Clone)]
pub struct HirStruct {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
}

#[derive(Debug, Clone)]
pub struct HirVariant {
    pub name: String,
    pub fields: Vec<(String, Ty)>,
}

#[derive(Debug, Clone)]
pub struct HirEnum {
    pub name: String,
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
}

#[derive(Debug, Clone)]
pub struct HirFn {
    pub name: String,
    pub is_test: bool,
    pub params: Vec<HirParam>,
    pub ret_ty: Ty,
    pub locals: Vec<HirLocal>,
    pub body: HirBlock,
}

#[derive(Debug, Clone)]
pub struct HirBlock {
    pub stmts: Vec<HirStmt>,
    pub tail: Option<Box<HirExpr>>,
    pub ty: Ty,
}

#[derive(Debug, Clone)]
pub enum HirStmt {
    Let {
        local_id: usize,
        value: HirExpr,
    },
    Assign {
        target: HirPlace,
        op: AssignOp,
        value: HirExpr,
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
    },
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
}

#[derive(Debug, Clone)]
pub enum Builtin {
    Sqrt,
    ArgI64,
    PrintF64,
    PrintI64,
    PrintI64Inline,
    PrintStr,
    Assert,
}

#[derive(Debug, Clone)]
pub enum HirCallee {
    Fn(usize),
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
}

#[derive(Debug, Clone)]
pub enum HirPattern {
    Wildcard,
    Bind(usize),
    IntLit(i64),
    BoolLit(bool),
    Variant {
        enum_id: usize,
        variant_idx: usize,
        bindings: Vec<Option<usize>>,
    },
    Tuple(Vec<HirPattern>),
}

#[derive(Debug, Clone)]
pub struct HirExpr {
    pub kind: HirExprKind,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum HirExprKind {
    IntLit(i64),
    U8Lit(u8),
    UsizeLit(u64),
    FloatLit(f64),
    BoolLit(bool),
    StrLit(String),
    UnitLit,
    Place(HirPlace),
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
    },
    ArrayFilled {
        value: Box<HirExpr>,
        len: usize,
    },
    Cast {
        expr: Box<HirExpr>,
        to: Ty,
    },
    StructLit {
        struct_id: usize,
        fields: Vec<HirExpr>,
    },
    EnumLit {
        enum_id: usize,
        variant_idx: usize,
        fields: Vec<HirExpr>,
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
    Return(Option<Box<ExprOrNone>>),
    Break,
    Continue,
}

pub type ExprOrNone = HirExpr;
