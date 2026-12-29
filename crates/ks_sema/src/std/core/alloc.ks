// The memory of lists, boxes, closures and threads, from `malloc` of C. For the raw functions like `__ptr_alloc`, the compiler calls `__alloc`,
// `__alloc_zeroed`, `__realloc` and `__dealloc`, which get the numbers of bytes: the size of a block is not stored.
//
// `malloc` aligns to 16. With more, the block is larger, and what `free` needs is right in front of the aligned address. Elements that need 4096
// bytes or more start at a multiple of 64: see `__align_for`.

extern "C" fn malloc(size: usize) -> *u8
extern "C" fn calloc(count: usize, size: usize) -> *u8
extern "C" fn realloc(at: *u8, size: usize) -> *u8
extern "C" fn free(at: *u8)

/// For 0 bytes, an address that nothing may read.
fn __alloc(bytes: usize, align: usize) -> *u8 {
    if bytes == 0usize {
        return Ptr[u8].from_addr(align)
    }
    __count_alloc()
    if align > 16usize {
        return __alloc_aligned(bytes, align)
    }
    let at = unsafe { malloc(bytes) }
    if at.is_null() {
        __out_of_memory(bytes)
    }
    at
}

/// Large blocks come from the system, where they are 0 already.
fn __alloc_zeroed(bytes: usize, align: usize) -> *u8 {
    if bytes >= 65536usize {
        __count_alloc()
        return __alloc_zeroed_aligned(bytes, align)
    }
    let at = __alloc(bytes, align)
    __mem_zero[u8](at.addr(), bytes)
    at
}

fn __dealloc(at: *u8, bytes: usize, align: usize) {
    if bytes == 0usize || at.is_null() {
        return
    }
    __count_dealloc()
    if align > 16usize {
        __dealloc_aligned(at)
    } else {
        unsafe { free(at) }
    }
}

/// `align` is that of the elements.
fn __realloc(at: *u8, old: usize, new: usize, align: usize) -> *u8 {
    if old == 0usize {
        return __alloc(new, __align_for(new, align))
    }
    if new == 0usize {
        __dealloc(at, old, __align_for(old, align))
        return Ptr[u8].from_addr(align)
    }
    if align > 16usize || (if old > new { old } else { new }) >= 4096usize {
        return __realloc_aligned(at, old, new, align)
    }
    let made = unsafe { realloc(at, new) }
    if made.is_null() {
        __out_of_memory(new)
    }
    made
}

/// The compiler has the same rule.
fn __align_for(bytes: usize, align: usize) -> usize { if bytes >= 4096usize && align < 64usize { 64usize } else { align } }

@noinline
fn __alloc_aligned(bytes: usize, align: usize) -> *u8 {
    let raw = unsafe { malloc(bytes + align + 8usize) }
    if raw.is_null() {
        __out_of_memory(bytes)
    }
    __aligned(raw, align)
}

@noinline
fn __alloc_zeroed_aligned(bytes: usize, align: usize) -> *u8 {
    let raw = unsafe { calloc(bytes + (if align > 16usize { align + 8usize } else { 0usize }), 1usize) }
    if raw.is_null() {
        __out_of_memory(bytes)
    }
    if align > 16usize { __aligned(raw, align) } else { raw }
}

/// The first multiple of `align` in the block with 8 bytes in front of it, which get the address of the block.
fn __aligned(raw: *u8, align: usize) -> *u8 {
    let by = __aligned_by(raw, align)
    __ptr_write[*u8](__ptr_offset[u8](raw, by - 8usize).cast[*u8](), 0usize, raw)
    __ptr_offset[u8](raw, by)
}

fn __aligned_by(raw: *u8, align: usize) -> usize {
    let start = raw.addr()
    ((start + 8usize + align - 1usize) & !(align - 1usize)) - start
}

/// The block that an aligned address is in.
fn __block_of(at: *u8) -> *u8 { unsafe { at.offset(-8).cast[*u8]().read() } }

@noinline
fn __dealloc_aligned(at: *u8) { unsafe { free(__block_of(at)) } }

@noinline
fn __realloc_aligned(at: *u8, old: usize, new: usize, align: usize) -> *u8 {
    let (was, now) = (__align_for(old, align), __align_for(new, align))
    let kept = if old < new { old } else { new }
    let raw = if was > 16usize { __block_of(at) } else { at }
    var by = at.addr() - raw.addr()
    if now < was {
        // The end of the block may be gone afterwards.
        by = if now > 16usize { __aligned_by(raw, now) } else { 0usize }
        __ptr_copy[u8](at, __ptr_offset[u8](raw, by), kept)
    }
    let made = unsafe { realloc(raw, new + (if now > 16usize { now + 8usize } else { 0usize })) }
    if made.is_null() {
        __out_of_memory(new)
    }
    let to = if now > 16usize { __aligned_by(made, now) } else { 0usize }
    if to != by {
        __ptr_copy[u8](__ptr_offset[u8](made, by), __ptr_offset[u8](made, to), kept)
    }
    if now > 16usize { __aligned(made, now) } else { made }
}
