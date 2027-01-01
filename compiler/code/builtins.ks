// The functions that only the compiler knows: raw memory, views, bits, printing and what a type is like. See `check.raw`.

use base.names
use check.decl.decls
use check.body.hir
use check.body.raw
use check.ty.check_types
use check.ty.check_types.Kind
use code.emit_calls.without_comma
use code.layouts
use code.stops
use code.target
use code.emit_llvm_text
use code.emit_llvm_text.I1
use code.emit_llvm_text.I128
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.I8
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.VIEW
use code.emit_llvm_text.Word
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.mir_types
use mir.mir_types.Ins
use mir.known
use parse.tree.NodeKind
use parse.tree.NONE

// Memory of at least so many bytes starts at a cache line.
pub comptime let LARGE: i64 = 4096

impl Writer {
    pub fn call_builtin(inout self, w: Whole, ins: Ins) {
        let name = ins.b
        let first = ins.c + 4
        let behind = self.number(w, ins.c)
        if name == names.ASSERT {
            let is_true = self.value(w, self.number(w, first))
            let node = w.p.nodes_of(self.u.body, self.u.inner).node(self.node)
            let reason = w.stops.assert_reason(w, self.unit, if node.op == hir.Op.CallBuiltin { self.node } else { NONE })
            self.check_plain(w, is_true, reason.as_str())
            return self.jump(behind)
        }
        if name == names.COMPILE_ERROR {
            let why = self.text_of(w, self.number(w, first))
            return self.stop(w, stops.as_format(why.as_str()).as_str())
        }
        let word = w.all.name(name)
        if word == "__abort" { return self.stop(w, "aborted") }
        if word == "__out_of_memory" {
            let bytes = self.argument(w, first, 0)
            return self.stop_with(w, "out of memory: an allocation of %llu bytes failed", [bytes][..])
        }
        let one = self.number(w, ins.c + 1)
        let made = self.builtin(w, ins, word, if one == NONE { NONE } else { w.lists(self.unit).ty(self.u, one) }, first)
        if ins.a != NONE && made.kind != ValueKind.Poison {
            let ty = self.type_at(w, ins.a)
            let at = self.address(w, ins.a)
            self.store_type(w, ty, made, at)
        }
        self.jump(behind)
    }

    fn argument(inout self, w: Whole, first: u32, number: u32) -> Value {
        self.value(w, self.number(w, first + number))
    }

    // The number of an address, as a pointer.
    fn pointer(inout self, w: Whole, first: u32, number: u32) -> Value {
        let value = self.argument(w, first, number)
        self.convert("inttoptr", I64, value, PTR)
    }

    fn address_number(inout self, at: Value) -> Value {
        self.convert("ptrtoint", PTR, at, I64)
    }

    // The element with a number behind a pointer: `is_inside` if that is known to be in the same memory.
    fn nth(inout self, w: Whole, ty: u32, at: Value, number: Value, is_inside: bool) -> Value {
        let word = self.text.word(w, ty)
        if is_inside { return self.element(word, at, number) }
        let made = self.register()
        self.body.write_format(f"  {made} = getelementptr {word}, ptr {at}, i64 {number}\n")
        made
    }

    // How many bytes `count` elements have. The program stops above the largest size that memory can have.
    fn bytes(inout self, w: Whole, count: Value, size: u32) -> Value {
        if size > 0 {
            let most = 0x7FFF_FFFF_FFFF_FFFFu64 / checked size.to_u64()
            let fits = self.two("icmp ule", I64, count, emit_llvm_text.from_bits(most.to_u128(), 64))
            self.check(w, fits, "an allocation of %llu elements with %llu bytes each is too large", [count, emit_llvm_text.count(size)][..])
        }
        self.two("mul", I64, count, emit_llvm_text.count(size))
    }

    // The alignment of memory for so many bytes.
    fn align_for(inout self, bytes: Value, align: u32) -> Value {
        if align >= 64 { return emit_llvm_text.count(align) }
        let is_large = self.two("icmp uge", I64, bytes, emit_llvm_text.int(LARGE))
        self.choose_value(is_large, I64, emit_llvm_text.int(64), emit_llvm_text.count(align))
    }

    fn allocate(inout self, w: Whole, name: u32, ty: u32, count: Value) -> Value {
        let bytes = self.bytes(w, count, w.layouts.size(ty))
        let align = self.align_for(bytes, heap_align(w, ty))
        self.call_own(w, name, f"i64 {bytes}, i64 {align}".to_string().as_str())
    }

    fn reallocate(inout self, w: Whole, ty: u32, at: Value, old: Value, new: Value) -> Value {
        let size = w.layouts.size(ty)
        let before = self.two("mul", I64, old, emit_llvm_text.count(size))
        let bytes = self.bytes(w, new, size)
        self.call_own(w, names.MEMORY_REALLOC, f"ptr {at}, i64 {before}, i64 {bytes}, i64 {heap_align(w, ty)}".to_string().as_str())
    }

    fn free(inout self, w: Whole, ty: u32, at: Value, count: Value) {
        let bytes = self.two("mul", I64, count, emit_llvm_text.count(w.layouts.size(ty)))
        let align = self.align_for(bytes, heap_align(w, ty))
        let _ = self.call_own(w, names.MEMORY_DEALLOC, f"ptr {at}, i64 {bytes}, i64 {align}".to_string().as_str())
    }

    fn move_elements(inout self, w: Whole, ty: u32, name: Str, from: Value, to: Value, count: Value) {
        let bytes = self.two("mul", I64, count, emit_llvm_text.count(w.layouts.size(ty)))
        self.body.write_format(f"  call void @llvm.{name}.p0.p0.i64(ptr {to}, ptr {from}, i64 {bytes}, i1 false)\n")
    }

    // Reads a value into the target of the call.
    fn read_to(inout self, w: Whole, ins: Ins, ty: u32, from: Value, align: u32) -> Value {
        if ty == check_types.UNIT || ins.a == NONE { return emit_llvm_text.POISON }
        let word = self.text.word(w, ty)
        if !self.moves_in_memory(w, ty) { return self.load(word, from, align) }
        let to = self.address(w, ins.a)
        self.body.write_format(f"  call void @llvm.memcpy.p0.p0.i64(ptr {to}, ptr {from}, i64 {w.layouts.size(ty)}, i1 false)\n")
        emit_llvm_text.POISON
    }

    fn builtin(inout self, w: Whole, ins: Ins, name: Str, ty: u32, first: u32) -> Value {
        if name.ends_with("u32x8") { return self.eight(w, ins, name, first) }
        if name.starts_with("__atomic") { return self.atomic(w, name, ty, first, if ins.a == NONE { NONE } else { self.type_at(w, ins.a) }) }
        if name == "sqrt" {
            let value = self.argument(w, first, 0)
            self.text.declare("declare double @llvm.sqrt.f64(double)")
            let made = self.register()
            self.body.write_format(f"  {made} = call {writer.fast(self.is_relaxed)}double @llvm.sqrt.f64(double {value})\n")
            made
        } else if name == "ptr_of" {
            self.address(w, mir_types.number_of(self.number(w, first)))
        } else if name == "__mem_size_of" {
            // Memory by the numbers of addresses.
            emit_llvm_text.count(w.layouts.size(ty))
        } else if name == "__mem_align_of" {
            emit_llvm_text.count(w.layouts.align(ty))
        } else if name == "__mem_alloc" {
            let count = self.argument(w, first, 0)
            let at = self.allocate(w, names.MEMORY_ALLOC, ty, count)
            self.address_number(at)
        } else if name == "__mem_realloc" {
            let at = self.pointer(w, first, 0)
            let (old, new) = (self.argument(w, first, 1), self.argument(w, first, 2))
            let made = self.reallocate(w, ty, at, old, new)
            self.address_number(made)
        } else if name == "__mem_dealloc" {
            let at = self.pointer(w, first, 0)
            let count = self.argument(w, first, 1)
            self.free(w, ty, at, count)
            emit_llvm_text.POISON
        } else if name == "__mem_read" {
            let at = self.pointer(w, first, 0)
            let number = self.argument(w, first, 1)
            let place = self.nth(w, ty, at, number, false)
            self.read_to(w, ins, ty, place, w.layouts.align(ty))
        } else if name == "__mem_write" {
            let at = self.pointer(w, first, 0)
            let number = self.argument(w, first, 1)
            let place = self.nth(w, ty, at, number, false)
            self.store_operand(w, place, self.number(w, first + 2))
            emit_llvm_text.POISON
        } else if name == "__mem_drop_in_place" {
            let at = self.pointer(w, first, 0)
            let number = self.argument(w, first, 1)
            let place = self.nth(w, ty, at, number, false)
            self.drop_at(w, ty, place)
            emit_llvm_text.POISON
        } else if name == "__mem_copy_nonoverlapping" {
            let (from, to) = (self.pointer(w, first, 0), self.pointer(w, first, 1))
            let count = self.argument(w, first, 2)
            self.move_elements(w, ty, "memcpy", from, to, count)
            emit_llvm_text.POISON
        } else if name == "__mem_copy" {
            let (from, to) = (self.pointer(w, first, 0), self.pointer(w, first, 1))
            let count = self.argument(w, first, 2)
            self.move_elements(w, ty, "memmove", from, to, count)
            emit_llvm_text.POISON
        } else if name == "__mem_zero" {
            let at = self.pointer(w, first, 0)
            let count = self.argument(w, first, 1)
            let bytes = self.two("mul", I64, count, emit_llvm_text.count(w.layouts.size(ty)))
            self.body.write_format(f"  call void @llvm.memset.p0.i64(ptr {at}, i8 0, i64 {bytes}, i1 false)\n")
            emit_llvm_text.POISON
        } else if name == "__mem_alloc_raw" {
            let count = self.argument(w, first, 0)
            let bytes = self.bytes(w, count, 1)
            let align = self.argument(w, first, 1)
            self.call_own(w, names.MEMORY_ALLOC, f"i64 {bytes}, i64 {align}".to_string().as_str())
        } else if name == "__mem_dealloc_raw" {
            let at = self.argument(w, first, 0)
            let (bytes, align) = (self.argument(w, first, 1), self.argument(w, first, 2))
            let _ = self.call_own(w, names.MEMORY_DEALLOC, f"ptr {at}, i64 {bytes}, i64 {align}".to_string().as_str())
            emit_llvm_text.POISON
        } else if name == "__mem_read_u64_unaligned" {
            let (start, offset) = (self.argument(w, first, 0), self.argument(w, first, 1))
            let sum = self.two("add", I64, start, offset)
            let at = self.convert("inttoptr", I64, sum, PTR)
            self.load(I64, at, 1)
        } else if name == "__ptr_alloc" {
            // The same with pointers.
            let count = self.argument(w, first, 0)
            self.allocate(w, names.MEMORY_ALLOC, ty, count)
        } else if name == "__ptr_alloc_zeroed" {
            let count = self.argument(w, first, 0)
            self.allocate(w, names.MEMORY_ALLOC_ZEROED, ty, count)
        } else if name == "__ptr_realloc" {
            let at = self.argument(w, first, 0)
            let (old, new) = (self.argument(w, first, 1), self.argument(w, first, 2))
            self.reallocate(w, ty, at, old, new)
        } else if name == "__ptr_dealloc" {
            let at = self.argument(w, first, 0)
            let count = self.argument(w, first, 1)
            self.free(w, ty, at, count)
            emit_llvm_text.POISON
        } else if name == "__ptr_read_at" {
            let at = self.argument(w, first, 0)
            let number = self.argument(w, first, 1)
            let place = self.nth(w, ty, at, number, true)
            self.read_to(w, ins, ty, place, w.layouts.align(ty))
        } else if name == "__ptr_read_unaligned" {
            let at = self.argument(w, first, 0)
            let number = self.argument(w, first, 1)
            let place = self.element(I8, at, number)
            self.read_to(w, ins, ty, place, 1)
        } else if name == "__ptr_write" {
            let at = self.argument(w, first, 0)
            let number = self.argument(w, first, 1)
            let place = self.nth(w, ty, at, number, true)
            self.store_operand(w, place, self.number(w, first + 2))
            emit_llvm_text.POISON
        } else if name == "__ptr_drop_in_place" {
            let at = self.argument(w, first, 0)
            let number = self.argument(w, first, 1)
            let place = self.nth(w, ty, at, number, true)
            self.drop_at(w, ty, place)
            emit_llvm_text.POISON
        } else if name == "__ptr_copy_nonoverlapping" {
            let (from, to) = (self.argument(w, first, 0), self.argument(w, first, 1))
            let count = self.argument(w, first, 2)
            self.move_elements(w, ty, "memcpy", from, to, count)
            emit_llvm_text.POISON
        } else if name == "__ptr_copy" {
            let (from, to) = (self.argument(w, first, 0), self.argument(w, first, 1))
            let count = self.argument(w, first, 2)
            self.move_elements(w, ty, "memmove", from, to, count)
            emit_llvm_text.POISON
        } else if name == "__ptr_offset_usize" {
            let at = self.argument(w, first, 0)
            let number = self.argument(w, first, 1)
            self.nth(w, ty, at, number, true)
        } else if name == "__ptr_prefetch" {
            let at = self.argument(w, first, 0)
            let number = self.argument(w, first, 1)
            // It may be behind the end.
            let place = self.nth(w, ty, at, number, false)
            self.text.declare("declare void @llvm.prefetch.p0(ptr, i32, i32, i32)")
            self.body.write_format(f"  call void @llvm.prefetch.p0(ptr {place}, i32 0, i32 3, i32 1)\n")
            emit_llvm_text.POISON
        } else if name == "null" {
            emit_llvm_text.NULL
        } else if name == "from_addr" {
            self.pointer(w, first, 0)
        } else if name == "addr" {
            let at = self.argument(w, first, 0)
            self.address_number(at)
        } else if name == "is_null" {
            let at = self.argument(w, first, 0)
            self.two("icmp eq", PTR, at, emit_llvm_text.NULL)
        } else if name == "cast" {
            self.argument(w, first, 0)
        } else if name == "read" {
            let at = self.argument(w, first, 0)
            self.read_to(w, ins, ty, at, w.layouts.align(ty))
        } else if name == "write" {
            let at = self.argument(w, first, 0)
            self.store_operand(w, at, self.number(w, first + 1))
            emit_llvm_text.POISON
        } else if name == "offset" {
            let at = self.argument(w, first, 0)
            let number = self.argument(w, first, 1)
            self.nth(w, ty, at, number, true)
        } else {
            self.view_builtin(w, name, ty, first)
        }
    }

    // Views, bits and what a type is like.
    fn view_builtin(inout self, w: Whole, name: Str, ty: u32, first: u32) -> Value {
        if name == "__str_raw_ptr" || name == "__slice_raw_ptr" || name == "__slice_mut_raw_ptr" {
            let value = self.argument(w, first, 0)
            return self.extract(VIEW, value, 0)
        }
        if name == "__str_ptr" || name == "__slice_ptr" || name == "__slice_mut_ptr" {
            let value = self.argument(w, first, 0)
            let at = self.extract(VIEW, value, 0)
            return self.address_number(at)
        }
        if name == "__str_len" || name == "__slice_len" || name == "__slice_mut_len" {
            let value = self.argument(w, first, 0)
            return self.extract(VIEW, value, 1)
        }
        if name == "__str_from_raw" || name == "__slice_from_raw" || name == "__slice_mut_from_raw" {
            let (at, len) = (self.argument(w, first, 0), self.argument(w, first, 1))
            return self.view(at, len)
        }
        if name == "__str_from_parts" || name == "__slice_from_parts" || name == "__slice_mut_from_parts" {
            let at = self.pointer(w, first, 0)
            let len = self.argument(w, first, 1)
            return self.view(at, len)
        }
        for of in BITS[..] {
            if of.0 == name {
                let (a, b) = (self.argument(w, first, 0), self.argument(w, first, 1))
                return self.two(of.1, of.2, a, b)
            }
        }
        if name == "__bool_to_u8" {
            let value = self.argument(w, first, 0)
            self.convert("zext", I1, value, I8)
        } else if name == "__ctz_u32" {
            self.count_bits(w, first, "cttz", I32, ", i1 true")
        } else if name == "__ctz_u64" {
            self.count_bits(w, first, "cttz", I64, ", i1 false")
        } else if name == "__clz_u64" {
            self.count_bits(w, first, "ctlz", I64, ", i1 false")
        } else if name == "__popcnt_u32" {
            self.count_bits(w, first, "ctpop", I32, "")
        } else if name == "__folded_mul_u64" {
            let (a, b) = (self.argument(w, first, 0), self.argument(w, first, 1))
            let (left, right) = (self.convert("zext", I64, a, I128), self.convert("zext", I64, b, I128))
            let all = self.two("mul", I128, left, right)
            let low = self.convert("trunc", I128, all, I64)
            let above = self.two("lshr", I128, all, emit_llvm_text.int(64))
            let high = self.convert("trunc", I128, above, I64)
            self.two("xor", I64, low, high)
        } else if name == "__ty_is_copy" {
            emit_llvm_text.flag(!w.p.has(ty, known.DROPS))
        } else if name == "__copies_bits" {
            emit_llvm_text.flag(w.copies_bits(ty))
        } else if name == "__ty_is_interior" {
            emit_llvm_text.flag(w.has_cell(ty))
        } else if name == "__is_zero_bits" {
            if !w.is_plain(ty) { return emit_llvm_text.flag(false) }
            let operand = self.number(w, first)
            if ty == check_types.UNIT { return emit_llvm_text.flag(true) }
            let at = if w.p.has(ty, known.IS_AGGREGATE) { self.memory_with(w, operand) } else {
                let made = self.memory(w, ty)
                self.store_operand(w, made, operand)
                made
            }
            self.is_zero(w, ty, at)
        } else if name == "__ty_sort_kind" {
            emit_llvm_text.count(raw.sort_kind(ty))
        } else if name == "__sort_dispatch_enabled" {
            emit_llvm_text.flag(!w.options.sorts_plainly)
        } else if name == "__sort_key_encode" {
            self.sort_key(w, ty, first)
        } else if name == "__simd_match_u8x16" {
            let at = self.argument(w, first, 0)
            let byte = self.argument(w, first, 1)
            let lanes = self.text.vector_of(I8, 16)
            let all = self.load(lanes, at, 1)
            let one = self.register()
            self.body.write_format(f"  {one} = insertelement {lanes} poison, i8 {byte}, i32 0\n")
            let each = self.register()
            self.body.write_format(f"  {each} = shufflevector {lanes} {one}, {lanes} poison, <16 x i32> zeroinitializer\n")
            let same = self.two("icmp eq", lanes, all, each)
            let bits = self.register()
            self.body.write_format(f"  {bits} = bitcast <16 x i1> {same} to i16\n")
            self.convert("zext", emit_llvm_text.I16, bits, I32)
        } else if name == "__simd_has_avx2" {
            emit_llvm_text.flag(self.can(w).has_avx2)
        } else if name == "__count_alloc" {
            self.count(w, "__ks_alloc_calls")
        } else if name == "__count_dealloc" {
            self.count(w, "__ks_dealloc_calls")
        } else if name == "__alloc_count" {
            self.counted(w, "__ks_alloc_calls")
        } else if name == "__dealloc_count" {
            self.counted(w, "__ks_dealloc_calls")
        } else if name == "__hash_seed" {
            self.load(I64, emit_llvm_text.value(ValueKind.HashSeed, 0), 8)
        } else if name == "__io_argc" {
            let count = self.load(I32, emit_llvm_text.value(ValueKind.ArgCount, 0), 4)
            self.convert("zext", I32, count, I64)
        } else if name == "__io_argv_at" {
            let number = self.argument(w, first, 0)
            let all = self.load(PTR, emit_llvm_text.value(ValueKind.Args, 0), 8)
            let place = self.element(PTR, all, number)
            let at = self.load(PTR, place, 8)
            let len = self.call(I64, "@strlen", f"ptr {at}".to_string().as_str())
            self.view(at, len)
        } else if name == "__io_stdin_buf" {
            self.text.variable("__ks_stdin", emit_llvm_text.STDIN)
            let made = self.register()
            self.body.write_format(f"  {made} = ptrtoint ptr @__ks_stdin to i64\n")
            made
        } else if name == "__io_stdout" {
            let of = w.options.system.platform()
            if of.stdout_number.is_empty() {
                self.text.declare_global(f"{of.stdout} = external global ptr, align 8".to_string().as_str())
                let made = self.register()
                self.body.write_format(f"  {made} = load ptr, ptr {of.stdout}, align 8\n")
                made
            } else { self.call(PTR, of.stdout, of.stdout_number) }
        } else if name == "__sync_addr_of" {
            let at = self.address(w, mir_types.number_of(self.number(w, first)))
            self.address_number(at)
        } else if name == "__thread_yield" {
            let _ = self.call(I32, w.options.system.platform().gives_way, "")
            emit_llvm_text.POISON
        } else if name == "__spin_hint" {
            self.body.write_format(f"  {w.options.system.platform().cpu.pause}\n")
            emit_llvm_text.POISON
        } else if name == "__thread_join" {
            let handle = self.argument(w, first, 0)
            self.body.write_format(f"  call void @__ks_thread_join(i64 {handle})\n")
            emit_llvm_text.POISON
        } else if name == "__sched_state" {
            self.text.variable("__ks_sched_state", emit_llvm_text.SCHEDULER)
            let made = self.register()
            self.body.write_format(f"  {made} = ptrtoint ptr @__ks_sched_state to i64\n")
            made
        } else if name == "__call_c" {
            let function = self.pointer(w, first, 0)
            var args = String.new()
            for i in 1..9u32 { args.write_format(f"i64 {self.argument(w, first, i)}, ") }
            self.call(I32, f"{function}".to_string().as_str(), without_comma(args))
        } else if name == "__call_c_12" {
            // Its result can be any word. A function that takes less does not see the rest: in the C ABI of all systems here the caller clears
            // the stack.
            let function = self.pointer(w, first, 0)
            var args = String.new()
            for i in 1..13u32 { args.write_format(f"i64 {self.argument(w, first, i)}, ") }
            self.call(I64, f"{function}".to_string().as_str(), without_comma(args))
        } else if name == "cold_path" {
            // They only say something to the compiler, or drop nothing.
            emit_llvm_text.POISON
        } else if name == "__task_group_new" {
            self.new_group(w)
        } else if name == "__task_current" {
            self.current_task()
        } else if name == "__task_run" {
            let (code, frame, task) = (self.pointer(w, first, 0), self.pointer(w, first, 1), self.pointer(w, first, 2))
            self.call(I1, f"{code}".to_string().as_str(), f"ptr {frame}, ptr {task}".to_string().as_str())
        } else if name == "__uses_cancel" {
            emit_llvm_text.POISON
        } else if name == "__thread_blocks" {
            emit_llvm_text.POISON
        } else if name == "__mem_forget" {
            let _ = self.argument(w, first, 0)
            emit_llvm_text.POISON
        } else {
            self.leave_open(name)
            emit_llvm_text.POISON
        }
    }

    // What `--count-allocs` counts, or 0.
    fn count(inout self, w: Whole, name: Str) -> Value {
        if w.options.counts {
            let before = self.register()
            self.body.write_format(f"  {before} = atomicrmw add ptr @{name}, i64 1 monotonic, align 8\n")
        }
        emit_llvm_text.POISON
    }

    fn counted(inout self, w: Whole, name: Str) -> Value {
        if !w.options.counts { return emit_llvm_text.int(0) }
        let made = self.register()
        self.body.write_format(f"  {made} = load atomic i64, ptr @{name} acquire, align 8\n")
        made
    }

    fn count_bits(inout self, w: Whole, first: u32, name: Str, word: Word, more: Str) -> Value {
        let value = self.argument(w, first, 0)
        let function = f"@llvm.{name}.{word}".to_string()
        let second = if more.is_empty() { "" } else { ", i1" }
        self.text.declare(f"declare {word} {function}({word}{second})".to_string().as_str())
        self.call(word, function.as_str(), f"{word} {value}{more}".to_string().as_str())
    }

    // Whether all bits of the numbers in a value are 0, so -0.0 is not.
    fn is_zero(inout self, w: Whole, ty: u32, at: Value) -> Value {
        if !w.p.has(ty, known.IS_AGGREGATE) {
            let of = w.item(ty)
            if of.kind == Kind.Simd {
                var bits = String.new()
                bits.write_format(f"i{w.layouts.size(ty) * 8}")
                let word = self.text.same(bits.as_str())
                let all = self.load(word, at, w.layouts.align(ty))
                return self.two("icmp eq", word, all, emit_llvm_text.int(0))
            }
            let word = if ty == check_types.BOOL { I1 } else { emit_llvm_text.int_word(w.layouts.size(ty)) }
            let value = self.load(word, at, w.layouts.align(ty))
            return self.two("icmp eq", word, value, emit_llvm_text.int(0))
        }
        let of = w.item(ty)
        var all = emit_llvm_text.flag(true)
        let count = if of.kind == Kind.Array { layouts.length_of(w.p, of.b) } else { w.p.known.fields(ty).len().wrapping_to_u32() }
        for i in 0..count {
            let its = if of.kind == Kind.Array { of.a } else { writer.field_of(w, ty, NONE, i) }
            if its == check_types.UNIT { continue }
            let place = self.behind(at, if of.kind == Kind.Array { i * w.layouts.size(its) } else { w.layouts.offset(w.p, ty, i) })
            let one = self.is_zero(w, its, place)
            all = self.two("and", I1, all, one)
        }
        all
    }

    // A number of 64 bits with the same order.
    fn sort_key(inout self, w: Whole, ty: u32, first: u32) -> Value {
        if ty > check_types.F64 || ty == check_types.CHAR || ty == check_types.UNIT || ty == check_types.I128 || ty == check_types.U128 { return emit_llvm_text.int(0) }
        let value = self.argument(w, first, 0)
        let word = self.text.word(w, ty)
        let bits = w.layouts.size(ty) * 8
        let top = emit_llvm_text.from_bits(1u128 << (bits - 1).to_u128(), bits)
        if writer.is_float(ty) {
            let whole = emit_llvm_text.int_word(bits / 8)
            let number = self.convert("bitcast", word, value, whole)
            let sign = self.two("ashr", whole, number, emit_llvm_text.count(bits - 1))
            let flip = self.two("or", whole, sign, top)
            let made = self.two("xor", whole, number, flip)
            return if bits == 64 { made } else { self.convert("zext", whole, made, I64) }
        }
        let made = if writer.is_signed(ty) { self.two("xor", word, value, top) } else { value }
        if bits == 64 { made } else { self.convert("zext", word, made, I64) }
    }
}

pub fn heap_align(w: Whole, ty: u32) -> u32 {
    let align = w.layouts.align(ty)
    if align > 16 { align } else { 16 }
}

// Those that are one instruction.
comptime let BITS: Array[(Str, Str, Word), 14] = [
    ("__bit_and_u64", "and", I64), ("__bit_or_u64", "or", I64), ("__bit_xor_u64", "xor", I64), ("__bit_shl_u64", "shl", I64), ("__bit_shr_u64", "lshr", I64),
    ("__wrapping_mul_u64", "mul", I64), ("__wrapping_add_u64", "add", I64), ("__bit_and_u8", "and", I8), ("__bit_or_u8", "or", I8), ("__bit_shl_u8", "shl", I8),
    ("__bit_shr_u8", "lshr", I8), ("__bit_and_bool", "and", I1), ("__bit_or_bool", "or", I1), ("__bit_xor_bool", "xor", I1),
]
