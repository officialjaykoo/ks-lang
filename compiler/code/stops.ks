// What a program says when it stops: one line with the place, the reason and the numbers.
//
// A function of std that may stop gets the place of its caller as its last parameter, so that the line names the code of the program. LLVM drops it
// where the function is inlined. In a hot loop the line has no numbers: LLVM would keep an index for them, and unroll less.

use base.ids.NO_ROW
use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.emit_waits
use code.whole.Overflow
use code.whole.Whole
use mir.mir_types
use mir.mir_types.ConstKind
use mir.mir_types.Lists
use mir.mir_types.Op
use mir.mir_types.Step
use mir.mir_types.Unit
use parse.files.File
use parse.tree.NodeKind
use parse.tree.NONE

// A function that drops a value in at most so many steps is a part of each function that does it.
pub comptime let FEW_STEPS: u32 = 32

// The most characters of a condition that the line has.
comptime let MOST: usize = 120

// Those that may stop, besides `assert`: they get memory.
comptime let GETTING: Array[Str, 7] = ["__out_of_memory", "__mem_alloc", "__mem_realloc", "__mem_alloc_raw", "__ptr_alloc", "__ptr_alloc_zeroed", "__ptr_realloc"]

pub type Stops {
    // By unit: if its last parameter is the place of its caller.
    pub has_caller: List[bool],
    // By unit: if a pointer to it goes to C.
    pub is_for_c: List[bool],
    // Where the blocks of each unit start in `hot`. One more at the end.
    first: List[u32],
    hot: List[bool],
    // Where each line of the files of the program starts, and where these start for each file.
    lines: List[u32],
    files: List[u32],
}

impl Stops {
    pub fn new() -> Stops {
        Stops(has_caller: List.new(), is_for_c: List[bool].new(), first: List.new(), hot: List.new(), lines: List.new(), files: List.new())
    }

    pub fn of(w: Whole) -> Stops {
        var made = Stops.new()
        made.find_hot(w)
        made.find_callers(w)
        for module in w.s.program.modules {
            made.files.push(made.lines.len().wrapping_to_u32())
            made.lines.push(0)
            for (i, byte) in module.file.src.as_bytes().iter().enumerate() { if byte == 10 { made.lines.push(i.wrapping_to_u32() + 1) } }
        }
        made.files.push(made.lines.len().wrapping_to_u32())
        made
    }

    pub fn is_hot(self, unit: u32, block: u32) -> bool {
        self.hot[checked (self.first[checked unit.to_usize()] + block).to_usize()]
    }

    // The blocks in the innermost loops, and those of the functions without loops that run in one: they are called there, or through a pointer.
    fn find_hot(inout self, w: Whole) {
        let count = w.unit_count()
        // For each unit the units that it calls, with the block.
        var calls = List[(u32, u32)].new()
        var ends = List[u32].new()
        var has_loop = List[bool].filled(count, false)
        var is_called = List[bool].filled(count, false)
        for number in 0..count.wrapping_to_u32() {
            let u = w.unit(number)
            self.first.push(self.hot.len().wrapping_to_u32())
            for b in 0..u.blocks.count {
                let block = w.lists(number).block(u, b)
                self.hot.push(false)
                if block.in_loop != NONE { has_loop[checked number.to_usize()] = true }
                let end = w.lists(number).instruction(u, block.end - 1)
                if end.op != Op.Call { continue }
                let callee = w.middle.summaries.unit_of(w.lists(number).function(u, end.b))
                if callee == NONE { continue }
                calls.push((b, callee))
                is_called[checked callee.to_usize()] = true
            }
            ends.push(calls.len().wrapping_to_u32())
        }
        self.first.push(self.hot.len().wrapping_to_u32())
        // Here one that calls a function with a loop has one too.
        var goes_on = true
        while goes_on {
            goes_on = false
            for f in 0..count {
                if has_loop[checked f] { continue }
                for call in calls_of(calls, ends, f) {
                    if has_loop[checked call.1.to_usize()] {
                        has_loop[checked f] = true
                        goes_on = true
                    }
                }
            }
        }
        var todo = List[u32].new()
        for f in 0..count { if !is_called[checked f] && w.unit(f.wrapping_to_u32()).body != NONE && f.wrapping_to_u32() != w.main { todo.push(f.wrapping_to_u32()) } }
        for number in 0..count.wrapping_to_u32() {
            let u = w.unit(number)
            let mine = calls_of(calls, ends, number.to_usize())
            // The loops with another one inside, or with a call of a function that has one.
            var others = List[u32].new()
            for b in 0..u.blocks.count {
                let block = w.lists(number).block(u, b)
                if block.in_loop == b && block.around != NONE { others.push(block.around) }
            }
            for call in mine { if has_loop[checked call.1.to_usize()] { others.push(w.lists(number).block(u, call.0).in_loop) } }
            for b in 0..u.blocks.count {
                let loop_of = w.lists(number).block(u, b).in_loop
                if loop_of == NONE || others.contains(loop_of) { continue }
                self.hot[checked (self.first[checked number.to_usize()] + b).to_usize()] = true
                for call in mine { if call.0 == b { todo.push(call.1) } }
            }
        }
        var is_seen = List[bool].filled(count, false)
        loop {
            let f = match todo.pop() {
                Some(next) => next.to_usize(),
                None => break,
            }
            if has_loop[checked f] || is_seen[checked f] { continue }
            is_seen[checked f] = true
            for i in self.first[checked f]..self.first[checked f + 1] { self.hot[checked i.to_usize()] = true }
            for call in calls_of(calls, ends, f) { todo.push(call.1) }
        }
    }

    // The functions of std that may stop, or call one that may. Not those that are called through a pointer.
    fn find_callers(inout self, w: Whole) {
        let count = w.unit_count()
        var can_have = List[bool].filled(count, false)
        for number in 0..count.wrapping_to_u32() {
            let u = w.unit(number)
            let head = w.head(number)
            can_have[checked number.to_usize()] = u.body != NONE && u.inner == NONE && !head.is_export && !emit_waits.does_wait(w, number) && w.is_in_std(head.row)
        }
        self.is_for_c = List[bool].filled(count, false)
        for item in w.p.known.own_drops {
            let unit = if item == NONE { NONE } else { w.middle.summaries.unit_of(item) }
            if unit != NONE { can_have[checked unit.to_usize()] = false }
        }
        var calls = List[(u32, u32)].new()
        var ends = List[u32].new()
        for number in 0..count.wrapping_to_u32() {
            let u = w.unit(number)
            self.has_caller.push(w.options.overflow == Overflow.StopInStd || may_stop(w, w.lists(number), u))
            for i in 0..u.consts.count {
                let constant = w.lists(number).constant(u, i)
                if constant.kind != ConstKind.Function || w.p.kind(w.lists(number).ty(u, constant.ty)) != Kind.CFnType { continue }
                let unit = w.middle.summaries.unit_of(w.lists(number).function(u, constant.low.wrapping_to_u32()))
                if unit == NONE { continue }
                can_have[checked unit.to_usize()] = false
                self.is_for_c[checked unit.to_usize()] = true
            }
            for b in 0..u.blocks.count {
                let end = w.lists(number).instruction(u, w.lists(number).block(u, b).end - 1)
                if end.op != Op.Call { continue }
                let callee = w.middle.summaries.unit_of(w.lists(number).function(u, end.b))
                if callee != NONE { calls.push((b, callee)) }
            }
            ends.push(calls.len().wrapping_to_u32())
        }
        // Calls of a function that cannot have it end the chain.
        var goes_on = true
        while goes_on {
            goes_on = false
            for f in 0..count {
                if self.has_caller[checked f] { continue }
                for call in calls_of(calls, ends, f) {
                    if self.has_caller[checked call.1.to_usize()] && can_have[checked call.1.to_usize()] {
                        self.has_caller[checked f] = true
                        goes_on = true
                    }
                }
            }
        }
        for f in 0..count { if !can_have[checked f] { self.has_caller[checked f] = false } }
    }

    // `PATH:LINE:COLUMN`, or which function of std it is.
    pub fn place(self, w: Whole, unit: u32, node: u32) -> String {
        let u = w.unit(unit)
        if u.body == NONE { return "the runtime".to_string() }
        let row = w.head(unit).row
        if w.is_in_std(row) {
            let of = w.p.checked_program.heads.decls.rows[checked row]
            if of.owner == NO_ROW || w.p.checked_program.heads.decls.rows[checked of.owner].kind == NodeKind.Impl { return f"the standard library, in `{w.all.name(of.name)}`".to_string() }
            return f"the standard library, in `{w.all.name(w.p.checked_program.heads.decls.rows[checked of.owner].name)}.{w.all.name(of.name)}`".to_string()
        }
        let (path, line, column) = self.position(w, unit, node)
        f"{path}:{line}:{column}".to_string()
    }

    // The path, the line and the column of a node in a function that somebody wrote, or without one of its head. Std is one place.
    pub fn position(self, w: Whole, unit: u32, node: u32) -> (String, usize, usize) {
        let u = w.unit(unit)
        let row = w.head(unit).row
        if w.is_in_std(row) { return ("<prelude>".to_string(), 1, 1) }
        let at = w.p.checked_program.heads.spot(w.s, row)
        let module = at.which.index() - w.s.std.len()
        let (first, last) = if node == NONE { (at.decl.first, at.decl.last) } else { (w.p.nodes_of(u.body, u.inner).node(node).first, w.p.nodes_of(u.body, u.inner).node(node).last) }
        let start = w.s.file(at.which).span(at.part, first, last, w.all).start
        let (line, column) = self.line_of(module, start)
        (w.s.program.modules[checked module].path.clone(), line, column)
    }

    // The line and the column of a byte of a file, both from 1.
    fn line_of(self, module: usize, start: u32) -> (usize, usize) {
        // The last line that starts there or before.
        var (low, high) = (self.files[checked module].to_usize(), self.files[checked module + 1].to_usize())
        while high - low > 1 {
            let half = (low + high) / 2
            if self.lines[checked half] <= start { low = half } else { high = half }
        }
        (low - self.files[checked module].to_usize() + 1, (start - self.lines[checked low] + 1).to_usize())
    }

    // The module of a function of the program, and its first and last line.
    pub fn range(self, w: Whole, unit: u32) -> (usize, usize, usize) {
        let at = w.p.checked_program.heads.spot(w.s, w.head(unit).row)
        let span = w.s.file(at.which).span(at.part, at.decl.first, at.decl.last, w.all)
        let module = at.which.index() - w.s.std.len()
        (module, self.line_of(module, span.start).0, self.line_of(module, span.end).0)
    }

    // Why an `assert` fails, with what is in it, as a format of C.
    pub fn assert_reason(self, w: Whole, unit: u32, node: u32) -> String {
        let u = w.unit(unit)
        let row = w.head(unit).row
        if node == NONE || row == NO_ROW || w.is_in_std(row) { return "assert failed".to_string() }
        let at = w.p.checked_program.heads.spot(w.s, row)
        let of = w.p.nodes_of(u.body, u.inner).node(node)
        let span = w.s.file(at.which).span(at.part, of.first, of.last, w.all)
        let text = w.s.file(at.which).src.as_str()[checked span.start.to_usize()..span.end.to_usize()]
        // The compiler made it, for the loop there.
        if !text.starts_with("assert(") || !text.ends_with(")") { return "what this loop needs does not hold".to_string() }
        var condition = String.new()
        var (letters, is_open) = (0usize, false)
        for c in text[checked 7..text.byte_len() - 1].chars() {
            if c == ' ' || c == '\n' || c == '\r' || c == '\t' {
                is_open = letters > 0
                continue
            }
            if is_open {
                letters += 1
                if letters <= MOST { condition.push(' ') }
            }
            letters += 1
            if letters <= MOST { condition.push(c) }
            is_open = false
        }
        let more = if letters > MOST { "..." } else { "" }
        f"assert failed: {as_format(condition.as_str())}{more}".to_string()
    }
}

// The text as a format of C.
pub fn as_format(text: Str) -> String {
    var made = String.with_capacity(text.byte_len())
    for c in text.chars() {
        if c == '%' { made.push('%') }
        made.push(c)
    }
    made
}

fn calls_of(calls: List[(u32, u32)], ends: List[u32], f: usize) -> Slice[(u32, u32)] {
    calls[checked (if f == 0 { 0 } else { ends[checked f - 1].to_usize() })..ends[checked f].to_usize()]
}

// Whether the unit itself may.
fn may_stop(w: Whole, m: Lists, u: Unit) -> bool {
    for i in 0..u.paths.count {
        let step = m.path(u, i).step
        if step == Step.Index || step == Step.CheckedIndex || (w.options.check_proofs && step == Step.SureIndex) { return true }
    }
    for i in 0..u.ins.count {
        let ins = m.instruction(u, i)
        let is_open = w.options.check_proofs || ins.flags & mir_types.IS_SURE == 0
        let stops = match ins.op {
            Op.Div => is_open && is_whole_number(w, type_of(m, u, ins.c)),
            Op.Rem => is_open && is_whole_number(w, type_of(m, u, ins.c)),
            Op.Slice => is_open || type_of(m, u, ins.b) == check_types.STR,
            Op.Load => is_open,
            Op.Store => is_open,
            Op.Box => true,
            Op.Stop => true,
            Op.Check => true,
            Op.CallBuiltin => ins.b == names.ASSERT || GETTING[..].iter().any(fn(name) => name == w.all.name(ins.b)),
            _ => false,
        }
        if stops { return true }
    }
    false
}

// The id of the type of an operand.
pub fn type_of(m: Lists, u: Unit, operand: u32) -> u32 {
    let number = mir_types.number_of(operand)
    m.ty(u, if mir_types.kind_of(operand) == mir_types.CONST { m.constant(u, number).ty } else { m.place(u, number).ty })
}

fn is_whole_number(w: Whole, ty: u32) -> bool {
    let of = w.item(ty)
    if of.kind == Kind.Simd { of.a < check_types.F32 } else { ty < check_types.F32 }
}
