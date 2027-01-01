// `requires <condition>`: what a function asks of its callers.
//
// The condition is read as sums over the parameters: `hir.Fact`. The body starts with them, and they are proven at each call.

use base.ids.NO_ROW
use base.names
use check.body.check_bodies
use check.body.check_calls.MarkedArg
use check.body.check_bodies.Checker
use check.decl.decls
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.body.hir
use check.body.hir.Fact
use check.body.hir.Op
use check.body.hir.Term
use check.decl.impls
use check.body.check_loops
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// Larger factors and numbers are not worth it, and with these no sum can overflow.
// What `len_field` returns if it is no number of a field.
comptime let IN_VIEW: u32 = 0xFFFF_FFFE
comptime let NO_LEN: u32 = 0xFFFF_FFFF
comptime let MAX_FACTOR: i128 = 0x10_0000
comptime let MAX_NUMBER: i128 = 0x1_0000_0000_0000_0000

// A sum of terms and a number.
type Linear {
    terms: List[Term],
    number: i128,
}

impl Linear {
    fn number(number: i128) -> Linear {
        Linear(terms: List.new(), number: number)
    }

    fn never_below_zero(self) -> bool {
        self.number >= 0 && self.terms.iter().all(fn(t) => t.factor > 0)
    }

    fn is_zero(self) -> bool {
        self.terms.is_empty() && self.number == 0
    }
}

impl Checker {
    // Reads the condition of the function at a node. Its nodes are no part of the body.
    pub fn requires (inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[(), Fail] {
        let made = self.expr(&h, s, f, id, check_types.BOOL)?
        if self.ty(made) != check_types.BOOL { return Err(self.at_node(Wrong.RequiresBool, made)) }
        self.conditions(h, made)?
        self.body.nodes.clear()
        self.ends.clear()
        self.body.extra.clear()
        Ok(())
    }

    // An error about a node, with its type.
    fn at_node(inout self, kind: Wrong, id: u32) -> Fail {
        let node = self.body.node(id)
        var e = BodyError.new(kind, node.first, node.last)
        e.ty = node.ty
        self.fail(e)
    }

    fn conditions(inout self, h: Heads, id: u32) -> Result[(), Fail] {
        let node = self.body.node(self.bare(id))
        if node.op == Op.And {
            self.conditions(h, node.a)?
            return self.conditions(h, node.b)
        }
        let is_equal = node.op == Op.EqualTo || node.op == Op.NotEqual
        if !is_equal && node.op != Op.Less && node.op != Op.LessEq && node.op != Op.Greater && node.op != Op.GreaterEq { return Err(self.at_node(Wrong.NoProof, id)) }
        if node.op == Op.NotEqual && self.not_zero(node.a, node.b)? { return Ok(()) }
        var a = self.linear(h, node.a)?
        var b = self.linear(h, node.b)?
        match node.op {
            Op.Less => self.fact(id, a, b, 1),
            Op.LessEq => self.fact(id, a, b, 0),
            Op.Greater => self.fact(id, b, a, 1),
            Op.GreaterEq => self.fact(id, b, a, 0),
            Op.EqualTo => {
                self.fact(id, b, a, 0)?
                self.fact(id, a, b, 0)
            }
            _ => {
                if b.is_zero() && !a.is_zero() && a.never_below_zero() { return self.fact(id, b, a, 1) }
                if a.is_zero() && !b.is_zero() && b.never_below_zero() { return self.fact(id, a, b, 1) }
                Err(self.at_node(Wrong.NoProofNotEqual, id))
            }
        }
    }

    // `x - y + by <= 0`
    fn fact(inout self, id: u32, x: Linear, y: Linear, by: i128) -> Result[(), Fail] {
        var sum = Linear(terms: x.terms.clone(), number: x.number)
        if !self.add_to(&sum, y, -1) { return Err(self.at_node(Wrong.TooLargeToProve, id)) }
        sum.number += by
        if sum.number > MAX_NUMBER || sum.number < -MAX_NUMBER { return Err(self.at_node(Wrong.TooLargeToProve, id)) }
        self.body.facts.push(Fact(first: self.body.terms.len().wrapping_to_u32(), count: sum.terms.len().wrapping_to_u32(), max: -sum.number))
        self.body.terms.extend_from_slice(sum.terms[..])
        Ok(())
    }

    // `sum += times * other`, or `false` if the numbers become large.
    fn add_to(self, inout sum: Linear, other: Linear, times: i128) -> bool {
        for term in other.terms {
            var at = 0usize
            while at < sum.terms.len() && self.body.is_before(sum.terms[at], term) { at += 1 }
            if at == sum.terms.len() || self.body.is_before(term, sum.terms[at]) {
                var first = term
                first.factor = 0
                sum.terms.insert(at, move first)
            }
            sum.terms[checked at].factor += term.factor * times
            let factor = sum.terms[checked at].factor
            if factor > MAX_FACTOR || factor < -MAX_FACTOR { return false }
            if factor == 0 { let _ = sum.terms.remove(at) }
        }
        sum.number += other.number * times
        sum.number <= MAX_NUMBER && sum.number >= -MAX_NUMBER
    }

    // Reads `n != 0` for a parameter of another type than `usize`. `false` if it is something else.
    fn not_zero(inout self, l: u32, r: u32) -> Result[bool, Fail] {
        let (a, b) = (self.bare(l), self.bare(r))
        let n = if self.is_place(a) && self.is_literal_zero(b) { a } else if self.is_place(b) && self.is_literal_zero(a) { b } else { return Ok(false) }
        let node = self.body.node(n)
        if node.ty == check_types.USIZE || node.op != Op.Local || check_exprs.int_width(node.ty) == 0 || check_exprs.int_width(node.ty) > 64 { return Ok(false) }
        let term = self.param_term(n)?
        self.body.facts.push(Fact(first: self.body.terms.len().wrapping_to_u32(), count: 1, max: 0))
        self.body.terms.push(Term(param: term.param, path: term.path, kind: hir.IS_ZERO, factor: 1))
        Ok(true)
    }

    fn is_literal_zero(self, id: u32) -> bool {
        self.op(id) == Op.Int && self.literals.get(id).unwrap_or(1) == 0
    }

    // The value of a node.
    fn linear(inout self, h: Heads, written: u32) -> Result[Linear, Fail] {
        let id = self.bare(written)
        let node = self.body.node(id)
        if node.ty != check_types.USIZE { return Err(self.at_node(Wrong.RequiresUsize, id)) }
        if node.op == Op.Int { return Ok(Linear.number(self.literals.get(id).unwrap_or(0).wrapping_to_i128())) }
        // What a `comptime` parameter is.
        if node.op == Op.Value { return Ok(Linear.number(h.pool.int_bits(h.pool.item(node.a)).wrapping_to_i128())) }
        if self.is_place(id) {
            let term = self.param_term(id)?
            var one = Linear.number(0)
            one.terms.push(move term)
            return Ok(one)
        }
        if node.op == Op.Call {
            let field = self.len_field(h, node.a)
            let list = self.body.list(node.b)[checked 0]
            if field != NO_LEN && self.is_place(list) {
                var term = self.param_term(list)?
                if field == IN_VIEW {
                    term.kind = hir.IS_LEN
                } else {
                    // The path is the last one.
                    self.body.paths.push(field)
                    self.body.paths[checked term.path.to_usize()] += 1
                    let of = h.pool.item(self.ty(list)).row()
                    if of == self.std.bytes || of == self.std.string { term.kind = hir.IS_LEN }
                }
                var one = Linear.number(0)
                one.terms.push(move term)
                return Ok(one)
            }
        }
        if node.op != Op.Add && node.op != Op.Sub && node.op != Op.Mul { return Err(self.at_node(if node.op == Op.Call || node.op == Op.CallBuiltin { Wrong.NoLen } else { Wrong.NoProofValue }, id)) }
        let a = self.linear(h, node.a)?
        let b = self.linear(h, node.b)?
        var sum = Linear.number(0)
        let fits = if node.op != Op.Mul {
            self.add_to(&sum, a, 1) && self.add_to(&sum, b, if node.op == Op.Add { 1 } else { -1 })
        } else if b.terms.is_empty() {
            self.add_to(&sum, a, b.number)
        } else if a.terms.is_empty() {
            self.add_to(&sum, b, a.number)
        } else {
            return Err(self.at_node(Wrong.NoNumber, id))
        }
        if fits { Ok(sum) } else { Err(self.at_node(Wrong.TooLargeToProve, id)) }
    }

    // Where a type keeps what its method `len` or `byte_len` returns, for the `FnItem` of that: `IN_VIEW`, or the number of a field. `NO_LEN` for all
    // others.
    fn len_field(self, h: Heads, callee: u32) -> u32 {
        let row = h.pool.item(callee).row()
        for head in [impls.SLICE, impls.SLICE_MUT, self.std.list.n][..] { if row == check_loops.std_method(h, head, names.LEN) { return IN_VIEW } }
        if row == check_loops.std_method(h, impls.head_of_fixed(check_types.STR), names.BYTE_LEN) { return IN_VIEW }
        if row == check_loops.std_method(h, self.std.bytes.n, names.LEN) || row == check_loops.std_method(h, self.std.string.n, names.BYTE_LEN) { return 0 }
        // Behind the pointer and the first index.
        if row == check_loops.std_method(h, self.std.deque.n, names.LEN) { 2 } else { NO_LEN }
    }

    // A parameter, or a field of one.
    fn param_term(inout self, id: u32) -> Result[Term, Fail] {
        var at = id
        while self.op(at) == Op.Field { at = self.body.nodes[checked at.to_usize()].a }
        let root = self.body.node(at)
        if root.op != Op.Local { return Err(self.at_node(Wrong.NoProofElement, at)) }
        if root.a >= self.body.params { return Err(self.at_node(Wrong.NoParam, at)) }
        // The fields from the outside in.
        let start = self.body.paths.len()
        self.body.paths.push(0)
        at = id
        while self.op(at) == Op.Field {
            let node = self.body.node(at)
            self.body.paths.insert(start + 1, node.b)
            at = node.a
        }
        self.body.paths[checked start] = (self.body.paths.len() - start - 1).wrapping_to_u32()
        Ok(Term(param: root.a, path: start.wrapping_to_u32(), kind: hir.IS_VALUE, factor: 1))
    }
}

// Whether the condition has the parameter itself in it, and not only its length or a field.
fn names_param(file: File, at: Spot, number: u32) -> bool {
    let param = file.tree.node(at.part, file.tree.number(at.part, file.tree.inside(at.part, at.decl).0 + number))
    let root = file.tree.number(at.part, at.decl.b + 2)
    let whole = file.tree.node(at.part, root)
    let name = if decls.is_self(param.kind) { names.SELF } else { param.a }
    // The nodes in a node are in front of it.
    for id in 0..root + 1 {
        let node = file.tree.node(at.part, id)
        if node.kind != NodeKind.Name || node.a != name || node.first < whole.first || node.last > whole.last { continue }
        var is_base = false
        for of in id + 1..root + 1 {
            let above = file.tree.node(at.part, of)
            if (above.kind == NodeKind.Field || above.kind == NodeKind.MethodCall) && above.a == id { is_base = true }
        }
        if !is_base { return true }
    }
    false
}

fn is_of_trait(h: Heads, arg: MarkedArg) -> bool {
    let owner = h.decls.rows[checked arg.callee].owner
    owner != NO_ROW && h.decls.rows[checked owner].kind == NodeKind.Trait
}

// Whether a method with the name of this one of a trait requires something of the argument in an impl, or there is no impl yet.
fn is_implemented(h: Heads, found: check_bodies.Bodies, arg: MarkedArg) -> bool {
    let method = h.decls.rows[checked arg.callee]
    var is_there = false
    for i in h.decls.rows.ids() {
        let row = h.decls.rows[checked i]
        if row.kind != NodeKind.Fn || row.name != method.name || row.owner == NO_ROW || h.decls.rows[checked row.owner].kind != NodeKind.Impl { continue }
        if found.about.contains(i.with(arg.number)) { return true }
        is_there = true
    }
    !is_there
}

// Every `checked` in front of an argument has to be in front of one that its function requires something of. Where that is not known,
// the body stays open.
pub fn check_marked(marked: List[MarkedArg], h: Heads, s: Sources, inout found: check_bodies.Bodies) {
    for arg in marked {
        let state = found.states[checked arg.callee]
        let at = h.spot(s, arg.callee)
        let is_std = h.decls.module(h.decls.rows[checked arg.callee]) == STD
        let asks = at.decl.kind == NodeKind.Fn && s.file(at.which).tree.number(at.part, at.decl.b + 2) != NONE
        if asks && found.about.contains(arg.callee.with(arg.number)) { continue }
        if state == check_bodies.BodyState.Wrong { continue }
        // Those of std are checked with the types of a use, and maybe later.
        if asks && is_std && names_param(s.file(at.which), at, arg.number) { continue }
        let of_trait = at.decl.kind == NodeKind.Fn && is_of_trait(h, arg)
        if of_trait && is_implemented(h, found, arg) { continue }
        if of_trait {} else if state == check_bodies.BodyState.Open || (asks && !is_std && state == check_bodies.BodyState.Unchecked) || (state == check_bodies.BodyState.Unchecked && !is_std && at.decl.kind == NodeKind.Fn) {
            found.states[checked arg.row] = check_bodies.BodyState.Open
            found.numbers[checked arg.row] = NONE
            continue
        }
        var e = BodyError.new(Wrong.UselessForCall, arg.first, arg.last)
        e.row = arg.row
        e.from = NONE
        found.errors.push(move e)
    }
}
