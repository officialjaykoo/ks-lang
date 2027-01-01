// Functions as values: closures, and the parameters that take one.
//
// A parameter `f: fn(A) -> B` is a type parameter that nobody writes. Its number is behind those of the function, also those for
// `io: Io`, and its argument is the type of the closure or function that a call passes. So each such call knows what `f` is, and
// needs no pointer. The head keeps the type as it is written: the signature is what the argument has to fit.
//
// The type of a closure is its place in the program, with the arguments for the type parameters around it. What Rust has as a type of
// its own for each instance is then one of these with other arguments, and the types in it are put in when something asks for them.

use base.ids.NO_ROW
use base.ids.RowId
use check.ty.arg_bounds
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

// What is known about a type of a closure, once its body is checked.
@derive(Copy)
pub type ClosureInfo {
    // Its `FnType`.
    pub sig: u32,
    // Two tuples: the types of what it took, and of what it only looks at or changes.
    pub taken: u32,
    pub borrowed: u32,
    pub flags: u32,
}

// The flags. Several threads may call it at once, so it changes nothing that it took.
pub comptime let IS_FROZEN: u32 = 1
pub comptime let HAS_INOUT: u32 = 2
pub comptime let MAKES_IO: u32 = 4
// It has a copy of a `SliceMut` that is not written in front of its parameters.
pub comptime let COPIES_WRITER: u32 = 8

@derive(Clone)
pub type Closures {
    // By row and node.
    ids: Map[u64, u32],
    pub places: List[(RowId, u32)],
    // By type.
    pub infos: Map[u32, ClosureInfo],
}

impl Closures {
    pub fn new() -> Closures {
        Closures(ids: Map.new(), places: List.new(), infos: Map.new())
    }

    // The number of the closure at a node of the body of `row`.
    pub fn id(inout self, row: RowId, node: u32) -> u32 {
        let key = row.with(node)
        match self.ids.get(key) {
            Some(id) => return id,
            None => {}
        }
        let id = self.places.len().wrapping_to_u32()
        let _ = self.ids.insert(key, id)
        self.places.push((row, node))
        id
    }

    // Whether it is in the program, and not only in what was there before a change.
    pub fn is_there(self, id: u32) -> bool {
        let (row, node) = self.places[checked id.to_usize()]
        row != NO_ROW && self.ids.get(row.with(node)).unwrap_or(NONE) == id
    }

    // The body of the row is checked again, so its closures are others.
    pub fn forget(inout self, row: RowId) {
        for i in 0..self.places.len() {
            let (of, node) = self.places[i]
            if of != row { continue }
            let _ = self.ids.remove(row.with(node))
            self.places[i] = (NO_ROW, node)
        }
    }

    // Gives all rows new numbers. No closure has an id by its place until `keep`.
    pub fn renumber(inout self, rows: List[u32]) {
        for i in 0..self.places.len() {
            let (row, node) = self.places[i]
            // One of an earlier text may have had the same place.
            if !self.is_there(i.wrapping_to_u32()) { self.places[i] = (NO_ROW, node) } else { self.places[i] = (RowId(n: rows[checked row.index()]), node) }
        }
        self.ids.clear()
    }

    // Those in the rows that are the same are still there. All others get a new type when their bodies are checked. What is known about a type with one of the
    // marks is forgotten.
    pub fn keep(inout self, is_right: List[bool], marks: List[u8]) {
        for i in 0..self.places.len() {
            let (row, node) = self.places[i]
            if row == NO_ROW || !is_right[checked row.index()] { continue }
            let key = row.with(node)
            if !self.ids.contains_key(key) { let _ = self.ids.insert(key, i.wrapping_to_u32()) }
        }
        if marks.is_empty() { return }
        var kept = Map[u32, ClosureInfo].with_capacity(self.infos.len())
        for (ty, info) in self.infos.iter() {
            if ty.to_usize() < marks.len() && marks[checked ty.to_usize()] == 0 { let _ = kept.insert(ty, info.clone()) }
        }
        swap(&kept, &self.infos)
    }
}

impl Heads {
    // How many parameters of a function take functions.
    pub fn fn_params(self, s: Sources, row: RowId) -> u32 {
        match self.facts_of(row) {
            Some(facts) => return facts.fn_params,
            None => {}
        }
        if self.decls.rows[checked row].kind != NodeKind.Fn { return 0 }
        let at = self.spot(s, row)
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        var found = 0u32
        for p in 0..count { if arg_bounds.takes_fn(s.file(at.which), at.part, s.file(at.which).tree.number(at.part, from + p)) { found += 1 } }
        found
    }

    // The `FnType` that is written for a type parameter that stands for a function, or `NONE` for all others.
    pub fn callable_of(self, s: Sources, ty: u32) -> u32 {
        let item = self.pool.item(ty)
        if item.kind != Kind.Param || item.b == check_types.SELF || self.decls.rows[checked item.row()].kind != NodeKind.Fn { return NONE }
        let (written, hidden) = self.own_params(s, item.row())
        if item.b < written + hidden { return NONE }
        let at = self.spot(s, item.row())
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        var next = written + hidden
        for p in 0..count {
            if !arg_bounds.takes_fn(s.file(at.which), at.part, s.file(at.which).tree.number(at.part, from + p)) { continue }
            if next == item.b { return if p.to_usize() + 1 < self.of(item.row()).len() { self.of(item.row())[checked p.to_usize() + 1] } else { NONE } }
            next += 1
        }
        NONE
    }

    // The function `row` as an item, with its own parameters and those around it as arguments.
    pub fn own_item(inout self, s: Sources, row: RowId) -> u32 {
        let owner = self.decls.rows[checked row].owner
        var args = List[u32].new()
        if owner != NO_ROW && self.decls.rows[checked owner].kind == NodeKind.Trait {
            args.push(self.pool.param(owner, check_types.SELF))
        } else if owner != NO_ROW {
            for i in 0..self.own_params(s, owner).0 { args.push(self.pool.param(owner, i)) }
        }
        let (written, hidden) = self.own_params(s, row)
        for i in 0..written + hidden + self.value_params(s, row) + self.fn_params(s, row) { args.push(self.pool.param(row, i)) }
        self.pool.start()
        for arg in args { self.pool.push(arg) }
        self.pool.end_row(Kind.FnItem, row)
    }

    // What stands for the parameters in the function of such an item, as it is written.
    pub fn by_item(inout self, s: Sources, id: u32) -> Subst {
        let item = self.pool.item(id)
        let row = self.decls.rows[checked item.row()]
        let module = self.decls.module(row)
        if row.owner == NO_ROW { return Subst(module: module, row: item.row(), of: id, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: NO_ROW, other: NONE, own: NONE) }
        let is_trait = self.decls.rows[checked row.owner].kind == NodeKind.Trait
        let own = self.args_from(id, if is_trait { 1 } else { self.own_params(s, row.owner).0.to_usize() })
        let method = if own == NONE { NO_ROW } else { item.row() }
        if !is_trait { return Subst(module: module, row: row.owner, of: id, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: method, other: NONE, own: own) }
        Subst(module: module, row: row.owner, of: id, of_trait: row.owner, this: self.pool.list(item)[checked 0], imp: NO_ROW, method: method, other: NONE, own: own)
    }

    // The arguments of an item from `first` on, as a tuple, or `NONE` if there are none.
    pub fn args_from(inout self, id: u32, first: usize) -> u32 {
        let count = self.pool.list(self.pool.item(id)).len()
        if first >= count { return NONE }
        self.pool.start()
        for i in first..count { self.pool.push(self.pool.list(self.pool.item(id))[checked i]) }
        self.pool.end(Kind.Tuple, 0)
    }

    // What is known about the type of a closure. `None` if its body is open.
    pub fn closure(inout self, s: Sources, ty: u32) -> Option[ClosureInfo] {
        match self.closures.infos.get(ty) {
            Some(info) => return Some(info),
            None => {}
        }
        let item = self.pool.item(ty)
        let row = self.closures.places[checked item.a.to_usize()].0
        // One of a text before a change.
        if row == NO_ROW { return None }
        let own = self.own_item(s, row)
        let generic = self.with_args_of(Kind.Closure, item.a, own)
        let of = self.closures.infos.get(generic)?.clone()
        let by = self.by_item(s, self.with_args_of(Kind.FnItem, row.n, ty))
        let made = ClosureInfo(sig: self.put(s, of.sig, by).ok()?, taken: self.put(s, of.taken, by).ok()?, borrowed: self.put(s, of.borrowed, by).ok()?, flags: of.flags)
        let _ = self.closures.infos.insert(ty, made.clone())
        Some(made)
    }

    // An item of this kind with the arguments of another one.
    pub fn with_args_of(inout self, kind: Kind, a: u32, other: u32) -> u32 {
        self.pool.start()
        for i in 0..self.pool.list(self.pool.item(other)).len() { self.pool.push(self.pool.list(self.pool.item(other))[checked i]) }
        self.pool.end(kind, a)
    }

    // The `FnType` without marks of what can be called, or `NONE`.
    pub fn sig_of(inout self, s: Sources, ty: u32) -> u32 {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.FnType => self.with_args_of(Kind.FnType, 0, ty),
            Kind.BoxedFn => self.with_args_of(Kind.FnType, 0, ty),
            Kind.CFnType => self.with_args_of(Kind.FnType, 0, ty),
            Kind.Closure => match self.closure(s, ty) {
                Some(info) => info.sig,
                None => NONE,
            },
            Kind.FnItem => {
                self.pool.start()
                for i in 0..self.of(item.row()).len() { self.pool.push(self.of(item.row())[checked i]) }
                self.pool.end(Kind.FnType, 0)
            }
            Kind.Param => {
                let of = self.callable_of(s, ty)
                if of == NONE { NONE } else { self.with_args_of(Kind.FnType, 0, of) }
            }
            _ => NONE,
        }
    }

    // Whether a value of the type can be called.
    pub fn is_callable(self, s: Sources, ty: u32) -> bool {
        let kind = self.pool.item(ty).kind
        kind == Kind.Closure || kind == Kind.FnItem || kind == Kind.BoxedFn || kind == Kind.CFnType || (kind == Kind.Param && self.callable_of(s, ty) != NONE)
    }

    // Whether what is called may change one of its arguments.
    pub fn has_inout(inout self, s: Sources, ty: u32) -> bool {
        let item = self.pool.item(ty)
        if item.kind == Kind.Closure {
            return match self.closure(s, ty) {
                Some(info) => info.flags & HAS_INOUT != 0,
                None => false,
            }
        }
        if item.kind != Kind.FnItem || self.decls.rows[checked item.row()].kind != NodeKind.Fn { return false }
        let at = self.spot(s, item.row())
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        for p in 0..count { if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p)).kind == NodeKind.InoutParam { return true } }
        false
    }

    // The same for one parameter of a closure.
    pub fn is_inout_of(self, s: Sources, ty: u32, number: u32) -> bool {
        let (row, id) = self.closures.places[checked self.pool.item(ty).a.to_usize()]
        let at = self.spot(s, row)
        let node = s.file(at.which).tree.node(at.part, id)
        let captures = s.file(at.which).tree.number(at.part, node.b + 1)
        s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, node.b + 3 + captures + number)).kind == NodeKind.InoutClosureParam
    }
}
