// The start of a program for `ksc test`: it runs the functions with `@test`, and compares those with `@reference` with the other one.
//
//     let found = tests.find(whole)            // what to compare, with all inputs
//     writer.write_tests(whole, &before)       // `__ks_main` for them
//
// A comparison can stop the program, so `ksc test` starts the program again for each: `--__ks-ref-all NUMBER` runs all cases, and
// `--__ks-ref-case NUMBER CASE SIDE` only one: with side 0 both functions, with 1 or 2 only the first or the other one, and with 3 it prints the
// inputs.

use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use check.decl.decls.STD
use check.body.references.Reference
use check.ty.check_types
use check.ty.check_types.Kind
use code.builtins.LARGE
use code.emit_llvm_text
use code.emit_llvm_text.I64
use code.emit_llvm_text.PTR
use code.emit_llvm_text.Value
use code.emit_llvm_text.ValueKind
use code.emit_values.a_float
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.mir_types
use mir.known
use parse.tree.NONE

// Above this many combinations of the inputs, only some of them are tried.
comptime let MOST_COMBINED: usize = 64

pub type Check {
    pub fast: u32,
    pub plain: u32,
    pub fast_name: String,
    pub plain_name: String,
    tolerance: Option[f64],
    // The type of the numbers of each parameter, and whether it is a list or slice of them.
    params: List[(u32, bool)],
    // For each case the inputs, one for each parameter.
    pub cases: List[List[Input]],
}

// The numbers of an input: integers as they are, and the bits of an `f64` for the others.
@derive(Clone)
pub type Input {
    is_list: bool,
    numbers: List[u128],
}

fn numbers_of(w: Whole, ty: u32) -> (u32, bool) {
    if ty >= check_types.I8 && ty <= check_types.F64 { return (ty, false) }
    let item = w.item(ty)
    (if item.kind == Kind.Slice { item.a } else { w.p.checked_program.heads.pool.list(item)[checked 0] }, true)
}

fn bits_of(value: f64) -> u128 {
    // SAFETY: both have 8 bytes.
    unsafe { ptr_of(&value).cast[u64]().read() }.to_u128()
}

// Numbers that are often special.
fn usual(ty: u32, bits: u32, is_finite: bool) -> List[u128] {
    var made = List[u128].new()
    if check_types.is_float(ty) {
        made.push(bits_of(0.0))
        made.push(bits_of(-0.0))
        made.push(bits_of(1.0))
        if !is_finite {
            made.push(0x7FF8_0000_0000_0000)
            made.push(0x7FF0_0000_0000_0000)
            made.push(0xFFF0_0000_0000_0000)
        }
        // The smallest one above 0, of `f32` or `f64`.
        made.push(if ty == check_types.F32 { 0x36A0_0000_0000_0000 } else { 1 })
        return made
    }
    let all = !0u128 >> (128 - bits).to_u128()
    made.push(0)
    made.push(1)
    made.push(all)
    if check_types.is_signed(ty) {
        made.push(all / 2 + 1)
        made.push(all / 2)
    }
    made
}

// The first `count` numbers, again from the start if there are fewer.
fn list_of(of: List[u128], count: usize) -> Input {
    var numbers = List[u128].new()
    while numbers.len() < count {
        for number in of { if numbers.len() < count { numbers.push(number) } }
    }
    Input(is_list: true, numbers: numbers)
}

// What is tried for a parameter. For a list there are lengths around that of a vector of the CPU.
fn inputs_for(ty: u32, bits: u32, is_list: bool) -> List[Input] {
    var made = List[Input].new()
    if !is_list {
        for number in usual(ty, bits, false).into_iter() {
            var one = List[u128].new()
            one.push(number)
            made.push(Input(is_list: false, numbers: one))
        }
        return made
    }
    let lanes = if bits == 0 { 1usize } else { (256 / bits).to_usize() }
    let finite = usual(ty, bits, true)
    var before = 0usize
    for (i, count) in [0usize, 1, 2, 3, lanes, lanes + 1, lanes + 3][..].iter().enumerate() {
        if i > 0 && count <= before { continue }
        before = count
        made.push(list_of(finite, count))
    }
    if check_types.is_float(ty) {
        let all = usual(ty, bits, false)
        for count in [1usize, lanes, lanes + 1][..] { made.push(list_of(all, count)) }
    }
    made
}

fn show_number(ty: u32, bits: u32, number: u128, inout to: String) {
    if !check_types.is_float(ty) {
        if !check_types.is_signed(ty) { return to.write_format(f"{number}") }
        let free = 128i128 - bits.to_i128()
        return to.write_format(f"{number.wrapping_to_i128() << free >> free}")
    }
    let low = number.wrapping_to_u64()
    // SAFETY: both have 8 bytes.
    let value = unsafe { ptr_of(&low).cast[f64]().read() }
    if value != value { return to.push_str("NaN") }
    if low & 0x7FFF_FFFF_FFFF_FFFF == 0x7FF0_0000_0000_0000 { return to.push_str(if value > 0.0 { "+inf" } else { "-inf" }) }
    if low == 0x8000_0000_0000_0000 { return to.push_str("-0.0") }
    let text = if ty == check_types.F32 { f"{value.to_f32()}".to_string() } else { f"{value}".to_string() }
    to.push_str(text.as_str())
    if text.find(".").is_none() && text.find("e").is_none() { to.push_str(".0") }
}

impl Check {
    // `(1, [2, 3])`.
    fn show_inputs(self, w: Whole, case: List[Input]) -> String {
        var text = "(".to_string()
        for (i, input) in case.iter().enumerate() {
            if i > 0 { text.push_str(", ") }
            let ty = self.params[checked i].0
            if input.is_list { text.push('[') }
            for (k, number) in input.numbers.iter().enumerate() {
                if k > 0 { text.push_str(", ") }
                show_number(ty, w.layouts.size(ty) * 8, number, &text)
            }
            if input.is_list { text.push(']') }
        }
        text.push(')')
        text
    }

    // One of the inputs for each parameter, by their numbers in `all`. Not if there is such a case.
    fn add_case(inout self, w: Whole, all: List[List[Input]], choice: List[usize], inout seen: Set[String]) {
        var case = List[Input].new()
        for (i, number) in choice.iter().enumerate() { case.push(all[checked i][checked number].clone()) }
        if seen.insert(self.show_inputs(w, case)) { self.cases.push(move case) }
    }

    fn make_cases(inout self, w: Whole) {
        var all = List[List[Input]].new()
        var combined = 1usize
        for (ty, is_list) in self.params.iter() {
            let made = inputs_for(ty, w.layouts.size(ty) * 8, is_list)
            if combined <= MOST_COMBINED { combined = combined.wrapping_mul(made.len()) }
            all.push(move made)
        }
        var seen: Set[String] = Set.new()
        if combined <= MOST_COMBINED {
            for number in 0..combined {
                // The last parameter changes first.
                var choice = List[usize].filled(all.len(), 0)
                var rest = number
                for i in 0..all.len() {
                    let at = all.len() - 1 - i
                    let count = all[checked at].len()
                    if count == 0 { continue }
                    choice[checked at] = rest % count
                    rest /= count
                }
                self.add_case(w, all, choice, &seen)
            }
            return
        }
        // Lists with the same length, and then each input with the usual ones of the others.
        var most = 0usize
        for of in all { if of.len() > most { most = of.len() } }
        var choice = List[usize].with_capacity(all.len())
        for k in 0..most {
            choice.clear()
            for of in all { choice.push(if of.is_empty() { 0 } else { k % of.len() }) }
            self.add_case(w, all, choice, &seen)
        }
        for i in 0..all.len() {
            for k in 0..all[checked i].len() {
                var choice = List[usize].new()
                for (j, of) in all.iter().enumerate() { choice.push(if j == i { k } else if self.params[checked j].1 && of.len() > 4 { 4 } else { 0 }) }
                self.add_case(w, all, choice, &seen)
            }
        }
    }

    // The cases of `@reference_case`.
    fn add_written(inout self, w: Whole, of: Reference) {
        var i = 0usize
        while i < of.cases.len() {
            var case = List[Input].new()
            for (ty, is_list) in self.params.iter() {
                var count = 1usize
                if is_list {
                    count = of.cases[checked i].to_usize()
                    i += 1
                }
                var numbers = List[u128].with_capacity(count)
                for k in i..i + count {
                    let item = w.item(of.cases[checked k])
                    numbers.push(if check_types.is_float(ty) { w.p.checked_program.heads.pool.float_bits(item).to_u128() } else { w.p.checked_program.heads.pool.int_bits(item) })
                }
                i += count
                case.push(Input(is_list: is_list, numbers: numbers))
            }
            self.cases.push(move case)
        }
    }
}

// The functions with `@test`, in the order of the source.
pub fn functions(w: Whole) -> List[u32] {
    var made = List[(RowId, u32)].new()
    for unit in 0..w.unit_count().wrapping_to_u32() {
        let u = w.unit(unit)
        let row = w.head(unit).row
        if u.body == NONE || u.inner != NONE || row == NO_ROW { continue }
        let module = w.p.checked_program.heads.decls.module(w.p.checked_program.heads.decls.rows[checked row])
        if module == STD || (module != ROOT && (!w.options.tests_all || w.p.checked_program.heads.decls.package(module) != 0)) { continue }
        if u.item & mir_types.INNER == 0 && w.p.checked_program.heads.has_attribute(w.s, row, names.TEST) { made.push((row, unit)) }
    }
    made.sort()
    var units = List[u32].new()
    for (_, unit) in made.iter() { units.push(unit) }
    units
}

pub fn find(w: Whole) -> List[Check] {
    var made = List[Check].with_capacity(w.p.checked_program.heads.references.len())
    for of in w.p.checked_program.heads.references {
        let (fast, plain) = (unit_of_row(w, of.fast), unit_of_row(w, of.plain))
        var params = List[(u32, bool)].with_capacity(w.unit(fast).params.to_usize())
        for i in 0..w.unit(fast).params { params.push(numbers_of(w, w.param(fast, i).0)) }
        var check = Check(fast: fast, plain: plain, fast_name: name_of(w, of.fast), plain_name: name_of(w, of.plain), tolerance: of.tolerance, params: params, cases: List.new())
        check.make_cases(w)
        check.add_written(w, of)
        made.push(move check)
    }
    made
}

fn name_of(w: Whole, row: RowId) -> String {
    w.all.name(w.p.checked_program.heads.decls.rows[checked row].name).to_string()
}

// With the module in front of it, if that is not the first one.
fn name_with_module(w: Whole, row: RowId) -> String {
    let module = w.p.checked_program.heads.decls.module(w.p.checked_program.heads.decls.rows[checked row])
    if module == ROOT { return name_of(w, row) }
    f"{w.s.module(module).name}.{name_of(w, row)}".to_string()
}

// The unit of a function that is not generic.
fn unit_of_row(w: Whole, row: RowId) -> u32 {
    for unit in 0..w.unit_count().wrapping_to_u32() {
        if w.head(unit).row == row && w.unit(unit).body != NONE && w.unit(unit).inner == NONE && w.unit(unit).item & mir_types.INNER == 0 { return unit }
    }
    NONE
}

// The start of the functions for a comparison. `%N` is its number, `%C` how many cases it has, `%B` the bytes of a result, `%I` the texts of the
// inputs, and `%0` to `%3` are texts.
comptime let RUN: Str = "define private i32 @refcase%N(i32 %case, i32 %side) #0 {
entry:
  %a = alloca [%B x i8], align 16
  %b = alloca [%B x i8], align 16
  %is.known = icmp ult i32 %case, %C
  br i1 %is.known, label %known, label %unknown
unknown:
  ret i32 1
known:
  %place = getelementptr ptr, ptr @c%I, i32 %case
  %inputs = load ptr, ptr %place, align 8
  %is.one = icmp ne i32 %side, 0
  br i1 %is.one, label %one, label %both
one:
  %is.inputs = icmp eq i32 %side, 3
  br i1 %is.inputs, label %show, label %single
show:
  call i32 (ptr, ...) @printf(ptr @ref.inputs, ptr %inputs)
  call void @__ks_flush_before_trap()
  ret i32 0
single:
  %is.plain = icmp eq i32 %side, 2
  call void @refcall%N(i32 %case, i1 %is.plain, ptr %a)
  call i32 (ptr, ...) @printf(ptr @ref.value)
  call void @refshow%N(ptr %a)
  call i32 (ptr, ...) @printf(ptr @line.end)
  call void @refdrop%N(ptr %a)
  call void @__ks_flush_before_trap()
  ret i32 0
both:
  call void @refcall%N(i32 %case, i1 0, ptr %a)
  call void @refcall%N(i32 %case, i1 1, ptr %b)
  %is.same = call i1 @refsame%N(ptr %a, ptr %b)
  br i1 %is.same, label %done, label %wrong
wrong:
  call i32 (ptr, ...) @printf(ptr @s%0, ptr %inputs)
  call void @refshow%N(ptr %a)
  call i32 (ptr, ...) @printf(ptr @s%1)
  call void @refshow%N(ptr %b)
  call i32 (ptr, ...) @printf(ptr @line.end)
  br label %done
done:
  %code = phi i32 [ 0, %both ], [ 2, %wrong ]
  call void @refdrop%N(ptr %a)
  call void @refdrop%N(ptr %b)
  call void @__ks_flush_before_trap()
  ret i32 %code
}

define private i32 @refall%N() #0 {
entry:
  br label %next
next:
  %i = phi i32 [ 0, %entry ], [ %after, %fine ]
  %is.more = icmp ult i32 %i, %C
  br i1 %is.more, label %run, label %done
run:
  %code = call i32 @refcase%N(i32 %i, i32 0)
  %is.wrong = icmp ne i32 %code, 0
  br i1 %is.wrong, label %wrong, label %fine
fine:
  %after = add i32 %i, 1
  br label %next
wrong:
  ret i32 2
done:
  call i32 (ptr, ...) @printf(ptr @s%2)
  ret i32 0
}

"

// `%E` is the type of the numbers, `%A` their alignment, `%P` how `printf` shows one, `%S` its type there, and `%T` how to get it.
comptime let RESULTS: Str = "define private i1 @refsame%N(ptr %p, ptr %q) #0 {
entry:
  %a.data = %D(ptr %p)
  %b.data = %D(ptr %q)
  %a.len = %L(ptr %p)
  %b.len = %L(ptr %q)
  %is.long = icmp eq i64 %a.len, %b.len
  br i1 %is.long, label %next, label %wrong
next:
  %i = phi i64 [ 0, %entry ], [ %after, %run ]
  %is.more = icmp ult i64 %i, %a.len
  br i1 %is.more, label %run, label %right
run:
  %a.at = getelementptr %E, ptr %a.data, i64 %i
  %b.at = getelementptr %E, ptr %b.data, i64 %i
  %a = load %E, ptr %a.at, align %A
  %b = load %E, ptr %b.at, align %A
%=  %after = add i64 %i, 1
  br i1 %same, label %next, label %wrong
right:
  ret i1 1
wrong:
  ret i1 0
}

define private void @refshow%N(ptr %p) #0 {
entry:
  %data = %D(ptr %p)
  %len = %L(ptr %p)
  br label %next
next:
  %i = phi i64 [ 0, %entry ], [ %after, %run ]
  %is.more = icmp ult i64 %i, %len
  br i1 %is.more, label %start, label %done
start:
  %is.first = icmp eq i64 %i, 0
  br i1 %is.first, label %run, label %comma
comma:
  call i32 (ptr, ...) @printf(ptr @ref.comma)
  br label %run
run:
  %at = getelementptr %E, ptr %data, i64 %i
  %a = load %E, ptr %at, align %A
%T  call i32 (ptr, ...) @printf(ptr @ref.%P, %S %shown)
  %after = add i64 %i, 1
  br label %next
done:
  ret void
}

"

comptime let TEXTS: Str = "@ref.inputs = private unnamed_addr constant [11 x i8] c\"INPUTS:%s\\0A\\00\", align 1
@ref.value = private unnamed_addr constant [7 x i8] c\"VALUE:\\00\", align 1
@ref.comma = private unnamed_addr constant [3 x i8] c\", \\00\", align 1
@ref.signed = private unnamed_addr constant [5 x i8] c\"%lld\\00\", align 1
@ref.unsigned = private unnamed_addr constant [5 x i8] c\"%llu\\00\", align 1
@ref.float = private unnamed_addr constant [6 x i8] c\"%.17g\\00\", align 1
@ref.all = private unnamed_addr constant [15 x i8] c\"--__ks-ref-all\\00\", align 1
@ref.case = private unnamed_addr constant [16 x i8] c\"--__ks-ref-case\\00\", align 1

define private i32 @refarg(i64 %number) #0 {
entry:
  %all = load ptr, ptr @__ks_argv, align 8
  %place = getelementptr ptr, ptr %all, i64 %number
  %arg = load ptr, ptr %place, align 8
  %made = call i32 @atoi(ptr %arg)
  ret i32 %made
}

define private i1 @refis(ptr %name, i32 %count) #0 {
entry:
  %args = load i32, ptr @__ks_argc, align 4
  %is.enough = icmp sge i32 %args, %count
  br i1 %is.enough, label %look, label %no
look:
  %all = load ptr, ptr @__ks_argv, align 8
  %place = getelementptr ptr, ptr %all, i64 1
  %arg = load ptr, ptr %place, align 8
  %order = call i32 @strcmp(ptr %arg, ptr %name)
  %is.it = icmp eq i32 %order, 0
  ret i1 %is.it
no:
  ret i1 0
}

"

impl Writer {
    // `__ks_main`, which gives the exit code, and the functions that it needs.
    pub fn write_tests(inout self, w: Whole, inout before: String) {
        var all = "define private i32 @__ks_main() #0 {\nentry:\n".to_string()
        if !w.checks.is_empty() {
            before.push_str(TEXTS)
            self.text.declare("declare i32 @strcmp(ptr, ptr)")
            self.text.declare("declare i32 @atoi(ptr)")
            all.push_str("  %is.all = call i1 @refis(ptr @ref.all, i32 3)\n  br i1 %is.all, label %all, label %next\nall:\n  %of = call i32 @refarg(i64 2)\n  switch i32 %of, label %none [")
            for i in 0..w.checks.len() { all.write_format(f" i32 {i}, label %all{i}") }
            all.push_str(" ]\nnone:\n  ret i32 1\n")
            for i in 0..w.checks.len() { all.write_format(f"all{i}:\n  %code{i} = call i32 @refall{i}()\n  ret i32 %code{i}\n") }
            all.push_str("next:\n  %is.case = call i1 @refis(ptr @ref.case, i32 5)\n  br i1 %is.case, label %case, label %tests\ncase:\n  %of.case = call i32 @refarg(i64 2)\n  %case.number = call i32 @refarg(i64 3)\n  %side = call i32 @refarg(i64 4)\n  switch i32 %of.case, label %none [")
            for i in 0..w.checks.len() { all.write_format(f" i32 {i}, label %case{i}") }
            all.push_str(" ]\n")
            for i in 0..w.checks.len() { all.write_format(f"case{i}:\n  %own{i} = call i32 @refcase{i}(i32 %case.number, i32 %side)\n  ret i32 %own{i}\n") }
            all.push_str("tests:\n")
        }
        for unit in w.tests {
            let name = name_with_module(w, w.head(unit).row)
            let function = self.named(w, unit)
            let line = self.text.text(f"test {name} ... ok\n".to_string().as_str())
            all.write_format(f"  store ptr @s{self.text.text(name.as_str())}, ptr @__ks_test_name, align 8\n  call void {function}()\n  call i32 (ptr, ...) @printf(ptr @s{line})\n")
        }
        let end = self.text.text(f"test result: ok. {w.tests.len()} passed; 0 failed\n".to_string().as_str())
        all.write_format(f"  call i32 (ptr, ...) @printf(ptr @s{end})\n  ret i32 0\n}}\n\n")
        for (i, of) in w.checks.iter().enumerate() { self.write_check(w, i, of) }
        self.text.out.push_str(all.as_str())
    }

    fn write_check(inout self, w: Whole, number: usize, of: Check) {
        let result = w.result(of.fast)
        self.call_with_inputs(w, number, of, result)
        self.start()
        self.unit = of.fast
        self.drop_at(w, result, emit_llvm_text.value(ValueKind.Param, 0))
        self.text.out.write_format(f"define private void @refdrop{number}(ptr %a0) #0 {{\nentry:\n{self.body}  ret void\n}}\n\n")

        let (fast, plain) = (of.fast_name.as_str(), of.plain_name.as_str())
        var inputs = f"[{of.cases.len()} x ptr] [".to_string()
        for (i, case) in of.cases.iter().enumerate() {
            let line = of.show_inputs(w, case)
            if i > 0 { inputs.push_str(", ") }
            inputs.write_format(f"ptr @s{self.text.text(line.as_str())}")
        }
        inputs.push(']')
        let table = self.text.constant(inputs.as_str())
        let wrong = self.text.text(f"FAIL @reference: {fast} vs {plain}\n  inputs: %s\n  {fast}: ".to_string().as_str())
        let middle = self.text.text(f"\n  {plain}: ".to_string().as_str())
        let count = of.cases.len()
        let right = self.text.text(f"test @reference {fast} vs {plain} ({count} cases) ... ok\n".to_string().as_str())
        let size = w.layouts.size(result)
        self.text.out.push_str(RUN.replaced("%N", f"{number}".to_string().as_str()).replaced("%C", f"{count}".to_string().as_str()).replaced("%B", f"{size}".to_string().as_str()).replaced("%I", f"{table}".to_string().as_str()).replaced("@s%0", f"@s{wrong}".to_string().as_str()).replaced("@s%1", f"@s{middle}".to_string().as_str()).replaced("@s%2", f"@s{right}".to_string().as_str()).as_str())
        self.write_results(w, number, of, result)
    }

    // The functions that compare results and print one.
    fn write_results(inout self, w: Whole, number: usize, of: Check, result: u32) {
        let (ty, is_list) = numbers_of(w, result)
        let word = self.text.word(w, ty)
        let bits = w.layouts.size(ty) * 8
        let is_float = check_types.is_float(ty)
        var same = "  %same = icmp eq %E %a, %b\n".to_string()
        if is_float {
            same = "  %a.nan = fcmp uno %E %a, %a\n  %b.nan = fcmp uno %E %b, %b\n  %both = and i1 %a.nan, %b.nan\n".to_string()
            match of.tolerance {
                Some(most) => {
                    let value = a_float(ty, bits_of(most).wrapping_to_u64())
                    same.write_format(f"  %is.equal = fcmp oeq %E %a, %b\n  %far = fsub %E %a, %b\n  %back = fneg %E %far\n  %is.below = fcmp olt %E %far, 0.0\n  %way = select i1 %is.below, %E %back, %E %far\n  %is.near = fcmp ole %E %way, {value}\n  %is.fine = or i1 %is.equal, %is.near\n")
                }
                None => same.write_format(f"  %a.bits = bitcast %E %a to i{bits}\n  %b.bits = bitcast %E %b to i{bits}\n  %is.fine = icmp eq i{bits} %a.bits, %b.bits\n"),
            }
            same.push_str("  %same = or i1 %both, %is.fine\n")
        }
        let (kind, given) = if is_float { ("float", "double") } else if check_types.is_signed(ty) { ("signed", "i64") } else { ("unsigned", "i64") }
        // A number with 128 bits is cut.
        let shown = if is_float { if bits == 32 { "  %shown = fpext float %a to double\n".to_string() } else { "  %shown = fadd double %a, -0.0\n".to_string() } } else if bits == 64 { "  %shown = add i64 %a, 0\n".to_string() } else {
            let how = if bits > 64 { "trunc" } else if check_types.is_signed(ty) { "sext" } else { "zext" }
            f"  %shown = {how} i{bits} %a to i64\n".to_string()
        }
        // Where the numbers are, and how many.
        if is_list {
            let (data, len) = (w.layouts.offset(w.p, result, 0), w.layouts.offset(w.p, result, 1))
            self.text.out.write_format(f"define private ptr @refdata{number}(ptr %p) #0 {{\n  %at = getelementptr i8, ptr %p, i64 {data}\n  %data = load ptr, ptr %at, align 8\n  ret ptr %data\n}}\n\ndefine private i64 @reflen{number}(ptr %p) #0 {{\n  %at = getelementptr i8, ptr %p, i64 {len}\n  %len = load i64, ptr %at, align 8\n  ret i64 %len\n}}\n\n")
        } else {
            self.text.out.write_format(f"define private ptr @refdata{number}(ptr %p) #0 {{\n  ret ptr %p\n}}\n\ndefine private i64 @reflen{number}(ptr %p) #0 {{\n  ret i64 1\n}}\n\n")
        }
        let made = RESULTS.replaced("%=", same.as_str()).replaced("%T", shown.as_str()).replaced("%D(", f"call ptr @refdata{number}(".to_string().as_str()).replaced("%L(", f"call i64 @reflen{number}(".to_string().as_str()).replaced("%E", f"{word}".to_string().as_str()).replaced("%A", f"{w.layouts.align(ty)}".to_string().as_str()).replaced("%P", kind).replaced("%S", given).replaced("%N", f"{number}".to_string().as_str())
        let (before, after) = if is_list { ("  call i32 (ptr, ...) @printf(ptr @ref.open)\n", "  call i32 (ptr, ...) @printf(ptr @ref.close)\n") } else { ("", "") }
        self.text.out.push_str(made.replaced("  %len = ", f"{before}  %len = ".to_string().as_str()).replaced("done:\n", f"done:\n{after}".to_string().as_str()).as_str())
        if is_list {
            self.text.declare_global("@ref.open = private unnamed_addr constant [2 x i8] c\"[\\00\", align 1")
            self.text.declare_global("@ref.close = private unnamed_addr constant [2 x i8] c\"]\\00\", align 1")
        }
    }

    // `refcallN(case, is plain, memory for the result)`: calls one of the two functions with the inputs of a case.
    fn call_with_inputs(inout self, w: Whole, number: usize, of: Check, result: u32) {
        self.start()
        let unit = of.fast
        self.unit = unit
        let (fast, plain) = (self.named(w, unit), self.named(w, of.plain))
        let gives_memory = w.head(unit).gives_memory
        let word = self.word_given(w, unit)
        let function = self.choose_value(emit_llvm_text.value(ValueKind.Param, 1), PTR, plain, fast)
        self.body.push_str("  switch i32 %a0, label %none [")
        for i in 0..of.cases.len() { self.body.write_format(f" i32 {i}, label %c{i}") }
        self.body.push_str(" ]\nnone:\n  ret void\n")
        for i in 0..of.cases.len() {
            self.body.write_format(f"c{i}:\n")
            var args = if gives_memory { "ptr %a2, ".to_string() } else { String.new() }
            for p in 0..w.unit(unit).params {
                let (ty, flags) = w.param(unit, p)
                let value = self.input(w, of.cases[i][checked p.to_usize()], ty, flags & (mir_types.IS_MOVE | mir_types.IS_VAR) != 0)
                let its = if w.p.has(ty, known.IS_AGGREGATE) { PTR } else { self.text.word(w, ty) }
                args.write_format(f"{its} {value}, ")
            }
            let inside = if args.is_empty() { "" } else { args.as_str()[checked ..args.byte_len() - 2] }
            let made = self.call(word, f"{function}".to_string().as_str(), inside)
            if !gives_memory { self.store_result(w, result, made, emit_llvm_text.value(ValueKind.Param, 2)) }
            self.body.push_str("  ret void\n")
        }
        self.text.out.write_format(f"define private void @refcall{number}(i32 %a0, i1 %a1, ptr %a2) nounwind #0 {{\nentry:\n{self.entry}  br label %start\nstart:\n{self.body}{self.tail}}}\n\n")
    }

    fn input(inout self, w: Whole, of: Input, ty: u32, is_moved: bool) -> Value {
        let (one, _) = numbers_of(w, ty)
        let (bits, its) = (w.layouts.size(one) * 8, self.text.word(w, one))
        if !of.is_list { return number_in(one, bits, of.numbers[checked 0]) }
        let count = of.numbers.len().wrapping_to_u32()
        var at = emit_llvm_text.NULL
        if count > 0 {
            var body = f"[{count} x {its}] [".to_string()
            for (i, number) in of.numbers.iter().enumerate() {
                if i > 0 { body.push_str(", ") }
                body.write_format(f"{its} {number_in(one, bits, number)}")
            }
            body.write_format(f"], align 64")
            at = emit_llvm_text.value(ValueKind.Constant, self.text.constant(body.as_str()))
            if is_moved {
                // The function frees it.
                let size = count * bits / 8
                let from = at
                let place = self.text.text("a case of `@reference`")
                let alloc = self.named(w, w.own(names.MEMORY_ALLOC))
                at = self.call(PTR, f"{alloc}".to_string().as_str(), f"i64 {size}, i64 {if size.to_i64() >= LARGE { 64u32 } else { 16 }}, ptr @s{place}".to_string().as_str())
                self.body.write_format(f"  call void @llvm.memcpy.p0.p0.i64(ptr {at}, ptr {from}, i64 {size}, i1 false)\n")
            }
        }
        if !w.p.has(ty, known.IS_AGGREGATE) { return self.view(at, emit_llvm_text.count(count)) }
        let list = self.memory(w, ty)
        for (field, word, value) in [(0u32, PTR, at), (1, I64, emit_llvm_text.count(count)), (2, I64, emit_llvm_text.count(count))][..] {
            let place = self.behind(list, w.layouts.offset(w.p, ty, field))
            self.store(word, value, place, 8)
        }
        list
    }
}

fn number_in(ty: u32, bits: u32, number: u128) -> Value {
    if check_types.is_float(ty) { a_float(ty, number.wrapping_to_u64()) } else { emit_llvm_text.from_bits(number, bits) }
}
