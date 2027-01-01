// The syntax tree: flat lists of nodes and numbers, without boxes and text.
//
// A file is a list of parts: each function, type, enum, `use` and constant, the head of each impl and trait, and
// each of their members. All numbers in the nodes of a part count from its start: node ids, places in `extra`, tokens.
// So the nodes of a part that did not change are the same bytes wherever it is, and a part that is parsed again
// goes to the end of the lists, with a new `Part`. A pass that has a value for each node keeps it at
// `part.nodes + id`.
//
// The tokens of the expressions in f-strings are not among those of the file but in a list of their own, `File.inner`.
// A node there has token numbers with the bit `INNER`, and the rest counts from `part.inner`. `File.span` knows both.
// After an error, a part can have nodes that no other one has.
//
// Children come before their parent, and the last node of a part is its root. A name is an id of `Names`. The value
// of a literal is found through its token.

// No node, name of a field, token or type, where one can be left out. (No name is `names.NO_NAME`.)
pub comptime let NONE: u32 = 0xFFFF_FFFF

// Behind each kind is what `a` and `b` are. `[x, y, n, zs]` is the place in `extra` of `x`, `y`, the number of `zs`,
// and the `zs`. `list` is two fields: `a` the place in `extra` and `b` the number of nodes there.
@derive(Copy, Eq, Show)
pub enum NodeKind {
    // Types. An argument of a type is a type, a `ConstInt` or an expression.
    UnitType, // also of a function type without `->`, at its `)`
    NameType, // name, qualifier or NO_NAME
    AppType, // name, [qualifier, n, arguments]
    TupleType, // list
    PtrType, // type
    FnType, // [marks, result, parameters], number of parameters
    CFnType, // the same, without marks
    ConstInt, // low and high half of the value

    // Patterns.
    AnyPattern,
    NamePattern, // name
    IntPattern, // low and high half of an `i64`
    BoolPattern, // 0 or 1
    CharPattern, // the character
    TuplePattern, // list
    VariantPattern, // name, [module, enum, token of `..` or NONE, n, (name of the field or NO_NAME, pattern)]

    // Expressions. Those of one token have their value there. Parentheses around one are no node and not in its place.
    Int, Float, Str, Char,
    Bool, // 0 or 1
    Unit,
    Name, // name
    // The place of these is that of the whole f-string. What `from` and `to` count from is different for each.
    FStr, // list of `FStrText`, `FStrValue` and `FStrFormat`
    FStrText, // from, to in the text of the token. `fstr.unescaped` gives what it stands for
    FStrValue, // expression, [from, to], with the `{` and `}`: places in the source, counted from the start of the token
    FStrFormat, // the same, and [flags, fill, low and high half of width, of precision]
    TypeName, // name, [qualifier, n, arguments]: `List[i64]` in front of a `.`
    Array, Tuple, // list
    StructLit, // name, [n, m, type arguments, `FieldInit`s]
    FieldInit, // name, value
    Field, // base, name
    TupleField, // base. The number is its last token
    Index, // base, index
    Slice, // base, [start or NONE, end or NONE]
    Call, // name, [n, m, type arguments, arguments]
    CallValue, // called value, [n, arguments]
    MethodCall, // base, [name, n, m, type arguments, arguments]
    // Value, name or NO_NAME. An argument without a name, `&` and `move` is the expression alone, or a `NamedArg` without
    // name if it is in parentheses, because its place starts at the `(`.
    NamedArg, InoutArg, MoveArg,
    Move, Try, Checked, Neg, Not, // operand
    Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor, Shl, Shr, EqualTo, NotEqual, Less, LessEq, Greater, GreaterEq, And, Or, // left, right
    If, // condition, [block, `else` or NONE]
    Match, // value, [n, `Arm`s]
    Arm, // pattern, expression
    Closure, // body, [result or NONE, n, m, captures, `ClosureParam`s]
    InoutCapture, MoveCapture, // name
    ClosureParam, InoutClosureParam, // name, type or NONE
    Block, // list of statements
    ValueBlock, // the same, and the last one is an expression that is its value
    Unsafe, Relaxed, Comptime, CancelShield, // block
    ParFor, // body, [index name or NO_NAME, name, start or slice, end or NONE, grain or NONE, `Reduce` or NONE]
    Reduce, // start value, operator: 0 `+`, 1 `*`, 2 `min`, 3 `max`, or 4 + an expression
    VectorFor, // body, [name, start, end, token of the width or NONE]
    TaskGroup, Region, // name, block
    Return, // value or NONE
    Break, Continue,

    // Statements. An expression is one too.
    Let, Var, // name, value
    TypedLet, TypedVar, // name, [type, value]
    TupleLet, TupleVar, // value, [type or NONE, n, names]
    Assign, AddAssign, SubAssign, MulAssign, DivAssign, RemAssign, // place, value
    BitAndAssign, BitOrAssign, BitXorAssign, ShlAssign, ShrAssign,
    ForRange, // body, [name, start, end]
    ForEach, // body, [value, 1 for a tuple, n, names]
    While, // condition, block
    Loop, Defer, ErrDefer, // block. Of `defer f()`, a `Block` with the place of `f()`

    // Roots of parts, and what is in them.
    Item, // declaration, [1 for `pub`, n, `Attr`s]
    Attr, // name, [n, m, first token of each argument, expressions]. Only `@reference_case` has expressions
    Fn, // name, [flags, result or NONE, condition of `requires` or NONE, body or NONE, n, m, generics, parameters]
    ExternFn, // name, [token of the ABI | VARIADIC, result or NONE, n, parameters]
    ExternLet, // name, [token of the ABI, type]
    Param, InoutParam, MoveParam, ComptimeParam, // name, type
    SelfParam, InoutSelfParam, MoveSelfParam, ComptimeSelfParam,
    // The generics of a declaration are these three, as they are written: an `AssocBound` can be anywhere behind its owner.
    Generic, // name, [n, names of traits]
    ComptimeGeneric, // name, type or NONE
    AssocBound, // name, [owner, type or NONE, n, names of traits]
    Type, // name, [n, m, generics, fields]
    FieldDef, PubFieldDef, // name, or NO_NAME in a variant without names, type
    Enum, // name, [n, m, generics, variants]
    Variant, // name, [n, fields]
    // These two end in front of their `{`: the members are the next parts, each a `Fn` or an `AssocType`.
    Trait, // name, [n, generics]
    Impl, // name, [module of the trait, trait, module, 1 for `unsafe`, n, m, generics, type arguments]
    AssocType, // name, type or NONE
    Use, // place in `extra` of the names, their number
    ComptimeLet, // name, [type or NONE, value]
    ComptimeBlock, // block
}

pub comptime let VARIADIC: u32 = 0x4000_0000

// Whether it is a statement that is no expression, so that no block has it as its value.
pub fn is_statement(kind: NodeKind) -> bool {
    match kind {
        NodeKind.Let => true,
        NodeKind.Var => true,
        NodeKind.TypedLet => true,
        NodeKind.TypedVar => true,
        NodeKind.TupleLet => true,
        NodeKind.TupleVar => true,
        NodeKind.Assign => true,
        NodeKind.AddAssign => true,
        NodeKind.SubAssign => true,
        NodeKind.MulAssign => true,
        NodeKind.DivAssign => true,
        NodeKind.RemAssign => true,
        NodeKind.BitAndAssign => true,
        NodeKind.BitOrAssign => true,
        NodeKind.BitXorAssign => true,
        NodeKind.ShlAssign => true,
        NodeKind.ShrAssign => true,
        NodeKind.ForRange => true,
        NodeKind.ForEach => true,
        NodeKind.While => true,
        NodeKind.Loop => true,
        NodeKind.Defer => true,
        NodeKind.ErrDefer => true,
        _ => false,
    }
}

// Its first and last token are the place for errors. Each field is a list of its own, so a pass that does not
// need the places never loads them.
@soa
@derive(Copy)
pub type Node {
    pub kind: NodeKind,
    pub first: u32,
    pub last: u32,
    pub a: u32,
    pub b: u32,
}

// Where the lists of a part start and how long they are.
@derive(Copy)
pub type Part {
    pub token: u32,
    pub nodes: u32,
    pub node_count: u32,
    pub extra: u32,
    pub extra_count: u32,
    // In the tokens of f-strings.
    pub inner: u32,
    // Of an impl or trait: its members are this many parts behind it, and its `}` is this many tokens behind
    // `token`. Both are here because they change with the members and not with the head.
    pub members: u32,
    pub close: u32,
}

pub type Tree {
    pub nodes: List[Node],
    pub extra: List[u32],
    pub parts: List[Part],
}

impl Tree {
    // With room for what `tokens` usually give.
    pub fn new(tokens: usize) -> Tree {
        Tree(
            nodes: List[Node].with_capacity(tokens / 2 + 16),
            extra: List[u32].with_capacity(tokens / 2 + 16),
            parts: List.new(),
        )
    }

    pub fn empty() -> Tree {
        Tree(nodes: List.new(), extra: List.new(), parts: List.new())
    }

    // What a part is: a `Fn` or `AssocType`, or of an item the kind of its declaration.
    pub fn root_kind(self, part: Part) -> NodeKind {
        let root = self.node(part, part.node_count - 1)
        if root.kind == NodeKind.Item { self.node(part, root.a).kind } else { root.kind }
    }

    pub fn node(self, part: Part, id: u32) -> Node {
        self.nodes[checked (part.nodes + id).to_usize()]
    }

    pub fn number(self, part: Part, at: u32) -> u32 {
        self.extra[checked (part.extra + at).to_usize()]
    }

    // What a part declares, without `pub` and attributes.
    pub fn declaration(self, part: Part) -> Node {
        let root = self.node(part, part.node_count - 1)
        if root.kind == NodeKind.Item { self.node(part, root.a) } else { root }
    }

    // The generics of a declaration: where the list starts, for `number`, and how many there are.
    pub fn generics(self, part: Part, decl: Node) -> (u32, u32) {
        match decl.kind {
            NodeKind.Fn => (decl.b + 6, self.number(part, decl.b + 4)),
            NodeKind.Impl => (decl.b + 6, self.number(part, decl.b + 4)),
            NodeKind.Type => (decl.b + 2, self.number(part, decl.b)),
            NodeKind.Enum => (decl.b + 2, self.number(part, decl.b)),
            NodeKind.Trait => (decl.b + 1, self.number(part, decl.b)),
            _ => (0, 0),
        }
    }

    // The same for its parameters, fields or variants, or the type arguments of an impl.
    pub fn inside(self, part: Part, decl: Node) -> (u32, u32) {
        let (at, count) = self.generics(part, decl)
        match decl.kind {
            NodeKind.Fn => (at + count, self.number(part, decl.b + 5)),
            NodeKind.Impl => (at + count, self.number(part, decl.b + 5)),
            NodeKind.Type => (at + count, self.number(part, decl.b + 1)),
            NodeKind.Enum => (at + count, self.number(part, decl.b + 1)),
            NodeKind.ExternFn => (decl.b + 3, self.number(part, decl.b + 2)),
            NodeKind.Variant => (decl.b + 1, self.number(part, decl.b)),
            _ => (0, 0),
        }
    }
}

// The marks of a `FnType`: what a `Box[fn() + Sendable + Sync]` promises for the closure in it.
pub comptime let SENDABLE_MARK: u32 = 1
pub comptime let SYNC_MARK: u32 = 2

// The bit of token numbers in f-strings.
pub comptime let INNER: u32 = 0x8000_0000
// A number with this bit is no token but the id of a `FStrValue` or `FStrFormat`, for the place of its braces.
pub comptime let PIECE: u32 = 0x4000_0000

// The flags of a `Fn`. That of `pub` is only for members: another function has it in its `Item`.
pub comptime let PUB: u32 = 1
pub comptime let UNSAFE: u32 = 2
pub comptime let FAST_MATH: u32 = 4
pub comptime let COLD: u32 = 8
// `-> let T` and `-> inout T`.
pub comptime let LET_PLACE: u32 = 16
pub comptime let INOUT_PLACE: u32 = 32

// The flags of a `FStrFormat`; the lowest two bits are 0, or 1 for `<`, 2 for `>` and 3 for `^`.
pub comptime let ALIGN: u32 = 3
pub comptime let DEBUG: u32 = 4
pub comptime let LOWER_HEX: u32 = 8
pub comptime let UPPER_HEX: u32 = 16
pub comptime let BINARY: u32 = 32
pub comptime let HAS_WIDTH: u32 = 64
pub comptime let HAS_PRECISION: u32 = 128

pub fn join_u64(low: u32, high: u32) -> u64 {
    low.to_u64() | high.to_u64() << 32u64
}
