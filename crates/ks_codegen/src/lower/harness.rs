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
    g_hash_seed: GlobalValue<'ctx>,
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
        emit_init_hash_seed(ctx, module, builder, g_hash_seed)?;

        let argc = c_main.get_nth_param(0).unwrap();
        let argv = c_main.get_nth_param(1).unwrap();
        builder
            .build_store(g_argc.as_pointer_value(), argc)
            .map_err(b_err)?;
        builder
            .build_store(g_argv.as_pointer_value(), argv)
            .map_err(b_err)?;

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

impl<'a, 'ctx> super::Lowerer<'a, 'ctx> {
    pub(super) fn lower_arg_i64(
        &mut self,
        args: &'a [ks_sema::HirArg],
    ) -> Result<Option<inkwell::values::BasicValueEnum<'ctx>>, crate::CodegenError> {
        let ks_sema::HirArg::Value(idx_e) = &args[0] else { unreachable!() };
        let ks_sema::HirArg::Value(def_e) = &args[1] else { unreachable!() };
        let idx = self.lower_expr(idx_e)?.unwrap().into_int_value();
        let def = self.lower_expr(def_e)?.unwrap().into_int_value();

        let i32_t = self.ctx.i32_type();
        let i64_t = self.ctx.i64_type();
        let ptr_t = self.ctx.ptr_type(inkwell::AddressSpace::default());

        let argc_i32 = self
            .builder
            .build_load(i32_t, self.g_argc.as_pointer_value(), "argc")
            .map_err(super::b_err)?
            .into_int_value();
        let argc_i64 = self
            .builder
            .build_int_s_extend(argc_i32, i64_t, "argc64")
            .map_err(super::b_err)?;
        let has_arg = self
            .builder
            .build_int_compare(inkwell::IntPredicate::SLT, idx, argc_i64, "has_arg")
            .map_err(super::b_err)?;

        let fn_val = self.current_fn();
        let parse_bb = self.ctx.append_basic_block(fn_val, "arg.parse");
        let def_bb = self.ctx.append_basic_block(fn_val, "arg.def");
        let merge_bb = self.ctx.append_basic_block(fn_val, "arg.merge");
        let slot = self.build_entry_alloca(i64_t.into(), "arg.res")?;

        self.builder
            .build_conditional_branch(has_arg, parse_bb, def_bb)
            .map_err(super::b_err)?;

        self.builder.position_at_end(parse_bb);
        let argv = self
            .builder
            .build_load(ptr_t, self.g_argv.as_pointer_value(), "argv")
            .map_err(super::b_err)?
            .into_pointer_value();
        let arg_ptr_ptr = unsafe {
            self.builder
                .build_in_bounds_gep(ptr_t, argv, &[idx], "argv_i")
                .map_err(super::b_err)?
        };
        let arg_str = self
            .builder
            .build_load(ptr_t, arg_ptr_ptr, "arg_str")
            .map_err(super::b_err)?;
        let parsed = self
            .builder
            .build_call(
                self.strtoll,
                &[
                    arg_str.into(),
                    ptr_t.const_null().into(),
                    i32_t.const_int(10, false).into(),
                ],
                "parsed",
            )
            .map_err(super::b_err)?
            .try_as_basic_value()
            .basic()
            .unwrap();
        self.builder.build_store(slot, parsed).map_err(super::b_err)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(super::b_err)?;

        self.builder.position_at_end(def_bb);
        self.builder.build_store(slot, def).map_err(super::b_err)?;
        self.builder
            .build_unconditional_branch(merge_bb)
            .map_err(super::b_err)?;

        self.builder.position_at_end(merge_bb);
        let res = self
            .builder
            .build_load(i64_t, slot, "arg.val")
            .map_err(super::b_err)?;
        Ok(Some(res))
    }
}
