use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::values::{FunctionValue, GlobalValue};
use inkwell::AddressSpace;

use ks_mir::MirModule;

use crate::CodegenError;

use super::b_err;

/// What `ksc test` needs to name the test in which the program stops.
pub(super) struct TestFailure<'ctx> {
    /// Name of the running test.
    pub(super) current: GlobalValue<'ctx>,
}

impl<'ctx> TestFailure<'ctx> {
    pub(super) fn new(ctx: &'ctx Context, module: &Module<'ctx>) -> Self {
        let ptr_t = ctx.ptr_type(AddressSpace::default());
        let current = module.add_global(ptr_t, None, "__ks_test_name");
        current.set_linkage(Linkage::Private);
        current.set_initializer(&ptr_t.const_null());
        TestFailure { current }
    }

    fn start(&self, builder: &Builder<'ctx>, test: &str) -> Result<(), CodegenError> {
        let name = builder.build_global_string_ptr(test, "tname").map_err(b_err)?;
        builder
            .build_store(self.current.as_pointer_value(), name.as_pointer_value())
            .map_err(b_err)?;
        Ok(())
    }
}

/// What the program says to Windows: its texts for the system are UTF-8, whatever Windows has set. Without it a path or an argument that is
/// not ASCII is another one for `fopen`, `getenv` and `main`. It is a table of resources with one entry, a manifest, in the format of PE
/// files. The linker puts it next to those of other objects.
const MANIFEST: &str = r#".section .rsrc,"dr"
.p2align 3
.long 0, 0, 0, 0x10000, 24, 0x80000018
.long 0, 0, 0, 0x10000, 1, 0x80000030
.long 0, 0, 0, 0x10000, 1033, 72
.rva .Lks_manifest
.long .Lks_manifest_end - .Lks_manifest, 0, 0
.Lks_manifest:
.ascii "<assembly xmlns='urn:schemas-microsoft-com:asm.v1' manifestVersion='1.0'><application xmlns='urn:schemas-microsoft-com:asm.v3'><windowsSettings><activeCodePage xmlns='http://schemas.microsoft.com/SMI/2019/WindowsSettings'>UTF-8</activeCodePage></windowsSettings></application></assembly>"
.Lks_manifest_end:
.p2align 3
"#;

#[allow(clippy::too_many_arguments)]
pub(super) fn emit_entry_point<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    mir: &MirModule,
    fns: &super::Fns<'_, 'ctx>,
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
    if cfg!(windows) {
        module.set_inline_assembly(MANIFEST);
    }

    if let Some(failure) = test_failure {
        let c_main = module.add_function(
            "main",
            i32_t.fn_type(&[i32_t.into(), ptr_t.into()], false),
            None,
        );
        let entry = ctx.append_basic_block(c_main, "entry");
        builder.position_at_end(entry);
        emit_windows_binary_streams(ctx, module, builder)?;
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
        for (idx, f) in mir.functions.iter().enumerate() {
            if f.is_test {
                failure.start(builder, &f.name)?;
                builder.build_call(fns.get(idx), &[], "").map_err(b_err)?;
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
        emit_windows_binary_streams(ctx, module, builder)?;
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

fn emit_windows_binary_streams<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
) -> Result<(), CodegenError> {
    #[cfg(windows)]
    {
        let i32_t = ctx.i32_type();
        // Put stdin and stdout in binary mode (_O_BINARY = 0x8000): their bytes stay as they are.
        // A program can declare it too.
        let ty = i32_t.fn_type(&[i32_t.into(), i32_t.into()], false);
        let setmode = module.get_function("_setmode").unwrap_or_else(|| module.add_function("_setmode", ty, None));
        for file in [0, 1] {
            let args = [i32_t.const_int(file, false).into(), i32_t.const_int(0x8000, false).into()];
            builder.build_call(setmode, &args, "").map_err(b_err)?;
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (ctx, module, builder);
    }
    Ok(())
}
