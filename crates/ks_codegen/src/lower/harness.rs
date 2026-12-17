use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::Module;
use inkwell::values::{FunctionValue, GlobalValue};
use inkwell::AddressSpace;

use ks_sema::HirModule;

use crate::CodegenError;

use super::b_err;

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_entry_point<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    hir: &HirModule,
    fn_values: &[FunctionValue<'ctx>],
    main_fn_val: Option<FunctionValue<'ctx>>,
    printf: FunctionValue<'ctx>,
    g_argc: GlobalValue<'ctx>,
    g_argv: GlobalValue<'ctx>,
    test_mode: bool,
) -> Result<(), CodegenError> {
    let i32_t = ctx.i32_type();
    let ptr_t = ctx.ptr_type(AddressSpace::default());

    if test_mode {
        let c_main = module.add_function(
            "main",
            i32_t.fn_type(&[i32_t.into(), ptr_t.into()], false),
            None,
        );
        let entry = ctx.append_basic_block(c_main, "entry");
        builder.position_at_end(entry);
        emit_windows_binary_stdout(ctx, module, builder)?;

        let mut test_count = 0usize;
        for (idx, f) in hir.functions.iter().enumerate() {
            if f.is_test {
                builder.build_call(fn_values[idx], &[], "").map_err(b_err)?;
                let msg = format!("test {} ... ok\n", f.name);
                let g = builder
                    .build_global_string_ptr(&msg, "tmsg")
                    .map_err(b_err)?;
                builder
                    .build_call(printf, &[g.as_pointer_value().into()], "")
                    .map_err(b_err)?;
                test_count += 1;
            }
        }
        let summary = format!("test result: ok. {test_count} passed; 0 failed\n");
        let gs = builder
            .build_global_string_ptr(&summary, "tsum")
            .map_err(b_err)?;
        builder
            .build_call(printf, &[gs.as_pointer_value().into()], "")
            .map_err(b_err)?;
        builder
            .build_return(Some(&i32_t.const_zero()))
            .map_err(b_err)?;
    } else if let Some(ks_main) = main_fn_val {
        let c_main = module.add_function(
            "main",
            i32_t.fn_type(&[i32_t.into(), ptr_t.into()], false),
            None,
        );
        let entry = ctx.append_basic_block(c_main, "entry");
        builder.position_at_end(entry);
        emit_windows_binary_stdout(ctx, module, builder)?;

        let argc = c_main.get_nth_param(0).unwrap();
        let argv = c_main.get_nth_param(1).unwrap();
        builder
            .build_store(g_argc.as_pointer_value(), argc)
            .map_err(b_err)?;
        builder
            .build_store(g_argv.as_pointer_value(), argv)
            .map_err(b_err)?;
        builder.build_call(ks_main, &[], "").map_err(b_err)?;
        builder
            .build_return(Some(&i32_t.const_zero()))
            .map_err(b_err)?;
    }

    Ok(())
}

fn emit_windows_binary_stdout<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
) -> Result<(), CodegenError> {
    #[cfg(windows)]
    {
        let i32_t = ctx.i32_type();
        // Put stdout (fd 1) in binary mode (_O_BINARY = 0x8000) so `\n` is not translated to `\r\n`.
        let setmode = module.add_function(
            "_setmode",
            i32_t.fn_type(&[i32_t.into(), i32_t.into()], false),
            None,
        );
        builder
            .build_call(
                setmode,
                &[
                    i32_t.const_int(1, false).into(),
                    i32_t.const_int(0x8000, false).into(),
                ],
                "",
            )
            .map_err(b_err)?;
    }
    #[cfg(not(windows))]
    {
        let _ = (ctx, module, builder);
    }
    Ok(())
}
