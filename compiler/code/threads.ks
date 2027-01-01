// Starts threads and tasks, and runs loops on all threads.
//
// Each needs a small function that the system or the scheduler of std calls by its address: it takes the values out of memory, calls the closure or
// the kernel, and gives back what that leaves. The module gets one for each closure and kernel, behind the functions of the program.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.builtins.heap_align
use code.emit_calls
use code.constants
use code.emit_calls.without_comma
use code.emit_links
use code.emit_llvm_text
use code.emit_llvm_text.I1
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.VOID
use code.emit_llvm_text.Word
use code.emit_waits
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.alias
use mir.mir_types
use mir.mir_types.Ins
use mir.known
use parse.tree.NONE

@derive(Copy, Eq)
pub enum LaterKind {
    // Those of `thread_spawn`, of a `ThreadScope` and of a task: the function of the closure, and its type.
    Thread, Scoped, Task,
    // The part of a loop: the kernel, and the function that joins or `NONE`.
    Part,
    // Joins two results: the function.
    Join,
}

// A function that the module has to get.
@derive(Copy, Eq)
pub type Later {
    pub kind: LaterKind,
    pub a: u32,
    pub b: u32,
    pub version: u32,
}

impl Writer {
    fn later(inout self, kind: LaterKind, a: u32, b: u32) {
        let made = Later(kind: kind, a: a, b: b, version: self.version)
        if !self.text.later.contains(made) { self.text.later.push(move made) }
    }

    // Memory of the program for a value.
    fn allocate_bytes(inout self, w: Whole, size: u32, align: u32) -> Value {
        self.call_own(w, names.MEMORY_ALLOC, f"i64 {size}, i64 {align}".to_string().as_str())
    }

    fn allocate_for(inout self, w: Whole, ty: u32) -> Value {
        self.allocate_bytes(w, w.layouts.size(ty), heap_align(w, ty))
    }

    fn free_value(inout self, w: Whole, ty: u32, at: Value) {
        let _ = self.call_own(w, names.MEMORY_DEALLOC, f"ptr {at}, i64 {w.layouts.size(ty)}, i64 {heap_align(w, ty)}".to_string().as_str())
    }

    pub fn spawn(inout self, w: Whole, ins: Ins) {
        let unit = w.middle.summaries.unit_of(w.lists(self.unit).function(self.u, self.number(w, ins.c + 1)))
        let closure = self.number(w, ins.c + 2)
        let ty = self.type_of(w, closure)
        if ins.b != NONE && mir_types.kind_of(ins.b) != mir_types.INOUT { self.start_task(w, ins, unit, closure, ty) } else {
            let env = self.allocate_for(w, ty)
            self.store_operand(w, env, closure)
            if ins.b == NONE { self.start_thread(w, ins, unit, ty, env) } else {
                self.later(LaterKind.Scoped, unit, ty)
                let number = self.text.number_of(unit)
                let handle = self.call(I64, "@__ks_thread_spawn", f"ptr @scoped{number}{emit_links.mark_of(self.version)}, ptr {env}".to_string().as_str())
                let scope = self.address(w, mir_types.number_of(ins.b))
                let _ = self.call_own(w, names.PUSH_HANDLE, f"ptr {scope}, i64 {handle}".to_string().as_str())
            }
        }
        self.jump(self.number(w, ins.c))
    }

    fn start_thread(inout self, w: Whole, ins: Ins, unit: u32, ty: u32, env: Value) {
        self.later(LaterKind.Thread, unit, ty)
        let result = self.allocate_for(w, w.result(unit))
        // For the thread: the closure, where the result goes, and the cell that says when it is there.
        let all = self.allocate_bytes(w, 24, 8)
        self.store(PTR, env, all, 8)
        let second = self.behind(all, 8)
        self.store(PTR, result, second, 8)
        let cell = self.call_own(w, emit_calls.CELL_NEW, "i64 0, i64 0")
        let third = self.behind(all, 16)
        self.store(I64, cell, third, 8)
        let number = self.text.number_of(unit)
        let handle = self.call(I64, "@__ks_thread_spawn", f"ptr @thread{number}{emit_links.mark_of(self.version)}, ptr {all}".to_string().as_str())
        if ins.a == NONE { return }
        let to = self.address(w, ins.a)
        let its = self.type_at(w, ins.a)
        for (i, value) in [handle, result, cell][..].iter().enumerate() {
            let place = self.behind(to, w.layouts.offset(w.p, its, i.wrapping_to_u32()))
            self.store(if i == 1 { PTR } else { I64 }, value, place, 8)
        }
    }

    // The memory of a task has the closure, and behind it the frame if it waits.
    fn start_task(inout self, w: Whole, ins: Ins, unit: u32, closure: u32, ty: u32) {
        self.later(LaterKind.Task, unit, ty)
        let place = self.memory_with(w, ins.b)
        let group = self.load(I64, place, 8)
        let waits = emit_waits.does_wait(w, unit)
        let frame = if waits { frame_in_task(w, unit, ty) } else { 0 }
        let size = if waits { frame + w.plan(unit).size } else { w.layouts.size(ty) }
        let number = self.text.number_of(unit)
        let task = self.call_own(w, emit_calls.TASK_NEW, f"i64 {group}, i64 {size}, i64 ptrtoint (ptr @task{number}{emit_links.mark_of(self.version)} to i64)".to_string().as_str())
        let at = self.convert("inttoptr", I64, task, PTR)
        self.store_operand(w, at, closure)
        if waits {
            let first = self.behind(at, frame)
            self.store(I32, emit_llvm_text.int(0), first, 8)
            let param = self.behind(first, w.plan(unit).params[checked 0])
            self.store(PTR, at, param, 8)
        }
        let result = w.result(unit)
        if result != check_types.UNIT {
            let cell = self.call_own(w, emit_calls.CELL_NEW, f"i64 {w.layouts.size(result)}, i64 {group}".to_string().as_str())
            let slot = self.in_front(at)
            self.body.write_format(f"  store i64 {cell}, ptr {slot}, align 8\n")
            if ins.a != NONE {
                // A `Task[T]` is the address of the result.
                let number = self.two("add", I64, cell, emit_llvm_text.int(64))
                let there = self.convert("inttoptr", I64, number, PTR)
                let to = self.address(w, ins.a)
                self.store(PTR, there, to, 8)
            }
        }
        let _ = self.call_own(w, emit_calls.TASK_START, f"i64 {task}".to_string().as_str())
    }

    // Where a task has the address of the cell for its result: right in front of its memory.
    fn in_front(inout self, at: Value) -> Value {
        let made = self.register()
        self.body.write_format(f"  {made} = getelementptr inbounds i8, ptr {at}, i64 -8\n")
        made
    }

    pub fn par_for(inout self, w: Whole, ins: Ins) {
        let kernel = w.middle.summaries.unit_of(w.lists(self.unit).function(self.u, ins.b))
        let joins = self.number(w, ins.c + 1)
        let join = if joins == NONE { NONE } else { w.middle.summaries.unit_of(w.lists(self.unit).function(self.u, joins)) }
        let start = self.value(w, self.number(w, ins.c + 2))
        let end = self.value(w, self.number(w, ins.c + 3))
        // The scheduler does not know if they have a sign: for it, only two equal ones are an empty range.
        let ty = w.param(kernel, 0).0
        let runs = self.two(if check_types.is_signed(ty) { "icmp slt" } else { "icmp ult" }, I64, start, end)
        let last = self.choose_value(runs, I64, end, start)
        let grain = if self.number(w, ins.c + 4) == NONE { emit_llvm_text.int(1) } else { self.value(w, self.number(w, ins.c + 4)) }
        let count = self.number(w, ins.c + 6)
        let (offsets, size, align) = captures_of(w, kernel, count)
        let bytes = self.text.same(f"[{if size == 0 { 1u32 } else { size }} x i8]".to_string().as_str())
        let env = self.memory_of(bytes, align)
        for i in 0..count {
            let operand = self.number(w, ins.c + 7 + i)
            let place = self.behind(env, offsets[checked i.to_usize()])
            self.store_operand(w, place, operand)
        }
        self.later(LaterKind.Part, kernel, join)
        if join == NONE {
            let number = self.text.number_of(kernel)
            let _ = self.call_own(w, emit_calls.PAR_FOR, f"i64 {start}, i64 {last}, i64 {grain}, i64 ptrtoint (ptr @part{number}{emit_links.mark_of(self.version)} to i64), i64 {self.number_of_address(env)}".to_string().as_str())
            return self.jump(self.number(w, ins.c))
        }
        self.later(LaterKind.Join, join, NONE)
        let sum_ty = w.param(join, 0).0
        let (sum, first) = (self.memory(w, sum_ty), self.memory(w, sum_ty))
        self.store_operand(w, sum, self.number(w, ins.c + 5))
        self.copy_value(w, sum_ty, first, sum)
        // For the parts: the captures, and the first value.
        let both = self.memory_of(emit_llvm_text.VIEW, 8)
        self.store(PTR, env, both, 8)
        let second = self.behind(both, 8)
        self.store(PTR, first, second, 8)
        let (a, b) = (self.number_of_address(both), self.number_of_address(sum))
        let number = self.text.number_of(kernel)
        let joined = self.text.number_of(join)
        let _ = self.call_own(w, emit_calls.PAR_REDUCE, f"i64 {start}, i64 {last}, i64 {grain}, i64 ptrtoint (ptr @part{number}{emit_links.mark_of(self.version)} to i64), i64 ptrtoint (ptr @join{joined}{emit_links.mark_of(self.version)} to i64), i64 {a}, i64 {b}, i64 {w.layouts.size(sum_ty)}, i64 {w.layouts.align(sum_ty)}".to_string().as_str())
        // The first value counts once, whatever parts there were.
        let ran = self.two("icmp ne", I64, start, last)
        let (yes, behind) = (self.new_label(), self.new_label())
        self.branch(ran, yes, behind)
        self.begin(yes)
        let number = self.text.number_of(join)
        self.body.write_format(f"  call void @join{number}{emit_links.mark_of(self.version)}(ptr {first}, ptr {sum})\n")
        self.go(behind)
        self.begin(behind)
        if ins.a != NONE {
            let to = self.address(w, ins.a)
            self.copy_value(w, sum_ty, to, first)
        }
        self.jump(self.number(w, ins.c))
    }

    fn number_of_address(inout self, at: Value) -> Value {
        self.convert("ptrtoint", PTR, at, I64)
    }

    // The functions that the others name.

    pub fn write_later(inout self, w: Whole, of: Later) {
        self.start()
        self.version = of.version
        self.unit = of.a
        let number = self.text.number_of(of.a)
        self.u = w.unit(of.a)
        let first = emit_llvm_text.value(ValueKind.Param, 0)
        let second = emit_llvm_text.value(ValueKind.Param, 1)
        match of.kind {
            LaterKind.Thread => {
                self.run_thread(w, of.a, of.b, first)
                self.close(I32, f"@thread{number}{emit_links.mark_of(self.version)}(ptr {first})".to_string().as_str())
            }
            LaterKind.Scoped => {
                let name = self.named(w, of.a)
                self.body.write_format(f"  call void {name}(ptr {first})\n")
                self.free_value(w, of.b, first)
                self.body.push_str("  ret i32 0\n")
                self.close(I32, f"@scoped{number}{emit_links.mark_of(self.version)}(ptr {first})".to_string().as_str())
            }
            LaterKind.Task => {
                self.run_task(w, of.a, of.b, first, second)
                self.close(I1, f"@task{number}{emit_links.mark_of(self.version)}(ptr {first}, ptr {second})".to_string().as_str())
            }
            LaterKind.Part => self.run_part(w, of.a, of.b),
            LaterKind.Join => {
                let ty = w.param(of.a, 1).0
                let name = self.named(w, of.a)
                if w.layouts.goes_by_pointer(w.p, ty) { self.body.write_format(f"  call void {name}(ptr {first}, ptr {second})\n") } else {
                    let value = self.load_type(w, ty, second)
                    self.body.write_format(f"  call void {name}(ptr {first}, {self.text.word(w, ty)} {value})\n")
                }
                self.body.push_str("  ret void\n")
                self.close(VOID, f"@join{number}{emit_links.mark_of(self.version)}(ptr {first}, ptr {second})".to_string().as_str())
            }
        }
    }

    fn close(inout self, word: Word, head: Str) {
        self.text.out.write_format(f"define private {word} {head} nounwind #{self.group()} {{\nentry:\n{self.entry}  br label %start\nstart:\n{self.body}{self.tail}}}\n\n")
    }

    // Calls a closure whose captures are at `env`, and writes the result to `to`.
    fn call_closure(inout self, w: Whole, unit: u32, env: Value, to: Value) {
        let result = w.result(unit)
        let name = self.named(w, unit)
        if w.head(unit).gives_memory { return self.body.write_format(f"  call void {name}(ptr {to}, ptr {env})\n") }
        let word = self.result_word(w, result)
        let made = self.call(word, f"{name}".to_string().as_str(), f"ptr {env}".to_string().as_str())
        if word != VOID { self.store_result(w, result, made, to) }
    }

    fn run_thread(inout self, w: Whole, unit: u32, ty: u32, all: Value) {
        let env = self.load(PTR, all, 8)
        let second = self.behind(all, 8)
        let result = self.load(PTR, second, 8)
        let third = self.behind(all, 16)
        let cell = self.load(I64, third, 8)
        let _ = self.call_own(w, names.MEMORY_DEALLOC, f"ptr {all}, i64 24, i64 8".to_string().as_str())
        self.call_closure(w, unit, env, result)
        self.free_value(w, ty, env)
        // The handle waits for the end of the thread, so it takes care of the cell and the result.
        let _ = self.call_own(w, emit_calls.CELL_DONE, f"i64 {cell}".to_string().as_str())
        self.body.push_str("  ret i32 0\n")
    }

    fn run_task(inout self, w: Whole, unit: u32, ty: u32, at: Value, task: Value) {
        let result = w.result(unit)
        var frame = emit_llvm_text.POISON
        if emit_waits.does_wait(w, unit) {
            frame = self.behind(at, frame_in_task(w, unit, ty))
            let waiting = self.waiting(w, unit)
            let is_done = self.call(I1, f"{waiting}".to_string().as_str(), f"ptr {frame}, ptr {task}".to_string().as_str())
            let (done, waiting) = (self.new_label(), self.new_label())
            self.branch(is_done, done, waiting)
            self.begin(waiting)
            self.body.push_str("  ret i1 0\n")
            self.begin(done)
        } else if result == check_types.UNIT { self.call_closure(w, unit, at, emit_llvm_text.POISON) }
        if result != check_types.UNIT {
            let slot = self.in_front(at)
            let cell = self.load(I64, slot, 8)
            let start = self.convert("inttoptr", I64, cell, PTR)
            let to = self.behind(start, 64)
            if frame.kind == ValueKind.Poison { self.call_closure(w, unit, at, to) } else {
                let from = self.behind(frame, w.plan(unit).result)
                self.copy_value(w, result, to, from)
            }
            let is_unwanted = self.call_own(w, emit_calls.CELL_DONE, f"i64 {cell}".to_string().as_str())
            let (drops, behind) = (self.new_label(), self.new_label())
            self.branch(is_unwanted, drops, behind)
            self.begin(drops)
            self.drop_at(w, result, to)
            let _ = self.call_own(w, names.CELL_GIVE, f"i64 {cell}".to_string().as_str())
            self.go(behind)
            self.begin(behind)
        }
        self.body.push_str("  ret i1 1\n")
    }

    // Calls the kernel with a part of the range, and the captures out of memory.
    fn captured_constant(inout self, w: Whole, kernel: u32, number: u32, ty: u32) -> Option[Value] {
        match w.captured.get(kernel.to_u64() << 32 | number.to_u64()) {
            Some(at) => if w.layouts.goes_by_pointer(w.p, ty) { None } else { self.short(w, constants.of(w, at), ty) },
            None => None,
        }
    }

    fn run_part(inout self, w: Whole, kernel: u32, join: u32) {
        let joins = join != NONE
        let count = self.u.params - 2 - (if joins { 2u32 } else { 0 })
        let (offsets, _, _) = captures_of(w, kernel, count)
        let sum_ty = if joins { w.param(join, 0).0 } else { NONE }
        let gives_fields = joins && w.layouts.goes_by_pointer(w.p, sum_ty)
        var env = emit_llvm_text.value(ValueKind.Param, 2)
        var first = emit_llvm_text.POISON
        if joins {
            let second = self.behind(env, 8)
            first = self.load(PTR, second, 8)
            env = self.load(PTR, env, 8)
        }
        var args = "i64 %a0, i64 %a1, ".to_string()
        for i in 0..count {
            let (ty, flags) = w.param(kernel, i + 2)
            match self.captured_constant(w, kernel, i, ty) {
                Some(value) => {
                    args.write_format(f"{self.text.word(w, ty)} {value}, ")
                    continue
                }
                None => {}
            }
            let place = self.behind(env, offsets[checked i.to_usize()])
            if flags & mir_types.IS_INOUT == 0 && !w.p.has(ty, known.IS_AGGREGATE) {
                if w.layouts.goes_by_pointer(w.p, ty) {
                    args.write_format(f"ptr {place}, ")
                    continue
                }
                let value = self.load_type(w, ty, place)
                args.write_format(f"{self.text.word(w, ty)} {value}, ")
                continue
            }
            let from = self.load(PTR, place, 8)
            // The pointer, length and capacity of a list of atomics or locks are copied, and then stay in registers. LLVM knows that memory behind
            // the pointer in `env` can only be read where it is read, so a load behind a check would stay in the loop. Nothing can change the list
            // while the loop runs, and nothing that starts in a part lives longer. Other lists stay where they are: with their pointers in
            // registers, LLVM makes gathers of short sums over `a[i[k]]`, which are slower.
            let has_cells = !gives_fields && w.item(ty).kind == Kind.Declared && w.p.has(ty, known.HAS_ELEMENTS) && !w.p.has(ty, known.HAS_COLUMNS) && w.has_cell(writer.element_of(w, ty))
            if !has_cells || w.facts_of(kernel, i + 2) != alias.NO_ALIAS | alias.READ_ONLY {
                args.write_format(f"ptr {from}, ")
                continue
            }
            let own = self.memory(w, ty)
            self.copy_value(w, ty, own, from)
            args.write_format(f"ptr {own}, ")
        }
        if joins {
            if gives_fields { args.write_format(f"ptr {first}, ") } else {
                let value = self.load_type(w, sum_ty, first)
                args.write_format(f"{self.text.word(w, sum_ty)} {value}, ")
            }
            args.push_str("ptr %a3, ")
        }
        let name = self.named(w, kernel)
        self.body.write_format(f"  call void {name}({without_comma(args)})\n  ret void\n")
        let more = if joins { ", ptr %a3" } else { "" }
        let number = self.text.number_of(kernel)
        self.close(VOID, f"@part{number}{emit_links.mark_of(self.version)}(i64 %a0, i64 %a1, ptr %a2{more})".to_string().as_str())
    }
}

// Where the frame of a task that waits is in its memory.
fn frame_in_task(w: Whole, unit: u32, ty: u32) -> u32 {
    let align = w.plan(unit).align
    (w.layouts.size(ty) + align - 1) & !(align - 1)
}

// Where the captures of a kernel are in memory, and the size and alignment of all. One with fields is a pointer.
fn captures_of(w: Whole, kernel: u32, count: u32) -> (List[u32], u32, u32) {
    var offsets = List[u32].with_capacity(count.to_usize())
    var (size, align) = (0u32, 8u32)
    for i in 0..count {
        let (ty, flags) = w.param(kernel, i + 2)
        let is_pointer = flags & mir_types.IS_INOUT != 0 || w.p.has(ty, known.IS_AGGREGATE)
        let (its, by) = if is_pointer { (8u32, 8u32) } else { (w.layouts.size(ty), w.layouts.align(ty)) }
        size = (size + by - 1) & !(by - 1)
        offsets.push(size)
        size += its
        if by > align { align = by }
    }
    (move offsets, size, align)
}
