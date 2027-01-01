// Slow ways that a faster one always replaces: a hint names the place, the faster way and the topic of `ksc doc`. It is no error.
//
// They are found in the checked bodies, so the types are known, and each rule leaves out what it is not sure of. A loop is where its tokens
// are: children know nothing of their parents, and a place in a loop is one between its tokens.

use base.errors.Span
use base.ids.NO_ROW
use base.names
use base.names.Names
use check.body.check_bodies.Bodies
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Body
use check.body.hir.Op
use check.borrow.loan_calls
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree.INNER
use parse.tree.PIECE
use parse.tree.Part
use parse.tree.NONE

@derive(Clone)
pub type Hint {
    // The number of the module.
    pub module: usize,
    pub span: Span,
    // The name of the rule.
    pub rule: String,
    pub message: String,
    pub faster: String,
    pub topic: String,
}

// What a function of std does, as far as the rules care.
@derive(Copy, Eq)
enum Does { Other, New, Grows, InsertsAt, RemovesAt, Looks, Gets, Puts, Copies, Views, Prints, ReadsLine, Sorts, Len }

comptime let KNOWN: Array[(Str, Str, Does), 36] = [
    ("List", "new", Does.New), ("String", "new", Does.New), ("Bytes", "new", Does.New), ("List", "with_capacity", Does.New), ("String", "with_capacity", Does.New), ("Bytes", "with_capacity", Does.New),
    ("List", "push", Does.Grows), ("List", "extend_from_slice", Does.Grows), ("String", "push_str", Does.Grows), ("String", "push", Does.Grows), ("Bytes", "push", Does.Grows),
    ("List", "insert", Does.InsertsAt), ("List", "remove", Does.RemovesAt), ("List", "len", Does.Len), ("Slice", "len", Does.Len),
    ("Map", "get", Does.Gets), ("Map", "contains_key", Does.Gets), ("Map", "get_str", Does.Gets), ("Map", "contains_key_str", Does.Gets), ("Map", "remove", Does.Looks), ("Set", "contains", Does.Looks), ("Set", "remove", Does.Looks), ("Map", "insert", Does.Puts),
    ("Str", "to_string", Does.Copies), ("String", "to_string", Does.Copies), ("Clone", "clone", Does.Copies), ("String", "from_str", Does.Copies), ("String", "as_str", Does.Views),
    ("Io", "print", Does.Prints), ("Io", "println", Does.Prints), ("Io", "eprint", Does.Prints), ("Io", "eprintln", Does.Prints),
    ("Io", "read_line", Does.ReadsLine), ("BlockingIo", "read_line", Does.ReadsLine), ("List", "sort_by", Does.Sorts), ("SliceMut", "sort_by", Does.Sorts),
]

// The rule that comes last: it is right more often than it matters.
pub comptime let LENGTH: Str = "known-length"
// The one that is not about speed: see `casing.file_hint`.
pub comptime let FILE_NAME: Str = "file-name"

// The tokens of something, without those in f-strings.
@derive(Copy, Eq)
type Range { first: u32, last: u32 }

impl Range {
    fn has(self, other: Range) -> bool { self.first <= other.first && other.last <= self.last }
}

@derive(Copy)
type LoopSeen {
    // What runs again and again.
    at: Range,
    id: u32,
    // It runs on several threads.
    is_parallel: bool,
}

@derive(Copy)
type CallSeen { id: u32, does: Does, at: Range }

// What is known of a body, or of the inside of a `par for` in one.
type Finder {
    // What each function does, by its row.
    does: List[Does],
    loops: List[LoopSeen],
    calls: List[CallSeen],
    // Blocks that end with a `break` or `return`: what is in them runs once.
    leaving: List[Range],
    // Where each local is declared, for those that are not parameters.
    declared: List[Range],
    hints: List[Hint],
}

// Where a body is.
@derive(Copy)
type Place { module: usize, part: Part }

fn range(body: Body, id: u32) -> Range {
    let node = body.node(id)
    Range(first: node.first, last: node.last)
}

// Without what only says how a value is given.
fn bare(body: Body, id: u32) -> u32 {
    var at = id
    loop {
        let node = body.node(at)
        if node.op != Op.Inout && node.op != Op.Move && node.op != Op.Deref && node.op != Op.Checked { return at }
        at = node.a
    }
}

// The local that a place starts at.
fn root(body: Body, id: u32) -> u32 {
    var node = body.node(bare(body, id))
    while node.op == Op.Field || node.op == Op.Index || node.op == Op.Deref { node = body.node(node.a) }
    if node.op == Op.Local { node.a } else { NONE }
}

fn args(body: Body, id: u32) -> Slice[u32] { body.list(body.node(id).b) }

// Whether nothing uses what a call gives.
fn is_dropped(body: Body, id: u32) -> bool {
    body.nodes.iter().any(fn(node) => node.op == Op.Let && node.b == id && body.locals[checked node.a.to_usize()].name == names.UNDERSCORE)
}

// The text without spaces around it and marks in front of it.
fn text(f: File, place: Place, all: Names, body: Body, id: u32) -> Str {
    let at = range(body, bare(body, id))
    let whole = f.text(place.part, at.first, at.last, all)
    match whole.strip_prefix("move ") {
        Some(rest) => rest,
        None => whole,
    }
}

// The hints for the program, in the order of the source.
pub fn find(h: Heads, of: Bodies, s: Sources, all: Names) -> List[Hint] {
    var w = Finder(does: List[Does].with_capacity(h.decls.rows.len()), loops: List.new(), calls: List.new(), leaving: List.new(), declared: List.new(), hints: List.new())
    for row in h.decls.rows.as_slice() {
        var does = Does.Other
        if h.decls.module(row) == STD && row.owner != NO_ROW {
            let (owner, name) = (all.name(h.decls.rows[checked row.owner].name), all.name(row.name))
            for known in KNOWN[..] { if known.1 == name && known.0 == owner { does = known.2 } }
        }
        w.does.push(move does)
    }
    for body in of.bodies {
        let row = h.decls.rows[checked body.row]
        // Nor for the files of other packages.
        if h.decls.module(row) == STD || h.decls.package(h.decls.module(row)) != 0 || of.numbers[checked body.row] == NONE { continue }
        let at = h.spot(s, body.row)
        let place = Place(module: at.which.index() - s.std.len(), part: at.part)
        w.loops.clear()
        w.look(h, body, s.file(at.which), place, all)
    }
    // Many lists have a length that is known, and most are short. The other rules must not get lost between them.
    w.hints.sort_by_key(fn(hint) => (hint.rule.as_str() == LENGTH, hint.module, hint.span.start))
    w.hints
}

impl Finder {
    fn look(inout self, h: Heads, body: Body, f: File, place: Place, all: Names) {
        self.calls.clear()
        self.leaving.clear()
        self.declared.clear()
        for _ in body.locals { self.declared.push(Range(first: NONE, last: 0)) }
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            let id = i.wrapping_to_u32()
            // Places in f-strings are in another order.
            if (node.first | node.last) & (INNER | PIECE) != 0 { continue }
            let at = Range(first: node.first, last: node.last)
            match node.op {
                Op.Let => self.declare(node.a, at),
                Op.Lend => self.declare(node.a, at),
                Op.Bind => self.declare(node.a, at),
                Op.For => self.loops.push(LoopSeen(at: range(body, node.a), id: id, is_parallel: false)),
                Op.Loop => self.loops.push(LoopSeen(at: range(body, node.a), id: id, is_parallel: false)),
                Op.VectorFor => self.loops.push(LoopSeen(at: range(body, node.a), id: id, is_parallel: true)),
                Op.While => self.loops.push(LoopSeen(at: at, id: id, is_parallel: false)),
                Op.Call => {
                    let does = self.does[checked h.pool.item(node.a).a.to_usize()]
                    if does != Does.Other { self.calls.push(CallSeen(id: id, does: does, at: at)) }
                }
                Op.Block => {
                    let count = body.number(node.a + 1)
                    let last = if body.number(node.a) != NONE { body.number(node.a) } else if count > 0 { body.number(node.a + 1 + count) } else { NONE }
                    if last != NONE {
                        let op = body.node(last).op
                        if op == Op.Break || op == Op.Return { self.leaving.push(move at) }
                    }
                }
                _ => {}
            }
        }
        for call in self.calls.clone().into_iter() { self.check_call(h, body, f, place, all, call) }
        for kernel in body.kernels {
            self.loops.clear()
            let id = kernel.root()
            self.loops.push(LoopSeen(at: range(kernel, id), id: NONE, is_parallel: true))
            self.look(h, kernel, f, place, all)
        }
    }

    fn declare(inout self, local: u32, at: Range) { self.declared[checked local.to_usize()] = at }

    // The innermost loop around a place that runs more than once. Loops inside others come first, except that of a `par for`.
    fn loop_around(self, at: Range) -> Option[LoopSeen] {
        var found: Option[LoopSeen] = None
        for of in self.loops {
            if !of.at.has(at) || of.at == at { continue }
            match found {
                Some(other) => if other.at.has(of.at) { found = Some(of) },
                None => { found = Some(of) }
            }
        }
        match found {
            Some(of) => if self.leaving.iter().any(fn(block) => of.at.has(block) && block.has(at)) { None } else { Some(of) },
            None => None,
        }
    }

    fn is_inside(self, local: u32, of: LoopSeen) -> bool {
        let at = self.declared[checked local.to_usize()]
        at.first != NONE && of.at.has(at)
    }

    fn is_same(self, f: File, place: Place, all: Names, body: Body, a: u32, b: u32) -> bool {
        let local = root(body, a)
        local != NONE && local == root(body, b) && text(f, place, all, body, a) == text(f, place, all, body, b)
    }

    fn say(inout self, f: File, place: Place, all: Names, at: Range, rule: Str, message: Str, faster: Str, topic: Str) {
        let span = f.span(place.part, at.first, at.last, all)
        self.hints.push(Hint(module: place.module, span: span, rule: rule.to_string(), message: message.to_string(), faster: faster.to_string(), topic: topic.to_string()))
    }

    fn check_call(inout self, h: Heads, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        match call.does {
            Does.New => {
                if !self.check_reuse(h, body, f, place, all, call) { self.check_length(h, body, f, place, all, call) }
            }
            Does.InsertsAt => self.check_front(body, f, place, all, call),
            Does.RemovesAt => {
                self.check_front(body, f, place, all, call)
                self.check_retain(body, f, place, all, call)
            }
            Does.Looks => self.check_key(h, body, f, place, all, call),
            Does.Gets => self.check_key(h, body, f, place, all, call),
            Does.Puts => self.check_update(h, body, f, place, all, call),
            Does.Views => self.check_view(h, body, f, place, all, call),
            Does.Prints => self.check_text(h, body, f, place, all, call),
            Does.Grows => self.check_text(h, body, f, place, all, call),
            Does.ReadsLine => self.check_lines(body, f, place, all, call),
            Does.Sorts => self.check_sort(body, f, place, all, call),
            _ => {}
        }
    }

    // `xs.remove(0)` and `xs.insert(0, x)` in a loop.
    fn check_front(inout self, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let given = args(body, call.id)
        let (list, index) = (given[checked 0], given[checked 1])
        let written = text(f, place, all, body, index)
        if body.node(bare(body, index)).op != Op.Int || (written != "0" && written != "0usize") { return }
        let around = match self.loop_around(call.at) {
            Some(of) => of,
            None => return,
        }
        let local = root(body, list)
        if local == NONE || self.is_inside(local, around) { return }
        let of = text(f, place, all, body, list)
        if call.does == Does.RemovesAt {
            self.say(f, place, all, call.at, "front-of-list", f"`{of}.remove(0)` in a loop moves all other elements each time".to_string().as_str(), "a `Deque` and `pop_front()`, or an index that goes up", "Deque")
        } else {
            self.say(f, place, all, call.at, "front-of-list", f"`{of}.insert(0, ..)` in a loop moves all other elements each time".to_string().as_str(), "a `Deque` and `push_front(..)`, or, if the loop does not read it, `push(..)` and one `reverse()` at the end", "Deque")
        }
    }

    // `while i < xs.len() { if .. { let _ = xs.remove(i) } else { i += 1 } }`
    fn check_retain(inout self, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let given = args(body, call.id)
        let (list, index) = (given[checked 0], root(body, given[checked 1]))
        let around = match self.loop_around(call.at) {
            Some(of) => of,
            None => return,
        }
        if index == NONE || around.id == NONE || body.node(around.id).op != Op.While { return }
        let condition = range(body, body.node(around.id).a)
        if !self.calls.iter().any(fn(other) => other.does == Does.Len && condition.has(other.at) && self.is_same(f, place, all, body, args(body, other.id)[checked 0], list)) { return }
        if self.calls.iter().any(fn(other) => other.id != call.id && around.at.has(other.at) && (other.does == Does.RemovesAt || other.does == Does.InsertsAt)) { return }
        // The test looks at one element and nothing else in the list: `xs[i]` is the only use of the index and of the list.
        let (from, to) = (root(body, list), around.at)
        var others = 0i64
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            if !to.has(Range(first: node.first, last: node.last)) { continue }
            if node.op == Op.Local && (node.a == index || node.a == from) { others += 1 }
            if node.op == Op.Index && root(body, node.b) == index && self.is_same(f, place, all, body, node.a, list) { others -= 2 }
            if node.op == Op.AddAssign && root(body, node.a) == index { others -= 1 }
        }
        // `i < xs.len()` and `xs.remove(i)`
        if others != 4 || body.node(body.node(around.id).a).op != Op.Less || !is_dropped(body, call.id) { return }
        // It starts at the first element, looks at all of them, and goes on by one exactly where it removes nothing.
        // Behind the loop, nothing asks for the index.
        if self.uses(body, index).iter().any(fn(id) => !around.at.has(range(body, id))) { return }
        var (is_first, is_either) = (false, false)
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            let at = Range(first: node.first, last: node.last)
            if node.op == Op.Let && node.a == index {
                let written = text(f, place, all, body, node.b)
                is_first = body.node(node.b).op == Op.Int && (written == "0" || written == "0usize")
            }
            if hir.is_assign(node.op) && root(body, node.a) == index {
                if node.op != Op.AddAssign || text(f, place, all, body, node.b) != "1" { return }
                for k in 0..body.nodes.len() {
                    let of = body.nodes[k]
                    if of.op != Op.If || !around.at.has(Range(first: of.first, last: of.last)) || body.number(of.b + 1) == NONE { continue }
                    let (then, other) = (range(body, body.number(of.b)), range(body, body.number(of.b + 1)))
                    if (then.has(call.at) && other.has(at)) || (then.has(at) && other.has(call.at)) { is_either = true }
                }
            }
            if around.at.has(at) && (node.op == Op.Break || node.op == Op.Return || node.op == Op.Continue || node.op == Op.Try) { return }
        }
        if !is_first || !is_either { return }
        let of = text(f, place, all, body, list)
        self.say(f, place, all, call.at, "remove-in-loop", f"each `{of}.remove(..)` moves all elements behind it".to_string().as_str(), f"`{of}.retain(fn(x) => ..)`, which moves each one once".to_string().as_str(), "List")
    }

    // The call that a value is, if it is one of std that does this.
    fn call_of(self, h: Heads, body: Body, id: u32, does: Does) -> bool {
        let node = body.node(id)
        node.op == Op.Call && self.does[checked h.pool.item(node.a).a.to_usize()] == does
    }

    // The nodes of a local, in the order of the lists.
    fn uses(self, body: Body, local: u32) -> List[u32] {
        var found = List[u32].new()
        for i in 0..body.nodes.len() { if body.nodes[i].op == Op.Local && body.nodes[i].a == local { found.push(i.wrapping_to_u32()) } }
        found
    }

    // The local that starts with the value of a call.
    fn started_by(self, body: Body, id: u32) -> u32 {
        for i in id.to_usize()..body.nodes.len() {
            let node = body.nodes[i]
            if node.op == Op.Let && node.b == id { return if body.locals[checked node.a.to_usize()].flags & hir.IS_VAR != 0 { node.a } else { NONE } }
        }
        NONE
    }

    // `var xs = List.new()`, and then a `for` that pushes one element each time.
    fn check_length(inout self, h: Heads, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        if !text(f, place, all, body, call.id).ends_with("new()") { return }
        let local = self.started_by(body, call.id)
        if local == NONE { return }
        let start = self.declared[checked local.to_usize()]
        // The first loop behind it, in the same block, without a use before it.
        for of in self.loops.clone().into_iter() {
            if of.id == NONE || body.node(of.id).op != Op.For { continue }
            let (whole, block) = (range(body, of.id), body.node(of.id).a)
            if whole.first < start.last || self.has_block_between(body, start, whole) { continue }
            if self.uses(body, local).iter().any(fn(id) => body.node(id).first < whole.first) { continue }
            var (pushes, is_known) = (0usize, true)
            for i in 0..body.nodes.len() {
                let node = body.nodes[i]
                if of.at.has(Range(first: node.first, last: node.last)) && (node.op == Op.Break || node.op == Op.Continue || node.op == Op.Return || node.op == Op.Try) { is_known = false }
            }
            let from = body.node(block).a
            for i in 0..body.number(from + 1) + 1 {
                let id = if i == 0 { body.number(from) } else { body.number(from + 1 + i) }
                if id != NONE && self.call_of(h, body, id, Does.Grows) && root(body, args(body, id)[checked 0]) == local && body.node(bare(body, args(body, id)[checked 0])).op == Op.Local && f.text(place.part, body.node(id).first, body.node(id).last, all).contains(".push(") { pushes += 1 }
            }
            let item = h.pool.item(body.locals[checked local.to_usize()].ty)
            if !is_known || pushes != 1 || item.row() != h.decls.std_item(names.LIST) { continue }
            let (first, end) = (body.number(body.node(of.id).b + 1), body.number(body.node(of.id).b + 2))
            let until = text(f, place, all, body, end)
            var count = String.new()
            if self.call_of(h, body, end, Does.Len) && !until.ends_with(")") { count.write_format(f"{until}.len()") } else { count.push_str(until) }
            // What the length is made of may come behind the list.
            var is_late = false
            for i in 0..body.nodes.len() {
                let node = body.nodes[i]
                if node.op != Op.Local || !range(body, of.id).has(Range(first: node.first, last: node.last)) || node.first > range(body, end).last { continue }
                let made = self.declared[checked node.a.to_usize()]
                if made.first != NONE && made.first > start.first { is_late = true }
            }
            let is_shown = !is_late && self.is_plain(h, body, f, place, all, start, whole, first, end) && body.node(end).ty == check_types.USIZE && !count.contains("\n") && count.byte_len() <= 60
            if !is_shown { count = "n".to_string() }
            let more = if is_shown { "" } else { ", where `n` is how often the loop runs, or 0" }
            let name = all.name(body.locals[checked local.to_usize()].name)
            self.say(f, place, all, call.at, LENGTH, f"`{name}` grows step by step to a length that is known here".to_string().as_str(), f"`List.with_capacity({count})`{more}".to_string().as_str(), "allocations")
            return
        }
    }

    // Whether the end of a range is the length and can stand where the list is made. A range from another start than 0 may be empty with an end
    // that is smaller, where a difference would wrap. A call may do more than give a number. And what is between the two could change the end, or
    // return before the loop for one that is too large.
    fn is_plain(self, h: Heads, body: Body, f: File, place: Place, all: Names, start: Range, whole: Range, first: u32, end: u32) -> bool {
        let from = body.node(first)
        let written = text(f, place, all, body, first)
        if from.op != Op.Value && (from.op != Op.Int || (written != "0" && written != "0usize")) { return false }
        let to = range(body, end)
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            let at = Range(first: node.first, last: node.last)
            let is_risky = hir.is_assign(node.op) || node.op == Op.Inout || node.op == Op.Block || node.op == Op.Return || node.op == Op.Break || node.op == Op.Continue || node.op == Op.Try || node.op == Op.CallBuiltin || node.op == Op.CallValue
            if is_risky && at.first > start.last && at.last < whole.first { return false }
            if to.has(at) && (node.op == Op.CallBuiltin || node.op == Op.CallValue || node.op == Op.Try || node.op == Op.Block || (node.op == Op.Call && !self.call_of(h, body, i.wrapping_to_u32(), Does.Len))) { return false }
        }
        true
    }

    // Whether a block has the second place in it and not the first one.
    fn has_block_between(self, body: Body, first: Range, second: Range) -> bool {
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            if node.op != Op.Block && node.op != Op.Closure { continue }
            let at = Range(first: node.first, last: node.last)
            if at.has(second) != at.has(first) { return true }
        }
        false
    }

    // A `var line = String.new()` in a loop that is filled there and never given away.
    fn check_reuse(inout self, h: Heads, body: Body, f: File, place: Place, all: Names, call: CallSeen) -> bool {
        let around = match self.loop_around(call.at) {
            Some(of) => of,
            None => return false,
        }
        if around.is_parallel { return false }
        let local = self.started_by(body, call.id)
        if local == NONE { return false }
        let ty = body.locals[checked local.to_usize()].ty
        // Views in it may be of something in the loop.
        if self.holds_view(h, ty) { return false }
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            // Given away, or changed as a whole.
            if node.op == Op.Move && root(body, node.a) == local { return false }
            if hir.is_assign(node.op) && root(body, node.a) == local { return false }
            if node.op == Op.Inout && body.node(node.a).op == Op.Local && body.node(node.a).a == local && !self.is_receiver(h, body, i.wrapping_to_u32()) { return false }
            if node.op == Op.Closure && around.at.has(Range(first: node.first, last: node.last)) && Range(first: node.first, last: node.last).has(call.at) { return false }
        }
        // It grows whenever the loop runs.
        let start = self.declared[checked local.to_usize()]
        if !self.calls.iter().any(fn(other) => other.does == Does.Grows && around.at.has(other.at) && root(body, args(body, other.id)[checked 0]) == local && !self.has_branch(body, around, other.at, start)) { return false }
        let name = all.name(body.locals[checked local.to_usize()].name)
        self.say(f, place, all, call.at, "new-in-loop", f"`{name}` asks for new memory in each round of the loop".to_string().as_str(), f"make it once in front of the loop, and here `{name}.clear()`".to_string().as_str(), "allocations")
        true
    }

    // Whether the value that may change is the first argument of a call of std.
    fn is_receiver(self, h: Heads, body: Body, id: u32) -> bool {
        self.calls.iter().any(fn(of) => of.does != Does.Other && args(body, of.id).len() > 0 && args(body, of.id)[checked 0] == id)
    }

    // Whether something between the loop and a place decides if it runs.
    fn has_branch(self, body: Body, around: LoopSeen, at: Range, start: Range) -> bool {
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            if node.op != Op.If && node.op != Op.Match && node.op != Op.Closure && node.op != Op.And && node.op != Op.Or { continue }
            let of = Range(first: node.first, last: node.last)
            if around.at.has(of) && of.has(at) && !of.has(start) { return true }
        }
        false
    }

    fn holds_view(self, h: Heads, ty: u32) -> bool {
        if ty == check_types.STR || loan_calls.holds_lent(h, ty) || h.pool.has_param(ty) { return true }
        let item = h.pool.item(ty)
        if item.kind == Kind.Slice || item.kind == Kind.SliceMut || item.kind == Kind.Closure || item.kind == Kind.FnType { return true }
        if item.kind != Kind.Tuple && item.kind != Kind.Declared { return false }
        for part in h.pool.list(item) { if !h.is_value_id(part) && self.holds_view(h, part) { return true } }
        false
    }

    // `map.get(word.to_string())`
    fn check_key(inout self, h: Heads, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let key = bare(body, args(body, call.id)[checked 1])
        if !self.call_of(h, body, key, Does.Copies) { return }
        // A view of a key in the map itself is of no use for a call that changes the map.
        if root(body, args(body, key)[checked 0]) == root(body, args(body, call.id)[checked 0]) { return }
        let from = text(f, place, all, body, args(body, key)[checked 0])
        self.say(f, place, all, range(body, key), "key-copy", "a copy only to look something up", f"give it `{from}`, as a `Str` is enough for a key that is a `String`".to_string().as_str(), "maps")
    }

    // `map.insert(key, map.get(key).unwrap_or(0) + 1)`, and the same with a `match` or `if` around two of them.
    fn check_update(inout self, h: Heads, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let given = args(body, call.id)
        if !is_dropped(body, call.id) { return }
        let (map, key, value) = (given[checked 0], self.key_of(h, body, given[checked 1]), range(body, given[checked 2]))
        for other in self.calls.clone().into_iter() {
            if other.does != Does.Gets || root(body, args(body, other.id)[checked 0]) == NONE { continue }
            if !self.is_same(f, place, all, body, args(body, other.id)[checked 0], map) || text(f, place, all, body, self.key_of(h, body, args(body, other.id)[checked 1])) != text(f, place, all, body, key) { continue }
            var whole = call.at
            if !value.has(other.at) {
                // The first of two calls in branches that the lookup chooses.
                var count = 0usize
                for i in 0..body.nodes.len() {
                    let node = body.nodes[i]
                    let at = Range(first: node.first, last: node.last)
                    if (node.op != Op.Match && node.op != Op.If) || !range(body, node.a).has(other.at) || !at.has(call.at) || range(body, node.a).has(call.at) { continue }
                    whole = at
                    for more in self.calls { if more.does == Does.Puts && at.has(more.at) && more.at.first >= call.at.first && self.is_same(f, place, all, body, args(body, more.id)[checked 0], map) && text(f, place, all, body, self.key_of(h, body, args(body, more.id)[checked 1])) == text(f, place, all, body, key) { count += 1 } }
                }
                if count != 2 { continue }
            }
            // The function in `update` cannot look at the map.
            let uses = self.uses(body, root(body, map)).iter().map(fn(id) => if whole.has(range(body, id)) { 1usize } else { 0usize }).sum()
            if uses != (if whole == call.at { 2usize } else { 3usize }) { return }
            for i in 0..body.nodes.len() {
                let op = body.nodes[i].op
                if (op == Op.Try || op == Op.Return || op == Op.Break || op == Op.Continue) && whole.has(Range(first: body.nodes[i].first, last: body.nodes[i].last)) { return }
            }
            let (of, by) = (text(f, place, all, body, map), text(f, place, all, body, key))
            self.say(f, place, all, call.at, "map-twice", f"this looks for `{by}` in `{of}` twice".to_string().as_str(), f"`{of}.update(key, first, fn(old) => ..)`: once, and it puts `f(first)` for a new key".to_string().as_str(), "maps")
            return
        }
    }

    // A key without a copy or view of it around.
    fn key_of(self, h: Heads, body: Body, id: u32) -> u32 {
        let key = bare(body, id)
        if self.call_of(h, body, key, Does.Copies) || self.call_of(h, body, key, Does.Views) { self.key_of(h, body, args(body, key)[checked 0]) } else { key }
    }

    // `text.to_string().as_str()`
    fn check_view(inout self, h: Heads, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let of = bare(body, args(body, call.id)[checked 0])
        if !self.call_of(h, body, of, Does.Copies) { return }
        let from = args(body, of)[checked 0]
        if self.calls.iter().any(fn(other) => other.does == Does.Grows && other.id != call.id && other.at.has(call.at) && root(body, from) != NONE && root(body, args(body, other.id)[checked 0]) == root(body, from)) { return }
        // The same if it is an argument of a call that changes what the text is in.
        for i in 0..body.nodes.len() {
            let node = body.nodes[i]
            if node.op == Op.Inout && root(body, node.a) == root(body, from) && root(body, from) != NONE {
                for k in 0..body.nodes.len() { if body.nodes[k].op == Op.Call && args(body, k.wrapping_to_u32()).contains(i.wrapping_to_u32()) && range(body, k.wrapping_to_u32()).has(call.at) { return } }
            }
        }
        let written = text(f, place, all, body, from)
        let way = if body.node(bare(body, from)).ty == check_types.STR { f"`{written}` is a `Str` already".to_string() } else { f"`{written}.as_str()`".to_string() }
        self.say(f, place, all, call.at, "text-copy", "a copy of a text only to look at it", way.as_str(), "strings")
    }

    // `out.push_str(f"..".to_string().as_str())` and `io.println(f"..".to_string().as_str())`
    fn check_text(inout self, h: Heads, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let given = args(body, call.id)
        if given.len() != 2 { return }
        let value = bare(body, given[checked 1])
        if !self.call_of(h, body, value, Does.Views) { return }
        let made = text(f, place, all, body, args(body, value)[checked 0])
        // `s.push_str(..)` of a text with `s` in it: that would read and write it at once.
        let to = root(body, given[checked 0])
        if call.does == Does.Grows && (to == NONE || made.contains(all.name(body.locals[checked to.to_usize()].name))) { return }
        if !made.starts_with("f\"") || !made.ends_with(".to_string()") { return }
        if call.does == Does.Prints { self.say(f, place, all, range(body, value), "text-copy", "a new `String` only to print it", "give the f-string itself: `println(f\"..\")`", "output") } else { self.say(f, place, all, range(body, value), "text-copy", "a new `String` only to add it to another one", "`write_format(f\"..\")`, which writes it in place", "strings") }
    }

    // `io.read_line()` in a loop that keeps no line.
    fn check_lines(inout self, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let around = match self.loop_around(call.at) {
            Some(of) => of,
            None => return,
        }
        var is_named = false
        for local in 0..body.locals.len() {
            if !self.is_inside(local.wrapping_to_u32(), around) || body.locals[local].name == names.NO_NAME { continue }
            is_named = true
            for i in 0..body.nodes.len() { if body.nodes[i].op == Op.Move && body.nodes[i].a < i.wrapping_to_u32() && root(body, body.nodes[i].a) == local.wrapping_to_u32() { return } }
        }
        if !is_named { return }
        self.say(f, place, all, call.at, "read-line", "`read_line` makes a new `String` for each line", "one `var line = String.new()` in front of the loop, and `while io.read_line_into(&line)? { .. }`", "stdin")
    }

    // `sort_by(fn(a, b) => a < b)` of integers. With a part of an element as the key, `sort_by_key` is slower for short lists.
    fn check_sort(inout self, body: Body, f: File, place: Place, all: Names, call: CallSeen) {
        let given = args(body, call.id)
        let closure = body.node(bare(body, given[checked given.len() - 1]))
        if closure.op != Op.Closure { return }
        let test = body.node(closure.a)
        if test.op != Op.Less { return }
        let first = body.number(closure.b) + body.number(closure.b + 2)
        let (a, b) = (body.node(bare(body, test.a)), body.node(bare(body, test.b)))
        if a.op != Op.Local || b.op != Op.Local || !check_exprs.is_int(a.ty) || a.a != first || b.a != first + 1 { return }
        let way = f"`{text(f, place, all, body, given[checked 0])}.sort()`".to_string()
        self.say(f, place, all, call.at, "sort-by-number", "`sort_by` compares two at a time, which numbers do not need", way.as_str(), "sorting")
    }
}
