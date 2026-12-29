mod alloc;
mod builtins;
mod par;
mod sync;

use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::values::PointerValue;
use inkwell::AddressSpace;

use super::{b_err, types, BuiltinArgs, Lowerer};
use crate::CodegenError;

pub(super) use self::alloc::{elems_align, emit_allocator_fns, AllocFns};
pub(super) use self::sync::{emit_sync_fns, SyncFns};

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
