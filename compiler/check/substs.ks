// Puts types in for the parameters of a type.

use check.decls
use check.abilities.Answer
use check.abilities.is_value
use check.heads.Fail
use check.heads.Heads
use check.heads.Place
use check.heads.Sources
use check.types
use check.types.Kind
use parse.tree.NONE

// What stands for the parameters in a type. A part that is not there has `NONE` for its row.
@derive(Copy)
pub type Subst {
    // Where the type is written: std does not see the impls of a program.
    pub module: u32,
    // The parameters of `row` are the arguments of the type `of`.
    pub row: u32,
    pub of: u32,
    // `Self` of the trait `of_trait` is `this`, whose impl of it is `imp`.
    pub of_trait: u32,
    pub this: u32,
    pub imp: u32,
    // The parameters of `method` are those of `other`.
    pub method: u32,
    pub other: u32,
    // Or they are in this tuple, if it is not `NONE`.
    pub own: u32,
}

impl Heads {
    // Whether a type parameter is in the type.
    pub fn has_param(self, ty: u32) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Param => true,
            Kind.Member => true,
            Kind.Fixed => false,
            Kind.Slice => self.has_param(item.a),
            Kind.SliceMut => self.has_param(item.a),
            Kind.Ptr => self.has_param(item.a),
            Kind.LetPlace => self.has_param(item.a),
            Kind.InoutPlace => self.has_param(item.a),
            Kind.Lent => self.has_param(item.a),
            Kind.Array => self.has_param(item.a) || self.has_param(item.b),
            Kind.Simd => self.has_param(item.a) || self.has_param(item.b),
            Kind.Mask => self.has_param(item.a) || self.has_param(item.b),
            _ => {
                if is_value(item.kind) { return false }
                for part in self.pool.list(item) { if self.has_param(part) { return true } }
                false
            }
        }
    }

    // The type with the arguments of `of`, a `Declared` or `FnItem`, for the parameters of its row. `None` if that is not known yet.
    pub fn replaced(inout self, s: Sources, ty: u32, of: u32) -> Option[u32] {
        if !self.has_param(ty) { return Some(ty) }
        let row = self.pool.item(of).a
        let module = self.decls.module(self.decls.rows[checked row.to_usize()])
        self.put(s, ty, Subst(module: module, row: row, of: of, of_trait: NONE, this: NONE, imp: NONE, method: NONE, other: NONE, own: NONE)).ok()
    }

    // The type with something else for its parameters. An associated type of one is then looked up.
    pub fn put(inout self, s: Sources, ty: u32, by: Subst) -> Result[u32, Fail] {
        if !self.has_param(ty) { return Ok(ty) }
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Param => {
                if by.own != NONE && item.a == by.method {
                    let args = self.pool.list(self.pool.item(by.own))
                    return if item.b.to_usize() < args.len() { Ok(args[checked item.b.to_usize()]) } else { Err(Fail.Open) }
                }
                if item.a == by.method { return Ok(self.pool.pair(Kind.Param, by.other, item.b)) }
                if item.a == by.of_trait && item.b == types.SELF { return Ok(by.this) }
                if item.a != by.row { return Ok(ty) }
                let of = self.pool.item(by.of)
                let number = item.b.to_usize()
                match of.kind {
                    Kind.Declared => {}
                    Kind.Tuple => {}
                    Kind.FnItem => {}
                    _ => return if number == 0 { Ok(of.a) } else if number == 1 && of.kind == Kind.Array { Ok(of.b) } else { Err(Fail.Open) },
                }
                let args = self.pool.list(of)
                if number < args.len() { Ok(args[number]) } else { Err(Fail.Open) }
            }
            Kind.Member => {
                let base = self.pool.item(item.a)
                if by.imp != NONE && base.kind == Kind.Param && base.a == by.of_trait && base.b == types.SELF {
                    let member = self.assoc_of(by.imp, item.b)
                    if member != NONE { return self.value_of(s, member, true) }
                }
                let of = self.put(s, item.a, by)?
                let kind = self.pool.item(of).kind
                if kind == Kind.Param || kind == Kind.Member {
                    let fixed = if by.imp == NONE { self.fixed_member(s, self.pool.item(of), item.b)? } else { NONE }
                    return Ok(if fixed != NONE { fixed } else { self.pool.pair(Kind.Member, of, item.b) })
                }
                let row = if by.row != NONE { by.row } else if by.imp != NONE { by.imp } else { by.method }
                let place = Place(row: row, module: by.module, part: self.spot(s, row).part, is_shown: false, is_form: by.imp != NONE)
                let found = self.assoc_type_of(s, place, NONE, of, item.b)?
                if found == NONE { Err(Fail.Open) } else { Ok(found) }
            }
            Kind.Slice => self.put_one(s, item, by),
            Kind.SliceMut => self.put_one(s, item, by),
            Kind.Ptr => self.put_one(s, item, by),
            Kind.LetPlace => self.put_one(s, item, by),
            Kind.InoutPlace => self.put_one(s, item, by),
            Kind.Lent => {
                let of = self.put(s, item.a, by)?
                self.lent(s, of)
            }
            Kind.Array => self.put_sized(s, item, by),
            Kind.Simd => self.put_sized(s, item, by),
            Kind.Mask => self.put_sized(s, item, by),
            _ => {
                let base = self.parts.len()
                let count = self.pool.list(item).len()
                for i in 0..count {
                    let part = self.pool.list(item)[checked i]
                    match self.put(s, part, by) {
                        Ok(made) => self.parts.push(made),
                        Err(fail) => {
                            self.parts.truncate(base)
                            return Err(fail)
                        }
                    }
                }
                Ok(self.ended(item.kind, item.a, base))
            }
        }
    }

    // What an iterator over elements of the type gives.
    pub fn lent(inout self, s: Sources, of: u32) -> Result[u32, Fail] {
        match self.is_copy(s, of) {
            Answer.Yes => Ok(of),
            Answer.No => Ok(self.pool.of_type(Kind.LetPlace, of)),
            Answer.Args => Ok(self.pool.of_type(Kind.Lent, of)),
            Answer.Unknown => Err(Fail.Open),
        }
    }

    fn put_one(inout self, s: Sources, item: types.Item, by: Subst) -> Result[u32, Fail] {
        let a = self.put(s, item.a, by)?
        Ok(self.pool.of_type(item.kind, a))
    }

    fn put_sized(inout self, s: Sources, item: types.Item, by: Subst) -> Result[u32, Fail] {
        let a = self.put(s, item.a, by)?
        let b = self.put(s, item.b, by)?
        if b == item.b || !self.is_value_id(b) { return Ok(self.pool.sized(item.kind, a, b)) }
        // The error of a value that is no length is where the type is written.
        match self.as_length(b) {
            Some(length) => Ok(self.pool.sized(item.kind, a, length)),
            None => {
                if self.pool.item(item.b).kind == Kind.Param { self.decls.mark(self.pool.item(item.b).a, decls.OPEN) }
                Err(Fail.Open)
            }
        }
    }
}
