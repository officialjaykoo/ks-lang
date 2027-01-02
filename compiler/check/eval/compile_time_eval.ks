// What runs at compile time: when, and with which functions. `machine.ks` runs it.
//
// The value of each constant is made once, before the heads and bodies are checked: in the order of the program, but one that another
// constant needs is made when that asks for it. Those of std are only made when something asks for them. An expression in a type or in a body
// runs when the check reaches it. Before it runs, all functions that it reaches are checked, with a `Checker` of their own each, so
// this can happen in the middle of a body.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.body.check_bodies.BodyState
use check.body.check_bodies.Checker
use check.decl.decls
use check.decl.decls.STD
use check.body.derived
use check.body.check_exprs
use check.decl.head_errors.ErrorKind
use check.decl.head_errors.HeadError
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.hir
use check.body.hir.Body
use check.body.hir.Op
use check.body.instances
use check.eval.run_at_compile_time
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use parse.tree.NONE

// What the heads need for the check of bodies in between.
pub type Early {
    // By the row of a constant.
    values: Map[u32, u32],
    // Whether the values of constants are made by now, or are being made.
    pub is_ready: bool,
    // The constants that are being made, each for the one before it.
    making: List[RowId],
    // The functions of the program that are being checked for one, each with the count of `making` then.
    checking: List[(RowId, usize)],
    // The errors of those that were made for another one: what asked may be tried again without its own errors.
    pub held: List[HeadError],
    // Checkers that nobody uses now.
    pub spare: List[Checker],
    // The number of the body of each `FnItem` that an expression reached.
    bodies: Map[u32, u32],
    // Those that are being made.
    running: Set[u32],
    // The value of each `Later` whose arguments are known: after the check, nothing can run any more. The last ones were not brought to another pool.
    pub laters: Map[u32, u32],
    pub new_laters: List[(u32, u32)],
    // The errors of `ErrorKind.InValue`.
    pub faults: List[BodyError],
    // `Bodies.missing` for these.
    pub missing: List[u32],
}

impl Early {
    // The value of a constant that has one.
    pub fn value(self, row: RowId) -> Option[u32] {
        self.values.get(row.n)
    }

    // Without what is only for the errors.
    pub fn for_thread(self) -> Early {
        Early(values: self.values.clone(), is_ready: self.is_ready, making: List.new(), checking: List.new(), held: List.new(), spare: List.new(), bodies: self.bodies.clone(), running: Set.new(), laters: self.laters.clone(), new_laters: List.new(), faults: List.new(), missing: List.new())
    }

    pub fn new() -> Early {
        Early(values: Map.new(), is_ready: false, making: List.new(), checking: List.new(), held: List.new(), spare: List.new(), bodies: Map.new(), running: Set.new(), laters: Map.new(), new_laters: List.new(), faults: List.new(), missing: List.new())
    }
}

// What is set aside while something else is checked in between.
@derive(Copy)
type Aside {
    by: Option[Subst],
    notes: bool,
    needs: State,
    is_loose: bool,
}

impl Heads {
    // A body that is checked, or that is being run.
    pub fn body(self, number: u32) -> let Body {
        self.code.bodies[checked number.to_usize()]
    }

    // Whether the function ran at compile time, or could have.
    pub fn runs_early(self, row: RowId) -> bool {
        self.early.bodies.iter().any(fn(e) => self.pool.item(e.0).row() == row)
    }

    pub fn set_aside(inout self) -> Aside {
        let before = Aside(by: self.by, notes: self.notes, needs: self.needs, is_loose: self.is_loose)
        self.notes = false
        self.needs = State.Right
        before
    }

    pub fn set_back(inout self, before: Aside) {
        self.by = before.by
        self.notes = before.notes
        self.needs = before.needs
        self.is_loose = before.is_loose
    }

    // The value of a constant and its type, made now if it is not there. `None` if it has none.
    pub fn constant_of(inout self, s: Sources, row: RowId) -> Result[Option[(u32, u32)], Fail] {
        if row == NO_ROW { return Ok(None) }
        if !self.early.is_ready { return Err(Fail.Open) }
        if self.state(row) == State.Running { return Err(self.needs_itself(s, row)) }
        let is_std = self.decls.module(self.decls.rows[checked row]) == STD
        if self.state(row) == State.New {
            let count = self.errors.len()
            let before = self.set_aside()
            self.is_loose = false
            let _ = self.ask_row(s, row)
            self.set_back(before)
            if !is_std { while self.errors.len() > count { self.early.held.push(self.errors.pop().unwrap()) } }
        }
        let state = self.state(row)
        if state == State.Open { return Err(Fail.Open) }
        // Its error is there.
        if state == State.Wrong && !is_std { return Err(Fail.Reported) }
        if state != State.Right && state != State.NoViews { return Ok(None) }
        match self.early.values.get(row.n) {
            Some(value) => Ok(Some((self.of(row)[checked 0], value))),
            None => Err(Fail.Open),
        }
    }

    // The error for constants that need each other in a circle, at the first of them that was asked for.
    fn needs_itself(inout self, s: Sources, row: RowId) -> Fail {
        if self.early.faults.iter().any(fn(e) => e.kind == Wrong.ConstantCircle && e.row == row) { return Fail.Reported }
        let from = self.early.making.iter().position(fn(of) => of == row).unwrap_or(0)
        let at = self.spot(s, row)
        var e = BodyError.new(Wrong.ConstantCircle, at.decl.first, at.decl.last)
        e.name = self.decls.rows[checked row].name
        e.number = self.code.missing.len().wrapping_to_u32()
        for of in self.early.making[checked from..] { self.code.missing.push(self.decls.rows[checked of].name) }
        e.other = (self.early.making.len() - from).wrapping_to_u32()
        let id = s.file(at.which).tree.number(at.part, at.decl.b + 1)
        self.fault(Place(row: row, module: self.decls.module(self.decls.rows[checked row]), part: at.part, is_shown: true, is_form: false), id, e)
    }

    // The type and value of `comptime let NAME: type = value`.
    pub fn constant(inout self, s: Sources, file: File, at: Place, decl: tree.Node) -> Result[u32, Fail] {
        self.early.making.push(at.row.clone())
        let made = self.constant_now(s, file, at, decl)
        let _ = self.early.making.pop()
        made
    }

    fn constant_now(inout self, s: Sources, file: File, at: Place, decl: tree.Node) -> Result[u32, Fail] {
        let node = file.tree.number(at.part, decl.b)
        let wanted = if node == NONE { NONE } else { self.resolve(s, file, at, node)? }
        let id = file.tree.number(at.part, decl.b + 1)
        let (ty, value) = self.evaluate(s, at, id, wanted)?
        if wanted != NONE && ty != wanted {
            let written = file.tree.node(at.part, id)
            var e = BodyError.new(Wrong.ConstantType, written.first, written.last)
            e.name = decl.a
            e.ty = ty
            e.ty2 = wanted
            return Err(self.fault(at, id, e))
        }
        self.parts.push(ty)
        let _ = self.early.values.insert(at.row.n, value)
        Ok(0)
    }

    pub fn comptime_block(inout self, s: Sources, at: Place, decl: tree.Node) -> Result[u32, Fail] {
        let _ = self.evaluate(s, at, decl.a, NONE)?
        Ok(0)
    }

    // Records an error of an expression that runs at compile time.
    pub fn fault(inout self, at: Place, id: u32, e: BodyError) -> Fail {
        if !at.is_shown { return Fail.Reported }
        if !self.unsure.is_empty() && self.names_one(e, fn(n: u32) -> bool => self.unsure.contains(n)) { return Fail.Open }
        if !self.decls.broken.is_empty() && self.names_one(e, fn(n: u32) -> bool => self.decls.is_broken(n)) { return Fail.Reported }
        var made = e
        if made.row == NO_ROW { made.row = at.row }
        self.early.faults.push(move made)
        let number = self.early.faults.len().wrapping_to_u32() - 1
        self.errors.push(HeadError(from: NONE, to: NONE, kind: ErrorKind.InValue, row: at.row, node: id, name: e.name, other: number, ty: check_types.ERROR, fix: NONE, is_of_instance: self.by.is_some()))
        Fail.Reported
    }

    // Whether one of the names in the message is such a name.
    pub fn names_one(self, e: BodyError, is_one: fn(u32) -> bool) -> bool {
        is_one(e.name) || (e.ty != check_types.ERROR && self.has_name(e.ty, is_one)) || (e.ty2 != check_types.ERROR && has_types(e.kind) && self.has_name(e.ty2, is_one))
    }

    // The type and the value of an expression or block at a node, which is written in this place.
    pub fn evaluate(inout self, s: Sources, at: Place, id: u32, want: u32) -> Result[(u32, u32), Fail] {
        if !self.early.is_ready { return Err(Fail.Open) }
        let before = self.set_aside()
        var c = self.checker()
        let root = c.expression(&self, s, at, id, want)
        var fault = c.take_fault(&self)
        var body = Body.new(at.row)
        swap(&body, &c.body)
        self.early.spare.push(move c)
        let made = match root {
            Ok(root) => self.run(s, move body, root, &fault),
            Err(fail) => Err(fail),
        }
        self.set_back(before)
        match made {
            Err(Fail.Reported) => match fault {
                Some(e) => Err(self.fault(at, id, e)),
                None => made,
            },
            _ => made,
        }
    }

    fn run(inout self, s: Sources, move body: Body, root: u32, inout fault: Option[BodyError]) -> Result[(u32, u32), Fail] {
        let ty = body.node(root).ty
        let is_plain = is_arithmetic(body, root)
        let number = self.code.bodies.len().wrapping_to_u32()
        self.code.bodies.push(move body)
        if !is_plain { self.reach_bodies(s, number) }
        let value = run_at_compile_time.run(&self, s, number, root, ty, &fault)
        // Else it stays: what it needs is a part of the program.
        if is_plain { let _ = self.code.bodies.pop() }
        Ok((ty, value?))
    }

    pub fn checker(inout self) -> Checker {
        match self.early.spare.pop() {
            Some(c) => c,
            None => Checker.new(self),
        }
    }

    // Checks all functions that a body reaches, whether they run or not.
    fn reach_bodies(inout self, s: Sources, first: u32) {
        // Those that this body reaches, and the numbers in it of the ones whose own calls are not looked at yet.
        var (all, next) = (instances.Instances.new(), List[u32].new())
        all.add(NONE, self.body(first).row, first)
        next.push(0)
        loop {
            let asker = match next.pop() {
                Some(asker) => asker,
                None => return,
            }
            let number = all.list[checked asker.to_usize()].number
            for i in 0..self.body(number).nodes.len() {
                let node = self.body(number).nodes[checked i]
                if (node.op != Op.Call && node.op != Op.Function) || self.early.bodies.contains_key(node.a) || self.has_param(node.a) { continue }
                let row = self.pool.item(node.a).row()
                let depth = instances.depth_of_all(&self, s, node.a)
                if !all.follow(node.a, row, asker, depth, self.decls.module(self.decls.rows[checked row]) == STD) {
                    if self.code.instances.endless.insert(row.n) {
                        var c = self.checker()
                        c.says_endless(self, s, row, all.grows)
                        c.hand_over(&self)
                        self.early.spare.push(move c)
                    }
                    continue
                }
                let made = self.make_body(s, node.a)
                if made == NONE { continue }
                let _ = self.early.bodies.insert(node.a, made)
                let place = all.list.len() - 1
                all.list[checked place].number = made
                next.push(place.wrapping_to_u32())
            }
        }
    }

    // The number of the body of a function, checked now if it is not there. `NONE` if it has none.
    fn make_body(inout self, s: Sources, item: u32) -> u32 {
        let (row, by) = match instances.of_item(&self, s, item) {
            Some(of) => of,
            None => {
                if !derived.is_made(&self, s, item) { return NONE }
                let before = self.set_aside()
                self.by = None
                self.is_loose = false
                var c = self.checker()
                let made = instances.body_of(&c, &self, s, item)
                self.early.spare.push(move c)
                self.set_back(before)
                return made
            }
        }
        let is_std = self.decls.module(self.decls.rows[checked row]) == STD
        if !self.early.running.insert(item) { return NONE }
        let before = self.set_aside()
        self.by = None
        self.is_loose = false
        var c = self.checker()
        if !is_std && self.code.states[checked row] == BodyState.Unchecked {
            self.early.checking.push((row, self.early.making.len()))
            check_bodies.check_one(&c, &self, s, row)
            let _ = self.early.checking.pop()
        }
        let made = if !is_std && self.is_alone(s, row) { self.code.numbers[checked row] } else { instances.make(&c, &self, s, item, row, by) }
        self.early.spare.push(move c)
        self.set_back(before)
        let _ = self.early.running.remove(item)
        made
    }

    // The body of a function that is called now. `None` if it is not there yet, because it is being checked.
    pub fn ready_body(inout self, s: Sources, item: u32) -> Result[Option[u32], Fail] {
        match self.early.bodies.get(item) {
            Some(number) => return Ok(Some(number)),
            None => {}
        }
        let row = match instances.of_item(&self, s, item) {
            Some(of) => of.0,
            None => return Err(if derived.is_made(&self, s, item) { Fail.Reported } else { Fail.Open }),
        }
        if self.code.instances.endless.contains(row.n) { return Err(Fail.Reported) }
        match self.code.states[checked row] {
            BodyState.Running => {
                // It names a constant that is made by calling it.
                let count = self.early.making.len()
                if !self.early.checking.iter().any(fn(of) => of.0 == row && of.1 < count) { return Ok(None) }
                let last = self.early.making[checked count - 1]
                Err(self.needs_itself(s, last))
            }
            BodyState.Wrong => Err(Fail.Reported),
            BodyState.Unchecked => Err(if self.state(row) == State.Wrong && self.is_alone(s, row) { Fail.Reported } else { Fail.Open }),
            _ => Err(Fail.Open),
        }
    }

    // `n` as the length of an array: a number of any integer type that is not negative. `None` for other values.
    pub fn as_length(inout self, value: u32) -> Option[u32] {
        let item = self.pool.item(value)
        if (item.kind != Kind.SmallInt && item.kind != Kind.BigInt) || !check_exprs.is_int(item.a) { return None }
        let bits = self.pool.int_bits(item)
        // One from 2^63 on is a difference below 0.
        if bits >> 63u128 != 0 { None } else { Some(self.pool.int(check_types.USIZE, bits)) }
    }

    // The type of a value, or `ERROR` for an empty array.
    pub fn type_of_value(inout self, value: u32) -> u32 {
        let item = self.pool.item(value)
        match item.kind {
            Kind.SmallInt => item.a,
            Kind.BigInt => item.a,
            Kind.Float => item.a,
            Kind.TypeValue => item.a,
            Kind.EnumValue => item.a,
            Kind.StrValue => check_types.STR,
            Kind.CharValue => check_types.CHAR,
            Kind.Fixed => if value == check_types.UNIT_VALUE { check_types.UNIT } else { check_types.BOOL },
            Kind.ArrayValue => {
                let count = self.pool.list(item).len()
                if count == 0 { return check_types.ERROR }
                let of = self.type_of_value(self.pool.list(item)[checked 0])
                let len = self.pool.int(check_types.USIZE, count.to_u128())
                if of == check_types.ERROR { of } else { self.pool.sized(Kind.Array, of, len) }
            }
            Kind.TupleValue => {
                let base = self.parts.len()
                for i in 0..self.pool.list(item).len() {
                    let of = self.type_of_value(self.pool.list(item)[checked i])
                    self.parts.push(of)
                }
                self.ended(Kind.Tuple, 0, base)
            }
            _ => check_types.ERROR,
        }
    }
}

impl Checker {
    // Checks an expression or block that is written in this place, for itself. The first error ends the check, and is `pending`.
    fn expression(inout self, inout h: Heads, s: Sources, at: Place, id: u32, want: u32) -> Result[u32, Fail] {
        let which = h.decls.rows[checked at.row].file
        self.start(h, at.row, which, at.part)
        self.flags = check_bodies.IN_PEEK | check_bodies.IN_EARLY
        self.varies = !h.is_alone(s, at.row)
        self.is_instance = self.varies
        self.body.result = if want == NONE { check_types.UNIT } else { want }
        let marked = self.marked.len()
        let made = self.expr(&h, s, s.file(which), id, want)
        self.marked.truncate(marked)
        self.clear()
        match made {
            Err(Fail.Reported) => if self.is_open { Err(Fail.Open) } else { made },
            _ => made,
        }
    }

    // The error that is `pending`, for the errors of the program.
    fn take_fault(inout self, inout h: Heads) -> Option[BodyError] {
        var e = self.pending
        self.pending = None
        match e {
            Some(found) => {
                var moved = found
                if has_missing(found.kind) { moved.number += h.code.missing.len().wrapping_to_u32() }
                e = Some(moved)
            }
            None => {}
        }
        h.code.missing.extend_from_slice(self.missing[..])
        self.missing.clear()
        e
    }

    // Gives all errors of bodies, and what is said for them, to those of the program.
    pub fn hand_over(inout self, inout h: Heads) {
        let start = h.code.missing.len().wrapping_to_u32()
        for i in 0..self.errors.len() {
            var e = self.errors[i]
            if has_missing(e.kind) { e.number += start }
            h.code.errors.push(move e)
        }
        self.errors.clear()
        h.code.missing.extend_from_slice(self.missing[..])
        self.missing.clear()
        h.code.marked.extend_from_slice(self.marked[..])
        self.marked.clear()
    }

    // A constant, or what a `comptime` parameter is, as an expression.
    pub fn value_node(inout self, value: u32, ty: u32, node: tree.Node) -> u32 {
        if value == check_types.TRUE || value == check_types.FALSE { return self.add(Op.Bool, if value == check_types.TRUE { 1 } else { 0 }, 0, check_types.BOOL, node) }
        if value == check_types.UNIT_VALUE { return self.add(Op.Unit, 0, 0, check_types.UNIT, node) }
        self.add(Op.Value, value, 0, ty, node)
    }

    // What a name stands for that is known before the program runs, as an expression, or `NONE`.
    pub fn named_value(inout self, inout h: Heads, s: Sources, f: File, id: u32, name: u32, qualifier: u32, node: tree.Node) -> Result[u32, Fail] {
        if qualifier == names.NO_NAME {
            let (value, ty) = self.param_value(&h, s, f, name)?
            if value != NONE { return Ok(self.value_node(value, ty, node)) }
        }
        let row = h.find_constant(s, self.place(), id, name, qualifier)?
        match h.constant_of(s, row)? {
            Some((ty, value)) => {
                if h.code.record_syms && row != NO_ROW {
                    self.note_sym_tok(&h, f, node.last, SymTarget(kind: SymKind.Decl, row: row, index: 0, name: name), false)
                }
                return Ok(self.value_node(value, ty, node))
            }
            None => {}
        }
        let grow = h.find_extern_global(s, self.place(), id, name, qualifier)?
        if grow == NO_ROW { return Ok(NONE) }
        if self.flags & check_bodies.IN_UNSAFE == 0 { return Err(self.wrong_name(Wrong.UnsafeGlobal, node, name)) }
        let state = h.ask(s, grow)
        if state == State.Wrong { return Err(Fail.Reported) }
        if state != State.Right { return Err(Fail.Open) }
        if h.code.record_syms {
            self.note_sym_tok(&h, f, node.last, SymTarget(kind: SymKind.Decl, row: grow, index: 0, name: name), false)
        }
        let elem_ty = h.of(grow)[checked 0]
        let ptr_ty = h.pool.of_type(Kind.Ptr, elem_ty)
        Ok(self.add(Op.ExternGlobal, grow.n, ptr_ty, elem_ty, node))
    }

    // What stands for a `comptime` parameter, and its type, or `NONE`.
    pub fn param_value(self, inout h: Heads, s: Sources, f: File, name: u32) -> Result[(u32, u32), Fail] {
        let (row, number) = h.param_of(f, self.body.row, name)
        if row == NO_ROW { return Ok((NONE, check_types.ERROR)) }
        let param = h.pool.param(row, number)
        let made = h.here(s, param)?
        if made == param || h.pool.item(made).kind == Kind.Param {
            // It is not known in a body that is checked for all values.
            return if h.type_of_values(s, h.pool.item(param))? != NONE { Err(Fail.Open) } else { Ok((NONE, check_types.ERROR)) }
        }
        let ty = h.type_of_value(made)
        if ty != check_types.ERROR { return Ok((made, ty)) }
        if h.pool.item(made).kind == Kind.ArrayValue { Err(Fail.Open) } else { Ok((NONE, check_types.ERROR)) }
    }

    // `comptime { .. }` in a body.
    pub fn comptime_value(inout self, inout h: Heads, s: Sources, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let (ty, value) = self.known_value(&h, s, node.a, want)?
        Ok(self.value_node(value, ty, node))
    }

    // The value and type of a constant, a `comptime` parameter or a part of one, or `NONE` if it is not known before the program runs.
    pub fn known_part(inout self, inout h: Heads, s: Sources, f: File, id: u32) -> Result[(u32, u32), Fail] {
        let unknown = (NONE, NONE)
        if self.is_standing(id) { return Ok(unknown) }
        let node = self.node(f, id)
        if node.kind == NodeKind.Name {
            if self.find_local(node.a).is_some() { return Ok(unknown) }
            let (value, ty) = self.param_value(&h, s, f, node.a)?
            if value != NONE { return Ok((value, ty)) }
            return self.constant_value(&h, s, NONE, node.a, names.NO_NAME)
        }
        if node.kind != NodeKind.Field && node.kind != NodeKind.TupleField && node.kind != NodeKind.Index { return Ok(unknown) }
        let base = self.node(f, node.a)
        if node.kind == NodeKind.Field && base.kind == NodeKind.Name && self.names_module(h, base.a) { return self.constant_value(&h, s, id, node.b, base.a) }
        let (value, ty) = self.known_part(&h, s, f, node.a)?
        if value == NONE { return Ok(unknown) }
        let item = h.pool.item(value)
        let of = h.pool.item(ty)
        if node.kind == NodeKind.Field {
            if item.kind != Kind.TypeValue { return Ok(unknown) }
            let field = match h.member_of(s, of.row(), node.b) {
                Some(field) => field,
                None => return Ok(unknown),
            }
            if !field.is_pub && h.decls.module(h.decls.rows[checked of.row()]) != self.module { return Err(self.private_field(of.row(), node.b, node)) }
            return Ok((h.pool.list(item)[checked field.number.to_usize()], h.field(s, ty, field.number.to_usize())?))
        }
        if node.kind == NodeKind.TupleField {
            let number = self.int_lit(f, node.last).value
            if item.kind != Kind.TupleValue || number >= h.pool.list(item).len().to_u128() { return Ok(unknown) }
            return Ok((h.pool.list(item)[checked number.wrapping_to_usize()], h.pool.list(of)[checked number.wrapping_to_usize()]))
        }
        if item.kind != Kind.ArrayValue { return Ok(unknown) }
        // The common case that is not known.
        let index = self.node(f, node.b)
        if index.kind == NodeKind.Name && self.find_local(index.a).is_some() { return Ok(unknown) }
        var at = self.place()
        at.is_shown = false
        let count = h.error_count()
        let found = h.evaluate(s, at, node.b, check_types.USIZE)
        h.hide_from(count, self.body.row)
        match found {
            Ok((_, number)) => match h.as_length(number) {
                Some(number) => self.element_value(&h, value, ty, number, if base.kind == NodeKind.Name { base.a } else { names.NO_NAME }, node),
                None => Ok(unknown),
            },
            Err(Fail.Open) => Err(Fail.Open),
            Err(_) => Ok(unknown),
        }
    }

    fn constant_value(inout self, inout h: Heads, s: Sources, id: u32, name: u32, qualifier: u32) -> Result[(u32, u32), Fail] {
        let row = h.find_constant(s, self.place(), id, name, qualifier)?
        match h.constant_of(s, row)? {
            Some((ty, value)) => Ok((value, ty)),
            None => Ok((NONE, NONE)),
        }
    }

    // The element of an array that is known, and its type.
    fn element_value(inout self, inout h: Heads, table: u32, ty: u32, number: u32, name: u32, node: tree.Node) -> Result[(u32, u32), Fail] {
        let index = h.pool.int_bits(h.pool.item(number))
        let count = h.pool.list(h.pool.item(table)).len()
        if index >= count.to_u128() {
            var e = BodyError.new(Wrong.OutOfTable, node.first, node.last)
            e.name = name
            e.ty2 = number
            e.number = count.wrapping_to_u32()
            return Err(self.fail(e))
        }
        Ok((h.pool.list(h.pool.item(table))[checked index.wrapping_to_usize()], h.pool.item(ty).a))
    }

    // `NAME[i]` where the parser takes `i` for a type argument.
    pub fn applied_name(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node) -> Result[u32, Fail] {
        let (qualifier, count) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        if qualifier == names.NO_NAME && (names.is_primitive(node.a) || node.a == names.STR_TYPE) && self.find_local(node.a).is_none() { return Err(self.wrong_name(Wrong.BuiltInArgs, node, node.a)) }
        if count == 1 {
            let row = h.find_constant(s, self.place(), id, node.a, qualifier)?
            match h.constant_of(s, row)? {
                Some((ty, value)) => {
                    let arg = f.tree.number(self.part, node.b + 2)
                    let index = self.node(f, arg)
                    var number = NONE
                    if h.pool.item(value).kind != Kind.ArrayValue {
                    } else if index.kind == NodeKind.ConstInt {
                        number = h.pool.int(check_types.USIZE, tree.join_u64(index.a, index.b).to_u128())
                    } else if index.kind == NodeKind.NameType {
                        if index.b == names.NO_NAME {
                            number = self.param_value(&h, s, f, index.a)?.0
                            if number == NONE {
                                let of = h.find_constant(s, self.place(), arg, index.a, names.NO_NAME)?
                                match h.constant_of(s, of)? {
                                    Some(found) => { number = found.1 }
                                    None => {}
                                }
                            }
                        }
                    } else if !is_type(index.kind) {
                        number = h.evaluate(s, self.place(), arg, check_types.USIZE)?.1
                    }
                    if number != NONE {
                        match h.as_length(number) {
                            Some(number) => {
                                let (part, of) = self.element_value(&h, value, ty, number, node.a, node)?
                                return Ok(self.value_node(part, of, node))
                            }
                            None => {}
                        }
                    }
                }
                None => {}
            }
        }
        Err(self.wrong_name(Wrong.AppliedName, node, node.a))
    }

    // Whether the node stands for the local that has the table of `table_part`.
    pub fn is_standing(self, id: u32) -> bool {
        self.standing.0 == id
    }

    // A part of a constant or of a `comptime` parameter: its value if that is known, or else a block with a local for the largest part
    // that is known, and the rest of that. `NONE` for all other expressions.
    pub fn table_part(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        var root = id
        loop {
            let (value, ty) = self.known_part(&h, s, f, root)?
            let at = self.node(f, root)
            if value != NONE {
                let made = self.value_node(value, ty, at)
                return if root == id { Ok(made) } else { self.part_of_table(&h, s, f, id, root, made, node, want) }
            }
            if self.is_standing(root) || (at.kind != NodeKind.Index && at.kind != NodeKind.Field && at.kind != NodeKind.TupleField) { return Ok(NONE) }
            root = at.a
        }
    }

    fn part_of_table(inout self, inout h: Heads, s: Sources, f: File, id: u32, root: u32, table: u32, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let (scope, base, before) = (self.scope(), self.waiting.len(), self.standing)
        let local = self.add_local(names.NO_NAME, self.ty(table), 0)
        let binding = self.add(Op.Let, local, table, check_types.UNIT, self.node(f, root))
        self.waiting.push(binding)
        self.standing = (root, local)
        let r = self.owned(&h, s, f, id, want, 0)
        self.standing = before
        self.leave(scope)
        match r {
            Ok(tail) => Ok(self.end_block(base, tail, self.ty(tail), node)),
            Err(fail) => {
                self.waiting.truncate(base)
                Err(fail)
            }
        }
    }
}

// Whether an expression is only numbers and operators on them. Then no function is checked for it.
fn is_arithmetic(body: Body, id: u32) -> bool {
    let node = body.node(id)
    match node.op {
        Op.Bool => true,
        Op.Char => true,
        Op.Int => true,
        Op.Float => true,
        Op.Value => true,
        Op.Checked => is_arithmetic(body, node.a),
        Op.Neg => is_arithmetic(body, node.a),
        Op.Not => is_arithmetic(body, node.a),
        Op.Cast => is_arithmetic(body, node.a),
        Op.WrappingCast => is_arithmetic(body, node.a),
        Op.TruncatedCast => is_arithmetic(body, node.a),
        _ => hir.is_binary(node.op) && is_arithmetic(body, node.a) && is_arithmetic(body, node.b),
    }
}

// Whether `number` of such an error is a place in `missing`.
fn has_missing(kind: Wrong) -> bool {
    match kind {
        Wrong.LeavesOut => true,
        Wrong.NotCovered => true,
        Wrong.UsesMoved => true,
        Wrong.UsesMovedPart => true,
        Wrong.UsesMovedField => true,
        Wrong.AssignsMoved => true,
        Wrong.MovesPart => true,
        Wrong.MovedBeforeDefer => true,
        Wrong.MovesPartOfLent => true,
        _ => false,
    }
}

// Whether `ty2` of such an error is a type, and not a value.
pub fn has_types(kind: Wrong) -> bool {
    kind != Wrong.TooFar && kind != Wrong.EmptyRange && kind != Wrong.OutOfArray && kind != Wrong.OutOfTable && kind != Wrong.SaysError
}

fn is_type(kind: NodeKind) -> bool {
    kind == NodeKind.UnitType || kind == NodeKind.NameType || kind == NodeKind.AppType || kind == NodeKind.TupleType || kind == NodeKind.PtrType || kind == NodeKind.FnType || kind == NodeKind.CFnType
}
