// The functions `__name` that only std can call, and only the compiler knows: raw memory, atomics and the like.

use base.errors.Code
use base.ids.NO_ROW
use base.names
use base.names.Names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.body.check_calls.Callee
use check.body.check_calls.Mark
use check.body.check_calls.Named
use check.body.check_bodies.Checker
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir.Op
use check.body.methods.Written
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree.Node
use parse.tree.NONE

// The name, and a letter for the result and for each parameter; `T` is the type argument:
//
//     n  `()`     b  `bool`    c  `u8`      w  `u32`     u  `u64`     i  `i32`          z  `usize`    s  `Str`
//     t  `T`      m  `move T`  p  `Ptr[T]`  y  `Ptr[u8]`  v  `Slice[T]`  V  `SliceMut[T]`  a  `Array[u32, 8]`
//     N  `()` of the one that never returns
//     x  `(bool, T)`           d  a place with a `T`       l  what an iterator over `T` gives
comptime let RAW: Array[(Str, Str), 106] = [
    ("__mem_alloc", "zz"), ("__mem_realloc", "zzzz"), ("__mem_dealloc", "nzz"), ("__mem_read", "tzz"), ("__mem_write", "nzzm"),
    ("__mem_drop_in_place", "nzz"), ("__mem_forget", "nm"), ("__mem_copy_nonoverlapping", "nzzz"), ("__mem_copy", "nzzz"),
    ("__mem_zero", "nzz"), ("__mem_size_of", "z"), ("__mem_align_of", "z"), ("__mem_alloc_raw", "yzz"), ("__mem_dealloc_raw", "nyzz"),
    ("__mem_read_u64_unaligned", "uzz"), ("__ptr_alloc", "pz"), ("__ptr_alloc_zeroed", "pz"), ("__ptr_realloc", "ppzz"),
    ("__ptr_dealloc", "npz"), ("__ptr_read", "tpz"), ("__ptr_read_unaligned", "tyz"), ("__ptr_write", "npzm"),
    ("__ptr_drop_in_place", "npz"), ("__ptr_copy_nonoverlapping", "nppz"), ("__ptr_copy", "nppz"), ("__ptr_offset", "ppz"),
    ("__ptr_prefetch", "npz"), ("__place_at", "dpz"), ("__lend", "lpz"), ("__str_raw_ptr", "ys"), ("__str_from_raw", "syz"),
    ("__str_ptr", "zs"), ("__str_len", "zs"), ("__str_from_parts", "szz"), ("__slice_from_raw", "vpz"), ("__slice_mut_from_raw", "Vpz"),
    ("__slice_raw_ptr", "pv"), ("__slice_mut_raw_ptr", "pV"), ("__slice_from_parts", "vzz"), ("__slice_mut_from_parts", "Vzz"),
    ("__slice_ptr", "zv"), ("__slice_len", "zv"), ("__slice_mut_ptr", "zV"), ("__slice_mut_len", "zV"), ("__ty_is_copy", "b"),
    ("__copies_bits", "b"), ("__is_zero_bits", "bt"), ("__ty_is_interior", "b"), ("__ty_sort_kind", "i"), ("__sort_key_encode", "ut"),
    ("__sort_dispatch_enabled", "b"), ("__alloc_count", "z"), ("__count_alloc", "n"), ("__count_dealloc", "n"), ("__out_of_memory", "nz"), ("__dealloc_count", "z"), ("__bit_and_u64", "uuu"), ("__bit_or_u64", "uuu"),
    ("__bit_xor_u64", "uuu"), ("__bit_shl_u64", "uuu"), ("__bit_shr_u64", "uuu"), ("__wrapping_mul_u64", "uuu"),
    ("__wrapping_add_u64", "uuu"), ("__folded_mul_u64", "uuu"), ("__bit_and_u8", "ccc"), ("__bit_or_u8", "ccc"), ("__bit_shl_u8", "ccc"),
    ("__bit_shr_u8", "ccc"), ("__bit_and_bool", "bbb"), ("__bit_or_bool", "bbb"), ("__bool_to_u8", "cb"), ("__ctz_u32", "ww"),
    ("__ctz_u64", "uu"), ("__clz_u64", "uu"), ("__popcnt_u32", "ww"), ("__simd_match_u8x16", "wyc"), ("__simd_has_avx2", "b"),
    ("__simd_load_u32x8", "az"), ("__simd_store_u32x8", "nza"), ("__simd_permute_u32x8", "aaa"), ("__abort", "Ns"), ("__hash_seed", "u"),
    ("__io_argc", "z"), ("__io_argv_at", "sz"), ("__io_stdin_buf", "z"), ("__io_stdout", "y"), ("__thread_join", "nz"),
    ("__thread_yield", "n"), ("__thread_blocks", "n"), ("__spin_hint", "n"),
    ("__sync_addr_of", "zt"), ("__atomic_fence", "ni"), ("__atomic_load", "tzi"), ("__atomic_store", "nzti"),
    ("__atomic_swap", "tzti"), ("__atomic_fetch_add", "tzti"), ("__atomic_fetch_sub", "tzti"), ("__atomic_cmpxchg", "xzttii"),
    ("__task_park", "n"), ("__task_current", "z"), ("__cancels", "b"), ("__uses_cancel", "n"), ("__task_run", "bzzz"),
    ("__call_c", "izzzzzzzzz"), ("__call_c_12", "zzzzzzzzzzzzzz"), ("__sched_state", "z"),
]

// What a call of one of them does beside giving a value.
@derive(Copy, Eq)
pub enum Effect {
    // It reads memory at most.
    Reads,
    // Something else, but it runs no code of the program.
    Acts,
    // It runs what drops a value of the type.
    Drops,
    // It runs what a thread or a task is there for.
    Runs,
    Waits,
}

comptime let READING: Array[Str, 60] = [
    "__mem_read", "__mem_size_of", "__mem_align_of", "__mem_read_u64_unaligned", "__ptr_read", "__ptr_read_unaligned", "__ptr_offset", "__ptr_prefetch",
    "__place_at", "__lend", "__str_raw_ptr", "__str_from_raw", "__str_ptr", "__str_len", "__str_from_parts", "__slice_from_raw", "__slice_mut_from_raw",
    "__slice_raw_ptr", "__slice_mut_raw_ptr", "__slice_from_parts", "__slice_mut_from_parts", "__slice_ptr", "__slice_len", "__slice_mut_ptr", "__slice_mut_len",
    "__ty_is_copy", "__copies_bits", "__is_zero_bits", "__ty_is_interior", "__ty_sort_kind", "__sort_key_encode", "__sort_dispatch_enabled", "__bit_and_u64",
    "__bit_or_u64", "__bit_xor_u64", "__bit_shl_u64", "__bit_shr_u64", "__wrapping_mul_u64", "__wrapping_add_u64", "__folded_mul_u64", "__bit_and_u8",
    "__bit_or_u8", "__bit_shl_u8", "__bit_shr_u8", "__bit_and_bool", "__bit_or_bool", "__bool_to_u8", "__ctz_u32", "__ctz_u64", "__clz_u64", "__popcnt_u32",
    "__simd_match_u8x16", "__simd_has_avx2", "__simd_load_u32x8", "__simd_permute_u32x8", "__abort", "__sync_addr_of", "__cancels", "__uses_cancel", "__mem_forget",
]

// Of the one at this place in `RAW`.
pub fn effect(at: u32) -> Effect {
    let name = RAW[checked at.to_usize()].0
    if name == "__ptr_drop_in_place" || name == "__mem_drop_in_place" { return Effect.Drops }
    if name == "__task_run" || name == "__call_c" || name == "__call_c_12" { return Effect.Runs }
    if name == "__task_park" { return Effect.Waits }
    if READING[..].contains(name) { Effect.Reads } else { Effect.Acts }
}

// Only `__ty_sort_kind` has it.
comptime let SORT_KIND: Str = "i"
// The types that sorts of std are made for, in the order of their numbers from 1 on.
comptime let SORTED: Array[u32, 11] = [check_types.BOOL, check_types.U8, check_types.I8, check_types.U16, check_types.I16, check_types.U32, check_types.I32, check_types.U64, check_types.I64, check_types.F32, check_types.F64]

pub fn sort_kind(ty: u32) -> u32 {
    let of = if ty == check_types.USIZE { check_types.U64 } else if ty == check_types.ISIZE { check_types.I64 } else { ty }
    for (i, one) in SORTED[..].iter().enumerate() { if one == of { return i.wrapping_to_u32() + 1 } }
    0
}

// The place in `RAW` by name.
pub fn table(all: Names) -> Map[u32, u32] {
    var found = Map[u32, u32].new()
    for id in 1..all.len().wrapping_to_u32() {
        let name = all.name(id)
        if !name.starts_with("__") { continue }
        for (i, one) in RAW[..].iter().enumerate() { if one.0 == name { let _ = found.insert(id, i.wrapping_to_u32()) } }
    }
    found
}

// Those that can run at compile time, with their operators.
comptime let OPERATORS: Array[(Str, Op), 11] = [
    ("__bit_and_u64", Op.BitAnd), ("__bit_or_u64", Op.BitOr), ("__bit_xor_u64", Op.BitXor), ("__bit_shl_u64", Op.Shl), ("__bit_shr_u64", Op.Shr),
    ("__wrapping_mul_u64", Op.Mul), ("__wrapping_add_u64", Op.Add), ("__bit_and_u8", Op.BitAnd), ("__bit_or_u8", Op.BitOr),
    ("__bit_shl_u8", Op.Shl), ("__bit_shr_u8", Op.Shr),
]

impl Heads {
    // Whether it is `__ty_sort_kind`, whose result is known.
    pub fn is_sort_kind(self, name: u32) -> bool {
        match self.tables.raws.get(name) {
            Some(at) => RAW[checked at.to_usize()].1 == SORT_KIND,
            None => false,
        }
    }

    // The operator that a function is, if it is one of `OPERATORS`.
    pub fn bit_operator(self, name: u32) -> Option[Op] {
        let at = self.tables.raws.get(name)?
        for (known, op) in OPERATORS[..].iter() { if known == RAW[checked at.to_usize()].0 { return Some(op) } }
        None
    }
}

impl Checker {
    // A call of one of them, or `Fail.Open` if there is no such function.
    pub fn raw_call(inout self, inout h: Heads, s: Sources, f: File, id: u32, named: Named, from: u32, count: u32) -> Result[u32, Fail] {
        let at = match h.tables.raws.get(named.name) {
            Some(at) => at.to_usize(),
            None => return Err(Fail.Open),
        }
        if named.count > 1 { return Err(Fail.Open) }
        let signature = RAW[checked at].1
        var of = NONE
        if named.count == 1 { of = h.argument(s, f, self.place(), f.tree.number(self.part, named.from))? }
        let types = self.waiting.len()
        var moves = NONE
        for (i, letter) in signature.chars().enumerate() {
            if letter == 'm' { moves = i.wrapping_to_u32() - 1 }
            let ty = raw_type(&h, s, letter, of)?
            self.waiting.push(ty)
        }
        let result = self.waiting[checked types]
        let node = self.node(f, id)
        let base = self.waiting.len()
        let callee = Callee(name: named.name, row: NO_ROW, at: None, count: (base - types).wrapping_to_u32() - 1, only: moves, types: types.wrapping_to_u32(), skip: 0, closure: NONE)
        self.args(&h, s, f, node, callee, from, count, NONE)?
        h.pool.start()
        if of != NONE { h.pool.push(of) }
        let list = h.pool.end(Kind.Tuple, 0)
        let start = self.push_extra(list)
        let _ = self.end_list(base)
        // What it returns, for a condition that depends on it.
        if signature == SORT_KIND { self.body.extra.push(sort_kind(of)) }
        self.waiting.truncate(types)
        Ok(self.add(Op.CallBuiltin, self.raw_name(h, named.name, signature, result), start, result, node))
    }

    // Some of them are one function for the rest of the compiler.
    fn raw_name(self, h: Heads, name: u32, signature: Str, result: u32) -> u32 {
        if signature == "Ns" { return names.ABORT }
        if signature == "tpz" { return names.PTR_READ_AT }
        if signature == "ppz" || signature == "dpz" { return names.PTR_OFFSET_USIZE }
        // A body for many instances is for those whose type is not `Copy`: see `instances.ks`.
        if signature == "lpz" { return if h.pool.item(result).kind == Kind.LetPlace || h.pool.item(result).kind == Kind.Lent { names.PTR_OFFSET_USIZE } else { names.PTR_READ_AT } }
        name
    }
}

// The places in `TEXTS`, for the `number` of a `Wrong.Pointer`.
comptime let NULL_ARGS: u32 = 0
comptime let NO_FUNCTION: u32 = 1
comptime let NO_ARGS: u32 = 2
comptime let CAST_ARGS: u32 = 3
comptime let CAST_TYPE: u32 = 4
comptime let NOT_SAFE: u32 = 5
comptime let NO_METHOD: u32 = 6
pub comptime let NOT_FOR_PROGRAMS: u32 = 7

// `%n` is the name of the method, and `%t` the type of the pointer.
pub comptime let TEXTS: Array[(Code, Str, Str), 8] = [
    (Code.E0006, "`Ptr[T].null()` takes no arguments", ""),
    (Code.E0004, "unknown method `%n` on `Ptr` (expected `null` or `from_addr`)", "check the name, receiver type, or `use` imports"),
    (Code.E0006, "`%n()` takes no arguments", ""),
    (Code.E0006, "`cast[U]()` takes no value arguments", ""),
    (Code.E0006, "`cast[U]()` expects 1 type argument", ""),
    (Code.E0031, "unsafe operation: raw pointer `.%n()` requires an `unsafe` block or `unsafe fn`", "wrap the call or raw pointer operation in an `unsafe { ... }` block or mark the enclosing function `unsafe fn`"),
    (Code.E0004, "unknown method `%n` on `%t`", "check the name, receiver type, or `use` imports"),
    (Code.E0025, "compiler intrinsic `%n` is internal to the standard library prelude and cannot be called from user code", "let scope exit call `Drop.drop` automatically; do not call internal intrinsics from user code"),
]

// The methods of raw pointers.
impl Checker {
    pub fn pointer_error(inout self, number: u32, at: Node, name: u32, ty: u32) -> Fail {
        var e = BodyError.new(Wrong.Pointer, at.first, at.last)
        e.number = number
        e.name = name
        e.ty = ty
        self.fail(e)
    }

    // `Ptr[T].null()` and `Ptr[T].from_addr(n)`
    pub fn ptr_function(inout self, inout h: Heads, s: Sources, f: File, c: Written, named: Named) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        if named.count != 1 { return Err(self.wrong_name(Wrong.AppliedName, self.node(f, node.a), named.name)) }
        let of = h.argument(s, f, self.place(), f.tree.number(self.part, named.from))?
        let ty = h.pool.of_type(Kind.Ptr, of)
        if c.name != names.NULL && c.name != names.FROM_ADDR { return Err(self.pointer_error(NO_FUNCTION, node, c.name, check_types.ERROR)) }
        if c.name == names.NULL && c.count > 0 { return Err(self.pointer_error(NULL_ARGS, node, c.name, check_types.ERROR)) }
        let made = if c.name == names.NULL { self.ptr_call(&h, f, c, [of][..], NONE, ty) } else { self.ptr_with(&h, s, f, c, of, NONE, check_types.USIZE, ty)? }
        if c.types > 0 { Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) } else { Ok(made) }
    }

    pub fn ptr_method(inout self, inout h: Heads, s: Sources, f: File, c: Written, base: u32) -> Result[u32, Fail] {
        let node = self.node(f, c.id)
        let of = h.pool.item(self.ty(base)).a
        if c.name == names.CAST {
            if c.count > 0 { return Err(self.pointer_error(CAST_ARGS, node, c.name, check_types.ERROR)) }
            if c.types != 1 { return Err(self.pointer_error(CAST_TYPE, node, c.name, check_types.ERROR)) }
            let to = h.argument(s, f, self.place(), f.tree.number(self.part, c.types_from))?
            let ty = h.pool.of_type(Kind.Ptr, to)
            return Ok(self.ptr_call(&h, f, c, [of, to][..], base, ty))
        }
        let is_safe = c.name == names.IS_NULL || c.name == names.ADDR
        if !is_safe && c.name != names.READ && c.name != names.WRITE && c.name != names.OFFSET { return Err(self.pointer_error(NO_METHOD, node, c.name, self.ty(base))) }
        if !is_safe && self.flags & check_bodies.IN_UNSAFE == 0 { return Err(self.pointer_error(NOT_SAFE, node, c.name, check_types.ERROR)) }
        let made = if c.name == names.WRITE {
            self.ptr_with(&h, s, f, c, of, base, of, check_types.UNIT)?
        } else if c.name == names.OFFSET {
            self.ptr_with(&h, s, f, c, of, base, check_types.ISIZE, self.ty(base))?
        } else {
            if c.count > 0 { return Err(self.pointer_error(NO_ARGS, node, c.name, check_types.ERROR)) }
            self.ptr_call(&h, f, c, [of][..], base, if c.name == names.READ { of } else if c.name == names.ADDR { check_types.USIZE } else { check_types.BOOL })
        }
        if c.types > 0 { Err(self.wrong_name(Wrong.NoTypeArgs, node, c.name)) } else { Ok(made) }
    }

    // One with an argument of the type `param` behind the pointer `first`, if that is not `NONE`. `write` takes it.
    fn ptr_with(inout self, inout h: Heads, s: Sources, f: File, c: Written, of: u32, first: u32, param: u32, ty: u32) -> Result[u32, Fail] {
        // As for any `move` parameter, but a value that is copied needs no `move`.
        let is_moved = c.count > 0 && self.given(f, f.tree.number(self.part, c.from)).mark == Mark.Move
        let takes = c.name == names.WRITE && (is_moved || h.is_copy(s, param) != Answer.Yes)
        let types = self.waiting.len()
        self.waiting.push(ty)
        self.waiting.push(param)
        let base = self.waiting.len()
        if first != NONE { self.waiting.push(first) }
        let callee = Callee(name: c.name, row: NO_ROW, at: None, count: 1, only: if takes { 0 } else { NONE }, types: types.wrapping_to_u32(), skip: 0, closure: NONE)
        self.args(&h, s, f, self.node(f, c.id), callee, c.from, c.count, NONE)?
        let made = self.ptr_node(&h, f, c, [of][..], base, ty)
        self.waiting.truncate(types)
        Ok(made)
    }

    fn ptr_call(inout self, inout h: Heads, f: File, c: Written, of: Slice[u32], first: u32, ty: u32) -> u32 {
        let base = self.waiting.len()
        if first != NONE { self.waiting.push(first) }
        self.ptr_node(&h, f, c, of, base, ty)
    }

    // With the arguments that wait from `base` on.
    fn ptr_node(inout self, inout h: Heads, f: File, c: Written, of: Slice[u32], base: usize, ty: u32) -> u32 {
        h.pool.start()
        for one in of { h.pool.push(one) }
        let list = h.pool.end(Kind.Tuple, 0)
        let start = self.push_extra(list)
        let _ = self.end_list(base)
        self.add(Op.CallBuiltin, c.name, start, ty, self.node(f, c.id))
    }
}

// The type that a letter of `RAW` stands for.
fn raw_type(inout h: Heads, s: Sources, letter: char, of: u32) -> Result[u32, Fail] {
    let fixed = match letter {
        'n' => check_types.UNIT,
        'N' => check_types.UNIT,
        'b' => check_types.BOOL,
        'c' => check_types.U8,
        'w' => check_types.U32,
        'u' => check_types.U64,
        'i' => check_types.I32,
        'z' => check_types.USIZE,
        's' => check_types.STR,
        'y' => h.pool.of_type(Kind.Ptr, check_types.U8),
        'a' => h.pool.sized(Kind.Array, check_types.U32, h.pool.int(check_types.USIZE, 8u128)),
        _ => NONE,
    }
    if fixed != NONE { return Ok(fixed) }
    if of == NONE { return Err(Fail.Open) }
    Ok(match letter {
        'p' => h.pool.of_type(Kind.Ptr, of),
        'v' => h.pool.of_type(Kind.Slice, of),
        'V' => h.pool.of_type(Kind.SliceMut, of),
        'd' => h.pool.of_type(Kind.InoutPlace, of),
        'l' => h.lent(s, of)?,
        'x' => {
            h.pool.start()
            h.pool.push(check_types.BOOL)
            h.pool.push(of)
            h.pool.end(Kind.Tuple, 0)
        }
        _ => of,
    })
}
