// Runs typed code at compile time: the expression of a constant or of a `comptime` block, with all functions that it calls.
//
// Memory is one list of words that grows and shrinks like a stack. A number, a `bool` and a `char` are one word, see `numbers.ks`, a
// text is the id of its value in the pool, and `()` is nothing. The parts of an array, tuple or `type` are one behind the other, and
// an `enum` is the number of its variant and room for the largest one. So nothing is in the pool but the result, and an element of an
// array changes in its place. The value of an expression is on top when it has run, and what it left below goes away with the
// statement.
//
// Steps are counted as in Rust, as an error names the place of the step that is one too many.

use base.ids.FileId
use base.ids.NO_ROW
use base.names
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.eval.numbers
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.float_at
use parse.files.int_at
use parse.files.text_at
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

comptime let MOST_STEPS: u32 = 1000000
comptime let MOST_CALLS: u32 = 64

// The place of an error that is about no place, as Rust has it.
comptime let NOWHERE: (u32, u32) = (NONE, NONE)

// What comes after a statement or expression.
@derive(Copy, Eq)
enum Flow { Next, Break, Continue, Return }

// The function that runs.
@derive(Copy)
type Frame {
    // The number of its body, for `Heads.body`.
    body: u32,
    which: FileId,
    part: Part,
    // Where its locals start in memory, and in `offsets` where each of them is from there.
    base: usize,
    locals: usize,
    result: u32,
}

pub type Machine {
    memory: List[u128],
    steps: u32,
    calls: u32,
    // The words of each type, plus 1.
    widths: List[u32],
    // By type and number of a field: the words in front of it.
    fields: Map[u64, u32],
    // By body, where its offsets start.
    layouts: Map[u32, usize],
    offsets: List[usize],
    pub fault: Option[BodyError],
}

// Runs the node `root` of a body that has no parameters. Its value has the type `ty`.
pub fn run(inout h: Heads, s: Sources, number: u32, root: u32, ty: u32, inout fault: Option[BodyError]) -> Result[u32, Fail] {
    var m = Machine(memory: List.new(), steps: 0, calls: 0, widths: List.new(), fields: Map.new(), layouts: Map.new(), offsets: List.new(), fault: None)
    let made = m.start(&h, s, number, root, ty)
    fault = m.fault
    made
}

impl Machine {
    fn start(inout self, inout h: Heads, s: Sources, number: u32, root: u32, ty: u32) -> Result[u32, Fail] {
        let frame = self.enter(&h, s, number, 0)?
        self.grow(&h, number, 0)?
        // Rust counts no step for a block that is no expression.
        let is_block = h.body(number).node(root).op == Op.Block
        let flow = if is_block { self.block(&h, s, frame, root)? } else { self.expr(&h, s, frame, root)? }
        if flow == Flow.Break || flow == Flow.Continue { return Err(Fail.Open) }
        if flow == Flow.Return && frame.result != ty { return Err(Fail.Open) }
        let start = self.memory.len() - self.width(&h, s, ty)?
        self.stored(&h, s, ty, start)
    }

    fn fail(inout self, h: Heads, frame: Frame, kind: Wrong, at: (u32, u32)) -> BodyError {
        var e = BodyError.new(kind, at.0, at.1)
        e.row = h.body(frame.body).row
        e
    }

    fn wrong[T](inout self, e: BodyError) -> Result[T, Fail] {
        self.fault = Some(e)
        Err(Fail.Reported)
    }

    // One of the errors that say nothing but themselves.
    fn text[T](inout self, h: Heads, frame: Frame, number: u32, at: (u32, u32)) -> Result[T, Fail] {
        var e = self.fail(h, frame, Wrong.AtComptime, at)
        e.number = number
        self.wrong(e)
    }

    fn tick(inout self, h: Heads, frame: Frame, at: (u32, u32)) -> Result[(), Fail] {
        self.steps += 1
        if self.steps > MOST_STEPS { self.text(h, frame, mistakes.STEPS, at) } else { Ok(()) }
    }

    // The words of a type.
    fn width(inout self, inout h: Heads, s: Sources, ty: u32) -> Result[usize, Fail] {
        let i = ty.to_usize()
        while self.widths.len() <= i { self.widths.push(0) }
        if self.widths[checked i] > 0 { return Ok(self.widths[checked i].to_usize() - 1) }
        let item = h.pool.item(ty)
        var words = 1usize
        match item.kind {
            Kind.Fixed => { if ty == check_types.UNIT || ty == check_types.NEVER { words = 0 } }
            Kind.FnItem => { words = 0 }
            Kind.Array => {
                let of = self.width(&h, s, item.a)?
                let count = match length_of(h, ty) {
                    Some(count) => count,
                    None => return Err(Fail.Open),
                }
                if of > 0 && count > (1usize << 26usize) / of { return Err(Fail.Open) }
                words = of * count
            }
            Kind.Tuple => {
                words = 0
                for n in 0..h.pool.list(item).len() {
                    let part = h.pool.list(item)[checked n]
                    words += self.width(&h, s, part)?
                }
            }
            Kind.Declared => {
                words = 0
                if h.decls.rows[checked item.row()].kind == NodeKind.Type {
                    for n in 0..h.fields_of(s, ty)? {
                        let of = h.field(s, ty, n)?
                        words += self.width(&h, s, of)?
                    }
                } else {
                    for v in 0..h.member_count(s, item.row()) {
                        let of = self.payload(&h, s, ty, v)?
                        if of > words { words = of }
                    }
                    words += 1
                }
            }
            Kind.Param => return Err(Fail.Open),
            Kind.Member => return Err(Fail.Open),
            _ => {}
        }
        while self.widths.len() <= i { self.widths.push(0) }
        self.widths[checked i] = words.wrapping_to_u32() + 1
        Ok(words)
    }

    // The words of the values in a variant.
    fn payload(inout self, inout h: Heads, s: Sources, ty: u32, variant: u32) -> Result[usize, Fail] {
        let _ = h.fields_of(s, ty)?
        let v = h.member_at(s, h.pool.item(ty).row(), variant)
        var words = 0usize
        for n in v.first..v.first + v.count {
            let of = h.field(s, ty, n.to_usize())?
            words += self.width(&h, s, of)?
        }
        Ok(words)
    }

    // The type of a field of a `type` or tuple.
    fn field_type(inout self, inout h: Heads, s: Sources, ty: u32, number: u32) -> Result[u32, Fail] {
        let item = h.pool.item(ty)
        if item.kind == Kind.Tuple { return Ok(h.pool.list(item)[checked number.to_usize()]) }
        h.field(s, ty, number.to_usize())
    }

    fn field_start(inout self, inout h: Heads, s: Sources, ty: u32, number: u32) -> Result[usize, Fail] {
        let key = ty.to_u64() << 32u64 | number.to_u64()
        match self.fields.get(key) {
            Some(known) => return Ok(known.to_usize()),
            None => {}
        }
        var words = 0usize
        for n in 0..number {
            let of = self.field_type(&h, s, ty, n)?
            words += self.width(&h, s, of)?
        }
        let _ = self.fields.insert(key, words.wrapping_to_u32())
        Ok(words)
    }

    // The frame of a function whose locals start at `base`.
    fn enter(inout self, inout h: Heads, s: Sources, number: u32, base: usize) -> Result[Frame, Fail] {
        let row = h.body(number).row
        let result = h.body(number).result
        let at = h.spot(s, row)
        let locals = match self.layouts.get(number) {
            Some(start) => start,
            None => {
                let start = self.offsets.len()
                var words = 0usize
                for i in 0..h.body(number).locals.len() {
                    self.offsets.push(words)
                    let ty = h.body(number).locals[checked i].ty
                    words += self.width(&h, s, ty)?
                }
                self.offsets.push(words)
                let _ = self.layouts.insert(number, start)
                start
            }
        }
        Ok(Frame(body: number, which: at.which, part: at.part, base: base, locals: locals, result: result))
    }

    // Room for all locals of a function.
    fn grow(inout self, inout h: Heads, number: u32, base: usize) -> Result[(), Fail] {
        let end = base + self.offsets[checked self.layouts.get(number).unwrap_or(0) + h.body(number).locals.len()]
        if end > 1usize << 27usize { return Err(Fail.Open) }
        while self.memory.len() < end { self.memory.push(0) }
        Ok(())
    }

    fn local(self, frame: Frame, id: u32) -> usize {
        frame.base + self.offsets[checked frame.locals + id.to_usize()]
    }

    // Copies words to the top.
    fn push_words(inout self, from: usize, count: usize) {
        for i in from..from + count {
            let word = self.memory[checked i]
            self.memory.push(word)
        }
    }

    // Moves the words on top down to `to`, and what is behind them goes away.
    fn lower(inout self, to: usize, count: usize) {
        let from = self.memory.len() - count
        if from == to { return }
        for i in 0..count {
            let word = self.memory[checked from + i]
            self.memory[checked to + i] = word
        }
        self.memory.truncate(to + count)
    }

    // The word on top.
    fn pop(inout self) -> u128 {
        self.memory.pop().unwrap()
    }

    // A block, whose value is on top at the end.
    fn block(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[Flow, Fail] {
        let list = h.body(frame.body).node(id).a
        let count = h.body(frame.body).number(list + 1)
        let height = self.memory.len()
        for i in 0..count {
            let stmt = h.body(frame.body).number(list + 2 + i)
            let flow = self.stmt(&h, s, frame, stmt)?
            if flow != Flow.Next { return Ok(flow) }
            self.memory.truncate(height)
        }
        let tail = h.body(frame.body).number(list)
        if tail == NONE { Ok(Flow.Next) } else { self.expr(&h, s, frame, tail) }
    }

    fn stmt(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[Flow, Fail] {
        let node = h.body(frame.body).node(id)
        match node.op {
            Op.Let => {
                let value = h.body(frame.body).node(node.b)
                self.tick(h, frame, (value.first, value.last))?
                let flow = self.expr(&h, s, frame, node.b)?
                if flow != Flow.Next { return Ok(flow) }
                let words = self.width(&h, s, value.ty)?
                let (from, to) = (self.memory.len() - words, self.local(frame, node.a))
                self.copy_words(from, to, words)
                Ok(Flow.Next)
            }
            Op.HoldLen => Ok(Flow.Next),
            Op.HoldElements => Ok(Flow.Next),
            Op.HoldOthers => Ok(Flow.Next),
            Op.Lend => {
                let place = h.body(frame.body).node(node.b)
                self.text(h, frame, mistakes.BORROWED, (place.first, place.last))
            }
            Op.Defer => self.text(h, frame, mistakes.DEFERRED, (node.first, node.last)),
            Op.ErrDefer => self.text(h, frame, mistakes.DEFERRED, (node.first, node.last)),
            Op.For => self.for_loop(&h, s, frame, node),
            Op.While => {
                let height = self.memory.len()
                let test = h.body(frame.body).node(node.a)
                loop {
                    self.memory.truncate(height)
                    self.tick(h, frame, (test.first, test.last))?
                    let flow = self.expr(&h, s, frame, node.a)?
                    if flow != Flow.Next { return Ok(flow) }
                    if self.pop() == 0 { break }
                    let inner = self.block(&h, s, frame, node.b)?
                    if inner == Flow.Break { break }
                    if inner == Flow.Return { return Ok(inner) }
                }
                self.memory.truncate(height)
                Ok(Flow.Next)
            }
            Op.Loop => {
                let height = self.memory.len()
                loop {
                    self.memory.truncate(height)
                    self.tick(h, frame, NOWHERE)?
                    let inner = self.block(&h, s, frame, node.a)?
                    if inner == Flow.Break { break }
                    if inner == Flow.Return { return Ok(inner) }
                }
                self.memory.truncate(height)
                Ok(Flow.Next)
            }
            _ => {
                let op = assigned_with(node.op)
                if op == Op.Let { self.expr(&h, s, frame, id) } else { self.assign(&h, s, frame, node, op) }
            }
        }
    }

    fn copy_words(inout self, from: usize, to: usize, count: usize) {
        for i in 0..count {
            let word = self.memory[checked from + i]
            self.memory[checked to + i] = word
        }
    }

    fn for_loop(inout self, inout h: Heads, s: Sources, frame: Frame, node: hir.Node) -> Result[Flow, Fail] {
        let (local, from, to) = (h.body(frame.body).number(node.b), h.body(frame.body).number(node.b + 1), h.body(frame.body).number(node.b + 2))
        let start = h.body(frame.body).node(from)
        if !check_exprs.is_int(start.ty) { return Err(Fail.Open) }
        let height = self.memory.len()
        let flow = self.expr(&h, s, frame, from)?
        if flow != Flow.Next { return Ok(flow) }
        let other = self.expr(&h, s, frame, to)?
        if other != Flow.Next { return Ok(other) }
        let end = self.pop().wrapping_to_i128()
        var at = self.pop().wrapping_to_i128()
        while at < end {
            self.memory.truncate(height)
            self.tick(h, frame, (start.first, start.last))?
            let place = self.local(frame, local)
            self.memory[checked place] = at.wrapping_to_u128()
            let inner = self.block(&h, s, frame, node.a)?
            if inner == Flow.Break { break }
            if inner == Flow.Return { return Ok(inner) }
            at += 1
        }
        self.memory.truncate(height)
        Ok(Flow.Next)
    }

    // `op` is `Assign`, or the operator that is in front of the `=`.
    fn assign(inout self, inout h: Heads, s: Sources, frame: Frame, node: hir.Node, op: Op) -> Result[Flow, Fail] {
        let target = h.body(frame.body).node(node.a)
        self.tick(h, frame, (target.first, target.last))?
        let height = self.memory.len()
        let flow = self.expr(&h, s, frame, node.b)?
        if flow != Flow.Next { return Ok(flow) }
        var words = self.width(&h, s, h.body(frame.body).node(node.b).ty)?
        if op != Op.Assign {
            self.read(&h, s, frame, node.a)?
            let old = self.pop()
            let new = self.pop()
            let made = self.calculate(h, frame, op, old, new, target.ty, (target.first, target.last))?
            self.memory.push(made)
            words = 1
        }
        let at = self.written_place(&h, s, frame, node.a)?
        self.copy_words(height, at, words)
        self.memory.truncate(height)
        Ok(Flow.Next)
    }

    fn calculate(inout self, h: Heads, frame: Frame, op: Op, a: u128, b: u128, ty: u32, at: (u32, u32)) -> Result[u128, Fail] {
        match numbers.calculated(op, a, b, ty) {
            Some(made) => Ok(made),
            None => {
                if b != 0 || (op != Op.Div && op != Op.Rem) { return Err(Fail.Open) }
                self.text(h, frame, if op == Op.Div { mistakes.DIVIDED } else { mistakes.REMAINDER }, at)
            }
        }
    }

    // The value of a place, on top.
    fn read(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[(), Fail] {
        let height = self.memory.len()
        let ty = h.body(frame.body).node(id).ty
        let at = self.place(&h, s, frame, id)?
        let words = self.width(&h, s, ty)?
        self.push_words(at, words)
        self.lower(height, words)
        Ok(())
    }

    // Where a place is in memory. What a call returned stays on top until the caller is done.
    fn place(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[usize, Fail] {
        let node = h.body(frame.body).node(id)
        match node.op {
            Op.Local => Ok(self.local(frame, node.a)),
            Op.Field => {
                let base = self.place(&h, s, frame, node.a)?
                let of = h.body(frame.body).node(node.a).ty
                Ok(base + self.field_start(&h, s, of, node.b)?)
            }
            Op.Index => {
                let base = self.place(&h, s, frame, node.a)?
                let of = h.body(frame.body).node(node.a).ty
                let index = self.index(&h, s, frame, node.b)?
                let count = match length_of(h, of) {
                    Some(count) => count,
                    None => return self.text(h, frame, mistakes.NO_ARRAY, (node.first, node.last)),
                }
                if index >= count.to_u128() { return self.out_of(&h, frame, index, count, (node.first, node.last)) }
                Ok(base + index.wrapping_to_usize() * self.width(&h, s, node.ty)?)
            }
            Op.CallPlace => self.temporary(&h, s, frame, node.a),
            Op.Deref => self.text(h, frame, mistakes.PLACE_RESULT, (node.first, node.last)),
            // A part of a value.
            _ => self.temporary(&h, s, frame, id),
        }
    }

    fn temporary(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[usize, Fail] {
        let height = self.memory.len()
        if self.expr(&h, s, frame, id)? != Flow.Next { return Err(Fail.Open) }
        Ok(height)
    }

    fn index(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[u128, Fail] {
        if self.expr(&h, s, frame, id)? != Flow.Next { return Err(Fail.Open) }
        Ok(self.pop())
    }

    fn out_of(inout self, inout h: Heads, frame: Frame, index: u128, count: usize, at: (u32, u32)) -> Result[usize, Fail] {
        var e = self.fail(h, frame, Wrong.OutOfArray, at)
        e.ty2 = h.pool.int(check_types.USIZE, index)
        e.number = count.wrapping_to_u32()
        self.wrong(e)
    }

    // The same as `place` where something is written. All indexes run first, from the last one on, and errors are at the whole place.
    fn written_place(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[usize, Fail] {
        let whole = h.body(frame.body).node(id)
        var steps = List[(hir.Node, u128)].new()
        var node = whole
        while node.op != Op.Local {
            if node.op != Op.Field && node.op != Op.Index { return self.text(h, frame, mistakes.WRITES_PLACE, (node.first, node.last)) }
            let index = if node.op == Op.Index { self.index(&h, s, frame, node.b)? } else { 0 }
            steps.push((node, index))
            node = h.body(frame.body).node(node.a)
        }
        var (at, ty) = (self.local(frame, node.a), node.ty)
        for (step, index) in steps.iter().rev() {
            if step.op == Op.Field {
                at += self.field_start(&h, s, ty, step.b)?
            } else {
                let count = match length_of(h, ty) {
                    Some(count) => count,
                    None => return Err(Fail.Open),
                }
                if index >= count.to_u128() { return self.out_of(&h, frame, index, count, (whole.first, whole.last)) }
                at += index.wrapping_to_usize() * self.width(&h, s, step.ty)?
            }
            ty = step.ty
        }
        Ok(at)
    }

    fn expr(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32) -> Result[Flow, Fail] {
        let node = h.body(frame.body).node(id)
        // Only a mark for codegen.
        if node.op == Op.Checked { return self.expr(&h, s, frame, node.a) }
        let at = (node.first, node.last)
        self.tick(h, frame, at)?
        match node.op {
            Op.Bool => self.memory.push(node.a.to_u128()),
            Op.Char => self.memory.push(node.a.to_u128()),
            Op.Int => self.memory.push(int_at(s.file(frame.which), frame.part, node.last).value),
            Op.Float => self.memory.push(numbers.of_float(float_at(s.file(frame.which), frame.part, node.last).value, node.ty)),
            Op.Str => self.memory.push(h.pool.str_value(text_at(s.file(frame.which), frame.part, node.last)).to_u128()),
            Op.Unit => {}
            Op.Value => {
                // The step of the expression is that of its whole.
                self.steps -= 1
                self.load(&h, s, frame, node.a, at)?
            }
            Op.Local => self.read(&h, s, frame, id)?,
            Op.Field => self.read(&h, s, frame, id)?,
            Op.Index => self.read(&h, s, frame, id)?,
            Op.Deref => self.read(&h, s, frame, id)?,
            Op.CallPlace => self.read(&h, s, frame, id)?,
            Op.Move => self.read(&h, s, frame, node.a)?,
            Op.Array => return self.list(&h, s, frame, node.a),
            Op.Tuple => return self.list(&h, s, frame, node.a),
            Op.Make => return self.make(&h, s, frame, node.a),
            Op.Variant => {
                let height = self.memory.len()
                self.memory.push(node.b.to_u128())
                let flow = self.make(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                self.fill(height + self.width(&h, s, node.ty)?)
            }
            Op.Filled => {
                let flow = self.expr(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                let words = self.width(&h, s, h.body(frame.body).node(node.a).ty)?
                let from = self.memory.len() - words
                // Checks how large it is.
                let _ = self.width(&h, s, node.ty)?
                let count = length_of(h, node.ty).unwrap_or(0)
                if count == 0 { self.memory.truncate(from) }
                for _ in 1usize..(if count == 0 { 1usize } else { count }) { self.push_words(from, words) }
            }
            Op.Neg => {
                let flow = self.expr(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                let bits = self.pop()
                self.memory.push(if check_exprs.is_int(node.ty) { numbers.wrapped(0u128 - bits, node.ty) } else { numbers.of_float(-numbers.to_float(bits), node.ty) })
            }
            Op.Not => {
                let flow = self.expr(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                let bits = self.pop()
                self.memory.push(if node.ty == check_types.BOOL { 1 - bits } else { numbers.wrapped(!bits, node.ty) })
            }
            Op.Cast => return self.cast(&h, s, frame, node),
            Op.WrappingCast => return self.cast(&h, s, frame, node),
            Op.TruncatedCast => return self.cast(&h, s, frame, node),
            Op.TryCast => {
                let flow = self.expr(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                let bits = self.pop()
                let (from, to) = (h.body(frame.body).node(node.a).ty, h.pool.list(h.pool.item(node.ty))[checked 0])
                let fits = numbers.fits(bits, from, to)
                self.memory.push(if fits { 0 } else { 1 })
                self.memory.push(if !fits { 0 } else if to == check_types.CHAR && check_types.is_float(from) { numbers.to_float(bits).truncated_to_u128() } else {
                    match numbers.cast(bits, from, to) {
                        Some(made) => made,
                        None => return Err(Fail.Open),
                    }
                })
            }
            Op.If => {
                let flow = self.expr(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                let other = h.body(frame.body).number(node.b + 1)
                let then = h.body(frame.body).number(node.b)
                if self.pop() != 0 { return self.branch(&h, s, frame, then, other != NONE) }
                if other != NONE { return self.expr(&h, s, frame, other) }
            }
            Op.Match => {
                let height = self.memory.len()
                let flow = self.expr(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                let of = h.body(frame.body).node(node.a).ty
                for i in 0..h.body(frame.body).number(node.b) {
                    let pattern = h.body(frame.body).number(node.b + 1 + 2 * i)
                    if !self.fits(&h, s, frame, pattern, of, height)? { continue }
                    self.memory.truncate(height)
                    let arm = h.body(frame.body).number(node.b + 2 + 2 * i)
                    return self.expr(&h, s, frame, arm)
                }
                return self.text(h, frame, mistakes.NO_ARM, at)
            }
            Op.Try => {
                let height = self.memory.len()
                let flow = self.expr(&h, s, frame, node.a)?
                if flow != Flow.Next { return Ok(flow) }
                let of = h.body(frame.body).node(node.a).ty
                let words = self.payload(&h, s, of, if self.memory[checked height] == 0 { 0 } else { 1 })?
                if self.memory[checked height] == 0 {
                    self.memory.truncate(height + 1 + words)
                    self.lower(height, words)
                    return Ok(Flow.Next)
                }
                self.memory.truncate(height + 1 + words)
                self.fill(height + self.width(&h, s, frame.result)?)
                return Ok(Flow.Return)
            }
            Op.Block => return self.block(&h, s, frame, id),
            Op.Relaxed => return self.block(&h, s, frame, node.a),
            Op.Return => {
                if node.a != NONE {
                    let flow = self.expr(&h, s, frame, node.a)?
                    if flow != Flow.Next { return Ok(flow) }
                }
                return Ok(Flow.Return)
            }
            Op.Break => return Ok(Flow.Break),
            Op.Continue => return Ok(Flow.Continue),
            Op.Call => return self.call(&h, s, frame, node.a, node.b, node.ty, at),
            Op.CallBuiltin => return self.builtin(&h, s, frame, node),
            Op.CallValue => {
                let callee = h.body(frame.body).node(node.a)
                if h.pool.item(callee.ty).kind != Kind.FnItem || callee.op != Op.Local { return self.text(h, frame, mistakes.RUNTIME_ONLY, at) }
                return self.call(&h, s, frame, callee.ty, node.b, node.ty, at)
            }
            _ => {
                if hir.is_binary(node.op) { return self.binary(&h, s, frame, node) }
                return self.text(h, frame, mistakes.RUNTIME_ONLY, at)
            }
        }
        Ok(Flow.Next)
    }

    // The value of an `if` without `else` is `()`, whatever its block has.
    fn branch(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32, has_value: bool) -> Result[Flow, Fail] {
        let height = self.memory.len()
        let flow = self.block(&h, s, frame, id)?
        if flow == Flow.Next && !has_value { self.memory.truncate(height) }
        Ok(flow)
    }

    // Zeros, up to this height.
    fn fill(inout self, height: usize) {
        while self.memory.len() < height { self.memory.push(0) }
    }

    fn cast(inout self, inout h: Heads, s: Sources, frame: Frame, node: hir.Node) -> Result[Flow, Fail] {
        let flow = self.expr(&h, s, frame, node.a)?
        if flow != Flow.Next { return Ok(flow) }
        let bits = self.pop()
        match numbers.cast(bits, h.body(frame.body).node(node.a).ty, node.ty) {
            Some(made) => self.memory.push(made),
            None => return Err(Fail.Open),
        }
        Ok(Flow.Next)
    }

    fn binary(inout self, inout h: Heads, s: Sources, frame: Frame, node: hir.Node) -> Result[Flow, Fail] {
        let flow = self.expr(&h, s, frame, node.a)?
        if flow != Flow.Next { return Ok(flow) }
        if node.op == Op.And || node.op == Op.Or {
            let is_known = (self.memory[checked self.memory.len() - 1] == 0) == (node.op == Op.And)
            if is_known { return Ok(Flow.Next) }
            let _ = self.pop()
            return self.expr(&h, s, frame, node.b)
        }
        let other = self.expr(&h, s, frame, node.b)?
        if other != Flow.Next { return Ok(other) }
        let ty = h.body(frame.body).node(node.a).ty
        if ty == check_types.UNIT { return Err(Fail.Open) }
        let b = self.pop()
        let a = self.pop()
        let made = self.calculate(h, frame, node.op, a, b, ty, (node.first, node.last))?
        self.memory.push(made)
        Ok(Flow.Next)
    }

    fn list(inout self, inout h: Heads, s: Sources, frame: Frame, list: u32) -> Result[Flow, Fail] {
        for i in 0..h.body(frame.body).number(list) {
            let part = h.body(frame.body).number(list + 1 + i)
            let flow = self.expr(&h, s, frame, part)?
            if flow != Flow.Next { return Ok(flow) }
        }
        Ok(Flow.Next)
    }

    // The fields of a literal: they run in the order of their numbers, and are in the order of the list.
    fn make(inout self, inout h: Heads, s: Sources, frame: Frame, list: u32) -> Result[Flow, Fail] {
        let start = self.memory.len()
        var order = List[(u32, usize)].with_capacity(h.body(frame.body).number(list).to_usize())
        for i in 0..h.body(frame.body).number(list) {
            let part = h.body(frame.body).number(list + 1 + i)
            order.push((part, start))
        }
        // Where each one goes.
        for i in 0..order.len() {
            let words = self.width(&h, s, h.body(frame.body).node(order[i].0).ty)?
            if i + 1 < order.len() { order[i + 1].1 = order[i].1 + words } else { self.fill(order[i].1 + words) }
        }
        order.sort_by_key(fn(o) => o.0)
        let height = self.memory.len()
        for (part, to) in order.iter() {
            let flow = self.expr(&h, s, frame, part)?
            if flow != Flow.Next { return Ok(flow) }
            self.copy_words(height, to, self.memory.len() - height)
            self.memory.truncate(height)
        }
        Ok(Flow.Next)
    }

    // Whether the value at `at` has the form of the pattern. Its variables get their parts.
    fn fits(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32, ty: u32, at: usize) -> Result[bool, Fail] {
        let node = h.body(frame.body).node(id)
        match node.op {
            Op.AnyPattern => return Ok(true),
            Op.Bind => {
                let (to, words) = (self.local(frame, node.a), self.width(&h, s, ty)?)
                self.copy_words(at, to, words)
                return Ok(true)
            }
            Op.IntPattern => return Ok(self.memory[checked at] == (node.a.to_u64() | node.b.to_u64() << 32u64).wrapping_to_i64().to_i128().wrapping_to_u128()),
            Op.BoolPattern => return Ok(self.memory[checked at] == node.a.to_u128()),
            Op.CharPattern => return Ok(self.memory[checked at] == node.a.to_u128()),
            _ => {}
        }
        var (from, first) = (at, 0u32)
        if node.op == Op.VariantPattern {
            if self.memory[checked at] != node.b.to_u128() { return Ok(false) }
            let _ = h.fields_of(s, ty)?
            first = h.member_at(s, h.pool.item(ty).row(), node.b).first
            from += 1
        }
        for i in 0..h.body(frame.body).number(node.a) {
            let of = self.field_type(&h, s, ty, first + i)?
            let part = h.body(frame.body).number(node.a + 1 + i)
            if !self.fits(&h, s, frame, part, of, from)? { return Ok(false) }
            from += self.width(&h, s, of)?
        }
        Ok(true)
    }

    fn call(inout self, inout h: Heads, s: Sources, frame: Frame, item: u32, list: u32, ty: u32, at: (u32, u32)) -> Result[Flow, Fail] {
        let row = h.pool.item(item).row()
        if h.decls.rows[checked row].kind == NodeKind.ExternFn { return self.text(h, frame, mistakes.CALLS_C, at) }
        if self.calls >= MOST_CALLS { return self.text(h, frame, mistakes.CALLS, at) }
        let of_columns = is_of_columns(h, s, item)
        let number = if of_columns { NONE } else {
            match h.ready_body(s, item)? {
                Some(number) => number,
                None => return self.text(h, frame, mistakes.NO_BODY, at),
            }
        }
        // The arguments are its first locals.
        let start = self.memory.len()
        let count = h.body(frame.body).number(list)
        for i in 0..count {
            let arg = h.body(frame.body).number(list + 1 + i)
            let node = h.body(frame.body).node(arg)
            if node.op == Op.Inout {
                self.read(&h, s, frame, node.a)?
            } else {
                let flow = self.expr(&h, s, frame, arg)?
                if flow != Flow.Next { return Ok(flow) }
            }
        }
        // Lists of an `@soa` type have no bodies, and all that make one ask for memory.
        if of_columns {
            var e = self.fail(h, frame, Wrong.RuntimeOnly, at)
            e.name = names.NULL
            return self.wrong(e)
        }
        let inner = self.enter(&h, s, number, start)?
        self.grow(&h, number, start)?
        self.calls += 1
        let r = self.block(&h, s, inner, h.body(number).root())
        self.calls -= 1
        if r.is_err() {
            // A place in another module is no place here.
            let modules = (h.decls.module(h.decls.rows[checked h.body(frame.body).row]), h.decls.module(h.decls.rows[checked row]))
            match self.fault {
                Some(e) => {
                    if modules.0 != modules.1 {
                        var moved = e
                        moved.first = at.0
                        moved.last = at.1
                        moved.row = h.body(frame.body).row
                        self.fault = Some(moved)
                    }
                }
                None => {}
            }
        }
        let flow = r?
        if flow == Flow.Break || flow == Flow.Continue { return Err(Fail.Open) }
        let words = self.width(&h, s, ty)?
        for i in 0..count {
            let node = h.body(frame.body).node(h.body(frame.body).number(list + 1 + i))
            if node.op != Op.Inout { continue }
            let to = self.written_place(&h, s, frame, node.a)?
            let (from, size) = (self.local(inner, i), self.width(&h, s, node.ty)?)
            self.copy_words(from, to, size)
        }
        self.lower(start, words)
        Ok(Flow.Next)
    }

    fn builtin(inout self, inout h: Heads, s: Sources, frame: Frame, node: hir.Node) -> Result[Flow, Fail] {
        let at = (node.first, node.last)
        let start = self.memory.len()
        let count = h.body(frame.body).number(node.b + 1)
        for i in 0..count {
            let arg = h.body(frame.body).number(node.b + 2 + i)
            if h.body(frame.body).node(arg).op == Op.Inout { return self.text(h, frame, mistakes.INOUT_ARG, at) }
            let flow = self.expr(&h, s, frame, arg)?
            if flow != Flow.Next { return Ok(flow) }
        }
        let value = if self.memory.len() > start { self.memory[checked start] } else { 0 }
        let other = if self.memory.len() > start + 1 { self.memory[checked start + 1] } else { 0 }
        self.memory.truncate(start)
        if node.a == names.ASSERT { return if value != 0 { Ok(Flow.Next) } else { self.text(h, frame, mistakes.ASSERTED, at) } }
        if node.a == names.COLD_PATH { return Ok(Flow.Next) }
        if node.a == names.SQRT {
            self.memory.push(numbers.of_float(sqrt(numbers.to_float(value)), check_types.F64))
            return Ok(Flow.Next)
        }
        if node.a == names.COMPILE_ERROR {
            var e = self.fail(h, frame, Wrong.SaysError, at)
            e.ty2 = value.wrapping_to_u32()
            return self.wrong(e)
        }
        if node.a == names.ABORT { return self.text(h, frame, mistakes.ABORTED, at) }
        // The last number is the kind of the type.
        if node.ty == check_types.I32 && h.is_sort_kind(node.a) {
            self.memory.push(h.body(frame.body).number(node.b + 2 + count).to_u128())
            return Ok(Flow.Next)
        }
        match h.bit_operator(node.a) {
            Some(op) => {
                match numbers.calculated(op, value, other, node.ty) {
                    Some(made) => self.memory.push(made),
                    None => return Err(Fail.Open),
                }
                Ok(Flow.Next)
            }
            None => {
                var e = self.fail(h, frame, Wrong.RuntimeOnly, at)
                e.name = node.a
                self.wrong(e)
            }
        }
    }

    // Pushes a value of the pool. Each part of it is a step.
    fn load(inout self, inout h: Heads, s: Sources, frame: Frame, id: u32, at: (u32, u32)) -> Result[(), Fail] {
        self.tick(h, frame, at)?
        let item = h.pool.item(id)
        match item.kind {
            Kind.Fixed => { if id != check_types.UNIT_VALUE { self.memory.push(if id == check_types.TRUE { 1 } else { 0 }) } }
            Kind.CharValue => self.memory.push(item.a.to_u128()),
            Kind.SmallInt => self.memory.push(item.b.to_u128()),
            Kind.BigInt => self.memory.push(h.pool.int_bits(item)),
            Kind.Float => self.memory.push(h.pool.float_bits(item).to_u128()),
            Kind.StrValue => self.memory.push(id.to_u128()),
            _ => {
                if item.kind != Kind.TupleValue && item.kind != Kind.ArrayValue && item.kind != Kind.TypeValue && item.kind != Kind.EnumValue { return Err(Fail.Open) }
                let start = self.memory.len()
                for i in 0..h.pool.list(item).len() {
                    let part = h.pool.list(item)[checked i]
                    if i == 0 && item.kind == Kind.EnumValue { self.memory.push(part.to_u128()) } else { self.load(&h, s, frame, part, at)? }
                }
                if item.kind == Kind.EnumValue { self.fill(start + self.width(&h, s, item.a)?) }
            }
        }
        Ok(())
    }

    // The value of the words at `at`, in the pool.
    fn stored(inout self, inout h: Heads, s: Sources, ty: u32, at: usize) -> Result[u32, Fail] {
        let item = h.pool.item(ty)
        if ty == check_types.UNIT { return Ok(check_types.UNIT_VALUE) }
        if ty == check_types.BOOL { return Ok(if self.memory[checked at] != 0 { check_types.TRUE } else { check_types.FALSE }) }
        if ty == check_types.CHAR {
            return match self.memory[checked at].wrapping_to_u32().try_to_char() {
                Some(c) => Ok(h.pool.char_value(c)),
                None => Err(Fail.Open),
            }
        }
        if check_exprs.is_int(ty) { return Ok(h.pool.int(ty, self.memory[checked at])) }
        if check_types.is_float(ty) { return Ok(h.pool.float(ty, self.memory[checked at].wrapping_to_u64())) }
        if ty == check_types.STR { return Ok(self.memory[checked at].wrapping_to_u32()) }
        var parts = List[u32].new()
        var from = at
        match item.kind {
            Kind.Array => {
                let words = self.width(&h, s, item.a)?
                for _ in 0..length_of(h, ty).unwrap_or(0) {
                    parts.push(self.stored(&h, s, item.a, from)?)
                    from += words
                }
            }
            Kind.Tuple => {
                for i in 0..h.pool.list(item).len() {
                    let of = h.pool.list(item)[checked i]
                    parts.push(self.stored(&h, s, of, from)?)
                    from += self.width(&h, s, of)?
                }
            }
            Kind.Declared => {
                var fields = (0u32, h.fields_of(s, ty)?.wrapping_to_u32())
                if h.decls.rows[checked item.row()].kind == NodeKind.Enum {
                    let v = h.member_at(s, item.row(), self.memory[checked at].wrapping_to_u32())
                    parts.push(v.number)
                    fields = (v.first, v.count)
                    from += 1
                }
                for n in fields.0..fields.0 + fields.1 {
                    let of = h.field(s, ty, n.to_usize())?
                    parts.push(self.stored(&h, s, of, from)?)
                    from += self.width(&h, s, of)?
                }
            }
            _ => return Err(Fail.Open),
        }
        let is_type = item.kind == Kind.Declared && h.decls.rows[checked item.row()].kind == NodeKind.Type
        h.pool.start()
        for part in parts { h.pool.push(part) }
        Ok(match item.kind {
            Kind.Array => h.pool.end(Kind.ArrayValue, 0),
            Kind.Tuple => h.pool.end(Kind.TupleValue, 0),
            _ => h.pool.end(if is_type { Kind.TypeValue } else { Kind.EnumValue }, ty),
        })
    }
}

// Whether it is a method of a list of an `@soa` type.
fn is_of_columns(h: Heads, s: Sources, item: u32) -> bool {
    let of = h.pool.item(item)
    let owner = h.decls.rows[checked of.row()].owner
    if owner == NO_ROW || h.decls.rows[checked owner].name != names.LIST || h.pool.list(of).is_empty() { return false }
    let element = h.pool.item(h.pool.list(of)[checked 0])
    element.kind == Kind.Declared && h.has_attribute(s, element.row(), names.SOA)
}

// The number of elements of an array.
pub fn length_of(h: Heads, ty: u32) -> Option[usize] {
    let item = h.pool.item(ty)
    if item.kind != Kind.Array { return None }
    let len = h.pool.item(item.b)
    if len.kind == Kind.SmallInt || len.kind == Kind.BigInt { Some(h.pool.int_bits(len).wrapping_to_usize()) } else { None }
}

// The operator in front of the `=`, `Assign` if there is none, or `Let` for what is no assignment.
fn assigned_with(op: Op) -> Op {
    match op {
        Op.Assign => Op.Assign,
        Op.AddAssign => Op.Add,
        Op.SubAssign => Op.Sub,
        Op.MulAssign => Op.Mul,
        Op.DivAssign => Op.Div,
        Op.RemAssign => Op.Rem,
        Op.BitAndAssign => Op.BitAnd,
        Op.BitOrAssign => Op.BitOr,
        Op.BitXorAssign => Op.BitXor,
        Op.ShlAssign => Op.Shl,
        Op.ShrAssign => Op.Shr,
        _ => Op.Let,
    }
}
