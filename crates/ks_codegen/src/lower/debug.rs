use std::collections::{HashMap, HashSet};
use std::ffi::c_char;
use std::path::Path;

use inkwell::basic_block::BasicBlock;
use inkwell::context::{AsContextRef, Context};
use inkwell::debug_info::{
    AsDIScope, DICompileUnit, DIFile, DILocation, DIScope, DISubprogram, DWARFEmissionKind,
    DWARFSourceLanguage, DebugInfoBuilder, DIFlags, DIFlagsConstants,
};
use inkwell::module::{FlagBehavior, Module};
use inkwell::values::{AsValueRef, FunctionValue, PointerValue};
use llvm_sys::core::{LLVMGetEntryBasicBlock, LLVMGetGlobalParent, LLVMGetInstructionParent};
use llvm_sys::debuginfo::{
    LLVMCreateDIBuilder, LLVMDIBuilderCreateArrayType, LLVMDIBuilderCreateAutoVariable,
    LLVMDIBuilderCreateBasicType, LLVMDIBuilderCreateDebugLocation, LLVMDIBuilderCreateExpression,
    LLVMDIBuilderCreateMemberType, LLVMDIBuilderCreateParameterVariable,
    LLVMDIBuilderCreatePointerType, LLVMDIBuilderCreateStructType, LLVMDIBuilderCreateVectorType,
    LLVMDIBuilderGetOrCreateSubrange, LLVMDIBuilderInsertDeclareRecordAtEnd, LLVMDIScopeGetFile,
    LLVMDisposeDIBuilder, LLVMGetSubprogram,
};
use llvm_sys::prelude::{LLVMDIBuilderRef, LLVMMetadataRef};

use ks_sema::{HirFn, HirModule, Ty};
use ks_syntax::Span;

use crate::DebugInfoLevel;

// Standard DWARF base type encodings (DW_ATE_*).
const DW_ATE_BOOLEAN: u32 = 2;
const DW_ATE_FLOAT: u32 = 4;
const DW_ATE_SIGNED: u32 = 5;
const DW_ATE_UNSIGNED: u32 = 7;
const DW_ATE_UTF: u32 = 16;

pub(super) struct LineTable {
    line_starts: Vec<usize>,
}

impl LineTable {
    pub(super) fn new(src: &str) -> Self {
        let mut line_starts = vec![0usize];
        for (i, &b) in src.as_bytes().iter().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Self { line_starts }
    }

    pub(super) fn line_col(&self, byte_offset: usize) -> (u32, u32) {
        let idx = self
            .line_starts
            .partition_point(|&s| s <= byte_offset)
            .saturating_sub(1);
        let line = (idx + 1) as u32;
        let col = (byte_offset.saturating_sub(self.line_starts[idx]) + 1) as u32;
        (line, col)
    }
}

fn split_path(path: &str) -> (String, String) {
    let p = Path::new(path);
    let file = p
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
        .to_string();
    let dir = p
        .parent()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(".")
        .to_string();
    (file, dir)
}

pub(super) struct DebugContext<'ctx> {
    pub(super) level: DebugInfoLevel,
    builder: DebugInfoBuilder<'ctx>,
    raw_dib: LLVMDIBuilderRef,
    #[allow(dead_code)]
    compile_unit: DICompileUnit<'ctx>,
    files: Vec<DIFile<'ctx>>,
    line_tables: Vec<LineTable>,
    prelude_file: DIFile<'ctx>,
    cur_scope: Option<DIScope<'ctx>>,
    cur_mod_idx: Option<usize>,
    type_cache: HashMap<String, LLVMMetadataRef>,
    visiting: HashSet<String>,
}

impl Drop for DebugContext<'_> {
    fn drop(&mut self) {
        if !self.raw_dib.is_null() {
            unsafe {
                LLVMDisposeDIBuilder(self.raw_dib);
            }
        }
    }
}

impl<'ctx> DebugContext<'ctx> {
    pub(super) fn new(
        ctx: &'ctx Context,
        module: &Module<'ctx>,
        any_fn: FunctionValue<'ctx>,
        level: DebugInfoLevel,
        source_files: &[(String, String)],
    ) -> Self {
        let (root_file, root_dir) = source_files
            .first()
            .map(|(p, _)| split_path(p))
            .unwrap_or_else(|| ("<module>".to_string(), ".".to_string()));

        let emission = match level {
            DebugInfoLevel::LinesOnly => DWARFEmissionKind::LineTablesOnly,
            DebugInfoLevel::Full => DWARFEmissionKind::Full,
            DebugInfoLevel::None => DWARFEmissionKind::None,
        };

        // Emit DWARF v4 metadata flags (works with gdb/lldb on MinGW-w64 and Linux/macOS).
        let i32_t = ctx.i32_type();
        module.add_basic_value_flag(
            "Debug Info Version",
            FlagBehavior::Warning,
            i32_t.const_int(3, false),
        );
        module.add_basic_value_flag(
            "Dwarf Version",
            FlagBehavior::Warning,
            i32_t.const_int(4, false),
        );

        let (builder, compile_unit) = module.create_debug_info_builder(
            true,
            DWARFSourceLanguage::C,
            &root_file,
            &root_dir,
            "ksc",
            true,
            "",
            0,
            "",
            emission,
            0,
            false,
            false,
            "",
            "",
        );

        let raw_dib = if level == DebugInfoLevel::Full {
            unsafe { LLVMCreateDIBuilder(LLVMGetGlobalParent(any_fn.as_value_ref())) }
        } else {
            std::ptr::null_mut()
        };

        let mut files = Vec::with_capacity(source_files.len());
        let mut line_tables = Vec::with_capacity(source_files.len());
        for (i, (path, src)) in source_files.iter().enumerate() {
            let di_file = if i == 0 {
                compile_unit.get_file()
            } else {
                let (f, d) = split_path(path);
                builder.create_file(&f, &d)
            };
            files.push(di_file);
            line_tables.push(LineTable::new(src));
        }

        let prelude_file = builder.create_file("<prelude>", ".");

        Self {
            level,
            builder,
            raw_dib,
            compile_unit,
            files,
            line_tables,
            prelude_file,
            cur_scope: None,
            cur_mod_idx: None,
            type_cache: HashMap::new(),
            visiting: HashSet::new(),
        }
    }

    pub(super) fn finalize(&self) {
        self.builder.finalize();
    }

    fn file_for_mod(&self, mod_idx: Option<usize>) -> DIFile<'ctx> {
        mod_idx
            .and_then(|i| self.files.get(i).copied())
            .unwrap_or(self.prelude_file)
    }

    pub(super) fn line_col(&self, mod_idx: Option<usize>, span: Span) -> (u32, u32) {
        if let Some(i) = mod_idx
            && let Some(lt) = self.line_tables.get(i)
        {
            return lt.line_col(span.start);
        }
        (1, 1)
    }

    pub(super) fn begin_function(
        &mut self,
        ctx: &'ctx Context,
        f: &HirFn,
        llvm_name: &str,
        fn_val: FunctionValue<'ctx>,
    ) -> DILocation<'ctx> {
        let di_file = self.file_for_mod(f.mod_idx);
        let (line, col) = self.line_col(f.mod_idx, f.span);

        let sub_ty = self
            .builder
            .create_subroutine_type(di_file, None, &[], DIFlags::ZERO);

        let display_name = if f.name == "main" { "main" } else { &f.name };
        let linkage_name = if llvm_name != display_name {
            Some(llvm_name)
        } else {
            None
        };
        let is_local = f.export_name.is_none();
        let sp: DISubprogram<'ctx> = self.builder.create_function(
            di_file.as_debug_info_scope(),
            display_name,
            linkage_name,
            di_file,
            line,
            sub_ty,
            is_local,
            true,
            line,
            DIFlags::ZERO,
            true,
        );
        fn_val.set_subprogram(sp);

        let scope = sp.as_debug_info_scope();
        self.cur_scope = Some(scope);
        self.cur_mod_idx = f.mod_idx;
        self.builder
            .create_debug_location(ctx, line, col, scope, None)
    }

    pub(super) fn end_function(&mut self) {
        self.cur_scope = None;
        self.cur_mod_idx = None;
    }

    pub(super) fn location_for_span(
        &self,
        ctx: &'ctx Context,
        span: Span,
    ) -> Option<DILocation<'ctx>> {
        let scope = self.cur_scope?;
        let (line, col) = self.line_col(self.cur_mod_idx, span);
        Some(
            self.builder
                .create_debug_location(ctx, line, col, scope, None),
        )
    }

    pub(super) fn declare_param(
        &mut self,
        ctx: &'ctx Context,
        hir: &HirModule,
        fn_val: FunctionValue<'ctx>,
        name: &str,
        arg_no: u32,
        ty: &Ty,
        span: Span,
        storage: PointerValue<'ctx>,
        block: BasicBlock<'ctx>,
    ) {
        if self.level != DebugInfoLevel::Full || self.raw_dib.is_null() {
            return;
        }
        let (line, col) = self.line_col(self.cur_mod_idx, span);
        unsafe {
            let sp = LLVMGetSubprogram(fn_val.as_value_ref());
            if sp.is_null() {
                return;
            }
            let di_file = LLVMDIScopeGetFile(sp);
            let di_ty = self.lower_di_type(ty, hir, di_file);
            let var = LLVMDIBuilderCreateParameterVariable(
                self.raw_dib,
                sp,
                name.as_ptr() as *const c_char,
                name.len(),
                arg_no,
                di_file,
                line,
                di_ty,
                1,
                0,
            );
            let expr = LLVMDIBuilderCreateExpression(self.raw_dib, std::ptr::null_mut(), 0);
            let loc = LLVMDIBuilderCreateDebugLocation(
                ctx.as_ctx_ref(),
                line,
                col,
                sp,
                std::ptr::null_mut(),
            );
            let bb_ref = block
                .get_last_instruction()
                .map(|i| LLVMGetInstructionParent(i.as_value_ref()))
                .unwrap_or_else(|| LLVMGetEntryBasicBlock(fn_val.as_value_ref()));
            LLVMDIBuilderInsertDeclareRecordAtEnd(
                self.raw_dib,
                storage.as_value_ref(),
                var,
                expr,
                loc,
                bb_ref,
            );
        }
    }

    pub(super) fn declare_local(
        &mut self,
        ctx: &'ctx Context,
        hir: &HirModule,
        fn_val: FunctionValue<'ctx>,
        name: &str,
        ty: &Ty,
        span: Span,
        storage: PointerValue<'ctx>,
        block: BasicBlock<'ctx>,
    ) {
        if self.level != DebugInfoLevel::Full || self.raw_dib.is_null() || name.starts_with("__") {
            return;
        }
        let (line, col) = self.line_col(self.cur_mod_idx, span);
        let (_, align) = super::types::ty_abi_size_align(ty, hir);
        let align_bits = align * 8;
        unsafe {
            let sp = LLVMGetSubprogram(fn_val.as_value_ref());
            if sp.is_null() {
                return;
            }
            let di_file = LLVMDIScopeGetFile(sp);
            let di_ty = self.lower_di_type(ty, hir, di_file);
            let var = LLVMDIBuilderCreateAutoVariable(
                self.raw_dib,
                sp,
                name.as_ptr() as *const c_char,
                name.len(),
                di_file,
                line,
                di_ty,
                1,
                0,
                align_bits,
            );
            let expr = LLVMDIBuilderCreateExpression(self.raw_dib, std::ptr::null_mut(), 0);
            let loc = LLVMDIBuilderCreateDebugLocation(
                ctx.as_ctx_ref(),
                line,
                col,
                sp,
                std::ptr::null_mut(),
            );
            let bb_ref = block
                .get_last_instruction()
                .map(|i| LLVMGetInstructionParent(i.as_value_ref()))
                .unwrap_or_else(|| LLVMGetEntryBasicBlock(fn_val.as_value_ref()));
            LLVMDIBuilderInsertDeclareRecordAtEnd(
                self.raw_dib,
                storage.as_value_ref(),
                var,
                expr,
                loc,
                bb_ref,
            );
        }
    }

    unsafe fn basic_type(&self, name: &str, size_bits: u64, encoding: u32) -> LLVMMetadataRef {
        unsafe {
            LLVMDIBuilderCreateBasicType(
                self.raw_dib,
                name.as_ptr() as *const c_char,
                name.len(),
                size_bits,
                encoding,
                0,
            )
        }
    }

    unsafe fn ptr_type(&self, name: &str, pointee: LLVMMetadataRef) -> LLVMMetadataRef {
        unsafe {
            LLVMDIBuilderCreatePointerType(
                self.raw_dib,
                pointee,
                64,
                64,
                0,
                name.as_ptr() as *const c_char,
                name.len(),
            )
        }
    }

    unsafe fn member_type(
        &self,
        di_file: LLVMMetadataRef,
        name: &str,
        size_bits: u64,
        align_bits: u32,
        offset_bits: u64,
        ty: LLVMMetadataRef,
    ) -> LLVMMetadataRef {
        unsafe {
            LLVMDIBuilderCreateMemberType(
                self.raw_dib,
                di_file,
                name.as_ptr() as *const c_char,
                name.len(),
                di_file,
                1,
                size_bits,
                align_bits,
                offset_bits,
                0,
                ty,
            )
        }
    }

    unsafe fn struct_type(
        &self,
        di_file: LLVMMetadataRef,
        name: &str,
        size_bits: u64,
        align_bits: u32,
        members: &mut [LLVMMetadataRef],
        unique_id: &str,
    ) -> LLVMMetadataRef {
        unsafe {
            LLVMDIBuilderCreateStructType(
                self.raw_dib,
                di_file,
                name.as_ptr() as *const c_char,
                name.len(),
                di_file,
                1,
                size_bits,
                align_bits,
                0,
                std::ptr::null_mut(),
                members.as_mut_ptr(),
                members.len() as u32,
                0,
                std::ptr::null_mut(),
                unique_id.as_ptr() as *const c_char,
                unique_id.len(),
            )
        }
    }

    unsafe fn lower_di_type(
        &mut self,
        ty: &Ty,
        hir: &HirModule,
        di_file: LLVMMetadataRef,
    ) -> LLVMMetadataRef {
        let key = format!("{ty:?}");
        if let Some(&cached) = self.type_cache.get(&key) {
            return cached;
        }

        let di_ty: LLVMMetadataRef = unsafe {
            match ty {
                Ty::Never => unreachable!("sema gives a call that never returns another type"),
                Ty::I8 => self.basic_type("i8", 8, DW_ATE_SIGNED),
                Ty::I16 => self.basic_type("i16", 16, DW_ATE_SIGNED),
                Ty::I32 => self.basic_type("i32", 32, DW_ATE_SIGNED),
                Ty::I64 => self.basic_type("i64", 64, DW_ATE_SIGNED),
                Ty::I128 => self.basic_type("i128", 128, DW_ATE_SIGNED),
                Ty::Isize => self.basic_type("isize", 64, DW_ATE_SIGNED),
                Ty::U8 => self.basic_type("u8", 8, DW_ATE_UNSIGNED),
                Ty::U16 => self.basic_type("u16", 16, DW_ATE_UNSIGNED),
                Ty::U32 => self.basic_type("u32", 32, DW_ATE_UNSIGNED),
                Ty::U64 => self.basic_type("u64", 64, DW_ATE_UNSIGNED),
                Ty::U128 => self.basic_type("u128", 128, DW_ATE_UNSIGNED),
                Ty::Usize => self.basic_type("usize", 64, DW_ATE_UNSIGNED),
                Ty::F32 => self.basic_type("f32", 32, DW_ATE_FLOAT),
                Ty::F64 => self.basic_type("f64", 64, DW_ATE_FLOAT),
                Ty::Bool => self.basic_type("bool", 8, DW_ATE_BOOLEAN),
                Ty::Char => self.basic_type("char", 32, DW_ATE_UTF),
                Ty::Unit | Ty::FnItem(_) | Ty::Comptime(_) => {
                    self.basic_type("unit", 8, DW_ATE_UNSIGNED)
                }
                Ty::Ptr(inner) | Ty::CapturePtr { ty: inner, .. } => {
                    if self.visiting.contains(&key) {
                        let u8_ty = self.basic_type("u8", 8, DW_ATE_UNSIGNED);
                        self.ptr_type("*opaque", u8_ty)
                    } else {
                        self.visiting.insert(key.clone());
                        let inner_di = self.lower_di_type(inner, hir, di_file);
                        self.visiting.remove(&key);
                        self.ptr_type("*", inner_di)
                    }
                }
                Ty::Str => {
                    let u8_ty = self.basic_type("u8", 8, DW_ATE_UNSIGNED);
                    let ptr_ty = self.ptr_type("*u8", u8_ty);
                    let usize_ty = self.basic_type("usize", 64, DW_ATE_UNSIGNED);
                    let mut members = [
                        self.member_type(di_file, "ptr", 64, 64, 0, ptr_ty),
                        self.member_type(di_file, "len", 64, 64, 64, usize_ty),
                    ];
                    self.struct_type(di_file, "Str", 128, 64, &mut members, "ks.Str")
                }
                Ty::Slice(inner) | Ty::SliceMut(inner) => {
                    let inner_di = self.lower_di_type(inner, hir, di_file);
                    let ptr_ty = self.ptr_type("*elem", inner_di);
                    let usize_ty = self.basic_type("usize", 64, DW_ATE_UNSIGNED);
                    let mut members = [
                        self.member_type(di_file, "ptr", 64, 64, 0, ptr_ty),
                        self.member_type(di_file, "len", 64, 64, 64, usize_ty),
                    ];
                    self.struct_type(di_file, "Slice", 128, 64, &mut members, &key)
                }
                Ty::Array { elem, len } => {
                    let elem_di = self.lower_di_type(elem, hir, di_file);
                    let (elem_size, elem_align) = super::types::ty_abi_size_align(elem, hir);
                    let total_bits = (elem_size as u64)
                        .saturating_mul(*len as u64)
                        .saturating_mul(8);
                    let mut sub = [LLVMDIBuilderGetOrCreateSubrange(
                        self.raw_dib,
                        0,
                        *len as i64,
                    )];
                    LLVMDIBuilderCreateArrayType(
                        self.raw_dib,
                        total_bits,
                        elem_align * 8,
                        elem_di,
                        sub.as_mut_ptr(),
                        1,
                    )
                }
                Ty::Simd { elem, len } => {
                    let elem_di = self.lower_di_type(elem, hir, di_file);
                    let (total_size, total_align) = super::types::ty_abi_size_align(ty, hir);
                    let mut sub = [LLVMDIBuilderGetOrCreateSubrange(
                        self.raw_dib,
                        0,
                        *len as i64,
                    )];
                    LLVMDIBuilderCreateVectorType(
                        self.raw_dib,
                        (total_size as u64).saturating_mul(8),
                        total_align * 8,
                        elem_di,
                        sub.as_mut_ptr(),
                        1,
                    )
                }
                Ty::Mask { len, .. } => {
                    let bool_di = self.basic_type("bool", 8, DW_ATE_BOOLEAN);
                    let (total_size, total_align) = super::types::ty_abi_size_align(ty, hir);
                    let mut sub = [LLVMDIBuilderGetOrCreateSubrange(
                        self.raw_dib,
                        0,
                        *len as i64,
                    )];
                    LLVMDIBuilderCreateVectorType(
                        self.raw_dib,
                        (total_size as u64).saturating_mul(8),
                        total_align * 8,
                        bool_di,
                        sub.as_mut_ptr(),
                        1,
                    )
                }
                Ty::Tuple(elems) => {
                    let (total_size, total_align) = super::types::ty_abi_size_align(ty, hir);
                    let mut offset = 0u64;
                    let mut members: Vec<LLVMMetadataRef> = Vec::with_capacity(elems.len());
                    for (i, ety) in elems.iter().enumerate() {
                        let (es, ea) = super::types::ty_abi_size_align(ety, hir);
                        let (es64, ea64) = (es as u64, ea.max(1) as u64);
                        offset = (offset + ea64 - 1) & !(ea64 - 1);
                        let edi = self.lower_di_type(ety, hir, di_file);
                        members.push(self.member_type(
                            di_file,
                            &format!("_{i}"),
                            es64 * 8,
                            ea * 8,
                            offset * 8,
                            edi,
                        ));
                        offset += es64;
                    }
                    self.struct_type(
                        di_file,
                        "Tuple",
                        (total_size as u64) * 8,
                        total_align * 8,
                        &mut members,
                        &key,
                    )
                }
                Ty::Struct(sid) => {
                    let st = &hir.structs[*sid];
                    let (total_size, total_align) = super::types::ty_abi_size_align(ty, hir);
                    if !self.visiting.insert(key.clone()) {
                        return self.basic_type(&st.name, (total_size as u64) * 8, DW_ATE_UNSIGNED);
                    }
                    let mut offset = 0u64;
                    let mut members: Vec<LLVMMetadataRef> = Vec::with_capacity(st.fields.len());
                    for (fname, fty) in &st.fields {
                        let (fs, fa) = super::types::ty_abi_size_align(fty, hir);
                        let (fs64, fa64) = (fs as u64, fa.max(1) as u64);
                        offset = (offset + fa64 - 1) & !(fa64 - 1);
                        let fdi = self.lower_di_type(fty, hir, di_file);
                        members.push(self.member_type(
                            di_file,
                            fname,
                            fs64 * 8,
                            fa * 8,
                            offset * 8,
                            fdi,
                        ));
                        offset += fs64;
                    }
                    self.visiting.remove(&key);
                    self.struct_type(
                        di_file,
                        &st.name,
                        (total_size as u64) * 8,
                        total_align * 8,
                        &mut members,
                        &format!("ks.struct.{}", st.name),
                    )
                }
                Ty::Enum(eid) => {
                    let en = &hir.enums[*eid];
                    let (total_size, total_align) = super::types::ty_abi_size_align(ty, hir);
                    let total_size64 = total_size as u64;
                    let total_align64 = total_align as u64;
                    let tag_di = self.basic_type("i32", 32, DW_ATE_SIGNED);
                    let mut members: Vec<LLVMMetadataRef> =
                        vec![self.member_type(di_file, "tag", 32, 32, 0, tag_di)];
                    if total_size64 > 4 {
                        let u8_di = self.basic_type("u8", 8, DW_ATE_UNSIGNED);
                        let pay_offset = total_align64.max(4);
                        let pay_bytes = total_size64.saturating_sub(pay_offset);
                        if pay_bytes > 0 {
                            let mut sub = [LLVMDIBuilderGetOrCreateSubrange(
                                self.raw_dib,
                                0,
                                pay_bytes as i64,
                            )];
                            let arr_di = LLVMDIBuilderCreateArrayType(
                                self.raw_dib,
                                pay_bytes * 8,
                                8,
                                u8_di,
                                sub.as_mut_ptr(),
                                1,
                            );
                            members.push(self.member_type(
                                di_file,
                                "payload",
                                pay_bytes * 8,
                                8,
                                pay_offset * 8,
                                arr_di,
                            ));
                        }
                    }
                    self.struct_type(
                        di_file,
                        &en.name,
                        total_size64 * 8,
                        total_align * 8,
                        &mut members,
                        &format!("ks.enum.{}", en.name),
                    )
                }
                Ty::CFn { .. } | Ty::FnSig { .. } | Ty::BoxedFn { .. } | Ty::Closure(_) => {
                    let u8_ty = self.basic_type("u8", 8, DW_ATE_UNSIGNED);
                    self.ptr_type("fn_ptr", u8_ty)
                }
            }
        };

        self.type_cache.insert(key, di_ty);
        di_ty
    }
}
