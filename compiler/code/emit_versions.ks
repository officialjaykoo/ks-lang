// The versions of a function with `@multiversion`: one for the CPU that the program is made for, and one for each of `avx2` and `avx512` that this CPU
// may not have. All calls go through a pointer. At first it leads to a function that asks the CPU, stores the best version there, and calls it.
//
// The closures and kernels of `par for` in such a function are written once for each version. `Writer.version` says which one is written, and what
// belongs to it has that at the end of its name. Everything else has version 0.
//
// A function for AVX2 and one without it do not agree in which registers a large vector is. So in a program with versions vectors go from
// function to function in memory: see `Layouts.goes_by_pointer`.

use base.ids.RowId
use base.names
use check.decl.attributes
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.ty.check_types
use code.emit_links
use code.target
use code.target.Abilities
use code.emit_llvm_text
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_llvm_text.Word
use code.whole.Whole
use code.writer.Writer
use parse.tree.NONE

// The one that the CPU of the program can run. The next two are those of `target.VERSIONS`.
comptime let BASE: u32 = 1

// The versions that a function gets beside the first one: a bit for each of `target.VERSIONS`. 0 for a function without.
pub fn of_row(h: Heads, s: Sources, row: RowId, can: Abilities) -> u32 {
    if h.decls.module(h.decls.rows[checked row]) == STD { return 0 }
    let id = h.attribute(s, row, names.MULTIVERSION)
    if id == NONE { return 0 }
    let at = h.spot(s, row)
    let attr = s.file(at.which).tree.node(at.part, id)
    var made = 0u32
    for k in 0..s.file(at.which).tree.number(at.part, attr.b) {
        let name = attributes.argument(s.file(at.which), at.part, attr, k)
        if name == names.AVX2 && !can.has_avx2 { made |= 1 }
        if name == names.AVX512 && !can.has_avx512 { made |= 2 }
    }
    made
}

impl Writer {
    // The number of the attributes for its CPU.
    pub fn group(self) -> u32 {
        if self.version <= BASE { 0 } else { self.version - BASE }
    }

    pub fn can(self, w: Whole) -> Abilities {
        if self.version <= BASE { w.options.can } else { target.VERSIONS[checked (self.version - BASE - 1).to_usize()].can }
    }

    // Writes all versions, what chooses one of them, and the function that others call.
    pub fn write_versions(inout self, w: Whole, unit: u32, which: u32) {
        let name = self.named(w, unit)
        var all = List[u32].new()
        all.push(BASE)
        for i in 0..2u32 { if which >> i & 1 != 0 { all.push(BASE + 1 + i) } }
        for version in all {
            self.version = version
            self.function(w, unit)
            self.version = 0
        }
        self.start()
        self.unit = unit
        let word = self.word_given(w, unit)
        let params = self.parameters(w, unit)
        let base = emit_llvm_text.version(self.text.number_of(unit), BASE)
        let level = self.call(emit_llvm_text.I32, target.LEVEL, "")
        self.text.asks_cpu = true
        var best = base
        var shown = emit_llvm_text.value(ValueKind.Str, self.text.text("baseline"))
        for version in all[checked 1..] {
            let of = target.VERSIONS[checked (version - BASE - 1).to_usize()]
            let has = self.two("icmp sge", emit_llvm_text.I32, level, emit_llvm_text.count(version - BASE))
            best = self.choose_value(has, PTR, emit_llvm_text.version(self.text.number_of(unit), version), best)
            let its = self.text.text(of.name)
            shown = self.choose_value(has, PTR, emit_llvm_text.value(ValueKind.Str, its), shown)
        }
        self.say_version(w, unit, shown)
        self.body.write_format(f"  store atomic ptr {best}, ptr {name}.__mv_ptr monotonic, align 8\n")
        self.call_version(word, best, params.as_str())
        self.text.globals.write_format(f"{name}.__mv_ptr = private global ptr {name}.__mv_resolve, align 8\n")
        self.text.out.write_format(f"define private {word} {name}.__mv_resolve({params}) cold noinline nounwind #0 {{\nentry:\n{self.body}}}\n\n")
        self.start()
        let chosen = self.register()
        self.body.write_format(f"  {chosen} = load atomic ptr, ptr {name}.__mv_ptr monotonic, align 8\n")
        self.call_version(word, chosen, params.as_str())
        self.text.out.write_format(f"define {emit_links.linkage(w, unit)} {word} {name}({params}) nounwind #0 {{\nentry:\n{self.body}}}\n\n")
    }

    // The parameters are the arguments.
    fn call_version(inout self, word: Word, function: Value, params: Str) {
        let made = self.call(word, f"{function}".to_string().as_str(), params)
        if word == emit_llvm_text.VOID { self.body.push_str("  ret void\n") } else { self.body.write_format(f"  ret {word} {made}\n") }
    }

    // Prints which one it is if the variable `KS_MV_DEBUG` is set, and not to `0`.
    fn say_version(inout self, w: Whole, unit: u32, shown: Value) {
        self.text.declare("declare ptr @getenv(ptr)")
        let key = self.text.text("KS_MV_DEBUG")
        let line = self.text.text(f"[ks-mv] {w.all.name(w.p.checked_program.heads.decls.rows[checked w.head(unit).row].name)} -> %s\n".to_string().as_str())
        let found = self.call(PTR, "@getenv", f"ptr @s{key}".to_string().as_str())
        let (look, say, behind) = (self.new_label(), self.new_label(), self.new_label())
        let is_there = self.two("icmp ne", PTR, found, emit_llvm_text.NULL)
        self.branch(is_there, look, behind)
        self.begin(look)
        let first = self.load(emit_llvm_text.I8, found, 1)
        let is_not_empty = self.two("icmp ne", emit_llvm_text.I8, first, emit_llvm_text.int(0))
        let is_not_zero = self.two("icmp ne", emit_llvm_text.I8, first, emit_llvm_text.int(48))
        let is_wanted = self.two("and", emit_llvm_text.I1, is_not_empty, is_not_zero)
        self.branch(is_wanted, say, behind)
        self.begin(say)
        let _ = self.call(emit_llvm_text.I32, "(ptr, ...) @printf", f"ptr @s{line}, ptr {shown}".to_string().as_str())
        self.body.push_str("  call void @__ks_flush_before_trap()\n")
        self.go(behind)
        self.begin(behind)
    }
}
