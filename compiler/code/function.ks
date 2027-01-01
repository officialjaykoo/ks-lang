// Writes the units: their heads, blocks and instructions.
//
//     var writer = Writer.new()
//     writer.function(whole, unit)
//     let module = writer.text.whole(runtime.text())

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.atomics
use code.builtins
use code.c_abi
use code.c_abi.AbiPass
use code.emit_calls
use code.debug
use code.in_place.Host
use code.emit_lanes
use code.layouts
use code.layouts.TagKind
use code.stops
use code.target.SystemKind
use code.emit_links
use code.emit_llvm_text
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.Word
use code.threads
use code.emit_values
use code.emit_waits
use code.whole.Whole
use code.writer
use code.writer.Home
use code.writer.Writer
use mir.alias
use mir.mir_types
use mir.mir_types.Ins
use mir.mir_types.Op
use mir.mir_types.Place
use mir.mir_types.Step
use mir.known
use parse.tree.NONE

// A value for all elements of an array of up to this many is written once for each.
comptime let MOST_FILLED: u32 = 16

// What to do with a value that lies where another one is written.
@derive(Copy)
enum Read {
    // It is still where it was.
    Not,
    Value(Value),
    At(Value),
}

impl Writer {
    pub fn function(inout self, w: Whole, unit: u32) {
        if emit_waits.does_wait(w, unit) { return self.waiting_function(w, unit) }
        if self.version == 0 {
            match w.versions.get(unit) {
                Some(which) => return self.write_versions(w, unit, which),
                None => {}
            }
        }
        self.start()
        self.unit = unit
        self.stops_overflow = w.stops_overflow(unit)
        self.u = w.unit(unit)
        self.in_place.find(w, unit)
        self.find_scopes(w)
        self.begin_debug(w)
        let head = w.head(unit)
        let result = w.result(unit)
        let word = self.word_given(w, unit)
        let name = if self.version == 0 { self.named(w, unit) } else { emit_llvm_text.version(self.text.number_of(unit), self.version) }
        // The result of `__alloc` and of those that it calls is new memory.
        let is_new = head.row != NO_ROW && w.is_in_std(head.row) && w.unit(unit).inner == NONE && w.all.name(w.p.checked_program.heads.decls.rows[checked head.row].name).starts_with("__alloc")
        let is_for_c = head.is_export || w.stops.is_for_c[checked unit.to_usize()]
        let attribute = if is_new { " noalias" } else if is_for_c { emit_calls.extended(result) } else { "" }
        let linkage = if self.version == 0 { emit_links.linkage(w, unit) } else { "private" }
        var line = f"define {linkage}{attribute} {word} {name}({self.parameters(w, unit)}) nounwind".to_string()
        // The memory of each local. The result comes first, and then the parameters.
        for local in 0..self.u.locals.count {
            let of = w.lists(unit).local(self.u, local)
            let ty = self.type_of_local(w, local)
            let slot = emit_llvm_text.value(ValueKind.Local, local)
            if of.flags & mir_types.IS_PARAM != 0 {
                let param = emit_llvm_text.value(ValueKind.Param, local - 1)
                let is_pointer = of.flags & mir_types.IS_INOUT != 0 || w.layouts.goes_by_pointer(w.p, ty)
                let its = if is_pointer { PTR } else { self.text.word(w, ty) }
                self.homes.push(Home(at: if is_pointer { param } else { slot }, is_lent: false))
                if !is_pointer {
                    let align = w.layouts.align(ty)
                    self.entry.write_format(f"  {slot} = alloca {its}, align {align}\n  store {its} {param}, ptr {slot}, align {align}\n")
                }
                continue
            }
            let is_lent = of.flags & mir_types.IS_LENT != 0
            if local == mir_types.RESULT && head.gives_memory {
                self.homes.push(Home(at: emit_llvm_text.value(ValueKind.Param, emit_llvm_text.RESULT_MEMORY), is_lent: false))
                continue
            }
            self.homes.push(Home(at: slot, is_lent: is_lent))
            if !is_lent && self.in_place.hosts[checked local.to_usize()].local != NONE { continue }
            let its = if is_lent { PTR } else { self.text.word(w, ty) }
            self.entry.write_format(f"  {slot} = alloca {its}, align {if is_lent { 8u32 } else { w.layouts.align(ty) }}\n")
        }
        for local in 0..self.u.locals.count {
            let host = self.in_place.hosts[checked local.to_usize()]
            if host.local != NONE { self.put_inside(w, local, host) }
        }
        self.declare_variables(w)
        for block in 0..self.u.blocks.count { self.write_block(w, block) }
        if self.shares_return(w) {
            self.body.push_str("ret:\n")
            self.write_return(w)
        }
        if head.is_cold { line.push_str(" cold noinline") } else if (self.version != 0 && self.u.inner == NONE) || head.is_never_inline || w.modules.stays[checked unit.to_usize()] || (w.options.debug != 0 && unit == w.main) { line.push_str(" noinline") }
        if head.is_always_inline { line.push_str(" alwaysinline") }
        line.write_format(f" #{self.group()}{self.end_debug()}")
        self.text.out.write_format(f"{line} {{\nentry:\n{self.entry}  br label %b0\n{self.body}{self.tail}}}\n\n")
        if head.is_export && w.modules.module_of[checked unit.to_usize()] == self.module { self.export(w, unit) }
    }

    // Whether all ways lead to one end. LLVM then sees each number of a result with several by itself, and what comes behind a call can follow
    // from it. Another result ends where it is made: with one end for all, LLVM puts it behind the loop that it makes of a recursion, and the
    // short way of the last call then jumps over that loop (`tree-sum` was 5% slower).
    fn shares_return(self, w: Whole) -> bool {
        !w.head(self.unit).gives_memory && w.p.has(self.type_of_local(w, mir_types.RESULT), known.IS_AGGREGATE)
    }

    fn write_return(inout self, w: Whole) {
        let ty = self.type_of_local(w, mir_types.RESULT)
        let word = self.result_word(w, ty)
        if w.head(self.unit).gives_memory || word == emit_llvm_text.VOID { return self.body.push_str("  ret void\n") }
        let at = self.homes[checked 0].at
        let value = self.load_result(w, ty, at)
        self.body.write_format(f"  ret {word} {value}\n")
    }

    pub fn word_given(inout self, w: Whole, unit: u32) -> Word {
        if w.head(unit).gives_memory { emit_llvm_text.VOID } else { self.result_word(w, w.result(unit)) }
    }

    // The types of the parameters, their names, and what is known of them. The memory for the result comes first, and the place of the caller last.
    pub fn parameters(inout self, w: Whole, unit: u32) -> String {
        var line = String.new()
        if w.head(unit).gives_memory { line.write_format(f", ptr noalias {emit_llvm_text.value(ValueKind.Param, emit_llvm_text.RESULT_MEMORY)}") }
        let waits = emit_waits.does_wait(w, unit)
        for number in 0..w.unit(unit).params {
            let (ty, flags) = w.param(unit, number)
            let word = if flags & mir_types.IS_INOUT != 0 || w.layouts.goes_by_pointer(w.p, ty) { PTR } else { self.text.word(w, ty) }
            let facts = if waits { "" } else { fact_words(w, unit, number) }
            line.write_format(f", {word} {facts}%a{number}")
        }
        if w.head(unit).has_caller { line.write_format(f", ptr {emit_llvm_text.value(ValueKind.Param, emit_llvm_text.CALLER)}") }
        if line.is_empty() { line } else { line.as_str()[checked 2..].to_string() }
    }

    // C calls the function by another name (or exports it from a library).
    fn export(inout self, w: Whole, unit: u32) {
        let row = w.head(unit).row
        let outside = w.export_name(row)
        let sig = w.p.checked_program.heads.of(row)
        if !w.options.is_lib && !c_abi.needs_wrapper(w, sig) {
            let inside = self.named(w, unit)
            self.text.globals.write_format(f"@\"{outside}\" = alias ptr, ptr {inside}\n")
            return
        }
        let linkage = if w.options.is_shared && w.options.system == SystemKind.Windows { "dllexport" } else { "dso_local" }
        self.write_c_wrapper(w, unit, f"@\"{outside}\"".to_string().as_str(), linkage)
    }

    // Emits a C-ABI wrapper thunk for `@export` or a C callback (`extern "C" fn`), adapting structs/unions/Option[*T]
    // between the platform C ABI and KS's internal calling convention.
    pub fn write_c_wrapper(inout self, w: Whole, unit: u32, symbol: Str, linkage: Str) {
        if !self.text.mark_declared(symbol) { return }
        let head = w.head(unit)
        let result = w.result(unit)
        var regs = c_abi.RegState.new()
        let rc = c_abi.classify_ret(w, result, &regs)
        var c_params = String.new()
        var body = String.new()
        var ks_args = String.new()
        let ret_str = match rc.kind {
            AbiPass.Ignore => " void".to_string(),
            AbiPass.Direct => f"{emit_calls.extended(result)} {self.result_word(w, result)}".to_string(),
            AbiPass.OptPtr => " ptr".to_string(),
            AbiPass.Coerce1 => f" {rc.t0}".to_string(),
            AbiPass.Coerce2 => f" {{ {rc.t0}, {rc.t1} }}".to_string(),
            AbiPass.Sret => {
                let rw = self.text.word(w, result)
                c_params.write_format(f"ptr sret({rw}) align {rc.align} %sret, ")
                " void".to_string()
            }
            _ => " void".to_string(),
        }
        if head.gives_memory {
            if rc.kind == AbiPass.Sret {
                ks_args.push_str("ptr %sret, ")
            } else {
                let rw = self.text.word(w, result)
                body.write_format(f"  %ret.mem = alloca {rw}, align {rc.align}\n")
                ks_args.push_str("ptr %ret.mem, ")
            }
        }
        for i in 0..w.unit(unit).params {
            let (ty, _) = w.param(unit, i)
            let pc = c_abi.classify_arg(w, ty, &regs)
            match pc.kind {
                AbiPass.Ignore => {}
                AbiPass.Direct => {
                    let pw = self.text.word(w, ty)
                    c_params.write_format(f"{pw}{emit_calls.extended(ty)} %p{i}, ")
                    ks_args.write_format(f"{pw} %p{i}, ")
                }
                AbiPass.OptPtr => {
                    c_params.write_format(f"ptr %p{i}, ")
                    body.write_format(f"  %s{i} = alloca ptr, align 8\n  store ptr %p{i}, ptr %s{i}, align 8\n")
                    ks_args.write_format(f"ptr %s{i}, ")
                }
                AbiPass.Coerce1 => {
                    let pw = self.text.word(w, ty)
                    c_params.write_format(f"{pc.t0} %p{i}, ")
                    if pc.coerced_size > pc.size {
                        body.write_format(f"  %t{i} = alloca {pc.t0}, align {pc.align}\n  store {pc.t0} %p{i}, ptr %t{i}, align {pc.align}\n  %s{i} = alloca {pw}, align {pc.align}\n  call void @llvm.memcpy.p0.p0.i64(ptr align {pc.align} %s{i}, ptr align {pc.align} %t{i}, i64 {pc.size}, i1 false)\n")
                    } else {
                        body.write_format(f"  %s{i} = alloca {pw}, align {pc.align}\n  store {pc.t0} %p{i}, ptr %s{i}, align {pc.align}\n")
                    }
                    ks_args.write_format(f"ptr %s{i}, ")
                }
                AbiPass.Coerce2 => {
                    let pw = self.text.word(w, ty)
                    c_params.write_format(f"{pc.t0} %p{i}a, {pc.t1} %p{i}b, ")
                    body.write_format(f"  %s{i} = alloca {pw}, align {pc.align}\n  store {pc.t0} %p{i}a, ptr %s{i}, align {pc.align}\n  %s{i}b = getelementptr inbounds nuw i8, ptr %s{i}, i64 8\n  store {pc.t1} %p{i}b, ptr %s{i}b, align 1\n")
                    ks_args.write_format(f"ptr %s{i}, ")
                }
                AbiPass.Indirect => {
                    c_params.write_format(f"ptr %p{i}, ")
                    ks_args.write_format(f"ptr %p{i}, ")
                }
                AbiPass.ByVal => {
                    let pw = self.text.word(w, ty)
                    c_params.write_format(f"ptr byval({pw}) align {pc.align} %p{i}, ")
                    ks_args.write_format(f"ptr %p{i}, ")
                }
                _ => {}
            }
        }
        let cp = if c_params.is_empty() { "" } else { c_params.as_str()[checked ..c_params.byte_len() - 2] }
        let ka = if ks_args.is_empty() { "" } else { ks_args.as_str()[checked ..ks_args.byte_len() - 2] }
        let inside = self.named(w, unit)
        let ks_ret_word = if head.gives_memory { emit_llvm_text.VOID } else { self.result_word(w, result) }
        if ks_ret_word == emit_llvm_text.VOID {
            body.write_format(f"  call void {inside}({ka})\n")
        } else {
            body.write_format(f"  %ret.rv = call {ks_ret_word} {inside}({ka})\n")
            if rc.kind != AbiPass.Direct && rc.kind != AbiPass.Ignore {
                let rw = self.text.word(w, result)
                let dst = if rc.kind == AbiPass.Sret { "%sret" } else {
                    body.write_format(f"  %ret.mem = alloca {rw}, align {rc.align}\n")
                    "%ret.mem"
                }
                if !w.p.has(result, known.IS_AGGREGATE) {
                    body.write_format(f"  store {ks_ret_word} %ret.rv, ptr {dst}, align {rc.align}\n")
                } else {
                    let parts = self.leaves(w, result)
                    for (li, part) in parts.iter().enumerate() {
                        let lv = if parts.len() == 1 {
                            "%ret.rv".to_string()
                        } else {
                            let r = f"%ret.l{li}".to_string()
                            body.write_format(f"  {r} = extractvalue {ks_ret_word} %ret.rv, {li}\n")
                            r
                        }
                        let lp = if part.at == 0 {
                            dst.to_string()
                        } else {
                            let g = f"%ret.g{li}".to_string()
                            body.write_format(f"  {g} = getelementptr inbounds nuw i8, ptr {dst}, i64 {part.at}\n")
                            g
                        }
                        body.write_format(f"  store {part.word} {lv}, ptr {lp}, align 1\n")
                    }
                }
            }
        }
        match rc.kind {
            AbiPass.Ignore => body.push_str("  ret void\n"),
            AbiPass.Sret => body.push_str("  ret void\n"),
            AbiPass.Direct => body.write_format(f"  ret {ks_ret_word} %ret.rv\n"),
            AbiPass.OptPtr => body.push_str("  %ret.cr = load ptr, ptr %ret.mem, align 8\n  ret ptr %ret.cr\n"),
            AbiPass.Coerce1 => {
                if rc.coerced_size > rc.size {
                    body.write_format(f"  %ret.tmp = alloca {rc.t0}, align {rc.align}\n  store {rc.t0} zeroinitializer, ptr %ret.tmp, align {rc.align}\n  call void @llvm.memcpy.p0.p0.i64(ptr align {rc.align} %ret.tmp, ptr align {rc.align} %ret.mem, i64 {rc.size}, i1 false)\n  %ret.cr = load {rc.t0}, ptr %ret.tmp, align {rc.align}\n  ret {rc.t0} %ret.cr\n")
                } else {
                    body.write_format(f"  %ret.cr = load {rc.t0}, ptr %ret.mem, align {rc.align}\n  ret {rc.t0} %ret.cr\n")
                }
            }
            AbiPass.Coerce2 => body.write_format(f"  %ret.c0 = load {rc.t0}, ptr %ret.mem, align {rc.align}\n  %ret.p1 = getelementptr inbounds nuw i8, ptr %ret.mem, i64 8\n  %ret.c1 = load {rc.t1}, ptr %ret.p1, align 1\n  %ret.s0 = insertvalue {{ {rc.t0}, {rc.t1} }} poison, {rc.t0} %ret.c0, 0\n  %ret.s1 = insertvalue {{ {rc.t0}, {rc.t1} }} %ret.s0, {rc.t1} %ret.c1, 1\n  ret {{ {rc.t0}, {rc.t1} }} %ret.s1\n"),
            _ => body.push_str("  ret void\n"),
        }
        self.text.out.write_format(f"define {linkage}{ret_str} {symbol}({cp}) nounwind {{\nentry:\n{body}}}\n\n")
    }

    // The address of a local in the one that has its memory.
    fn put_inside(inout self, w: Whole, local: u32, host: Host) {
        var (bytes, ty, variant) = (0u32, self.type_of_local(w, host.local), NONE)
        for step in self.in_place.steps(host.way).into_iter() {
            let number = step >> 1
            if step & 1 == 1 {
                variant = number
                continue
            }
            bytes += if variant == NONE { w.layouts.offset(w.p, ty, number) } else { w.layouts.offset_in(w.p, ty, variant, number) }
            ty = writer.field_of(w, ty, variant, number)
            variant = NONE
        }
        let made = emit_llvm_text.value(ValueKind.Inside, local)
        // The host itself is never inside of another one.
        self.entry.write_format(f"  {made} = getelementptr inbounds nuw i8, ptr {self.homes[checked host.local.to_usize()].at}, i64 {bytes}\n")
        self.homes[checked local.to_usize()] = Home(at: made, is_lent: false)
    }

    pub fn write_block(inout self, w: Whole, number: u32) {
        self.block = number
        self.body.write_format(f"b{number}:\n")
        let block = w.lists(self.unit).block(self.u, number)
        for i in block.first..block.end {
            let ins = w.lists(self.unit).instruction(self.u, i)
            self.node = ins.node
            self.mark_debug(w)
            self.is_relaxed = ins.flags & mir_types.RELAXED != 0
            if self.waits && self.write_point(w, ins, i) { continue }
            if mir_types.is_end(ins.op) { self.write_end(w, ins) } else { self.write(w, ins) }
        }
    }

    pub fn jump(inout self, block: u32) {
        self.body.write_format(f"  br label %b{block}\n")
    }

    pub fn number(self, w: Whole, at: u32) -> u32 {
        w.lists(self.unit).number(self.u, at)
    }

    fn write_end(inout self, w: Whole, ins: Ins) {
        match ins.op {
            Op.Goto => self.jump(ins.a),
            Op.Switch => {
                let is_true = self.value(w, ins.a)
                self.body.write_format(f"  br i1 {is_true}, label %b{ins.b}, label %b{ins.c}")
                let cold = ins.flags & (mir_types.COLD_TRUE | mir_types.COLD_FALSE)
                if cold == mir_types.COLD_FALSE { self.body.write_format(f", !prof !{emit_llvm_text.LIKELY}") }
                if cold == mir_types.COLD_TRUE { self.body.write_format(f", !prof !{emit_llvm_text.UNLIKELY}") }
                self.body.push('\n')
            }
            Op.Choose => self.choose(w, ins),
            Op.Check => {
                let is_true = self.value(w, ins.a)
                let prefix = if ins.flags & mir_types.IS_SURE != 0 { "proof is wrong: " } else { "" }
                let reason = f"{prefix}this call requires `{w.requirement(w.lists(self.unit).function(self.u, self.number(w, ins.c)), self.number(w, ins.c + 1))}`".to_string()
                self.check_plain(w, is_true, stops.as_format(reason.as_str()).as_str())
                self.jump(ins.b)
            }
            Op.Call => self.call_function(w, ins),
            Op.CallBuiltin => self.call_builtin(w, ins),
            Op.CallBoxed => self.call_boxed(w, ins),
            Op.Inside => self.call_inside(w, ins),
            Op.Spawn => self.spawn(w, ins),
            Op.ParFor => self.par_for(w, ins),
            Op.Return => {
                // The result is in the frame.
                if self.waits {
                    self.body.push_str("  ret i1 1\n")
                    return
                }
                if self.shares_return(w) { self.body.push_str("  br label %ret\n") } else { self.write_return(w) }
            }
            Op.Stop => {
                let why = if ins.a == NONE { "a call that never returns has returned".to_string() } else { self.text_of(w, ins.a) }
                self.stop(w, stops.as_format(why.as_str()).as_str())
            }
            _ => self.body.push_str("  unreachable\n"),
        }
    }

    fn choose(inout self, w: Whole, ins: Ins) {
        let ty = self.type_at(w, ins.a)
        let at = self.address(w, ins.a)
        let count = self.number(w, ins.c)
        let is_enum = w.is_enum(ty)
        let found = if is_enum { self.load_variant(w, ty, at) } else { self.load_type(w, ty, at) }
        let word = if is_enum { I32 } else { self.text.word(w, ty) }
        let bits = if is_enum { 32u32 } else { w.layouts.size(ty) * 8 }
        let other = self.number(w, ins.c + count)
        if count == 1 { return self.jump(other) }
        let first = ins.c + 1 + 2 * count
        if count == 2 {
            let is_first = self.two("icmp eq", word, found, self.choice(w, first, bits))
            let (yes_cold, no_cold) = (self.number(w, ins.c + 1 + count) != 0, self.number(w, ins.c + 2 + count) != 0)
            self.body.write_format(f"  br i1 {is_first}, label %b{self.number(w, ins.c + 1)}, label %b{other}")
            if yes_cold != no_cold { self.body.write_format(f", !prof !{if yes_cold { emit_llvm_text.UNLIKELY } else { emit_llvm_text.LIKELY }}") }
            self.body.push('\n')
            return
        }
        self.body.write_format(f"  switch {word} {found}, label %b{other} [\n")
        for i in 0..count - 1 { self.body.write_format(f"    {word} {self.choice(w, first + 2 * i, bits)}, label %b{self.number(w, ins.c + 1 + i)}\n") }
        self.body.push_str("  ]")
        var weights = f"!\"branch_weights\", i32 {weight(self.number(w, ins.c + 2 * count))}".to_string()
        var has_cold = false
        for i in 0..count {
            let is_cold = self.number(w, ins.c + 1 + count + i)
            if is_cold != 0 { has_cold = true }
            if i + 1 < count { weights.write_format(f", i32 {weight(is_cold)}") }
        }
        if has_cold {
            let node = self.text.node(weights.as_str())
            self.body.write_format(f", !prof !{node}")
        }
        self.body.push('\n')
    }

    fn choice(self, w: Whole, at: u32, bits: u32) -> Value {
        let number = (self.number(w, at).to_u64() | self.number(w, at + 1).to_u64() << 32).wrapping_to_i64()
        if bits == 128 { emit_llvm_text.int(number) } else { emit_llvm_text.from_bits(number.wrapping_to_u64().to_u128(), if bits > 64 { 64 } else { bits }) }
    }

    fn write(inout self, w: Whole, ins: Ins) {
        match ins.op {
            Op.Use => self.write_use(w, ins),
            Op.Make => self.write_fields(w, ins, NONE),
            Op.Tuple => self.write_fields(w, ins, NONE),
            Op.Variant => self.write_fields(w, ins, ins.c),
            Op.Array => self.write_elements(w, ins),
            Op.Filled => self.write_filled(w, ins),
            Op.Lend => {
                // What a raw pointer points at is where that says.
                let at = self.address(w, ins.b)
                let name = self.homes[checked ins.a.to_usize()].at
                self.store(PTR, at, name, 8)
            }
            Op.ExternGlobal => {
                let grow = RowId(n: ins.b)
                let gname = if w.p.checked_program.heads.has_attribute(w.s, grow, names.NAME) {
                    w.name_in(grow, names.NAME)
                } else {
                    w.all.name(w.p.checked_program.heads.decls.rows[checked grow].name).to_string()
                }
                let ptr_ty = self.type_at(w, ins.a)
                let elem_ty = w.item(ptr_ty).a
                let word = self.text.word(w, elem_ty)
                let align = w.layouts.align(elem_ty)
                let to = self.address(w, ins.a)
                self.text.declare_global(f"@{gname} = external global {word}, align {align}".to_string().as_str())
                self.body.write_format(f"  store ptr @{gname}, ptr {to}, align 8\n")
            }
            Op.Drop => self.write_drop(w, ins.a),
            Op.DropIf => {
                let at = self.address(w, ins.b)
                let is_there = self.load(emit_llvm_text.I1, at, 1)
                let (yes, no) = (self.new_label(), self.new_label())
                self.branch(is_there, yes, no)
                self.begin(yes)
                self.write_drop(w, ins.a)
                self.go(no)
                self.begin(no)
            }
            Op.Gone => {}
            Op.Store => self.store_lanes(w, ins),
            _ => {
                let value = self.compute(w, ins)
                let ty = self.type_at(w, ins.a)
                if ty == check_types.UNIT { return }
                let at = self.address(w, ins.a)
                self.mark_place(w, ins.a)
                self.store_type(w, ty, value, at)
            }
        }
    }

    fn write_drop(inout self, w: Whole, place: u32) {
        let ty = self.type_at(w, place)
        if !w.p.has(ty, known.DROPS) { return }
        let at = self.address(w, place)
        self.drop_at(w, ty, at)
    }

    pub fn drop_at(inout self, w: Whole, ty: u32, at: Value) {
        if !w.p.has(ty, known.DROPS) { return }
        if w.item(ty).kind == Kind.BoxedFn {
            let place = self.behind(at, 8)
            let drops = self.load(PTR, place, 8)
            let is_there = self.two("icmp ne", PTR, drops, emit_llvm_text.NULL)
            let (yes, no) = (self.new_label(), self.new_label())
            self.branch(is_there, yes, no)
            self.begin(yes)
            let behind = self.behind(at, 16)
            let taken = self.load(PTR, behind, 8)
            self.body.write_format(f"  call void {drops}(ptr {taken})\n")
            self.go(no)
            self.begin(no)
            return
        }
        let unit = w.middle.summaries.drop_of(ty)
        if unit != NONE {
            let name = self.named(w, unit)
            self.body.write_format(f"  call void {name}(ptr {at})\n")
        }
    }

    fn write_use(inout self, w: Whole, ins: Ins) {
        let ty = self.type_at(w, ins.a)
        if mir_types.kind_of(ins.b) != mir_types.CONST {
            let from = mir_types.number_of(ins.b)
            if self.is_same_place(w, ins.a, from) { return }
            if self.moves_in_memory(w, ty) {
                let to = self.address(w, ins.a)
                let place = self.address(w, from)
                return self.copy_bytes(w, ty, to, place, self.in_place.share(self.place(w, ins.a), self.place(w, from)))
            }
        }
        // The place comes first, as an index in it can stop the program.
        let to = self.address(w, ins.a)
        if ty == check_types.UNIT || self.moves_in_memory(w, ty) { return self.store_operand(w, to, ins.b) }
        let value = self.value(w, ins.b)
        self.mark_place(w, ins.a)
        self.store_type(w, ty, value, to)
    }

    // Whether the two are the same memory.
    fn is_same_place(inout self, w: Whole, a: u32, b: u32) -> bool {
        self.in_place.same(w, self.unit, self.place(w, a), self.place(w, b), NONE, 0)
    }

    // Writes an operand to memory that is apart from it, or the same.
    pub fn store_operand(inout self, w: Whole, to: Value, operand: u32) {
        let ty = self.type_of(w, operand)
        if ty == check_types.UNIT {
            let _ = self.value(w, operand)
            return
        }
        if self.moves_in_memory(w, ty) {
            let from = self.memory_with(w, operand)
            return self.copy_bytes(w, ty, to, from, false)
        }
        let value = self.value(w, operand)
        self.store_type(w, ty, value, to)
    }

    // Where a value with fields is.
    pub fn memory_with(inout self, w: Whole, operand: u32) -> Value {
        if mir_types.kind_of(operand) == mir_types.CONST { self.constant_memory(w, mir_types.number_of(operand)) } else { self.address(w, mir_types.number_of(operand)) }
    }

    // Reads an operand before something is written over it.
    fn read(inout self, w: Whole, operand: u32) -> Read {
        let ty = self.type_of(w, operand)
        if self.moves_in_memory(w, ty) {
            let to = self.memory(w, ty)
            self.store_operand(w, to, operand)
            return Read.At(to)
        }
        Read.Value(self.value(w, operand))
    }

    fn store_read(inout self, w: Whole, to: Value, ty: u32, read: Read) {
        match read {
            Read.Not => {}
            Read.Value(value) => if ty != check_types.UNIT { self.store_type(w, ty, value, to) },
            Read.At(from) => self.copy_bytes(w, ty, to, from, false),
        }
    }

    // Whether the operand can lie in a place that is written now. A variant can have its number and fields where something lent is.
    fn is_in(self, w: Whole, to: u32, operand: u32, is_variant: bool) -> bool {
        if mir_types.kind_of(operand) == mir_types.CONST { return false }
        let of = self.place(w, mir_types.number_of(operand))
        self.in_place.share(self.place(w, to), of) || (is_variant && self.homes[checked of.local.to_usize()].is_lent)
    }

    fn write_fields(inout self, w: Whole, ins: Ins, variant: u32) {
        let ty = self.type_at(w, ins.a)
        let to = self.address(w, ins.a)
        let count = self.number(w, ins.b)
        var reads = List[Read].with_capacity(count.to_usize())
        var is_there = List[bool].with_capacity(count.to_usize())
        var lies_there = false
        for i in 0..count {
            let operand = self.number(w, ins.b + 1 + i)
            let is_placed = mir_types.kind_of(operand) != mir_types.CONST && self.in_place.same(w, self.unit, self.place(w, ins.a), self.place(w, mir_types.number_of(operand)), variant, i + 1)
            is_there.push(is_placed)
            if !is_placed && self.is_in(w, ins.a, operand, variant != NONE) { lies_there = true }
        }
        for i in 0..count {
            let operand = self.number(w, ins.b + 1 + i)
            reads.push(if lies_there && !is_there[checked i.to_usize()] { self.read(w, operand) } else { Read.Not })
        }
        if variant != NONE { self.store_variant(w, ty, variant, to) }
        let is_union = variant == NONE && w.item(ty).kind == Kind.Declared && w.p.checked_program.heads.has_attribute(w.s, w.item(ty).row(), names.UNION)
        if is_union {
            let word = self.text.word(w, ty)
            let align = w.layouts.align(ty)
            self.body.write_format(f"  store {word} zeroinitializer, ptr {to}, align {align}\n")
        }
        for i in 0..count {
            if is_there[checked i.to_usize()] { continue }
            let operand = self.number(w, ins.b + 1 + i)
            let bytes = if is_union { 0u32 } else if variant == NONE { w.layouts.offset(w.p, ty, i) } else { w.layouts.offset_in(w.p, ty, variant, i) }
            let place = self.behind(to, bytes)
            if lies_there {
                let its = self.type_of(w, operand)
                self.store_read(w, place, its, reads[checked i.to_usize()])
            } else { self.store_operand(w, place, operand) }
        }
        // `Option[*T]` / `Option[extern "C" fn(..)]` uses null for `None`: stop if `Some` is given null.
        if variant != NONE && w.p.checked_program.heads.is_c_option_ptr(ty) {
            let tag = w.layouts.tag(ty)
            if tag.kind == TagKind.Niche && tag.is_ptr && variant == tag.main && count == 1 {
                let ptr_val = self.load(PTR, to, 8)
                let not_null = self.two("icmp ne", PTR, ptr_val, emit_llvm_text.NULL)
                self.check_plain(w, not_null, "null pointer in Option.Some")
            }
        }
    }

    fn write_elements(inout self, w: Whole, ins: Ins) {
        let ty = self.type_at(w, ins.a)
        let one = writer.element_of(w, ty)
        let to = self.address(w, ins.a)
        let count = self.number(w, ins.b)
        if self.write_table(w, ins, ty, to) { return }
        var reads = List[Read].with_capacity(count.to_usize())
        var lies_there = false
        for i in 0..count { if self.is_in(w, ins.a, self.number(w, ins.b + 1 + i), false) { lies_there = true } }
        for i in 0..count {
            let operand = self.number(w, ins.b + 1 + i)
            reads.push(if lies_there { self.read(w, operand) } else { Read.Not })
        }
        for i in 0..count {
            let place = self.behind(to, i * w.layouts.size(one))
            if lies_there { self.store_read(w, place, one, reads[checked i.to_usize()]) } else { self.store_operand(w, place, self.number(w, ins.b + 1 + i)) }
        }
    }

    fn write_filled(inout self, w: Whole, ins: Ins) {
        let ty = self.type_at(w, ins.a)
        let one = writer.element_of(w, ty)
        let to = self.address(w, ins.a)
        let count = layouts.length_of(w.p, w.item(ty).b)
        // No copy, unless the first element could lie over it.
        let read = if self.moves_in_memory(w, one) && !self.is_in(w, ins.a, ins.b, false) { Read.At(self.memory_with(w, ins.b)) } else { self.read(w, ins.b) }
        if one == check_types.UNIT { return }
        if count <= MOST_FILLED {
            for i in 0..count {
                let place = self.behind(to, i * w.layouts.size(one))
                self.store_read(w, place, one, read)
            }
            return
        }
        let number = self.memory_of(I64, 8)
        let (test, inside, behind) = (self.new_label(), self.new_label(), self.new_label())
        self.store(I64, emit_llvm_text.int(0), number, 8)
        self.go(test)
        self.begin(test)
        let i = self.load(I64, number, 8)
        let goes_on = self.two("icmp ult", I64, i, emit_llvm_text.count(count))
        self.branch(goes_on, inside, behind)
        self.begin(inside)
        let word = self.text.word(w, one)
        let place = self.element(word, to, i)
        self.store_read(w, place, one, read)
        let next = self.two("add", I64, i, emit_llvm_text.int(1))
        self.store(I64, next, number, 8)
        self.go(test)
        self.begin(behind)
    }
}

fn weight(is_cold: u32) -> u32 {
    if is_cold != 0 { 1 } else { 2000 }
}

// What LLVM may take for granted about a parameter.
fn fact_words(w: Whole, unit: u32, number: u32) -> Str {
    let of = w.facts_of(unit, number)
    if of == alias.NO_ALIAS | alias.READ_ONLY { "noalias readonly " } else if of == alias.NO_ALIAS { "noalias " } else if of == alias.READ_ONLY { "readonly " } else { "" }
}
