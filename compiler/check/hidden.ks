// The functions that no body calls but the compiler: `drop` of each type that has one, the start of threads and loops for them, and what
// `make_mut` and the like call first. A check of a program needs none of them, so they are added only for the stages behind it.

use base.names
use check.abilities.Answer
use check.Bodies
use check.Checker
use check.heads.Heads
use check.heads.Sources
use check.hir.Body
use check.hir.Op
use check.instances
use check.loops
use check.types.Kind
use parse.tree.NONE

// The program is right.
pub fn add(inout h: Heads, inout of_bodies: Bodies, s: Sources) {
    swap(&h.code, &of_bodies)
    var c = h.checker()
    add_all(&c, &h, s)
    h.early.spare.push(move c)
    swap(&h.code, &of_bodies)
}

fn add_all(inout c: Checker, inout h: Heads, s: Sources) {
    let drop = h.method_of(h.decls.std_item(names.DROP), names.DROP_METHOD)
    let errors = (c.errors.len(), h.errors.len())
    var (ty, body) = (0u32, 0usize)
    var has = Has(waits: false, jobs: false, cells: false, scopes: false, regions: false)
    // Each of them can need others.
    while ty.to_usize() < h.pool.len() || body < h.code.bodies.len() {
        let next = h.code.instances.list.len()
        while ty.to_usize() < h.pool.len() {
            if has_own_drop(&h, s, ty) {
                h.pool.start()
                h.pool.push(ty)
                let item = h.pool.end(Kind.FnItem, drop)
                instances.reach(&c, &h, s, item, NONE)
            }
            ty += 1
        }
        while body < h.code.bodies.len() {
            var firsts = List[u32].new()
            let before = has
            look(h.code.bodies[checked body], h, &has, &firsts)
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

// The declaration of the type, or `NONE`.
fn of_std(h: Heads, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    if item.kind == Kind.Declared { item.a } else { NONE }
}

fn has_own_drop(inout h: Heads, s: Sources, ty: u32) -> bool {
    let item = h.pool.item(ty)
    item.kind == Kind.Declared && !h.has_param(ty) && h.impls.of_trait(h.decls.std_item(names.DROP), item.a) != NONE && h.needs_drop(s, ty) == Answer.Yes
}

// Those with the names from `first` up to but not `end`.
fn reach_own(inout c: Checker, inout h: Heads, s: Sources, first: u32, end: u32) {
    for name in first..end {
        let row = h.decls.std_own(name)
        h.pool.start()
        let item = h.pool.end(Kind.FnItem, row)
        instances.reach(&c, &h, s, item, NONE)
    }
}

fn reach_method(inout c: Checker, inout h: Heads, s: Sources, of: u32, name: u32) {
    let row = loops.std_method(h, h.decls.std_item(of), name)
    h.pool.start()
    let item = h.pool.end(Kind.FnItem, row)
    instances.reach(&c, &h, s, item, NONE)
}

// What a body needs. `firsts` gets the functions that `Inside` calls first.
fn look(b: Body, h: Heads, inout has: Has, inout firsts: List[u32]) {
    for node in b.nodes.iter() {
        if node.op == Op.CallBuiltin {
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
    for kernel in b.kernels { look(kernel, h, &has, &firsts) }
}
