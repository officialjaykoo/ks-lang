// Puts types in for the parameters of a type.

use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use check.decl.decls
use check.ty.abilities.Answer
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NONE

// What stands for the parameters in a type. A part that is not there has `NONE` for its row.
@derive(Copy)
pub type Subst {
    // Where the type is written: std does not see the impls of a program.
    pub module: ModuleId,
    // The parameters of `row` are the arguments of the type `of`.
    pub row: RowId,
    pub of: u32,
    // `Self` of the trait `of_trait` is `this`, whose impl of it is `imp`.
    pub of_trait: RowId,
    pub this: u32,
    pub imp: RowId,
    // The parameters of `method` are those of `other`.
    pub method: RowId,
    pub other: u32,
    // Or they are in this tuple, if it is not `NONE`.
    pub own: u32,
}

impl Heads {
    // Whether a type parameter is in the type.
    pub fn has_param(self, ty: u32) -> bool {
        self.pool.has_param(ty)
    }

    // The type with the arguments of `of`, a `Declared` or `FnItem`, for the parameters of its row. `None` if that is not known yet.
    pub fn replaced(inout self, s: Sources, ty: u32, of: u32) -> Option[u32] {
        if !self.has_param(ty) { return Some(ty) }
        let row = self.pool.item(of).row()
        let module = self.decls.module(self.decls.rows[checked row])
        self.put(s, ty, Subst(module: module, row: row, of: of, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: NO_ROW, other: NONE, own: NONE)).ok()
    }

    // The type with something else for its parameters. An associated type of one is then looked up.
    pub fn put(inout self, s: Sources, ty: u32, by: Subst) -> Result[u32, Fail] {
        if !self.has_param(ty) { return Ok(ty) }
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Param => {
                if by.own != NONE && item.row() == by.method {
                    let args = self.pool.list(self.pool.item(by.own))
                    return if item.b.to_usize() < args.len() { Ok(args[checked item.b.to_usize()]) } else { Err(Fail.Open) }
                }
                if item.row() == by.method { return Ok(self.pool.pair(Kind.Param, by.other, item.b)) }
                if item.row() == by.of_trait && item.b == check_types.SELF { return Ok(by.this) }
                if item.row() != by.row { return Ok(ty) }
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
                if by.imp != NO_ROW && base.kind == Kind.Param && base.row() == by.of_trait && base.b == check_types.SELF {
                    let member = self.assoc_of(by.imp, item.b)
                    if member != NO_ROW { return self.value_of(s, member, true) }
                }
                let of = self.put(s, item.a, by)?
                let kind = self.pool.item(of).kind
                if kind == Kind.Param || kind == Kind.Member {
                    let fixed = if by.imp == NO_ROW { self.fixed_member(s, self.pool.item(of), item.b)? } else { NONE }
                    return Ok(if fixed != NONE { fixed } else { self.pool.pair(Kind.Member, of, item.b) })
                }
                let row = if by.row != NO_ROW { by.row } else if by.imp != NO_ROW { by.imp } else { by.method }
                let place = Place(row: row, module: by.module, part: self.spot(s, row).part, is_shown: false, is_form: by.imp != NO_ROW)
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
                let made = self.ended(item.kind, item.a, base)
                if item.kind == Kind.Later && !self.has_param(made) { self.value_of_later(s, made) } else { Ok(made) }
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

    fn put_one(inout self, s: Sources, item: check_types.Item, by: Subst) -> Result[u32, Fail] {
        let a = self.put(s, item.a, by)?
        Ok(self.pool.of_type(item.kind, a))
    }

    fn put_sized(inout self, s: Sources, item: check_types.Item, by: Subst) -> Result[u32, Fail] {
        let a = self.put(s, item.a, by)?
        let b = self.put(s, item.b, by)?
        if b == item.b || !self.is_value_id(b) { return Ok(self.pool.sized(item.kind, a, b)) }
        // The error of a value that is no length is where the type is written.
        match self.as_length(b) {
            Some(length) => Ok(self.pool.sized(item.kind, a, length)),
            None => {
                if self.pool.item(item.b).kind == Kind.Param { self.decls.mark(self.pool.item(item.b).row(), decls.OPEN) }
                Err(Fail.Open)
            }
        }
    }
}
