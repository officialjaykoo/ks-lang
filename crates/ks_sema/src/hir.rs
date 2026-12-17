use ks_syntax::{AssignOp, BinOp, ParamConv, Span, UnaryOp};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Ty {
    Unit,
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
    Struct(usize),
    Enum(usize),
    Tuple(Vec<Ty>),
    Array { elem: Box<Ty>, len: usize },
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

    pub fn is_aggregate(&self) -> bool {
        matches!(
            self,
            Ty::Struct(_) | Ty::Enum(_) | Ty::Tuple(_) | Ty::Array { .. }
        )
    }

    pub fn display(&self, structs: &[HirStruct], enums: &[HirEnum]) -> String {
        if let Some(p) = self.primitive_name() {
            return p.into();
        }
        match self {
            Ty::Unit => "()".into(),
            Ty::Struct(id) => structs[*id].name.clone(),
            Ty::Enum(id) => enums[*id].name.clone(),
            Ty::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|e| e.display(structs, enums)).collect();
                format!("({})", parts.join(", "))
            }
            Ty::Array { elem, len } => {
                format!("Array[{}, {}]", elem.display(structs, enums), len)
            }
            _ => unreachable!(),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastKind {
    Normal,
    Wrapping,
    Truncated,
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
    IoPrintln,
    IoWriteFile,
    IoReadFile,
    IoReadLine,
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
    CharLit(u32),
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
    IntVal(u128),
    FloatLit(f64),
    BoolLit(bool),
    CharLit(u32),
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
