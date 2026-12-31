// Looks for right programs that the compiler refuses: it changes programs that are accepted in their shape and not in what they mean, and checks
// each one again. (Metamorphic testing, as EMI does it for wrong code; here the relation is "still accepted".)
//
//     ksc build compiler/reshape.ks -o reshape.exe
//     reshape.exe [--only=KIND] [--every=N] FILES..       in the folder of the repository. `--every=7` takes each seventh change
//
// A line for each refusal: the file and line, the kind of change, the error, and the statement as it was. Not each one is a mistake of the compiler: the
// new shape can break a rule of SPEC that the old one kept. So they have to be read, by their causes.
//
// The kinds: `name` gives a subexpression a name in front of its statement, `inline` puts the value of a variable where it is used, `extract` moves a block
// into a function, `swap` turns two statements around that share nothing that changes, `match` writes `if` as `match`, `not` turns an `if` around,
// `flip` writes `b > a` for `a < b`, `block` puts braces around a statement, `loop` writes `while` as `loop` with a `break`.

use base.ids
use base.ids.FileId
use base.ids.RowId
use base.names
use base.names.Names
use check.heads.Heads
use check.heads.Sources
use check.hir.Body
use check.hir.Op
use check.program
use check.decls.STD
use check.hidden
use check.types
use check.types.Kind
use finish.middle.Middle
use mir.program.Program
use parse.files.File
use parse.loader
use parse.std_files
use parse.tree
use parse.tree.INNER
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

type Change {
    kind: String,
    // The start of the statement, for the message.
    at: usize,
    // Any of these is good enough: with `move` and without, for example.
    texts: List[String],
}

// A node of a function. What is in an f-string has the place of the whole f-string.
@derive(Copy)
type Seen {
    id: u32,
    kind: NodeKind,
    first: u32,
    last: u32,
    is_inner: bool,
}

impl Seen {
    fn has(self, other: Seen) -> bool { self.first <= other.first && other.last <= self.last }
}

// What the checked body says about a place.
@derive(Copy)
type Fact {
    op: Op,
    first: u32,
    last: u32,
    ty: u32,
    // The local at the start of the place that it changes or moves, or `NONE`.
    root: u32,
}

type Function {
    row: RowId,
    module: u32,
    part: Part,
    decl: tree.Node,
    nodes: List[Seen],
    facts: List[Fact],
}

fn outer(file: File, part: Part, token: u32) -> u32 { file.outer(part, token).0 }

fn root_of(body: Body, id: u32) -> u32 {
    var at = id
    loop {
        let node = body.node(at)
        match node.op {
            Op.Local => return node.a,
            Op.Field => { at = node.a }
            Op.Index => { at = node.a }
            Op.Slice => { at = node.a }
            Op.Deref => { at = node.a }
            Op.Checked => { at = node.a }
            _ => return NONE,
        }
    }
}

fn is_assign(op: Op) -> bool {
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

fn add_facts(body: Body, file: File, part: Part, inout facts: List[Fact]) {
    for i in 0..body.nodes.len() {
        let node = body.nodes[i]
        let changes = node.op == Op.Inout || node.op == Op.Move || is_assign(node.op)
        facts.push(Fact(op: node.op, first: outer(file, part, node.first), last: outer(file, part, node.last), ty: node.ty, root: if changes { root_of(body, node.a) } else { NONE }))
    }
    for kernel in body.kernels { add_facts(kernel, file, part, &facts) }
}

// Leaves the statement or loop that it is in, or has a rule of its own about where it stands.
fn leaves(kind: NodeKind) -> bool {
    match kind {
        NodeKind.Return => true,
        NodeKind.Break => true,
        NodeKind.Continue => true,
        NodeKind.Try => true,
        NodeKind.Defer => true,
        NodeKind.ErrDefer => true,
        _ => false,
    }
}

fn runs_elsewhere(kind: NodeKind) -> bool {
    match kind {
        NodeKind.Closure => true,
        NodeKind.ParFor => true,
        NodeKind.VectorFor => true,
        NodeKind.TaskGroup => true,
        NodeKind.Region => true,
        NodeKind.Unsafe => true,
        NodeKind.Relaxed => true,
        NodeKind.Comptime => true,
        NodeKind.CancelShield => true,
        _ => false,
    }
}

fn can_name(kind: NodeKind) -> bool {
    match kind {
        NodeKind.Int => true,
        NodeKind.Float => true,
        NodeKind.Str => true,
        NodeKind.Char => true,
        NodeKind.Array => true,
        NodeKind.Tuple => true,
        NodeKind.StructLit => true,
        NodeKind.Slice => true,
        NodeKind.Call => true,
        NodeKind.CallValue => true,
        NodeKind.MethodCall => true,
        NodeKind.Neg => true,
        NodeKind.Not => true,
        NodeKind.Add => true,
        NodeKind.Sub => true,
        NodeKind.Mul => true,
        NodeKind.Div => true,
        NodeKind.Rem => true,
        NodeKind.BitAnd => true,
        NodeKind.BitOr => true,
        NodeKind.BitXor => true,
        NodeKind.Shl => true,
        NodeKind.Shr => true,
        NodeKind.EqualTo => true,
        NodeKind.NotEqual => true,
        NodeKind.Less => true,
        NodeKind.LessEq => true,
        NodeKind.Greater => true,
        NodeKind.GreaterEq => true,
        NodeKind.And => true,
        NodeKind.Or => true,
        NodeKind.If => true,
        NodeKind.Match => true,
        _ => false,
    }
}

fn flipped(kind: NodeKind) -> Str {
    match kind {
        NodeKind.Less => ">",
        NodeKind.LessEq => ">=",
        NodeKind.Greater => "<",
        NodeKind.GreaterEq => "<=",
        NodeKind.EqualTo => "==",
        NodeKind.NotEqual => "!=",
        _ => "",
    }
}

// Makes the changes of one file.
type Maker {
    h: Heads,
    s: Sources,
    all: Names,
    which: FileId,
    made: List[Change],
}

impl Maker {
    fn span(self, f: Function, first: u32, last: u32) -> (usize, usize) {
        let at = self.s.file(self.which).span(f.part, first, last, self.all)
        (at.start.to_usize(), at.end.to_usize())
    }

    fn src(self) -> Str { self.s.file(self.which).src.as_str() }

    fn text(self, f: Function, of: Seen) -> Str {
        let (from, to) = self.span(f, of.first, of.last)
        self.src()[checked from..to]
    }

    fn node(self, f: Function, id: u32) -> tree.Node { self.s.file(self.which).tree.node(f.part, id) }

    fn number(self, f: Function, at: u32) -> u32 { self.s.file(self.which).tree.number(f.part, at) }

    fn seen(self, f: Function, id: u32) -> Seen { f.nodes[checked id.to_usize()] }

    // Whether the text stands for itself: parentheses around the start of an expression are not in its place.
    fn is_whole(self, f: Function, of: Seen) -> bool {
        var depth = 0
        for byte in self.text(f, of).as_bytes() {
            if byte == 40u8 || byte == 91u8 || byte == 123u8 { depth += 1 }
            if byte == 41u8 || byte == 93u8 || byte == 125u8 { depth -= 1 }
            if depth < 0 { return false }
        }
        depth == 0
    }

    // `edits` are places and what comes there, from the first to the last.
    fn edited(self, edits: List[(usize, usize, String)]) -> String {
        var made = String.new()
        var at = 0usize
        for edit in edits {
            made.push_str(self.src()[checked at..edit.0])
            made.push_str(edit.2.as_str())
            at = edit.1
        }
        made.push_str(self.src()[checked at..])
        made
    }

    fn add(inout self, kind: Str, at: usize, move text: String) {
        var texts = List[String].new()
        texts.push(move text)
        self.made.push(Change(kind: kind.to_string(), at: at, texts: texts))
    }

    fn has_effect(self, f: Function, first: u32, last: u32) -> bool {
        f.facts.iter().any(fn(of) => of.first >= first && of.last <= last && (of.op == Op.Inout || of.op == Op.Move || is_assign(of.op))) ||
            f.nodes.iter().any(fn(of) => of.first >= first && of.last <= last && (leaves(of.kind) || of.kind == NodeKind.Move || of.kind == NodeKind.MoveArg || of.kind == NodeKind.InoutArg || of.kind == NodeKind.Closure))
    }

    // The types that an expression can have, as they are written: what a `for` goes over has the place of its elements too.
    fn types_of(self, f: Function, of: Seen) -> List[String] {
        var all = List[String].new()
        for fact in f.facts {
            if fact.first != of.first || fact.last != of.last { continue }
            if fact.op == Op.Inout || fact.op == Op.CallPlace || fact.op == Op.Deref { return List.new() }
            if fact.op == Op.Checked || fact.op == Op.Block || fact.op == Op.HoldLen || fact.op == Op.HoldElements || fact.op == Op.HoldOthers { continue }
            match self.written(f, fact.ty) {
                Some(ty) => if !all.contains(ty) { all.push(move ty) },
                // The one of an iterator, and its length has another one.
                None => return List.new(),
            }
        }
        all
    }

    fn written(self, f: Function, ty: u32) -> Option[String] {
        let kind = self.h.pool.item(ty).kind
        if ty == types.UNIT || ty == types.NEVER || kind == Kind.LetPlace || kind == Kind.InoutPlace || kind == Kind.Lent || !self.h.can_write_type(self.s, ty, f.row) { return None }
        var text = String.new()
        self.h.push_type(ty, f.row, self.s, self.all, &text)
        // `Option[let T]` cannot be written, nor the type of a closure or function.
        if text.as_str().contains("let ") || text.as_str().contains("#") { None } else { Some(text) }
    }

    // Where a statement starts, with the parentheses in front of its first token.
    fn start_of(self, f: Function, of: Seen) -> usize {
        var (start, _) = self.span(f, of.first, of.first)
        var at = start
        let bytes = self.src().as_bytes()
        while at > 0 && (bytes[checked at - 1] == 32u8 || bytes[checked at - 1] == 40u8) {
            at -= 1
            if bytes[checked at] == 40u8 { start = at }
        }
        start
    }

    // The statements of a block.
    fn statements(self, f: Function, id: u32) -> List[u32] {
        let node = self.node(f, id)
        var all = List[u32].new()
        for k in 0..node.b { all.push(self.number(f, node.a + k)) }
        all
    }

    // Whether something in the statement is run before `of`, more than once, or not always, or is a place of its own.
    fn is_first(self, f: Function, statement: Seen, of: Seen) -> bool {
        if statement.kind == NodeKind.While || runs_elsewhere(statement.kind) || statement.kind == NodeKind.Defer || statement.kind == NodeKind.ErrDefer || statement.kind == NodeKind.Loop { return false }
        for other in f.nodes {
            if !statement.has(other) { continue }
            match other.kind {
                NodeKind.Block => if other.has(of) { return false },
                NodeKind.ValueBlock => if other.has(of) { return false },
                NodeKind.Closure => if other.has(of) { return false },
                NodeKind.Arm => if other.has(of) { return false },
                NodeKind.And => if self.seen(f, self.node(f, other.id).b).has(of) { return false },
                NodeKind.Or => if self.seen(f, self.node(f, other.id).b).has(of) { return false },
                NodeKind.If => {
                    let rest = self.number(f, self.node(f, other.id).b + 1)
                    if rest != NONE && self.seen(f, rest).has(of) { return false }
                }
                _ => {}
            }
        }
        !f.facts.iter().any(fn(fact) => fact.first >= statement.first && fact.last < of.first && (fact.op == Op.Inout || fact.op == Op.Move || fact.op == Op.Checked))
    }

    fn name_parts(inout self, f: Function, statement: Seen) {
        let start = self.start_of(f, statement)
        for i in 0..f.nodes.len() {
            let of = f.nodes[i]
            if of.is_inner || !can_name(of.kind) || !statement.has(of) || (of.id == statement.id) || !self.is_first(f, statement, of) { continue }
            if self.has_effect(f, of.first, of.last) || !self.is_whole(f, of) { continue }
            // The receiver of a method that changes it, a place that is assigned to.
            if f.facts.iter().any(fn(fact) => fact.op == Op.Inout && fact.first <= of.first && of.last <= fact.last && fact.first == of.first) { continue }
            // The least number has its sign with it.
            if f.nodes.iter().any(fn(other) => other.kind == NodeKind.Neg && self.node(f, other.id).a == of.id) { continue }
            // A view of a value without a name lives as long as its statement.
            if of.kind == NodeKind.Slice { continue }
            let (from, to) = self.span(f, of.first, of.last)
            var texts = List[String].new()
            for ty in self.types_of(f, of).into_iter() {
                for name in ["named_1", "move named_1"][..] {
                    var edits = List[(usize, usize, String)].new()
                    // In `( )`, a new line does not end a statement.
                    edits.push((start, start, f"let named_1: {ty} = ({self.text(f, of)})\n".to_string()))
                    edits.push((from, to, name.to_string()))
                    texts.push(self.edited(edits))
                }
            }
            if texts.is_empty() { continue }
            self.made.push(Change(kind: "name".to_string(), at: start, texts: texts))
        }
    }

    fn inline(inout self, f: Function, statement: Seen, next: Seen) {
        let node = self.node(f, statement.id)
        if statement.kind != NodeKind.Let { return }
        let value = self.seen(f, node.b)
        if self.has_effect(f, value.first, value.last) || !self.is_whole(f, value) { return }
        var used = List[Seen].new()
        for of in f.nodes { if of.kind == NodeKind.Name && self.node(f, of.id).a == node.a { used.push(move of) } }
        if used.len() != 1 { return }
        let at = used[0]
        if at.is_inner || !next.has(at) || !self.is_first(f, next, at) { return }
        // `Point(x: x)` can have the name of a field. `&x` needs a place.
        for of in f.nodes { if of.has(at) && (of.kind == NodeKind.InoutArg || of.kind == NodeKind.Move || of.kind == NodeKind.MoveArg) { return } }
        let (start, _) = self.span(f, statement.first, statement.first)
        let (behind, _) = self.span(f, next.first, next.first)
        let (from, to) = self.span(f, at.first, at.last)
        var edits = List[(usize, usize, String)].new()
        edits.push((start, behind, String.new()))
        edits.push((from, to, f"({self.text(f, value)})".to_string()))
        let text = self.edited(edits)
        self.add("inline", start, move text)
    }

    // The names in a range.
    fn names_in(self, f: Function, of: Seen) -> List[u32] {
        var all = List[u32].new()
        for other in f.nodes {
            if !of.has(other) { continue }
            let name = self.node(f, other.id).a
            match other.kind {
                NodeKind.Name => if !all.contains(name) { all.push(name) },
                NodeKind.Let => all.push(name),
                NodeKind.Var => all.push(name),
                NodeKind.TypedLet => all.push(name),
                NodeKind.TypedVar => all.push(name),
                NodeKind.Call => all.push(name),
                _ => {}
            }
        }
        all
    }

    fn can_swap(self, f: Function, of: Seen) -> bool {
        let is_kind = match of.kind {
            NodeKind.Let => true,
            NodeKind.Var => true,
            NodeKind.TypedLet => true,
            NodeKind.TypedVar => true,
            NodeKind.Assign => true,
            NodeKind.AddAssign => true,
            NodeKind.SubAssign => true,
            NodeKind.MulAssign => true,
            _ => false,
        }
        // What is checked when it runs is known to be right from then on.
        is_kind && !f.nodes.iter().any(fn(other) => of.has(other) && (leaves(other.kind) || runs_elsewhere(other.kind) || other.kind == NodeKind.Checked)) && self.is_whole(f, of)
    }

    fn swapped(inout self, f: Function, one: Seen, two: Seen) {
        if !self.can_swap(f, one) || !self.can_swap(f, two) { return }
        let (a, b) = (self.names_in(f, one), self.names_in(f, two))
        if a.iter().any(fn(name) => b.contains(name)) && (self.has_effect(f, one.first, one.last) || self.has_effect(f, two.first, two.last)) { return }
        // The second one uses what the first one declares, or has the same name for something else.
        let kinds = [one, two]
        for i in 0..2usize {
            let of = kinds[i]
            let name = self.node(f, of.id).a
            let is_new = of.kind == NodeKind.Let || of.kind == NodeKind.Var || of.kind == NodeKind.TypedLet || of.kind == NodeKind.TypedVar
            if is_new && (if i == 0 { b.contains(name) } else { a.contains(name) }) { return }
        }
        let (from, to) = self.span(f, one.first, one.last)
        let (start, end) = self.span(f, two.first, two.last)
        var edits = List[(usize, usize, String)].new()
        edits.push((from, to, self.text(f, two).to_string()))
        edits.push((start, end, self.text(f, one).to_string()))
        let text = self.edited(edits)
        self.add("swap", from, move text)
    }

    fn ifs(inout self, f: Function) {
        for i in 0..f.nodes.len() {
            let of = f.nodes[i]
            if of.is_inner { continue }
            let node = self.node(f, of.id)
            if of.kind == NodeKind.If {
                let (condition, block) = (self.seen(f, node.a), self.seen(f, self.number(f, node.b)))
                let rest = self.number(f, node.b + 1)
                let (from, to) = self.span(f, of.first, of.last)
                // With its parentheses.
                let when = self.src()[checked self.span(f, of.first, of.first).1..self.span(f, block.first, block.first).0].trim().to_string()
                let other = if rest == NONE { "{}".to_string() } else { self.text(f, self.seen(f, rest)).to_string() }
                let then = self.text(f, block).to_string()
                var edits = List[(usize, usize, String)].new()
                edits.push((from, to, f"match {when} {{ true => {then}, false => {other} }}".to_string()))
                // Behind an `else` there has to be an `if` or a block.
                let is_else = f.nodes.iter().any(fn(other) => other.kind == NodeKind.If && self.number(f, self.node(f, other.id).b + 1) == of.id)
                if is_else {
                    edits.insert(0, (from, from, "{ ".to_string()))
                    edits.push((to, to, " }".to_string()))
                }
                let text = self.edited(edits)
                self.add("match", from, move text)
                if rest != NONE {
                    let inside = if self.seen(f, rest).kind == NodeKind.If { f"{{ {other} }}".to_string() } else { other.clone() }
                    var turned = List[(usize, usize, String)].new()
                    turned.push((from, to, f"if !({when}) {inside} else {then}".to_string()))
                    let text = self.edited(turned)
                    self.add("not", from, move text)
                }
                let _ = condition
            }
            if of.kind == NodeKind.While {
                let block = self.seen(f, node.b)
                let (from, to) = self.span(f, of.first, of.last)
                let when = self.src()[checked self.span(f, of.first, of.first).1..self.span(f, block.first, block.first).0].trim().to_string()
                if when.as_str() == "true" { continue }
                var edits = List[(usize, usize, String)].new()
                edits.push((from, to, f"loop {{\nif !({when}) {{ break }}\n{self.text(f, block)[checked 1..]}".to_string()))
                let text = self.edited(edits)
                self.add("loop", from, move text)
            }
            let sign = flipped(of.kind)
            if !sign.is_empty() && !self.has_effect(f, of.first, of.last) && self.is_whole(f, of) {
                let (left, right) = (self.seen(f, node.a), self.seen(f, node.b))
                if !self.is_whole(f, left) || !self.is_whole(f, right) { continue }
                let (from, to) = self.span(f, of.first, of.last)
                var edits = List[(usize, usize, String)].new()
                edits.push((from, to, f"({self.text(f, right)}) {sign} ({self.text(f, left)})".to_string()))
                let text = self.edited(edits)
                self.add("flip", from, move text)
            }
        }
    }

    fn braces(inout self, f: Function, of: Seen, is_last: bool) {
        match of.kind {
            NodeKind.Let => return,
            NodeKind.Var => return,
            NodeKind.TypedLet => return,
            NodeKind.TypedVar => return,
            NodeKind.TupleLet => return,
            NodeKind.TupleVar => return,
            NodeKind.Defer => return,
            NodeKind.ErrDefer => return,
            _ => {}
        }
        if !self.is_whole(f, of) || of.kind == NodeKind.Block || of.kind == NodeKind.ValueBlock { return }
        let (from, to) = self.span(f, of.first, of.last)
        // At the end of a function that gives a place, braces make a value of it.
        if is_last && self.number(f, f.decl.b) & (tree.LET_PLACE | tree.INOUT_PLACE) != 0 { return }
        var edits = List[(usize, usize, String)].new()
        edits.push((from, to, f"{{ {self.text(f, of)} }}".to_string()))
        let text = self.edited(edits)
        self.add("block", from, move text)
    }

    // The body of a loop or `if` as a function of its own.
    fn extract(inout self, f: Function, body: Body, of: Seen) {
        if of.is_inner || of.first == of.last { return }
        if f.nodes.iter().any(fn(other) => of.has(other) && (leaves(other.kind) || runs_elsewhere(other.kind) || other.kind == NodeKind.SelfParam)) { return }
        if self.s.file(self.which).tree.generics(f.part, f.decl).1 != 0 || self.number(f, f.decl.b) & tree.UNSAFE != 0 { return }
        if f.nodes.iter().any(fn(other) => runs_elsewhere(other.kind) && other.has(of)) { return }
        let inside = self.text(f, of).to_string()
        var declared = List[u32].new()
        for other in f.nodes {
            if !of.has(other) { continue }
            let node = self.node(f, other.id)
            match other.kind {
                NodeKind.Let => declared.push(node.a),
                NodeKind.Var => declared.push(node.a),
                NodeKind.TypedLet => declared.push(node.a),
                NodeKind.TypedVar => declared.push(node.a),
                NodeKind.NamePattern => declared.push(node.a),
                NodeKind.ForRange => declared.push(self.number(f, node.b)),
                NodeKind.ForEach => { for k in 0..self.number(f, node.b + 2) { declared.push(self.number(f, node.b + 3 + k)) } }
                NodeKind.TupleLet => { for k in 0..self.number(f, node.b + 1) { declared.push(self.number(f, node.b + 2 + k)) } }
                NodeKind.TupleVar => { for k in 0..self.number(f, node.b + 1) { declared.push(self.number(f, node.b + 2 + k)) } }
                _ => {}
            }
        }
        var (params, args) = (String.new(), String.new())
        for name in self.names_in(f, of).into_iter() {
            var (found, count) = (0u32, 0)
            for (i, local) in body.locals.iter().enumerate() {
                if local.name == name {
                    found = i.wrapping_to_u32()
                    count += 1
                }
            }
            if count == 0 { continue }
            if declared.contains(name) {
                if count > 1 { return }
                continue
            }
            let text = self.all.name(name)
            if count > 1 || text == "self" { return }
            let local = body.locals[checked found.to_usize()]
            let kind = self.h.pool.item(local.ty).kind
            if kind != Kind.Fixed && kind != Kind.Declared && kind != Kind.Slice && kind != Kind.Array && kind != Kind.Tuple { return }
            let ty = match self.written(f, local.ty) {
                Some(ty) => ty,
                None => return,
            }
            var (is_changed, is_moved) = (false, false)
            for fact in f.facts {
                if fact.first < of.first || fact.last > of.last || fact.root != found { continue }
                if fact.op == Op.Move { is_moved = true } else { is_changed = true }
            }
            if is_changed && is_moved { return }
            if !params.is_empty() {
                params.push_str(", ")
                args.push_str(", ")
            }
            params.push_str(if is_changed { "inout " } else if is_moved { "move " } else { "" })
            args.push_str(if is_changed { "&" } else if is_moved { "move " } else { "" })
            params.write_format(f"{text}: {ty}")
            args.push_str(text)
        }
        let result = if of.kind == NodeKind.ValueBlock {
            var ty = NONE
            for fact in f.facts { if fact.op == Op.Block && fact.first == of.first && fact.last == of.last { ty = fact.ty } }
            if ty == NONE { return }
            if ty == types.UNIT { String.new() } else {
                match self.written(f, ty) {
                    Some(ty) => f" -> {ty}".to_string(),
                    None => return,
                }
            }
        } else { String.new() }
        let (from, to) = self.span(f, of.first, of.last)
        var edits = List[(usize, usize, String)].new()
        edits.push((from, to, f"{{ extracted_1({args}) }}".to_string()))
        edits.push((self.src().byte_len(), self.src().byte_len(), f"\nfn extracted_1({params}){result} {inside}\n".to_string()))
        let text = self.edited(edits)
        self.add("extract", from, move text)
    }

    fn function(inout self, row: RowId, body: Body) {
        let at = self.h.spot(self.s, row)
        var f = Function(row: row, module: 0, part: at.part, decl: at.decl, nodes: List.new(), facts: List.new())
        for id in 0..at.part.node_count {
            let node = self.s.file(at.which).tree.node(at.part, id)
            f.nodes.push(Seen(id: id, kind: node.kind, first: outer(self.s.file(at.which), at.part, node.first), last: outer(self.s.file(at.which), at.part, node.last), is_inner: node.first & INNER != 0))
        }
        add_facts(body, self.s.file(at.which), at.part, &f.facts)
        self.ifs(f)
        for i in 0..f.nodes.len() {
            let of = f.nodes[i]
            if (of.kind != NodeKind.Block && of.kind != NodeKind.ValueBlock) || of.is_inner { continue }
            let all = self.statements(f, of.id)
            for (k, id) in all.iter().enumerate() {
                let one = self.seen(f, id)
                self.name_parts(f, one)
                self.braces(f, one, k + 1 == all.len())
                if k + 1 < all.len() {
                    let next = self.seen(f, all[checked k + 1])
                    self.inline(f, one, next)
                    self.swapped(f, one, next)
                }
            }
            if of.id != self.number(f, f.decl.b + 3) { self.extract(f, body, of) }
        }
    }
}

type Outcome {
    // The first error, as `E0011 line 7: message`, or empty.
    error: String,
    checked: Option[Program],
    s: Sources,
}

fn check(io: BlockingIo, path: Str, changed: Map[String, String], move std: List[std_files.StdFile], inout all: Names) -> Outcome {
    var none = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
    var packages = List[loader.Package].new()
    let (loaded, _) = loader.load_with(io, path, move packages, List.new(), changed, &none, &all)
    let s = Sources(std: std, program: loaded)
    var error = String.new()
    for of in s.program.errors { if error.is_empty() { error = f"{of.report.code} loader: {of.report.message}".to_string() } }
    if !error.is_empty() { return Outcome(error: error, checked: None, s: s) }
    var checked_program = program.check_program(s, all)
    hidden.add(&checked_program.heads, &checked_program.bodies, s)
    var p = Program.of(move checked_program, s)
    var middle = Middle.new()
    middle.peels = false
    let reports = middle.run(&p, s, all)
    for of in reports {
        if !error.is_empty() { break }
        let src = if of.0 < s.program.modules.len() { s.program.modules[checked of.0].file.src.as_str() } else { "" }
        let start = of.1.span.start.to_usize()
        let line = if start <= src.byte_len() { src.as_bytes()[checked ..start].iter().filter(fn(b) => b == 10u8).count() + 1 } else { 0 }
        error = f"{of.1.code} line {line}: {of.1.message}".to_string()
    }
    Outcome(error: error, checked: Some(p), s: s)
}

// All changes of the functions of a program, for each of its files.
fn changes(move program: Program, move s: Sources, move all: Names, inout made: List[(usize, Change)]) -> (Sources, Names) {
    var checked = program.checked_program
    let bodies = checked.bodies
    let first = s.std.len()
    var maker = Maker(h: checked.heads, s: s, all: all, which: FileId(n: 0), made: List.new())
    for row in maker.h.decls.rows.ids() {
        let of = maker.h.decls.rows[checked row]
        let number = bodies.numbers[checked row]
        if of.kind != NodeKind.Fn || maker.h.decls.module(of) == STD || number == NONE { continue }
        maker.which = of.file
        if maker.s.program.modules[checked maker.which.index() - first].package != 0 { continue }
        maker.function(row, bodies.bodies[checked number.to_usize()])
        var found = List[Change].new()
        swap(&found, &maker.made)
        for change in found.into_iter() { made.push((maker.which.index() - first, move change)) }
    }
    (maker.s, maker.all)
}

fn line_of(src: Str, at: usize) -> (usize, String) {
    var (line, from) = (1usize, 0usize)
    for (i, byte) in src.as_bytes().iter().enumerate() {
        if i >= at { break }
        if byte == 10u8 {
            line += 1
            from = i + 1
        }
    }
    (line, src[checked from..].lines().next().unwrap_or("").trim().to_string())
}

fn main() {
    let io = BlockingIo.new()
    var all = Names.new()
    var std = std_files.load(io, "std", "windows", &all)
    var (only, every, number) = (String.new(), 1usize, 0usize)
    var shows = false
    var counts: Map[String, (i64, i64)] = Map.new()
    let args = io.args()
    for k in 1..args.len() {
        let arg = args[k].as_str()
        match arg.strip_prefix("--only=") {
            Some(kind) => {
                only = kind.to_string()
                continue
            }
            None => {}
        }
        match arg.strip_prefix("--every=") {
            Some(count) => {
                every = count.try_parse_usize().unwrap().max(1)
                continue
            }
            None => {}
        }
        // Also the text of the first change that is refused of each kind.
        if arg == "--show" {
            shows = true
            continue
        }
        let src = io.read_file(arg).unwrap().replaced("\r\n", "\n")
        var changed: Map[String, String] = Map.new()
        let _ = changed.insert(arg.to_string(), src.clone())
        let first = check(io, arg, changed, move std, &all)
        if !first.error.is_empty() {
            io.println(f"{arg}: not accepted: {first.error}")
            std = first.s.std
            continue
        }
        var made = List[(usize, Change)].new()
        let (s, known) = changes(first.checked.unwrap(), move first.s, move all, &made)
        all = known
        var texts = List[(String, String)].new()
        for m in s.program.modules { texts.push((m.path.clone(), m.file.src.clone())) }
        std = s.std
        for (module, change) in made {
            if !only.is_empty() && only != change.kind { continue }
            number += 1
            if number % every != 0 { continue }
            let (path, before) = (texts[checked module].0.as_str(), texts[checked module].1.as_str())
            var error = String.new()
            for text in change.texts[..] {
                var with_change = changed.clone()
                let _ = with_change.insert(path.to_string(), text.clone())
                let again = check(io, arg, with_change, move std, &all)
                std = again.s.std
                if error.is_empty() || again.error.is_empty() { error = again.error.clone() }
                if error.is_empty() { break }
            }
            // A function knows nothing of what its caller proved: SPEC wants a `requires` there. And a loop from `0` over what is an index only inside of
            // the block has another type.
            let is_rule = change.kind.as_str() == "extract" && (error.starts_with("E0046") || error.starts_with("E0048") || error.contains("expected `usize`, found `i64`"))
            let is_refused = !error.is_empty() && !is_rule
            let count = counts.get(change.kind).unwrap_or((0, 0))
            let _ = counts.insert(change.kind.clone(), (count.0 + 1, count.1 + (if is_refused { 1 } else { 0 })))
            if is_refused {
                let (line, statement) = line_of(before, change.at)
                io.println(f"{path}:{line}\t{change.kind}\t{error}\t{statement}")
                if shows { io.println(change.texts[checked 0].as_str()) }
            }
        }
    }
    for (kind, count) in counts.iter() { io.println(f"== {kind} {count.0} {count.1}") }
}
