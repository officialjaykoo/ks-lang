// The functions that no body calls but the compiler: `drop` of each type that has one, the start of threads and loops for them, and what
// `make_mut` and the like call first. A check of a program needs none of them, so they are added only for the stages behind it.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.abilities.Answer
use check.body.check_bodies.Bodies
use check.body.check_bodies.Checker
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Body
use check.body.hir.Op
use check.body.instances
use check.body.check_loops
use check.ty.check_types.Kind
use parse.tree.NONE

// The program is right.
pub fn add(inout h: Heads, inout of_bodies: Bodies, s: Sources) {
    of_bodies.own = Some((of_bodies.instances.list.len(), of_bodies.bodies.len()))
    swap(&h.code, &of_bodies)
    var c = h.checker()
    add_all(&c, &h, s)
    h.early.spare.push(move c)
    swap(&h.code, &of_bodies)
}

// Takes away again what `add` put there, for a program in which only bodies changed. `add` can take these bodies over.
pub fn take_back(inout h: Heads, inout of_bodies: Bodies) {
    let (instances, bodies) = match of_bodies.own {
        Some(own) => own,
        None => return,
    }
    of_bodies.own = None
    var taken = List[Body].new()
    while of_bodies.bodies.len() > bodies { taken.push(of_bodies.bodies.pop().unwrap()) }
    taken.reverse()
    h.keep_hidden(move taken, of_bodies.instances.take_from(instances, bodies.wrapping_to_u32()))
}

fn add_all(inout c: Checker, inout h: Heads, s: Sources) {
    let drop = h.method_of(h.decls.std_item(names.DROP), names.DROP_METHOD)
    let errors = (c.errors.len(), h.errors.len())
    var (ty, body) = (0usize, 0usize)
    // What bodies have values of, in the order in which they come. The pool also has types of which nothing is left after a change.
    var types = Types(all: List.new(), is_there: List.new())
    var has = Has(waits: false, jobs: false, cells: false, scopes: false, regions: false)
    // All programs have them.
    let first = h.code.instances.list.len()
    reach_own(&c, &h, s, names.MEMORY_ALLOC, names.MEMORY_DEALLOC + 1)
    let _ = instances.make_all(&c, &h, s, first)
    // Each of them can need others.
    while ty < types.all.len() || body < h.code.bodies.len() {
        let next = h.code.instances.list.len()
        while ty < types.all.len() {
            let of = types.all[checked ty]
            types.add_parts(&h, s, of)
            if has_own_drop(&h, s, of) {
                h.pool.start()
                h.pool.push(of)
                let item = h.pool.end_row(Kind.FnItem, drop)
                instances.reach(&c, &h, s, item, NONE)
            }
            ty += 1
        }
        while body < h.code.bodies.len() {
            var firsts = List[u32].new()
            let before = has
            look(h.code.bodies[checked body], h, &has, &firsts, &types)
            for item in firsts { instances.reach(&c, &h, s, item, NONE) }
            if has.waits && !before.waits { reach_own(&c, &h, s, names.BLOCK_ON, names.PAR_FOR) }
            if (has.jobs && !before.jobs) || (has.waits && !before.waits) { reach_own(&c, &h, s, names.PAR_FOR, names.CELL_NEW) }
            if has.cells && !before.cells { reach_own(&c, &h, s, names.CELL_NEW, names.CELL_GIVE + 1) }
            if has.scopes && !before.scopes { reach_method(&c, &h, s, names.THREAD_SCOPE, names.PUSH_HANDLE) }
            // In a loop, a region is emptied instead of a new one made.
            if has.regions && !before.regions { reach_method(&c, &h, s, names.REGION, names.REGION_RESET) }
            body += 1
        }
        let _ = instances.make_all(&c, &h, s, next)
    }
    c.errors.truncate(errors.0)
    h.errors.truncate(errors.1)
}

// What the program has: functions that wait, loops or groups for threads, threads or tasks with a result, threads in scopes, and regions.
@derive(Copy)
type Has {
    waits: bool,
    jobs: bool,
    cells: bool,
    scopes: bool,
    regions: bool,
}

type Types {
    all: List[u32],
    // By id.
    is_there: List[bool],
}

impl Types {
    fn add(inout self, ty: u32) {
        while self.is_there.len() <= ty.to_usize() { self.is_there.push(false) }
        if self.is_there[checked ty.to_usize()] { return }
        self.is_there[checked ty.to_usize()] = true
        self.all.push(ty)
    }

    // The types of what goes away with a value of the type.
    fn add_parts(inout self, inout h: Heads, s: Sources, ty: u32) {
        let item = h.pool.item(ty)
        if h.has_param(ty) { return }
        if item.kind == Kind.Array { self.add(item.a) }
        if item.kind == Kind.Tuple { for part in h.pool.list(item) { self.add(part) } }
        if item.kind == Kind.Closure {
            match h.closure(s, ty) {
                Some(info) => self.add(info.taken),
                None => {}
            }
        }
        if item.kind != Kind.Declared || h.needs_drop(s, ty) != Answer.Yes { return }
        let _ = h.ask_row(s, item.row())
        for i in 0..h.of(item.row()).len() {
            let field = h.of(item.row())[checked i]
            match h.replaced(s, field, ty) {
                Some(made) => self.add(made),
                None => {}
            }
        }
    }
}

// The declaration of the type, or `NO_ROW`.
fn of_std(h: Heads, ty: u32) -> RowId {
    let item = h.pool.item(ty)
    if item.kind == Kind.Declared { item.row() } else { NO_ROW }
}

fn has_own_drop(inout h: Heads, s: Sources, ty: u32) -> bool {
    let item = h.pool.item(ty)
    item.kind == Kind.Declared && !h.has_param(ty) && h.impls.of_trait(h.decls.std_item(names.DROP), item.a) != NO_ROW && h.needs_drop(s, ty) == Answer.Yes
}

// Those with the names from `first` up to but not `end`.
fn reach_own(inout c: Checker, inout h: Heads, s: Sources, first: u32, end: u32) {
    for name in first..end {
        let row = h.decls.std_own(name)
        h.pool.start()
        let item = h.pool.end_row(Kind.FnItem, row)
        instances.reach(&c, &h, s, item, NONE)
    }
}

fn reach_method(inout c: Checker, inout h: Heads, s: Sources, of: u32, name: u32) {
    let row = check_loops.std_method(h, h.decls.std_item(of).n, name)
    h.pool.start()
    let item = h.pool.end_row(Kind.FnItem, row)
    instances.reach(&c, &h, s, item, NONE)
}

// What a body needs. `firsts` gets the functions that `Inside` calls first.
fn look(b: Body, h: Heads, inout has: Has, inout firsts: List[u32], inout types: Types) {
    types.add(b.result)
    for local in b.locals { types.add(local.ty) }
    for node in b.nodes.iter() {
        types.add(node.ty)
        if node.op == Op.CallBuiltin {
            types.add(b.number(node.b))
            if node.a == names.TASK_PARK { has.waits = true }
            if node.a == names.TASK_GROUP_NEW { has.jobs = true }
        } else if node.op == Op.ParFor {
            has.jobs = true
        } else if node.op == Op.Spawn {
            if node.a == NONE || h.pool.item(node.ty).kind == Kind.Declared { has.cells = true }
            if node.a != NONE && of_std(h, b.node(node.a).ty) == h.decls.std_item(names.THREAD_SCOPE) { has.scopes = true }
        } else if node.op == Op.Call && of_std(h, node.ty) == h.decls.std_item(names.REGION) {
            has.regions = true
        } else if node.op == Op.Inside {
            let item = b.number(node.b + 2)
            if item != NONE && !h.has_param(item) { firsts.push(item) }
        }
    }
    for kernel in b.kernels { look(kernel, h, &has, &firsts, &types) }
}
