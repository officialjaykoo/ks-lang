// Parameters whose arguments are values: `comptime N: usize` in `[..]`, and `comptime n: i64` among the others.
//
// Both are type parameters whose arguments are values of the pool. Nobody writes the arguments for the second kind in `[..]`: their
// numbers are behind those of the function, also those for `io: Io`, and a call makes them from its arguments.
//
// What a body does can depend on the values, so it is checked with some. Without type parameters each use checks it, and the first one
// that fails says why. With type parameters, or without a use, it is checked for itself: with the values of the first use, or with a few
// samples, of which one has to be right.
//
// The argument for a `T: SimdElem` is a type, but the body is checked with each of the ten types that a `Simd` can hold, and has to be
// right with all of them: what the methods of `Simd` take depends on the type.

use base.ids
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.body.check_bodies.BodyState
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.head_errors.ErrorKind
use check.decl.head_errors.HeadError
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.Spot
use check.body.hir
use check.body.instances
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// The numbers to try, as in Rust.
comptime let SAMPLES: Array[u32, 9] = [4, 8, 2, 16, 1, 0, 3, 32, 64]
// The types that a `Simd` can hold, in the order in which Rust tries them.
comptime let ELEMENTS: Array[u32, 10] = [check_types.I64, check_types.F64, check_types.U8, check_types.I8, check_types.I16, check_types.I32, check_types.U16, check_types.U32, check_types.U64, check_types.F32]
// The most sets of samples for one body.
comptime let MOST_SETS: usize = 200

impl Heads {
    // How many parameters of a function are `comptime n: T`.
    pub fn value_params(self, s: Sources, row: RowId) -> u32 {
        match self.facts_of(row) {
            Some(facts) => return facts.value_params,
            None => {}
        }
        if self.decls.rows[checked row].kind != NodeKind.Fn { return 0 }
        let at = self.spot(s, row)
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        var found = 0u32
        for p in 0..count { if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p)).kind == NodeKind.ComptimeParam { found += 1 } }
        found
    }

    // Whether one of the arguments of a function, or of the impl around it, is a value or an element of a `Simd`.
    pub fn has_values(self, s: Sources, row: RowId) -> bool {
        match self.facts_of(row) {
            Some(facts) => return facts.has_values,
            None => {}
        }
        if self.value_params(s, row) > 0 || self.has_generic(s, row, NodeKind.ComptimeGeneric) { return true }
        let owner = self.decls.rows[checked row].owner
        owner != NO_ROW && self.has_generic(s, owner, NodeKind.ComptimeGeneric)
    }

    // Whether one of them is a type, also that of an `io: Io` or a function.
    pub fn has_type_params(self, s: Sources, row: RowId) -> bool {
        if self.own_params(s, row).1 + self.fn_params(s, row) > 0 || self.has_generic(s, row, NodeKind.Generic) { return true }
        let owner = self.decls.rows[checked row].owner
        owner != NO_ROW && (self.decls.rows[checked owner].kind == NodeKind.Trait || self.has_generic(s, owner, NodeKind.Generic))
    }

    fn has_generic(self, s: Sources, row: RowId, kind: NodeKind) -> bool {
        let at = self.spot(s, row)
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        let module = self.decls.module(self.decls.rows[checked row])
        for g in 0..count {
            let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if generic.kind == kind { return true }
            if kind != NodeKind.ComptimeGeneric || generic.kind != NodeKind.Generic { continue }
            if self.is_element(s, at, module, generic) { return true }
        }
        false
    }

    fn is_element(self, s: Sources, at: Spot, module: ModuleId, generic: tree.Node) -> bool {
        self.any_of(s, at, module, generic.b, fn(of: RowId) -> bool => self.lang(s, of).0 == names.SIMD_ELEM)
    }

    // Whether one of them is a type with `SimdElem`, for which `i64` stands first.
    pub fn has_elements(self, s: Sources, row: RowId) -> bool {
        let at = self.spot(s, row)
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if generic.kind == NodeKind.Generic && self.is_element(s, at, self.decls.module(self.decls.rows[checked row]), generic) { return true }
        }
        let owner = self.decls.rows[checked row].owner
        owner != NO_ROW && self.decls.rows[checked owner].kind != NodeKind.Trait && self.has_elements(s, owner)
    }

    // The types for a parameter that is an element of a `Simd`: those with all its bounds. None for another parameter.
    pub fn elements(inout self, s: Sources, param: u32) -> Result[List[u32], Fail] {
        var found = List[u32].new()
        if !self.has_bound(s, param) { return Ok(found) }
        var rows = List[RowId].new()
        let _ = self.any_bound(s, param, fn [&rows](row: RowId) -> bool {
            rows.push(move row)
            false
        })
        for elem in ELEMENTS[..] {
            var fits = true
            for row in rows[..].iter() { if !bounds.implements(&self, s, row, elem)? { fits = false } }
            if fits { found.push(elem) }
        }
        Ok(found)
    }

    // The type of the values for a type parameter, or `NONE` if its arguments are types.
    pub fn type_of_values(inout self, s: Sources, param: check_types.Item) -> Result[u32, Fail] {
        if param.kind != Kind.Param || param.b == check_types.SELF { return Ok(NONE) }
        let at = self.spot(s, param.row())
        let id = self.generic(s.file(at.which), at, param.b)
        if id != NONE {
            let generic = s.file(at.which).tree.node(at.part, id)
            if generic.kind != NodeKind.ComptimeGeneric { return Ok(NONE) }
            if generic.b == NONE { return Ok(check_types.USIZE) }
            let quiet = Place(row: param.row(), module: self.decls.module(self.decls.rows[checked param.row()]), part: at.part, is_shown: false, is_form: false)
            return self.resolve(s, s.file(at.which), quiet, generic.b)
        }
        let (written, hidden) = self.own_params(s, param.row())
        if param.b < written + hidden { return Ok(NONE) }
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        var next = written + hidden
        for p in 0..count {
            if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p)).kind != NodeKind.ComptimeParam { continue }
            if next == param.b { return if p.to_usize() + 1 < self.of(param.row()).len() { Ok(self.of(param.row())[checked p.to_usize() + 1]) } else { Err(Fail.Open) } }
            next += 1
        }
        Ok(NONE)
    }

    // Sample values of a type. None if it has no such.
    fn samples(inout self, ty: u32) -> List[u32] {
        var found = List[u32].new()
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => {
                if ty == check_types.BOOL {
                    found.push(check_types.TRUE)
                    found.push(check_types.FALSE)
                } else if ty == check_types.CHAR {
                    for c in ['a', '0'][..] { found.push(self.pool.char_value(c)) }
                } else if ty == check_types.STR {
                    for text in ["a", ""][..] { found.push(self.pool.str_value(text)) }
                } else if ty == check_types.F32 || ty == check_types.F64 {
                    for n in SAMPLES[..] {
                        let x = n.to_f64()
                        found.push(self.pool.float(ty, unsafe { ptr_of(&x).cast[u64]().read() }))
                    }
                } else if ty >= check_types.I8 && ty <= check_types.USIZE {
                    for n in SAMPLES[..] { found.push(self.pool.int(ty, n.to_u128())) }
                }
            }
            Kind.Array => {
                let count = self.pool.int_bits(self.pool.item(item.b))
                if self.pool.item(item.b).kind != Kind.SmallInt { return found }
                for value in self.samples(item.a).into_iter() {
                    self.pool.start()
                    for _ in 0..count { self.pool.push(value) }
                    found.push(self.pool.end(Kind.ArrayValue, 0))
                }
            }
            Kind.Tuple => {
                var parts = List[List[u32]].new()
                var most = 0usize
                for i in 0..self.pool.list(item).len() {
                    let part = self.pool.list(item)[checked i]
                    let of = self.samples(part)
                    if of.is_empty() { return found }
                    if of.len() > most { most = of.len() }
                    parts.push(move of)
                }
                for i in 0..most {
                    self.pool.start()
                    for part in parts { if part.len() > 0 { self.pool.push(part[checked i % part.len()]) } }
                    found.push(self.pool.end(Kind.TupleValue, 0))
                }
            }
            _ => {}
        }
        found
    }

    // `ERROR` if the first such type is wrong, about which its declaration has an error.
    // The arguments of the first use of a function, or of the type of its impl: for a parameter `at` of its own item.
    fn first_use(inout self, s: Sources, row: RowId, own: u32, at: usize) -> u32 {
        let count = self.code.instances.list.len()
        for k in 0..count {
            let it_row = self.code.instances.list[checked k].row
            let it_item = self.code.instances.list[checked k].item
            if it_row != row || self.has_param(it_item) { continue }
            if self.pool.item(it_item).row() == row {
                let args = self.pool.list(self.pool.item(it_item))
                return if at < args.len() { args[at] } else { NONE }
            }
            match instances.of_item(&self, s, it_item) {
                Some(of) => match self.put(s, own, of.1) {
                    Ok(value) => if !self.has_param(value) { return value },
                    Err(_) => {}
                }
                None => {}
            }
        }
        let owner = self.decls.rows[checked row].owner
        if owner == NO_ROW || self.pool.item(own).row() != owner || self.of(owner).is_empty() { return NONE }
        let target = self.pool.item(self.of(owner)[checked 0])
        if target.kind != Kind.Declared { return NONE }
        for i in 0..self.pool.list(target).len() {
            if self.pool.list(target)[checked i] != own { continue }
            let param = self.pool.item(own)
            let takes_values = self.type_of_values(s, param).unwrap_or(NONE) != NONE
            for id in self.used_types(target.a).into_iter() {
                // One without a value is no use.
                let value = self.pool.list(self.pool.item(id))[checked i]
                if self.is_value_id(value) == takes_values { return if self.has_fields(s, id) { value } else { check_types.ERROR } }
            }
        }
        NONE
    }
}

impl Heads {
    // The types of a declaration without parameters in them that the heads, also wrong ones, and the bodies use, in the order of these. The pool also has
    // those of earlier texts, and its order says nothing.
    fn used_types(self, row: u32) -> List[u32] {
        var all = List[u32].new()
        var seen = List[bool].filled(self.pool.len(), false)
        for ty in self.named { self.push_used(ty, row, &seen, &all) }
        for i in 0..self.code.bodies.len() {
            for k in 0..self.code.bodies[i].locals.len() { self.push_used(self.code.bodies[i].locals[checked k].ty, row, &seen, &all) }
            for k in 0..self.code.bodies[i].nodes.len() { self.push_used(self.code.bodies[i].nodes[checked k].ty, row, &seen, &all) }
        }
        all
    }

    fn push_used(self, ty: u32, row: u32, inout seen: List[bool], inout all: List[u32]) {
        if ty.to_usize() >= seen.len() || seen[ty.to_usize()] { return }
        seen[ty.to_usize()] = true
        let item = self.pool.item(ty)
        if check_types.has_type(item.kind) { return self.push_used(item.a, row, &seen, &all) }
        if !check_types.has_list(item.kind) || item.kind == Kind.BigInt || item.kind == Kind.Float || item.kind == Kind.EnumValue { return }
        for part in self.pool.list(item) { self.push_used(part, row, &seen, &all) }
        if item.kind == Kind.Declared && item.a == row && !self.has_param(ty) { all.push(ty) }
    }
}

impl Checker {
    // Runs an argument that has to be known before the program runs.
    pub fn known_value(self, inout h: Heads, s: Sources, id: u32, want: u32) -> Result[(u32, u32), Fail] {
        let count = h.early.faults.len()
        let found = h.evaluate(s, self.place(), id, want)
        if found.is_err() && h.early.faults.len() > count {
            // It names a variable of the function.
            let last = h.early.faults[checked count]
            if last.kind == Wrong.Undefined && self.find_local(last.name).is_some() { h.early.faults[checked count].kind = Wrong.RuntimeVar }
        }
        found
    }

    // Notes a use of a function whose body is checked with its values, also in a body that is wrong.
    pub fn note_use(self, inout h: Heads, s: Sources, callee: u32) {
        let row = h.pool.item(callee).row()
        if h.decls.module(h.decls.rows[checked row]) != STD && !h.has_param(callee) && (h.has_values(s, row) || h.fn_params(s, row) > 0) { h.code.wanted.push(callee) }
    }

    // The arguments of a call for `comptime n: T`, behind those of the tuple `own`. `by` is what stands for the parameters around it.
    pub fn value_args(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, name: u32, row: RowId, skip: u32, own: u32, by: Subst, from: u32, count: u32) -> Result[u32, Fail] {
        if h.value_params(s, row) == 0 { return Ok(own) }
        let at = h.spot(s, row)
        let (first, params) = s.file(at.which).tree.inside(at.part, at.decl)
        if count + skip != params { return Err(self.wrong_count(Wrong.ArgCount, node, name, params - skip, count)) }
        var made = own
        for i in 0..count {
            let param = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, first + skip + i))
            if param.kind != NodeKind.ComptimeParam { continue }
            let g = self.given(f, f.tree.number(self.part, from + i))
            var with_own = by
            with_own.method = row
            with_own.own = made
            let want = h.put(s, h.of(row)[checked (skip + i).to_usize() + 1], with_own)?
            let (ty, value) = self.known_value(&h, s, g.value, want)?
            if ty != want {
                let place = self.node(f, g.node)
                var e = BodyError.new(Wrong.ParamValue, place.first, place.last)
                e.name = param.a
                e.ty = want
                e.ty2 = ty
                return Err(self.fail(e))
            }
            h.pool.start()
            for k in 0..h.pool.list(h.pool.item(made)).len() { h.pool.push(h.pool.list(h.pool.item(made))[checked k]) }
            h.pool.push(value)
            made = h.pool.end(Kind.Tuple, 0)
        }
        Ok(made)
    }

    // The body of a function for one use with values. If all its arguments are values, the first use that fails says why.
    pub fn body_for(inout self, inout h: Heads, s: Sources, row: RowId, by: Subst, is_shown: bool) -> Option[hir.Body] {
        let had = h.code.states[checked row]
        let is_first = had == BodyState.Unchecked || had == BodyState.Right
        let made = self.again(&h, s, row, by, is_shown || (is_first && !h.has_type_params(s, row)), had == BodyState.Unchecked && !is_shown)
        if is_first && !h.has_type_params(s, row) {
            h.code.states[checked row] = if made.is_some() { BodyState.Right } else if self.is_open { BodyState.Open } else { BodyState.Wrong }
            match made { Some(body) => check_bodies.note_facts(&h, body, row), None => {} }
        }
        made
    }

    // Drops the errors from `errors` and `of_heads` on that are about the values: samples are no real ones.
    fn drop_value_errors(inout self, inout h: Heads, errors: usize, of_heads: usize) {
        var kept = List[BodyError].new()
        for e in self.errors[checked errors..] { if !mistakes.is_about_values(e.kind) { kept.push(move e) } }
        self.errors.truncate(errors)
        self.errors.extend_from_slice(kept[..])
        var others = List[HeadError].new()
        for e in h.errors[checked of_heads..] {
            if e.kind != ErrorKind.InValue || !mistakes.is_about_values(h.early.faults[checked e.other.to_usize()].kind) { others.push(move e) }
        }
        h.errors.truncate(of_heads)
        h.errors.extend_from_slice(others[..])
    }

    // Checks a function for itself.
    fn check_with_samples(inout self, inout h: Heads, s: Sources, row: RowId) {
        let choices = match self.choices(&h, s, row) {
            Some(choices) => choices,
            None => {
                h.code.states[checked row] = BodyState.Open
                return
            }
        }
        var sets = 1usize
        var groups = 1usize
        for choice in choices { if choice.1 { groups *= choice.0.len() } else if sets < MOST_SETS { sets *= choice.0.len() } }
        if sets > MOST_SETS { sets = MOST_SETS }
        var state = BodyState.Right
        for group in 0..groups {
            let found = self.check_group(&h, s, row, choices[..], group, sets)
            if found == BodyState.Running { return }
            if found == BodyState.Open || state == BodyState.Right { state = found }
        }
        h.code.states[checked row] = state
    }

    // What each argument of a function can be, and whether the body has to be right with all of that. `None` if one can be nothing.
    pub fn choices(self, inout h: Heads, s: Sources, row: RowId) -> Option[List[(List[u32], bool)]] {
        let own = h.own_item(s, row)
        var choices = List[(List[u32], bool)].new()
        for i in 0..h.pool.list(h.pool.item(own)).len() {
            let arg = h.pool.list(h.pool.item(own))[checked i]
            var choice = List[u32].new()
            var is_element = false
            match h.type_of_values(s, h.pool.item(arg)) {
                Ok(ty) => {
                    if ty == NONE {
                        choice = h.elements(s, arg).unwrap_or(List.new())
                        is_element = h.has_bound(s, arg)
                        if !is_element { choice.push(arg) }
                    } else {
                        let used = h.first_use(s, row, arg, i)
                        if used == check_types.ERROR { return None }
                        if used != NONE { choice.push(used) } else { choice = h.samples(ty) }
                    }
                }
                Err(_) => {}
            }
            if choice.is_empty() { return None }
            choices.push((move choice, is_element))
        }
        Some(choices)
    }

    // Checks it with one choice for each element of a `Simd`, and all sets of values. `Running` if no such function can be made.
    fn check_group(inout self, inout h: Heads, s: Sources, row: RowId, choices: Slice[(List[u32], bool)], group: usize, sets: usize) -> BodyState {
        let (errors, of_heads) = (self.errors.len(), h.errors.len())
        // Those of the first set.
        var first = (List[BodyError].new(), List[HeadError].new())
        var state = BodyState.Wrong
        for set in 0..sets {
            // The last one changes with each set.
            var args = List[u32].new()
            var (rest, elements) = (set, group)
            for choice in choices.iter().rev() {
                let count = choice.0.len()
                args.push(choice.0[checked (if choice.1 { elements } else { rest }) % checked count])
                if choice.1 { elements /= checked count } else { rest /= checked count }
            }
            h.pool.start()
            for arg in args[..].iter().rev() { h.pool.push(arg) }
            let item = h.pool.end_row(Kind.FnItem, row)
            let by = match instances.of_item(&h, s, item) {
                Some(of) => of.1,
                None => return BodyState.Running,
            }
            let made = self.again(&h, s, row, by, true, true)
            match made { Some(body) => check_bodies.note_facts(&h, body, row), None => {} }
            self.drop_value_errors(&h, errors, of_heads)
            if self.is_open { state = BodyState.Open }
            if state != BodyState.Open && self.errors.len() == errors && h.errors.len() == of_heads { state = BodyState.Right }
            if set == 0 {
                first.0.extend_from_slice(self.errors[checked errors..])
                first.1.extend_from_slice(h.errors[checked of_heads..])
            }
            self.errors.truncate(errors)
            h.errors.truncate(of_heads)
            if state != BodyState.Wrong { break }
        }
        if state != BodyState.Wrong { return state }
        self.errors.extend_from_slice(first.0[..])
        h.errors.extend_from_slice(first.1[..])
        state
    }
}

// Checks the bodies that no use has checked, behind all uses.
pub fn check_rest(inout c: Checker, inout h: Heads, s: Sources) {
    for id in ids.rows(h.decls.first_of_program(s.std.len()), h.decls.end()) {
        if h.decls.rows[checked id].kind != NodeKind.Fn || h.code.states[checked id] != BodyState.Unchecked || !h.has_values(s, id) { continue }
        if !check_bodies.is_checked(&h, s, id) || h.has_attribute(s, id, names.TEST) { continue }
        let at = h.spot(s, id)
        if s.file(at.which).tree.number(at.part, at.decl.b + 3) != NONE { c.check_with_samples(&h, s, id) }
    }
}
