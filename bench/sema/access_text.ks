// The access list of a function as the text of `crates/ks_sema/src/check/access_text.rs`, which says what it looks like.

use base.names.Names
use check.access
use check.access.Accesses
use check.access.Act
use check.access.Conv
use check.access.Step
use check.hir
use check.hir.Body
use check.moves
use check.moves.Left
use check.moves.Moved
use check.moves.Moves
use parse.files.File
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

type Writer {
    // The number of each start of a path and of each value in the text, plus 1.
    locals: List[u32],
    // The same for the locals that nothing uses, which have no path.
    unused: List[u32],
    vals: List[u32],
    count: (u32, u32),
    // The closure that each value belongs to, plus 1: only its own die at the end of a statement.
    owners: List[u32],
    owner: u32,
    left: List[Left],
    parts: List[Moved],
    buf: String,
}

pub fn push(all: Names, file: File, part: Part, made: Accesses, body: Body, move of_moves: Moves, inout buf: String) {
    var w = Writer(
        locals: List[u32].filled(made.paths.len(), 0), unused: List[u32].filled(body.locals.len() + made.hidden.len(), 0), vals: List[u32].filled(made.count.to_usize(), 0), count: (0, 0),
        owners: List[u32].filled(made.count.to_usize(), 0), owner: 0, left: move of_moves.left, parts: move of_moves.parts, buf: String.new(),
    )
    for i in 0..body.params {
        w.start(made, i)
        w.buf.push(' ')
    }
    let _ = w.entries(all, file, part, made, body, 0, made.entries.len())
    buf.push_str(w.buf.as_str())
}

impl Writer {
    fn start(inout self, made: Accesses, local: u32) {
        let at = if local.to_usize() < made.starts.len() { made.starts[checked local.to_usize()] } else { NONE }
        if at != NONE { return self.root(at) }
        if self.unused[checked local.to_usize()] == 0 {
            self.count.0 += 1
            self.unused[checked local.to_usize()] = self.count.0
        }
        self.buf.write_format(f"%{self.unused[checked local.to_usize()] - 1}")
    }

    fn root(inout self, at: u32) {
        if self.locals[checked at.to_usize()] == 0 {
            self.count.0 += 1
            self.locals[checked at.to_usize()] = self.count.0
        }
        self.buf.write_format(f"%{self.locals[checked at.to_usize()] - 1}")
    }

    fn val(inout self, id: u32) {
        if id == NONE { return self.buf.push('_') }
        if self.vals[checked id.to_usize()] == 0 {
            self.count.1 += 1
            self.vals[checked id.to_usize()] = self.count.1
            self.owners[checked id.to_usize()] = self.owner
        }
        self.buf.write_format(f"v{self.vals[checked id.to_usize()] - 1}")
    }

    fn made(inout self, id: u32) {
        if id == NONE { return }
        self.buf.push_str(" -> ")
        self.val(id)
    }

    fn at(inout self, all: Names, file: File, part: Part, body: Body, id: u32) {
        if id == NONE { return self.buf.push_str(" @0-0") }
        let decl = file.tree.declaration(part)
        if id == access.WHOLE && decl.kind != NodeKind.Fn {
            // A derived method is where its `@derive` is.
            return self.at(all, file, part, body, body.root())
        }
        if id == access.WHOLE {
            let span = file.span(part, decl.first, decl.last, all)
            return self.buf.write_format(f" @{span.start}-{span.end}")
        }
        let node = body.node(id)
        // The methods of tuples are written nowhere.
        if node.first == NONE { return self.buf.push_str(" @0-0") }
        let span = file.span(part, node.first, node.last, all)
        self.buf.write_format(f" @{span.start}-{span.end}")
    }

    fn path(inout self, all: Names, file: File, part: Part, made: Accesses, body: Body, id: u32) {
        if id == NONE { return self.buf.push('-') }
        let of = made.path(id)
        if of.depth > 0 { self.path(all, file, part, made, body, of.up) }
        match of.step {
            Step.Local => self.root(id),
            Step.Temp => self.val(of.number),
            Step.Field => self.buf.write_format(f".{of.number}"),
            Step.Any => self.buf.push_str("[]"),
            Step.Own => self.buf.push_str("[own]"),
            Step.Current => self.buf.write_format(f"[at {file.span(part, body.node(body.node(of.number).a).first, body.node(body.node(of.number).a).last, all).start}]"),
            Step.NotCurrent => self.buf.write_format(f"[not {file.span(part, body.node(body.node(of.number).a).first, body.node(body.node(of.number).a).last, all).start}]"),
            Step.Len => self.buf.push_str(".len"),
            Step.Deref => self.buf.push('*'),
            _ => {}
        }
    }

    // Those from `from` up to `to`.
    fn entries(inout self, all: Names, file: File, part: Part, made: Accesses, body: Body, from: usize, to: usize) {
        var at = from
        while at < to {
            let e = made.entries[checked at]
            at += 1
            match e.act {
                Act.Read => self.use_of("read ", all, file, part, made, body, e),
                Act.Modify => self.use_of("modify ", all, file, part, made, body, e),
                Act.Consume => self.use_of("consume ", all, file, part, made, body, e),
                Act.Borrow => {
                    self.buf.push_str("borrow ")
                    self.path(all, file, part, made, body, e.a)
                    self.made(e.b)
                }
                Act.BorrowMut => {
                    self.buf.push_str("borrow& ")
                    self.path(all, file, part, made, body, e.a)
                    self.made(e.b)
                }
                Act.Lend => {
                    self.buf.push_str("lend ")
                    self.path(all, file, part, made, body, e.a)
                    self.buf.push(' ')
                    self.val(e.b)
                }
                Act.Derive => {
                    self.buf.push_str("from")
                    for val in made.list(e.a) {
                        self.buf.push(' ')
                        self.val(val)
                    }
                    self.made(e.b)
                }
                Act.Bind => {
                    self.buf.push_str("bind ")
                    self.start(made, e.a)
                    self.buf.push(' ')
                    self.val(e.b)
                }
                Act.BindRef => {
                    self.buf.push_str("bind& ")
                    self.start(made, e.a)
                    self.buf.push(' ')
                    self.val(e.b)
                }
                Act.Store => {
                    self.buf.push_str("store ")
                    self.path(all, file, part, made, body, e.a)
                    self.buf.push(' ')
                    self.val(e.b)
                    self.gone(made, at - 1, e.a)
                }
                Act.ToBox => {
                    self.buf.push_str("to_box ")
                    self.val(e.a)
                    self.at(all, file, part, body, e.at)
                }
                Act.ToThread => {
                    self.buf.push_str("to_thread ")
                    self.val(e.a)
                    self.at(all, file, part, body, e.at)
                }
                Act.Closure => {
                    self.closure(all, file, part, made, body, e.a)
                    self.made(e.b)
                    self.at(all, file, part, body, e.at)
                    at = made.closures[checked e.a.to_usize()].end.to_usize() + 1
                }
                Act.EndClosure => {}
                Act.Call => {
                    let call = made.calls[checked e.a.to_usize()]
                    self.buf.push_str("call [")
                    for i in call.first..call.first + call.count {
                        let a = made.args[checked i.to_usize()]
                        self.buf.push_str(if a.conv == Conv.Inout { "inout " } else if a.conv == Conv.Move { "move " } else { "let " })
                        self.val(a.val)
                        self.buf.push(' ')
                        self.path(all, file, part, made, body, a.place)
                        self.buf.push(' ')
                        self.path(all, file, part, made, body, a.lend)
                        self.buf.push(' ')
                        if a.ptr == NONE { self.buf.push('-') } else { self.val(a.ptr) }
                        self.at(all, file, part, body, a.at)
                        self.buf.push_str("; ")
                    }
                    self.buf.push(']')
                    self.made(e.b)
                    self.at(all, file, part, body, e.at)
                }
                Act.ParFor => {
                    let call = made.calls[checked e.a.to_usize()]
                    self.buf.write_format(f"par_for {call.count}")
                    self.at(all, file, part, body, e.at)
                }
                Act.Spawn => {
                    self.buf.push_str("spawn ")
                    self.path(all, file, part, made, body, e.a)
                    self.buf.push(' ')
                    self.val(e.b)
                }
                Act.Inside => {
                    let of = made.insides[checked e.a.to_usize()]
                    self.buf.push_str("in_place ")
                    self.path(all, file, part, made, body, of.place)
                    self.buf.push(' ')
                    self.val(of.val)
                    self.buf.push(' ')
                    self.val(of.closure)
                    self.made(e.b)
                    self.at(all, file, part, body, e.at)
                }
                Act.Held => {
                    self.buf.push_str("held ")
                    self.val(e.a)
                    self.at(all, file, part, body, e.at)
                }
                Act.Drop => {
                    self.buf.push_str("drop ")
                    self.val(e.a)
                    self.at(all, file, part, body, e.at)
                }
                Act.Deferred => {
                    self.buf.push_str(if e.b != 0 { "errdefer {" } else { "defer {" })
                    self.entries(all, file, part, made, body, at, e.a.to_usize() - 1)
                    self.buf.push('}')
                    at = e.a.to_usize()
                }
                Act.EndDeferred => {}
                Act.Registered => {
                    at = e.a.to_usize()
                    continue
                }
                Act.EndRegistered => {}
                Act.Never => continue,
                Act.Target => continue,
                Act.Stmt => continue,
                Act.Block => continue,
                Act.Succeeds => self.buf.push_str("succeeds"),
                Act.Branch => {
                    self.buf.push_str("branch ")
                    while made.entries[checked at].act == Act.Arm {
                        let next = made.entries[checked at].a.to_usize()
                        self.buf.push('{')
                        self.entries(all, file, part, made, body, at + 1, next)
                        self.buf.push('}')
                        at = next
                    }
                    at = e.a.to_usize()
                }
                Act.Arm => {}
                Act.EndBranch => {}
                Act.Loop => {
                    self.buf.push_str("loop {")
                    self.entries(all, file, part, made, body, at, e.a.to_usize() - 1)
                    self.buf.push('}')
                    at = e.a.to_usize()
                }
                Act.EndLoop => {}
                Act.Break => self.buf.push_str("break"),
                Act.Continue => self.buf.push_str("continue"),
                Act.End => {
                    self.buf.push_str("end ")
                    self.start(made, e.a)
                    self.at(all, file, part, body, e.at)
                    if e.a.to_usize() < made.starts.len() && made.starts[checked e.a.to_usize()] != NONE { self.gone(made, at - 1, made.starts[checked e.a.to_usize()]) }
                }
                Act.EndTemps => { if !self.temps(e.a, e.b) { continue } }
                Act.Exit => {
                    self.buf.push_str("exit ")
                    self.val(e.a)
                    self.at(all, file, part, body, e.at)
                }
            }
            self.buf.push_str("; ")
        }
    }

    // The parts of `path` that are left out where it is dropped, or that all of it is, as a part of something that moved.
    fn gone(inout self, made: Accesses, entry: usize, path: u32) {
        var paths = List[u32].new()
        for of in self.left {
            if of.entry.to_usize() != entry { continue }
            for i in of.first..of.first + of.count { paths.push(self.parts[checked i.to_usize()].path) }
        }
        if paths.is_empty() { return }
        let depth = made.path(path).depth
        for p in paths {
            if made.path(p).depth <= depth {
                if depth > 0 { self.buf.push_str(" -") }
                return
            }
        }
        while !paths.is_empty() {
            var first = 0usize
            for i in 1..paths.len() { if moves.is_before(made, paths[checked i], paths[checked first]) { first = i } }
            if first >= paths.len() { return }
            let part = paths.remove(first)
            self.buf.push_str(" -")
            self.numbers(made, part, depth, true)
        }
    }

    fn numbers(inout self, made: Accesses, path: u32, depth: u32, is_last: bool) {
        let of = made.path(path)
        if of.depth > depth + 1 { self.numbers(made, of.up, depth, false) }
        self.buf.write_format(f"{of.number}")
        if !is_last { self.buf.push('.') }
    }

    fn temps(inout self, from: u32, keep: u32) -> bool {
        var dead = List[u32].new()
        for i in from.to_usize()..self.vals.len() { if self.vals[i] != 0 && self.owners[checked i] == self.owner { dead.push(self.vals[i] - 1) } }
        if dead.is_empty() { return false }
        dead.sort()
        self.buf.push_str("temps")
        for number in dead { self.buf.write_format(f" {number}") }
        if keep != NONE {
            self.buf.push_str(" keep ")
            self.val(keep)
        }
        true
    }

    fn use_of(inout self, name: Str, all: Names, file: File, part: Part, made: Accesses, body: Body, e: access.Entry) {
        self.buf.push_str(name)
        self.path(all, file, part, made, body, e.a)
        self.made(e.b)
        self.at(all, file, part, body, e.at)
    }

    fn closure(inout self, all: Names, file: File, part: Part, made: Accesses, body: Body, number: u32) {
        let of = made.closures[checked number.to_usize()]
        self.buf.push_str("closure [")
        for i in of.first..of.first + of.count {
            let c = made.captures[checked i.to_usize()]
            if c.is_own {
                self.buf.push_str("own ")
                self.val(c.val)
                self.buf.push(' ')
            } else {
                self.buf.push_str(if c.changes { "inout " } else { "let " })
            }
            self.path(all, file, part, made, body, c.path)
            self.buf.push_str("; ")
        }
        self.buf.push_str("] ")
        let outer = self.owner
        self.owner = number + 1
        for i in of.first..of.first + of.count {
            let c = made.captures[checked i.to_usize()]
            if !c.is_own { continue }
            self.start(made, c.local)
            self.buf.push(' ')
        }
        for i in 0..of.params {
            self.start(made, of.param + i)
            self.buf.push(' ')
        }
        self.buf.push('{')
        self.entries(all, file, part, made, body, of.start.to_usize(), of.end.to_usize())
        self.buf.push('}')
        self.owner = outer
    }
}
