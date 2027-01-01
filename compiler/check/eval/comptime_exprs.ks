// Values of expressions with `comptime` parameters, like the length in `Array[i64, N + 1]`.
//
// In a signature or a field they are not known, so they stay a `Later`: where the expression is written, and what stands for the parameters
// of that declaration. `put` runs the expression as soon as all of them are known. To compare the signatures of a method and of
// its trait, two such expressions are the same if they do the same with the same parameters: then each is a `Sum`.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.lexer.TokenKind
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE

// In the list of a `Later`: the node, and the type that the value has to have, or `UNIT`. Then the arguments.
comptime let FIRST_ARG: usize = 2

impl Heads {
    // The value of an expression with parameters whose values are not known, as a `Later`, or `NONE` for any other.
    pub fn later(inout self, s: Sources, file: File, at: Place, id: u32, want: u32) -> Result[u32, Fail] {
        if self.by.is_some() || !self.names_value(s, file, at.row, file.tree.node(at.part, id), at.part.token) { return Ok(NONE) }
        let own = self.own_item(s, at.row)
        var args = List[u32].new()
        for arg in self.pool.list(self.pool.item(own)) { args.push(arg) }
        let node = self.pool.int(check_types.USIZE, id.to_u128())
        self.pool.start()
        self.pool.push(node)
        self.pool.push(if want == NONE { check_types.UNIT } else { want })
        for arg in args { self.pool.push(arg) }
        let made = self.pool.end_row(Kind.Later, at.row)
        if self.any == NONE { return Ok(made) }
        // The declaration is read for some arguments.
        let any = self.any
        self.any = NONE
        let value = self.put(s, made, Subst(module: at.module, row: at.row, of: any, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: NO_ROW, other: NONE, own: NONE))
        self.any = any
        value
    }

    // Whether a parameter with a value is named between the first and the last token of a node.
    fn names_value(inout self, s: Sources, file: File, row: RowId, node: Node, start: u32) -> bool {
        for i in start + node.first..start + node.last + 1 {
            let token = file.tokens.list[checked i.to_usize()]
            if token.kind != TokenKind.Ident { continue }
            let (of, number) = self.param_of(file, row, token.value)
            if of == NO_ROW { continue }
            let param = self.pool.param(of, number)
            // That of `comptime n: T` is not known while the signature is read.
            match self.type_of_values(s, self.pool.item(param)) {
                Ok(ty) => { if ty != NONE { return true } }
                Err(_) => return true,
            }
        }
        false
    }

    // The value of a `Later` whose arguments are all known.
    pub fn value_of_later(inout self, s: Sources, id: u32) -> Result[u32, Fail] {
        match self.early.laters.get(id) {
            Some(value) => return Ok(value),
            None => {}
        }
        let item = self.pool.item(id)
        let node = self.pool.item(self.pool.list(item)[checked 0]).b
        let want = self.pool.list(item)[checked 1]
        let by = self.args_of_later(s, id)
        let place = Place(row: item.row(), module: by.module, part: self.spot(s, item.row()).part, is_shown: true, is_form: false)
        let (before, any) = (self.by, self.any)
        self.by = Some(by)
        self.any = NONE
        let made = self.run_later(s, place, node, if want == check_types.UNIT { NONE } else { want })
        self.by = before
        self.any = any
        let value = made?
        self.note_later(id, value)
        Ok(value)
    }

    fn run_later(inout self, s: Sources, at: Place, id: u32, want: u32) -> Result[u32, Fail] {
        let value = self.evaluate(s, at, id, want)?.1
        if want != check_types.USIZE { return Ok(value) }
        self.length_of(at, id, s.file(self.spot(s, at.row).which).tree.node(at.part, id), value, names.NO_NAME)
    }

    pub fn note_later(inout self, id: u32, value: u32) {
        let _ = self.early.laters.insert(id, value)
        self.early.new_laters.push((id, value))
    }

    fn args_of_later(inout self, s: Sources, id: u32) -> Subst {
        let item = self.pool.item(id)
        var args = List[u32].new()
        args.extend_from_slice(self.pool.list(item)[checked FIRST_ARG..])
        self.pool.start()
        for arg in args { self.pool.push(arg) }
        let of = self.pool.end(Kind.FnItem, item.a)
        self.by_item(s, of)
    }

    // The type with a `Sum` for each `Later`. It fails if one of them does something else than to calculate.
    pub fn summed(inout self, s: Sources, ty: u32) -> Result[u32, Fail] {
        if !self.has_param(ty) { return Ok(ty) }
        let item = self.pool.item(ty)
        if check_types.is_param(item.kind) { return Ok(ty) }
        if item.kind == Kind.Later {
            let at = self.spot(s, item.row())
            let by = self.args_of_later(s, ty)
            let place = Place(row: item.row(), module: by.module, part: at.part, is_shown: false, is_form: false)
            return self.sum(s, s.file(at.which), place, self.pool.item(self.pool.list(item)[checked 0]).b, by)
        }
        if check_types.has_type(item.kind) {
            let a = self.summed(s, item.a)?
            if item.kind != Kind.Array && item.kind != Kind.Simd && item.kind != Kind.Mask { return Ok(self.pool.of_type(item.kind, a)) }
            let b = self.summed(s, item.b)?
            return Ok(self.pool.sized(item.kind, a, b))
        }
        var parts = List[u32].new()
        for i in 0..self.pool.list(item).len() { parts.push(self.summed(s, self.pool.list(item)[checked i])?) }
        self.pool.start()
        for part in parts { self.pool.push(part) }
        Ok(self.pool.end(item.kind, item.a))
    }

    fn sum(inout self, s: Sources, file: File, at: Place, id: u32, by: Subst) -> Result[u32, Fail] {
        let node = file.tree.node(at.part, id)
        if !self.names_value(s, file, at.row, node, at.part.token) { return Ok(self.evaluate(s, at, id, check_types.USIZE)?.1) }
        if node.kind == NodeKind.Name {
            let (row, number) = self.param_of(file, at.row, node.a)
            let param = self.pool.param(row, number)
            return self.put(s, param, by)
        }
        let op = match sign_of(node.kind) {
            Some(op) => op.0,
            None => return Err(Fail.Reported),
        }
        let a = self.sum(s, file, at, node.a, by)?
        let b = self.sum(s, file, at, node.b, by)?
        self.pool.start()
        self.pool.push(a)
        self.pool.push(b)
        Ok(self.pool.end(Kind.Sum, op))
    }

    // As it is written.
    pub fn push_later(self, s: Sources, ty: u32, all: Names, inout buf: String) {
        let item = self.pool.item(ty)
        let at = self.spot(s, item.row())
        let node = s.file(at.which).tree.node(at.part, self.pool.item(self.pool.list(item)[checked 0]).b)
        let span = s.file(at.which).span(at.part, node.first, node.last, all)
        buf.push_str(s.file(at.which).src.as_str()[checked span.start.to_usize()..span.end.to_usize()])
    }
}

// The number of an operation with two sides, and how it is written.
fn sign_of(kind: NodeKind) -> Option[(u32, Str)] {
    match kind {
        NodeKind.Add => Some((0, "+")),
        NodeKind.Sub => Some((1, "-")),
        NodeKind.Mul => Some((2, "*")),
        NodeKind.Div => Some((3, "/")),
        NodeKind.Rem => Some((4, "%")),
        NodeKind.BitAnd => Some((5, "&")),
        NodeKind.BitOr => Some((6, "|")),
        NodeKind.BitXor => Some((7, "^")),
        NodeKind.Shl => Some((8, "<<")),
        NodeKind.Shr => Some((9, ">>")),
        _ => None,
    }
}

pub fn sign(op: u32) -> Str {
    for kind in [NodeKind.Add, NodeKind.Sub, NodeKind.Mul, NodeKind.Div, NodeKind.Rem, NodeKind.BitAnd, NodeKind.BitOr, NodeKind.BitXor, NodeKind.Shl, NodeKind.Shr][..] {
        match sign_of(kind) { Some(found) => if found.0 == op { return found.1 }, None => {} }
    }
    ""
}
