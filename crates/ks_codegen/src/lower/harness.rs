use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::values::{FunctionValue, GlobalValue};
use inkwell::AddressSpace;

use ks_sema::{HirFn, HirModule};
use ks_syntax::Span;

use crate::CodegenError;

use super::b_err;
use super::debug::LineTable;

/// What `ksc test` prints when a test traps.
pub(super) struct TestFailure<'ctx> {
    /// Name of the running test.
    current: GlobalValue<'ctx>,
    report: FunctionValue<'ctx>,
    files: Vec<(String, LineTable)>,
}

impl<'ctx> TestFailure<'ctx> {
    pub(super) fn new(
        ctx: &'ctx Context,
        module: &Module<'ctx>,
        builder: &Builder<'ctx>,
        printf: FunctionValue<'ctx>,
        source_files: &[(String, String)],
    ) -> Result<Self, CodegenError> {
        let ptr_t = ctx.ptr_type(AddressSpace::default());
        let current = module.add_global(ptr_t, None, "__ks_test_name");
        current.set_linkage(Linkage::Private);
        current.set_initializer(&ptr_t.const_null());

        let void_fn = ctx.void_type().fn_type(&[ptr_t.into()], false);
        let report = module.add_function("__ks_test_failed", void_fn, Some(Linkage::Private));
        for name in ["cold", "noinline", "nounwind"] {
            let attr = ctx.create_enum_attribute(Attribute::get_named_enum_kind_id(name), 0);
            report.add_attribute(AttributeLoc::Function, attr);
        }
        let entry = ctx.append_basic_block(report, "entry");
        let print = ctx.append_basic_block(report, "print");
        let done = ctx.append_basic_block(report, "done");
        builder.position_at_end(entry);
        let name = builder
            .build_load(ptr_t, current.as_pointer_value(), "name")
            .map_err(b_err)?
            .into_pointer_value();
        // `@reference` checks run outside of a test.
        let no_test = builder.build_is_null(name, "no.test").map_err(b_err)?;
        builder.build_conditional_branch(no_test, done, print).map_err(b_err)?;
        builder.position_at_end(print);
        let fmt = builder.build_global_string_ptr("test %s ... FAILED %s\n", "tfail").map_err(b_err)?;
        let at = report.get_nth_param(0).unwrap();
        builder
            .build_call(printf, &[fmt.as_pointer_value().into(), name.into(), at.into()], "")
            .map_err(b_err)?;
        builder.build_unconditional_branch(done).map_err(b_err)?;
        builder.position_at_end(done);
        builder.build_return(None).map_err(b_err)?;

        let files = source_files.iter().map(|(path, src)| (path.clone(), LineTable::new(src))).collect();
        Ok(TestFailure { current, report, files })
    }

    fn start(&self, builder: &Builder<'ctx>, test: &str) -> Result<(), CodegenError> {
        let name = builder.build_global_string_ptr(test, "tname").map_err(b_err)?;
        builder
            .build_store(self.current.as_pointer_value(), name.as_pointer_value())
            .map_err(b_err)?;
        Ok(())
    }

    /// Reports a failure of the code at `span` in `f`.
    pub(super) fn report(&self, builder: &Builder<'ctx>, f: &HirFn, span: Span) -> Result<(), CodegenError> {
        let at = match f.mod_idx.and_then(|i| self.files.get(i)) {
            Some((path, lines)) => {
                let (line, col) = lines.line_col(span.start);
                format!("at {path}:{line}:{col}")
            }
            None => format!("in the standard library, in `{}`", f.name),
        };
        let at = builder.build_global_string_ptr(&at, "tat").map_err(b_err)?;
        builder
            .build_call(self.report, &[at.as_pointer_value().into()], "")
            .map_err(b_err)?;
        Ok(())
    }
}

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
    g_hash_seed: GlobalValue<'ctx>,
    test_failure: Option<&TestFailure<'ctx>>,
    ref_runners: &[(FunctionValue<'ctx>, FunctionValue<'ctx>)],
) -> Result<(), CodegenError> {
    let i32_t = ctx.i32_type();
    let ptr_t = ctx.ptr_type(AddressSpace::default());

    if let Some(failure) = test_failure {
        let c_main = module.add_function(
            "main",
            i32_t.fn_type(&[i32_t.into(), ptr_t.into()], false),
            None,
        );
        let entry = ctx.append_basic_block(c_main, "entry");
        builder.position_at_end(entry);
        emit_windows_binary_stdout(ctx, module, builder)?;
        emit_init_hash_seed(ctx, module, builder, g_hash_seed)?;

        let argc = c_main.get_nth_param(0).unwrap();
        let argv = c_main.get_nth_param(1).unwrap();
        builder
            .build_store(g_argc.as_pointer_value(), argc)
            .map_err(b_err)?;
        builder
            .build_store(g_argv.as_pointer_value(), argv)
            .map_err(b_err)?;

        super::reference::emit_ref_cli_dispatch(
            ctx,
            module,
            builder,
            argc.into_int_value(),
            argv.into_pointer_value(),
            ref_runners,
        )?;

        let mut test_count = 0usize;
        for (idx, f) in hir.functions.iter().enumerate() {
            if f.is_test {
                failure.start(builder, &f.name)?;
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
        emit_init_hash_seed(ctx, module, builder, g_hash_seed)?;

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

fn emit_init_hash_seed<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    g_hash_seed: GlobalValue<'ctx>,
) -> Result<(), CodegenError> {
    let i64_t = ctx.i64_type();
    let i128_t = ctx.i128_type();
    let ptr_t = ctx.ptr_type(AddressSpace::default());

    let time_fn = module.get_function("time").unwrap_or_else(|| {
        module.add_function("time", i64_t.fn_type(&[ptr_t.into()], false), None)
    });
    let clock_fn = module.get_function("clock").unwrap_or_else(|| {
        module.add_function("clock", i64_t.fn_type(&[], false), None)
    });

    let t = builder
        .build_call(time_fn, &[ptr_t.const_null().into()], "hs.t")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();
    let clk = builder
        .build_call(clock_fn, &[], "hs.c")
        .map_err(b_err)?
        .try_as_basic_value()
        .basic()
        .unwrap()
        .into_int_value();
    let stack_slot = builder.build_alloca(i64_t, "hs.sp").map_err(b_err)?;
    let sp_addr = builder
        .build_ptr_to_int(stack_slot, i64_t, "hs.spa")
        .map_err(b_err)?;
    let glob_addr = builder
        .build_ptr_to_int(g_hash_seed.as_pointer_value(), i64_t, "hs.ga")
        .map_err(b_err)?;

    let mut s = builder.build_xor(t, sp_addr, "hs.x1").map_err(b_err)?;
    s = builder.build_xor(s, glob_addr, "hs.x2").map_err(b_err)?;
    s = builder
        .build_int_add(s, i64_t.const_int(0x9e3779b97f4a7c15u64, false), "hs.a1")
        .map_err(b_err)?;

    // Two foldhash-style 128-bit folded-multiply avalanche rounds.
    for &c in &[0x2d358dccaa6c78a5u64, 0x8bb84b93962eacc9u64] {
        let s128 = builder
            .build_int_z_extend(s, i128_t, "hs.z1")
            .map_err(b_err)?;
        let c128 = i128_t.const_int(c, false);
        let prod = builder.build_int_mul(s128, c128, "hs.p").map_err(b_err)?;
        let lo = builder
            .build_int_truncate(prod, i64_t, "hs.lo")
            .map_err(b_err)?;
        let hi128 = builder
            .build_right_shift(prod, i128_t.const_int(64, false), false, "hs.hi128")
            .map_err(b_err)?;
        let hi = builder
            .build_int_truncate(hi128, i64_t, "hs.hi")
            .map_err(b_err)?;
        s = builder.build_xor(lo, hi, "hs.f").map_err(b_err)?;
        s = builder.build_xor(s, clk, "hs.xc").map_err(b_err)?;
    }
    let odd = builder
        .build_or(s, i64_t.const_int(1, false), "hs.odd")
        .map_err(b_err)?;
    builder
        .build_store(g_hash_seed.as_pointer_value(), odd)
        .map_err(b_err)?;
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
