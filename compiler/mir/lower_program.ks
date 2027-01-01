// The MIR of a program: which functions it has, and what all of them read while they are made.
//
//     let p = Program.of(checked, sources)
//     middle.run(&p, sources, names)          // see `finish/compile_pipeline.ks`

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.decl.decls
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Body
use check.check_program.Checked
use check.ty.check_types
use check.ty.check_types.Kind
use mir.drops
use mir.mir_types
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Unit
use mir.known
use mir.known.Known
use mir.known.Taken
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy, Eq)
pub enum InnerKind {
    Closure,
    // The body of a `par for` with its loop, and the function that joins what two parts of the loop give.
    Kernel, Join,
}

// A function that the program writes inside of another one.
@derive(Copy)
pub type Inner {
    pub kind: InnerKind,
    // The `FnItem` of the function around it and the number of the body of that.
    pub item: u32,
    pub body: u32,
    // The kernel in `inners` in which the `node` is, or `NONE`, and the node: `Closure` or `ParFor`.
    pub kernel: u32,
    pub node: u32,
    // Of a kernel: its number in the body around it, and its first own kernel in `inners`.
    pub number: u32,
    pub kernels: u32,
    // The type of the closure, or of what the parts of a loop give, or `NONE`.
    pub ty: u32,
}

// What is lowered to a unit: a function, or what is in one.
@derive(Copy)
pub type Work {
    pub item: u32,
    pub body: u32,
    pub inner: u32,
    // The first kernel of its body in `inners`.
    pub kernels: u32,
}

// What the threads only read.
pub type Program {
    pub checked_program: Checked,
    pub known: Known,
    // All functions that are no form, and behind each what is in it, the outer ones first.
    pub works: List[Work],
    // The number of the body of each function.
    pub bodies: Map[u32, u32],
    pub inners: List[Inner],
    // By the type of a closure.
    pub closures: Map[u32, u32],
    // By the type and then whether it can be changed there: the pointers that the threads of a `par for` get.
    pub pointers: Map[u64, u32],
    // Whether something in the program can be canceled.
    pub cancels: bool,
    // The functions that C knows by a name.
    pub exports: List[u32],
    // Keep runtime checks for proven goals (`KSC_CHECK_PROOFS=1`).
    pub check_proofs: bool,
}

impl Program {
    // The program is right.
    pub fn of(move checked_program: Checked, s: Sources) -> Program {
        var c = checked_program
        var finder = Finder(works: List.new(), inners: List.new(), closures: Map.new(), pointers: Map.new(), taken: Taken(first: Map.new(), parts: List.new()), widths: List.new())
        var bodies = Map[u32, u32].new()
        var exports = List[u32].new()
        for (item, body) in functions_of(&c, s).into_iter() {
            let _ = bodies.insert(item, body)
            if c.heads.has_attribute(s, c.heads.pool.item(item).row(), names.EXPORT) { exports.push(item) }
            finder.function(&c.heads, c.bodies.bodies[checked body.to_usize()], item, body)
        }
        let cancels = finder.works.iter().any(fn(work) => uses_cancel(c.bodies.bodies[checked work.body.to_usize()]))
        let known = known.answer_all(&c.heads, s, finder.taken, finder.widths[..])
        Program(checked_program: c, known: known, works: move finder.works, bodies: move bodies, inners: move finder.inners, closures: move finder.closures, pointers: move finder.pointers, cancels: cancels, exports: move exports, check_proofs: false)
    }

    pub fn has(self, ty: u32, mark: u8) -> bool {
        self.known.has(ty, mark)
    }

    pub fn kind(self, ty: u32) -> Kind {
        self.checked_program.heads.pool.item(ty).kind
    }

    // The number of the body of a function, or `NONE`.
    pub fn body_of(self, item: u32) -> u32 {
        self.bodies.get(item).unwrap_or(NONE)
    }

    pub fn pointer(self, ty: u32, changes: bool) -> u32 {
        self.pointers.get(pointer_key(ty, changes)).unwrap()
    }

    pub fn inner(self, number: u32) -> Inner {
        self.inners[checked number.to_usize()]
    }

    // The nodes of a function, or of the kernel in it.
    pub fn nodes(self, body: u32, kernel: u32) -> let Body {
        if kernel == NONE { return self.checked_program.bodies.bodies[checked body.to_usize()] }
        let of = self.inner(kernel)
        self.nodes(body, of.kernel).kernels[checked of.number.to_usize()]
    }

    // The nodes that the instructions of a unit name.
    pub fn nodes_of(self, body: u32, inner: u32) -> let Body {
        if inner == NONE { return self.nodes(body, NONE) }
        let of = self.inner(inner)
        self.nodes(body, if of.kind == InnerKind.Kernel { inner } else { of.kernel })
    }
}

fn uses_cancel(b: Body) -> bool {
    b.nodes.iter().any(fn(node) => node.op == hir.Op.CallBuiltin && node.a == names.USES_CANCEL) || b.kernels.iter().any(fn(of) => uses_cancel(of))
}

fn pointer_key(ty: u32, changes: bool) -> u64 {
    ty.to_u64() << 1u64 | (if changes { 1 } else { 0 })
}

type Finder {
    works: List[Work],
    inners: List[Inner],
    closures: Map[u32, u32],
    pointers: Map[u64, u32],
    taken: Taken,
    // The numbers of lanes that a `vector for` has.
    widths: List[u32],
}

impl Finder {
    fn function(inout self, inout h: Heads, b: Body, item: u32, body: u32) {
        let at = self.works.len()
        self.works.push(Work(item: item, body: body, inner: NONE, kernels: NONE))
        let kernels = self.inside(&h, b, item, body, NONE)
        self.works[checked at].kernels = kernels
    }

    // The closures of a body and then two places for each of its kernels, of which it gives the first. Then what is in these.
    fn inside(inout self, inout h: Heads, b: Body, item: u32, body: u32, kernel: u32) -> u32 {
        let first = self.inners.len()
        let mine = self.works.len()
        // Backward, so that a closure comes in front of those in it.
        for i in 0..b.nodes.len() {
            let id = (b.nodes.len() - 1 - i).wrapping_to_u32()
            let node = b.node(id)
            if node.op != hir.Op.Closure { continue }
            let _ = self.closures.insert(node.ty, self.inners.len().wrapping_to_u32())
            self.works.push(Work(item: node.ty, body: body, inner: self.inners.len().wrapping_to_u32(), kernels: NONE))
            self.inners.push(Inner(kind: InnerKind.Closure, item: item, body: body, kernel: kernel, node: id, number: 0, kernels: NONE, ty: node.ty))
            self.take(&h, b, node)
        }
        let kernels = self.inners.len().wrapping_to_u32()
        for i in first..self.inners.len() { self.inners[i].kernels = kernels }
        for i in mine..self.works.len() { self.works[i].kernels = kernels }
        for number in 0..b.kernels.len().wrapping_to_u32() {
            for kind in [InnerKind.Kernel, InnerKind.Join][..] { self.inners.push(Inner(kind: kind, item: item, body: body, kernel: kernel, node: NONE, number: number, kernels: NONE, ty: NONE)) }
        }
        for id in 0..b.nodes.len().wrapping_to_u32() {
            let node = b.node(id)
            if node.op == hir.Op.VectorFor {
                let width = b.number(node.b + 3)
                if !self.widths.contains(width) { self.widths.push(width) }
            }
            if node.op != hir.Op.ParFor { continue }
            let at = (kernels + 2 * node.a).to_usize()
            // For a function that joins two values, a part says if it has one.
            var ty = if b.number(node.b + 4) == NONE { NONE } else { node.ty }
            if ty != NONE && b.number(node.b + 6) != NONE {
                h.pool.start()
                h.pool.push(check_types.BOOL)
                h.pool.push(ty)
                ty = h.pool.end(Kind.Tuple, 0)
            }
            for k in at..at + 2 {
                self.inners[checked k].node = id
                self.inners[checked k].ty = ty
            }
            // A large value is lent to all threads.
            let of = b.kernels[checked node.a.to_usize()].locals[..]
            for i in 0..b.number(node.b + 8).to_usize() {
                let changes = of[checked i].flags & hir.IS_VAR != 0
                let _ = self.pointers.insert(pointer_key(of[checked i].ty, changes), h.pool.of_type(if changes { Kind.InoutPlace } else { Kind.LetPlace }, of[checked i].ty))
            }
        }
        for number in 0..b.kernels.len().wrapping_to_u32() {
            let at = kernels + 2 * number
            // Sema can look at a loop twice.
            if self.inners[checked at.to_usize()].node == NONE { continue }
            let work = self.works.len()
            self.works.push(Work(item: mir_types.INNER | at, body: body, inner: at, kernels: NONE))
            if self.inners[checked at.to_usize()].ty != NONE { self.works.push(Work(item: mir_types.INNER | (at + 1), body: body, inner: at + 1, kernels: NONE)) }
            let own = self.inside(&h, b.kernels[checked number.to_usize()], item, body, at)
            self.works[checked work].kernels = own
            self.inners[checked at.to_usize()].kernels = own
        }
        kernels
    }

    // The types of what a closure has from outside: values, and pointers.
    fn take(inout self, inout h: Heads, b: Body, node: hir.Node) {
        let (first, count) = (b.number(node.b), b.number(node.b + 2))
        let _ = self.taken.first.insert(node.ty, (self.taken.parts.len().wrapping_to_u32(), count))
        for i in first..first + count {
            let of = b.locals[checked i.to_usize()]
            let is_own = of.flags & (hir.IS_MOVE | hir.IS_COPIED) != 0
            self.taken.parts.push(if is_own { of.ty } else { h.pool.of_type(if of.flags & hir.IS_VAR != 0 { Kind.InoutPlace } else { Kind.LetPlace }, of.ty) })
        }
    }
}

fn functions_of(inout c: Checked, s: Sources) -> List[(u32, u32)] {
    var all = List[(u32, u32)].new()
    var is_there = List[bool].filled(c.bodies.bodies.len(), false)
    for it in c.bodies.instances.list {
        if it.number == NONE || c.heads.has_param(it.item) { continue }
        is_there[checked it.number.to_usize()] = true
        all.push((it.item, it.number))
    }
    for row in c.bodies.numbers.ids() {
        let number = c.bodies.numbers[checked row]
        if number == NONE || is_there[checked number.to_usize()] { continue }
        let item = item_of(&c.heads, s, row)
        if item != NONE && !c.heads.has_param(item) { all.push((item, number)) }
    }
    all
}

// The function of a row as others call it: a method of a trait is that of the trait, with the type as the argument.
fn item_of(inout h: Heads, s: Sources, row: RowId) -> u32 {
    // One with type parameters is only there as instances.
    let (written, hidden) = h.own_params(s, row)
    if written + hidden > 0 { return NONE }
    let of = h.decls.rows[checked row]
    if of.owner == NO_ROW || h.decls.rows[checked of.owner].kind != NodeKind.Impl { return h.own_item(s, row) }
    let of_trait = h.trait_of(s, of.owner)
    if of_trait == NO_ROW { return h.own_item(s, row) }
    let method = h.method_of(of_trait, of.name)
    if method == NO_ROW || h.of(of.owner).is_empty() { return NONE }
    h.pool.start()
    h.pool.push(h.of(of.owner)[checked 0])
    h.pool.end_row(Kind.FnItem, method)
}

// A function without MIR, and the node for which there is none.
@derive(Copy)
pub type Open {
    pub work: Work,
    pub node: u32,
}

// The units of a program, in the order of `Program.works`, and then those that drop. `finish/compile_pipeline.ks` makes them.
pub type Made {
    // The lists of each thread. A unit stays where it was made.
    pub stores: List[Lists],
    pub units: List[Unit],
    // By unit: the number of its lists in `stores`.
    pub at: List[u32],
    pub open: List[Open],
}

impl Made {
    pub fn new() -> Made {
        Made(stores: List.new(), units: List.new(), at: List.new(), open: List.new())
    }

    // The lists of a unit.
    pub fn lists(self, unit: usize) -> let Lists {
        self.stores[checked self.at[checked unit].to_usize()]
    }
}

// Says of which types the unit can end a value: the type, or `NONE` and then the function whose result nobody may want.
pub fn find_dropped(p: Program, m: Lists, unit: Unit, inout to: List[u32]) {
    for number in 0..unit.ins.count {
        let ins = m.instruction(unit, number)
        let ty = match ins.op {
            Op.Drop => m.ty(unit, m.place(unit, ins.a).ty),
            Op.DropIf => m.ty(unit, m.place(unit, ins.a).ty),
            Op.CallBuiltin => if ins.b == names.PTR_DROP_IN_PLACE || ins.b == names.MEM_DROP_IN_PLACE { m.ty(unit, m.number(unit, ins.c + 1)) } else { NONE },
            // The closure in the box.
            Op.Box => if mir_types.kind_of(ins.b) == mir_types.CONST { NONE } else { m.ty(unit, m.place(unit, mir_types.number_of(ins.b)).ty) },
            Op.Spawn => {
                to.push(NONE)
                to.push(m.function(unit, m.number(unit, ins.c + 1)))
                NONE
            }
            _ => NONE,
        }
        if ty != NONE && has_drop(p, ty) { to.push(ty) }
    }
}

// Whether there is a unit that drops a value of the type.
pub fn has_drop(p: Program, ty: u32) -> bool {
    p.has(ty, known.DROPS) && drops.has_function(p.kind(ty))
}
