// What the views in a value can point into, for the check of loans. The signature of a function stands for its body: a view in its
// result may be of each argument that has an element of the right type somewhere. So a `Slice[u8]` that is made of a `List[Row]` and a
// `String` holds only the string, unless a `Row` has bytes in it.

use base.names
use check.decls.STD
use check.heads.Heads
use check.heads.Sources
use check.types
use check.types.Kind
use check.views
use check.views.Views
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy)
pub type Reach {
    // The type does not say what: a closure, or a guard of a lock.
    pub is_any: bool,
    // It is the place that a call returned, which may be all of an argument.
    pub is_place: bool,
    // The types of the elements, in `elems`.
    first: u32,
    count: u32,
}

impl Reach {
    pub fn is_empty(self) -> bool {
        !self.is_any && self.count == 0
    }
}

// The answers so far. Their key is a type, or two of them.
pub type Reaches {
    elems: List[u32],
    of: Map[u32, Reach],
    behind: Map[u32, Reach],
    owns: Map[u64, bool],
    flows: Map[u64, bool],
    drops: Map[u32, bool],
}

impl Reaches {
    pub fn new() -> Reaches {
        Reaches(elems: List.new(), of: Map.new(), behind: Map.new(), owns: Map.new(), flows: Map.new(), drops: Map.new())
    }
}

fn key(a: u32, b: u32) -> u64 {
    a.to_u64() << 32u64 | b.to_u64()
}

fn has(inout seen: List[u32], ty: u32) -> bool {
    if seen.iter().any(fn(known) => known == ty) { return true }
    seen.push(ty)
    false
}

fn is_struct(h: Heads, ty: u32) -> bool {
    let item = h.pool.item(ty)
    item.kind == Kind.Declared && h.decls.rows[checked item.a.to_usize()].kind == NodeKind.Type
}

// The arguments of a `type`, which may only be in raw pointers in it.
fn push_args(h: Heads, ty: u32, inout parts: List[u32]) {
    if !is_struct(h, ty) { return }
    for part in h.pool.list(h.pool.item(ty)) { if !h.is_value_id(part) { parts.push(part) } }
}

fn push_fields(inout h: Heads, s: Sources, ty: u32, inout parts: List[u32]) {
    for i in 0..h.fields_of(s, ty).unwrap_or(0) {
        match h.field(s, ty, i) {
            Ok(field) => parts.push(field),
            Err(_) => {}
        }
    }
}

impl Views {
    fn put_reach(inout self, is_any: bool, is_place: bool, elems: Slice[u32]) -> Reach {
        let first = self.reaches.elems.len().wrapping_to_u32()
        self.reaches.elems.extend_from_slice(elems)
        Reach(is_any: is_any, is_place: is_place, first: first, count: elems.len().wrapping_to_u32())
    }

    fn elem(self, of: Reach, i: u32) -> u32 {
        self.reaches.elems[checked (of.first + i).to_usize()]
    }

    // What the views in a value of the type point into.
    pub fn reach(inout self, inout h: Heads, s: Sources, ty: u32) -> Reach {
        let holds = self.holds_view(&h, s, ty)
        match self.reaches.of.get(ty) {
            Some(known) => return known,
            None => {}
        }
        var elems = List[u32].new()
        var is_any = false
        if holds {
            var seen = List[u32].new()
            is_any = self.collect(&h, s, ty, &elems, &seen) || elems.is_empty()
        }
        let made = self.put_reach(is_any, types.is_place(h.pool.item(ty).kind), elems[..])
        let _ = self.reaches.of.insert(ty, made.copy())
        made
    }

    fn collect(inout self, inout h: Heads, s: Sources, ty: u32, inout elems: List[u32], inout seen: List[u32]) -> bool {
        let item = h.pool.item(ty)
        if ty == types.STR {
            elems.push(types.U8)
            return false
        }
        match item.kind {
            Kind.Slice => {
                elems.push(item.a)
                return self.collect(&h, s, item.a, &elems, &seen)
            }
            Kind.SliceMut => {
                elems.push(item.a)
                return self.collect(&h, s, item.a, &elems, &seen)
            }
            Kind.Closure => return true,
            Kind.FnType => return true,
            Kind.LetPlace => return true,
            Kind.InoutPlace => return true,
            Kind.Lent => return true,
            Kind.Param => return self.holds_view(&h, s, ty),
            Kind.Array => {}
            Kind.Tuple => {}
            Kind.Declared => { if has(&seen, ty) { return false } }
            _ => return false,
        }
        var is_any = false
        if item.kind == Kind.Declared && self.is_view_type(&h, s, ty) {
            // What it points into are its arguments.
            var args = List[u32].new()
            push_args(h, ty, &args)
            let lang = views.lang_of(h, s, ty)
            if lang == names.CHARS || lang == names.LINES || lang == names.SPLIT {
                elems.push(types.U8)
            } else if lang == names.REGION_BOX || args.is_empty() {
                // A region does not say what is in it.
                is_any = true
            } else {
                elems.extend_from_slice(args[..])
            }
        }
        var parts = List[u32].new()
        views.parts_of(&h, s, ty, &parts)
        for part in parts { is_any |= self.collect(&h, s, part, &elems, &seen) }
        is_any
    }

    // Whether it is a `type` of std that is a view itself, such as an iterator or a guard, and does not only have one in it.
    pub fn is_view_type(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        if !is_struct(h, ty) || !h.is_std(ty) || !self.lends(&h, s, ty) { return false }
        var parts = List[u32].new()
        views.parts_of(&h, s, ty, &parts)
        for part in parts { if self.lends(&h, s, part) { return false } }
        true
    }

    // What can be stored through the exclusive views in a value of the type.
    pub fn behind(inout self, inout h: Heads, s: Sources, ty: u32) -> Reach {
        let writes = self.is_exclusive(&h, s, ty)
        match self.reaches.behind.get(ty) {
            Some(known) => return known,
            None => {}
        }
        var elems = List[u32].new()
        let is_any = writes && self.collect_behind(&h, s, ty, &elems)
        let made = self.put_reach(is_any, false, elems[..])
        let _ = self.reaches.behind.insert(ty, made.copy())
        made
    }

    fn collect_behind(inout self, inout h: Heads, s: Sources, ty: u32, inout elems: List[u32]) -> bool {
        let item = h.pool.item(ty)
        var parts = List[u32].new()
        if item.kind == Kind.SliceMut { parts.push(item.a) } else if is_struct(h, ty) { push_args(h, ty, &parts) } else if item.kind == Kind.Tuple || item.kind == Kind.Declared {
            views.parts_of(&h, s, ty, &parts)
            var is_any = false
            for part in parts { is_any |= self.collect_behind(&h, s, part, &elems) }
            return is_any
        }
        var is_any = false
        for part in parts {
            let of = self.reach(&h, s, part)
            is_any |= of.is_any
            for i in 0..of.count { elems.push(self.elem(of, i)) }
        }
        is_any
    }

    // Whether a value of type `ty` has storage of its own that a view in one of type `to` could point into.
    pub fn owns(inout self, inout h: Heads, s: Sources, ty: u32, to: u32) -> bool {
        let of = self.reach(&h, s, to)
        let found = self.owns_any(&h, s, ty, of, key(ty, to))
        self.ask(h, found || of.is_empty(), ty, to)
        found
    }

    fn owns_any(inout self, inout h: Heads, s: Sources, ty: u32, to: Reach, at: u64) -> bool {
        if to.is_place { return true }
        match self.reaches.owns.get(at) {
            Some(known) => return known,
            None => {}
        }
        var found = false
        if to.is_any {
            let kind = h.pool.item(ty).kind
            let lang = views.lang_of(h, s, ty)
            // A region never moves what is in it, and no view of it leaves its block. The other two are numbers.
            found = lang != names.REGION && lang != names.REGION_ID && lang != names.HANDLE && kind != Kind.Closure && views.is_aggregate(kind) && !self.is_view_type(&h, s, ty)
        } else {
            for i in 0..to.count {
                var seen = List[u32].new()
                let elem = self.elem(to, i)
                found = found || self.owns_elem(&h, s, ty, elem, &seen)
            }
        }
        let _ = self.reaches.owns.insert(at, found)
        found
    }

    fn owns_elem(inout self, inout h: Heads, s: Sources, ty: u32, elem: u32, inout seen: List[u32]) -> bool {
        let item = h.pool.item(ty)
        var parts = List[u32].new()
        match item.kind {
            Kind.Ptr => return item.a == elem || self.owns_elem(&h, s, item.a, elem, &seen),
            Kind.Array => return item.a == elem || self.owns_elem(&h, s, item.a, elem, &seen),
            Kind.BoxedFn => return true,
            Kind.Closure => match h.closure(s, ty) {
                Some(info) => parts.push(info.taken),
                None => {}
            },
            Kind.Tuple => views.parts_of(&h, s, ty, &parts),
            Kind.Declared => {
                if has(&seen, ty) || self.is_view_type(&h, s, ty) { return false }
                // Some lists of std have the address of their elements only as a number, so just the argument says what they are.
                if h.is_std(ty) {
                    push_args(h, ty, &parts)
                    if parts.iter().any(fn(part) => part == elem) { return true }
                }
                push_fields(&h, s, ty, &parts)
            }
            _ => return false,
        }
        for part in parts { if self.owns_elem(&h, s, part, elem, &seen) { return true } }
        false
    }

    // Whether a view in a value of type `from` can end up in one of type `to`, or behind the exclusive views in one.
    pub fn flows(inout self, inout h: Heads, s: Sources, from: u32, to: u32, is_behind: bool) -> bool {
        let of = self.reach(&h, s, from)
        let into = if is_behind { self.behind(&h, s, to) } else { self.reach(&h, s, to) }
        if of.is_empty() || into.is_empty() { return false }
        if of.is_any || into.is_any { return true }
        let found = self.flows_any(&h, s, of, into, key(from, to), is_behind)
        self.ask(h, found, from, to)
        found
    }

    // Notes that an instance with other types may get another answer than no.
    fn ask(inout self, h: Heads, is_known: bool, from: u32, to: u32) {
        if !is_known && (h.has_param(from) || h.has_param(to)) { self.asks = true }
    }

    fn flows_any(inout self, inout h: Heads, s: Sources, of: Reach, into: Reach, at: u64, is_behind: bool) -> bool {
        if !is_behind {
            match self.reaches.flows.get(at) {
                Some(known) => return known,
                None => {}
            }
        }
        var found = false
        for i in 0..of.count {
            for k in 0..into.count {
                var seen = List[u32].new()
                let (a, b) = (self.elem(of, i), self.elem(into, k))
                found = found || a == b || self.owns_elem(&h, s, a, b, &seen)
            }
        }
        if !is_behind { let _ = self.reaches.flows.insert(at, found) }
        found
    }

    // The same as `owns` for what can be stored behind the views in `to`.
    pub fn owns_behind(inout self, inout h: Heads, s: Sources, ty: u32, to: u32) -> bool {
        let of = self.behind(&h, s, to)
        let found = self.owns_any(&h, s, ty, of, key(ty, to | BEHIND))
        self.ask(h, found || of.is_empty(), ty, to)
        found
    }

    // Whether the drop of a value runs code that looks through a view in it. The lists of std only drop their elements.
    pub fn drop_looks(inout self, inout h: Heads, s: Sources, ty: u32) -> bool {
        if !self.holds_view(&h, s, ty) { return false }
        match self.reaches.drops.get(ty) {
            Some(known) => return known,
            None => {}
        }
        var seen = List[u32].new()
        let found = self.looks(&h, s, ty, &seen)
        let _ = self.reaches.drops.insert(ty, found)
        found
    }

    fn looks(inout self, inout h: Heads, s: Sources, ty: u32, inout seen: List[u32]) -> bool {
        if !self.holds_view(&h, s, ty) || has(&seen, ty) { return false }
        let item = h.pool.item(ty)
        var parts = List[u32].new()
        match item.kind {
            Kind.Closure => match h.closure(s, ty) {
                Some(info) => parts.push(info.taken),
                None => {}
            },
            Kind.Array => parts.push(item.a),
            Kind.Tuple => views.parts_of(&h, s, ty, &parts),
            Kind.Declared => {
                if h.impls.of_trait(h.decls.std_item(names.DROP), item.a) == NONE {
                    push_fields(&h, s, ty, &parts)
                } else {
                    // A region only frees its memory: nothing in it has a `drop`.
                    if !is_struct(h, ty) || !h.is_std(ty) || (views.lang_of(h, s, ty) != names.REGION && self.is_view_type(&h, s, ty)) { return true }
                    push_args(h, ty, &parts)
                }
            }
            _ => {}
        }
        for part in parts { if self.looks(&h, s, part, &seen) { return true } }
        false
    }
}

// Of a key: the second type stands for what is behind it.
comptime let BEHIND: u32 = 0x8000_0000
