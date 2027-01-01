// What the check of a body makes: the typed code of a function, for the checks of moves and loans and for MIR.
//
// Flat lists: children come before their parent, the last node is the body, and each node has its type and its place, the
// first and last token, counted from the part as in the tree. The fields of a literal stand in the order of the declaration, and
// their numbers say in which order they run. Elsewhere the order of the lists counts: what a loop or a `defer` adds in front of
// its block is made after it. A place can have several parents: the list of a loop is also that of its `len` and of each element.
//
// A place (`Local`, `Field`, `Index`, `Deref`, `CallPlace`) and a value are the same nodes. A place where a value is needed is read:
// copied, or only looked at. `Move` takes the value out of it.

use base.ids.RowId
use check.body.check_calls.MarkedArg
use parse.tree.NONE

// Behind each kind is what `a` and `b` are. `[x, n, ys]` is the place in `extra` of `x`, the number of `ys`, and the `ys`.
@derive(Copy, Eq, Show)
pub enum Op {
    // Places. `Field` is of any base, also of a value that is in no place, and for tuples too.
    Local, // number
    Field, // base, number
    Index, // base, index
    Deref, // place or call with the type `let T` or `inout T`
    CallPlace, // `Call`, and `IS_RECEIVER` if a method changes the value, which dies when the statement ends

    Move, // place
    Address, // place. Only as the result of a function that returns one
    // The value of a literal is that of its token, which is the last one of the node.
    Int, Float, Str,
    Bool, // 0 or 1
    Char, // the character
    Value, // id of a value in the pool
    ExternGlobal, // row id of an `extern "C" let` global
    Unit,
    Function, // id of its `FnItem`
    Make, // [n, fields]: a value of a `type`
    Variant, // [n, fields], number of the variant
    Array, Tuple, // [n, parts]
    Filled, // value
    Try, // value
    Slice, // base, [start or NONE, end or NONE]
    Cast, WrappingCast, TruncatedCast, TryCast, // value
    // Id of the `FnItem`, whose `a` is the row and whose list has the type arguments, [n, arguments].
    Call,
    // Name of a function that only the compiler knows, [`Tuple` of its types, n, arguments].
    CallBuiltin,
    // A closure: the value of its body, [first local, one behind its last, n, captures, number of parameters, first node of its body, which
    // go up to this one]. Its locals are first the captures, in this order, then the parameters, then the rest. A capture is a place, or a
    // `Move` of one.
    Closure,
    BoxClosure, // `Closure`, on the heap
    // The type of the place says what it calls: a closure, a function, a parameter that takes one, or a box.
    CallValue, // place, [n, arguments]
    // A closure that runs on what is in a place or value: a view, an `Rc`, or the address that a `Pool` gives for a handle.
    Inside, // value, [`Closure`, name of the method, `FnItem` that it calls first or NONE]
    // Starts a closure on another thread.
    Spawn, // the scope or NONE, `Closure`
    // A function, method or operator of `Simd` or `Mask`: its name, [n, arguments, m, numbers of lanes]. The place of a `store` is an `Inout`,
    // behind the value.
    Lanes,
    // Around an argument that the call may change, and around an index, bound or argument that is checked when it runs.
    Inout, Checked, // place, value
    Neg, Not, // value
    Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor, Shl, Shr, EqualTo, NotEqual, Less, LessEq, Greater, GreaterEq, And, Or, // left, right
    If, // condition, [`Block`, expression or NONE]
    Match, // value, [n, (pattern, expression)]
    Block, // [tail or NONE, n, statements]
    Relaxed, // `Block`
    // `par for`: number in `kernels`, [kind, start, end, grain, init, operator, function, number of the list in the captures, n, captures,
    // m, strides]. The first and last are for a `RANGE`, the list for the others, and what is not there is `NONE`. The captures are places
    // of locals, the operator is 0 for `+` and then `*`, `min`, `max` and that of the function. The strides are nodes of the kernel: for
    // each one the program has to make sure, before the loop, that `i * stride` does not wrap.
    ParFor,
    // `sort_by_key` of a list with columns: its place, [index local, `Block` that gives the key of the element at that index, `FnItem` that
    // makes the order out of the keys, n, two for each column: the one that turns it around, and the one that puts it in that order].
    SortColumns,
    VectorFor, // `Block`, [local, start, end, how many lanes]
    Return, // value or NONE
    Break, Continue,

    // Statements. An expression is one too.
    Let, // local, value
    Lend, // local, place: the local is another name for it
    // Until the block ends, nothing may change this of the list or slice in a place: its length, its elements, or all of these but
    // the one at the index in a local.
    HoldLen, // place
    // In a loop over a list with columns, the local behind that one is the variable for the element. A `HoldElements` elsewhere has 0 there.
    HoldElements, HoldOthers, // place, local
    Assign, AddAssign, SubAssign, MulAssign, DivAssign, RemAssign, // place, value
    BitAndAssign, BitOrAssign, BitXorAssign, ShlAssign, ShrAssign,
    For, // `Block`, [local, start, end]
    While, // condition, `Block`
    Loop, // `Block`, 1 if a `break` leaves it
    Defer, ErrDefer, // `Block`

    // Patterns.
    AnyPattern,
    Bind, // local
    IntPattern, // low and high half of an `i64`
    BoolPattern, // 0 or 1
    CharPattern, // the character
    VariantPattern, // [n, one pattern for each field], number of the variant
    PartsPattern, // the same for a tuple or a `type`
}

@soa
@derive(Copy)
pub type Node {
    pub op: Op,
    pub a: u32,
    pub b: u32,
    pub ty: u32,
    pub first: u32,
    pub last: u32,
}

// What a `par for` goes over: numbers, the elements of a list, or parts of one, which have one length or stand between the numbers of a
// slice. That length or slice is the capture behind the list.
pub comptime let RANGE: u32 = 0
pub comptime let ELEMENTS: u32 = 1
pub comptime let CHUNKS: u32 = 2
pub comptime let OFFSETS: u32 = 3

// The flags of a local. A parameter without `IS_INOUT` or `IS_MOVE` is lent.
pub comptime let IS_VAR: u32 = 1
// It is a name for a place somewhere else.
pub comptime let IS_LENT: u32 = 2
pub comptime let IS_INOUT: u32 = 4
pub comptime let IS_MOVE: u32 = 8
// A closure has it from outside: a value of its own if it is `IS_MOVE` or `IS_COPIED`, or else a pointer. Without `IS_VAR` the
// closure cannot change it.
pub comptime let IS_CAPTURED: u32 = 16
// It is not written that the closure takes it, but such a small value is copied.
pub comptime let IS_COPIED: u32 = 32
// A closure that runs once, as a thread, took it. It is not `IS_CAPTURED` but like a variable of the closure, which it may give away, or else drops.
pub comptime let IS_GIVEN: u32 = 64
// In a `vector for`: a number that is the same in all lanes, or one more in each lane than in the one before it. An index can be made of it.
pub comptime let IS_SAME: u32 = 128
pub comptime let IS_STRIDE: u32 = 256
// Such a one is `i - offset`, which may be below 0 in a lane that is out.
pub comptime let IS_BELOW: u32 = 512

@derive(Copy)
pub type Local {
    // `NO_NAME` if the compiler made it.
    pub name: u32,
    pub ty: u32,
    pub flags: u32,
}

// The `b` of a `Loop` that no written `break` leaves, one of a `for`, and of a `Move` that the program does not write.
pub comptime let IS_FOR: u32 = 2
pub comptime let IS_UNMARKED: u32 = 1
// The `b` of a `CallPlace`.
pub comptime let IS_RECEIVER: u32 = 1

// What `requires` asks: the sum of `count` terms, from `terms[first]` on, is at most `max`. It never overflows.
@derive(Copy)
pub type Fact {
    pub first: u32,
    pub count: u32,
    pub max: i128,
}

// `factor` times a parameter, or a field of one. The factor is never 0.
@derive(Copy)
pub type Term {
    pub param: u32,
    // Where `[n, numbers of fields]` is in `paths`.
    pub path: u32,
    pub kind: u32,
    pub factor: i128,
}

// The kinds of terms: the value, the length of it, and 1 if it is zero or else 0.
pub comptime let IS_VALUE: u32 = 0
pub comptime let IS_ZERO: u32 = 1
pub comptime let IS_LEN: u32 = 2

// What the form of a generic body depends on.
@derive(Copy, Eq)
pub enum Question {
    // The body is for a type that is not.
    Copies,
    // .. for one that has something to drop.
    Drops,
    // .. for one that is not second-class.
    Lends,
    // .. for a `type` or `enum` of the program: operators and loops have other forms for those of std and the language.
    IsBuiltIn,
    // .. for one that is no number and no tuple.
    Shows,
    // No instance has the form of the body.
    Prints,
    // An instance may lend a view of what stands for a parameter, which the check of loans has to see,
    // or a part of an argument that is passed by value.
    Owns,
}

@derive(Copy)
pub type Asked {
    pub what: Question,
    pub ty: u32,
}

@derive(Clone)
pub type Body {
    pub row: RowId,
    // The type of the result.
    pub result: u32,
    // The first of `locals` are the parameters.
    pub params: u32,
    pub nodes: List[Node],
    pub extra: List[u32],
    pub locals: List[Local],
    // The condition of `requires`.
    pub facts: List[Fact],
    pub terms: List[Term],
    pub paths: List[u32],
    // The bodies of `par for`: functions of their own, as other threads run them. One runs a single iteration: its parameters are the
    // captures, the number of the iteration, and for `CHUNKS` and `OFFSETS` the part of the list, and its result is what is reduced.
    pub kernels: List[Body],
    // Of a generic body: what an instance has to answer in the same way to have this form.
    pub asked: List[Asked],
    // What a later check takes over with the body, if `is_settled`: see `edits.ks`. The first two are what it added to those in `Bodies`.
    pub wanted: List[u32],
    pub marked: List[MarkedArg],
    // The body is right, and nothing else came out of its check.
    pub is_settled: bool,
    // For `finish/compile_pipeline.ks`: which of its groups this body is, or `NONE` if it was checked since then.
    pub made: u32,
}

impl Body {
    pub fn new(row: RowId) -> Body {
        Body(row: row, result: 0, params: 0, nodes: List.new(), extra: List.new(), locals: List.new(), facts: List.new(), terms: List.new(), paths: List.new(), kernels: List.new(), asked: List.new(), wanted: List.new(), marked: List.new(), is_settled: false, made: NONE)
    }

    // Empty, for another function. The memory stays.
    pub fn clear(inout self, row: RowId) {
        self.row = row
        self.result = 0
        self.params = 0
        self.nodes.clear()
        self.extra.clear()
        self.locals.clear()
        self.facts.clear()
        self.terms.clear()
        self.paths.clear()
        self.kernels.clear()
        self.asked.clear()
        self.wanted.clear()
        self.marked.clear()
        self.is_settled = false
        self.made = NONE
    }

    // What is in it, in no more memory than that needs. What is left has its memory for the next one.
    pub fn take(inout self) -> Body {
        var kernels = List[Body].new()
        swap(&kernels, &self.kernels)
        var made = self.clone()
        swap(&kernels, &made.kernels)
        let row = self.row
        self.clear(row)
        made
    }

    pub fn node(self, id: u32) -> Node {
        self.nodes[checked id.to_usize()]
    }

    pub fn number(self, at: u32) -> u32 {
        self.extra[checked at.to_usize()]
    }

    pub fn path(self, term: Term) -> Slice[u32] {
        let at = term.path.to_usize()
        self.paths[checked at + 1..at + 1 + self.paths[checked at].to_usize()]
    }

    // The order of the terms in a fact. None is before itself.
    pub fn is_before(self, a: Term, b: Term) -> bool {
        if a.param != b.param { return a.param < b.param }
        let (x, y) = (self.path(a), self.path(b))
        if x == y { a.kind < b.kind } else { x < y }
    }

    // How many functions a `SortColumns` has, and where in `extra` each one is.
    pub fn sorters(self, node: Node) -> u32 {
        1 + 2 * self.number(node.b + 3)
    }

    pub fn sorter(self, node: Node, number: u32) -> u32 {
        if number == 0 { node.b + 2 } else { node.b + 3 + number }
    }

    // The functions that it calls or names, also in its kernels.
    pub fn called(self) -> List[u32] {
        var all = List[u32].new()
        self.push_called(&all)
        all
    }

    fn push_called(self, inout all: List[u32]) {
        for i in 0..self.nodes.len() {
            let node = self.nodes[i]
            if node.op == Op.Call || node.op == Op.Function { all.push(node.a) }
            if node.op == Op.SortColumns { for k in 0..self.sorters(node) { all.push(self.number(self.sorter(node, k))) } }
        }
        for kernel in self.kernels { kernel.push_called(&all) }
    }

    // Whether a type or value in it has one of the marks.
    pub fn has_mark(self, marks: List[u8], what: u8) -> bool {
        if marks[checked self.result.to_usize()] & what != 0 { return true }
        for local in self.locals { if marks[checked local.ty.to_usize()] & what != 0 { return true } }
        for i in 0..self.nodes.len() {
            if marks[checked self.nodes[i].ty.to_usize()] & what != 0 { return true }
            let op = self.nodes[i].op
            if (op == Op.Call || op == Op.Function || op == Op.Value) && marks[checked self.nodes[i].a.to_usize()] & what != 0 { return true }
            if op == Op.CallBuiltin && marks[checked self.number(self.nodes[i].b).to_usize()] & what != 0 { return true }
            if op == Op.Inside {
                let item = self.number(self.nodes[i].b + 2)
                if item != NONE && marks[checked item.to_usize()] & what != 0 { return true }
            }
            if op == Op.SortColumns { for item in self.called().into_iter() { if marks[checked item.to_usize()] & what != 0 { return true } } }
        }
        for kernel in self.kernels { if kernel.has_mark(marks, what) { return true } }
        false
    }

    // Gives it the number that its row has now.
    pub fn move_to(inout self, row: RowId) {
        self.row = row
        for i in 0..self.kernels.len() { self.kernels[i].move_to(row) }
    }

    pub fn root(self) -> u32 {
        self.nodes.len().wrapping_to_u32() - 1
    }

    // The nodes of a list `[n, nodes]`.
    pub fn list(self, at: u32) -> Slice[u32] {
        let count = self.number(at).to_usize()
        self.extra[checked at.to_usize() + 1..at.to_usize() + 1 + count]
    }
}

pub fn is_assign(op: Op) -> bool {
    match op {
        Op.Assign => true,
        Op.AddAssign => true,
        Op.SubAssign => true,
        Op.MulAssign => true,
        Op.DivAssign => true,
        Op.RemAssign => true,
        Op.BitAndAssign => true,
        Op.BitOrAssign => true,
        Op.BitXorAssign => true,
        Op.ShlAssign => true,
        Op.ShrAssign => true,
        _ => false,
    }
}

// Whether it is an operator with two sides.
// The operator in an assignment that has one.
pub fn binary_in(op: Op) -> Op {
    match op {
        Op.AddAssign => Op.Add,
        Op.SubAssign => Op.Sub,
        Op.MulAssign => Op.Mul,
        Op.DivAssign => Op.Div,
        Op.RemAssign => Op.Rem,
        Op.BitAndAssign => Op.BitAnd,
        Op.BitOrAssign => Op.BitOr,
        Op.BitXorAssign => Op.BitXor,
        Op.ShlAssign => Op.Shl,
        _ => Op.Shr,
    }
}

pub fn is_binary(op: Op) -> bool {
    match op {
        Op.Add => true,
        Op.Sub => true,
        Op.Mul => true,
        Op.Div => true,
        Op.Rem => true,
        Op.BitAnd => true,
        Op.BitOr => true,
        Op.BitXor => true,
        Op.Shl => true,
        Op.Shr => true,
        Op.EqualTo => true,
        Op.NotEqual => true,
        Op.Less => true,
        Op.LessEq => true,
        Op.Greater => true,
        Op.GreaterEq => true,
        Op.And => true,
        Op.Or => true,
        _ => false,
    }
}

// Whether reading a place checks an index or calls something.
pub fn runs_something(body: Body, id: u32) -> bool {
    let node = body.node(id)
    match node.op {
        Op.Local => false,
        Op.Field => runs_something(body, node.a),
        Op.Deref => runs_something(body, node.a),
        _ => true,
    }
}
