// What a type can do: whether it is copied, whether something happens when a value goes away, and whether it only lends.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.is_known
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.hir.Question
use check.ty.sizes.MOST_OPEN
use check.ty.sizes.Size
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

// What is known about a type: one entry for each id.
@derive(Copy, Eq, Show)
pub enum Answer {
    // Not asked yet, or the type is not known to be right.
    Unknown,
    Yes,
    No,
    // The types that the parameters in it stand for decide.
    Args,
}

impl Heads {
    // `Slice`s and tuples of what can be returned, and all that is not second-class.
    pub fn is_returnable(inout self, s: Sources, ty: u32) -> Result[bool, Fail] {
        let item = self.pool.item(ty)
        if item.kind == Kind.Slice { return self.is_returnable(s, item.a) }
        if item.kind != Kind.Tuple { return Ok(!self.is_second_class(s, ty)?) }
        for i in 0..self.pool.list(item).len() {
            let part = self.pool.list(item)[checked i]
            if !self.is_returnable(s, part)? { return Ok(false) }
        }
        Ok(true)
    }

    // Whether a value of the type only lends something, so that it cannot be stored.
    pub fn is_second_class(inout self, s: Sources, ty: u32) -> Result[bool, Fail] {
        if self.pool.item(ty).kind == Kind.Fixed { return Ok(false) }
        while self.second_class.len() < self.pool.len() { self.second_class.push(Answer.Unknown) }
        match self.second_class[checked ty.to_usize()] {
            Answer.Yes => return Ok(true),
            Answer.No => {
                if self.notes && self.has_param(ty) { self.ask_later(Question.Lends, ty) }
                return Ok(false)
            }
            _ => {}
        }
        var seen = List[u32].new()
        let found = self.lends(s, ty, &seen)?
        // Types may be new since. While some are being made, it is not sure.
        while self.second_class.len() < self.pool.len() { self.second_class.push(Answer.Unknown) }
        if self.open == 0 { self.second_class[checked ty.to_usize()] = if found { Answer.Yes } else { Answer.No } }
        if !found && self.notes && self.has_param(ty) { self.ask_later(Question.Lends, ty) }
        Ok(found)
    }

    pub fn lends(inout self, s: Sources, ty: u32, inout seen: List[u32]) -> Result[bool, Fail] {
        let item = self.pool.item(ty)
        if is_view(item.kind) || item.kind == Kind.FnType || item.kind == Kind.Closure || item.kind == Kind.LetPlace || item.kind == Kind.InoutPlace || item.kind == Kind.Lent {
            return Ok(true)
        }
        if item.kind == Kind.Array { return self.lends(s, item.a, &seen) }
        if item.kind != Kind.Tuple && item.kind != Kind.Declared { return Ok(false) }
        if item.kind == Kind.Declared {
            for known in seen { if known == ty { return Ok(false) } }
            // With larger arguments each time: that is an error of its own.
            if seen.len() > MOST_OPEN && self.count_same(seen[..], item.a) > MOST_OPEN { return Ok(false) }
            seen.push(ty)
            if self.lang(s, item.row()).1 { return Ok(true) }
            // For Rust a wrong one has no fields.
            if self.size_of(ty) == Size.Broken && self.decls.rows[checked item.row()].kind == NodeKind.Type { return Ok(false) }
        }
        if item.kind == Kind.Tuple || self.decls.rows[checked item.row()].kind == NodeKind.Type {
            for i in 0..self.pool.list(item).len() {
                let part = self.pool.list(item)[checked i]
                if !self.is_value_id(part) && self.lends(s, part, &seen)? { return Ok(true) }
            }
        }
        if item.kind == Kind.Tuple { return Ok(false) }
        let state = self.ask_row(s, item.row())
        // An open one looks at its fields itself, and says if one is. For Rust a wrong one has none.
        if state == State.Running || (state == State.Wrong && self.pool.list(item).len() == 0) { return Ok(false) }
        if state == State.Wrong || state == State.Open { return Err(Fail.Open) }
        for i in 0..self.of(item.row()).len() {
            let field = self.of(item.row())[checked i]
            match self.replaced(s, field, ty) {
                Some(made) => { if self.lends(s, made, &seen)? { return Ok(true) } }
                None => return Err(Fail.Open),
            }
        }
        Ok(false)
    }

    fn count_same(self, list: Slice[u32], row: u32) -> usize {
        var found = 0usize
        for ty in list { if self.pool.item(ty).a == row { found += 1 } }
        found
    }

    // Whether something happens when a value of the type goes away.
    pub fn needs_drop(inout self, s: Sources, ty: u32) -> Answer {
        let found = self.drop_of(s, ty)
        if found == Answer.Args { self.ask_later(Question.Drops, ty) }
        found
    }

    fn drop_of(inout self, s: Sources, ty: u32) -> Answer {
        let i = ty.to_usize()
        while self.drops.len() < self.pool.len() { self.drops.push(Answer.Unknown) }
        if self.drops[checked i] != Answer.Unknown { return self.drops[checked i] }
        let item = self.pool.item(ty)
        let found = match item.kind {
            Kind.BoxedFn => Answer.Yes,
            Kind.Param => self.param_drop(s, ty),
            Kind.Member => self.param_drop(s, ty),
            Kind.Closure => match self.closure(s, ty) {
                Some(info) => self.drop_of(s, info.taken),
                None => return Answer.Unknown,
            },
            Kind.Array => {
                let of = self.drop_of(s, item.a)
                if self.pool.item(item.b).kind == Kind.Param {
                    if of == Answer.Yes { Answer.Args } else { of }
                } else if self.pool.int_bits(self.pool.item(item.b)) == 0 { Answer.No } else { of }
            }
            Kind.Tuple => {
                var all = Answer.No
                for i in 0..self.pool.list(item).len() {
                    let part = self.pool.list(item)[checked i]
                    all = either(all, self.drop_of(s, part))
                }
                all
            }
            Kind.Declared => {
                // Its own `Drop`, or that of a type in it.
                let of = self.decls.std_item(names.DROP)
                if self.impls.is_open(of, item.a) { return Answer.Unknown }
                var all = if self.impls.of_trait(of, item.a) != NO_ROW { Answer.Yes } else { Answer.No }
                if all == Answer.No {
                    let is_there = if self.has_param(ty) { self.size_of(ty) != Size.Making && is_known(self.ask_row(s, item.row())) } else { self.is_made(s, ty) }
                    if !is_there { return Answer.Unknown }
                    // It may contain itself, which is found when all types are there.
                    let size = self.size_of(ty)
                    self.set_size(ty, Size.Making)
                    for i in 0..self.of(item.row()).len() {
                        let field = self.of(item.row())[checked i]
                        match self.replaced(s, field, ty) {
                            Some(made) => { all = either(all, self.drop_of(s, made)) }
                            None => {}
                        }
                    }
                    self.set_size(ty, size)
                }
                all
            }
            _ => Answer.No,
        }
        while self.drops.len() < self.pool.len() { self.drops.push(Answer.Unknown) }
        self.drops[checked i] = found
        found
    }

    // Whether the fields of a type are known, which it is made for if it is new.
    fn is_made(inout self, s: Sources, ty: u32) -> bool {
        match self.size_of(ty) {
            Size.Unknown => if self.open == 0 { self.check_size(s, ty).is_ok() } else { self.make(s, ty).is_ok() },
            Size.Made => true,
            Size.Right => true,
            _ => false,
        }
    }

    fn param_drop(self, s: Sources, ty: u32) -> Answer {
        // One that stands for a function is that function, as far as the bounds say.
        let is_copy = self.callable_of(s, ty) != NONE || self.any_bound(s, ty, fn(row: RowId) -> bool => self.is_copy_trait(s, row))
        if is_copy { Answer.No } else { Answer.Args }
    }

    // `Copy`, or `SimdElem`, which only numbers have.
    fn is_copy_trait(self, s: Sources, row: RowId) -> bool {
        let lang = self.lang(s, row).0
        lang == names.COPY || lang == names.SIMD_ELEM
    }

    // Whether a use that has to own a value copies it.
    pub fn is_copy(inout self, s: Sources, ty: u32) -> Answer {
        let found = self.copy_of(s, ty)
        if found == Answer.Args { self.ask_later(Question.Copies, ty) }
        found
    }

    fn copy_of(inout self, s: Sources, ty: u32) -> Answer {
        let i = ty.to_usize()
        while self.copies.len() < self.pool.len() { self.copies.push(Answer.Unknown) }
        if self.copies[checked i] != Answer.Unknown { return self.copies[checked i] }
        let item = self.pool.item(ty)
        let is_own = item.kind == Kind.Declared && !self.is_std(ty)
        if is_own && !self.derives(s, item.row(), names.COPY) {
            self.copies[checked i] = Answer.No
            return Answer.No
        }
        var found = match self.drop_of(s, ty) {
            Answer.Yes => Answer.No,
            Answer.No => Answer.Yes,
            Answer.Args => Answer.Args,
            Answer.Unknown => return Answer.Unknown,
        }
        if item.kind == Kind.Array { found = both(found, self.copy_of(s, item.a)) }
        // Those of a type of the program have to be `Copy` too, whether there is a value of them or not.
        if item.kind == Kind.Tuple || is_own {
            for i in 0..self.pool.list(item).len() {
                let part = self.pool.list(item)[checked i]
                if !self.is_value_id(part) { found = both(found, self.copy_of(s, part)) }
            }
        }
        if item.kind == Kind.Declared {
            for i in 0..self.of(item.row()).len() {
                let field = self.of(item.row())[checked i]
                match self.replaced(s, field, ty) {
                    Some(made) => { found = both(found, self.copy_of(s, made)) }
                    None => {}
                }
            }
        }
        while self.copies.len() < self.pool.len() { self.copies.push(Answer.Unknown) }
        self.copies[checked i] = found
        found
    }
}

// Of two parts, if one is enough.
fn either(a: Answer, b: Answer) -> Answer {
    if a == Answer.Yes || b == Answer.Yes { return Answer.Yes }
    if a == Answer.No { b } else { a }
}

// Of two parts, if both have to be.
fn both(a: Answer, b: Answer) -> Answer {
    if a == Answer.No || b == Answer.No { return Answer.No }
    if a == Answer.Yes { b } else { a }
}

pub fn is_view(kind: Kind) -> bool {
    kind == Kind.Slice || kind == Kind.SliceMut
}

impl Heads {
    // Whether an argument is a value, and not a type.
    pub fn is_value_id(self, id: u32) -> bool {
        (id >= check_types.UNIT_VALUE && id <= check_types.TRUE) || is_value(self.pool.item(id).kind)
    }
}

pub fn is_value(kind: Kind) -> bool {
    match kind {
        Kind.CharValue => true,
        Kind.SmallInt => true,
        Kind.StrValue => true,
        Kind.BigInt => true,
        Kind.Float => true,
        Kind.TupleValue => true,
        Kind.ArrayValue => true,
        Kind.TypeValue => true,
        Kind.EnumValue => true,
        _ => false,
    }
}
