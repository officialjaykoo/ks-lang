// The body of a function as the text of `rust/src/hir_text.rs`, which says what it looks like.

use parse.files
use parse.files.File
use check.hir
use check.hir.Body
use check.hir.Node
use check.hir.Op
use parse.lexer.TokenKind
use base.names
use base.text
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part
use type_text
use type_text.Reader
use check.types
use check.types.Kind
use check.views

// The names of the kinds from `Neg` to `Or`, and from `Assign` to `ShrAssign`.
comptime let OPERATORS: Array[Str, 20] = [
    "neg", "not", "add", "sub", "mul", "div", "rem", "bit_and", "bit_or", "bit_xor", "shl", "shr", "eq", "ne", "lt", "le", "gt", "ge", "and", "or",
]
comptime let OPERATOR_KINDS: Array[Op, 20] = [
    Op.Neg, Op.Not, Op.Add, Op.Sub, Op.Mul, Op.Div, Op.Rem, Op.BitAnd, Op.BitOr, Op.BitXor, Op.Shl, Op.Shr, Op.EqualTo, Op.NotEqual, Op.Less,
    Op.LessEq, Op.Greater, Op.GreaterEq, Op.And, Op.Or,
]
comptime let ASSIGNS: Array[Str, 11] = [
    "assign", "add_assign", "sub_assign", "mul_assign", "div_assign", "rem_assign", "bit_and_assign", "bit_or_assign", "bit_xor_assign",
    "shl_assign", "shr_assign",
]
comptime let ASSIGN_KINDS: Array[Op, 11] = [
    Op.Assign, Op.AddAssign, Op.SubAssign, Op.MulAssign, Op.DivAssign, Op.RemAssign, Op.BitAndAssign, Op.BitOrAssign, Op.BitXorAssign,
    Op.ShlAssign, Op.ShrAssign,
]

fn place_of(kinds: Slice[Op], op: Op) -> usize {
    for (i, kind) in kinds.iter().enumerate() { if kind == op { return i } }
    kinds.len()
}

// The names that Rust has for some functions which only the compiler knows.
comptime let RAW_NAMES: Array[(Str, Str), 19] = [
    ("null", "ptr_null"),
    ("from_addr", "ptr_from_addr"),
    ("is_null", "ptr_is_null"),
    ("addr", "ptr_addr"),
    ("cast", "ptr_cast"),
    ("read", "ptr_read"),
    ("write", "ptr_write"),
    ("offset", "ptr_offset"),
    ("__ptr_write", "ptr_write_at"),
    ("__copies_bits", "ty_is_copy"),
    ("__uses_cancel", "cold_path"),
    ("__mutex_trylock", "mutex_try_lock"),
    ("__atomic_cmpxchg", "atomic_cmp_xchg"),
    ("__rwlock_new", "rw_lock_new"),
    ("__rwlock_read", "rw_lock_read"),
    ("__rwlock_write", "rw_lock_write"),
    ("__rwlock_unlock_read", "rw_lock_unlock_read"),
    ("__rwlock_unlock_write", "rw_lock_unlock_write"),
    ("__rwlock_free", "rw_lock_free"),
]

fn raw_name(name: Str) -> Str {
    for i in 0..RAW_NAMES[..].len() { if RAW_NAMES[checked i].0 == name { return RAW_NAMES[checked i].1 } }
    name
}

type Writer {
    // The number of each local in the text, plus 1.
    numbers: List[u32],
    count: u32,
    // Where the file starts, for one of std.
    start: u64,
    buf: String,
}

pub fn push(reader: Reader, file: File, part: Part, start: u64, body: Body, inout buf: String) {
    var w = Writer(numbers: List[u32].filled(body.locals.len(), 0), count: 0, start: start, buf: String.new())
    for i in 0..body.params {
        let flags = body.locals[checked i.to_usize()].flags
        w.buf.push_str(if flags & hir.IS_INOUT != 0 { "inout " } else if flags & hir.IS_MOVE != 0 { "sink " } else { "let " })
        w.local(reader, body, i)
        w.buf.push_str("; ")
    }
    w.buf.push_str("-> ")
    // The HIR of Rust has `()` for the result `Never`.
    reader.push_text(if body.result == types.NEVER { types.UNIT } else { body.result }, &w.buf)
    w.buf.push(' ')
    for fact in body.facts {
        w.buf.write_format(f"requires {fact.max} >=")
        for i in fact.first.to_usize()..(fact.first + fact.count).to_usize() {
            let term = body.terms[checked i]
            w.buf.write_format(f" {term.factor}*{term.param}")
            for field in body.path(term) { w.buf.write_format(f".{field}") }
            w.buf.push_str(if term.kind == hir.IS_LEN { " len" } else if term.kind == hir.IS_ZERO { " zero" } else { "" })
        }
        w.buf.push_str("; ")
    }
    w.block(reader, file, part, body, body.root())
    buf.push_str(w.buf.as_str())
}

impl Writer {
    fn local(inout self, reader: Reader, body: Body, id: u32) {
        let known = self.numbers[checked id.to_usize()]
        if known != 0 { return self.buf.write_format(f"%{known - 1}") }
        self.buf.write_format(f"%{self.count}:")
        self.count += 1
        self.numbers[checked id.to_usize()] = self.count
        reader.push_text(body.locals[checked id.to_usize()].ty, &self.buf)
    }

    // A block that is no expression, with its type.
    fn block(inout self, reader: Reader, file: File, part: Part, body: Body, id: u32) {
        self.inside(reader, file, part, body, id)
        self.buf.push(':')
        reader.push_text(body.node(id).ty, &self.buf)
    }

    fn inside(inout self, reader: Reader, file: File, part: Part, body: Body, id: u32) {
        let at = body.node(id).a
        self.buf.push('{')
        for s in body.list(at + 1) {
            self.stmt(reader, file, part, body, s)
            self.buf.push_str("; ")
        }
        if body.number(at) != NONE { self.expr(reader, file, part, body, body.number(at)) }
        self.buf.push('}')
    }

    fn stmt(inout self, reader: Reader, file: File, part: Part, body: Body, id: u32) {
        let node = body.node(id)
        match node.op {
            Op.Let => {
                self.buf.push_str("let ")
                self.local(reader, body, node.a)
                self.buf.push_str(" = ")
                self.expr(reader, file, part, body, node.b)
            }
            Op.Lend => {
                self.buf.push_str("lend ")
                self.local(reader, body, node.a)
                self.buf.push_str(" = ")
                self.expr(reader, file, part, body, node.b)
            }
            Op.HoldLen => {
                self.buf.push_str("hold len ")
                self.expr(reader, file, part, body, node.a)
            }
            Op.HoldElements => {
                self.buf.push_str("hold elements ")
                self.expr(reader, file, part, body, node.a)
            }
            Op.HoldOthers => {
                self.buf.push_str("hold others ")
                self.local(reader, body, node.b)
                self.buf.push(' ')
                self.expr(reader, file, part, body, node.a)
            }
            Op.For => {
                self.buf.push_str("for ")
                self.local(reader, body, body.number(node.b))
                self.buf.push(' ')
                self.expr(reader, file, part, body, body.number(node.b + 1))
                self.buf.push(' ')
                self.expr(reader, file, part, body, body.number(node.b + 2))
                self.buf.push(' ')
                self.block(reader, file, part, body, node.a)
            }
            Op.While => {
                self.buf.push_str("while ")
                self.expr(reader, file, part, body, node.a)
                self.buf.push(' ')
                self.block(reader, file, part, body, node.b)
            }
            Op.Loop => {
                self.buf.push_str(if node.b != 0 { "loop " } else { "endless " })
                self.block(reader, file, part, body, node.a)
            }
            Op.Defer => {
                self.buf.push_str("defer ")
                self.block(reader, file, part, body, node.a)
            }
            Op.ErrDefer => {
                self.buf.push_str("errdefer ")
                self.block(reader, file, part, body, node.a)
            }
            _ => {
                let at = place_of(ASSIGN_KINDS[..], node.op)
                if at == ASSIGN_KINDS[..].len() { return self.expr(reader, file, part, body, id) }
                self.buf.push_str(ASSIGNS[checked at])
                self.buf.push(' ')
                self.expr(reader, file, part, body, node.a)
                self.buf.push(' ')
                self.expr(reader, file, part, body, node.b)
            }
        }
    }

    fn all(inout self, reader: Reader, file: File, part: Part, body: Body, nodes: Slice[u32]) {
        for node in nodes {
            self.buf.push(' ')
            self.expr(reader, file, part, body, node)
        }
    }

    // The fields of a literal, with the order in which they run if that is another one.
    fn fields(inout self, reader: Reader, file: File, part: Part, body: Body, nodes: Slice[u32]) {
        var order = List[u32].new()
        for node in nodes { order.push(node) }
        order.sort()
        var is_same = true
        for (i, node) in nodes.iter().enumerate() { if order[checked i] != node { is_same = false } }
        if !is_same {
            self.buf.push_str(" order [")
            for (i, wanted) in order.iter().enumerate() {
                if i > 0 { self.buf.push_str(", ") }
                for (k, node) in nodes.iter().enumerate() { if node == wanted { self.buf.write_format(f"{k}") } }
            }
            self.buf.push(']')
        }
        self.all(reader, file, part, body, nodes)
    }

    fn pattern(inout self, reader: Reader, body: Body, id: u32) {
        let node = body.node(id)
        match node.op {
            Op.AnyPattern => self.buf.push('_'),
            Op.Bind => self.local(reader, body, node.a),
            Op.IntPattern => self.buf.write_format(f"{tree.join_u64(node.a, node.b).wrapping_to_i64()}"),
            Op.BoolPattern => self.buf.push_str(if node.a != 0 { "true" } else { "false" }),
            Op.CharPattern => self.buf.write_format(f"char:{node.a}"),
            _ => {
                if node.op == Op.VariantPattern { self.buf.write_format(f"variant {node.b}[") } else { self.buf.push_str("parts[") }
                for (i, inner) in body.list(node.a).iter().enumerate() {
                    if i > 0 { self.buf.push_str(", ") }
                    self.pattern(reader, body, inner)
                }
                self.buf.push(']')
            }
        }
    }

    fn expr(inout self, reader: Reader, file: File, part: Part, body: Body, id: u32) {
        let node = body.node(id)
        if node.op == Op.Inout || node.op == Op.Checked {
            self.buf.push_str(if node.op == Op.Inout { "&" } else { "checked " })
            return self.expr(reader, file, part, body, node.a)
        }
        self.buf.push('(')
        match node.op {
            Op.Local => self.local(reader, body, node.a),
            Op.Field => {
                self.buf.write_format(f"field {node.b} ")
                self.expr(reader, file, part, body, node.a)
            }
            Op.Index => self.two("index ", reader, file, part, body, node.a, node.b),
            Op.Deref => {
                self.buf.push_str("deref ")
                if body.node(node.a).op == Op.Local {
                    self.expr(reader, file, part, body, node.a)
                } else {
                    // Rust has a place around the call, which also names the local where the pointer is kept.
                    let call = if body.node(node.a).op == Op.Block { body.node(body.list(body.node(node.a).a + 1)[checked 0]).b } else { node.a }
                    self.one("(call_place ", reader, file, part, body, call)
                    self.end(reader, file, part, body.node(call))
                }
            }
            Op.CallPlace => self.one("call_place ", reader, file, part, body, node.a),
            Op.Move => {
                self.buf.push_str("move ")
                // Rust has only the number of a local.
                if body.node(node.a).op == Op.Local { self.local(reader, body, body.node(node.a).a) } else { self.expr(reader, file, part, body, node.a) }
            }
            Op.Address => self.one("address ", reader, file, part, body, node.a),
            Op.Int => self.literal(file, part, node),
            Op.Float => self.literal(file, part, node),
            Op.Str => self.literal(file, part, node),
            Op.Bool => self.buf.push_str(if node.a != 0 { "true" } else { "false" }),
            Op.Char => self.buf.write_format(f"char {node.a}"),
            Op.Value => self.value(reader, node.a, self.place(reader, file, part, node).as_str()),
            Op.Unit => self.buf.push_str("unit"),
            Op.Function => {
                self.buf.push_str("function ")
                reader.push_function(node.a, &self.buf)
            }
            Op.Make => {
                self.buf.push_str("make")
                self.fields(reader, file, part, body, body.list(node.a))
            }
            Op.Variant => {
                self.buf.write_format(f"variant {node.b}")
                self.fields(reader, file, part, body, body.list(node.a))
            }
            Op.Array => {
                self.buf.push_str("array")
                self.all(reader, file, part, body, body.list(node.a))
            }
            Op.Tuple => {
                self.buf.push_str("tuple")
                self.all(reader, file, part, body, body.list(node.a))
            }
            Op.Filled => self.one("filled ", reader, file, part, body, node.a),
            Op.Try => self.one("try ", reader, file, part, body, node.a),
            Op.Slice => {
                self.one("slice ", reader, file, part, body, node.a)
                for i in 0..2u32 {
                    self.buf.push(' ')
                    let bound = body.number(node.b + i)
                    if bound == NONE { self.buf.push('_') } else { self.expr(reader, file, part, body, bound) }
                }
            }
            Op.Cast => self.one("normal_cast ", reader, file, part, body, node.a),
            Op.WrappingCast => self.one("wrapping_cast ", reader, file, part, body, node.a),
            Op.TruncatedCast => self.one("truncated_cast ", reader, file, part, body, node.a),
            Op.TryCast => self.one("try_cast ", reader, file, part, body, node.a),
            Op.Call => {
                self.buf.push_str("call ")
                reader.push_function(node.a, &self.buf)
                self.all(reader, file, part, body, body.list(node.b))
            }
            Op.CallBuiltin => {
                let name = raw_name(reader.all.name(node.a))
                self.buf.push_str("call ")
                self.buf.push_str(if name.starts_with("__") { name[checked 2..] } else { name })
                self.buf.push('[')
                for (i, ty) in reader.heads.pool.list(reader.heads.pool.item(body.number(node.b))).iter().enumerate() {
                    if i > 0 { self.buf.push_str(", ") }
                    reader.push_text(ty, &self.buf)
                }
                self.buf.push(']')
                self.all(reader, file, part, body, body.list(node.b + 1))
            }
            Op.CallValue => {
                let callee = reader.heads.pool.item(body.node(node.a).ty)
                // Of a function that is known, the value is only read if that checks or calls something.
                if callee.kind == Kind.FnItem && !runs_something(body, node.a) {
                    self.buf.push_str("call ")
                    reader.push_function(body.node(node.a).ty, &self.buf)
                } else {
                    self.one("call_value ", reader, file, part, body, node.a)
                }
                self.all(reader, file, part, body, body.list(node.b))
            }
            Op.Closure => self.closure(reader, file, part, body, node),
            Op.BoxClosure => self.one("box ", reader, file, part, body, node.a),
            Op.Inside => {
                self.buf.write_format(f"inside {reader.all.name(body.number(node.b + 1))} ")
                self.expr(reader, file, part, body, node.a)
                self.one(" ", reader, file, part, body, body.number(node.b))
                if body.number(node.b + 2) != NONE {
                    self.buf.push(' ')
                    reader.push_function(body.number(node.b + 2), &self.buf)
                }
            }
            Op.Lanes => {
                self.buf.write_format(f"lanes {reader.all.name(node.a)}")
                self.all(reader, file, part, body, body.list(node.b))
                let at = node.b + 1 + body.number(node.b)
                for number in body.list(at) { self.buf.write_format(f" {number}") }
            }
            Op.Spawn => {
                self.buf.push_str("spawn ")
                if node.a != NONE {
                    self.expr(reader, file, part, body, node.a)
                    self.buf.push(' ')
                }
                self.expr(reader, file, part, body, node.b)
            }
            Op.ParFor => self.par_for(reader, file, part, body, node, NONE),
            Op.SortColumns => {
                self.buf.push_str("sort_columns ")
                self.expr(reader, file, part, body, node.a)
                self.buf.push(' ')
                self.local(reader, body, body.number(node.b))
                self.buf.push(' ')
                self.expr(reader, file, part, body, body.number(body.node(body.number(node.b + 1)).a))
            }
            Op.VectorFor => {
                self.buf.write_format(f"vector_for {body.number(node.b + 3)} ")
                self.local(reader, body, body.number(node.b))
                self.buf.push(' ')
                self.expr(reader, file, part, body, body.number(node.b + 1))
                self.buf.push(' ')
                self.expr(reader, file, part, body, body.number(node.b + 2))
                self.buf.push(' ')
                self.block(reader, file, part, body, node.a)
            }
            Op.If => {
                self.one("if ", reader, file, part, body, node.a)
                self.buf.push(' ')
                self.block(reader, file, part, body, body.number(node.b))
                if body.number(node.b + 1) != NONE {
                    self.buf.push(' ')
                    self.expr(reader, file, part, body, body.number(node.b + 1))
                }
            }
            Op.Match => {
                self.one("match ", reader, file, part, body, node.a)
                for i in 0..body.number(node.b) {
                    self.buf.push_str(" | ")
                    self.pattern(reader, body, body.number(node.b + 1 + 2 * i))
                    self.buf.push_str(" => ")
                    self.expr(reader, file, part, body, body.number(node.b + 2 + 2 * i))
                }
            }
            Op.Block => {
                let tail = body.number(node.a)
                if tail != NONE && body.node(tail).op == Op.ParFor && body.node(tail).first == node.first && body.node(tail).last == node.last {
                    self.par_for(reader, file, part, body, body.node(tail), id)
                } else {
                    self.buf.push_str("block ")
                    self.inside(reader, file, part, body, id)
                }
            }
            Op.Relaxed => {
                self.buf.push_str("relaxed ")
                self.inside(reader, file, part, body, node.a)
            }
            Op.Return => {
                self.buf.push_str("return")
                if node.a != NONE { self.one(" ", reader, file, part, body, node.a) }
            }
            Op.Break => self.buf.push_str("break"),
            Op.Continue => self.buf.push_str("continue"),
            _ => {
                let at = place_of(OPERATOR_KINDS[..], node.op)
                self.buf.push_str(OPERATORS[checked at])
                self.one(" ", reader, file, part, body, node.a)
                // The first two have one value.
                if at > 1 { self.one(" ", reader, file, part, body, node.b) }
            }
        }
        self.end(reader, file, part, node)
    }

    fn closure(inout self, reader: Reader, file: File, part: Part, body: Body, node: Node) {
        self.buf.push_str("closure [")
        let first = body.number(node.b)
        let captures = body.list(node.b + 2)
        for (i, made) in captures.iter().enumerate() {
            if i > 0 { self.buf.push_str(", ") }
            let local = first + i.wrapping_to_u32()
            let flags = body.locals[checked local.to_usize()].flags
            let from = body.node(made)
            let is_own = flags & (hir.IS_MOVE | hir.IS_COPIED) != 0
            self.buf.push_str(if from.op == Op.Move { "move " } else if is_own { "copy " } else if flags & hir.IS_INOUT != 0 { "inout " } else { "let " })
            self.local(reader, body, local)
            self.buf.push_str(" = (")
            self.local(reader, body, if from.op == Op.Move { body.node(from.a).a } else { from.a })
            self.end(reader, file, part, from)
        }
        self.buf.push_str("] ")
        let params = first + captures.len().wrapping_to_u32()
        for i in 0..body.number(node.b + 3 + captures.len().wrapping_to_u32()) {
            self.buf.push_str(if body.locals[checked (params + i).to_usize()].flags & hir.IS_INOUT != 0 { "inout " } else { "let " })
            self.local(reader, body, params + i)
            self.buf.push_str("; ")
        }
        self.buf.push_str("-> ")
        reader.push_text(body.node(node.a).ty, &self.buf)
        self.one(" ", reader, file, part, body, node.a)
    }

    // What the variable is that `around`, a block, makes for the loop, or the place.
    fn behind(self, body: Body, around: u32, place: u32) -> u32 {
        if around != NONE {
            for id in body.list(body.node(around).a + 1) { if body.node(id).op == Op.Let && body.node(id).a == body.node(place).a { return body.node(id).b } }
        }
        place
    }

    fn some(inout self, reader: Reader, file: File, part: Part, body: Body, id: u32) {
        if id == NONE { self.buf.push_str(" _") } else { self.one(" ", reader, file, part, body, id) }
    }

    fn par_for(inout self, reader: Reader, file: File, part: Part, body: Body, node: Node, around: u32) {
        let kernel = node.a.to_usize()
        let at = node.b
        let captures = body.list(at + 8)
        let kind = body.number(at)
        self.buf.push_str("par_for")
        if kind == hir.RANGE {
            self.some(reader, file, part, body, body.number(at + 1))
            self.some(reader, file, part, body, body.number(at + 2))
        } else {
            self.buf.push_str(if kind == hir.ELEMENTS { " elements" } else if kind == hir.CHUNKS { " chunks" } else { " offsets" })
            let list = body.number(at + 7).to_usize()
            for i in list..(if kind == hir.ELEMENTS { list + 1 } else { list + 2 }) {
                var value = self.behind(body, around, captures[checked i])
                let of = body.node(value)
                // All of a list.
                if kind != hir.ELEMENTS && of.op == Op.Slice && body.number(of.b) == NONE && body.number(of.b + 1) == NONE { value = of.a }
                self.some(reader, file, part, body, value)
            }
        }
        self.some(reader, file, part, body, body.number(at + 3))
        self.some(reader, file, part, body, body.number(at + 4))
        let function = body.number(at + 6)
        if function != NONE && body.node(function).op == Op.Closure { self.some(reader, file, part, body, function) } else if function != NONE { self.buf.push_str(" function") }
        self.buf.push_str(" [")
        let locals = body.kernels[checked kernel].locals.len()
        var numbers = List[u32].filled(locals, 0)
        for (i, from) in captures.iter().enumerate() {
            let of = body.kernels[checked kernel].locals[checked i]
            if of.name == names.NO_NAME { continue }
            self.buf.push_str(if of.flags & hir.IS_INOUT != 0 { "inout " } else if views.is_aggregate(reader.heads.pool.item(of.ty).kind) { "let " } else { "copy " })
            self.buf.write_format(f"%{self.count}:")
            self.count += 1
            numbers[checked i] = self.count
            reader.push_text(of.ty, &self.buf)
            self.buf.push_str(" = (")
            self.local(reader, body, body.node(from).a)
            self.buf.push_str("); ")
        }
        self.buf.write_format(f"] {body.number(at + 9 + captures.len().wrapping_to_u32())} {{")
        swap(&self.numbers, &numbers)
        let root = body.kernels[checked kernel].node(body.kernels[checked kernel].root())
        for (i, id) in body.kernels[checked kernel].list(root.a + 1).iter().enumerate() {
            let first = body.kernels[checked kernel].node(id)
            // The element, which the compiler reads.
            if i == 0 && kind == hir.ELEMENTS && (first.op == Op.Let || first.op == Op.Lend) && first.first == node.first && first.last == node.last { continue }
            self.stmt(reader, file, part, body.kernels[checked kernel], id)
            self.buf.push_str("; ")
        }
        let tail = body.kernels[checked kernel].number(root.a)
        if tail != NONE { self.expr(reader, file, part, body.kernels[checked kernel], tail) }
        self.buf.push('}')
        swap(&self.numbers, &numbers)
    }

    fn end(inout self, reader: Reader, file: File, part: Part, node: Node) {
        self.buf.push_str("):")
        reader.push_text(node.ty, &self.buf)
        self.buf.push_str(self.place(reader, file, part, node).as_str())
    }

    fn place(self, reader: Reader, file: File, part: Part, node: Node) -> String {
        // The methods of tuples are written nowhere.
        if node.first == NONE { return "@0-0".to_string() }
        let span = file.span(part, node.first, node.last, reader.all)
        f"@{self.start + span.start.to_u64()}-{self.start + span.end.to_u64()}".to_string()
    }

    fn one(inout self, head: Str, reader: Reader, file: File, part: Part, body: Body, id: u32) {
        self.buf.push_str(head)
        self.expr(reader, file, part, body, id)
    }

    fn two(inout self, head: Str, reader: Reader, file: File, part: Part, body: Body, a: u32, b: u32) {
        self.one(head, reader, file, part, body, a)
        self.one(" ", reader, file, part, body, b)
    }

    // A constant is one literal in another, all at the same `place`.
    fn value(inout self, reader: Reader, id: u32, place: Str) {
        let item = reader.heads.pool.item(id)
        match item.kind {
            Kind.SmallInt => self.int(reader, item),
            Kind.BigInt => self.int(reader, item),
            Kind.Float => {
                let bits = reader.heads.pool.float_bits(item)
                self.buf.push_str("float ")
                text.debug_f64(unsafe { ptr_of(&bits).cast[f64]().read() }, &self.buf)
            }
            Kind.StrValue => {
                self.buf.push_str("str ")
                type_text.push_quoted(reader.heads.pool.str_text(item), &self.buf)
            }
            Kind.Fixed => self.buf.push_str(if id == types.UNIT_VALUE { "unit" } else if id == types.TRUE { "true" } else { "false" }),
            Kind.CharValue => self.buf.write_format(f"char {item.a}"),
            _ => {
                let is_variant = item.kind == Kind.EnumValue
                let parts = reader.heads.pool.list(item)
                if is_variant { self.buf.write_format(f"variant {parts[checked 0]}") } else { self.buf.push_str(if item.kind == Kind.ArrayValue { "array" } else if item.kind == Kind.TupleValue { "tuple" } else { "make" }) }
                for part in parts[checked (if is_variant { 1 } else { 0 })..] {
                    self.buf.push_str(" (")
                    self.value(reader, part, place)
                    self.buf.push_str("):")
                    self.value_type(reader, part)
                    self.buf.push_str(place)
                }
            }
        }
    }

    fn int(inout self, reader: Reader, item: types.Item) {
        let bits = reader.heads.pool.int_bits(item)
        if item.a >= types.I8 && item.a <= types.ISIZE { self.buf.write_format(f"int {bits.wrapping_to_i128()}") } else { self.buf.write_format(f"int {bits}") }
    }

    // The type of a value in a constant.
    fn value_type(inout self, reader: Reader, id: u32) {
        let item = reader.heads.pool.item(id)
        let ty = match item.kind {
            Kind.Fixed => if id == types.UNIT_VALUE { types.UNIT } else { types.BOOL },
            Kind.CharValue => types.CHAR,
            Kind.StrValue => types.STR,
            Kind.ArrayValue => NONE,
            Kind.TupleValue => NONE,
            _ => item.a,
        }
        if ty != NONE { return reader.push_text(ty, &self.buf) }
        let parts = reader.heads.pool.list(item)
        let is_array = item.kind == Kind.ArrayValue
        self.buf.push_str(if is_array { "Array[" } else { "tuple[" })
        for (i, part) in parts.iter().enumerate() {
            if i > 0 { self.buf.push_str(if is_array { "" } else { ", " }) }
            if i == 0 || !is_array { self.value_type(reader, part) }
        }
        if is_array { self.buf.write_format(f", {parts.len()}usize") }
        self.buf.push(']')
    }

    fn literal(inout self, file: File, part: Part, node: Node) {
        let is_inner = node.last & tree.INNER != 0
        let tokens = if is_inner { file.inner.list[checked files.inner_index(part, node.last)] } else { file.tokens.list[checked (part.token + node.last).to_usize()] }
        let at = tokens.value.to_usize()
        if tokens.kind == TokenKind.IntLit {
            self.buf.write_format(f"int {if is_inner { file.inner.ints[checked at].value } else { file.tokens.ints[checked at].value }}")
        } else if tokens.kind == TokenKind.FloatLit {
            let value = if is_inner { file.inner.floats[checked at].value } else { file.tokens.floats[checked at].value }
            self.buf.push_str("float ")
            text.debug_f64(value, &self.buf)
        } else {
            self.buf.push_str("str ")
            let lit = if is_inner { file.inner.strs[checked at] } else { file.tokens.strs[checked at] }
            type_text.push_quoted(if is_inner { file.inner.str_text(lit, file.src.as_str()) } else { file.tokens.str_text(lit, file.src.as_str()) }, &self.buf)
        }
    }
}

// Whether reading the place checks an index or calls something.
fn runs_something(body: Body, id: u32) -> bool {
    let node = body.node(id)
    match node.op {
        Op.Local => false,
        Op.Field => runs_something(body, node.a),
        Op.Deref => runs_something(body, node.a),
        _ => true,
    }
}
