use std::collections::HashMap;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::basic_block::BasicBlock;
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::{BasicMetadataTypeEnum, BasicType, BasicTypeEnum, StructType};
use inkwell::values::{BasicMetadataValueEnum, BasicValueEnum, FunctionValue, GlobalValue, PointerValue};
use inkwell::{AddressSpace, FloatPredicate, IntPredicate};

use ks_sema::{
    Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirFn, HirModule, HirPattern,
    HirPlace, HirPlaceKind, HirStmt, Ty,
};
use ks_syntax::{AssignOp, BinOp, ParamConv, UnaryOp};

use crate::CodegenError;

fn block_contains_loop(block: &HirBlock) -> bool {
    block.stmts.iter().any(|s| match s {
        HirStmt::For { .. } | HirStmt::While { .. } | HirStmt::Loop { .. } => true,
        HirStmt::Expr(e) => expr_contains_loop(e),
        _ => false,
    }) || block.tail.as_ref().is_some_and(|e| expr_contains_loop(e))
}

fn expr_contains_loop(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::Block(b) => block_contains_loop(b),
        HirExprKind::If {
            then_block,
            else_branch,
            ..
        } => {
            block_contains_loop(then_block)
                || else_branch.as_ref().is_some_and(|e| expr_contains_loop(e))
        }
        _ => false,
    }
}

fn is_index_proven_in_bounds(
    index: &HirExpr,
    len: usize,
    loop_upper_bounds: &HashMap<usize, u64>,
) -> bool {
    match &index.kind {
        HirExprKind::UsizeLit(k) => *k < len as u64,
        HirExprKind::Place(HirPlace {
            kind: HirPlaceKind::Local(id),
            ..
        }) => loop_upper_bounds
            .get(id)
            .is_some_and(|&bound| bound <= len as u64),
        _ => false,
    }
}

unsafe fn attach_unroll_full<'ctx>(
    ctx: &'ctx Context,
    br: inkwell::values::InstructionValue<'ctx>,
) {
    use inkwell::context::AsContextRef;
    use inkwell::values::AsValueRef;
    use llvm_sys::core::*;
    use llvm_sys::debuginfo::{LLVMMetadataReplaceAllUsesWith, LLVMTemporaryMDNode};

    unsafe {
        let ctx_ref = ctx.as_ctx_ref();
        let tag_str = b"llvm.loop.unroll.full";
        let tag_md = LLVMMDStringInContext2(ctx_ref, tag_str.as_ptr() as *const _, tag_str.len());
        let mut tag_ops = [tag_md];
        let unroll_node = LLVMMDNodeInContext2(ctx_ref, tag_ops.as_mut_ptr(), 1);

        let tmp = LLVMTemporaryMDNode(ctx_ref, std::ptr::null_mut(), 0);
        let mut loop_ops = [tmp, unroll_node];
        let loop_md = LLVMMDNodeInContext2(ctx_ref, loop_ops.as_mut_ptr(), 2);
        LLVMMetadataReplaceAllUsesWith(tmp, loop_md);

        let kind_name = b"llvm.loop";
        let kind_id = LLVMGetMDKindIDInContext(
            ctx_ref,
            kind_name.as_ptr() as *const _,
            kind_name.len() as u32,
        );
        let md_val = LLVMMetadataAsValue(ctx_ref, loop_md);
        LLVMSetMetadata(br.as_value_ref(), kind_id, md_val);
    }
}

fn b_err(e: impl std::fmt::Display) -> CodegenError {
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
    let mut struct_types: Vec<StructType<'ctx>> = Vec::with_capacity(hir.structs.len());
    for s in &hir.structs {
        struct_types.push(ctx.opaque_struct_type(&s.name));
    }
    let mut enum_types: Vec<StructType<'ctx>> = Vec::with_capacity(hir.enums.len());
    for e in &hir.enums {
        enum_types.push(ctx.opaque_struct_type(&e.name));
    }
    for (idx, s) in hir.structs.iter().enumerate() {
        let field_tys: Vec<BasicTypeEnum<'ctx>> = s
            .fields
            .iter()
            .map(|(_, ty)| lower_basic_ty(ctx, ty, &struct_types, &enum_types))
            .collect();
        struct_types[idx].set_body(&field_tys, false);
    }
    let mut variant_types: Vec<Vec<StructType<'ctx>>> = Vec::with_capacity(hir.enums.len());
    for (eid, e) in hir.enums.iter().enumerate() {
        let mut v_tys = Vec::with_capacity(e.variants.len());
        let mut max_words: u32 = 0;
        for v in &e.variants {
            let f_tys: Vec<BasicTypeEnum<'ctx>> = v
                .fields
                .iter()
                .map(|(_, ty)| lower_basic_ty(ctx, ty, &struct_types, &enum_types))
                .collect();
            let v_struct = ctx.struct_type(&f_tys, false);
            let words = estimate_ty_words(&v.fields, hir);
            if words > max_words {
                max_words = words;
            }
            v_tys.push(v_struct);
        }
        if max_words == 0 {
            enum_types[eid].set_body(&[i32_t.into()], false);
        } else {
            enum_types[eid].set_body(&[i32_t.into(), i64_t.array_type(max_words).into()], false);
        }
        variant_types.push(v_tys);
    }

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
                    lower_basic_ty(ctx, &p.ty, &struct_types, &enum_types).into()
                }
            })
            .collect();

        let fn_type = match &f.ret_ty {
            Ty::Unit => ctx.void_type().fn_type(&param_tys, false),
            other => lower_basic_ty(ctx, other, &struct_types, &enum_types).fn_type(&param_tys, false),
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
        struct_types: &struct_types,
        enum_types: &enum_types,
        variant_types: &variant_types,
        fn_values: &fn_values,
        printf,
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

    // Emit C entry point `int main(int argc, char** argv)`.
    if test_mode {
        let c_main = module.add_function(
            "main",
            i32_t.fn_type(&[i32_t.into(), ptr_t.into()], false),
            None,
        );
        let entry = ctx.append_basic_block(c_main, "entry");
        builder.position_at_end(entry);
        #[cfg(windows)]
        {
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
        let mut test_count = 0usize;
        for (idx, f) in hir.functions.iter().enumerate() {
            if f.is_test {
                builder.build_call(fn_values[idx], &[], "").map_err(b_err)?;
                let msg = format!("test {} ... ok\n", f.name);
                let g = builder.build_global_string_ptr(&msg, "tmsg").map_err(b_err)?;
                builder
                    .build_call(printf, &[g.as_pointer_value().into()], "")
                    .map_err(b_err)?;
                test_count += 1;
            }
        }
        let summary = format!("test result: ok. {test_count} passed; 0 failed\n");
        let gs = builder.build_global_string_ptr(&summary, "tsum").map_err(b_err)?;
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
        #[cfg(windows)]
        {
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

    Ok(module)
}

fn estimate_ty_bytes(ty: &Ty, hir: &HirModule) -> u32 {
    match ty {
        Ty::Unit | Ty::Bool | Ty::U8 => 1,
        Ty::I64 | Ty::Usize | Ty::F64 | Ty::Str => 8,
        Ty::Struct(id) => hir.structs[*id]
            .fields
            .iter()
            .map(|(_, t)| ((estimate_ty_bytes(t, hir) + 7) / 8) * 8)
            .sum(),
        Ty::Enum(id) => {
            let max_v = hir.enums[*id]
                .variants
                .iter()
                .map(|v| estimate_ty_words(&v.fields, hir) * 8)
                .max()
                .unwrap_or(0);
            8 + max_v
        }
        Ty::Array { elem, len } => {
            let eb = estimate_ty_bytes(elem, hir);
            eb * (*len as u32)
        }
    }
}

fn estimate_ty_words(fields: &[(String, Ty)], hir: &HirModule) -> u32 {
    let bytes: u32 = fields
        .iter()
        .map(|(_, t)| ((estimate_ty_bytes(t, hir) + 7) / 8) * 8)
        .sum();
    (bytes + 7) / 8
}

fn lower_basic_ty<'ctx>(
    ctx: &'ctx Context,
    ty: &Ty,
    struct_types: &[StructType<'ctx>],
    enum_types: &[StructType<'ctx>],
) -> BasicTypeEnum<'ctx> {
    match ty {
        Ty::Unit => ctx.i8_type().into(),
        Ty::Bool => ctx.bool_type().into(),
        Ty::U8 => ctx.i8_type().into(),
        Ty::I64 | Ty::Usize => ctx.i64_type().into(),
        Ty::F64 => ctx.f64_type().into(),
        Ty::Str => ctx.ptr_type(AddressSpace::default()).into(),
        Ty::Struct(id) => struct_types[*id].into(),
        Ty::Enum(id) => enum_types[*id].into(),
        Ty::Array { elem, len } => lower_basic_ty(ctx, elem, struct_types, enum_types)
            .array_type(*len as u32)
            .into(),
    }
}

struct Lowerer<'a, 'ctx> {
    ctx: &'ctx Context,
    builder: &'a Builder<'ctx>,
    hir: &'a HirModule,
    struct_types: &'a [StructType<'ctx>],
    enum_types: &'a [StructType<'ctx>],
    variant_types: &'a [Vec<StructType<'ctx>>],
    fn_values: &'a [FunctionValue<'ctx>],
    printf: FunctionValue<'ctx>,
    strtoll: FunctionValue<'ctx>,
    llvm_sqrt_f64: FunctionValue<'ctx>,
    llvm_trap: FunctionValue<'ctx>,
    g_argc: GlobalValue<'ctx>,
    g_argv: GlobalValue<'ctx>,
    fmt_f64: Option<PointerValue<'ctx>>,
    fmt_i64: Option<PointerValue<'ctx>>,
    fmt_i64_inline: Option<PointerValue<'ctx>>,
    fmt_str: Option<PointerValue<'ctx>>,
    locals: Vec<PointerValue<'ctx>>,
    loop_stack: Vec<(BasicBlock<'ctx>, BasicBlock<'ctx>)>,
    loop_upper_bounds: HashMap<usize, u64>,
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    fn current_fn(&self) -> FunctionValue<'ctx> {
        self.builder
            .get_insert_block()
            .unwrap()
            .get_parent()
            .unwrap()
    }

    fn current_block_terminated(&self) -> bool {
        self.builder
            .get_insert_block()
            .unwrap()
            .get_terminator()
            .is_some()
    }

    fn build_entry_alloca(&self, ty: BasicTypeEnum<'ctx>, name: &str) -> Result<PointerValue<'ctx>, CodegenError> {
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

    fn lower_fn(&mut self, f: &HirFn, fn_val: FunctionValue<'ctx>) -> Result<(), CodegenError> {
        let entry = self.ctx.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        self.locals.clear();
        self.loop_stack.clear();
        self.loop_upper_bounds.clear();

        // Map parameter local_ids -> parameter index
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
                    let ty = lower_basic_ty(self.ctx, &local.ty, self.struct_types, self.enum_types);
                    let ptr = self.builder.build_alloca(ty, &local.name).map_err(b_err)?;
                    self.builder.build_store(ptr, param_val).map_err(b_err)?;
                    self.locals.push(ptr);
                }
            } else {
                let ty = lower_basic_ty(self.ctx, &local.ty, self.struct_types, self.enum_types);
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

    fn lower_block(&mut self, block: &HirBlock) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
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

    fn lower_stmt(&mut self, stmt: &HirStmt) -> Result<(), CodegenError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                let ptr = self.locals[*local_id];
                self.lower_expr_into(value, ptr)?;
            }
            HirStmt::Assign { target, op, value } => {
                let ptr = self.lower_place_ptr(target)?;
                let rhs = self.lower_expr(value)?.unwrap();
                if *op == AssignOp::Assign {
                    self.builder.build_store(ptr, rhs).map_err(b_err)?;
                } else {
                    let lty = lower_basic_ty(self.ctx, &target.ty, self.struct_types, self.enum_types);
                    let cur = self.builder.build_load(lty, ptr, "cur").map_err(b_err)?;
                    let next: BasicValueEnum<'ctx> = match target.ty {
                        Ty::F64 => {
                            let l = cur.into_float_value();
                            let r = rhs.into_float_value();
                            match op {
                                AssignOp::AddAssign => self.builder.build_float_add(l, r, "fadd"),
                                AssignOp::SubAssign => self.builder.build_float_sub(l, r, "fsub"),
                                AssignOp::MulAssign => self.builder.build_float_mul(l, r, "fmul"),
                                AssignOp::DivAssign => self.builder.build_float_div(l, r, "fdiv"),
                                AssignOp::Assign => unreachable!(),
                            }
                            .map_err(b_err)?
                            .into()
                        }
                        Ty::I64 | Ty::Usize | Ty::U8 => {
                            let l = cur.into_int_value();
                            let r = rhs.into_int_value();
                            match op {
                                AssignOp::AddAssign => self.builder.build_int_add(l, r, "add"),
                                AssignOp::SubAssign => self.builder.build_int_sub(l, r, "sub"),
                                AssignOp::MulAssign => self.builder.build_int_mul(l, r, "mul"),
                                AssignOp::DivAssign => {
                                    if matches!(target.ty, Ty::Usize | Ty::U8) {
                                        self.builder.build_int_unsigned_div(l, r, "udiv")
                                    } else {
                                        self.builder.build_int_signed_div(l, r, "sdiv")
                                    }
                                }
                                AssignOp::Assign => unreachable!(),
                            }
                            .map_err(b_err)?
                            .into()
                        }
                        _ => unreachable!(),
                    };
                    self.builder.build_store(ptr, next).map_err(b_err)?;
                }
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                let s_val = self.lower_expr(start)?.unwrap().into_int_value();
                let e_val = self.lower_expr(end)?.unwrap().into_int_value();
                let var_ptr = self.locals[*var_local];
                self.builder.build_store(var_ptr, s_val).map_err(b_err)?;

                let fn_val = self.current_fn();
                let header = self.ctx.append_basic_block(fn_val, "for.hdr");
                let body_bb = self.ctx.append_basic_block(fn_val, "for.body");
                let latch = self.ctx.append_basic_block(fn_val, "for.latch");
                let exit = self.ctx.append_basic_block(fn_val, "for.exit");

                self.builder.build_unconditional_branch(header).map_err(b_err)?;

                self.builder.position_at_end(header);
                let i64_t = self.ctx.i64_type();
                let cur = self
                    .builder
                    .build_load(i64_t, var_ptr, "i")
                    .map_err(b_err)?
                    .into_int_value();
                let pred = if start.ty == Ty::Usize {
                    IntPredicate::ULT
                } else {
                    IntPredicate::SLT
                };
                let cond = self
                    .builder
                    .build_int_compare(pred, cur, e_val, "for.cond")
                    .map_err(b_err)?;
                self.builder
                    .build_conditional_branch(cond, body_bb, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body_bb);
                let const_end = match &end.kind {
                    HirExprKind::UsizeLit(n) => Some(*n),
                    HirExprKind::IntLit(n) if *n >= 0 => Some(*n as u64),
                    _ => None,
                };
                let prev_bound = if let Some(b) = const_end {
                    self.loop_upper_bounds.insert(*var_local, b)
                } else {
                    None
                };
                self.loop_stack.push((latch, exit));
                self.lower_block(body)?;
                self.loop_stack.pop();
                if const_end.is_some() {
                    if let Some(prev) = prev_bound {
                        self.loop_upper_bounds.insert(*var_local, prev);
                    } else {
                        self.loop_upper_bounds.remove(var_local);
                    }
                }
                if !self.current_block_terminated() {
                    self.builder.build_unconditional_branch(latch).map_err(b_err)?;
                }

                self.builder.position_at_end(latch);
                let cur2 = self
                    .builder
                    .build_load(i64_t, var_ptr, "i.cur")
                    .map_err(b_err)?
                    .into_int_value();
                let next = self
                    .builder
                    .build_int_add(cur2, i64_t.const_int(1, false), "i.next")
                    .map_err(b_err)?;
                self.builder.build_store(var_ptr, next).map_err(b_err)?;
                let back_br = self
                    .builder
                    .build_unconditional_branch(header)
                    .map_err(b_err)?;
                // General full-unroll hint for small comptime-bounded leaf loops (trip count <= 16).
                // Restricting to leaf loops avoids blowing up register pressure / SLP widths on nested loops.
                const FULL_UNROLL_LIMIT: u64 = 16;
                let start_nonneg = start.ty == Ty::Usize
                    || matches!(start.kind, HirExprKind::IntLit(n) if n >= 0);
                if start_nonneg
                    && !block_contains_loop(body)
                    && let Some(bound) = const_end
                    && bound <= FULL_UNROLL_LIMIT
                {
                    unsafe { attach_unroll_full(self.ctx, back_br) };
                }

                self.builder.position_at_end(exit);
            }
            HirStmt::While { cond, body } => {
                let fn_val = self.current_fn();
                let header = self.ctx.append_basic_block(fn_val, "while.hdr");
                let body_bb = self.ctx.append_basic_block(fn_val, "while.body");
                let exit = self.ctx.append_basic_block(fn_val, "while.exit");

                self.builder.build_unconditional_branch(header).map_err(b_err)?;
                self.builder.position_at_end(header);
                let c = self.lower_expr(cond)?.unwrap().into_int_value();
                self.builder
                    .build_conditional_branch(c, body_bb, exit)
                    .map_err(b_err)?;

                self.builder.position_at_end(body_bb);
                self.loop_stack.push((header, exit));
                self.lower_block(body)?;
                self.loop_stack.pop();
                if !self.current_block_terminated() {
                    self.builder.build_unconditional_branch(header).map_err(b_err)?;
                }

                self.builder.position_at_end(exit);
            }
            HirStmt::Loop { body } => {
                let fn_val = self.current_fn();
                let body_bb = self.ctx.append_basic_block(fn_val, "loop.body");
                let exit = self.ctx.append_basic_block(fn_val, "loop.exit");

                self.builder.build_unconditional_branch(body_bb).map_err(b_err)?;
                self.builder.position_at_end(body_bb);
                self.loop_stack.push((body_bb, exit));
                self.lower_block(body)?;
                self.loop_stack.pop();
                if !self.current_block_terminated() {
                    self.builder.build_unconditional_branch(body_bb).map_err(b_err)?;
                }

                self.builder.position_at_end(exit);
            }
            HirStmt::Expr(e) => {
                let _ = self.lower_expr(e)?;
            }
        }
        Ok(())
    }

    fn lower_place_ptr(&mut self, place: &HirPlace) -> Result<PointerValue<'ctx>, CodegenError> {
        match &place.kind {
            HirPlaceKind::Local(id) => Ok(self.locals[*id]),
            HirPlaceKind::Field { base, field_idx } => {
                let base_ptr = self.lower_place_ptr(base)?;
                let Ty::Struct(sid) = base.ty else {
                    unreachable!();
                };
                self.builder
                    .build_struct_gep(self.struct_types[sid], base_ptr, *field_idx as u32, "field")
                    .map_err(b_err)
            }
            HirPlaceKind::Index { base, index } => {
                let base_ptr = self.lower_place_ptr(base)?;
                let Ty::Array { len, .. } = base.ty else {
                    unreachable!();
                };
                let arr_ty = lower_basic_ty(self.ctx, &base.ty, self.struct_types, self.enum_types);
                let idx_val = self.lower_expr(index)?.unwrap().into_int_value();

                // SPEC §7: emit a bounds check (panic=abort) unless statically proven in range.
                if !is_index_proven_in_bounds(index, len, &self.loop_upper_bounds) {
                    let i64_t = self.ctx.i64_type();
                    let in_bounds = self
                        .builder
                        .build_int_compare(
                            IntPredicate::ULT,
                            idx_val,
                            i64_t.const_int(len as u64, false),
                            "in_bounds",
                        )
                        .map_err(b_err)?;
                    let fn_val = self.current_fn();
                    let ok_bb = self.ctx.append_basic_block(fn_val, "idx.ok");
                    let oob_bb = self.ctx.append_basic_block(fn_val, "idx.oob");
                    self.builder
                        .build_conditional_branch(in_bounds, ok_bb, oob_bb)
                        .map_err(b_err)?;

                    self.builder.position_at_end(oob_bb);
                    self.builder.build_call(self.llvm_trap, &[], "").map_err(b_err)?;
                    self.builder.build_unreachable().map_err(b_err)?;

                    self.builder.position_at_end(ok_bb);
                }

                let zero = self.ctx.i64_type().const_zero();
                unsafe {
                    self.builder
                        .build_in_bounds_gep(arr_ty, base_ptr, &[zero, idx_val], "elem")
                        .map_err(b_err)
                }
            }
        }
    }

    fn lower_expr_into(
        &mut self,
        expr: &HirExpr,
        dst: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        match &expr.kind {
            HirExprKind::StructLit { struct_id, fields } => {
                let sty = self.struct_types[*struct_id];
                for (i, f) in fields.iter().enumerate() {
                    let fptr = self
                        .builder
                        .build_struct_gep(sty, dst, i as u32, "f")
                        .map_err(b_err)?;
                    self.lower_expr_into(f, fptr)?;
                }
                Ok(())
            }
            HirExprKind::EnumLit {
                enum_id,
                variant_idx,
                fields,
            } => {
                let ety = self.enum_types[*enum_id];
                let tag_ptr = self
                    .builder
                    .build_struct_gep(ety, dst, 0, "tag")
                    .map_err(b_err)?;
                self.builder
                    .build_store(tag_ptr, self.ctx.i32_type().const_int(*variant_idx as u64, false))
                    .map_err(b_err)?;
                if !fields.is_empty() {
                    let payload_ptr = self
                        .builder
                        .build_struct_gep(ety, dst, 1, "payload")
                        .map_err(b_err)?;
                    let vty = self.variant_types[*enum_id][*variant_idx];
                    for (i, f) in fields.iter().enumerate() {
                        let fptr = self
                            .builder
                            .build_struct_gep(vty, payload_ptr, i as u32, "vf")
                            .map_err(b_err)?;
                        self.lower_expr_into(f, fptr)?;
                    }
                }
                Ok(())
            }
            HirExprKind::ArrayLit(elems) => {
                let arr_ty = lower_basic_ty(self.ctx, &expr.ty, self.struct_types, self.enum_types);
                let zero = self.ctx.i64_type().const_zero();
                for (i, e) in elems.iter().enumerate() {
                    let idx = self.ctx.i64_type().const_int(i as u64, false);
                    let eptr = unsafe {
                        self.builder
                            .build_in_bounds_gep(arr_ty, dst, &[zero, idx], "e")
                            .map_err(b_err)?
                    };
                    self.lower_expr_into(e, eptr)?;
                }
                Ok(())
            }
            HirExprKind::ArrayFilled { value, len } => {
                let val = self.lower_expr(value)?.unwrap();
                let arr_ty = lower_basic_ty(self.ctx, &expr.ty, self.struct_types, self.enum_types);
                let i64_t = self.ctx.i64_type();
                let idx_ptr = self.build_entry_alloca(i64_t.into(), "fill.i")?;
                self.builder.build_store(idx_ptr, i64_t.const_zero()).map_err(b_err)?;

                let fn_val = self.current_fn();
                let hdr = self.ctx.append_basic_block(fn_val, "fill.hdr");
                let body = self.ctx.append_basic_block(fn_val, "fill.body");
                let exit = self.ctx.append_basic_block(fn_val, "fill.exit");

                self.builder.build_unconditional_branch(hdr).map_err(b_err)?;
                self.builder.position_at_end(hdr);
                let cur = self
                    .builder
                    .build_load(i64_t, idx_ptr, "fi")
                    .map_err(b_err)?
                    .into_int_value();
                let cond = self
                    .builder
                    .build_int_compare(IntPredicate::ULT, cur, i64_t.const_int(*len as u64, false), "fcond")
                    .map_err(b_err)?;
                self.builder.build_conditional_branch(cond, body, exit).map_err(b_err)?;

                self.builder.position_at_end(body);
                let eptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(arr_ty, dst, &[i64_t.const_zero(), cur], "fe")
                        .map_err(b_err)?
                };
                self.builder.build_store(eptr, val).map_err(b_err)?;
                let next = self
                    .builder
                    .build_int_add(cur, i64_t.const_int(1, false), "fi.next")
                    .map_err(b_err)?;
                self.builder.build_store(idx_ptr, next).map_err(b_err)?;
                self.builder.build_unconditional_branch(hdr).map_err(b_err)?;

                self.builder.position_at_end(exit);
                Ok(())
            }
            _ => {
                if let Some(v) = self.lower_expr(expr)?
                    && expr.ty != Ty::Unit
                {
                    self.builder.build_store(dst, v).map_err(b_err)?;
                }
                Ok(())
            }
        }
    }

    fn lower_expr(&mut self, expr: &HirExpr) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(Some(self.ctx.i64_type().const_int(*v as u64, true).into())),
            HirExprKind::U8Lit(v) => Ok(Some(self.ctx.i8_type().const_int(*v as u64, false).into())),
            HirExprKind::UsizeLit(v) => Ok(Some(self.ctx.i64_type().const_int(*v, false).into())),
            HirExprKind::FloatLit(v) => Ok(Some(self.ctx.f64_type().const_float(*v).into())),
            HirExprKind::BoolLit(v) => Ok(Some(self.ctx.bool_type().const_int(*v as u64, false).into())),
            HirExprKind::StrLit(s) => {
                let g = self
                    .builder
                    .build_global_string_ptr(s, "str")
                    .map_err(b_err)?;
                Ok(Some(g.as_pointer_value().into()))
            }
            HirExprKind::UnitLit => Ok(None),
            HirExprKind::Place(p) => {
                let ptr = self.lower_place_ptr(p)?;
                let ty = lower_basic_ty(self.ctx, &p.ty, self.struct_types, self.enum_types);
                let val = self.builder.build_load(ty, ptr, "ld").map_err(b_err)?;
                Ok(Some(val))
            }
            HirExprKind::StructLit { .. }
            | HirExprKind::EnumLit { .. }
            | HirExprKind::ArrayLit(_)
            | HirExprKind::ArrayFilled { .. } => {
                let ty = lower_basic_ty(self.ctx, &expr.ty, self.struct_types, self.enum_types);
                let tmp = self.build_entry_alloca(ty, "lit")?;
                self.lower_expr_into(expr, tmp)?;
                let val = self.builder.build_load(ty, tmp, "lit.val").map_err(b_err)?;
                Ok(Some(val))
            }
            HirExprKind::Cast { expr: inner, to } => {
                let v = self.lower_expr(inner)?.unwrap();
                let res: BasicValueEnum<'ctx> = match (&inner.ty, to) {
                    (Ty::I64, Ty::F64) => self
                        .builder
                        .build_signed_int_to_float(v.into_int_value(), self.ctx.f64_type(), "sitofp")
                        .map_err(b_err)?
                        .into(),
                    (Ty::Usize | Ty::U8, Ty::F64) => self
                        .builder
                        .build_unsigned_int_to_float(v.into_int_value(), self.ctx.f64_type(), "uitofp")
                        .map_err(b_err)?
                        .into(),
                    (Ty::F64, Ty::I64) => self
                        .builder
                        .build_float_to_signed_int(v.into_float_value(), self.ctx.i64_type(), "fptosi")
                        .map_err(b_err)?
                        .into(),
                    (Ty::F64, Ty::Usize) => self
                        .builder
                        .build_float_to_unsigned_int(v.into_float_value(), self.ctx.i64_type(), "fptoui")
                        .map_err(b_err)?
                        .into(),
                    (Ty::F64, Ty::U8) => self
                        .builder
                        .build_float_to_unsigned_int(v.into_float_value(), self.ctx.i8_type(), "fptoui8")
                        .map_err(b_err)?
                        .into(),
                    (Ty::U8, Ty::I64 | Ty::Usize) => self
                        .builder
                        .build_int_z_extend(v.into_int_value(), self.ctx.i64_type(), "zext")
                        .map_err(b_err)?
                        .into(),
                    (Ty::I64 | Ty::Usize, Ty::U8) => self
                        .builder
                        .build_int_truncate(v.into_int_value(), self.ctx.i8_type(), "trunc")
                        .map_err(b_err)?
                        .into(),
                    _ => v,
                };
                Ok(Some(res))
            }
            HirExprKind::Unary { op, expr: inner } => {
                let v = self.lower_expr(inner)?.unwrap();
                match op {
                    UnaryOp::Neg => match inner.ty {
                        Ty::F64 => Ok(Some(
                            self.builder
                                .build_float_neg(v.into_float_value(), "fneg")
                                .map_err(b_err)?
                                .into(),
                        )),
                        Ty::I64 => Ok(Some(
                            self.builder
                                .build_int_neg(v.into_int_value(), "ineg")
                                .map_err(b_err)?
                                .into(),
                        )),
                        _ => unreachable!(),
                    },
                    UnaryOp::Not => Ok(Some(
                        self.builder
                            .build_not(v.into_int_value(), "not")
                            .map_err(b_err)?
                            .into(),
                    )),
                }
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                let l = self.lower_expr(lhs)?.unwrap();
                let r = self.lower_expr(rhs)?.unwrap();
                let res: BasicValueEnum<'ctx> = match lhs.ty {
                    Ty::F64 => {
                        let lf = l.into_float_value();
                        let rf = r.into_float_value();
                        match op {
                            BinOp::Add => self.builder.build_float_add(lf, rf, "fadd").map_err(b_err)?.into(),
                            BinOp::Sub => self.builder.build_float_sub(lf, rf, "fsub").map_err(b_err)?.into(),
                            BinOp::Mul => self.builder.build_float_mul(lf, rf, "fmul").map_err(b_err)?.into(),
                            BinOp::Div => self.builder.build_float_div(lf, rf, "fdiv").map_err(b_err)?.into(),
                            BinOp::Rem => self.builder.build_float_rem(lf, rf, "frem").map_err(b_err)?.into(),
                            BinOp::Eq => self.builder.build_float_compare(FloatPredicate::OEQ, lf, rf, "feq").map_err(b_err)?.into(),
                            BinOp::Ne => self.builder.build_float_compare(FloatPredicate::ONE, lf, rf, "fne").map_err(b_err)?.into(),
                            BinOp::Lt => self.builder.build_float_compare(FloatPredicate::OLT, lf, rf, "flt").map_err(b_err)?.into(),
                            BinOp::Le => self.builder.build_float_compare(FloatPredicate::OLE, lf, rf, "fle").map_err(b_err)?.into(),
                            BinOp::Gt => self.builder.build_float_compare(FloatPredicate::OGT, lf, rf, "fgt").map_err(b_err)?.into(),
                            BinOp::Ge => self.builder.build_float_compare(FloatPredicate::OGE, lf, rf, "fge").map_err(b_err)?.into(),
                            _ => unreachable!(),
                        }
                    }
                    Ty::I64 | Ty::Usize | Ty::U8 => {
                        let li = l.into_int_value();
                        let ri = r.into_int_value();
                        let unsigned = matches!(lhs.ty, Ty::Usize | Ty::U8);
                        match op {
                            BinOp::Add => self.builder.build_int_add(li, ri, "add").map_err(b_err)?.into(),
                            BinOp::Sub => self.builder.build_int_sub(li, ri, "sub").map_err(b_err)?.into(),
                            BinOp::Mul => self.builder.build_int_mul(li, ri, "mul").map_err(b_err)?.into(),
                            BinOp::Div => if unsigned {
                                self.builder.build_int_unsigned_div(li, ri, "udiv")
                            } else {
                                self.builder.build_int_signed_div(li, ri, "sdiv")
                            }.map_err(b_err)?.into(),
                            BinOp::Rem => if unsigned {
                                self.builder.build_int_unsigned_rem(li, ri, "urem")
                            } else {
                                self.builder.build_int_signed_rem(li, ri, "srem")
                            }.map_err(b_err)?.into(),
                            BinOp::Eq => self.builder.build_int_compare(IntPredicate::EQ, li, ri, "eq").map_err(b_err)?.into(),
                            BinOp::Ne => self.builder.build_int_compare(IntPredicate::NE, li, ri, "ne").map_err(b_err)?.into(),
                            BinOp::Lt => self.builder.build_int_compare(if unsigned { IntPredicate::ULT } else { IntPredicate::SLT }, li, ri, "lt").map_err(b_err)?.into(),
                            BinOp::Le => self.builder.build_int_compare(if unsigned { IntPredicate::ULE } else { IntPredicate::SLE }, li, ri, "le").map_err(b_err)?.into(),
                            BinOp::Gt => self.builder.build_int_compare(if unsigned { IntPredicate::UGT } else { IntPredicate::SGT }, li, ri, "gt").map_err(b_err)?.into(),
                            BinOp::Ge => self.builder.build_int_compare(if unsigned { IntPredicate::UGE } else { IntPredicate::SGE }, li, ri, "ge").map_err(b_err)?.into(),
                            _ => unreachable!(),
                        }
                    }
                    Ty::Bool => {
                        let lb = l.into_int_value();
                        let rb = r.into_int_value();
                        match op {
                            BinOp::And => self.builder.build_and(lb, rb, "and").map_err(b_err)?.into(),
                            BinOp::Or => self.builder.build_or(lb, rb, "or").map_err(b_err)?.into(),
                            BinOp::Eq => self.builder.build_int_compare(IntPredicate::EQ, lb, rb, "eq").map_err(b_err)?.into(),
                            BinOp::Ne => self.builder.build_int_compare(IntPredicate::NE, lb, rb, "ne").map_err(b_err)?.into(),
                            _ => unreachable!(),
                        }
                    }
                    _ => unreachable!(),
                };
                Ok(Some(res))
            }
            HirExprKind::Call { callee, args } => self.lower_call(callee, args),
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                let c = self.lower_expr(cond)?.unwrap().into_int_value();
                let fn_val = self.current_fn();
                let then_bb = self.ctx.append_basic_block(fn_val, "if.then");
                let else_bb = self.ctx.append_basic_block(fn_val, "if.else");
                let merge_bb = self.ctx.append_basic_block(fn_val, "if.merge");

                let result_slot = if expr.ty != Ty::Unit {
                    Some(self.build_entry_alloca(
                        lower_basic_ty(self.ctx, &expr.ty, self.struct_types, self.enum_types),
                        "if.res",
                    )?)
                } else {
                    None
                };

                self.builder
                    .build_conditional_branch(c, then_bb, else_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(then_bb);
                let tv = self.lower_block(then_block)?;
                if !self.current_block_terminated() {
                    if let (Some(slot), Some(v)) = (result_slot, tv) {
                        self.builder.build_store(slot, v).map_err(b_err)?;
                    }
                    self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;
                }

                self.builder.position_at_end(else_bb);
                if let Some(eb) = else_branch {
                    let ev = self.lower_expr(eb)?;
                    if !self.current_block_terminated() {
                        if let (Some(slot), Some(v)) = (result_slot, ev) {
                            self.builder.build_store(slot, v).map_err(b_err)?;
                        }
                        self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;
                    }
                } else {
                    self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;
                }

                self.builder.position_at_end(merge_bb);
                if let Some(slot) = result_slot {
                    let ty = lower_basic_ty(self.ctx, &expr.ty, self.struct_types, self.enum_types);
                    Ok(Some(self.builder.build_load(ty, slot, "if.val").map_err(b_err)?))
                } else {
                    Ok(None)
                }
            }
            HirExprKind::Match { scrutinee, arms } => {
                let scr_ty = lower_basic_ty(self.ctx, &scrutinee.ty, self.struct_types, self.enum_types);
                let scr_slot = self.build_entry_alloca(scr_ty, "match.scr")?;
                self.lower_expr_into(scrutinee, scr_slot)?;

                let fn_val = self.current_fn();
                let merge_bb = self.ctx.append_basic_block(fn_val, "match.merge");
                let result_slot = if expr.ty != Ty::Unit {
                    Some(self.build_entry_alloca(
                        lower_basic_ty(self.ctx, &expr.ty, self.struct_types, self.enum_types),
                        "match.res",
                    )?)
                } else {
                    None
                };

                for (arm_i, arm) in arms.iter().enumerate() {
                    let arm_bb = self.ctx.append_basic_block(fn_val, &format!("match.arm.{arm_i}"));
                    let next_bb = self.ctx.append_basic_block(fn_val, &format!("match.next.{arm_i}"));

                    match &arm.pattern {
                        HirPattern::Wildcard => {
                            self.builder.build_unconditional_branch(arm_bb).map_err(b_err)?;
                        }
                        HirPattern::Bind(local_id) => {
                            let v = self.builder.build_load(scr_ty, scr_slot, "bind").map_err(b_err)?;
                            self.builder.build_store(self.locals[*local_id], v).map_err(b_err)?;
                            self.builder.build_unconditional_branch(arm_bb).map_err(b_err)?;
                        }
                        HirPattern::BoolLit(b) => {
                            let v = self.builder.build_load(scr_ty, scr_slot, "sv").map_err(b_err)?.into_int_value();
                            let cmp = self.builder.build_int_compare(
                                IntPredicate::EQ,
                                v,
                                self.ctx.bool_type().const_int(*b as u64, false),
                                "bcmp",
                            ).map_err(b_err)?;
                            self.builder.build_conditional_branch(cmp, arm_bb, next_bb).map_err(b_err)?;
                        }
                        HirPattern::IntLit(n) => {
                            let v = self.builder.build_load(scr_ty, scr_slot, "sv").map_err(b_err)?.into_int_value();
                            let c = if scrutinee.ty == Ty::U8 {
                                self.ctx.i8_type().const_int(*n as u64, false)
                            } else {
                                self.ctx.i64_type().const_int(*n as u64, true)
                            };
                            let cmp = self.builder.build_int_compare(IntPredicate::EQ, v, c, "icmp").map_err(b_err)?;
                            self.builder.build_conditional_branch(cmp, arm_bb, next_bb).map_err(b_err)?;
                        }
                        HirPattern::Variant {
                            enum_id,
                            variant_idx,
                            bindings,
                        } => {
                            let ety = self.enum_types[*enum_id];
                            let tag_ptr = self.builder.build_struct_gep(ety, scr_slot, 0, "tagp").map_err(b_err)?;
                            let tag = self.builder.build_load(self.ctx.i32_type(), tag_ptr, "tag").map_err(b_err)?.into_int_value();
                            let cmp = self.builder.build_int_compare(
                                IntPredicate::EQ,
                                tag,
                                self.ctx.i32_type().const_int(*variant_idx as u64, false),
                                "tcmp",
                            ).map_err(b_err)?;
                            self.builder.build_conditional_branch(cmp, arm_bb, next_bb).map_err(b_err)?;

                            self.builder.position_at_end(arm_bb);
                            if !bindings.is_empty() {
                                let payload_ptr = self.builder.build_struct_gep(ety, scr_slot, 1, "payp").map_err(b_err)?;
                                let vty = self.variant_types[*enum_id][*variant_idx];
                                for (fi, maybe_local) in bindings.iter().enumerate() {
                                    if let Some(lid) = maybe_local {
                                        let fptr = self.builder.build_struct_gep(vty, payload_ptr, fi as u32, "bf").map_err(b_err)?;
                                        let fty = lower_basic_ty(
                                            self.ctx,
                                            &self.hir.enums[*enum_id].variants[*variant_idx].fields[fi].1,
                                            self.struct_types,
                                            self.enum_types,
                                        );
                                        let fval = self.builder.build_load(fty, fptr, "bv").map_err(b_err)?;
                                        self.builder.build_store(self.locals[*lid], fval).map_err(b_err)?;
                                    }
                                }
                            }
                        }
                    }

                    if !matches!(arm.pattern, HirPattern::Variant { .. }) {
                        self.builder.position_at_end(arm_bb);
                    }
                    let arm_val = self.lower_expr(&arm.body)?;
                    if !self.current_block_terminated() {
                        if let (Some(slot), Some(v)) = (result_slot, arm_val) {
                            self.builder.build_store(slot, v).map_err(b_err)?;
                        }
                        self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;
                    }
                    self.builder.position_at_end(next_bb);
                }

                self.builder.build_unreachable().map_err(b_err)?;
                self.builder.position_at_end(merge_bb);
                if let Some(slot) = result_slot {
                    let ty = lower_basic_ty(self.ctx, &expr.ty, self.struct_types, self.enum_types);
                    Ok(Some(self.builder.build_load(ty, slot, "match.val").map_err(b_err)?))
                } else {
                    Ok(None)
                }
            }
            HirExprKind::Block(b) => self.lower_block(b),
            HirExprKind::Return(val) => {
                match val {
                    Some(e) => {
                        let v = self.lower_expr(e)?;
                        if let Some(bv) = v {
                            self.builder.build_return(Some(&bv)).map_err(b_err)?;
                        } else {
                            self.builder.build_return(None).map_err(b_err)?;
                        }
                    }
                    None => {
                        self.builder.build_return(None).map_err(b_err)?;
                    }
                }
                Ok(None)
            }
            HirExprKind::Break => {
                let (_, exit) = *self.loop_stack.last().expect("break outside loop");
                self.builder.build_unconditional_branch(exit).map_err(b_err)?;
                Ok(None)
            }
            HirExprKind::Continue => {
                let (cont, _) = *self.loop_stack.last().expect("continue outside loop");
                self.builder.build_unconditional_branch(cont).map_err(b_err)?;
                Ok(None)
            }
        }
    }

    fn lower_call(
        &mut self,
        callee: &HirCallee,
        args: &[HirArg],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        match callee {
            HirCallee::Builtin(Builtin::Sqrt) => {
                let HirArg::Value(e) = &args[0] else { unreachable!() };
                let x = self.lower_expr(e)?.unwrap();
                let call = self
                    .builder
                    .build_call(self.llvm_sqrt_f64, &[x.into()], "sqrt")
                    .map_err(b_err)?;
                Ok(call.try_as_basic_value().basic())
            }
            HirCallee::Builtin(Builtin::PrintF64) => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let HirArg::Value(dig_e) = &args[1] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let dig = self.lower_expr(dig_e)?.unwrap().into_int_value();
                let dig_i32 = self
                    .builder
                    .build_int_truncate(dig, self.ctx.i32_type(), "prec")
                    .map_err(b_err)?;
                let fmt = match self.fmt_f64 {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%.*f\n", "fmt_f64")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_f64 = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), dig_i32.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            HirCallee::Builtin(Builtin::PrintI64) => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let fmt = match self.fmt_i64 {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%lld\n", "fmt_i64")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_i64 = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            HirCallee::Builtin(Builtin::PrintI64Inline) => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let fmt = match self.fmt_i64_inline {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%lld", "fmt_i64_inline")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_i64_inline = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            HirCallee::Builtin(Builtin::PrintStr) => {
                let HirArg::Value(val_e) = &args[0] else { unreachable!() };
                let val = self.lower_expr(val_e)?.unwrap();
                let fmt = match self.fmt_str {
                    Some(p) => p,
                    None => {
                        let g = self
                            .builder
                            .build_global_string_ptr("%s", "fmt_str")
                            .map_err(b_err)?;
                        let p = g.as_pointer_value();
                        self.fmt_str = Some(p);
                        p
                    }
                };
                self.builder
                    .build_call(self.printf, &[fmt.into(), val.into()], "")
                    .map_err(b_err)?;
                Ok(None)
            }
            HirCallee::Builtin(Builtin::Assert) => {
                let HirArg::Value(cond_e) = &args[0] else { unreachable!() };
                let c = self.lower_expr(cond_e)?.unwrap().into_int_value();
                let fn_val = self.current_fn();
                let ok_bb = self.ctx.append_basic_block(fn_val, "assert.ok");
                let fail_bb = self.ctx.append_basic_block(fn_val, "assert.fail");
                self.builder
                    .build_conditional_branch(c, ok_bb, fail_bb)
                    .map_err(b_err)?;
                self.builder.position_at_end(fail_bb);
                self.builder.build_call(self.llvm_trap, &[], "").map_err(b_err)?;
                self.builder.build_unreachable().map_err(b_err)?;
                self.builder.position_at_end(ok_bb);
                Ok(None)
            }
            HirCallee::Builtin(Builtin::ArgI64) => {
                let HirArg::Value(idx_e) = &args[0] else { unreachable!() };
                let HirArg::Value(def_e) = &args[1] else { unreachable!() };
                let idx = self.lower_expr(idx_e)?.unwrap().into_int_value();
                let def = self.lower_expr(def_e)?.unwrap().into_int_value();

                let i32_t = self.ctx.i32_type();
                let i64_t = self.ctx.i64_type();
                let ptr_t = self.ctx.ptr_type(AddressSpace::default());

                let argc_i32 = self
                    .builder
                    .build_load(i32_t, self.g_argc.as_pointer_value(), "argc")
                    .map_err(b_err)?
                    .into_int_value();
                let argc_i64 = self
                    .builder
                    .build_int_s_extend(argc_i32, i64_t, "argc64")
                    .map_err(b_err)?;
                let has_arg = self
                    .builder
                    .build_int_compare(IntPredicate::SLT, idx, argc_i64, "has_arg")
                    .map_err(b_err)?;

                let fn_val = self.current_fn();
                let parse_bb = self.ctx.append_basic_block(fn_val, "arg.parse");
                let def_bb = self.ctx.append_basic_block(fn_val, "arg.def");
                let merge_bb = self.ctx.append_basic_block(fn_val, "arg.merge");
                let slot = self.build_entry_alloca(i64_t.into(), "arg.res")?;

                self.builder
                    .build_conditional_branch(has_arg, parse_bb, def_bb)
                    .map_err(b_err)?;

                self.builder.position_at_end(parse_bb);
                let argv = self
                    .builder
                    .build_load(ptr_t, self.g_argv.as_pointer_value(), "argv")
                    .map_err(b_err)?
                    .into_pointer_value();
                let arg_ptr_ptr = unsafe {
                    self.builder
                        .build_in_bounds_gep(ptr_t, argv, &[idx], "argv_i")
                        .map_err(b_err)?
                };
                let arg_str = self
                    .builder
                    .build_load(ptr_t, arg_ptr_ptr, "arg_str")
                    .map_err(b_err)?;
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
                    .map_err(b_err)?
                    .try_as_basic_value()
                    .basic()
                    .unwrap();
                self.builder.build_store(slot, parsed).map_err(b_err)?;
                self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;

                self.builder.position_at_end(def_bb);
                self.builder.build_store(slot, def).map_err(b_err)?;
                self.builder.build_unconditional_branch(merge_bb).map_err(b_err)?;

                self.builder.position_at_end(merge_bb);
                let res = self.builder.build_load(i64_t, slot, "arg.val").map_err(b_err)?;
                Ok(Some(res))
            }
            HirCallee::Fn(fid) => {
                let fn_val = self.fn_values[*fid];
                let hir_fn = &self.hir.functions[*fid];
                let mut llvm_args: Vec<BasicMetadataValueEnum<'ctx>> =
                    Vec::with_capacity(args.len());

                for (arg, param) in args.iter().zip(hir_fn.params.iter()) {
                    match arg {
                        HirArg::Inout(place) => {
                            let ptr = self.lower_place_ptr(place)?;
                            llvm_args.push(ptr.into());
                        }
                        HirArg::Value(expr) => {
                            if param.ty.is_aggregate() {
                                if let HirExprKind::Place(p) = &expr.kind {
                                    let ptr = self.lower_place_ptr(p)?;
                                    llvm_args.push(ptr.into());
                                } else {
                                    let ty =
                                        lower_basic_ty(self.ctx, &param.ty, self.struct_types, self.enum_types);
                                    let tmp = self.build_entry_alloca(ty, "arg.tmp")?;
                                    self.lower_expr_into(expr, tmp)?;
                                    llvm_args.push(tmp.into());
                                }
                            } else {
                                let v = self.lower_expr(expr)?.unwrap();
                                llvm_args.push(v.into());
                            }
                        }
                    }
                }

                let call = self
                    .builder
                    .build_call(fn_val, &llvm_args, "")
                    .map_err(b_err)?;
                if hir_fn.ret_ty == Ty::Unit {
                    Ok(None)
                } else {
                    Ok(call.try_as_basic_value().basic())
                }
            }
        }
    }
}
