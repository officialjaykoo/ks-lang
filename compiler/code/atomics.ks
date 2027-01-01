// Atomic numbers.

use check.ty.check_types
use code.emit_llvm_text
use code.emit_llvm_text.I32
use code.emit_llvm_text.I64
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.whole.Whole
use code.writer.Writer
use mir.mir_types
use parse.tree.NONE

// By the number of the `Ordering`; the last one is for all others. For a load, a store, one that does both, and for one that fails.
comptime let ORDERS: Array[Str, 5] = ["monotonic", "acquire", "release", "acq_rel", "seq_cst"]
comptime let LOADS: Array[Str, 5] = ["monotonic", "acquire", "acquire", "acquire", "seq_cst"]
comptime let STORES: Array[Str, 5] = ["monotonic", "release", "release", "release", "seq_cst"]
comptime let FAILS: Array[Str, 5] = ["monotonic", "acquire", "monotonic", "acquire", "seq_cst"]
comptime let FENCES: Array[Str, 5] = ["acquire", "acquire", "release", "acq_rel", "seq_cst"]

impl Writer {
    pub fn atomic(inout self, w: Whole, name: Str, ty: u32, first: u32, pair: u32) -> Value {
        var args = List[Value].with_capacity(self.number(w, first - 1).to_usize())
        for i in 0..self.number(w, first - 1) { args.push(self.value(w, self.number(w, first + i))) }
        if name == "__atomic_fence" { return self.by_order(w, name, ty, NONE, args[checked 0], args) }
        let at = self.convert("inttoptr", I64, args[checked 0], PTR)
        let order = args[checked if name == "__atomic_load" { 1 } else if name == "__atomic_cmpxchg" { 3 } else { 2 }]
        args[checked 0] = at
        self.by_order(w, name, ty, pair, order, args)
    }

    // The order is a value of the program, which is nearly always known once the function of std is inlined.
    fn by_order(inout self, w: Whole, name: Str, ty: u32, pair: u32, order: Value, args: List[Value]) -> Value {
        if order.kind == ValueKind.Int { return self.one_order(w, name, ty, pair, if order.low < 4 { order.low.wrapping_to_usize() } else { 4 }, args) }
        let start = self.new_label()
        for _ in 0..5 { let _ = self.new_label() }
        self.body.write_format(f"  switch i32 {order}, label %n{start + 4} [ i32 0, label %n{start} i32 1, label %n{start + 1} i32 2, label %n{start + 2} i32 3, label %n{start + 3} ]\n")
        var ways = String.new()
        for i in 0..5usize {
            let label = start + i.wrapping_to_u32()
            self.begin(label)
            let made = self.one_order(w, name, ty, pair, i, args)
            ways.write_format(f", [ {made}, %n{label} ]")
            self.go(start + 5)
        }
        self.begin(start + 5)
        if name == "__atomic_store" || name == "__atomic_fence" { return emit_llvm_text.POISON }
        let word = self.text.word(w, if name == "__atomic_cmpxchg" { pair } else { ty })
        let made = self.register()
        self.body.write_format(f"  {made} = phi {word} {ways.as_str()[checked 2..]}\n")
        made
    }

    fn one_order(inout self, w: Whole, name: Str, ty: u32, pair: u32, order: usize, args: List[Value]) -> Value {
        if name == "__atomic_fence" {
            self.body.write_format(f"  fence {FENCES[checked order]}\n")
            return emit_llvm_text.POISON
        }
        let word = self.text.word(w, ty)
        let align = w.layouts.size(ty)
        let at = args[checked 0]
        if name == "__atomic_store" {
            self.body.write_format(f"  store atomic {word} {args[checked 1]}, ptr {at} {STORES[checked order]}, align {align}\n")
            return emit_llvm_text.POISON
        }
        let made = self.register()
        if name == "__atomic_load" {
            self.body.write_format(f"  {made} = load atomic {word}, ptr {at} {LOADS[checked order]}, align {align}\n")
            return made
        }
        if name != "__atomic_cmpxchg" {
            let does = if name == "__atomic_swap" { "xchg" } else if name == "__atomic_fetch_add" { "add" } else { "sub" }
            self.body.write_format(f"  {made} = atomicrmw {does} ptr {at}, {word} {args[checked 1]} {ORDERS[checked order]}, align {align}\n")
            return made
        }
        self.body.write_format(f"  {made} = cmpxchg ptr {at}, {word} {args[checked 1]}, {word} {args[checked 2]} {ORDERS[checked order]} {FAILS[checked order]}, align {align}\n")
        let (old, is_new) = (self.register(), self.register())
        self.body.write_format(f"  {old} = extractvalue {{ {word}, i1 }} {made}, 0\n  {is_new} = extractvalue {{ {word}, i1 }} {made}, 1\n")
        // The program wants them the other way round.
        let both = self.text.word(w, pair)
        let first = self.insert(both, emit_llvm_text.POISON, emit_llvm_text.I1, is_new, 0)
        self.insert(both, first, word, old, 1)
    }
}
