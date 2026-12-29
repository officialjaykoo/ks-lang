// What the check of a changed program takes over from the one before.
//
// The heads are checked again, in one pass: that is less than a fiftieth of the work. The types keep their ids for that, and a row that
// is still there gets its new number in them. Then two heads are equal if their tokens, flags, states and types are, and two constants if
// their types and the ids of their values are. From what is not equal, `Marks` finds each row and type that depends on it.
//
// The body of a function is taken over if its text is the same and nothing that it asked for has a mark. What it asked for is not
// written down while it is checked: it is the names in its text, and the types, values and functions in its typed code. Only a body is
// taken over that is right and whose check left nothing else behind. What an error says can depend on names anywhere in the
// program, and what runs at compile time on other bodies, so all these are checked again.

use base.names
use base.names.Names
use check
use check.Bodies
use check.BodyState
use check.Checker
use check.decls
use check.decls.Decls
use check.decls.STD
use check.heads
use check.heads.Heads
use check.heads.Sources
use check.heads.State
use check.hir.Body
use check.instances.Instances
use check.types
use check.types.Kind
use parse.files.File
use parse.lexer.TokenKind
use parse.loader.Program
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// What a row has of the one before.
@derive(Copy, Eq)
pub enum Same {
    Nothing,
    // It is the same declaration with another head.
    Row,
    Head,
    // And the same body.
    All,
}

// The rows of a program and of the one before.
pub type Rows {
    // By old row its number now, and by row its old number, or `NONE`.
    pub now: List[u32],
    pub then: List[u32],
    // By row.
    pub same: List[Same],
}

// The bits of `Marks`. What has the last two is only hot together: a method that is new or gone, and the type that it is of.
comptime let HOT: u8 = 1
comptime let METHOD: u8 = 2
comptime let OWNER: u8 = 4

type Marks {
    // By name, row, and type or value.
    names: List[u8],
    rows: List[u8],
    types: List[u8],
    is_empty: bool,
}

// The bodies of the last check.
pub type Kept {
    // One that was taken is empty.
    bodies: List[Body],
    // By row: the number of its body, or `NONE` if that has to be checked.
    of_rows: List[u32],
    instances: Instances,
    // By old row.
    now: List[u32],
    // By row: whether the bodies with its text may still be right.
    is_right: List[bool],
    // By row: whether a new or lost method can only be one that it calls.
    names_method: List[bool],
    // Those of types. Empty if there are none.
    marks: List[u8],
    // How many were taken.
    pub taken: usize,
}

impl Kept {
    pub fn new() -> Kept {
        Kept(bodies: List.new(), of_rows: List.new(), instances: Instances.new(), now: List.new(), is_right: List.new(), names_method: List.new(), marks: List.new(), taken: 0)
    }

    fn can_take(self, number: u32) -> bool {
        if !self.bodies[checked number.to_usize()].is_settled { return false }
        let row = self.now[checked self.bodies[checked number.to_usize()].row.to_usize()]
        if row == NONE || !self.is_right[checked row.to_usize()] { return false }
        self.marks.is_empty() || !self.bodies[checked number.to_usize()].has_mark(self.marks, if self.names_method[checked row.to_usize()] { HOT | OWNER } else { HOT })
    }

    fn take(inout self, number: u32) -> Body {
        self.taken += 1
        var body = Body.new(NONE)
        swap(&body, &self.bodies[checked number.to_usize()])
        let row = self.now[checked body.row.to_usize()]
        body.move_to(row)
        for i in 0..body.marked.len() {
            let callee = self.now[checked body.marked[i].callee.to_usize()]
            body.marked[i].row = row
            body.marked[i].callee = callee
        }
        body
    }
}

// The number of the first token of a part that is not in its head.
fn head_end(f: File, part: tree.Part) -> u32 {
    let root = f.tree.node(part, part.node_count - 1)
    let decl = f.tree.declaration(part)
    if decl.kind == NodeKind.Fn {
        let body = f.tree.number(part, decl.b + 3)
        if body != NONE { return f.tree.node(part, body).first }
    }
    root.last + 1
}

fn part_end(f: File, part: tree.Part) -> u32 {
    f.tree.node(part, part.node_count - 1).last + 1
}

// Whether both parts have the same tokens from `first` up to `end`.
fn has_same_tokens(a: File, x: tree.Part, b: File, y: tree.Part, first: u32, end: u32, all: Names) -> bool {
    for i in first..end {
        let (k, l) = ((x.token + i).to_usize(), (y.token + i).to_usize())
        let (t, u) = (a.tokens.list[checked k], b.tokens.list[checked l])
        if t.kind != u.kind { return false }
        if t.kind == TokenKind.Ident {
            if t.value != u.value { return false }
        } else if t.kind == TokenKind.IntLit || t.kind == TokenKind.FloatLit || t.kind == TokenKind.StrLit || t.kind == TokenKind.FStrLit || t.kind == TokenKind.CharLit {
            if a.src[checked t.start.to_usize()..a.tokens.end(k, all).to_usize()] != b.src[checked u.start.to_usize()..b.tokens.end(l, all).to_usize()] { return false }
        }
    }
    true
}

fn compared(a: File, x: tree.Part, b: File, y: tree.Part, all: Names) -> Same {
    let head = head_end(a, x)
    if head != head_end(b, y) || !has_same_tokens(a, x, b, y, 0, head, all) { return Same.Row }
    let end = part_end(a, x)
    if end != part_end(b, y) || !has_same_tokens(a, x, b, y, head, end, all) { return Same.Head }
    Same.All
}

fn number_of(kind: NodeKind) -> u64 {
    match kind {
        NodeKind.Type => 0,
        NodeKind.Enum => 1,
        NodeKind.Trait => 2,
        NodeKind.Impl => 3,
        NodeKind.Fn => 4,
        NodeKind.ExternFn => 5,
        NodeKind.ComptimeLet => 6,
        NodeKind.ComptimeBlock => 7,
        NodeKind.Use => 8,
        _ => 9,
    }
}

// A changed file, now and before.
type TwoFiles {
    a: File,
    b: File,
}

impl Rows {
    // `taken` says which files are the same: see `loader.load_again`. `before` has the others.
    pub fn find(old: Decls, before: Program, new: Decls, s: Sources, taken: List[u32], all: Names) -> Rows {
        let of_std = new.files[checked s.std.len()].first
        var rows = Rows(now: List[u32].filled(old.rows.len(), NONE), then: List[u32].filled(new.rows.len(), NONE), same: List[Same].filled(new.rows.len(), Same.Nothing))
        for id in 0..of_std { rows.link(id, id, Same.All) }
        var paths = Map[String, u32].new()
        for (i, m) in before.modules.iter().enumerate() { let _ = paths.insert(m.path.copy(), i.wrapping_to_u32()) }
        for (i, m) in s.program.modules.iter().enumerate() {
            let is_same = taken[checked i] != NONE
            let number = if is_same { taken[checked i] } else { paths.get(m.path).unwrap_or(NONE) }
            if number == NONE { continue }
            let (from, to) = (old.files[checked s.std.len() + number.to_usize()].first, new.files[checked s.std.len() + i].first)
            if is_same {
                for k in 0..m.file.tree.parts.len().wrapping_to_u32() { rows.link(from + k, to + k, Same.All) }
            } else {
                let count = before.modules[checked number.to_usize()].file.tree.parts.len()
                rows.match_list(old, before.modules[checked number.to_usize()].file, from, 0, count, new, m.file, to, 0, m.file.tree.parts.len(), all)
            }
        }
        rows
    }

    // The rows whose bodies have another text, if there is no other change in the program.
    pub fn changed_bodies(old: Decls, before: Program, s: Sources, taken: List[u32], all: Names) -> Option[List[u32]] {
        var rows = List[u32].new()
        if before.modules.len() != s.program.modules.len() { return None }
        for (i, m) in s.program.modules.iter().enumerate() {
            if taken[checked i] == i.wrapping_to_u32() { continue }
            if taken[checked i] != NONE || m.path != before.modules[checked i].path || m.file.tree.parts.len() != before.modules[checked i].file.tree.parts.len() { return None }
            let first = old.files[checked s.std.len() + i].first
            for k in 0..m.file.tree.parts.len() {
                let (a, b) = (before.modules[checked i].file.tree.parts[checked k], m.file.tree.parts[checked k])
                if a.members != b.members { return None }
                let same = compared(before.modules[checked i].file, a, m.file, b, all)
                if same == Same.Row { return None }
                if same == Same.Head { rows.push(first + k.wrapping_to_u32()) }
            }
        }
        Some(rows)
    }

    fn link(inout self, old: u32, new: u32, same: Same) {
        self.now[checked old.to_usize()] = new
        self.then[checked new.to_usize()] = old
        self.same[checked new.to_usize()] = same
    }

    // Finds the parts of a file, or the members of one, among the old ones: of those with the same kind and name the first with the same head, or else
    // the first.
    fn match_list(inout self, old: Decls, a: File, from: u32, first: usize, end: usize, new: Decls, b: File, to: u32, new_first: usize, new_end: usize, all: Names) {
        // By kind and name the first old part, and for each one the next.
        var firsts = Map[u64, u32].new()
        var next = List[u32].filled(end - first, NONE)
        var parts = List[usize].new()
        var i = first
        while i < end {
            parts.push(i)
            i += 1 + (if first == 0 { a.tree.parts[checked i].members.to_usize() } else { 0 })
        }
        for part in parts.iter().rev() {
            let row = old.rows[checked from.to_usize() + part]
            next[checked part - first] = firsts.insert(row.name.to_u64() << 4u64 | number_of(row.kind), part.wrapping_to_u32()).unwrap_or(NONE)
        }
        i = new_first
        while i < new_end {
            let members = if new_first == 0 { b.tree.parts[checked i].members.to_usize() } else { 0 }
            let row = new.rows[checked to.to_usize() + i]
            var at = firsts.get(row.name.to_u64() << 4u64 | number_of(row.kind)).unwrap_or(NONE)
            var (found, same) = (NONE, Same.Nothing)
            while at != NONE {
                if self.now[checked (from + at).to_usize()] == NONE {
                    let of = compared(a, a.tree.parts[checked at.to_usize()], b, b.tree.parts[checked i], all)
                    if found == NONE || of != Same.Row {
                        found = at
                        same = of
                    }
                    if of != Same.Row { break }
                }
                at = next[checked at.to_usize() - first]
            }
            if found != NONE {
                self.link(from + found, to + i.wrapping_to_u32(), same)
                let old_members = if first == 0 { a.tree.parts[checked found.to_usize()].members.to_usize() } else { 0 }
                if members > 0 && old_members > 0 {
                    self.match_list(old, a, from, found.to_usize() + 1, found.to_usize() + 1 + old_members, new, b, to, i + 1, i + 1 + members, all)
                }
            }
            i += 1 + members
        }
    }
}

// A name in the tokens of a part from `first` to `end` that has the mark. Those in f-strings count with all of the part.
fn has_mark(f: File, which: usize, first: u32, end: u32, marks: List[u8], what: u8) -> bool {
    let part = f.tree.parts[checked which]
    for i in (part.token + first).to_usize()..(part.token + end).to_usize() {
        let t = f.tokens.list[checked i]
        if t.kind == TokenKind.Ident && marks[checked t.value.to_usize()] & what != 0 { return true }
    }
    let inner_end = if which + 1 < f.tree.parts.len() { f.tree.parts[checked which + 1].inner.to_usize() } else { f.inner.list.len() }
    for i in part.inner.to_usize()..inner_end {
        let t = f.inner.list[checked i]
        if t.kind == TokenKind.Ident && marks[checked t.value.to_usize()] & what != 0 { return true }
    }
    false
}

impl Marks {
    fn heat_name(inout self, name: u32, what: u8) {
        self.names[checked name.to_usize()] |= what
        self.is_empty = false
    }

    // The row is not what it was.
    fn heat(inout self, h: Heads, id: u32) {
        self.is_empty = false
        if self.rows[checked id.to_usize()] & HOT != 0 { return }
        self.rows[checked id.to_usize()] |= HOT
        let row = h.decls.rows[checked id.to_usize()]
        if row.kind != NodeKind.Fn && row.kind != NodeKind.Impl { self.heat_name(row.name, HOT) }
    }

    // An impl of a trait, or a member of one, is another one now: so is all with its type. If the program does not declare that, the trait is its own.
    fn heat_target(inout self, h: Heads, first: u32, name: u32, trait_name: u32) {
        let is_known = self.heat_named(h, first, name)
        if !is_known && trait_name != names.NO_NAME { let _ = self.heat_named(h, first, trait_name) }
        if !is_known && trait_name == names.NO_NAME { self.heat_name(name, HOT) }
    }

    fn heat_named(inout self, h: Heads, first: u32, name: u32) -> bool {
        self.heat_name(name, HOT)
        var found = false
        for id in first..h.decls.rows.len().wrapping_to_u32() {
            let row = h.decls.rows[checked id.to_usize()]
            if row.name != name || (!heads.is_type(row.kind) && row.kind != NodeKind.Trait) { continue }
            self.heat(h, id)
            found = true
        }
        found
    }

    // A row that is new, or that is gone: then it is one of `decls`, and `f` is its old file.
    fn heat_new(inout self, h: Heads, first: u32, of: Decls, f: File, id: u32) {
        let row = of.rows[checked id.to_usize()]
        if row.owner == NONE || row.kind == NodeKind.Use {
            if row.kind == NodeKind.Impl { self.heat_target(h, first, row.name, trait_name(f, f.tree.parts[checked of.part(id)])) } else { self.heat_name(row.name, HOT) }
            return
        }
        let owner = of.rows[checked row.owner.to_usize()]
        let of_trait = if owner.kind == NodeKind.Impl { trait_name(f, f.tree.parts[checked of.part(row.owner)]) } else { owner.name }
        if of_trait != names.NO_NAME || row.name < names.COUNT { return self.heat_target(h, first, owner.name, of_trait) }
        self.heat_name(row.name, METHOD)
        self.heat_name(owner.name, OWNER)
        var is_known = false
        for other in first..h.decls.rows.len().wrapping_to_u32() {
            if h.decls.rows[checked other.to_usize()].name != owner.name || !heads.is_type(h.decls.rows[checked other.to_usize()].kind) { continue }
            self.rows[checked other.to_usize()] |= OWNER
            is_known = true
        }
        if !is_known { self.heat_name(row.name, HOT) }
    }
}

fn trait_name(f: File, part: tree.Part) -> u32 {
    let decl = f.tree.declaration(part)
    if decl.kind == NodeKind.Impl { f.tree.number(part, decl.b + 1) } else { names.NO_NAME }
}

// Whether the head of a row says the same as before.
fn is_equal(old: Heads, h: Heads, then: u32, id: u32, same: Same) -> bool {
    let (a, b) = (old.decls.rows[checked then.to_usize()], h.decls.rows[checked id.to_usize()])
    if a.flags != b.flags { return false }
    // The same tokens are other types if a function that gives a length has another body. A head that only one of the checks asked for can be such a one.
    if old.state(then) != h.state(id) || old.of(then) != h.of(id) { return false }
    if b.kind != NodeKind.ComptimeLet { return same != Same.Row }
    match old.early.value(then) {
        Some(value) => h.early.value(id).unwrap_or(NONE) == value,
        None => h.early.value(id).is_none(),
    }
}

impl Heads {
    // Takes the types of the last check, before the heads are checked. `old` keeps the rest of its heads.
    pub fn take_types(inout self, inout old: Heads, rows: Rows) {
        swap(&self.pool, &old.pool)
        swap(&self.closures, &old.closures)
        self.pool.renumber(rows.now)
        self.closures.renumber(rows.now)
    }

    // Finds what can be taken over of `of_bodies`, once the heads are checked.
    pub fn keep(inout self, s: Sources, old: Heads, move of_bodies: Bodies, before: Program, rows: Rows, all: Names) {
        let first = self.decls.files[checked s.std.len()].first
        let count = self.decls.rows.len().wrapping_to_u32()
        var marks = Marks(names: List[u8].filled(all.len(), 0), rows: List[u8].filled(count.to_usize(), 0), types: List.new(), is_empty: true)
        for id in first..count {
            let same = rows.same[checked id.to_usize()]
            if same == Same.Nothing {
                let at = self.spot(s, id)
                marks.heat_new(self, first, self.decls, s.file(at.which), id)
                continue
            }
            if is_equal(old, self, rows.then[checked id.to_usize()], id, same) { continue }
            marks.heat(self, id)
            let row = self.decls.rows[checked id.to_usize()]
            // A signature or type that an impl of a trait gives is one of the type.
            let owner = if row.kind == NodeKind.Impl { id } else if row.kind == NodeKind.Use { NONE } else { row.owner }
            if owner == NONE { continue }
            let of = self.decls.rows[checked owner.to_usize()]
            let at = self.spot(s, owner)
            let of_trait = if of.kind == NodeKind.Trait { of.name } else { trait_name(s.file(at.which), at.part) }
            if of_trait != names.NO_NAME || row.kind == NodeKind.Impl { marks.heat_target(self, first, of.name, of_trait) }
        }
        for id in first..old.decls.rows.len().wrapping_to_u32() {
            if rows.now[checked id.to_usize()] != NONE { continue }
            let which = old.decls.rows[checked id.to_usize()].file.to_usize() - s.std.len()
            marks.heat_new(self, first, old.decls, before.modules[checked which].file, id)
        }
        if !marks.is_empty { self.spread(s, first, &marks) }
        var kept = Kept.new()
        for id in 0..count {
            var (is_right, names_method) = (true, false)
            if id >= first {
                let row = self.decls.rows[checked id.to_usize()]
                is_right = rows.same[checked id.to_usize()] == Same.All && marks.rows[checked id.to_usize()] & HOT == 0 &&
                    (row.owner == NONE || row.kind == NodeKind.Use || marks.rows[checked row.owner.to_usize()] & HOT == 0)
                if is_right && !marks.is_empty && row.kind == NodeKind.Fn {
                    let which = self.decls.part(id)
                    let end = part_end(s.file(row.file.to_usize()), s.file(row.file.to_usize()).tree.parts[checked which])
                    names_method = has_mark(s.file(row.file.to_usize()), which, 0, end, marks.names, METHOD)
                    is_right = !has_mark(s.file(row.file.to_usize()), which, 0, end, marks.names, if names_method { HOT | OWNER } else { HOT })
                }
            }
            kept.is_right.push(is_right)
            kept.names_method.push(names_method)
            let then = rows.then[checked id.to_usize()]
            kept.of_rows.push(if is_right && then != NONE { of_bodies.numbers[checked then.to_usize()] } else { NONE })
        }
        self.closures.keep(kept.is_right, marks.types)
        var from = of_bodies
        swap(&kept.bodies, &from.bodies)
        swap(&kept.instances, &from.instances)
        kept.now = rows.now.copy()
        if !marks.is_empty { swap(&kept.marks, &marks.types) }
        self.kept = kept
    }

    // Marks each row whose head names something hot, until there is no more.
    fn spread(self, s: Sources, first: u32, inout marks: Marks) {
        loop {
            marks.types = self.pool.marks(marks.rows, self.decls, self.closures.places)
            var is_done = true
            for id in first..self.decls.rows.len().wrapping_to_u32() {
                if marks.rows[checked id.to_usize()] & HOT != 0 { continue }
                let row = self.decls.rows[checked id.to_usize()]
                let which = self.decls.part(id)
                let part = s.file(row.file.to_usize()).tree.parts[checked which]
                var is_hot = false
                for ty in self.of(id) { if marks.types[checked ty.to_usize()] & HOT != 0 { is_hot = true } }
                // Whether the value of a constant is another one is known.
                if !is_hot && row.kind != NodeKind.ComptimeLet { is_hot = has_mark(s.file(row.file.to_usize()), which, 0, head_end(s.file(row.file.to_usize()), part), marks.names, HOT) }
                if !is_hot { continue }
                marks.heat(self, id)
                if row.kind == NodeKind.Impl { marks.heat_target(self, first, row.name, trait_name(s.file(row.file.to_usize()), part)) }
                is_done = false
            }
            if is_done { return }
        }
    }

    pub fn has_errors(self) -> bool {
        !self.errors.is_empty() || !self.early.faults.is_empty() || !self.unsure.is_empty() || !self.decls.broken.is_empty() || !self.with_view.is_empty() || !self.lent.is_empty()
    }

    // Keeps these bodies and their instances for `take_instance`, where all rows are as they were.
    pub fn keep_hidden(inout self, move bodies: List[Body], move instances: Instances) {
        var kept = Kept.new()
        let count = self.decls.rows.len()
        kept.bodies = bodies
        kept.instances = instances
        kept.now = List[u32].with_capacity(count)
        for id in 0..count.wrapping_to_u32() { kept.now.push(id) }
        kept.is_right = List[bool].filled(count, true)
        kept.names_method = List[bool].filled(count, false)
        self.kept = kept
    }

    // How much there is that a check can leave behind, beside a body.
    pub fn trace(self, c: Checker) -> usize {
        c.errors.len() + self.errors.len() + self.code.errors.len() + self.code.bodies.len() + self.code.instances.endless.len() + self.early.faults.len() +
            self.assocs.len() + self.fixes.len() + self.unsure.len() + self.with_view.len() + self.lent.len() + self.said_lent.len()
    }

    // Whether the body of the check before is still that of the function.
    pub fn has_kept(self, id: u32) -> bool {
        if self.kept.of_rows.is_empty() { return false }
        let number = self.kept.of_rows[checked id.to_usize()]
        number != NONE && self.kept.can_take(number)
    }

    // The number of the body of an instance in the check before, or `NONE`.
    pub fn kept_instance(self, item: u32) -> u32 {
        match self.kept.instances.places.get(item) {
            Some(place) => {
                let number = self.kept.instances.list[checked place.to_usize()].number
                if number == NONE || !self.kept.can_take(number) { NONE } else { number }
            }
            None => NONE,
        }
    }

    // Takes over the body of a function that is checked for itself, if that is possible.
    pub fn take_body(inout self, id: u32) -> bool {
        let body = match if self.has_kept(id) { Some(self.kept.take(self.kept.of_rows[checked id.to_usize()])) } else { self.take_row(id) } {
            Some(body) => body,
            None => return false,
        }
        check.note_facts(&self, body, id)
        self.code.wanted.extend_from_slice(body.wanted[..])
        self.code.marked.extend_from_slice(body.marked[..])
        self.code.states[checked id.to_usize()] = BodyState.Right
        self.code.numbers[checked id.to_usize()] = self.code.bodies.len().wrapping_to_u32()
        self.code.bodies.push(move body)
        true
    }

    // The same for an instance. Gives the number of its body, or `NONE`.
    pub fn take_instance(inout self, item: u32) -> u32 {
        let number = self.kept_instance(item)
        let body = match if number != NONE { Some(self.kept.take(number)) } else { self.take_item(item) } {
            Some(body) => body,
            None => return NONE,
        }
        self.code.bodies.push(move body)
        self.code.bodies.len().wrapping_to_u32() - 1
    }
}
