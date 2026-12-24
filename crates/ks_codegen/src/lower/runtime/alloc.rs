use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::BasicType;
use inkwell::values::{BasicValue, BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{Builtin, Ty};

use crate::CodegenError;

use super::super::alias_facts;
use super::super::stop::StopFn;
use super::{b_err, Lowerer};

/// The size of the buffer of the standard input: 128 bytes of state, and `__io_stdin_size` in `std/io.ks`.
const STDIN_BUF: u32 = 128 + 65536;

/// Swappable allocator hooks emitted into the LLVM module.
/// Stage 3 can swap the underlying calls (e.g. mimalloc) in this single place.
pub(in crate::lower) struct AllocFns<'ctx> {
    pub(in crate::lower) alloc: FunctionValue<'ctx>,
    pub(in crate::lower) alloc_zeroed: FunctionValue<'ctx>,
    pub(in crate::lower) realloc: FunctionValue<'ctx>,
    pub(in crate::lower) dealloc: FunctionValue<'ctx>,
    pub(in crate::lower) alloc_calls: Option<inkwell::values::GlobalValue<'ctx>>,
    pub(in crate::lower) dealloc_calls: Option<inkwell::values::GlobalValue<'ctx>>,
}

pub(in crate::lower) fn emit_allocator_fns<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    malloc: FunctionValue<'ctx>,
    realloc: FunctionValue<'ctx>,
    free: FunctionValue<'ctx>,
    stop: StopFn<'ctx>,
    count_allocs: bool,
) -> Result<AllocFns<'ctx>, CodegenError> {
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i64_t = ctx.i64_type();
    let void_t = ctx.void_type();

    let (alloc_calls, dealloc_calls) = if count_allocs {
        let ac = module.add_global(i64_t, None, "__ks_alloc_calls");
        ac.set_linkage(Linkage::Internal);
        ac.set_initializer(&i64_t.const_zero());
        let dc = module.add_global(i64_t, None, "__ks_dealloc_calls");
        dc.set_linkage(Linkage::Internal);
        dc.set_initializer(&i64_t.const_zero());
        (Some(ac), Some(dc))
    } else {
        (None, None)
    };

    let big = BigFns::emit(ctx, module, builder, malloc, realloc, free, stop)?;

    // __ks_alloc(size: i64, align: i64, at: ptr) -> ptr. `at` is the place that a failure names.
    // `malloc(size)`, or `BigFns` for an alignment above 16. A buffer of elements passes
    // `elems_align`.
    let alloc_fn = module.add_function(
        "__ks_alloc",
        ptr_t.fn_type(&[i64_t.into(), i64_t.into(), ptr_t.into()], false),
        Some(Linkage::Private),
    );
    if alias_facts() {
        let noalias_id = inkwell::attributes::Attribute::get_named_enum_kind_id("noalias");
        alloc_fn.add_attribute(
            inkwell::attributes::AttributeLoc::Return,
            ctx.create_enum_attribute(noalias_id, 0),
        );
    }
    {
        let entry = ctx.append_basic_block(alloc_fn, "entry");
        let zero_bb = ctx.append_basic_block(alloc_fn, "zero");
        let nonzero_bb = ctx.append_basic_block(alloc_fn, "nonzero");
        let std_bb = ctx.append_basic_block(alloc_fn, "std_alloc");
        let aligned_bb = ctx.append_basic_block(alloc_fn, "aligned_alloc");
        let oom_bb = ctx.append_basic_block(alloc_fn, "oom");
        let ok_bb = ctx.append_basic_block(alloc_fn, "ok");

        builder.position_at_end(entry);
        let size = alloc_fn.get_nth_param(0).unwrap().into_int_value();
        let align = alloc_fn.get_nth_param(1).unwrap().into_int_value();
        let is_zero = builder
            .build_int_compare(IntPredicate::EQ, size, i64_t.const_zero(), "is_zero")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_zero, zero_bb, nonzero_bb)
            .map_err(b_err)?;

        builder.position_at_end(zero_bb);
        let dangling = builder
            .build_int_to_ptr(align, ptr_t, "dangling")
            .map_err(b_err)?;
        builder.build_return(Some(&dangling)).map_err(b_err)?;

        builder.position_at_end(nonzero_bb);
        if let Some(ac) = alloc_calls {
            let _ = builder
                .build_atomicrmw(
                    inkwell::AtomicRMWBinOp::Add,
                    ac.as_pointer_value(),
                    i64_t.const_int(1, false),
                    inkwell::AtomicOrdering::Monotonic,
                )
                .map_err(b_err)?;
        }
        let is_over = builder
            .build_int_compare(IntPredicate::UGT, align, i64_t.const_int(16, false), "is_over")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_over, aligned_bb, std_bb)
            .map_err(b_err)?;

        builder.position_at_end(std_bb);
        let p = builder
            .build_call(malloc, &[size.into()], "raw")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let is_null = builder.build_is_null(p, "is_null").map_err(b_err)?;
        builder
            .build_conditional_branch(is_null, oom_bb, ok_bb)
            .map_err(b_err)?;

        builder.position_at_end(ok_bb);
        builder.build_return(Some(&p)).map_err(b_err)?;

        builder.position_at_end(aligned_bb);
        let at = alloc_fn.get_last_param().expect("the place").into_pointer_value();
        let big_p = builder
            .build_call(big.alloc, &[size.into(), align.into(), at.into()], "big")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap();
        builder.build_return(Some(&big_p)).map_err(b_err)?;

        builder.position_at_end(oom_bb);
        let at = alloc_fn.get_last_param().expect("the place").into_pointer_value();
        stop.emit(builder, OUT_OF_MEMORY, at, size)?;
    }

    // __ks_alloc_zeroed(size: i64, align: i64, at: ptr) -> ptr: `__ks_alloc` with every byte 0.
    // `align` is `elems_align`, so a large block has one above 16.
    let zeroed_fn = module.add_function(
        "__ks_alloc_zeroed",
        ptr_t.fn_type(&[i64_t.into(), i64_t.into(), ptr_t.into()], false),
        Some(Linkage::Private),
    );
    if alias_facts() {
        let noalias = inkwell::attributes::Attribute::get_named_enum_kind_id("noalias");
        zeroed_fn.add_attribute(inkwell::attributes::AttributeLoc::Return, ctx.create_enum_attribute(noalias, 0));
    }
    {
        let entry = ctx.append_basic_block(zeroed_fn, "entry");
        let fill_bb = ctx.append_basic_block(zeroed_fn, "fill");
        let calloc_bb = ctx.append_basic_block(zeroed_fn, "from_calloc");
        let size = zeroed_fn.get_nth_param(0).unwrap().into_int_value();
        let align = zeroed_fn.get_nth_param(1).unwrap().into_int_value();
        let at = zeroed_fn.get_last_param().expect("the place").into_pointer_value();

        builder.position_at_end(entry);
        let is_large = builder
            .build_int_compare(IntPredicate::UGE, size, i64_t.const_int(ZEROED_BLOCK, false), "is_large")
            .map_err(b_err)?;
        builder.build_conditional_branch(is_large, calloc_bb, fill_bb).map_err(b_err)?;

        builder.position_at_end(fill_bb);
        let p = builder
            .build_call(alloc_fn, &[size.into(), align.into(), at.into()], "p")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        builder.build_memset(p, 1, ctx.i8_type().const_zero(), size).map_err(b_err)?;
        builder.build_return(Some(&p)).map_err(b_err)?;

        builder.position_at_end(calloc_bb);
        if let Some(ac) = alloc_calls {
            let one = i64_t.const_int(1, false);
            builder
                .build_atomicrmw(inkwell::AtomicRMWBinOp::Add, ac.as_pointer_value(), one, inkwell::AtomicOrdering::Monotonic)
                .map_err(b_err)?;
        }
        let p = builder
            .build_call(big.alloc_zeroed, &[size.into(), align.into(), at.into()], "big")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap();
        builder.build_return(Some(&p)).map_err(b_err)?;
    }

    // __ks_dealloc(ptr: ptr, size: i64, align: i64) -> void
    let dealloc_fn = module.add_function(
        "__ks_dealloc",
        void_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into()], false),
        Some(Linkage::Private),
    );
    {
        let entry = ctx.append_basic_block(dealloc_fn, "entry");
        let do_free = ctx.append_basic_block(dealloc_fn, "do_free");
        let std_free = ctx.append_basic_block(dealloc_fn, "std_free");
        let aligned_free = ctx.append_basic_block(dealloc_fn, "aligned_free");
        let done = ctx.append_basic_block(dealloc_fn, "done");

        builder.position_at_end(entry);
        let p = dealloc_fn.get_nth_param(0).unwrap().into_pointer_value();
        let size = dealloc_fn.get_nth_param(1).unwrap().into_int_value();
        let align = dealloc_fn.get_nth_param(2).unwrap().into_int_value();
        let non_zero = builder
            .build_int_compare(IntPredicate::NE, size, i64_t.const_zero(), "nz")
            .map_err(b_err)?;
        let non_null = builder.build_is_not_null(p, "nn").map_err(b_err)?;
        let should_free = builder
            .build_and(non_zero, non_null, "should_free")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(should_free, do_free, done)
            .map_err(b_err)?;

        builder.position_at_end(do_free);
        if let Some(dc) = dealloc_calls {
            let _ = builder
                .build_atomicrmw(
                    inkwell::AtomicRMWBinOp::Add,
                    dc.as_pointer_value(),
                    i64_t.const_int(1, false),
                    inkwell::AtomicOrdering::Monotonic,
                )
                .map_err(b_err)?;
        }
        let is_over = builder
            .build_int_compare(IntPredicate::UGT, align, i64_t.const_int(16, false), "is_over")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_over, aligned_free, std_free)
            .map_err(b_err)?;

        builder.position_at_end(std_free);
        builder.build_call(free, &[p.into()], "").map_err(b_err)?;
        builder.build_unconditional_branch(done).map_err(b_err)?;

        builder.position_at_end(aligned_free);
        builder
            .build_call(big.dealloc, &[p.into()], "")
            .map_err(b_err)?;
        builder.build_unconditional_branch(done).map_err(b_err)?;

        builder.position_at_end(done);
        builder.build_return(None).map_err(b_err)?;
    }

    // __ks_realloc(ptr: ptr, old_size: i64, new_size: i64, align: i64, at: ptr) -> ptr, for a
    // buffer of elements; `align` is that of their type.
    let realloc_fn = module.add_function(
        "__ks_realloc",
        ptr_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), i64_t.into(), ptr_t.into()], false),
        Some(Linkage::Private),
    );
    {
        let entry = ctx.append_basic_block(realloc_fn, "entry");
        let old_zero = ctx.append_basic_block(realloc_fn, "old_zero");
        let check_new = ctx.append_basic_block(realloc_fn, "check_new");
        let new_zero = ctx.append_basic_block(realloc_fn, "new_zero");
        let do_realloc = ctx.append_basic_block(realloc_fn, "do_realloc");
        let std_realloc = ctx.append_basic_block(realloc_fn, "std_realloc");
        let aligned_realloc = ctx.append_basic_block(realloc_fn, "aligned_realloc");
        let oom_bb = ctx.append_basic_block(realloc_fn, "oom");
        let ok_bb = ctx.append_basic_block(realloc_fn, "ok");

        builder.position_at_end(entry);
        let p = realloc_fn.get_nth_param(0).unwrap().into_pointer_value();
        let old_sz = realloc_fn.get_nth_param(1).unwrap().into_int_value();
        let new_sz = realloc_fn.get_nth_param(2).unwrap().into_int_value();
        let align = realloc_fn.get_nth_param(3).unwrap().into_int_value();
        let at = realloc_fn.get_nth_param(4).unwrap().into_pointer_value();

        let is_old_zero = builder
            .build_int_compare(IntPredicate::EQ, old_sz, i64_t.const_zero(), "old_z")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_old_zero, old_zero, check_new)
            .map_err(b_err)?;

        builder.position_at_end(old_zero);
        let new_align = elems_align(builder, new_sz, align)?;
        let fresh = builder
            .build_call(alloc_fn, &[new_sz.into(), new_align.into(), at.into()], "fresh")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap();
        builder.build_return(Some(&fresh)).map_err(b_err)?;

        builder.position_at_end(check_new);
        let is_new_zero = builder
            .build_int_compare(IntPredicate::EQ, new_sz, i64_t.const_zero(), "new_z")
            .map_err(b_err)?;
        builder
            .build_conditional_branch(is_new_zero, new_zero, do_realloc)
            .map_err(b_err)?;

        builder.position_at_end(new_zero);
        let old_align = elems_align(builder, old_sz, align)?;
        builder
            .build_call(dealloc_fn, &[p.into(), old_sz.into(), old_align.into()], "")
            .map_err(b_err)?;
        let dangling = builder
            .build_int_to_ptr(align, ptr_t, "dangling")
            .map_err(b_err)?;
        builder.build_return(Some(&dangling)).map_err(b_err)?;

        builder.position_at_end(do_realloc);
        let is_over = builder
            .build_int_compare(IntPredicate::UGT, align, i64_t.const_int(16, false), "is_over")
            .map_err(b_err)?;
        let most = builder
            .build_select(
                builder
                    .build_int_compare(IntPredicate::UGT, old_sz, new_sz, "falls")
                    .map_err(b_err)?,
                old_sz,
                new_sz,
                "most",
            )
            .map_err(b_err)?
            .into_int_value();
        let large = builder
            .build_int_compare(IntPredicate::UGE, most, i64_t.const_int(LARGE_BLOCK, false), "is_large")
            .map_err(b_err)?;
        let is_over = builder.build_or(is_over, large, "is_big").map_err(b_err)?;
        builder
            .build_conditional_branch(is_over, aligned_realloc, std_realloc)
            .map_err(b_err)?;

        builder.position_at_end(std_realloc);
        let np = builder
            .build_call(realloc, &[p.into(), new_sz.into()], "raw_r")
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap()
            .into_pointer_value();
        let is_null = builder.build_is_null(np, "is_null").map_err(b_err)?;
        builder
            .build_conditional_branch(is_null, oom_bb, ok_bb)
            .map_err(b_err)?;

        builder.position_at_end(aligned_realloc);
        let big_p = builder
            .build_call(
                big.realloc,
                &[p.into(), old_sz.into(), new_sz.into(), align.into(), at.into()],
                "big",
            )
            .map_err(b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap();
        builder.build_return(Some(&big_p)).map_err(b_err)?;

        builder.position_at_end(oom_bb);
        stop.emit(builder, OUT_OF_MEMORY, at, new_sz)?;

        builder.position_at_end(ok_bb);
        builder.build_return(Some(&np)).map_err(b_err)?;
    }

    Ok(AllocFns {
        alloc: alloc_fn,
        alloc_zeroed: zeroed_fn,
        realloc: realloc_fn,
        dealloc: dealloc_fn,
        alloc_calls,
        dealloc_calls,
    })
}


/// From this many bytes on, a buffer of elements starts at a cache line, so that no vector of its elements
/// lies in two lines. `malloc` gives an alignment of 16, which made the plain matmul up to 1.8x
/// slower. Measured: an allocation and its end cost 4 ns more; one pass of `y += a * x` over a
/// block that is off by 16 bytes loses 4 ns for 2 KB, 22 ns for 4 KB.
const LARGE_BLOCK: u64 = 4096;
/// From this many bytes on, zeroed memory comes from `calloc`, which does not write pages that are
/// fresh from the system. At least `LARGE_BLOCK`.
const ZEROED_BLOCK: u64 = 65536;
const CACHE_LINE: u64 = 64;
/// Bytes for the address that `malloc` gave, before a block of `BigFns`.
const WORD: u64 = 8;

/// The alignment of a buffer of `size` bytes for elements of a type with `align`. Every
/// allocation, growth and end of such a buffer takes it from the size, so they agree.
pub(in crate::lower) fn elems_align<'ctx>(
    builder: &Builder<'ctx>,
    size: IntValue<'ctx>,
    align: IntValue<'ctx>,
) -> Result<IntValue<'ctx>, CodegenError> {
    let int = |n: u64| size.get_type().const_int(n, false);
    let large = builder
        .build_int_compare(IntPredicate::UGE, size, int(LARGE_BLOCK), "is_large")
        .map_err(b_err)?;
    let less = builder
        .build_int_compare(IntPredicate::ULT, align, int(CACHE_LINE), "below_line")
        .map_err(b_err)?;
    let raise = builder.build_and(large, less, "raise").map_err(b_err)?;
    Ok(builder
        .build_select(raise, int(CACHE_LINE), align, "elems_align")
        .map_err(b_err)?
        .into_int_value())
}

/// The allocator for blocks with an alignment above 16. It takes `alignment + WORD` more bytes from `malloc`; the address that `malloc` gave
/// is in the word before the block. Not inlined: such calls are rare, and small ones
/// should stay small.
struct BigFns<'ctx> {
    /// `(size, align, at) -> ptr`
    alloc: FunctionValue<'ctx>,
    /// The same with every byte 0, from `calloc`.
    alloc_zeroed: FunctionValue<'ctx>,
    /// `(ptr, old_size, new_size, align, at) -> ptr` for a buffer of elements, `align` that of
    /// their type. The old or the new one may be small, and then has no such word.
    realloc: FunctionValue<'ctx>,
    /// `(ptr)`
    dealloc: FunctionValue<'ctx>,
}

impl<'ctx> BigFns<'ctx> {
    fn emit(
        ctx: &'ctx Context,
        module: &Module<'ctx>,
        builder: &Builder<'ctx>,
        malloc: FunctionValue<'ctx>,
        realloc: FunctionValue<'ctx>,
        free: FunctionValue<'ctx>,
        stop: StopFn<'ctx>,
    ) -> Result<Self, CodegenError> {
        let ptr_t = ctx.ptr_type(AddressSpace::default());
        let i8_t = ctx.i8_type();
        let i64_t = ctx.i64_type();
        let int = |n: u64| i64_t.const_int(n, false);
        let function = |name: &str, ty| {
            let f = module.add_function(name, ty, Some(Linkage::Private));
            let noinline = inkwell::attributes::Attribute::get_named_enum_kind_id("noinline");
            f.add_attribute(inkwell::attributes::AttributeLoc::Function, ctx.create_enum_attribute(noinline, 0));
            f
        };
        let at_offset = |p: PointerValue<'ctx>, by: IntValue<'ctx>, name: &str| unsafe {
            builder.build_in_bounds_gep(i8_t, p, &[by], name).map_err(b_err)
        };
        // Where a block starts in the memory at `raw`: 0 for an alignment of up to 16.
        let start_in = |raw: PointerValue<'ctx>, align: IntValue<'ctx>| -> Result<IntValue<'ctx>, CodegenError> {
            let raw_i = builder.build_ptr_to_int(raw, i64_t, "raw_i").map_err(b_err)?;
            let after = builder.build_int_add(raw_i, int(WORD), "after").map_err(b_err)?;
            let mask = builder.build_int_sub(align, int(1), "mask").map_err(b_err)?;
            let up = builder.build_int_add(after, mask, "up").map_err(b_err)?;
            let down = builder.build_not(mask, "down").map_err(b_err)?;
            let start = builder.build_and(up, down, "start").map_err(b_err)?;
            let by = builder.build_int_sub(start, raw_i, "by").map_err(b_err)?;
            let over = builder
                .build_int_compare(IntPredicate::UGT, align, int(16), "is_over")
                .map_err(b_err)?;
            Ok(builder.build_select(over, by, int(0), "start_in").map_err(b_err)?.into_int_value())
        };
        // The size to ask `malloc` for.
        let with_room = |size: IntValue<'ctx>, align: IntValue<'ctx>| -> Result<IntValue<'ctx>, CodegenError> {
            let over = builder
                .build_int_compare(IntPredicate::UGT, align, int(16), "is_over")
                .map_err(b_err)?;
            let room = builder.build_int_add(align, int(WORD), "room").map_err(b_err)?;
            let room = builder.build_select(over, room, int(0), "room").map_err(b_err)?.into_int_value();
            builder.build_int_add(size, room, "total").map_err(b_err)
        };
        let load_raw = |p: PointerValue<'ctx>| -> Result<PointerValue<'ctx>, CodegenError> {
            let back = at_offset(p, i64_t.const_int(WORD.wrapping_neg(), true), "back")?;
            Ok(builder.build_load(ptr_t, back, "raw").map_err(b_err)?.into_pointer_value())
        };
        let store_raw = |p: PointerValue<'ctx>, raw: PointerValue<'ctx>| -> Result<(), CodegenError> {
            let back = at_offset(p, i64_t.const_int(WORD.wrapping_neg(), true), "back")?;
            builder.build_store(back, raw).map_err(b_err)?;
            Ok(())
        };
        let stop_if_null = |f: FunctionValue<'ctx>, raw: PointerValue<'ctx>, size: IntValue<'ctx>| {
            let oom = ctx.append_basic_block(f, "oom");
            let ok = ctx.append_basic_block(f, "ok");
            let null = builder.build_is_null(raw, "is_null").map_err(b_err)?;
            builder.build_conditional_branch(null, oom, ok).map_err(b_err)?;
            builder.position_at_end(oom);
            let at = f.get_last_param().expect("the place").into_pointer_value();
            stop.emit(builder, OUT_OF_MEMORY, at, size)?;
            builder.position_at_end(ok);
            Ok::<(), CodegenError>(())
        };

        let calloc = module.add_function("calloc", ptr_t.fn_type(&[i64_t.into(), i64_t.into()], false), None);
        let alloc_from = |name: &str, zeroed: bool| -> Result<FunctionValue<'ctx>, CodegenError> {
            let alloc_fn = function(name, ptr_t.fn_type(&[i64_t.into(), i64_t.into(), ptr_t.into()], false));
            if alias_facts() {
                let noalias = inkwell::attributes::Attribute::get_named_enum_kind_id("noalias");
                alloc_fn.add_attribute(inkwell::attributes::AttributeLoc::Return, ctx.create_enum_attribute(noalias, 0));
            }
            builder.position_at_end(ctx.append_basic_block(alloc_fn, "entry"));
            let size = alloc_fn.get_nth_param(0).unwrap().into_int_value();
            let align = alloc_fn.get_nth_param(1).unwrap().into_int_value();
            let total = with_room(size, align)?;
            let raw = if zeroed {
                builder.build_call(calloc, &[total.into(), int(1).into()], "raw")
            } else {
                builder.build_call(malloc, &[total.into()], "raw")
            };
            let raw = raw
                .map_err(b_err)?
                .try_as_basic_value()
                .basic()
                .unwrap()
                .into_pointer_value();
            stop_if_null(alloc_fn, raw, size)?;
            let p = at_offset(raw, start_in(raw, align)?, "p")?;
            store_raw(p, raw)?;
            builder.build_return(Some(&p)).map_err(b_err)?;
            Ok(alloc_fn)
        };
        let alloc_fn = alloc_from("__ks_alloc_big", false)?;
        let zeroed_fn = alloc_from("__ks_alloc_zeroed_big", true)?;

        let dealloc_fn = function("__ks_dealloc_big", ctx.void_type().fn_type(&[ptr_t.into()], false));
        {
            builder.position_at_end(ctx.append_basic_block(dealloc_fn, "entry"));
            let p = dealloc_fn.get_nth_param(0).unwrap().into_pointer_value();
            let raw = load_raw(p)?;
            builder.build_call(free, &[raw.into()], "").map_err(b_err)?;
            builder.build_return(None).map_err(b_err)?;
        }

        // `realloc` of the whole memory, which may extend it in place or move its pages. The block
        // is copied only if it starts elsewhere in the new memory. A small block that becomes large
        // goes this way too: with `malloc`, copy and `free` for it, the heap of Windows gave its
        // pages back after every list, and growing one to 128 KB or 512 KB took 2.5x as long.
        let realloc_fn = function(
            "__ks_realloc_big",
            ptr_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), i64_t.into(), ptr_t.into()], false),
        );
        {
            let f = realloc_fn;
            let branch = |cond, name: &str| -> Result<_, CodegenError> {
                let yes = ctx.append_basic_block(f, name);
                let next = ctx.append_basic_block(f, "next");
                builder.build_conditional_branch(cond, yes, next).map_err(b_err)?;
                builder.position_at_end(yes);
                Ok(next)
            };
            let go_on = |next| -> Result<(), CodegenError> {
                builder.build_unconditional_branch(next).map_err(b_err)?;
                builder.position_at_end(next);
                Ok(())
            };
            let entry = ctx.append_basic_block(f, "entry");
            builder.position_at_end(entry);
            let p = f.get_nth_param(0).unwrap().into_pointer_value();
            let old_size = f.get_nth_param(1).unwrap().into_int_value();
            let new_size = f.get_nth_param(2).unwrap().into_int_value();
            let align = f.get_nth_param(3).unwrap().into_int_value();
            let old_align = elems_align(builder, old_size, align)?;
            let new_align = elems_align(builder, new_size, align)?;
            let less = builder
                .build_int_compare(IntPredicate::ULT, old_size, new_size, "less")
                .map_err(b_err)?;
            let kept = builder.build_select(less, old_size, new_size, "kept").map_err(b_err)?.into_int_value();

            let old_over = builder
                .build_int_compare(IntPredicate::UGT, old_align, int(16), "old_over")
                .map_err(b_err)?;
            let next = branch(old_over, "old_big")?;
            let loaded = load_raw(p)?;
            let loaded_bb = builder.get_insert_block().expect("a block");
            go_on(next)?;
            let raw = builder.build_phi(ptr_t, "raw").map_err(b_err)?;
            raw.add_incoming(&[(&p, entry), (&loaded, loaded_bb)]);
            let raw = raw.as_basic_value().into_pointer_value();

            // A smaller alignment leaves less room before the block: move it down first, or the
            // new memory might not hold its end.
            let shrinks = builder
                .build_int_compare(IntPredicate::ULT, new_align, old_align, "shrinks")
                .map_err(b_err)?;
            let p_i = builder.build_ptr_to_int(p, i64_t, "p_i").map_err(b_err)?;
            let raw_i = builder.build_ptr_to_int(raw, i64_t, "raw_i").map_err(b_err)?;
            let was_in = builder.build_int_sub(p_i, raw_i, "was_in").map_err(b_err)?;
            let before = builder.get_insert_block().expect("a block");
            let next = branch(shrinks, "move_down")?;
            let down_in = start_in(raw, new_align)?;
            let down = at_offset(raw, down_in, "down")?;
            builder.build_memmove(down, 1, p, 1, kept).map_err(b_err)?;
            let down_bb = builder.get_insert_block().expect("a block");
            go_on(next)?;
            let old_in = builder.build_phi(i64_t, "old_in").map_err(b_err)?;
            old_in.add_incoming(&[(&was_in, before), (&down_in, down_bb)]);
            let old_in = old_in.as_basic_value().into_int_value();

            let total = with_room(new_size, new_align)?;
            let new_raw = builder
                .build_call(realloc, &[raw.into(), total.into()], "new_raw")
                .map_err(b_err)?
                .try_as_basic_value()
                .basic()
                .unwrap()
                .into_pointer_value();
            stop_if_null(f, new_raw, new_size)?;
            let new_in = start_in(new_raw, new_align)?;
            let new_p = at_offset(new_raw, new_in, "new_p")?;
            let moved = builder
                .build_int_compare(IntPredicate::NE, new_in, old_in, "moved")
                .map_err(b_err)?;
            let next = branch(moved, "move")?;
            let from = at_offset(new_raw, old_in, "from")?;
            builder.build_memmove(new_p, 1, from, 1, kept).map_err(b_err)?;
            go_on(next)?;
            let new_over = builder
                .build_int_compare(IntPredicate::UGT, new_align, int(16), "new_over")
                .map_err(b_err)?;
            let next = branch(new_over, "new_big")?;
            store_raw(new_p, new_raw)?;
            go_on(next)?;
            builder.build_return(Some(&new_p)).map_err(b_err)?;
        }

        Ok(BigFns { alloc: alloc_fn, alloc_zeroed: zeroed_fn, realloc: realloc_fn, dealloc: dealloc_fn })
    }
}

/// The reason when there is no memory.
const OUT_OF_MEMORY: &str = "out of memory: an allocation of %llu bytes failed";

/// Whether `is_zero_bits` can look at a value of `ty`: numbers, `bool`, `char`, and structs,
/// tuples and short arrays of them. Not an enum, whose payload may be undefined.
fn zero_bits_known(ty: &Ty, mir: &ks_mir::MirModule) -> bool {
    match ty {
        Ty::Bool | Ty::Char => true,
        Ty::Simd { elem, .. } => zero_bits_known(elem, mir),
        Ty::Array { elem, len } => *len <= 8 && zero_bits_known(elem, mir),
        Ty::Tuple(elems) => elems.iter().all(|t| zero_bits_known(t, mir)),
        Ty::Struct(id) => mir.structs[*id].fields.iter().all(|(_, t)| zero_bits_known(t, mir)),
        _ => ty.is_int() || ty.is_float(),
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// Whether all bits of `v` are 0, but for padding. So `-0.0` is not.
    fn is_zero_bits(&self, v: BasicValueEnum<'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let b = &self.builder;
        let is_zero = |n: IntValue<'ctx>| {
            b.build_int_compare(IntPredicate::EQ, n, n.get_type().const_zero(), "zero.bits").map_err(b_err)
        };
        let as_bits = |v: BasicValueEnum<'ctx>, bits: u32| {
            let int = std::num::NonZeroU32::new(bits).expect("a size above 0");
            let int = self.ctx.custom_width_int_type(int).expect("a valid width");
            b.build_bit_cast(v, int, "bits").map(|v| v.into_int_value()).map_err(b_err)
        };
        let mut all = self.ctx.bool_type().const_all_ones();
        match v {
            BasicValueEnum::IntValue(n) => return is_zero(n),
            BasicValueEnum::FloatValue(f) => {
                let bits = if f.get_type() == self.ctx.f32_type() { 32 } else { 64 };
                return is_zero(as_bits(v, bits)?);
            }
            BasicValueEnum::VectorValue(x) => {
                for i in 0..x.get_type().get_size() {
                    let at = self.ctx.i32_type().const_int(u64::from(i), false);
                    let lane = b.build_extract_element(x, at, "lane").map_err(b_err)?;
                    all = b.build_and(all, self.is_zero_bits(lane)?, "zero.all").map_err(b_err)?;
                }
            }
            BasicValueEnum::StructValue(s) => {
                for i in 0..s.get_type().count_fields() {
                    let field = b.build_extract_value(s, i, "field").map_err(b_err)?;
                    all = b.build_and(all, self.is_zero_bits(field)?, "zero.all").map_err(b_err)?;
                }
            }
            BasicValueEnum::ArrayValue(a) => {
                for i in 0..a.get_type().len() {
                    let elem = b.build_extract_value(a, i, "elem").map_err(b_err)?;
                    all = b.build_and(all, self.is_zero_bits(elem)?, "zero.all").map_err(b_err)?;
                }
            }
            _ => return Ok(self.ctx.bool_type().const_zero()),
        }
        Ok(all)
    }

    pub(in crate::lower) fn ty_align(&self, ty: &Ty) -> u64 {
        u64::from(super::types::ty_abi_size_align(ty, self.mir).1)
    }

    pub(in crate::lower) fn ty_size_i64(&self, ty: &Ty) -> IntValue<'ctx> {
        let lty = self.lower_ty(ty);
        lty.size_of()
            .unwrap_or_else(|| self.ctx.i64_type().const_int(1, false))
    }

    /// `count * size` for an allocation. Stops the program above `i64::MAX`: such a size wraps, or
    /// is more than an object can have.
    fn emit_alloc_bytes(&mut self, count: IntValue<'ctx>, size: IntValue<'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let total = self.builder.build_int_mul(count, size, "alloc.bytes").map_err(b_err)?;
        // A size of 0 allows any count.
        let one = i64_t.const_int(1, false);
        let is_zero = self.builder.build_int_compare(IntPredicate::EQ, size, i64_t.const_zero(), "alloc.zst").map_err(b_err)?;
        let by = self.builder.build_select(is_zero, one, size, "alloc.elem").map_err(b_err)?.into_int_value();
        let most = self.builder.build_int_unsigned_div(i64_t.const_int(i64::MAX as u64, false), by, "alloc.most").map_err(b_err)?;
        let most = self.builder.build_select(is_zero, i64_t.const_all_ones(), most, "alloc.max").map_err(b_err)?.into_int_value();
        let fits = self.builder.build_int_compare(IntPredicate::ULE, count, most, "alloc.fits").map_err(b_err)?;
        if fits.get_zero_extended_constant() == Some(1) {
            return Ok(total);
        }
        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, "alloc.ok");
        let big_bb = self.ctx.append_basic_block(fn_val, "alloc.big");
        let br = self.builder.build_conditional_branch(fits, ok_bb, big_bb).map_err(b_err)?;
        self.attach_branch_weights(br, &[2000, 1]);
        self.builder.position_at_end(big_bb);
        self.emit_stop("an allocation of %llu elements with %llu bytes each is too large", &[count, size])?;
        self.builder.position_at_end(ok_bb);
        Ok(total)
    }

    pub(in crate::lower) fn lower_stage2_builtin(
        &mut self,
        builtin: &Builtin,
        args: super::BuiltinArgs<'_, 'ctx>,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());

        match builtin {
            Builtin::MemSizeOf(ty) => Ok(Some(self.ty_size_i64(ty).into())),
            Builtin::MemAlignOf(ty) => {
                Ok(Some(i64_t.const_int(self.ty_align(ty), false).into()))
            }
            Builtin::TyIsCopy(ty) => Ok(Some(
                self.ctx
                    .bool_type()
                    .const_int(u64::from(!self.mir.ty_needs_drop(ty)), false)
                    .into(),
            )),
            Builtin::IsZeroBits(ty) => {
                let zero = match self.eval_builtin_val_opt(args, 0)? {
                    Some(v) if zero_bits_known(ty, self.mir) => self.is_zero_bits(v)?,
                    _ => self.ctx.bool_type().const_zero(),
                };
                Ok(Some(zero.into()))
            }
            Builtin::TyIsInterior(ty) => {
                let is = ks_mir::ty_has_interior_mutability(ty, self.mir.tables());
                Ok(Some(self.ctx.bool_type().const_int(u64::from(is), false).into()))
            }
            Builtin::TySortKind(ty) => {
                let kind: u64 = match ty {
                    Ty::Bool => 1,
                    Ty::U8 => 2,
                    Ty::I8 => 3,
                    Ty::U16 => 4,
                    Ty::I16 => 5,
                    Ty::U32 => 6,
                    Ty::I32 => 7,
                    Ty::U64 | Ty::Usize => 8,
                    Ty::I64 | Ty::Isize => 9,
                    Ty::F32 => 10,
                    Ty::F64 => 11,
                    _ => 0,
                };
                Ok(Some(self.ctx.i32_type().const_int(kind, false).into()))
            }
            Builtin::SortDispatchEnabled => Ok(Some(
                self.ctx
                    .bool_type()
                    .const_int(u64::from(self.sort_dispatch), false)
                    .into(),
            )),
            Builtin::SortKeyEncode(ty) => {
                let val = self.eval_builtin_val_opt(args, 0)?;
                let encoded = match ty {
                    Ty::Bool | Ty::U8 | Ty::U16 | Ty::U32 => self
                        .builder
                        .build_int_z_extend(val.unwrap().into_int_value(), i64_t, "ske.z")
                        .map_err(b_err)?,
                    Ty::U64 | Ty::Usize => val.unwrap().into_int_value(),
                    Ty::I8 => {
                        let iv = val.unwrap().into_int_value();
                        let flipped = self
                            .builder
                            .build_xor(iv, self.ctx.i8_type().const_int(0x80, false), "ske.i8")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(flipped, i64_t, "ske.i8z")
                            .map_err(b_err)?
                    }
                    Ty::I16 => {
                        let iv = val.unwrap().into_int_value();
                        let flipped = self
                            .builder
                            .build_xor(iv, self.ctx.i16_type().const_int(0x8000, false), "ske.i16")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(flipped, i64_t, "ske.i16z")
                            .map_err(b_err)?
                    }
                    Ty::I32 => {
                        let iv = val.unwrap().into_int_value();
                        let flipped = self
                            .builder
                            .build_xor(
                                iv,
                                self.ctx.i32_type().const_int(0x8000_0000, false),
                                "ske.i32",
                            )
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(flipped, i64_t, "ske.i32z")
                            .map_err(b_err)?
                    }
                    Ty::I64 | Ty::Isize => {
                        let iv = val.unwrap().into_int_value();
                        self.builder
                            .build_xor(iv, i64_t.const_int(0x8000_0000_0000_0000, false), "ske.i64")
                            .map_err(b_err)?
                    }
                    Ty::F32 => {
                        let i32_t = self.ctx.i32_type();
                        let bits = self
                            .builder
                            .build_bit_cast(val.unwrap().into_float_value(), i32_t, "ske.f32b")
                            .map_err(b_err)?
                            .into_int_value();
                        let sign_mask = self
                            .builder
                            .build_right_shift(bits, i32_t.const_int(31, false), true, "ske.f32s")
                            .map_err(b_err)?;
                        let flip = self
                            .builder
                            .build_or(
                                sign_mask,
                                i32_t.const_int(0x8000_0000, false),
                                "ske.f32f",
                            )
                            .map_err(b_err)?;
                        let ord = self
                            .builder
                            .build_xor(bits, flip, "ske.f32o")
                            .map_err(b_err)?;
                        self.builder
                            .build_int_z_extend(ord, i64_t, "ske.f32z")
                            .map_err(b_err)?
                    }
                    Ty::F64 => {
                        let bits = self
                            .builder
                            .build_bit_cast(val.unwrap().into_float_value(), i64_t, "ske.f64b")
                            .map_err(b_err)?
                            .into_int_value();
                        let sign_mask = self
                            .builder
                            .build_right_shift(bits, i64_t.const_int(63, false), true, "ske.f64s")
                            .map_err(b_err)?;
                        let flip = self
                            .builder
                            .build_or(
                                sign_mask,
                                i64_t.const_int(0x8000_0000_0000_0000, false),
                                "ske.f64f",
                            )
                            .map_err(b_err)?;
                        self.builder
                            .build_xor(bits, flip, "ske.f64o")
                            .map_err(b_err)?
                    }
                    _ => i64_t.const_zero(),
                };
                Ok(Some(encoded.into()))
            }
            Builtin::MemAllocRaw => {
                let sz = self.eval_builtin_val(args, 0)?.into_int_value();
                let sz = self.emit_alloc_bytes(sz, i64_t.const_int(1, false))?;
                let al = self.eval_builtin_val(args, 1)?.into_int_value();
                let ptr = self
                    .builder
                    .build_call(self.alloc_fns.alloc, &[sz.into(), al.into(), self.stop_place()?.into()], "ralloc")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(ptr))
            }
            Builtin::MemDeallocRaw => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let sz = self.eval_builtin_val(args, 1)?.into_int_value();
                let al = self.eval_builtin_val(args, 2)?.into_int_value();
                self.builder
                    .build_call(self.alloc_fns.dealloc, &[ptr.into(), sz.into(), al.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::AllocCount => {
                if let Some(ac) = self.alloc_fns.alloc_calls {
                    let inst = self
                        .builder
                        .build_load(i64_t, ac.as_pointer_value(), "acnt")
                        .map_err(b_err)?;
                    let iv = inst.as_instruction_value().unwrap();
                    let _ = iv.set_alignment(8);
                    iv.set_atomic_ordering(inkwell::AtomicOrdering::Acquire)
                        .map_err(b_err)?;
                    Ok(Some(inst))
                } else {
                    Ok(Some(i64_t.const_zero().into()))
                }
            }
            Builtin::DeallocCount => {
                if let Some(dc) = self.alloc_fns.dealloc_calls {
                    let inst = self
                        .builder
                        .build_load(i64_t, dc.as_pointer_value(), "dcnt")
                        .map_err(b_err)?;
                    let iv = inst.as_instruction_value().unwrap();
                    let _ = iv.set_alignment(8);
                    iv.set_atomic_ordering(inkwell::AtomicOrdering::Acquire)
                        .map_err(b_err)?;
                    Ok(Some(inst))
                } else {
                    Ok(Some(i64_t.const_zero().into()))
                }
            }
            Builtin::PtrAlloc(ty) | Builtin::PtrAllocZeroed(ty) => {
                let zeroed = matches!(builtin, Builtin::PtrAllocZeroed(_));
                let alloc_fn = if zeroed { self.alloc_fns.alloc_zeroed } else { self.alloc_fns.alloc };
                let count = self.eval_builtin_val(args, 0)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self.emit_alloc_bytes(count, elem_sz)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                let ptr = self
                    .builder
                    .build_call(alloc_fn, &[total.into(), ty_al.into(), self.stop_place()?.into()], "palloc")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(ptr))
            }
            Builtin::PtrRealloc(ty) => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let old_c = self.eval_builtin_val(args, 1)?.into_int_value();
                let new_c = self.eval_builtin_val(args, 2)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let old_b = self
                    .builder
                    .build_int_mul(old_c, elem_sz, "old.bytes")
                    .map_err(b_err)?;
                let new_b = self.emit_alloc_bytes(new_c, elem_sz)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let np = self
                    .builder
                    .build_call(
                        self.alloc_fns.realloc,
                        &[ptr.into(), old_b.into(), new_b.into(), ty_al.into(), self.stop_place()?.into()],
                        "prealloc",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(np))
            }
            Builtin::PtrDealloc(ty) => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let count = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self
                    .builder
                    .build_int_mul(count, elem_sz, "free.bytes")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                self.builder
                    .build_call(
                        self.alloc_fns.dealloc,
                        &[ptr.into(), total.into(), ty_al.into()],
                        "",
                    )
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::PtrReadAt(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                let val = self
                    .builder
                    .build_load(elem_ty, elem_ptr, "pread")
                    .map_err(b_err)?;
                Ok(Some(val))
            }
            Builtin::PtrWriteAt(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                self.eval_builtin_store_into(args, 2, elem_ptr)?;
                Ok(None)
            }
            Builtin::PtrDropInPlace(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                if self.mir.ty_needs_drop(ty) {
                    let elem_ty = self.lower_ty(ty);
                    let elem_ptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "ep")
                            .map_err(b_err)?
                    };
                    self.emit_drop_in_place(elem_ptr, ty)?;
                }
                Ok(None)
            }
            Builtin::PtrCopyNonoverlapping(ty) | Builtin::PtrCopy(ty) => {
                let s_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let d_ptr = self.eval_builtin_val(args, 1)?.into_pointer_value();
                let count = self.eval_builtin_val(args, 2)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let bytes = self
                    .builder
                    .build_int_mul(count, elem_sz, "copy.bytes")
                    .map_err(b_err)?;
                if matches!(builtin, Builtin::PtrCopyNonoverlapping(_)) {
                    self.builder
                        .build_memcpy(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                } else {
                    self.builder
                        .build_memmove(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                }
                Ok(None)
            }
            Builtin::PtrPrefetch(ty) => {
                let base = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_ty = self.lower_ty(ty);
                // Not `inbounds`: the index may be out of range, and the address may wrap.
                let at = unsafe { self.builder.build_gep(elem_ty, base, &[idx], "pf.at").map_err(b_err)? };
                let i32_t = self.ctx.i32_type();
                let prefetch = self.module.get_function("llvm.prefetch.p0").unwrap_or_else(|| {
                    let params = [ptr_t.into(), i32_t.into(), i32_t.into(), i32_t.into()];
                    self.module.add_function("llvm.prefetch.p0", self.ctx.void_type().fn_type(&params, false), None)
                });
                // To read, into all caches, data.
                let how = [0, 3, 1].map(|n| i32_t.const_int(n, false).into());
                self.builder.build_call(prefetch, &[at.into(), how[0], how[1], how[2]], "").map_err(b_err)?;
                Ok(None)
            }
            Builtin::PtrOffsetUsize(ty) => {
                let base_ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_ty = self.lower_ty(ty);
                let out_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(elem_ty, base_ptr, &[idx], "poff")
                        .map_err(b_err)?
                };
                Ok(Some(out_ptr.into()))
            }
            Builtin::StrRawPtr | Builtin::SliceRawPtr(_) | Builtin::SliceMutRawPtr(_) => {
                let fat = self.eval_builtin_val(args, 0)?.into_struct_value();
                let ptr = self
                    .builder
                    .build_extract_value(fat, 0, "fat.ptr")
                    .map_err(b_err)?;
                Ok(Some(ptr))
            }
            Builtin::StrFromRaw | Builtin::SliceFromRaw(_) | Builtin::SliceMutFromRaw(_) => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let len = self.eval_builtin_val(args, 1)?.into_int_value();
                let fat_ty = self.fat_ptr_type();
                let mut fat = fat_ty.get_undef();
                fat = self
                    .builder
                    .build_insert_value(fat, ptr, 0, "fat0")
                    .map_err(b_err)?
                    .into_struct_value();
                fat = self
                    .builder
                    .build_insert_value(fat, len, 1, "fat1")
                    .map_err(b_err)?
                    .into_struct_value();
                Ok(Some(fat.into()))
            }
            Builtin::MemAlloc(ty) => {
                let count = self.eval_builtin_val(args, 0)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self.emit_alloc_bytes(count, elem_sz)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                let ptr = self
                    .builder
                    .build_call(self.alloc_fns.alloc, &[total.into(), ty_al.into(), self.stop_place()?.into()], "alloc")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::MemRealloc(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let old_c = self.eval_builtin_val(args, 1)?.into_int_value();
                let new_c = self.eval_builtin_val(args, 2)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let old_b = self
                    .builder
                    .build_int_mul(old_c, elem_sz, "old.bytes")
                    .map_err(b_err)?;
                let new_b = self.emit_alloc_bytes(new_c, elem_sz)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let np = self
                    .builder
                    .build_call(
                        self.alloc_fns.realloc,
                        &[ptr.into(), old_b.into(), new_b.into(), ty_al.into(), self.stop_place()?.into()],
                        "realloc",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_pointer_value();
                let naddr = self
                    .builder
                    .build_ptr_to_int(np, i64_t, "naddr")
                    .map_err(b_err)?;
                Ok(Some(naddr.into()))
            }
            Builtin::MemDealloc(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let count = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let total = self
                    .builder
                    .build_int_mul(count, elem_sz, "free.bytes")
                    .map_err(b_err)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let ty_al = i64_t.const_int(self.ty_align(ty).max(16), false);
                let ty_al = elems_align(&self.builder, total, ty_al)?;
                self.builder
                    .build_call(
                        self.alloc_fns.dealloc,
                        &[ptr.into(), total.into(), ty_al.into()],
                        "",
                    )
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::MemRead(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let base_ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                let val = self
                    .builder
                    .build_load(elem_ty, elem_ptr, "mread")
                    .map_err(b_err)?;
                Ok(Some(val))
            }
            Builtin::MemWrite(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                let base_ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "p")
                    .map_err(b_err)?;
                let elem_ty = self.lower_ty(ty);
                let elem_ptr = unsafe {
                    self.builder
                        .build_gep(elem_ty, base_ptr, &[idx], "ep")
                        .map_err(b_err)?
                };
                self.eval_builtin_store_into(args, 2, elem_ptr)?;
                Ok(None)
            }
            Builtin::MemDropInPlace(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let idx = self.eval_builtin_val(args, 1)?.into_int_value();
                if self.mir.ty_needs_drop(ty) {
                    let base_ptr = self
                        .builder
                        .build_int_to_ptr(addr, ptr_t, "p")
                        .map_err(b_err)?;
                    let elem_ty = self.lower_ty(ty);
                    let elem_ptr = unsafe {
                        self.builder
                            .build_gep(elem_ty, base_ptr, &[idx], "ep")
                            .map_err(b_err)?
                    };
                    self.emit_drop_in_place(elem_ptr, ty)?;
                }
                Ok(None)
            }
            Builtin::MemForget(_) => {
                let _ = self.eval_builtin_val_opt(args, 0)?;
                Ok(None)
            }
            Builtin::MemCopyNonoverlapping(ty) | Builtin::MemCopy(ty) => {
                let s_addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let d_addr = self.eval_builtin_val(args, 1)?.into_int_value();
                let count = self.eval_builtin_val(args, 2)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let bytes = self
                    .builder
                    .build_int_mul(count, elem_sz, "copy.bytes")
                    .map_err(b_err)?;
                let s_ptr = self
                    .builder
                    .build_int_to_ptr(s_addr, ptr_t, "sp")
                    .map_err(b_err)?;
                let d_ptr = self
                    .builder
                    .build_int_to_ptr(d_addr, ptr_t, "dp")
                    .map_err(b_err)?;
                if matches!(builtin, Builtin::MemCopyNonoverlapping(_)) {
                    self.builder
                        .build_memcpy(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                } else {
                    self.builder
                        .build_memmove(d_ptr, 1, s_ptr, 1, bytes)
                        .map_err(b_err)?;
                }
                Ok(None)
            }
            Builtin::MemZero(ty) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let count = self.eval_builtin_val(args, 1)?.into_int_value();
                let elem_sz = self.ty_size_i64(ty);
                let bytes = self
                    .builder
                    .build_int_mul(count, elem_sz, "zero.bytes")
                    .map_err(b_err)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "zp")
                    .map_err(b_err)?;
                self.builder
                    .build_memset(ptr, 1, self.ctx.i8_type().const_zero(), bytes)
                    .map_err(b_err)?;
                Ok(None)
            }
            Builtin::StrPtr | Builtin::SlicePtr(_) | Builtin::SliceMutPtr(_) => {
                let fat = self.eval_builtin_val(args, 0)?.into_struct_value();
                let ptr = self
                    .builder
                    .build_extract_value(fat, 0, "fat.ptr")
                    .map_err(b_err)?
                    .into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(ptr, i64_t, "fat.addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::StrLen | Builtin::SliceLen(_) | Builtin::SliceMutLen(_) => {
                let fat = self.eval_builtin_val(args, 0)?.into_struct_value();
                let len = self
                    .builder
                    .build_extract_value(fat, 1, "fat.len")
                    .map_err(b_err)?;
                Ok(Some(len))
            }
            Builtin::StrFromParts
            | Builtin::SliceFromParts(_)
            | Builtin::SliceMutFromParts(_) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let len = self.eval_builtin_val(args, 1)?.into_int_value();
                let ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "fp")
                    .map_err(b_err)?;
                let fat_ty = self.fat_ptr_type();
                let mut fat = fat_ty.get_undef();
                fat = self
                    .builder
                    .build_insert_value(fat, ptr, 0, "fat0")
                    .map_err(b_err)?
                    .into_struct_value();
                fat = self
                    .builder
                    .build_insert_value(fat, len, 1, "fat1")
                    .map_err(b_err)?
                    .into_struct_value();
                Ok(Some(fat.into()))
            }
            Builtin::BitAndU64 | Builtin::BitAndU8 | Builtin::BitAndBool => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(self.builder.build_and(l, r, "band").map_err(b_err)?.into()))
            }
            Builtin::BitOrU64 | Builtin::BitOrU8 | Builtin::BitOrBool => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(self.builder.build_or(l, r, "bor").map_err(b_err)?.into()))
            }
            Builtin::BoolToU8 => {
                let v = self.eval_builtin_val(args, 0)?.into_int_value();
                Ok(Some(
                    self.builder
                        .build_int_z_extend(v, self.ctx.i8_type(), "b2u8")
                        .map_err(b_err)?
                        .into(),
                ))
            }
            Builtin::BitXorU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(self.builder.build_xor(l, r, "bxor").map_err(b_err)?.into()))
            }
            Builtin::BitShlU64 | Builtin::BitShlU8 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder.build_left_shift(l, r, "shl").map_err(b_err)?.into(),
                ))
            }
            Builtin::BitShrU64 | Builtin::BitShrU8 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder
                        .build_right_shift(l, r, false, "lshr")
                        .map_err(b_err)?
                        .into(),
                ))
            }
            Builtin::WrappingMulU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder.build_int_mul(l, r, "wmul").map_err(b_err)?.into(),
                ))
            }
            Builtin::WrappingAddU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                Ok(Some(
                    self.builder.build_int_add(l, r, "wadd").map_err(b_err)?.into(),
                ))
            }
            Builtin::Abort => {
                self.emit_stop("aborted", &[])?;
                Ok(None)
            }
            Builtin::FmtF64Buf => {
                let val = self.eval_builtin_val(args, 0)?;
                let prec = self.eval_builtin_val(args, 1)?.into_int_value();
                let dst_addr = self.eval_builtin_val(args, 2)?.into_int_value();
                let cap = self.eval_builtin_val(args, 3)?.into_int_value();
                let dst_ptr = self
                    .builder
                    .build_int_to_ptr(dst_addr, ptr_t, "f64.dst")
                    .map_err(b_err)?;
                let i32_t = self.ctx.i32_type();
                let has_prec = self
                    .builder
                    .build_int_compare(IntPredicate::SGE, prec, i32_t.const_zero(), "has_prec")
                    .map_err(b_err)?;
                let fn_val = self.current_fn();
                let prec_bb = self.ctx.append_basic_block(fn_val, "fmtf.prec");
                let def_bb = self.ctx.append_basic_block(fn_val, "fmtf.def");
                let merge_bb = self.ctx.append_basic_block(fn_val, "fmtf.merge");
                let res_slot = self.build_entry_alloca(i32_t.into(), "fmtf.n")?;
                self.builder
                    .build_conditional_branch(has_prec, prec_bb, def_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(prec_bb);
                let fmt_p = self
                    .builder
                    .build_global_string_ptr("%.*f", "fmt_f64_p")
                    .map_err(b_err)?;
                let n1 = self
                    .builder
                    .build_call(
                        self.snprintf,
                        &[
                            dst_ptr.into(),
                            cap.into(),
                            fmt_p.as_pointer_value().into(),
                            prec.into(),
                            val.into(),
                        ],
                        "sn1",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                self.builder.build_store(res_slot, n1).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(def_bb);
                let fmt_g = self
                    .builder
                    .build_global_string_ptr("%g", "fmt_f64_g")
                    .map_err(b_err)?;
                let n2 = self
                    .builder
                    .build_call(
                        self.snprintf,
                        &[
                            dst_ptr.into(),
                            cap.into(),
                            fmt_g.as_pointer_value().into(),
                            val.into(),
                        ],
                        "sn2",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                self.builder.build_store(res_slot, n2).map_err(b_err)?;
                self.builder
                    .build_unconditional_branch(merge_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(merge_bb);
                let n_i32 = self
                    .builder
                    .build_load(i32_t, res_slot, "fmtf.nv")
                    .map_err(b_err)?
                    .into_int_value();
                let is_neg = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, n_i32, i32_t.const_zero(), "neg")
                    .map_err(b_err)?;
                let clamped_i32 = self
                    .builder
                    .build_select(is_neg, i32_t.const_zero(), n_i32, "nn")
                    .map_err(b_err)?
                    .into_int_value();
                let n_i64 = self
                    .builder
                    .build_int_z_extend(clamped_i32, i64_t, "n64")
                    .map_err(b_err)?;
                Ok(Some(n_i64.into()))
            }
            Builtin::IoArgc => {
                let i32_t = self.ctx.i32_type();
                let argc = self
                    .builder
                    .build_load(i32_t, self.g_argc.as_pointer_value(), "argc")
                    .map_err(b_err)?
                    .into_int_value();
                let is_neg = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, argc, i32_t.const_zero(), "neg")
                    .map_err(b_err)?;
                let safe = self
                    .builder
                    .build_select(is_neg, i32_t.const_zero(), argc, "argc.s")
                    .map_err(b_err)?
                    .into_int_value();
                let out = self
                    .builder
                    .build_int_z_extend(safe, i64_t, "argc.u")
                    .map_err(b_err)?;
                Ok(Some(out.into()))
            }
            Builtin::IoArgvAt => {
                let idx = self.eval_builtin_val(args, 0)?.into_int_value();
                let argv = self
                    .builder
                    .build_load(ptr_t, self.g_argv.as_pointer_value(), "argv")
                    .map_err(b_err)?
                    .into_pointer_value();
                let slot_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(ptr_t, argv, &[idx], "argv.p")
                        .map_err(b_err)?
                };
                let cstr = self
                    .builder
                    .build_load(ptr_t, slot_ptr, "argv.s")
                    .map_err(b_err)?
                    .into_pointer_value();
                let len = self
                    .builder
                    .build_call(self.strlen, &[cstr.into()], "argv.l")
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();
                Ok(Some(self.build_fat_ptr(cstr, len)?))
            }
            Builtin::SimdMatchU8x16 => {
                let ptr = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let byte = self.eval_builtin_val(args, 1)?.into_int_value();
                let v16i8 = self.ctx.i8_type().vec_type(16);
                let load_inst = self
                    .builder
                    .build_load(v16i8, ptr, "simd.v")
                    .map_err(b_err)?;
                if let Some(inst) = load_inst.as_instruction_value() {
                    let _ = inst.set_alignment(1);
                }
                let loaded = load_inst.into_vector_value();
                // Splat `byte` into `<16 x i8>`
                let mut splat = v16i8.get_undef();
                let i32_t = self.ctx.i32_type();
                splat = self
                    .builder
                    .build_insert_element(splat, byte, i32_t.const_zero(), "splat0")
                    .map_err(b_err)?;
                let zero_mask = i32_t.vec_type(16).const_zero();
                let splatted = self
                    .builder
                    .build_shuffle_vector(splat, v16i8.get_undef(), zero_mask, "splat")
                    .map_err(b_err)?;
                let cmp = self
                    .builder
                    .build_int_compare(IntPredicate::EQ, loaded, splatted, "simd.eq")
                    .map_err(b_err)?;
                let mask16 = self
                    .builder
                    .build_bit_cast(cmp, self.ctx.i16_type(), "simd.m16")
                    .map_err(b_err)?
                    .into_int_value();
                let mask32 = self
                    .builder
                    .build_int_z_extend(mask16, i32_t, "simd.m32")
                    .map_err(b_err)?;
                Ok(Some(mask32.into()))
            }
            Builtin::CtzU32 | Builtin::CtzU64 => {
                let x = self.eval_builtin_val(args, 0)?.into_int_value();
                let is_64 = matches!(builtin, Builtin::CtzU64);
                let (cttz, zero_is_poison) = if is_64 { (self.llvm_cttz_i64, false) } else { (self.llvm_cttz_i32, true) };
                let res = self
                    .builder
                    .build_call(
                        cttz,
                        &[x.into(), self.ctx.bool_type().const_int(zero_is_poison as u64, false).into()],
                        "ctz",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                Ok(Some(res))
            }
            Builtin::MemReadU64Unaligned => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let off = self.eval_builtin_val(args, 1)?.into_int_value();
                let sum = self
                    .builder
                    .build_int_add(addr, off, "u64.addr")
                    .map_err(b_err)?;
                let ptr = self
                    .builder
                    .build_int_to_ptr(sum, ptr_t, "u64.p")
                    .map_err(b_err)?;
                let val = self
                    .builder
                    .build_load(i64_t, ptr, "u64.v")
                    .map_err(b_err)?;
                if let Some(inst) = val.as_instruction_value() {
                    let _ = inst.set_alignment(1);
                }
                Ok(Some(val))
            }
            Builtin::IoWriteStderrBytes => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let total_len = self.eval_builtin_val(args, 1)?.into_int_value();
                let base_ptr = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "wb.p")
                    .map_err(b_err)?;
                let i32_t = self.ctx.i32_type();
                let stderr = i32_t.const_int(2, false);
                let fn_val = self.current_fn();
                let entry_bb = self.builder.get_insert_block().unwrap();
                let loop_bb = self.ctx.append_basic_block(fn_val, "wb.loop");
                let done_bb = self.ctx.append_basic_block(fn_val, "wb.done");
                let has_any = self
                    .builder
                    .build_int_compare(IntPredicate::UGT, total_len, i64_t.const_zero(), "wb.any")
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(has_any, loop_bb, done_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(loop_bb);
                let off_phi = self.builder.build_phi(i64_t, "wb.off").map_err(b_err)?;
                off_phi.add_incoming(&[(&i64_t.const_zero(), entry_bb)]);
                let off = off_phi.as_basic_value().into_int_value();
                let rem = self
                    .builder
                    .build_int_sub(total_len, off, "wb.rem")
                    .map_err(b_err)?;
                let max_chunk = i64_t.const_int(1 << 30, false);
                let is_big = self
                    .builder
                    .build_int_compare(IntPredicate::UGT, rem, max_chunk, "wb.big")
                    .map_err(b_err)?;
                let chunk = self
                    .builder
                    .build_select(is_big, max_chunk, rem, "wb.chunk")
                    .map_err(b_err)?
                    .into_int_value();
                let cur_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(self.ctx.i8_type(), base_ptr, &[off], "wb.cp")
                        .map_err(b_err)?
                };
                #[cfg(windows)]
                let written = {
                    let chunk_i32 = self
                        .builder
                        .build_int_truncate(chunk, i32_t, "wb.c32")
                        .map_err(b_err)?;
                    let w32 = self
                        .builder
                        .build_call(
                            self.os_write,
                            &[stderr.into(), cur_ptr.into(), chunk_i32.into()],
                            "wb.w",
                        )
                        .map_err(b_err)?
                        .try_as_basic_value()
                        .basic()
                        .unwrap()
                        .into_int_value();
                    self.builder
                        .build_int_s_extend(w32, i64_t, "wb.w64")
                        .map_err(b_err)?
                };
                #[cfg(not(windows))]
                let written = self
                    .builder
                    .build_call(
                        self.os_write,
                        &[stderr.into(), cur_ptr.into(), chunk.into()],
                        "wb.w",
                    )
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap()
                    .into_int_value();

                let ok = self
                    .builder
                    .build_int_compare(IntPredicate::SGT, written, i64_t.const_zero(), "wb.ok")
                    .map_err(b_err)?;
                let next_off = self
                    .builder
                    .build_int_add(off, written, "wb.next")
                    .map_err(b_err)?;
                let more = self
                    .builder
                    .build_int_compare(IntPredicate::ULT, next_off, total_len, "wb.more")
                    .map_err(b_err)?;
                let cont = self
                    .builder
                    .build_and(ok, more, "wb.cont")
                    .map_err(b_err)?;
                off_phi.add_incoming(&[(&next_off, loop_bb)]);
                self.builder
                    .build_conditional_branch(cont, loop_bb, done_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(done_bb);
                Ok(None)
            }
            Builtin::IoStdinBuf => {
                let name = "__ks_stdin";
                let buf = self.module.get_global(name).unwrap_or_else(|| {
                    let ty = self.ctx.i8_type().array_type(STDIN_BUF);
                    let g = self.module.add_global(ty, None, name);
                    g.set_linkage(Linkage::Private);
                    g.set_alignment(64);
                    g.set_initializer(&ty.const_zero());
                    g
                });
                let addr = self.builder.build_ptr_to_int(buf.as_pointer_value(), i64_t, "stdin.a").map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::HashSeed => {
                let seed = self
                    .builder
                    .build_load(i64_t, self.g_hash_seed.as_pointer_value(), "hseed")
                    .map_err(b_err)?;
                Ok(Some(seed))
            }
            Builtin::FoldedMulU64 => {
                let (l, r) = self.lower_two_ints(args)?;
                let i128_t = self.ctx.i128_type();
                let l128 = self
                    .builder
                    .build_int_z_extend(l, i128_t, "fm.l")
                    .map_err(b_err)?;
                let r128 = self
                    .builder
                    .build_int_z_extend(r, i128_t, "fm.r")
                    .map_err(b_err)?;
                let prod = self
                    .builder
                    .build_int_mul(l128, r128, "fm.p")
                    .map_err(b_err)?;
                let lo = self
                    .builder
                    .build_int_truncate(prod, i64_t, "fm.lo")
                    .map_err(b_err)?;
                let hi128 = self
                    .builder
                    .build_right_shift(prod, i128_t.const_int(64, false), false, "fm.hi128")
                    .map_err(b_err)?;
                let hi = self
                    .builder
                    .build_int_truncate(hi128, i64_t, "fm.hi")
                    .map_err(b_err)?;
                let folded = self.builder.build_xor(lo, hi, "fm.x").map_err(b_err)?;
                Ok(Some(folded.into()))
            }
            Builtin::PtrNull(_) => Ok(Some(ptr_t.const_null().into())),
            Builtin::PtrFromAddr(_) => {
                let addr = self.eval_builtin_val(args, 0)?.into_int_value();
                let p = self
                    .builder
                    .build_int_to_ptr(addr, ptr_t, "ptr.fa")
                    .map_err(b_err)?;
                Ok(Some(p.into()))
            }
            Builtin::PtrAddr(_) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let addr = self
                    .builder
                    .build_ptr_to_int(p, i64_t, "ptr.addr")
                    .map_err(b_err)?;
                Ok(Some(addr.into()))
            }
            Builtin::PtrIsNull(_) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let is_null = self
                    .builder
                    .build_is_null(p, "ptr.null")
                    .map_err(b_err)?;
                Ok(Some(is_null.into()))
            }
            Builtin::PtrCast(_, _) => {
                // LLVM opaque pointers: cast is a no-op at IR level.
                let p = self.eval_builtin_val(args, 0)?;
                Ok(Some(p))
            }
            Builtin::PtrRead(elem_ty) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let llvm_t = self.lower_ty(elem_ty);
                let val = self.builder.build_load(llvm_t, p, "ptr.rd").map_err(b_err)?;
                Ok(Some(val))
            }
            Builtin::PtrWrite(_) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let v = self
                    .eval_builtin_val_opt(args, 1)?
                    .unwrap_or_else(|| self.ctx.i8_type().const_zero().into());
                self.builder.build_store(p, v).map_err(b_err)?;
                Ok(None)
            }
            Builtin::PtrOffset(elem_ty) => {
                let p = self.eval_builtin_val(args, 0)?.into_pointer_value();
                let n = self.eval_builtin_val(args, 1)?.into_int_value();
                let llvm_t = self.lower_ty(elem_ty);
                let out = unsafe {
                    self.builder
                        .build_in_bounds_gep(llvm_t, p, &[n], "ptr.off")
                        .map_err(b_err)?
                };
                Ok(Some(out.into()))
            }
            Builtin::PtrOf(_) => {
                let p = self.eval_builtin_ptr(args, 0)?;
                Ok(Some(p.into()))
            }
            Builtin::ThreadJoin
            | Builtin::MutexLock
            | Builtin::MutexTryLock
            | Builtin::MutexUnlock
            | Builtin::FutexWait
            | Builtin::FutexWakeOne
            | Builtin::SpinHint
            | Builtin::ThreadYield
            | Builtin::FutexWakeAll
            | Builtin::RwLockNew
            | Builtin::RwLockRead
            | Builtin::RwLockWrite
            | Builtin::RwLockUnlockRead
            | Builtin::RwLockUnlockWrite
            | Builtin::RwLockFree
            | Builtin::SyncAddrOf(_)
            | Builtin::AtomicLoad(_)
            | Builtin::AtomicFence
            | Builtin::AtomicStore(_)
            | Builtin::AtomicSwap(_)
            | Builtin::AtomicFetchAdd(_)
            | Builtin::AtomicFetchSub(_)
            | Builtin::AtomicCmpXchg(_) => self.lower_sync_builtin(builtin, args),
            Builtin::ParSetThreads
            | Builtin::ParNumThreads
            | Builtin::TaskGroupNew
            | Builtin::TaskGroupWait => self.lower_pool_builtin(builtin, args),
            Builtin::SimdHasAvx2
            | Builtin::PopcntU32
            | Builtin::SimdLoadU32x8
            | Builtin::SimdStoreU32x8
            | Builtin::SimdPermuteU32x8 => self.lower_simd_builtin(builtin, args),
            _ => unreachable!("unexpected builtin in lower_stage2_builtin: {builtin:?}"),
        }
    }

    fn lower_two_ints(
        &mut self,
        args: super::BuiltinArgs<'_, 'ctx>,
    ) -> Result<(IntValue<'ctx>, IntValue<'ctx>), CodegenError> {
        let l = self.eval_builtin_val(args, 0)?.into_int_value();
        let r = self.eval_builtin_val(args, 1)?.into_int_value();
        Ok((l, r))
    }
}
