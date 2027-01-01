// Calls: of functions, of closures in a box, and of closures that run on what is inside of something.
//
// The parameters of a function are the memory for its result, if that is large; then its own ones, where a value with fields is a pointer; and then
// the place of the caller, if it may stop the program.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.c_abi
use code.c_abi.AbiPass
use code.target.SystemKind
use code.emit_llvm_text
use code.emit_llvm_text.I64
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.mir_types
use mir.mir_types.Ins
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

// What LLVM has to know of a small number that goes to C or comes from there: who gives it fills 32 bits, and Clang relies on it.
pub fn extended(ty: u32) -> Str {
    if ty == check_types.I8 || ty == check_types.I16 { return " signext" }
    if ty == check_types.U8 || ty == check_types.U16 || ty == check_types.BOOL { " zeroext" } else { "" }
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
        let to = if head.gives_memory { self.result_memory(w, ins.a, result) } else { emit_llvm_text.POISON }
        if head.gives_memory { args.write_format(f"ptr {to}, ") }
        for i in 0..self.number(w, ins.c + 1) {
            let operand = self.number(w, ins.c + 2 + i)
            let (ty, flags) = w.param(unit, i)
            if mir_types.kind_of(operand) == mir_types.INOUT || flags & mir_types.IS_INOUT != 0 {
                args.write_format(f"ptr {self.address(w, mir_types.number_of(operand))}, ")
                continue
            }
            if !w.layouts.goes_by_pointer(w.p, ty) {
                let value = self.value(w, operand)
                args.write_format(f"{self.text.word(w, ty)} {value}, ")
                continue
            }
            // What is lent stays where it is, unless the result goes there.
            let is_const = mir_types.kind_of(operand) == mir_types.CONST
            let is_over = head.gives_memory && !is_const && ins.a != NONE && self.in_place.share(self.place(w, ins.a), self.place(w, mir_types.number_of(operand)))
            let is_lent = flags & (mir_types.IS_MOVE | mir_types.IS_VAR) == 0 && !is_over
            if is_lent || self.in_place.is_given(self.block, i) {
                args.write_format(f"ptr {self.memory_with(w, operand)}, ")
                continue
            }
            let own = self.memory(w, ty)
            self.store_operand(w, own, operand)
            args.write_format(f"ptr {own}, ")
        }
        if head.has_caller { args.write_format(f"ptr {self.stop_place(w)}, ") }
        let word = if head.gives_memory { emit_llvm_text.VOID } else { self.result_word(w, result) }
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
        if is_there || to == NONE || ty == check_types.UNIT { return }
        if value.kind == ValueKind.Poison { return }
        let at = self.address(w, to)
        self.store_result(w, ty, value, at)
    }

    // The C symbol name of an `extern "C"` declaration (`@name("...")` if present, else its KS name).
    pub fn declare_extern(inout self, w: Whole, item: u32) -> String {
        let row = w.item(item).row()
        let raw_sym = if w.p.checked_program.heads.has_attribute(w.s, row, names.NAME) {
            w.name_in(row, names.NAME)
        } else {
            w.all.name(w.p.checked_program.heads.decls.rows[checked row].name).to_string()
        }
        let sym = if w.options.check_memory && w.options.system == SystemKind.Windows {
            if raw_sym.as_str() == "malloc" { "__ks_chk_malloc".to_string() } else if raw_sym.as_str() == "calloc" { "__ks_chk_calloc".to_string() } else if raw_sym.as_str() == "realloc" { "__ks_chk_realloc".to_string() } else if raw_sym.as_str() == "free" { "__ks_chk_free".to_string() } else { raw_sym }
        } else { raw_sym }
        let spot = w.p.checked_program.heads.spot(w.s, row)
        let is_var = w.s.file(spot.which).tree.number(spot.part, spot.decl.b) & 0x4000_0000 != 0
        let sig = w.p.checked_program.heads.of(row)
        let (ret_str, param_str) = self.c_sig_strings(w, sig, is_var)
        // LLVM still knows what they do then.
        let from = if w.options.system.platform().imported.contains(f" {sym} ".to_string().as_str()) { " dllimport" } else { "" }
        self.text.declare(f"declare{from}{ret_str} @{sym}({param_str})".to_string().as_str())
        sym
    }

    // Formats C ABI return type (with leading space and optional signext/zeroext) and parameter type list.
    fn c_sig_strings(inout self, w: Whole, sig: Slice[u32], is_var: bool) -> (String, String) {
        if sig.is_empty() { return (" void".to_string(), if is_var { "...".to_string() } else { String.new() }) }
        var regs = c_abi.RegState.new()
        let ret_ty = sig[checked 0]
        let rc = c_abi.classify_ret(w, ret_ty, &regs)
        var params = String.new()
        let ret_str = match rc.kind {
            AbiPass.Ignore => " void".to_string(),
            AbiPass.Direct => f"{extended(ret_ty)} {self.result_word(w, ret_ty)}".to_string(),
            AbiPass.OptPtr => " ptr".to_string(),
            AbiPass.Coerce1 => f" {rc.t0}".to_string(),
            AbiPass.Coerce2 => f" {{ {rc.t0}, {rc.t1} }}".to_string(),
            AbiPass.Sret => {
                let rw = self.text.word(w, ret_ty)
                params.write_format(f"ptr sret({rw}) align {rc.align}, ")
                " void".to_string()
            }
            _ => " void".to_string(),
        }
        for i in 1..sig.len() {
            let ty = sig[checked i]
            let pc = c_abi.classify_arg(w, ty, &regs)
            match pc.kind {
                AbiPass.Ignore => {}
                AbiPass.Direct => params.write_format(f"{self.text.word(w, ty)}{extended(ty)}, "),
                AbiPass.OptPtr => params.push_str("ptr, "),
                AbiPass.Coerce1 => params.write_format(f"{pc.t0}, "),
                AbiPass.Coerce2 => params.write_format(f"{pc.t0}, {pc.t1}, "),
                AbiPass.Indirect => params.push_str("ptr, "),
                AbiPass.ByVal => {
                    let pw = self.text.word(w, ty)
                    params.write_format(f"ptr byval({pw}) align {pc.align}, ")
                }
                _ => {}
            }
        }
        if is_var { params.push_str("..., ") }
        (move ret_str, without_comma(params).to_string())
    }

    fn call_extern(inout self, w: Whole, ins: Ins, item: u32) {
        let sym = self.declare_extern(w, item)
        let row = w.item(item).row()
        let spot = w.p.checked_program.heads.spot(w.s, row)
        let is_var = w.s.file(spot.which).tree.number(spot.part, spot.decl.b) & 0x4000_0000 != 0
        let sig = w.p.checked_program.heads.of(row)
        self.call_c_impl(w, ins, f"@{sym}".to_string().as_str(), sig, is_var)
    }

    fn call_c_impl(inout self, w: Whole, ins: Ins, callee: Str, sig: Slice[u32], is_var: bool) {
        let result = if ins.a == NONE { check_types.UNIT } else { self.type_at(w, ins.a) }
        var regs = c_abi.RegState.new()
        let rc = c_abi.classify_ret(w, result, &regs)
        var args = String.new()
        let sret_ptr = if rc.kind == AbiPass.Sret {
            let to = self.result_memory(w, ins.a, result)
            let rw = self.text.word(w, result)
            args.write_format(f"ptr sret({rw}) align {rc.align} {to}, ")
            to
        } else { emit_llvm_text.POISON }
        let fixed_count = if sig.is_empty() { 0u32 } else { sig.len().wrapping_to_u32() - 1 }
        let arg_count = self.number(w, ins.c + 1)
        for i in 0..arg_count {
            let operand = self.number(w, ins.c + 2 + i)
            let ty = self.type_of(w, operand)
            let is_extra = is_var && i >= fixed_count
            if is_extra && ty == check_types.F32 {
                let _ = c_abi.classify_arg(w, check_types.F64, &regs)
                let v = self.value(w, operand)
                let reg = self.register()
                self.body.write_format(f"  {reg} = fpext float {v} to double\n")
                args.write_format(f"double {reg}, ")
                continue
            }
            if is_extra && (ty == check_types.I8 || ty == check_types.I16) {
                let _ = c_abi.classify_arg(w, check_types.I32, &regs)
                let v = self.value(w, operand)
                let reg = self.register()
                self.body.write_format(f"  {reg} = sext {self.text.word(w, ty)} {v} to i32\n")
                args.write_format(f"i32 {reg}, ")
                continue
            }
            if is_extra && (ty == check_types.U8 || ty == check_types.U16 || ty == check_types.BOOL) {
                let _ = c_abi.classify_arg(w, check_types.I32, &regs)
                let v = self.value(w, operand)
                let reg = self.register()
                self.body.write_format(f"  {reg} = zext {self.text.word(w, ty)} {v} to i32\n")
                args.write_format(f"i32 {reg}, ")
                continue
            }
            let pc = c_abi.classify_arg(w, ty, &regs)
            match pc.kind {
                AbiPass.Ignore => {}
                AbiPass.Direct => {
                    let v = self.value(w, operand)
                    args.write_format(f"{self.text.word(w, ty)}{extended(ty)} {v}, ")
                }
                AbiPass.OptPtr => {
                    let at = self.memory_with(w, operand)
                    let v = self.load(PTR, at, 8)
                    args.write_format(f"ptr {v}, ")
                }
                AbiPass.Coerce1 => {
                    let own = self.memory(w, ty)
                    self.store_operand(w, own, operand)
                    if pc.coerced_size > pc.size {
                        let tmp = self.register()
                        self.entry.write_format(f"  {tmp} = alloca {pc.t0}, align {pc.align}\n")
                        self.body.write_format(f"  store {pc.t0} zeroinitializer, ptr {tmp}, align {pc.align}\n  call void @llvm.memcpy.p0.p0.i64(ptr align {pc.align} {tmp}, ptr align {pc.align} {own}, i64 {pc.size}, i1 false)\n")
                        let reg = self.register()
                        self.body.write_format(f"  {reg} = load {pc.t0}, ptr {tmp}, align {pc.align}\n")
                        args.write_format(f"{pc.t0} {reg}, ")
                    } else {
                        let reg = self.register()
                        self.body.write_format(f"  {reg} = load {pc.t0}, ptr {own}, align {pc.align}\n")
                        args.write_format(f"{pc.t0} {reg}, ")
                    }
                }
                AbiPass.Coerce2 => {
                    let own = self.memory(w, ty)
                    self.store_operand(w, own, operand)
                    let r0 = self.register()
                    self.body.write_format(f"  {r0} = load {pc.t0}, ptr {own}, align {pc.align}\n")
                    let p1 = self.behind(own, 8)
                    let r1 = self.register()
                    self.body.write_format(f"  {r1} = load {pc.t1}, ptr {p1}, align 1\n")
                    args.write_format(f"{pc.t0} {r0}, {pc.t1} {r1}, ")
                }
                AbiPass.Indirect => {
                    let own = self.memory(w, ty)
                    self.store_operand(w, own, operand)
                    args.write_format(f"ptr {own}, ")
                }
                AbiPass.ByVal => {
                    let own = self.memory(w, ty)
                    self.store_operand(w, own, operand)
                    let pw = self.text.word(w, ty)
                    args.write_format(f"ptr byval({pw}) align {pc.align} {own}, ")
                }
                _ => {}
            }
        }
        let clean_args = without_comma(args)
        let call_ret = match rc.kind {
            AbiPass.Ignore => "void".to_string(),
            AbiPass.Sret => "void".to_string(),
            AbiPass.Direct => f"{self.result_word(w, result)}".to_string(),
            AbiPass.OptPtr => "ptr".to_string(),
            AbiPass.Coerce1 => rc.t0.clone(),
            AbiPass.Coerce2 => f"{{ {rc.t0}, {rc.t1} }}".to_string(),
            _ => "void".to_string(),
        }
        let call_sig = if is_var {
            let (_, ps) = self.c_sig_strings(w, sig, true)
            f" ({ps})".to_string()
        } else { String.new() }
        if call_ret.as_str() == "void" {
            self.body.write_format(f"  call void{call_sig} {callee}({clean_args})\n")
            let _ = sret_ptr
            return
        }
        let reg = self.register()
        self.body.write_format(f"  {reg} = call {call_ret}{call_sig} {callee}({clean_args})\n")
        if ins.a == NONE || result == check_types.UNIT { return }
        let at = self.address(w, ins.a)
        match rc.kind {
            AbiPass.Direct => self.store_result(w, result, reg, at),
            AbiPass.OptPtr => self.store(PTR, reg, at, 8),
            AbiPass.Coerce1 => {
                if rc.coerced_size > rc.size {
                    let tmp = self.register()
                    self.entry.write_format(f"  {tmp} = alloca {rc.t0}, align {rc.align}\n")
                    self.body.write_format(f"  store {rc.t0} {reg}, ptr {tmp}, align {rc.align}\n  call void @llvm.memcpy.p0.p0.i64(ptr align {rc.align} {at}, ptr align {rc.align} {tmp}, i64 {rc.size}, i1 false)\n")
                } else {
                    self.body.write_format(f"  store {rc.t0} {reg}, ptr {at}, align {rc.align}\n")
                }
            }
            AbiPass.Coerce2 => {
                let p1 = self.behind(at, 8)
                let r0 = self.register()
                let r1 = self.register()
                self.body.write_format(f"  {r0} = extractvalue {{ {rc.t0}, {rc.t1} }} {reg}, 0\n  store {rc.t0} {r0}, ptr {at}, align {rc.align}\n  {r1} = extractvalue {{ {rc.t0}, {rc.t1} }} {reg}, 1\n  store {rc.t1} {r1}, ptr {p1}, align 1\n")
            }
            _ => {}
        }
    }

    // Through a closure in a box, or a pointer that C has too.
    pub fn call_boxed(inout self, w: Whole, ins: Ins) {
        let callee = self.type_of(w, ins.b)
        let is_c = w.item(callee).kind == Kind.CFnType
        if is_c {
            let function = self.value(w, ins.b)
            let sig = w.p.checked_program.heads.pool.list(w.item(callee))
            self.call_c_impl(w, ins, f"{function}".to_string().as_str(), sig, false)
            return self.jump(self.number(w, ins.c))
        }
        let result = if ins.a == NONE { check_types.UNIT } else { self.type_at(w, ins.a) }
        let gives_memory = w.layouts.is_returned_in_memory(w.p, result)
        var args = String.new()
        let at = self.memory_with(w, ins.b)
        let function = self.load(PTR, at, 8)
        let behind = self.behind(at, 16)
        let taken = self.load(PTR, behind, 8)
        if gives_memory { args.write_format(f"ptr {self.result_memory(w, ins.a, result)}, ") }
        args.write_format(f"ptr {taken}, ")
        for i in 0..self.number(w, ins.c + 1) {
            let operand = self.number(w, ins.c + 2 + i)
            let ty = self.type_of(w, operand)
            if mir_types.kind_of(operand) == mir_types.INOUT { args.write_format(f"ptr {self.address(w, mir_types.number_of(operand))}, ") } else if w.p.has(ty, known.IS_AGGREGATE) || w.layouts.goes_by_pointer(w.p, ty) {
                let is_over = gives_memory && mir_types.kind_of(operand) != mir_types.CONST && ins.a != NONE && self.in_place.share(self.place(w, ins.a), self.place(w, mir_types.number_of(operand)))
                // The closure may change what it gets for its own.
                if mir_types.kind_of(operand) == mir_types.COPY && !is_over { args.write_format(f"ptr {self.memory_with(w, operand)}, ") } else {
                    let own = self.memory(w, ty)
                    self.store_operand(w, own, operand)
                    args.write_format(f"ptr {own}, ")
                }
            } else {
                let value = self.value(w, operand)
                args.write_format(f"{self.text.word(w, ty)} {value}, ")
            }
        }
        let word = if gives_memory { emit_llvm_text.VOID } else { self.result_word(w, result) }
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
        let whole = if how == mir_types.GETS { if ins.a == NONE { self.memory(w, to) } else { self.address(w, ins.a) } } else { emit_llvm_text.POISON }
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
                if how == mir_types.GETS {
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
            if how == mir_types.GETS {
                let yes = self.new_label()
                let is_there = self.two("icmp ne", PTR, place, emit_llvm_text.NULL)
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
        let target = if how == mir_types.GETS { self.behind(whole, w.layouts.offset_in(w.p, to, 0, 0)) } else if gives_memory { self.result_memory(w, ins.a, result) } else { emit_llvm_text.POISON }
        var args = if gives_memory { f"ptr {target}, ptr {env}, ".to_string() } else { f"ptr {env}, ".to_string() }
        let (inner, flags) = w.param(unit, 1)
        if flags & mir_types.IS_INOUT != 0 || w.layouts.goes_by_pointer(w.p, inner) { args.write_format(f"ptr {at}, ") } else {
            let value = self.load_type(w, inner, at)
            args.write_format(f"{self.text.word(w, inner)} {value}, ")
        }
        let word = if gives_memory { emit_llvm_text.VOID } else { self.result_word(w, result) }
        let name = self.named(w, unit)
        let made = self.call(word, f"{name}".to_string().as_str(), without_comma(args))
        if how == mir_types.GETS {
            if !gives_memory && word != emit_llvm_text.VOID { self.store_result(w, result, made, target) }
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
        let a = self.insert(emit_llvm_text.BOXED, emit_llvm_text.POISON, PTR, function, 0)
        let b = self.insert(emit_llvm_text.BOXED, a, PTR, emit_llvm_text.value(ValueKind.BoxDrop, drop.wrapping_to_u32()), 1)
        self.insert(emit_llvm_text.BOXED, b, PTR, env, 2)
    }

    // The function that drops the captures of a closure in a box, and the box.
    pub fn drop_box(inout self, w: Whole, number: usize, ty: u32) {
        self.start()
        let env = emit_llvm_text.value(ValueKind.Param, 0)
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
