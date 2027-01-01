// `x.go()` for a `T: SimdElem + Q`: it is the `go` of `Q`, whatever else the type has that `T` stands for, as it is for a `T: Q`.
//
// The body is checked with each type that `T` can be and never with `T` itself, so its values have only the type that is there now, and
// `y.go()` for a `y: i64` looks the same where `T` is `i64`. When it matters for the first time, the function is checked two more times,
// with other types for each parameter: a value that has another one then too is a `T`. If only one type fits, another number stands in for it in
// one of the checks. A method that it does not have is called on a value of the right type there.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Op
use check.body.instances
use check.decl.lookup
use check.decl.lookup.Found
use check.decl.lookup.Method
use check.body.methods.Written
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NONE

// The calls of methods in a function while `choose` checks it.
@derive(Copy)
pub type Site {
    node: u32,
    name: u32,
    ty: u32,
}

impl Heads {
    // The only trait among the bounds of a parameter that has this method; `NO_ROW` with `false` if there is none, and with `true` if several have it.
    fn bound_with(self, s: Sources, param: u32, name: u32) -> (RowId, bool) {
        var found = NO_ROW
        var is_one = true
        let _ = self.any_bound(s, param, fn [&found, &is_one](row: RowId) -> bool {
            if self.method_of(row, name) != NO_ROW && row != found {
                if found != NO_ROW { is_one = false }
                found = row
            }
            false
        })
        if is_one { (found, false) } else { (NO_ROW, true) }
    }

    // Finds the trait of each call on a value of such a parameter in the function `row`, if a parameter can be two types.
    fn choose(inout self, s: Sources, row: RowId) {
        if !self.code.are_chosen.insert(row.clone()) { return }
        let before = self.set_aside()
        let around = self.code.sites_of
        var others = List[Site].new()
        swap(&others, &self.code.sites)
        self.by = None
        self.is_loose = false
        var c = self.checker()
        match c.choices(&self, s, row) {
            Some(choices) => {
                var all = choices
                var stands = List[(u32, u32)].new()
                for i in 0..all.len() {
                    if !all[i].1 || all[i].0.len() != 1 { continue }
                    let real = all[i].0[checked 0]
                    all[i].0.push(stand_in(real))
                    stands.push((stand_in(real), real))
                }
                swap(&stands, &self.code.stands)
                self.compare(&c, s, row, all)
                swap(&stands, &self.code.stands)
            }
            None => {}
        }
        self.early.spare.push(move c)
        swap(&others, &self.code.sites)
        self.code.sites_of = around
        self.set_back(before)
    }

    fn compare(inout self, inout c: Checker, s: Sources, row: RowId, choices: List[(List[u32], bool)]) {
        // Values are samples, and the body can be wrong with the first ones.
        for set in 0usize..4 {
            var sides = (List[u32].new(), List[u32].new())
            var number = 0usize
            for choice in choices {
                let n = choice.0.len()
                if choice.1 {
                    // Two parameters get other pairs as long as there are enough types.
                    sides.0.push(choice.0[number % checked n])
                    sides.1.push(choice.0[(number + 1) % checked n])
                    number += 1
                } else {
                    sides.0.push(choice.0[set % checked n])
                    sides.1.push(choice.0[set % checked n])
                }
            }
            let (first, is_first_right) = self.sites_with(&c, s, row, sides.0)
            let (other, is_other_right) = self.sites_with(&c, s, row, sides.1)
            let own = self.own_item(s, row)
            for site in first {
                let there = match other.iter().find(fn(o) => o.node == site.node) {
                    Some(there) => there.ty,
                    None => continue,
                }
                for i in 0..choices.len() {
                    if !choices[i].1 || site.ty == there || sides.0[checked i] != site.ty || sides.1[checked i] != there { continue }
                    let param = self.pool.list(self.pool.item(own))[checked i]
                    let (of, are_several) = self.bound_with(s, param, site.name)
                    if of == NO_ROW && !are_several { continue }
                    let at = row.with(site.node)
                    // `NONE` is for a value of which nobody can say whose method is meant.
                    let had = self.code.chosen.get(at).unwrap_or(of.n)
                    let _ = self.code.chosen.insert(at, if had == of.n { of.n } else { NONE })
                }
            }
            if is_first_right && is_other_right { return }
        }
    }

    // The calls in the body with these arguments, and whether it is right.
    fn sites_with(inout self, inout c: Checker, s: Sources, row: RowId, args: List[u32]) -> (List[Site], bool) {
        self.pool.start()
        for arg in args { self.pool.push(arg) }
        let item = self.pool.end_row(Kind.FnItem, row)
        let by = match instances.of_item(&self, s, item) {
            Some(of) => of.1,
            None => return (List.new(), true),
        }
        self.code.sites_of = row
        self.code.sites.clear()
        let is_right = c.again(&self, s, row, by, false, true).is_some()
        c.is_open = false
        self.code.sites_of = NO_ROW
        var found = List[Site].new()
        swap(&found, &self.code.sites)
        (found, is_right)
    }
}

impl Checker {
    // What a call of a method of a number is, where lookup found `method`, the first of `are_several` or the only one.
    pub fn of_element(self, inout h: Heads, s: Sources, c: Written, made: u32, ty: u32, method: Method, are_several: bool) -> Result[Found, Fail] {
        let found = if are_several { Found.Several(method) } else { Found.One(method) }
        if self.module == STD || !bounds.is_simd_elem(ty) { return Ok(found) }
        let row = self.body.row
        let is_choosing = h.code.sites_of == row
        if is_choosing {
            h.code.sites.push(Site(node: c.id, name: c.name, ty: ty))
        } else if !are_several && h.decls.module(h.decls.rows[checked (if method.of == NO_ROW { method.row } else { method.of })]) == STD {
            // Then no trait of the program has it, and std has it once.
            return Ok(found)
        }
        let own = h.own_item(s, row)
        for i in 0..h.pool.list(h.pool.item(own)).len() {
            let param = h.pool.list(h.pool.item(own))[checked i]
            if !h.has_bound(s, param) || h.here(s, param)? != ty { continue }
            let (of, is_unclear) = h.bound_with(s, param, c.name)
            if (of == NO_ROW && !is_unclear) || (of == method.of && !are_several) { continue }
            // The two checks only have to get through the body.
            if is_choosing { return Ok(of_trait(h, s, of, ty, c.name, found)) }
            h.choose(s, row)
            match h.code.chosen.get(row.with(c.id)) {
                Some(of) => return Ok(of_trait(h, s, RowId(n: of), ty, c.name, Found.Several(method))),
                None => {}
            }
            if h.elements(s, param)?.len() >= 2 { continue }
            // The check with the other type may not have come this far, but a parameter `x: T` is sure.
            let node = self.body.node(made)
            let is_written = node.op == Op.Local && node.a < self.body.params && h.of(row).len() == self.body.params.to_usize() + 1 && h.of(row)[checked node.a.to_usize() + 1] == param
            return Ok(if is_written { of_trait(h, s, of, ty, c.name, Found.Several(method)) } else { Found.Several(method) })
        }
        Ok(found)
    }

    // While the calls are looked for: the type that `ty` stands in for, where `ty` has no such method. Or `NONE`.
    pub fn stands_for(self, inout h: Heads, s: Sources, c: Written, ty: u32) -> Result[u32, Fail] {
        let row = self.body.row
        if h.code.sites_of != row { return Ok(NONE) }
        let own = h.own_item(s, row)
        for n in 0..h.code.stands.len() {
            let (other, real) = h.code.stands[checked n]
            if other != ty { continue }
            for i in 0..h.pool.list(h.pool.item(own)).len() {
                let param = h.pool.list(h.pool.item(own))[checked i]
                if !h.has_bound(s, param) || h.here(s, param)? != ty || h.bound_with(s, param, c.name).0 == NO_ROW { continue }
                h.code.sites.push(Site(node: c.id, name: c.name, ty: ty))
                return Ok(real)
            }
        }
        Ok(NONE)
    }
}

// Another number that can do about the same.
fn stand_in(ty: u32) -> u32 {
    if ty == check_types.F64 { check_types.F32 } else if ty == check_types.F32 { check_types.F64 } else if ty == check_types.U64 { check_types.U32 } else if ty == check_types.U8 || ty == check_types.U16 || ty == check_types.U32 { check_types.U64 } else if ty == check_types.I64 { check_types.I32 } else { check_types.I64 }
}

fn of_trait(h: Heads, s: Sources, of: RowId, ty: u32, name: u32, other: Found) -> Found {
    if of == NO_ROW { return other }
    match lookup.of_trait(h, s, of, ty, name) {
        Some(method) => Found.One(method),
        None => other,
    }
}
