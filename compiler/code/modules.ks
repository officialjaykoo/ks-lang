// Splits a large program into modules, so that LLVM can work on several at once, and those without a change can be kept.
//
// A small function has no module: each one that calls it gets a copy, and inlines it there as in a program of one module. All others have one. A
// closure, a `drop` or an instance of a function of std is in the module of the function that calls it most, and the rest stays in the order of the
// source. Where a module ends depends on the names and sizes of the functions around that place, and not on the number of cores or on what comes
// before: after a change in one function the other modules are the same.
//
//     let plan = modules.plan(whole)
//
// What a function calls is only needed for a good plan. If a call is not known here, the module that has it writes a copy: see `Writer.named`.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.emit_waits
use code.whole.Whole
use mir.mir_types
use mir.mir_types.Op
use parse.tree.NONE

// The size of a module that is large enough to end it, about in instructions of LLVM before it runs.
comptime let MODULE: u32 = 16_000
// A program up to this size is one module. All benchmarks and examples are smaller.
comptime let ONE_MODULE: u32 = 70_000
// Up to this size, with what it calls, a function is copied.
comptime let COPIED: u32 = 320
// LLVM inlines what is called at one place, whatever its size. In a large program half of it became one function that way, and several passes take
// more than linear time. So a function gets no more than this from functions that only it calls, but for small ones.
comptime let MOST_JOINED: u32 = 30_000
comptime let SMALL: u32 = 1_000

pub type Module {
    pub units: List[u32],
    pub size: u32,
}

pub type Modules {
    pub modules: List[Module],
    // By unit: its module, or `NONE`.
    pub module_of: List[u32],
    // By unit: the number in its name if other modules call it, or 0.
    pub symbols: List[u64],
    // By unit: LLVM must not inline it.
    pub stays: List[bool],
    // The module with the start of the program.
    pub main: u32,
}

impl Modules {
    pub fn empty() -> Modules {
        Modules(modules: List.new(), module_of: List.new(), symbols: List.new(), stays: List.new(), main: 0)
    }
}

type Planner {
    // The units that each one names, and how often.
    uses: List[List[(u32, u32)]],
    sizes: List[u32],
    names: List[u64],
    // The place of each unit in the order of the source, where std comes last.
    rank: List[u32],
    is_root: List[bool],
    // By unit: how many places call it.
    sites: List[u32],
    owned: List[bool],
}

// Splits no program.
pub comptime let WHOLE: u32 = 0xFFFF_FFFF

// `size` is that of a module, or 0 to choose by the size of the program.
pub fn plan(w: Whole, size: u32) -> Modules {
    let count = w.unit_count()
    var of = Planner(uses: List.new(), sizes: List.new(), names: List.new(), rank: List.new(), is_root: List.new(), sites: List[u32].filled(count, 0), owned: List[bool].filled(count, false))
    for unit in 0..count.wrapping_to_u32() {
        of.sizes.push(size_of(w, unit))
        of.names.push(name_of(w, unit))
        of.is_root.push(w.is_start(unit))
        of.uses.push(List.new())
    }
    of.sort(w)
    of.find_uses(w)
    var all = 0u32
    for unit in 0..count { if of.owned[checked unit] { all = all.wrapping_add(of.sizes[checked unit]) } }
    var made = Modules.empty()
    made.symbols = List[u64].filled(count, 0)
    made.module_of = List[u32].filled(count, NONE)
    made.stays = of.stays(all)
    if size == WHOLE || (size == 0 && all <= ONE_MODULE) {
        var units = List[u32].new()
        for unit in 0..count { if of.owned[checked unit] { units.push(unit.wrapping_to_u32()) } }
        for unit in units { made.module_of[checked unit.to_usize()] = 0 }
        made.modules.push(Module(units: move units, size: all))
        return made
    }
    of.split(w, if size == 0 { MODULE } else { size }, &made)
    made
}

fn size_of(w: Whole, unit: u32) -> u32 {
    let u = w.unit(unit)
    var size = 0u32
    for i in 0..u.ins.count {
        let op = w.lists(unit).instruction(u, i).op
        size += if op == Op.Drop || op == Op.DropIf { 8 } else if mir_types.is_call(op) { 6 } else if mir_types.is_end(op) { 1 } else { 3 }
    }
    size
}

// FNV-1a, which is the same in every build.
fn hash_text(from: u64, of: Str) -> u64 {
    var made = from
    for byte in of.as_bytes() { made = (made ^ byte.to_u64()).wrapping_mul(0x0100_0000_01B3) }
    made
}

fn hash_number(from: u64, of: u64) -> u64 {
    var made = from
    for i in 0..8u64 { made = (made ^ (of >> (8 * i) & 0xFF)).wrapping_mul(0x0100_0000_01B3) }
    made
}

comptime let START: u64 = 0xCBF2_9CE4_8422_2325

// A number for a unit that no edit of other functions changes. Two units can have the same.
fn name_of(w: Whole, unit: u32) -> u64 {
    let u = w.unit(unit)
    var made = START
    let row = w.row_of(unit)
    if row != NO_ROW { made = hash_row(w, made, row) }
    if u.inner != NONE || (row != NO_ROW && u.item & mir_types.INNER != 0) { return hash_text(made, "inner") }
    hash_item(w, made, u.item)
}

fn hash_row(w: Whole, from: u64, row: RowId) -> u64 {
    let of = w.p.checked_program.heads.decls.rows[checked row]
    var made = hash_text(from, w.all.name(of.name))
    if of.owner != NO_ROW { made = hash_text(made, w.all.name(w.p.checked_program.heads.decls.rows[checked of.owner].name)) }
    made
}

fn hash_item(w: Whole, from: u64, item: u32) -> u64 {
    if item & mir_types.INNER != 0 { return hash_text(from, "inner") }
    let of = w.item(item)
    var made = hash_text(from, f"{check_types.number(of.kind)} ".to_string().as_str())
    if of.kind == Kind.Fixed { return hash_number(made, item.to_u64()) }
    if of.kind == Kind.SmallInt { return hash_number(made, of.b.to_u64()) }
    if of.kind == Kind.Declared || of.kind == Kind.FnItem { made = hash_row(w, made, of.row()) }
    if check_types.has_type(of.kind) { made = hash_item(w, made, of.a) }
    if of.kind == Kind.Array || of.kind == Kind.Simd || of.kind == Kind.Mask { made = hash_item(w, made, of.b) }
    // The place of a closure is only a number here.
    if of.kind == Kind.Declared || of.kind == Kind.FnItem || of.kind == Kind.Closure || of.kind == Kind.Tuple || of.kind == Kind.FnType || of.kind == Kind.CFnType || of.kind == Kind.BoxedFn {
        for part in w.p.checked_program.heads.pool.list(of) { made = hash_item(w, made, part) }
    }
    made
}

// The first of the set that `at` belongs to.
fn first_of(inout sets: List[u32], at: u32) -> u32 {
    var next = at
    while sets[checked next.to_usize()] != next {
        let up = sets[checked next.to_usize()]
        sets[checked next.to_usize()] = sets[checked up.to_usize()]
        next = sets[checked next.to_usize()]
    }
    next
}

fn add(inout to: List[(u32, u32)], unit: u32, times: u32) {
    for i in 0..to.len() {
        if to[i].0 == unit {
            to[i].1 += times
            return
        }
    }
    to.push((unit, times))
}

impl Planner {
    fn sort(inout self, w: Whole) {
        var order = List[u32].with_capacity(self.sizes.len())
        for unit in 0..self.sizes.len() { order.push(unit.wrapping_to_u32()) }
        let key = fn(unit: u32) -> (bool, u32, u64, u32) {
            let row = w.row_of(unit)
            (is_std(w, unit), if row == NO_ROW { 0 } else { row.n }, self.names[checked unit.to_usize()], unit)
        }
        order.sort_by_key(key)
        self.rank = List[u32].filled(order.len(), 0)
        for (i, unit) in order.iter().enumerate() { self.rank[checked unit.to_usize()] = i.wrapping_to_u32() }
    }

    fn rank_of(self, unit: u32) -> u32 {
        self.rank[checked unit.to_usize()]
    }

    // Those that the program can get to have `owned` after this.
    fn find_uses(inout self, w: Whole) {
        var todo = List[u32].new()
        for unit in 0..self.sizes.len() { if self.is_root[checked unit] { todo.push(unit.wrapping_to_u32()) } }
        var asked = List[u32].new()
        loop {
            let unit = match todo.pop() {
                Some(next) => next,
                None => break,
            }
            if self.owned[checked unit.to_usize()] { continue }
            self.owned[checked unit.to_usize()] = true
            var found = List[(u32, u32)].new()
            self.uses_of(w, unit, &asked, &found)
            for (of, times) in found.iter() {
                self.sites[checked of.to_usize()] += times
                todo.push(of)
            }
            self.uses[checked unit.to_usize()] = move found
        }
    }

    fn uses_of(self, w: Whole, unit: u32, inout asked: List[u32], inout to: List[(u32, u32)]) {
        let u = w.unit(unit)
        var (starts, loops, memory) = (false, false, false)
        for i in 0..u.ins.count {
            let ins = w.lists(unit).instruction(u, i)
            if ins.op == Op.Call {
                let of = w.middle.summaries.unit_of(w.lists(unit).function(u, ins.b))
                if of != NONE { add(&to, of, 1) }
            }
            if ins.op == Op.Drop || ins.op == Op.DropIf {
                let of = w.middle.summaries.drop_of(w.lists(unit).ty(u, w.lists(unit).place(u, ins.a).ty))
                if of != NONE { add(&to, of, 1) }
            }
            if ins.op == Op.Spawn { starts = true }
            if ins.op == Op.ParFor { loops = true }
            if ins.op == Op.Box || ins.op == Op.Spawn || ins.op == Op.ParFor || (ins.op == Op.CallBuiltin && takes_memory(w.all.name(ins.b))) { memory = true }
        }
        w.middle.calls_of(unit, &asked)
        for of in asked { if of.to_usize() < self.sizes.len() && !to.iter().any(fn(other) => other.0 == of) { to.push((of, 1)) } }
        let first = if starts { names.BLOCK_ON } else { names.PAR_FOR }
        let end = if starts { names.CELL_GIVE + 1 } else if loops { names.PAR_FOR + 2 } else { first }
        for name in first..end { match w.own_units.get(name) { Some(of) => add(&to, of, 1), None => {} } }
        if memory { for name in names.MEMORY_ALLOC..names.MEMORY_DEALLOC + 1 { add(&to, w.own(name), 1) } }
        if starts { match w.own_units.get(names.PUSH_HANDLE) { Some(of) => add(&to, of, 1), None => {} } }
        if emit_waits.does_wait(w, unit) { for name in names.BLOCK_ON..names.BLOCK_ON + 3 { match w.own_units.get(name) { Some(of) => add(&to, of, 1), None => {} } } }
    }

    // The functions that would join one that is too large already.
    fn stays(self, size: u32) -> List[bool] {
        var stays = List[bool].filled(self.sizes.len(), false)
        if size <= MOST_JOINED { return stays }
        var tree = List[u32].filled(self.sizes.len(), 0)
        for unit in self.from_the_leaves().into_iter() {
            var all = self.sizes[checked unit.to_usize()]
            for (of, times) in self.uses[checked unit.to_usize()].iter() {
                let at = of.to_usize()
                if times != 1 || self.sites[checked at] != 1 || self.is_root[checked at] || of == unit { continue }
                if tree[checked at] >= SMALL && all + tree[checked at] > MOST_JOINED { stays[checked at] = true } else { all += tree[checked at] }
            }
            tree[checked unit.to_usize()] = all
        }
        stays
    }

    // The units of the program, each behind those that it calls, but for circles.
    fn from_the_leaves(self) -> List[u32] {
        var made = List[u32].new()
        // 1 is open, and 2 done.
        var state = List[u8].filled(self.sizes.len(), 0)
        var stack = List[u32].new()
        for start in 0..self.sizes.len() {
            if !self.owned[checked start] || state[checked start] != 0 { continue }
            stack.push(start.wrapping_to_u32())
            loop {
                if stack.is_empty() { break }
                let unit = stack[checked stack.len() - 1]
                if state[checked unit.to_usize()] == 0 {
                    state[checked unit.to_usize()] = 1
                    for (of, _) in self.uses[checked unit.to_usize()].iter() { if state[checked of.to_usize()] == 0 { stack.push(of) } }
                    continue
                }
                let _ = stack.pop()
                if state[checked unit.to_usize()] == 1 {
                    state[checked unit.to_usize()] = 2
                    made.push(unit)
                }
            }
        }
        made
    }

    fn may_copy(self, w: Whole, unit: u32) -> bool {
        let head = w.head(unit)
        self.sizes[checked unit.to_usize()] <= COPIED && self.sites[checked unit.to_usize()] > 1 && !head.is_cold && !head.is_never_inline && !self.is_root[checked unit.to_usize()] && !emit_waits.does_wait(w, unit)
    }

    fn split(inout self, w: Whole, size: u32, inout plan: Modules) {
        let count = self.sizes.len()
        // With the copies that a copy needs itself.
        var tree = List[u32].filled(count, 0)
        for unit in self.from_the_leaves().into_iter() {
            var all = self.sizes[checked unit.to_usize()]
            for (of, _) in self.uses[checked unit.to_usize()].iter() {
                let more = tree[checked of.to_usize()]
                if self.may_copy(w, of) && more <= COPIED { all = all.wrapping_add(more) }
            }
            tree[checked unit.to_usize()] = all
        }
        for unit in 0..count { if self.may_copy(w, unit.wrapping_to_u32()) && tree[checked unit] <= COPIED { self.owned[checked unit] = false } }

        // What each one with a module calls, itself or in the copies that it needs.
        var calls = List[List[(u32, u32)]].new()
        var copies = List[List[u32]].new()
        var seen = List[u32].filled(count, 0)
        for unit in 0..count {
            var (mine, its) = (List[(u32, u32)].new(), List[u32].new())
            if self.owned[checked unit] {
                var todo = List[u32].new()
                todo.push(unit.wrapping_to_u32())
                while !todo.is_empty() {
                    let next = todo.pop().unwrap()
                    for (of, times) in self.uses[checked next.to_usize()].iter() {
                        if self.owned[checked of.to_usize()] { add(&mine, of, times) } else if seen[checked of.to_usize()] != unit.wrapping_to_u32() + 1 {
                            seen[checked of.to_usize()] = unit.wrapping_to_u32() + 1
                            its.push(of)
                            todo.push(of)
                        }
                    }
                }
            }
            calls.push(move mine)
            copies.push(move its)
        }

        let leader = self.leaders(w, calls, size)
        // By the leader, in the order of the source.
        var order = List[u32].new()
        for unit in 0..count { if self.owned[checked unit] { order.push(unit.wrapping_to_u32()) } }
        let key = fn(unit: u32) -> (u32, bool, u32) {
            let lead = leader[checked unit.to_usize()]
            (self.rank_of(lead), unit != lead, self.rank_of(unit))
        }
        order.sort_by_key(key)
        var known = List[u32].filled(count, NONE)
        var last_file = NONE
        var i = 0usize
        while i < order.len() {
            let lead = leader[checked order[i].to_usize()]
            var end = i
            while end < order.len() && leader[checked order[end].to_usize()] == lead { end += 1 }
            let file = file_of(w, lead)
            let may_end = file != last_file || self.names[checked lead.to_usize()] >> 7 & 3 == 0
            last_file = file
            var here = plan.modules.len().wrapping_to_u32()
            var more = if here == 0 { 0u32 } else { self.added(order[checked i..end], copies, known, here - 1) }
            if here == 0 || (plan.modules[checked here.to_usize() - 1].size >= size && may_end) || (plan.modules[checked here.to_usize() - 1].size >= size / 4 && plan.modules[checked here.to_usize() - 1].size + more > 2 * size) {
                plan.modules.push(Module(units: List.new(), size: 0))
                more = self.added(order[checked i..end], copies, known, here)
            } else { here -= 1 }
            plan.modules[checked here.to_usize()].size += more
            for unit in order[checked i..end] {
                plan.modules[checked here.to_usize()].units.push(unit)
                plan.module_of[checked unit.to_usize()] = here
                for of in copies[checked unit.to_usize()].iter() { known[checked of.to_usize()] = here }
            }
            i = end
        }
        if w.main != NONE { plan.main = plan.module_of[checked w.main.to_usize()] }

        var shared = List[u32].new()
        var is_shared = List[bool].filled(count, false)
        for unit in 0..count {
            if !self.owned[checked unit] { continue }
            for (of, _) in calls[checked unit].iter() {
                if plan.module_of[checked of.to_usize()] == plan.module_of[checked unit] || is_shared[checked of.to_usize()] { continue }
                is_shared[checked of.to_usize()] = true
                shared.push(of)
            }
        }
        // The module with the start calls the tests.
        for unit in 0..count.wrapping_to_u32() {
            if w.is_tested(unit) && plan.module_of[checked unit.to_usize()] != plan.main && !is_shared[checked unit.to_usize()] { shared.push(unit) }
        }
        shared.sort_by_key(fn(unit) => self.rank_of(unit))
        var taken: Set[u64] = Set.new()
        for unit in shared {
            var symbol = self.names[checked unit.to_usize()] | 1
            while !taken.insert(symbol) { symbol = symbol.wrapping_add(2) }
            plan.symbols[checked unit.to_usize()] = symbol
        }
    }

    // The size of these units and of the copies that a module does not have yet.
    fn added(self, units: Slice[u32], copies: List[List[u32]], known: List[u32], module: u32) -> u32 {
        var size = 0u32
        var seen = List[u32].new()
        for unit in units {
            size += self.sizes[checked unit.to_usize()]
            for of in copies[checked unit.to_usize()].iter() {
                if known[checked of.to_usize()] == module || seen.contains(of) { continue }
                seen.push(of)
                size += self.sizes[checked of.to_usize()]
            }
        }
        size
    }

    // The unit that each one stays with.
    fn leaders(self, w: Whole, calls: List[List[(u32, u32)]], size: u32) -> List[u32] {
        let count = self.sizes.len()
        var callers = List[List[(u32, u32)]].with_capacity(count)
        for _ in 0..count { callers.push(List.new()) }
        for unit in 0..count { for (of, times) in calls[checked unit].iter() { if of.to_usize() != unit { callers[checked of.to_usize()].push((unit.wrapping_to_u32(), times)) } } }
        var leader = List[u32].new()
        // LLVM inlines a function that is called once. All those of a function stay with it, or none.
        var once = List[u32].filled(count, 0)
        for unit in 0..count {
            let it = unit.wrapping_to_u32()
            leader.push(it)
            if !self.owned[checked unit] || self.is_root[checked unit] || callers[checked unit].is_empty() { continue }
            if is_std(w, it) || is_closure(w, it) {
                var best = callers[checked unit][checked 0]
                for of in callers[checked unit].iter() { if of.1 > best.1 || (of.1 == best.1 && self.rank_of(of.0) < self.rank_of(best.0)) { best = of } }
                leader[checked unit] = best.0
            } else if callers[checked unit].len() == 1 && callers[checked unit][checked 0].1 == 1 { once[checked callers[checked unit][checked 0].0.to_usize()] += self.sizes[checked unit] }
        }
        for unit in 0..count {
            if !self.owned[checked unit] || self.is_root[checked unit] || is_std(w, unit.wrapping_to_u32()) || is_closure(w, unit.wrapping_to_u32()) { continue }
            if callers[checked unit].len() != 1 || callers[checked unit][checked 0].1 != 1 { continue }
            let by = callers[checked unit][checked 0].0
            if self.sizes[checked by.to_usize()] + once[checked by.to_usize()] <= size / 4 { leader[checked unit] = by }
        }
        // Where some lead each other in a circle, the first of them leads all.
        var state = List[u32].filled(count, 0)
        for unit in 0..count {
            var at = unit.wrapping_to_u32()
            let mark = unit.wrapping_to_u32() + 1
            while state[checked at.to_usize()] == 0 {
                state[checked at.to_usize()] = mark
                at = leader[checked at.to_usize()]
            }
            if state[checked at.to_usize()] != mark || leader[checked at.to_usize()] == at { continue }
            var first = at
            var next = leader[checked at.to_usize()]
            while next != at {
                if self.rank_of(next) < self.rank_of(first) { first = next }
                next = leader[checked next.to_usize()]
            }
            leader[checked first.to_usize()] = first
        }
        // What is large with all that follows it stands for itself. Those that lead nothing come first.
        var sizes = self.sizes.clone()
        var followers = List[u32].filled(count, 0)
        for unit in 0..count { if leader[checked unit].to_usize() != unit { followers[checked leader[checked unit].to_usize()] += 1 } }
        var todo = List[u32].new()
        for unit in 0..count { if followers[checked unit] == 0 { todo.push(unit.wrapping_to_u32()) } }
        while !todo.is_empty() {
            let unit = todo.pop().unwrap()
            let to = leader[checked unit.to_usize()]
            if to == unit { continue }
            if sizes[checked unit.to_usize()] >= size / 4 { leader[checked unit.to_usize()] = unit } else {
                let more = sizes[checked unit.to_usize()]
                sizes[checked to.to_usize()] += more
            }
            followers[checked to.to_usize()] -= 1
            if followers[checked to.to_usize()] == 0 { todo.push(to) }
        }
        for unit in 0..count {
            let lead = first_of(&leader, unit.wrapping_to_u32())
            leader[checked unit] = lead
        }
        leader
    }
}

fn is_std(w: Whole, unit: u32) -> bool {
    let row = w.row_of(unit)
    row == NO_ROW || w.is_in_std(row)
}

fn is_closure(w: Whole, unit: u32) -> bool {
    let item = w.unit(unit).item
    item & mir_types.INNER != 0 || w.item(item).kind == Kind.Closure
}

fn file_of(w: Whole, unit: u32) -> u32 {
    let row = w.row_of(unit)
    if row == NO_ROW { 0 } else { w.p.checked_program.heads.decls.rows[checked row].file.n }
}

// Whether it calls one of the functions of std for the memory of the program.
fn takes_memory(name: Str) -> bool { (name.starts_with("__ptr_") || name.starts_with("__mem_")) && name.contains("alloc") }
