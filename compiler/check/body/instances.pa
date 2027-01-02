// The instances of functions with type parameters, and the bodies of std: all that the right bodies of a program reach.
//
// A generic body is checked once. Where its form depends on a type with a parameter in it, the check notes what it asked and goes on
// with the answer of a type that may own something and holds no view: see `hir.Question`. An instance asks again, with its own types. If
// the answers are the same, its body is the generic one with the types put in. Else the body is checked again with these types.
// All of them write to the pool, so this is a phase of its own behind the check of the bodies.
//
// Nobody checks a body of std by its bounds, and it need not be right for all types. The second instance tries: if the body is right with
// its own parameters as the types, it is used like a generic one of the program, and else each instance checks it: see `Forms`.
//
// What an instance can do wrong is what no bound says: a view where none can be, or a function that needs itself with larger types
// each time (E0064). The last one is also looked for in functions that nothing uses.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.Answer
use check.body.check_bodies.BodyState
use check.body.check_bodies.Checker
use check.body.check_closures
use check.body.column_bodies
use check.decl.decls.STD
use check.body.derived
use check.body.check_exprs
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.heads.State
use check.body.hir
use check.body.hir.Asked
use check.body.hir.Body
use check.body.hir.Op
use check.body.hir.Question
use check.decl.lookup
use check.decl.lookup.Method
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.sizes.Size
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_values
use check.ty.check_types.Kind
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy)
pub type Instance {
    // Its `FnItem`: the function, or the method of a trait, with the arguments.
    pub item: u32,
    // In `Bodies.bodies`, or `NONE` if its body is not known.
    pub number: u32,
    // The one that needs it, or `NONE` for a function without arguments.
    asker: u32,
    // How deep its arguments go: the most since `rises` was 0, and how often that grew. For one with the same body as an asker.
    depth: u32,
    rises: u32,
    // The first instance of its body that led to this one, and how many it led to, if it is that.
    root: u32,
    made: u32,
    // The row of the function whose body it has.
    pub row: RowId,
}

// How often a function may need itself with types that are deeper than all before. With `(T, T)` they double each time.
comptime let MOST_RISES: u32 = 16
// How many instances of a function one of them may need, whatever their types and values are.
comptime let MOST_MADE: u32 = 1000

@derive(Clone)
pub type Instances {
    pub list: List[Instance],
    // By `FnItem`, the place in `list`.
    pub places: Map[u32, u32],
    // The functions with E0064.
    pub endless: Set[u32],
    // Whether the last one that was too many has larger types than those before.
    pub grows: bool,
    // Those that take a function and have shown their errors with one.
    shown: Set[u32],
}

impl Instances {
    pub fn add(inout self, item: u32, row: RowId, number: u32) {
        let _ = self.places.insert(item, self.list.len().wrapping_to_u32())
        self.list.push(Instance(item: item, number: number, asker: NONE, depth: 0, rises: 0, root: self.list.len().wrapping_to_u32(), made: 0, row: row))
    }

    // Adds one that `asker` needs. Gives `false` if it is one of too many of its function: see `grows`.
    pub fn follow(inout self, item: u32, row: RowId, asker: u32, depth: u32, is_std: bool) -> bool {
        let number = self.list.len().wrapping_to_u32()
        var it = Instance(item: item, number: NONE, asker: asker, depth: depth, rises: 0, root: number, made: 0, row: row)
        var before = asker
        while before != NONE && self.list[checked before.to_usize()].row != row { before = self.list[checked before.to_usize()].asker }
        if before != NONE {
            let of = self.list[checked before.to_usize()]
            it.rises = if it.depth > of.depth { of.rises + 1 } else { of.rises }
            if of.depth > it.depth { it.depth = of.depth }
            it.root = of.root
            self.list[checked of.root.to_usize()].made += 1
        }
        self.grows = it.rises > MOST_RISES
        if !is_std && (self.grows || (before != NONE && self.list[checked it.root.to_usize()].made > MOST_MADE)) { return false }
        let _ = self.places.insert(item, number)
        self.list.push(move it)
        true
    }

    // Takes away those from `first` on. The number of each body gets less by `bodies`.
    pub fn take_from(inout self, first: usize, bodies: u32) -> Instances {
        var made = Instances.new()
        for it in self.list[checked first..] {
            let _ = self.places.remove(it.item)
            made.add(it.item, it.row, if it.number == NONE || it.number < bodies { NONE } else { it.number - bodies })
        }
        self.list.truncate(first)
        made
    }

    pub fn new() -> Instances {
        Instances(list: List.new(), places: Map.new(), endless: Set.new(), grows: false, shown: Set.new())
    }
}

pub fn check(inout c: Checker, inout h: Heads, s: Sources) {
    for i in 0..h.code.bodies.len() {
        let row = h.code.bodies[checked i].row
        if h.is_alone(s, row) { reach_all(&c, &h, s, i, NONE) }
    }
    for i in 0..h.code.wanted.len() {
        let item = h.code.wanted[checked i]
        reach(&c, &h, s, item, NONE)
    }
    var next = 0usize
    next = make_all(&c, &h, s, next)
    // Those with parameters in their arguments, only to see that they end.
    let whole = h.code.bodies.len()
    for i in 0..whole {
        let row = h.code.bodies[checked i].row
        if h.decls.module(h.decls.rows[checked row]) == STD || h.is_alone(s, row) || h.code.numbers[checked row] != i.wrapping_to_u32() { continue }
        let item = h.own_item(s, row)
        reach(&c, &h, s, item, NONE)
    }
    let _ = make_all(&c, &h, s, next)
    check_values.check_rest(&c, &h, s)
}

pub fn make_all(inout c: Checker, inout h: Heads, s: Sources, first: usize) -> usize {
    var (next, wave) = (first, first)
    while next < h.code.instances.list.len() {
        if next == wave {
            wave = h.code.instances.list.len()
            h.make_ahead(s, next)
        }
        let it = h.code.instances.list[checked next]
        if h.has_param(it.item) {
            walk(&c, &h, s, next)
        } else {
            let number = if it.number != NONE { it.number } else { body_of(&c, &h, s, it.item) }
            h.code.instances.list[checked next].number = number
            if number != NONE { reach_all(&c, &h, s, number.to_usize(), next.wrapping_to_u32()) }
        }
        next += 1
    }
    next
}

// All that a body calls or names.
fn reach_all(inout c: Checker, inout h: Heads, s: Sources, body: usize, asker: u32) {
    for item in h.code.bodies[checked body].called().into_iter() { reach(&c, &h, s, item, asker) }
}

// The same for the generic body of an instance whose arguments have parameters in them.
fn walk(inout c: Checker, inout h: Heads, s: Sources, at: usize) {
    let it = h.code.instances.list[checked at]
    let number = h.code.numbers[checked it.row]
    if number == NONE { return }
    let by = match of_item(&h, s, it.item) {
        Some(of) => of.1,
        None => return,
    }
    if prints_known(&h, s, number, by) {
        // Only for its errors.
        let _ = c.again(&h, s, it.row, by, true, false)
        c.hand_over(&h)
    }
    for callee in h.code.bodies[checked number.to_usize()].called().into_iter() {
        match h.put(s, callee, by) {
            Ok(item) => reach(&c, &h, s, item, at.wrapping_to_u32()),
            Err(_) => {}
        }
    }
}

pub fn reach(inout c: Checker, inout h: Heads, s: Sources, item: u32, asker: u32) {
    if h.code.instances.places.contains_key(item) { return }
    let row = match of_item(&h, s, item) {
        Some(of) => of.0,
        None => if derived.is_made(&h, s, item) { h.pool.item(item).row() } else { return },
    }
    let is_std = h.decls.module(h.decls.rows[checked row]) == STD
    if (is_std && h.has_param(item)) || (!is_std && h.is_alone(s, row)) { return }
    let depth = depth_of_all(&h, s, item)
    if h.code.instances.follow(item, row, asker, depth, is_std) { return }
    let grows = h.code.instances.grows
    if h.code.instances.endless.insert(row.n) { c.says_endless(h, s, row, grows) }
}

// 1 for `List[i64]`, 2 for `List[List[i64]]`.
fn depth(inout h: Heads, s: Sources, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    if item.kind == Kind.Slice || item.kind == Kind.SliceMut || item.kind == Kind.Ptr || item.kind == Kind.Array || item.kind == Kind.Simd || item.kind == Kind.Mask {
        return depth(&h, s, item.a) + 1
    }
    if item.kind == Kind.LetPlace || item.kind == Kind.InoutPlace { return depth(&h, s, item.a) }
    if item.kind == Kind.FnItem { return 0 }
    // Its parts are what it holds.
    if item.kind == Kind.Closure {
        return match h.closure(s, ty) {
            Some(info) => {
                let (taken, borrowed) = (depth(&h, s, info.taken), depth(&h, s, info.borrowed))
                if taken > borrowed { taken } else if borrowed > 0 { borrowed } else { 1 }
            }
            None => 1,
        }
    }
    if item.kind != Kind.Declared && item.kind != Kind.Tuple && item.kind != Kind.FnType && item.kind != Kind.CFnType && item.kind != Kind.BoxedFn { return 0 }
    var most = 0u32
    for i in 0..h.pool.list(item).len() {
        let part = h.pool.list(item)[checked i]
        let of = depth(&h, s, part) + 1
        if of > most { most = of }
    }
    most
}

// The same for the arguments of a function.
pub fn depth_of_all(inout h: Heads, s: Sources, id: u32) -> u32 {
    var most = 0u32
    for i in 0..h.pool.list(h.pool.item(id)).len() {
        let arg = h.pool.list(h.pool.item(id))[checked i]
        let of = depth(&h, s, arg) + 1
        if of > most { most = of }
    }
    most
}

// The function whose body an instance has, and what stands for the parameters in it. `None` if there is no body, or only the compiler
// knows it.
pub fn of_item(inout h: Heads, s: Sources, id: u32) -> Option[(RowId, Subst)] {
    let item = h.pool.item(id)
    let row = h.decls.rows[checked item.row()]
    if row.kind != NodeKind.Fn { return None }
    let module = h.decls.module(row)
    if row.owner == NO_ROW { return Some((item.row(), Subst(module: module, row: item.row(), of: id, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: NO_ROW, other: NONE, own: NONE))) }
    if h.decls.rows[checked row.owner].kind != NodeKind.Trait {
        let own = h.args_from(id, h.own_params(s, row.owner).0.to_usize())
        let method = if own == NONE { NO_ROW } else { item.row() }
        return Some((item.row(), Subst(module: module, row: row.owner, of: id, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: method, other: NONE, own: own)))
    }
    let ty = h.pool.list(item)[checked 0]
    let method = lookup.of_trait(h, s, row.owner, ty, row.name)?
    let at = h.spot(s, method.row)
    if s.file(at.which).tree.number(at.part, at.decl.b + 3) == NONE { return None }
    let own = h.args_from(id, 1)
    var by = lookup.subst(h, Method(row: method.row, of: method.of, imp: method.imp, own: own), ty)
    if by.row == NO_ROW { by.row = row.owner }
    Some((method.row, by))
}

pub fn body_of(inout c: Checker, inout h: Heads, s: Sources, item: u32) -> u32 {
    let row = h.pool.item(item).row()
    // Else what is said depends on the uses before this one.
    let is_plain = h.decls.module(h.decls.rows[checked row]) == STD || (h.code.numbers[checked row] != NONE && !h.has_values(s, row))
    if is_plain {
        let kept = h.take_instance(item)
        if kept != NONE { return kept }
    }
    let trace = h.trace(c)
    let number = new_body(&c, &h, s, item)
    if number != NONE && is_plain && h.trace(c) == trace + 1 { h.code.bodies[checked number.to_usize()].is_settled = true }
    number
}

fn new_body(inout c: Checker, inout h: Heads, s: Sources, item: u32) -> u32 {
    if !derived.is_function(h, item) {
        match of_item(&h, s, item) {
            Some(of) => return make(&c, &h, s, item, of.0, of.1),
            None => {}
        }
        if !derived.is_made(&h, s, item) { return NONE }
    }
    let (errors, of_heads) = (c.errors.len(), h.errors.len())
    let made = derived.make(&c, &h, s, item)
    // They were found in the check of the type.
    c.errors.truncate(errors)
    h.errors.truncate(of_heads)
    keep(&h, move made)
}

fn keep(inout h: Heads, move made: Option[Body]) -> u32 {
    match made {
        Some(body) => {
            h.code.bodies.push(move body)
            h.code.bodies.len().wrapping_to_u32() - 1
        }
        None => NONE,
    }
}

// The body of an instance, or `NONE` if it is open: that of function `row` with the types of `by`.
pub fn make(inout c: Checker, inout h: Heads, s: Sources, item: u32, row: RowId, by: Subst) -> u32 {
    let is_std = h.decls.module(h.decls.rows[checked row]) == STD
    // The methods for lists with columns are made from the fields.
    if is_std && by.this != NONE && c.has_columns(h, s, by.this) { return keep(&h, column_bodies.make(&c, &h, s, row, by.this)) }
    if is_std && by.this == NONE && c.is_of_columns(h, s, row, item) {
        h.pool.start()
        h.pool.push(h.pool.list(h.pool.item(item))[checked 0])
        let list = h.pool.end_row(Kind.Declared, h.decls.std_item(names.LIST))
        return keep(&h, column_bodies.make(&c, &h, s, row, list))
    }
    let generic = h.code.numbers[checked row]
    let has_values = !is_std && h.has_values(s, row)
    let shows_first = !is_std && generic == NONE && h.code.states[checked row] == BodyState.Wrong && h.fn_params(s, row) > 0 && h.code.instances.shown.insert(row.n)
    // Beside a wrong declaration no generic body is checked for itself, so the first use that fails says why.
    let shows_use = !is_std && generic == NONE && !h.all_declared && h.has_type_params(s, row) && !h.code.instances.shown.contains(row.n)
    // While constants are made, no generic body is checked yet.
    if !is_std && !has_values && generic == NONE && h.all_declared && !shows_first { return NONE }
    let gets_columns = !is_std && generic != NONE && gets_columns(c, &h, s, generic, by)
    if is_std {
        let form = form_of(&c, &h, s, row)
        if form != NONE && fits_form(c, &h, s, form, by) {
            let made = put_all(&h, s, h.forms.bodies[checked form.to_usize()].clone(), by)
            if made.is_some() { return keep(&h, move made) }
        }
    }
    let owning_fn = !is_std && generic != NONE && has_owning_fn(&h, s, row, item)
    let made = if has_values {
        c.body_for(&h, s, row, by, shows_use)
    } else if !is_std && generic != NONE && !gets_columns && !owning_fn && !has_view(&h, s, item) && has_same_form(&h, s, generic, by) {
        put_in(&h, s, generic, by)
    } else {
        // Without a view, all errors were found in the generic body. If that is wrong and takes a function, they are about that of the
        // first use. What a line can print, or whether a `fn` parameter owns something, is known only here.
        let is_shown = (is_std && h.wants_std) || shows_first || shows_use || gets_columns || owning_fn || (!is_std && generic != NONE && (has_view(&h, s, item) || h.body(generic).asked.iter().any(fn(asked) => asked.what == Question.Prints || asked.what == Question.Owns)))
        c.again(&h, s, row, by, is_shown, false)
    }
    if shows_use && made.is_none() && !c.is_open { let _ = h.code.instances.shown.insert(row.n) }
    c.hand_over(&h)
    keep(&h, move made)
}

// Whether a list of a type parameter in the body gets columns, so that it is another type with other methods.
fn gets_columns(c: Checker, inout h: Heads, s: Sources, number: u32, by: Subst) -> bool {
    var of = Body.new(NO_ROW)
    swap(&of, &h.code.bodies[checked number.to_usize()])
    let gets = has_columns_in(c, &h, s, of, by)
    swap(&of, &h.code.bodies[checked number.to_usize()])
    gets
}

fn has_columns_in(c: Checker, inout h: Heads, s: Sources, of: Body, by: Subst) -> bool {
    for local in of.locals { if has_columns_now(c, &h, s, local.ty, by) { return true } }
    for i in 0..of.nodes.len() { if has_columns_now(c, &h, s, of.nodes[i].ty, by) { return true } }
    // What is in a kernel comes from the body around it, or is made there.
    for kernel in of.kernels { for i in 0..kernel.nodes.len() { if has_columns_now(c, &h, s, kernel.nodes[i].ty, by) { return true } } }
    false
}

// The bodies of std with their own type parameters as the types, for all instances of the same form. Nothing in std promises that there is one.
@derive(Clone)
pub type Forms {
    pub bodies: List[Body],
    // By row the number of the body, `SEEN_ONCE` for one that had an instance, or `NONE`.
    pub of_rows: Map[u32, u32],
}

comptime let SEEN_ONCE: u32 = 0xFFFF_FFFE

impl Forms {
    pub fn new() -> Forms {
        Forms(bodies: List.new(), of_rows: Map.new())
    }
}

fn fits_form(c: Checker, inout h: Heads, s: Sources, form: u32, by: Subst) -> bool {
    var of = Body.new(NO_ROW)
    swap(&of, &h.forms.bodies[checked form.to_usize()])
    let is_same = has_form_of(&h, s, of, by) && !has_columns_in(c, &h, s, of, by)
    swap(&of, &h.forms.bodies[checked form.to_usize()])
    is_same
}

// The number of the form of a function of std, or `NONE`. The first instance does without one, as most functions have no other.
fn form_of(inout c: Checker, inout h: Heads, s: Sources, row: RowId) -> u32 {
    match h.forms.of_rows.get(row.n) {
        Some(number) => if number != SEEN_ONCE { return number },
        None => {
            let _ = h.forms.of_rows.insert(row.n, SEEN_ONCE)
            return NONE
        }
    }
    let at = h.spot(s, row)
    // A derived method is only declared in its trait.
    let has_body = s.file(at.which).tree.number(at.part, at.decl.b + 3) != NONE
    let faults = h.early.faults.len()
    let made = if has_body { c.form(&h, s, row) } else { None }
    h.early.faults.truncate(faults)
    let number = match made {
        Some(body) => {
            h.forms.bodies.push(move body)
            h.forms.bodies.len().wrapping_to_u32() - 1
        }
        None => NONE,
    }
    let _ = h.forms.of_rows.insert(row.n, number)
    number
}

fn has_columns_now(c: Checker, inout h: Heads, s: Sources, ty: u32, by: Subst) -> bool {
    if !h.has_param(ty) { return false }
    let item = h.pool.item(ty)
    if item.kind != Kind.Declared || item.row() != c.std.list || !check_types.is_param(h.pool.item(h.pool.list(item)[checked 0]).kind) { return false }
    match h.put(s, ty, by) {
        Ok(made) => c.has_columns(h, s, made),
        Err(_) => false,
    }
}

fn has_same_form(inout h: Heads, s: Sources, number: u32, by: Subst) -> bool {
    var of = Body.new(NO_ROW)
    swap(&of, &h.code.bodies[checked number.to_usize()])
    let is_same = has_form_of(&h, s, of, by)
    swap(&of, &h.code.bodies[checked number.to_usize()])
    is_same
}

fn has_form_of(inout h: Heads, s: Sources, of: Body, by: Subst) -> bool {
    for asked in of.asked {
        let ty = match h.put(s, asked.ty, by) {
            Ok(ty) => ty,
            Err(_) => return false,
        }
        let is_same = match asked.what {
            Question.Copies => h.is_copy(s, ty) == Answer.No,
            Question.Drops => h.needs_drop(s, ty) == Answer.Yes,
            Question.Lends => !h.is_second_class(s, ty).unwrap_or(true),
            Question.IsBuiltIn => h.pool.item(ty).kind == Kind.Declared && !h.is_std(ty),
            Question.Shows => h.pool.item(ty).kind != Kind.Tuple && !check_exprs.is_number(ty),
            Question.Prints => false,
            Question.Owns => false,
        }
        if !is_same { return false }
    }
    true
}

// Whether a generic body prints a type parameter that stands for a known type.
fn prints_known(inout h: Heads, s: Sources, number: u32, by: Subst) -> bool {
    for i in 0..h.body(number).asked.len() {
        let asked = h.body(number).asked[checked i]
        if asked.what != Question.Prints { continue }
        match h.put(s, asked.ty, by) {
            Ok(ty) => if !check_types.is_param(h.pool.item(ty).kind) { return true },
            Err(_) => {}
        }
    }
    false
}

fn has_view(inout h: Heads, s: Sources, id: u32) -> bool {
    for i in 0..h.pool.list(h.pool.item(id)).len() {
        let arg = h.pool.list(h.pool.item(id))[checked i]
        if h.is_second_class(s, arg).unwrap_or(true) { return true }
    }
    false
}

// Whether an instance of a function with `fn` parameters receives a callable that is not `Copy` (such as a `Box[fn]` or an owning
// closure). The generic body assumed every `fn` parameter is `Copy`, so it has to be checked again and show any E0011 it finds.
fn has_owning_fn(inout h: Heads, s: Sources, row: RowId, id: u32) -> bool {
    let count = h.fn_params(s, row).to_usize()
    let len = h.pool.list(h.pool.item(id)).len()
    if count == 0 || count > len { return false }
    for i in len - count..len {
        let arg = h.pool.list(h.pool.item(id))[checked i]
        if h.is_copy(s, arg) != Answer.Yes { return true }
    }
    false
}

// The generic body with the types put in.
fn put_in(inout h: Heads, s: Sources, number: u32, by: Subst) -> Option[Body] {
    put_all(&h, s, h.body(number).clone(), by)
}

fn put_all(inout h: Heads, s: Sources, move of: Body, by: Subst) -> Option[Body] {
    var made = move of
    made.asked.clear()
    made.wanted.clear()
    made.marked.clear()
    made.is_settled = false
    var kernels = List[Body].new()
    swap(&kernels, &made.kernels)
    for kernel in kernels.into_iter() { made.kernels.push(put_all(&h, s, move kernel, by)?) }
    made.result = h.put_made(s, made.result, by)?
    for i in 0..made.locals.len() {
        let local = made.locals[i]
        let ty = h.put_made(s, local.ty, by)?
        made.locals[i].ty = ty
        // What a closure only looks at is copied if it is small.
        if ty != local.ty && local.flags & hir.IS_CAPTURED != 0 && local.flags & (hir.IS_MOVE | hir.IS_INOUT) == 0 && check_closures.is_copied(&h, s, ty) { made.locals[i].flags |= hir.IS_COPIED }
    }
    // But not from a closure that only borrows it. A closure comes behind those in it.
    for i in 0..made.nodes.len() {
        let node = made.nodes[checked made.nodes.len() - 1 - i]
        if node.op != Op.Closure { continue }
        let first = made.number(node.b).to_usize()
        for k in 0..made.list(node.b + 2).len() {
            let from = made.node(made.list(node.b + 2)[checked k])
            if from.op != Op.Local { continue }
            let of = made.locals[checked from.a.to_usize()].flags
            if of & hir.IS_CAPTURED != 0 && of & (hir.IS_MOVE | hir.IS_COPIED) == 0 { made.locals[checked first + k].flags &= !hir.IS_COPIED }
        }
    }
    for i in 0..made.nodes.len() {
        let node = made.nodes[i]
        made.nodes[i].ty = h.put_made(s, node.ty, by)?
        if node.op == Op.Call || node.op == Op.Function || node.op == Op.Value { made.nodes[i].a = h.put_made(s, node.a, by)? }
        if node.op == Op.Inside && made.number(node.b + 2) != NONE { made.extra[checked node.b.to_usize() + 2] = h.put_made(s, made.number(node.b + 2), by)? }
        if node.op == Op.CallBuiltin { made.extra[checked node.b.to_usize()] = h.put_made(s, made.extra[checked node.b.to_usize()], by)? }
        if node.op == Op.SortColumns {
            for k in 0..made.sorters(node) {
                let at = made.sorter(node, k).to_usize()
                made.extra[checked at] = h.put_made(s, made.extra[checked at], by)?
            }
        }
    }
    Some(made)
}

impl Heads {
    // Notes that the form of the body that is checked depends on the type.
    pub fn ask_later(inout self, what: Question, ty: u32) {
        if !self.notes { return }
        let key = ty.to_u64() << 3u64 | (match what { Question.Copies => 0u64, Question.Drops => 1u64, Question.Lends => 2u64, Question.IsBuiltIn => 3u64, Question.Shows => 4u64, Question.Prints => 5u64, Question.Owns => 6u64 })
        if self.noted.insert(key) { self.asked.push(Asked(what: what, ty: ty)) }
    }

    // What the body that was checked depends on.
    pub fn take_asked(inout self) -> List[Asked] {
        var all = List[Asked].new()
        swap(&all, &self.asked)
        self.noted.clear()
        all
    }

    // `put` for a body. A type that is new is made, which finds a view that is stored in it.
    fn put_made(inout self, s: Sources, ty: u32, by: Subst) -> Option[u32] {
        if !self.has_param(ty) { return Some(ty) }
        let made = self.put(s, ty, by).ok()?
        if self.pool.item(made).kind == Kind.Declared && self.size_of(made) == Size.Unknown { self.check_size(s, made).ok()? }
        Some(made)
    }
}

impl Checker {
    // Checks a body with the types of an instance. `is_first` is for one that nobody has checked yet.
    pub fn again(inout self, inout h: Heads, s: Sources, row: RowId, by: Subst, is_shown: bool, is_first: bool) -> Option[Body] {
        let state = h.ask(s, row)
        if state != State.Right && state != State.NoViews && state != State.Needs { return None }
        let (errors, of_heads, marked, missing) = (self.errors.len(), h.errors.len(), self.marked.len(), self.missing.len())
        let at = h.spot(s, row)
        h.by = Some(by)
        self.is_again = !is_first
        self.start(h, row, at.which, at.part)
        let is_right = self.function(&h, s, s.file(at.which), at.decl)
        self.is_again = false
        h.by = None
        self.marked.truncate(marked)
        if !is_shown {
            self.errors.truncate(errors)
            self.missing.truncate(missing)
            h.errors.truncate(of_heads)
        }
        if !is_right || self.is_open { return None }
        Some(self.body.take())
    }

    // The body with its own type parameters as the types, and what its form depends on.
    fn form(inout self, inout h: Heads, s: Sources, row: RowId) -> Option[Body] {
        let state = h.ask(s, row)
        if state != State.Right && state != State.NoViews && state != State.Needs { return None }
        var before = (List[Asked].new(), Set[u64].new())
        swap(&before.0, &h.asked)
        swap(&before.1, &h.noted)
        let by = h.by
        h.by = None
        h.notes = true
        let (errors, of_heads, marked, missing) = (self.errors.len(), h.errors.len(), self.marked.len(), self.missing.len())
        let at = h.spot(s, row)
        self.start(h, row, at.which, at.part)
        let is_right = self.function(&h, s, s.file(at.which), at.decl)
        h.notes = false
        h.by = by
        self.errors.truncate(errors)
        self.marked.truncate(marked)
        self.missing.truncate(missing)
        h.errors.truncate(of_heads)
        self.body.asked = h.take_asked()
        swap(&before.0, &h.asked)
        swap(&before.1, &h.noted)
        if is_right && !self.is_open { Some(self.body.take()) } else { None }
    }

    // Whether it is a method of a list with columns.
    fn is_of_columns(self, h: Heads, s: Sources, row: RowId, id: u32) -> bool {
        let owner = h.decls.rows[checked row].owner
        // The head of the impl may not be there yet.
        if owner == NO_ROW || h.decls.rows[checked owner].name != names.LIST { return false }
        let of = h.pool.item(h.pool.list(h.pool.item(id))[checked 0])
        of.kind == Kind.Declared && h.has_attribute(s, of.row(), names.SOA)
    }

    pub fn says_endless(inout self, h: Heads, s: Sources, row: RowId, grows: bool) {
        let at = h.spot(s, row)
        var e = BodyError.new(Wrong.Endless, at.decl.first, at.decl.last)
        e.name = h.decls.rows[checked row].name
        e.number = if grows { 0 } else { 1 }
        self.body.row = row
        self.record(e, NONE, NONE)
    }
}
