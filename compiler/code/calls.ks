// Calls: of functions, of closures in a box, and of closures that run on what is inside of something.
//
// The parameters of a function are the memory for its result, if that is large; then its own ones, where a value with fields is a pointer; and then
// the place of the caller, if it may stop the program.

use base.names
use check.types
use check.types.Kind
use code.target
use code.text
use code.text.I64
use code.text.PTR
use code.text.Value
use code.text.ValueKind
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.form
use mir.form.Ins
use mir.known
use parse.tree.NodeKind
use parse.tree.NONE

// Of the functions of std that the compiler calls: see `Whole.own`.
pub comptime let PAR_FOR: u32 = names.BLOCK_ON + 3
pub comptime let PAR_REDUCE: u32 = names.BLOCK_ON + 4
pub comptime let JOBS_NEW: u32 = names.BLOCK_ON + 5
pub comptime let TASK_NEW: u32 = names.BLOCK_ON + 6
pub comptime let TASK_START: u32 = names.BLOCK_ON + 7
pub comptime let CELL_NEW: u32 = names.BLOCK_ON + 8
pub comptime let CELL_DONE: u32 = names.BLOCK_ON + 9

// All parameters of a function of C stand in front of a `...`.
comptime let ALL: u32 = 0xFFFF_FFFF

// What LLVM has to know of a small number that goes to C or comes from there: who gives it fills 32 bits, and Clang relies on it.
pub fn extended(ty: u32) -> Str {
    if ty == types.I8 || ty == types.I16 { return " signext" }
    if ty == types.U8 || ty == types.U16 || ty == types.BOOL { " zeroext" } else { "" }
}

impl Writer {
    // One of these functions, with the text of its arguments.
    pub fn call_own(inout self, w: Whole, name: u32, args: Str) -> Value {
        let unit = w.own(name)
        let more = self.own_caller(w, name)
        let word = self.result_word(w, w.result(unit))
        let name = self.named(w, unit)
        self.call(word, f"{name}".to_string().as_str(), f"{args}{if args.is_empty() && !more.is_empty() { more.as_str()[checked 2..] } else { more.as_str() }}".to_string().as_str())
    }

    // The last argument for it, if it wants to know who calls it.
    pub fn own_caller(inout self, w: Whole, name: u32) -> String {
        if !w.head(w.own(name)).has_caller { return String.new() }
        f", ptr {self.stop_place(w)}".to_string()
    }

    pub fn call_function(inout self, w: Whole, ins: Ins) {
        let item = w.lists(self.unit).function(self.u, ins.b)
        let unit = w.middle.summaries.unit_of(item)
        if unit == NONE {
            self.call_extern(w, ins, item)
            return self.jump(self.number(w, ins.c))
        }
        let head = w.head(unit)
        let result = w.result(unit)
        var args = String.new()
        let to = if head.gives_memory { self.result_memory(w, ins.a, result) } else { text.POISON }
        if head.gives_memory { args.write_format(f"ptr {to}, ") }
        for i in 0..self.number(w, ins.c + 1) {
            let operand = self.number(w, ins.c + 2 + i)
            let (ty, flags) = w.param(unit, i)
            if form.kind_of(operand) == form.INOUT || flags & form.IS_INOUT != 0 {
                args.write_format(f"ptr {self.address(w, form.number_of(operand))}, ")
                continue
            }
            if !w.layouts.goes_by_pointer(w.p, ty) {
                let value = self.value(w, operand)
                args.write_format(f"{self.text.word(w, ty)} {value}, ")
                continue
            }
            // What is lent stays where it is, unless the result goes there.
            let is_const = form.kind_of(operand) == form.CONST
            let is_over = head.gives_memory && !is_const && ins.a != NONE && self.in_place.share(self.place(w, ins.a), self.place(w, form.number_of(operand)))
            let is_lent = flags & (form.IS_MOVE | form.IS_VAR) == 0 && !is_over
            if is_lent || self.in_place.is_given(self.block, i) {
                args.write_format(f"ptr {self.memory_with(w, operand)}, ")
                continue
            }
            let own = self.memory(w, ty)
            self.store_operand(w, own, operand)
            args.write_format(f"ptr {own}, ")
        }
        if head.has_caller { args.write_format(f"ptr {self.stop_place(w)}, ") }
        let word = if head.gives_memory { text.VOID } else { self.result_word(w, result) }
        let name = self.named(w, unit)
        let made = self.call(word, f"{name}".to_string().as_str(), without_comma(args))
        self.take_result(w, ins.a, result, head.gives_memory, made)
        self.jump(self.number(w, ins.c))
    }

    // Where a function writes its result.
    fn result_memory(inout self, w: Whole, to: u32, ty: u32) -> Value {
        if to == NONE { self.memory(w, ty) } else { self.address(w, to) }
    }

    fn take_result(inout self, w: Whole, to: u32, ty: u32, is_there: bool, value: Value) {
        if is_there || to == NONE || ty == types.UNIT { return }
        if value.kind == ValueKind.Poison { return }
        let at = self.address(w, to)
        self.store_result(w, ty, value, at)
    }

    // The name of a function of C, which the module declares then. LLVM only knows what it does if its types are right.
    pub fn declare_extern(inout self, w: Whole, item: u32) -> u32 {
        let name = w.p.checked_program.heads.decls.rows[checked w.item(item).a.to_usize()].name
        let named = self.named_params(w, w.all.name(name))
        var (result, params) = (" void".to_string(), String.new())
        for (i, ty) in w.p.checked_program.heads.of(w.item(item).a).iter().enumerate() {
            if i == 0 { result = f"{extended(ty)} {self.result_word(w, ty)}".to_string() } else if i.wrapping_to_u32() <= named { params.write_format(f"{self.text.word(w, ty)}{extended(ty)}, ") }
        }
        if named != ALL { params.push_str("..., ") }
        self.text.declare(f"declare{result} @{w.all.name(name)}({without_comma(params)})".to_string().as_str())
        name
    }

    // How many parameters of a function of C stand in front of its `...`, where that matters.
    fn named_params(self, w: Whole, name: Str) -> u32 {
        if w.options.system.platform().parts_variadic { for of in target.VARIADIC[..] { if of.0 == name { return of.1 } } }
        ALL
    }

    fn call_extern(inout self, w: Whole, ins: Ins, item: u32) {
        let name = self.declare_extern(w, item)
        let named = self.named_params(w, w.all.name(name))
        var (args, front) = (String.new(), String.new())
        for i in 0..self.number(w, ins.c + 1) {
            let operand = self.number(w, ins.c + 2 + i)
            let ty = self.type_of(w, operand)
            if w.p.has(ty, known.IS_AGGREGATE) { return self.leave_open("a value with fields for C") }
            if i < named { front.write_format(f"{self.text.word(w, ty)}, ") }
            let value = self.value(w, operand)
            args.write_format(f"{self.text.word(w, ty)} {value}, ")
        }
        // With `...` LLVM wants the type of the function.
        let of = if named == ALL { String.new() } else { f"({front}...) ".to_string() }
        self.finish_c_call(w, ins, f"{of}@{w.all.name(name)}".to_string().as_str(), args)
    }

    fn finish_c_call(inout self, w: Whole, ins: Ins, name: Str, args: String) {
        let result = if ins.a == NONE { types.UNIT } else { self.type_at(w, ins.a) }
        let word = self.result_word(w, result)
        let made = self.call(word, name, without_comma(args))
        self.take_result(w, ins.a, result, false, made)
    }

    // Through a closure in a box, or a pointer that C has too.
    pub fn call_boxed(inout self, w: Whole, ins: Ins) {
        let callee = self.type_of(w, ins.b)
        let is_c = w.item(callee).kind == Kind.CFnType
        let result = if ins.a == NONE { types.UNIT } else { self.type_at(w, ins.a) }
        let gives_memory = !is_c && w.layouts.is_returned_in_memory(w.p, result)
        var args = String.new()
        var function = text.POISON
        if is_c { function = self.value(w, ins.b) } else {
            let at = self.memory_with(w, ins.b)
            function = self.load(PTR, at, 8)
            let behind = self.behind(at, 16)
            let taken = self.load(PTR, behind, 8)
            if gives_memory { args.write_format(f"ptr {self.result_memory(w, ins.a, result)}, ") }
            args.write_format(f"ptr {taken}, ")
        }
        for i in 0..self.number(w, ins.c + 1) {
            let operand = self.number(w, ins.c + 2 + i)
            let ty = self.type_of(w, operand)
            if form.kind_of(operand) == form.INOUT { args.write_format(f"ptr {self.address(w, form.number_of(operand))}, ") } else if w.p.has(ty, known.IS_AGGREGATE) || (!is_c && w.layouts.goes_by_pointer(w.p, ty)) {
                let is_over = gives_memory && form.kind_of(operand) != form.CONST && ins.a != NONE && self.in_place.share(self.place(w, ins.a), self.place(w, form.number_of(operand)))
                // The closure may change what it gets for its own.
                if form.kind_of(operand) == form.COPY && !is_over { args.write_format(f"ptr {self.memory_with(w, operand)}, ") } else {
                    let own = self.memory(w, ty)
                    self.store_operand(w, own, operand)
                    args.write_format(f"ptr {own}, ")
                }
            } else {
                let value = self.value(w, operand)
                let way = if is_c { extended(ty) } else { "" }
                args.write_format(f"{self.text.word(w, ty)}{way} {value}, ")
            }
        }
        let word = if gives_memory { text.VOID } else { self.result_word(w, result) }
        let made = self.call(word, f"{function}".to_string().as_str(), without_comma(args))
        self.take_result(w, ins.a, result, gives_memory, made)
        self.jump(self.number(w, ins.c))
    }

    // `with_ref` and its like: see `form.LOOKS`.
    pub fn call_inside(inout self, w: Whole, ins: Ins) {
        let how = self.number(w, ins.c + 1)
        let first = self.number(w, ins.c + 2)
        let unit = w.middle.summaries.unit_of(w.lists(self.unit).function(self.u, self.number(w, ins.c + 3)))
        let ty = self.type_of(w, ins.b)
        let is_counted = w.is_std(ty, names.RC) || w.is_std(ty, names.ARC)
        let result = w.result(unit)
        let to = if ins.a == NONE { NONE } else { self.type_at(w, ins.a) }
        // Where the answer of the closure goes.
        let whole = if how == form.GETS { if ins.a == NONE { self.memory(w, to) } else { self.address(w, ins.a) } } else { text.POISON }
        let (none, behind) = (self.new_label(), self.new_label())
        let at = if is_counted {
            let place = self.memory_with(w, ins.b)
            if first != NONE {
                let of = w.middle.summaries.unit_of(w.lists(self.unit).function(self.u, first))
                var args = f"ptr {place}".to_string()
                if w.head(of).has_caller { args.write_format(f", ptr {self.stop_place(w)}") }
                let word = self.result_word(w, w.result(of))
                let name = self.named(w, of)
                let made = self.call(word, f"{name}".to_string().as_str(), args.as_str())
                if how == form.GETS {
                    let yes = self.new_label()
                    self.branch(made, yes, none)
                    self.begin(yes)
                }
            }
            let start = self.load(PTR, place, 8)
            // Behind the two counts.
            let align = w.layouts.align(w.p.checked_program.heads.pool.list(w.item(ty))[checked 0])
            self.behind(start, if align > 16 { align } else { 16 })
        } else if w.item(ty).kind == Kind.Ptr {
            let place = self.value(w, ins.b)
            if how == form.GETS {
                let yes = self.new_label()
                let is_there = self.two("icmp ne", PTR, place, text.NULL)
                self.branch(is_there, yes, none)
                self.begin(yes)
            }
            place
        } else {
            let place = self.memory_with(w, ins.b)
            self.load(PTR, place, 8)
        }
        let closure = self.number(w, ins.c + 4)
        let its = self.type_of(w, closure)
        let env = self.memory(w, its)
        self.store_operand(w, env, closure)
        let gives_memory = w.head(unit).gives_memory
        let target = if how == form.GETS { self.behind(whole, w.layouts.offset_in(w.p, to, 0, 0)) } else if gives_memory { self.result_memory(w, ins.a, result) } else { text.POISON }
        var args = if gives_memory { f"ptr {target}, ptr {env}, ".to_string() } else { f"ptr {env}, ".to_string() }
        let (inner, flags) = w.param(unit, 1)
        if flags & form.IS_INOUT != 0 || w.layouts.goes_by_pointer(w.p, inner) { args.write_format(f"ptr {at}, ") } else {
            let value = self.load_type(w, inner, at)
            args.write_format(f"{self.text.word(w, inner)} {value}, ")
        }
        let word = if gives_memory { text.VOID } else { self.result_word(w, result) }
        let name = self.named(w, unit)
        let made = self.call(word, f"{name}".to_string().as_str(), without_comma(args))
        if how == form.GETS {
            if !gives_memory && word != text.VOID { self.store_result(w, result, made, target) }
            self.store_variant(w, to, 0, whole)
            self.go(behind)
            self.begin(none)
            self.store_variant(w, to, 1, whole)
            self.go(behind)
            self.begin(behind)
        } else { self.take_result(w, ins.a, result, gives_memory, made) }
        self.jump(self.number(w, ins.c))
    }

    // Moves a closure to the heap: the function, the one that drops it, and where its captures are.
    pub fn box_closure(inout self, w: Whole, ins: Ins) -> Value {
        let ty = self.type_of(w, ins.b)
        let unit = w.middle.summaries.unit_of(ty)
        let align = w.layouts.align(ty)
        let env = self.call_own(w, names.MEMORY_ALLOC, f"i64 {w.layouts.size(ty)}, i64 {if align > 16 { align } else { 16 }}".to_string().as_str())
        self.store_operand(w, env, ins.b)
        var drop = 0usize
        while drop < self.text.box_drops.len() && self.text.box_drops[drop] != ty { drop += 1 }
        if drop == self.text.box_drops.len() { self.text.box_drops.push(ty) }
        let function = self.named(w, unit)
        let a = self.insert(text.BOXED, text.POISON, PTR, function, 0)
        let b = self.insert(text.BOXED, a, PTR, text.value(ValueKind.BoxDrop, drop.wrapping_to_u32()), 1)
        self.insert(text.BOXED, b, PTR, env, 2)
    }

    // The function that drops the captures of a closure in a box, and the box.
    pub fn drop_box(inout self, w: Whole, number: usize, ty: u32) {
        self.start()
        let env = text.value(ValueKind.Param, 0)
        self.drop_at(w, ty, env)
        let align = w.layouts.align(ty)
        let free = self.named(w, w.own(names.MEMORY_DEALLOC))
        // No function of the program is around it.
        let runtime = self.text.text("the runtime")
        let place = if w.head(w.own(names.MEMORY_DEALLOC)).has_caller { f", ptr @s{runtime}".to_string() } else { String.new() }
        self.text.out.write_format(f"define private void @d{number}(ptr {env}) nounwind #0 {{\n{self.body}  call void {free}(ptr {env}, i64 {w.layouts.size(ty)}, i64 {if align > 16 { align } else { 16 }}{place})\n  ret void\n}}\n\n")
    }
}

pub fn without_comma(args: String) -> Str {
    if args.is_empty() { "" } else { args.as_str()[checked ..args.byte_len() - 2] }
}
