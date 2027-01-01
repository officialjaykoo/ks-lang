// Functions that wait: see `finish/frames.ks`.
//
// Each gets a function `@pN(frame, task) -> i1` that runs until it is done, which gives 1, or has to wait, which gives 0, and goes on from there the
// next time. The frame has the number of the point to go on at, the parameters, the result, the locals that something may point to, space for
// those that a wait has to keep, values that a callee gets by their address, and the frame of the callee. The other locals are on the stack as in
// any function. They are written to the frame only on the way out of a call that has to wait, so one that does not wait costs little more.
//
// `@fN` itself blocks its thread until the frame is done. Only the start of the program and the threads use it.

use base.names
use check.ty.check_types
use code.emit_calls
use code.emit_links
use code.emit_llvm_text
use code.emit_llvm_text.I1
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.whole.Whole
use code.writer
use code.writer.Home
use code.writer.Writer
use finish.frames.Frames
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Op
use mir.known
use mir.summaries
use parse.tree.NONE

// The numbers of the two parameters of `@pN`.
comptime let FRAME: u32 = 0xFFFF_FFFD
comptime let TASK: u32 = 0xFFFF_FFFC

// Where a function that waits has everything in its frame, in bytes.
pub type Plan {
    pub frames: Frames,
    pub size: u32,
    pub align: u32,
    pub params: List[u32],
    // `NONE` for `()`.
    pub result: u32,
    // By local, or `NONE`: where it lies all the time, and where a wait keeps it.
    pinned: List[u32],
    kept: List[u32],
    // The values for a callee: the instruction, the number of the argument, and the place.
    values: List[(u32, u32, u32)],
    callee: u32,
}

pub fn does_wait(w: Whole, unit: u32) -> bool {
    w.unit(unit).body != NONE && w.middle.summaries.does(unit, NONE, summaries.WAITS)
}

// Puts one more value behind the others.
fn put(inout size: u32, inout align: u32, its_size: u32, its_align: u32) -> u32 {
    let least = if its_align == 0 { 1u32 } else { its_align }
    let at = (size + least - 1) & !(least - 1)
    size = at + its_size
    if least > align { align = least }
    at
}

// Whether a local has the address of its value.
fn is_pointer(w: Whole, unit: u32, local: u32) -> bool {
    let of = w.lists(unit).local(w.unit(unit), local)
    of.flags & mir_types.IS_LENT != 0 || (of.flags & mir_types.IS_PARAM != 0 && (of.flags & mir_types.IS_INOUT != 0 || w.layouts.goes_by_pointer(w.p, w.lists(unit).ty(w.unit(unit), of.ty))))
}

fn shape(w: Whole, unit: u32, local: u32) -> (u32, u32) {
    if is_pointer(w, unit, local) { return (8, 8) }
    let ty = w.lists(unit).ty(w.unit(unit), w.lists(unit).local(w.unit(unit), local).ty)
    (w.layouts.size(ty), w.layouts.align(ty))
}

// Whether an argument has to be in memory that lasts: a copy of a value that the callee gets for its own. What is lent stays where it is.
fn needs_memory(w: Whole, callee: u32, number: u32, operand: u32) -> bool {
    let (ty, flags) = w.param(callee, number)
    w.layouts.goes_by_pointer(w.p, ty) && flags & mir_types.IS_INOUT == 0 && mir_types.kind_of(operand) != mir_types.INOUT && flags & (mir_types.IS_MOVE | mir_types.IS_VAR) != 0
}

// Those of a unit and all that it calls. No unit that waits calls itself.
pub fn plan(inout w: Whole, unit: u32) {
    if w.plan_of[checked unit.to_usize()] != NONE { return }
    var frames = Frames.new()
    let u = w.unit(unit)
    frames.find(w.p, w.lists(unit), u, w.middle.summaries)
    for point in frames.points {
        let callee = if point.ends_group { w.own(GROUP_WAIT) } else { point.callee }
        if callee != NONE { plan(&w, callee) }
    }
    var (size, align) = (4u32, 8u32)
    var params = List[u32].with_capacity(u.params.to_usize())
    for i in 0..u.params {
        let (its, by) = shape(w, unit, i + 1)
        params.push(put(&size, &align, its, by))
    }
    let ty = w.result(unit)
    let result = if ty == check_types.UNIT { NONE } else { put(&size, &align, w.layouts.size(ty), w.layouts.align(ty)) }
    var (pinned, kept) = (List[u32].new(), List[u32].new())
    let is_seen = frames.pinned.len() > 0
    for local in 0..u.locals.count {
        let is_param = w.lists(unit).local(u, local).flags & mir_types.IS_PARAM != 0
        let is_pinned = is_seen && local != mir_types.RESULT && frames.pinned[checked local.to_usize()]
        let (its, by) = shape(w, unit, local)
        pinned.push(if is_pinned && !(is_param && is_pointer(w, unit, local)) { put(&size, &align, its, by) } else { NONE })
        // A parameter that is a pointer is read from its own place each time.
        let stays = local == mir_types.RESULT || is_pinned || (is_param && is_pointer(w, unit, local))
        kept.push(if !stays && frames.live.contains(local) { put(&size, &align, its, by) } else { NONE })
    }
    var values = List[(u32, u32, u32)].new()
    var (area, area_align) = (0u32, 1u32)
    for point in frames.points {
        let callee = if point.ends_group { w.own(GROUP_WAIT) } else { point.callee }
        if callee == NONE { continue }
        if w.plan(callee).size > area { area = w.plan(callee).size }
        if w.plan(callee).align > area_align { area_align = w.plan(callee).align }
        if point.ends_group { continue }
        let ins = w.lists(unit).instruction(u, point.ins)
        for i in 0..w.lists(unit).number(u, ins.c + 1) {
            if !needs_memory(w, callee, i, w.lists(unit).number(u, ins.c + 2 + i)) { continue }
            let its = w.param(callee, i).0
            values.push((point.ins, i, put(&size, &align, w.layouts.size(its), w.layouts.align(its))))
        }
    }
    let callee = put(&size, &align, area, area_align)
    size = (size + align - 1) & !(align - 1)
    w.plan_of[checked unit.to_usize()] = w.plans.len().wrapping_to_u32()
    w.plans.push(Plan(frames: move frames, size: size, align: align, params: move params, result: result, pinned: move pinned, kept: move kept, values: move values, callee: callee))
}

// Of the functions of std that the compiler calls: see `Whole.own`.
pub comptime let GROUP_NEW: u32 = names.BLOCK_ON + 1
pub comptime let GROUP_WAIT: u32 = names.BLOCK_ON + 2

impl Writer {
    // `@pN` and `@fN`.
    pub fn waiting_function(inout self, w: Whole, unit: u32) {
        self.start()
        self.unit = unit
        self.stops_overflow = w.stops_overflow(unit)
        self.u = w.unit(unit)
        self.in_place.clear(self.u.locals.count)
        self.waits = true
        self.find_scopes(w)
        self.begin_debug(w)
        // The numbers of the instructions, with that of the point.
        self.points.clear()
        for (i, point) in w.plan(unit).frames.points.iter().enumerate() { self.points.push((point.ins, i.wrapping_to_u32())) }
        var copies = String.new()
        for local in 0..self.u.locals.count {
            let its = w.lists(unit).local(self.u, local)
            let ty = self.type_of_local(w, local)
            let slot = emit_llvm_text.value(ValueKind.Local, local)
            let is_param = its.flags & mir_types.IS_PARAM != 0
            let at = if local == mir_types.RESULT && w.plan(unit).result != NONE { w.plan(unit).result } else { w.plan(unit).pinned[checked local.to_usize()] }
            if is_param && is_pointer(w, unit, local) {
                let place = self.in_frame(w.plan(unit).params[checked local.to_usize() - 1])
                self.entry.write_format(f"  {slot} = load ptr, ptr {place}, align 8\n")
            } else if at != NONE {
                self.entry.write_format(f"  {slot} = getelementptr inbounds nuw i8, ptr %a{FRAME}, i64 {at}\n")
            } else {
                let word = if its.flags & mir_types.IS_LENT != 0 { PTR } else { self.text.word(w, ty) }
                self.entry.write_format(f"  {slot} = alloca {word}, align {shape(w, unit, local).1}\n")
            }
            if is_param && !is_pointer(w, unit, local) {
                let from = self.in_frame(w.plan(unit).params[checked local.to_usize() - 1])
                copies.write_format(f"  call void @llvm.memcpy.p0.p0.i64(ptr {slot}, ptr {from}, i64 {w.layouts.size(ty)}, i1 false)\n")
            }
            self.homes.push(Home(at: slot, is_lent: its.flags & mir_types.IS_LENT != 0))
        }
        self.callee = self.in_frame(w.plan(unit).callee)
        self.declare_variables(w)
        for block in 0..self.u.blocks.count { self.write_block(w, block) }
        self.waits = false
        self.entry.write_format(f"  %state = load i32, ptr %a{FRAME}, align 8\n  switch i32 %state, label %never [\n    i32 0, label %first\n")
        for i in 1..w.plan(unit).frames.points.len() + 1 { self.entry.write_format(f"    i32 {i}, label %r{i}\n") }
        self.entry.push_str("  ]\nnever:\n  unreachable\nfirst:\n")
        let head = w.head(unit)
        let more = if head.is_cold { " cold noinline" } else if head.is_never_inline { " noinline" } else { "" }
        let waiting = self.waiting(w, unit)
        let place = self.end_debug()
        self.text.out.write_format(f"define {emit_links.linkage(w, unit)} i1 {waiting}(ptr %a{FRAME}, ptr %a{TASK}) nounwind{more} #0{place} {{\nentry:\n{self.entry}{copies}  br label %b0\n{self.body}{self.tail}}}\n\n")
        self.blocking_function(w, unit)
    }

    // A place in the frame, from the start of the function on.
    fn in_frame(inout self, bytes: u32) -> Value {
        let made = self.new_temp()
        self.entry.write_format(f"  {made} = getelementptr inbounds nuw i8, ptr %a{FRAME}, i64 {bytes}\n")
        made
    }

    // `@fN`: runs a frame on the stack.
    fn blocking_function(inout self, w: Whole, unit: u32) {
        self.start()
        let head = w.head(unit)
        let result = w.result(unit)
        let word = self.word_given(w, unit)
        self.body.write_format(f"  store i32 0, ptr %frame, align {w.plan(unit).align}\n")
        let frame = emit_llvm_text.value(ValueKind.Param, FRAME)
        for (i, at) in w.plan(unit).params.iter().enumerate() {
            let number = i.wrapping_to_u32()
            let its = if is_pointer(w, unit, number + 1) { PTR } else { self.text.word(w, w.param(unit, number).0) }
            let param = emit_llvm_text.value(ValueKind.Param, number)
            let place = self.behind(frame, at)
            self.store(its, param, place, shape(w, unit, number + 1).1)
        }
        let name = self.named(w, w.own(names.BLOCK_ON))
        let more = self.own_caller(w, names.BLOCK_ON)
        let waiting = self.waiting(w, unit)
        self.body.write_format(f"  call void {name}(i64 ptrtoint (ptr {waiting} to i64), i64 %number{more})\n")
        if w.plan(unit).result == NONE || word == emit_llvm_text.VOID && !head.gives_memory { self.body.push_str("  ret void\n") } else {
            let from = self.behind(frame, w.plan(unit).result)
            if head.gives_memory {
                self.copy_value(w, result, emit_llvm_text.value(ValueKind.Param, emit_llvm_text.RESULT_MEMORY), from)
                self.body.push_str("  ret void\n")
            } else {
                let made = self.load_result(w, result, from)
                self.body.write_format(f"  ret {word} {made}\n")
            }
        }
        let body = self.body.replaced("%frame", f"{frame}".to_string().as_str())
        let name = self.named(w, unit)
        let params = self.parameters(w, unit)
        self.text.out.write_format(f"define {emit_links.linkage(w, unit)} {word} {name}({params}) nounwind #0 {{\nentry:\n  {frame} = alloca [{w.plan(unit).size} x i8], align {w.plan(unit).align}\n  %number = ptrtoint ptr {frame} to i64\n{body}}}\n\n")
    }

    // Writes an instruction where the function may wait. Says if it was one.
    pub fn write_point(inout self, w: Whole, ins: Ins, at: u32) -> bool {
        var number = NONE
        for of in self.points { if of.0 == at { number = of.1 } }
        if number == NONE { return false }
        let point = w.plan(self.unit).frames.points[checked number.to_usize()]
        let behind = self.new_label()
        if ins.op == Op.DropIf {
            let flag = self.address(w, ins.b)
            let is_there = self.load(I1, flag, 1)
            let yes = self.new_label()
            self.branch(is_there, yes, behind)
            self.begin(yes)
        }
        let (run, waits, done) = (self.new_label(), self.new_label(), self.new_label())
        let callee = if point.ends_group { w.own(GROUP_WAIT) } else { point.callee }
        if callee == NONE {
            self.go(waits)
            self.begin(run)
            self.go(done)
        } else {
            if point.ends_group {
                // The only field is the address of the group.
                let area = self.callee
                let from = self.address(w, ins.a)
                let group = self.load(I64, from, 8)
                let to = self.behind(area, w.plan(callee).params[checked 0])
                self.store(I64, group, to, 8)
            } else { self.fill_frame(w, ins, at, callee) }
            self.body.write_format(f"  store i32 0, ptr {self.callee}, align 8\n")
            self.go(run)
            self.begin(run)
            let waiting = self.waiting(w, callee)
            let is_done = self.call(I1, f"{waiting}".to_string().as_str(), f"ptr {self.callee}, ptr %a{TASK}".to_string().as_str())
            self.branch(is_done, done, waits)
        }
        self.begin(waits)
        self.move_kept(w, point.first, point.count, true)
        self.body.write_format(f"  store i32 {number + 1}, ptr %a{FRAME}, align 8\n  ret i1 0\nr{number + 1}:\n")
        self.move_kept(w, point.first, point.count, false)
        self.go(run)
        self.begin(done)
        if callee != NONE && !point.ends_group && ins.a != NONE && w.plan(callee).result != NONE {
            let area = self.callee
            let from = self.behind(area, w.plan(callee).result)
            let to = self.address(w, ins.a)
            self.copy_value(w, w.result(callee), to, from)
        }
        if mir_types.is_end(ins.op) { self.jump(self.number(w, ins.c)) } else {
            self.go(behind)
            self.begin(behind)
        }
        true
    }

    // The arguments of a call.
    fn fill_frame(inout self, w: Whole, ins: Ins, at: u32, callee: u32) {
        let area = self.callee
        for i in 0..self.number(w, ins.c + 1) {
            let operand = self.number(w, ins.c + 2 + i)
            let (ty, _) = w.param(callee, i)
            var (word, value) = (PTR, emit_llvm_text.POISON)
            if !is_pointer(w, callee, i + 1) {
                word = self.text.word(w, ty)
                value = self.value(w, operand)
            } else if needs_memory(w, callee, i, operand) {
                for of in w.plan(self.unit).values { if of.0 == at && of.1 == i { value = self.in_frame(of.2) } }
                self.store_operand(w, value, operand)
            } else { value = self.memory_with(w, operand) }
            let to = self.behind(area, w.plan(callee).params[checked i.to_usize()])
            self.store(word, value, to, shape(w, callee, i + 1).1)
        }
    }

    // Copies the locals that are read later into the frame, or back.
    fn move_kept(inout self, w: Whole, first: u32, count: u32, goes_in: bool) {
        for local in w.plan(self.unit).frames.live[checked first.to_usize()..(first + count).to_usize()] {
            let at = w.plan(self.unit).kept[checked local.to_usize()]
            if at == NONE { continue }
            let (size, align) = shape(w, self.unit, local)
            let place = self.in_frame(at)
            let home = self.homes[checked local.to_usize()].at
            let (to, from) = if goes_in { (place, home) } else { (home, place) }
            self.body.write_format(f"  call void @llvm.memcpy.p0.p0.i64(ptr align {align} {to}, ptr align {align} {from}, i64 {size}, i1 false)\n")
        }
    }

    // The address of a new group. It is odd if the function ends its groups by waiting as a task: `std/core/tasks.ks` has those.
    pub fn new_group(inout self, w: Whole) -> Value {
        let waits = self.waits && w.plan(self.unit).frames.points.iter().any(fn(point) => point.ends_group)
        self.call_own(w, if waits { GROUP_NEW } else { emit_calls.JOBS_NEW }, "")
    }

    // The number of the task that runs. Only a function that waits has one.
    pub fn current_task(inout self) -> Value {
        if !self.waits {
            self.leave_open("the task of a function that does not wait")
            return emit_llvm_text.POISON
        }
        self.convert("ptrtoint", PTR, emit_llvm_text.value(ValueKind.Param, TASK), I64)
    }
}
