// The functions `__name` that only std can call, and only the compiler knows: raw memory, atomics and the like.

use base.names
use base.names.Names
use check
use check.abilities.Answer
use check.calls.Callee
use check.calls.Mark
use check.calls.Named
use check.Checker
use check.heads.Fail
use check.heads.Heads
use check.heads.Sources
use check.hir.Op
use check.methods.Written
use check.types
use check.types.Kind
use parse.files.File
use parse.tree.NodeKind
use parse.tree.NONE

// The name, and a letter for the result and for each parameter; `T` is the type argument:
//
//     n  `()`     b  `bool`    c  `u8`      w  `u32`     u  `u64`     i  `i32`          z  `usize`    s  `Str`
//     t  `T`      m  `move T`  p  `Ptr[T]`  y  `Ptr[u8]`  v  `Slice[T]`  V  `SliceMut[T]`  a  `Array[u32, 8]`
//     x  `(bool, T)`           d  a place with a `T`       l  what an iterator over `T` gives
comptime let RAW: Array[(Str, Str), 114] = [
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
    ("__sort_dispatch_enabled", "b"), ("__alloc_count", "z"), ("__dealloc_count", "z"), ("__bit_and_u64", "uuu"), ("__bit_or_u64", "uuu"),
    ("__bit_xor_u64", "uuu"), ("__bit_shl_u64", "uuu"), ("__bit_shr_u64", "uuu"), ("__wrapping_mul_u64", "uuu"),
    ("__wrapping_add_u64", "uuu"), ("__folded_mul_u64", "uuu"), ("__bit_and_u8", "ccc"), ("__bit_or_u8", "ccc"), ("__bit_shl_u8", "ccc"),
    ("__bit_shr_u8", "ccc"), ("__bit_and_bool", "bbb"), ("__bit_or_bool", "bbb"), ("__bool_to_u8", "cb"), ("__ctz_u32", "ww"),
    ("__ctz_u64", "uu"), ("__clz_u64", "uu"), ("__popcnt_u32", "ww"), ("__simd_match_u8x16", "wyc"), ("__simd_has_avx2", "b"),
    ("__simd_load_u32x8", "az"), ("__simd_store_u32x8", "nza"), ("__simd_permute_u32x8", "aaa"), ("__abort", "ns"), ("__hash_seed", "u"),
    ("__io_argc", "z"), ("__io_argv_at", "sz"), ("__io_stdin_buf", "z"), ("__io_write_stderr_bytes", "nzz"), ("__thread_join", "nz"),
    ("__thread_yield", "n"), ("__thread_blocks", "n"), ("__spin_hint", "n"), ("__mutex_lock", "nz"), ("__mutex_trylock", "bz"),
    ("__mutex_unlock", "nz"), ("__futex_wait", "nzw"), ("__futex_wake_one", "nz"), ("__futex_wake_all", "nz"), ("__rwlock_new", "z"),
    ("__rwlock_read", "nz"), ("__rwlock_write", "nz"), ("__rwlock_unlock_read", "nz"), ("__rwlock_unlock_write", "nz"),
    ("__rwlock_free", "nz"), ("__sync_addr_of", "zt"), ("__atomic_fence", "ni"), ("__atomic_load", "tzi"), ("__atomic_store", "nzti"),
    ("__atomic_swap", "tzti"), ("__atomic_fetch_add", "tzti"), ("__atomic_fetch_sub", "tzti"), ("__atomic_cmpxchg", "xzttii"),
    ("__task_park", "n"), ("__task_current", "z"), ("__cancels", "b"), ("__uses_cancel", "n"), ("__task_run", "bzzz"),
    ("__call_c", "izzzzzzzzz"), ("__sched_state", "z"),
]

// Only `__ty_sort_kind` has it.
comptime let SORT_KIND: Str = "i"
// The types that sorts of std are made for, in the order of their numbers from 1 on.
comptime let SORTED: Array[u32, 11] = [types.BOOL, types.U8, types.I8, types.U16, types.I16, types.U32, types.I32, types.U64, types.I64, types.F32, types.F64]

fn sort_kind(ty: u32) -> u32 {
    let of = if ty == types.USIZE { types.U64 } else if ty == types.ISIZE { types.I64 } else { ty }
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
        let callee = Callee(name: named.name, row: NONE, at: None, count: (base - types).wrapping_to_u32() - 1, only: moves, types: types.wrapping_to_u32(), skip: 0, closure: NONE)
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
        if signature == "ns" { return names.ABORT }
        if signature == "tpz" { return names.PTR_READ_AT }
        if signature == "ppz" || signature == "dpz" { return names.PTR_OFFSET_USIZE }
        if signature == "lpz" { return if h.pool.item(result).kind == Kind.LetPlace { names.PTR_OFFSET_USIZE } else { names.PTR_READ_AT } }
        name
    }
}

// The methods of raw pointers. What is wrong with one is not said yet.
impl Checker {
    // `Ptr[T].null()` and `Ptr[T].from_addr(n)`
    pub fn ptr_function(inout self, inout h: Heads, s: Sources, f: File, c: Written, named: Named) -> Result[u32, Fail] {
        if named.count != 1 || c.types > 0 { return Err(Fail.Open) }
        let of = h.argument(s, f, self.place(), f.tree.number(self.part, named.from))?
        let ty = h.pool.of_type(Kind.Ptr, of)
        if c.name == names.NULL && c.count == 0 { return Ok(self.ptr_call(&h, f, c, [of][..], NONE, NONE, ty)) }
        if c.name != names.FROM_ADDR { return Err(Fail.Open) }
        let addr = self.ptr_arg(&h, s, f, c, types.USIZE)?
        Ok(self.ptr_call(&h, f, c, [of][..], addr, NONE, ty))
    }

    pub fn ptr_method(inout self, inout h: Heads, s: Sources, f: File, c: Written, base: u32) -> Result[u32, Fail] {
        let of = h.pool.item(self.ty(base)).a
        if c.name == names.CAST {
            if c.types != 1 || c.count > 0 { return Err(Fail.Open) }
            let to = h.argument(s, f, self.place(), f.tree.number(self.part, c.types_from))?
            let ty = h.pool.of_type(Kind.Ptr, to)
            return Ok(self.ptr_call(&h, f, c, [of, to][..], base, NONE, ty))
        }
        if c.types > 0 { return Err(Fail.Open) }
        if (c.name == names.IS_NULL || c.name == names.ADDR) && c.count == 0 {
            return Ok(self.ptr_call(&h, f, c, [of][..], base, NONE, if c.name == names.ADDR { types.USIZE } else { types.BOOL }))
        }
        if self.flags & check.IN_UNSAFE == 0 { return Err(Fail.Open) }
        if c.name == names.READ && c.count == 0 { return Ok(self.ptr_call(&h, f, c, [of][..], base, NONE, of)) }
        if c.name != names.WRITE && c.name != names.OFFSET { return Err(Fail.Open) }
        let arg = self.ptr_arg(&h, s, f, c, if c.name == names.WRITE { of } else { types.ISIZE })?
        Ok(self.ptr_call(&h, f, c, [of][..], base, arg, if c.name == names.WRITE { types.UNIT } else { self.ty(base) }))
    }

    fn ptr_arg(inout self, inout h: Heads, s: Sources, f: File, c: Written, ty: u32) -> Result[u32, Fail] {
        if c.count != 1 { return Err(Fail.Open) }
        let given = self.given(f, f.tree.number(self.part, c.from))
        if c.name == names.WRITE {
            if given.mark != Mark.Move && self.is_of_local(f, given.value) && h.is_copy(s, ty) != Answer.Yes { return Err(Fail.Open) }
            return self.arg(&h, s, f, given, NodeKind.MoveParam, ty, NONE)
        }
        let made = self.expr(&h, s, f, given.value, ty)?
        if self.ty(made) != ty || given.mark == Mark.Inout { return Err(Fail.Open) }
        self.consume(&h, s, made)
    }

    fn ptr_call(inout self, inout h: Heads, f: File, c: Written, args: Slice[u32], first: u32, second: u32, ty: u32) -> u32 {
        h.pool.start()
        for arg in args { h.pool.push(arg) }
        let list = h.pool.end(Kind.Tuple, 0)
        let base = self.waiting.len()
        if first != NONE { self.waiting.push(first) }
        if second != NONE { self.waiting.push(second) }
        let start = self.push_extra(list)
        let _ = self.end_list(base)
        self.add(Op.CallBuiltin, c.name, start, ty, self.node(f, c.id))
    }
}

fn raw_type(inout h: Heads, s: Sources, letter: char, of: u32) -> Result[u32, Fail] {
    let fixed = match letter {
        'n' => types.UNIT,
        'b' => types.BOOL,
        'c' => types.U8,
        'w' => types.U32,
        'u' => types.U64,
        'i' => types.I32,
        'z' => types.USIZE,
        's' => types.STR,
        'y' => h.pool.of_type(Kind.Ptr, types.U8),
        'a' => h.pool.sized(Kind.Array, types.U32, h.pool.int(types.USIZE, 8u128)),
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
            h.pool.push(types.BOOL)
            h.pool.push(of)
            h.pool.end(Kind.Tuple, 0)
        }
        _ => of,
    })
}
