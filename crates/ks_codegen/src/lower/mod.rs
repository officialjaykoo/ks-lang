mod builtins;
mod control;
mod enums;
mod exprs;
mod harness;
mod types;

use std::collections::HashMap;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, StructType};
use inkwell::values::{BasicValueEnum, FunctionValue, GlobalValue, PointerValue};
use inkwell::AddressSpace;

use ks_sema::{HirBlock, HirFn, HirModule, Ty};
use ks_syntax::ParamConv;

use crate::CodegenError;

pub(super) fn b_err(e: impl std::fmt::Display) -> CodegenError {
    CodegenError(format!("LLVM IR builder error: {e}"))
}

pub fn build_module<'ctx>(
    ctx: &'ctx Context,
    hir: &HirModule,
    name: &str,
    test_mode: bool,
) -> Result<Module<'ctx>, CodegenError> {
    let module = ctx.create_module(name);
    let builder = ctx.create_builder();
    let ptr_t = ctx.ptr_type(AddressSpace::default());
    let i32_t = ctx.i32_type();
    let i64_t = ctx.i64_type();
    let f64_t = ctx.f64_type();

    // Runtime C declarations
    let printf = module.add_function("printf", i32_t.fn_type(&[ptr_t.into()], true), None);
    let puts = module.add_function("puts", i32_t.fn_type(&[ptr_t.into()], false), None);
    let fopen = module.add_function("fopen", ptr_t.fn_type(&[ptr_t.into(), ptr_t.into()], false), None);
    let fwrite = module.add_function(
        "fwrite",
        i64_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), ptr_t.into()], false),
        None,
    );
    let fread = module.add_function(
        "fread",
        i64_t.fn_type(&[ptr_t.into(), i64_t.into(), i64_t.into(), ptr_t.into()], false),
        None,
    );
    let fseek = module.add_function(
        "fseek",
        i32_t.fn_type(&[ptr_t.into(), i64_t.into(), i32_t.into()], false),
        None,
    );
    let ftell = module.add_function("ftell", i64_t.fn_type(&[ptr_t.into()], false), None);
    let fclose = module.add_function("fclose", i32_t.fn_type(&[ptr_t.into()], false), None);
    let strlen = module.add_function("strlen", i64_t.fn_type(&[ptr_t.into()], false), None);
    let malloc = module.add_function("malloc", ptr_t.fn_type(&[i64_t.into()], false), None);
    let getchar = module.add_function("getchar", i32_t.fn_type(&[], false), None);
    let strtoll = module.add_function(
        "strtoll",
        i64_t.fn_type(&[ptr_t.into(), ptr_t.into(), i32_t.into()], false),
        None,
    );
    let llvm_sqrt_f64 =
        module.add_function("llvm.sqrt.f64", f64_t.fn_type(&[f64_t.into()], false), None);
    let llvm_trap = module.add_function("llvm.trap", ctx.void_type().fn_type(&[], false), None);

    // Private globals for CLI arguments
    let g_argc = module.add_global(i32_t, None, "__ks_argc");
    g_argc.set_linkage(Linkage::Private);
    g_argc.set_initializer(&i32_t.const_zero());

    let g_argv = module.add_global(ptr_t, None, "__ks_argv");
    g_argv.set_linkage(Linkage::Private);
    g_argv.set_initializer(&ptr_t.const_null());

    // Build LLVM struct and enum types
    let llvm_types = types::build_llvm_types(ctx, hir);

    // Declare all functions
    let noalias_id = Attribute::get_named_enum_kind_id("noalias");
    let readonly_id = Attribute::get_named_enum_kind_id("readonly");
    let nounwind_id = Attribute::get_named_enum_kind_id("nounwind");
    let mut fn_values: Vec<FunctionValue<'ctx>> = Vec::with_capacity(hir.functions.len());
    let mut main_fn_val: Option<FunctionValue<'ctx>> = None;

    for f in &hir.functions {
        let param_tys: Vec<BasicMetadataTypeEnum<'ctx>> = f
            .params
            .iter()
            .map(|p| {
                if matches!(p.conv, ParamConv::Inout) || p.ty.is_aggregate() {
                    ptr_t.into()
                } else {
                    types::lower_basic_ty(ctx, &p.ty, &llvm_types.structs, &llvm_types.enums).into()
                }
            })
            .collect();

        let fn_type = match &f.ret_ty {
            Ty::Unit => ctx.void_type().fn_type(&param_tys, false),
            other => types::lower_basic_ty(ctx, other, &llvm_types.structs, &llvm_types.enums)
                .fn_type(&param_tys, false),
        };

        let llvm_name = if f.name == "main" {
            "__ks_main"
        } else {
            f.name.as_str()
        };
        let fn_val = module.add_function(llvm_name, fn_type, Some(Linkage::Private));
        fn_val.add_attribute(
            AttributeLoc::Function,
            ctx.create_enum_attribute(nounwind_id, 0),
        );

        for (i, p) in f.params.iter().enumerate() {
            if matches!(p.conv, ParamConv::Inout) {
                let noalias = ctx.create_enum_attribute(noalias_id, 0);
                fn_val.add_attribute(AttributeLoc::Param(i as u32), noalias);
            } else if p.ty.is_aggregate() {
                let noalias = ctx.create_enum_attribute(noalias_id, 0);
                let readonly = ctx.create_enum_attribute(readonly_id, 0);
                fn_val.add_attribute(AttributeLoc::Param(i as u32), noalias);
                fn_val.add_attribute(AttributeLoc::Param(i as u32), readonly);
            }
        }

        if f.name == "main" {
            main_fn_val = Some(fn_val);
        }
        fn_values.push(fn_val);
    }

    // Lower function bodies
    let mut lowerer = Lowerer {
        ctx,
        builder: &builder,
        hir,
        struct_types: &llvm_types.structs,
        enum_types: &llvm_types.enums,
        variant_types: &llvm_types.variants,
        fn_values: &fn_values,
        printf,
        puts,
        fopen,
        fwrite,
        fread,
        fseek,
        ftell,
        fclose,
        strlen,
        malloc,
        getchar,
        strtoll,
        llvm_sqrt_f64,
        llvm_trap,
        g_argc,
        g_argv,
        fmt_f64: None,
        fmt_i64: None,
        fmt_i64_inline: None,
        fmt_str: None,
        locals: Vec::new(),
        loop_stack: Vec::new(),
        loop_upper_bounds: HashMap::new(),
    };

    for (idx, f) in hir.functions.iter().enumerate() {
        lowerer.lower_fn(f, fn_values[idx])?;
    }

    harness::emit_entry_point(
        ctx,
        &module,
        &builder,
        hir,
        &fn_values,
        main_fn_val,
        printf,
        g_argc,
        g_argv,
        test_mode,
    )?;

    Ok(module)
}

pub(super) struct Lowerer<'a, 'ctx> {
    pub(super) ctx: &'ctx Context,
    pub(super) builder: &'a Builder<'ctx>,
    pub(super) hir: &'a HirModule,
    pub(super) struct_types: &'a [StructType<'ctx>],
    pub(super) enum_types: &'a [StructType<'ctx>],
    pub(super) variant_types: &'a [Vec<StructType<'ctx>>],
    pub(super) fn_values: &'a [FunctionValue<'ctx>],
    pub(super) printf: FunctionValue<'ctx>,
    pub(super) puts: FunctionValue<'ctx>,
    pub(super) fopen: FunctionValue<'ctx>,
    pub(super) fwrite: FunctionValue<'ctx>,
    pub(super) fread: FunctionValue<'ctx>,
    pub(super) fseek: FunctionValue<'ctx>,
    pub(super) ftell: FunctionValue<'ctx>,
    pub(super) fclose: FunctionValue<'ctx>,
    pub(super) strlen: FunctionValue<'ctx>,
    pub(super) malloc: FunctionValue<'ctx>,
    pub(super) getchar: FunctionValue<'ctx>,
    pub(super) strtoll: FunctionValue<'ctx>,
    pub(super) llvm_sqrt_f64: FunctionValue<'ctx>,
    pub(super) llvm_trap: FunctionValue<'ctx>,
    pub(super) g_argc: GlobalValue<'ctx>,
    pub(super) g_argv: GlobalValue<'ctx>,
    pub(super) fmt_f64: Option<PointerValue<'ctx>>,
    pub(super) fmt_i64: Option<PointerValue<'ctx>>,
    pub(super) fmt_i64_inline: Option<PointerValue<'ctx>>,
    pub(super) fmt_str: Option<PointerValue<'ctx>>,
    pub(super) locals: Vec<PointerValue<'ctx>>,
    pub(super) loop_stack: Vec<(BasicBlock<'ctx>, BasicBlock<'ctx>)>,
    pub(super) loop_upper_bounds: HashMap<usize, u64>,
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(super) fn current_fn(&self) -> FunctionValue<'ctx> {
        self.builder
            .get_insert_block()
            .unwrap()
            .get_parent()
            .unwrap()
    }

    pub(super) fn current_block_terminated(&self) -> bool {
        self.builder
            .get_insert_block()
            .unwrap()
            .get_terminator()
            .is_some()
    }

    pub(super) fn build_entry_alloca(
        &self,
        ty: BasicTypeEnum<'ctx>,
        name: &str,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        let fn_val = self.current_fn();
        let entry = fn_val.get_first_basic_block().unwrap();
        let tmp_builder = self.ctx.create_builder();
        if let Some(first_inst) = entry.get_first_instruction() {
            tmp_builder.position_before(&first_inst);
        } else {
            tmp_builder.position_at_end(entry);
        }
        tmp_builder.build_alloca(ty, name).map_err(b_err)
    }

    pub(super) fn lower_ty(&self, ty: &Ty) -> BasicTypeEnum<'ctx> {
        types::lower_basic_ty(self.ctx, ty, self.struct_types, self.enum_types)
    }

    fn lower_fn(&mut self, f: &HirFn, fn_val: FunctionValue<'ctx>) -> Result<(), CodegenError> {
        let entry = self.ctx.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        self.locals.clear();
        self.loop_stack.clear();
        self.loop_upper_bounds.clear();

        let mut param_map: HashMap<usize, usize> = HashMap::new();
        for (i, p) in f.params.iter().enumerate() {
            param_map.insert(p.local_id, i);
        }

        for (local_id, local) in f.locals.iter().enumerate() {
            if let Some(&p_idx) = param_map.get(&local_id) {
                let param_val = fn_val.get_nth_param(p_idx as u32).unwrap();
                if local.is_param_ptr {
                    self.locals.push(param_val.into_pointer_value());
                } else {
                    let ty = self.lower_ty(&local.ty);
                    let ptr = self.builder.build_alloca(ty, &local.name).map_err(b_err)?;
                    self.builder.build_store(ptr, param_val).map_err(b_err)?;
                    self.locals.push(ptr);
                }
            } else {
                let ty = self.lower_ty(&local.ty);
                let ptr = self.builder.build_alloca(ty, &local.name).map_err(b_err)?;
                self.locals.push(ptr);
            }
        }

        let val = self.lower_block(&f.body)?;
        if !self.current_block_terminated() {
            if f.ret_ty == Ty::Unit {
                self.builder.build_return(None).map_err(b_err)?;
            } else if let Some(v) = val {
                self.builder.build_return(Some(&v)).map_err(b_err)?;
            }
        }
        Ok(())
    }

    pub(super) fn lower_block(
        &mut self,
        block: &HirBlock,
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        for stmt in &block.stmts {
            if self.current_block_terminated() {
                break;
            }
            self.lower_stmt(stmt)?;
        }
        if self.current_block_terminated() {
            return Ok(None);
        }
        if let Some(tail) = &block.tail {
            self.lower_expr(tail)
        } else {
            Ok(None)
        }
    }
}
