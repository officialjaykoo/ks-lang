//! `print` and `println`: the bytes of the text, as many as there are, through the `stdout` of C.

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::values::{FunctionValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use super::super::b_err;
use crate::CodegenError;

/// A line with fewer bytes is copied, to be written with its end in one call. That is faster than
/// two calls, and a terminal gets it in one piece.
const SHORT_LINE: u32 = 512;

/// The most bytes that a console gets in one call: it may not take all of a longer text.
const MOST_AT_ONCE: u64 = 4096;

/// Both take a pointer and a length.
#[derive(Clone, Copy)]
pub(in crate::lower) struct PrintFns<'ctx> {
    pub(in crate::lower) print: FunctionValue<'ctx>,
    pub(in crate::lower) println: FunctionValue<'ctx>,
}

pub(in crate::lower) fn emit_print_fns<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
) -> Result<PrintFns<'ctx>, CodegenError> {
    let (ptr_t, i64_t, i8_t, void) = (ctx.ptr_type(AddressSpace::default()), ctx.i64_type(), ctx.i8_type(), ctx.void_type());
    let fwrite_ty = i64_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), ptr_t.into()], false);
    let fwrite = module.add_function("fwrite", fwrite_ty, None);
    let one_stream = void.fn_type(&[ptr_t.into()], false);
    let (lock, unlock) = if cfg!(windows) { ("_lock_file", "_unlock_file") } else { ("flockfile", "funlockfile") };
    let lock = module.add_function(lock, one_stream, None);
    let unlock = module.add_function(unlock, one_stream, None);
    let one = i64_t.const_int(1, false);

    let start = |name: &str| {
        let f = module.add_function(name, void.fn_type(&[ptr_t.into(), i64_t.into()], false), Some(Linkage::Private));
        for attribute in ["noinline", "nounwind"] {
            let id = Attribute::get_named_enum_kind_id(attribute);
            f.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(id, 0));
        }
        builder.position_at_end(ctx.append_basic_block(f, "entry"));
        let text = f.get_nth_param(0).expect("the text").into_pointer_value();
        (f, text, f.get_nth_param(1).expect("its length").into_int_value())
    };

    let (print, text, len) = start("__ks_print");
    let file = stdout(ctx, module, builder)?;
    if cfg!(windows) {
        // `stdout` has no buffer for a console there, and `fwrite` makes two system calls.
        let i32_t = ctx.i32_type();
        let isatty = module.add_function("_isatty", i32_t.fn_type(&[i32_t.into()], false), None);
        let flush = module.get_function("fflush").expect("declared with the module");
        let write = module.get_function("_write").expect("declared with the module");
        let (console, stream) = (ctx.append_basic_block(print, "console"), ctx.append_basic_block(print, "stream"));
        let number = i32_t.const_int(1, false);
        let is_console = builder.build_call(isatty, &[number.into()], "tty").map_err(b_err)?;
        let is_console = is_console.try_as_basic_value().basic().expect("a number").into_int_value();
        let is_console = builder.build_int_compare(IntPredicate::NE, is_console, i32_t.const_zero(), "is.tty").map_err(b_err)?;
        let most = i64_t.const_int(MOST_AT_ONCE, false);
        let fits = builder.build_int_compare(IntPredicate::ULE, len, most, "fits").map_err(b_err)?;
        let direct = builder.build_and(is_console, fits, "direct").map_err(b_err)?;
        builder.build_conditional_branch(direct, console, stream).map_err(b_err)?;

        builder.position_at_end(console);
        builder.build_call(lock, &[file.into()], "").map_err(b_err)?;
        builder.build_call(flush, &[file.into()], "").map_err(b_err)?;
        let count = builder.build_int_truncate(len, i32_t, "count").map_err(b_err)?;
        builder.build_call(write, &[number.into(), text.into(), count.into()], "").map_err(b_err)?;
        builder.build_call(unlock, &[file.into()], "").map_err(b_err)?;
        builder.build_return(None).map_err(b_err)?;
        builder.position_at_end(stream);
    }
    builder.build_call(fwrite, &[text.into(), one.into(), len.into(), file.into()], "").map_err(b_err)?;
    builder.build_return(None).map_err(b_err)?;

    let (println, text, len) = start("__ks_println");
    let line = builder.build_alloca(i8_t.array_type(SHORT_LINE), "line").map_err(b_err)?;
    let (short, long) = (ctx.append_basic_block(println, "short"), ctx.append_basic_block(println, "long"));
    let most = i64_t.const_int(SHORT_LINE.into(), false);
    let is_short = builder.build_int_compare(IntPredicate::ULT, len, most, "is.short").map_err(b_err)?;
    builder.build_conditional_branch(is_short, short, long).map_err(b_err)?;

    builder.position_at_end(short);
    builder.build_memcpy(line, 1, text, 1, len).map_err(|e| CodegenError(e.to_string()))?;
    let end = unsafe { builder.build_gep(i8_t, line, &[len], "end") }.map_err(b_err)?;
    builder.build_store(end, i8_t.const_int(b'\n'.into(), false)).map_err(b_err)?;
    let size = builder.build_int_add(len, one, "size").map_err(b_err)?;
    builder.build_call(print, &[line.into(), size.into()], "").map_err(b_err)?;
    builder.build_return(None).map_err(b_err)?;

    // No other thread may write between a line and its end.
    builder.position_at_end(long);
    let file = stdout(ctx, module, builder)?;
    let end = builder.build_global_string_ptr("\n", "line.end").map_err(b_err)?.as_pointer_value();
    builder.build_call(lock, &[file.into()], "").map_err(b_err)?;
    builder.build_call(fwrite, &[text.into(), one.into(), len.into(), file.into()], "").map_err(b_err)?;
    builder.build_call(fwrite, &[end.into(), one.into(), one.into(), file.into()], "").map_err(b_err)?;
    builder.build_call(unlock, &[file.into()], "").map_err(b_err)?;
    builder.build_return(None).map_err(b_err)?;
    Ok(PrintFns { print, println })
}

/// The `stdout` of C: the result of a function in UCRT, and a variable elsewhere.
fn stdout<'ctx>(ctx: &'ctx Context, module: &Module<'ctx>, builder: &Builder<'ctx>) -> Result<PointerValue<'ctx>, CodegenError> {
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    if cfg!(windows) {
        let i32_t = ctx.i32_type();
        let streams = module
            .get_function("__acrt_iob_func")
            .unwrap_or_else(|| module.add_function("__acrt_iob_func", ptr_t.fn_type(&[i32_t.into()], false), None));
        let call = builder.build_call(streams, &[i32_t.const_int(1, false).into()], "stdout").map_err(b_err)?;
        return Ok(call.try_as_basic_value().basic().expect("a stream").into_pointer_value());
    }
    let name = if cfg!(target_os = "macos") { "__stdoutp" } else { "stdout" };
    let variable = module.get_global(name).unwrap_or_else(|| module.add_global(ptr_t, None, name));
    Ok(builder.build_load(ptr_t, variable.as_pointer_value(), "stdout").map_err(b_err)?.into_pointer_value())
}
