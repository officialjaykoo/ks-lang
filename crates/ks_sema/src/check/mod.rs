mod exprs;
mod items;
mod methods;
mod moves;
mod patterns;

use std::collections::HashMap;

use ks_syntax::{Module, ParamConv, Span};

use crate::hir::*;

#[derive(Debug, Clone)]
pub struct SemaError {
    pub message: String,
    pub span: Span,
}

pub(super) fn err(message: impl Into<String>, span: Span) -> SemaError {
    SemaError {
        message: message.into(),
        span,
    }
}

pub(super) struct FnSig {
    pub(super) params: Vec<(ParamConv, Ty)>,
    pub(super) ret_ty: Ty,
}

pub(super) struct MethodEntry {
    pub(super) fn_id: usize,
    pub(super) has_self: bool,
}

pub(super) struct FnChecker<'a> {
    pub(super) structs: &'a [HirStruct],
    pub(super) struct_map: &'a HashMap<String, usize>,
    pub(super) enums: &'a [HirEnum],
    pub(super) enum_map: &'a HashMap<String, usize>,
    pub(super) variant_map: &'a HashMap<String, (usize, usize)>,
    pub(super) fn_map: &'a HashMap<String, usize>,
    pub(super) method_map: &'a HashMap<(Ty, String), MethodEntry>,
    pub(super) fn_sigs: &'a [FnSig],
    pub(super) ret_ty: Ty,
    pub(super) locals: Vec<HirLocal>,
    pub(super) moved: Vec<bool>,
    pub(super) scopes: Vec<HashMap<String, usize>>,
}

pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let items::CollectedItems {
        struct_map,
        structs,
        enum_map,
        enums,
        variant_map,
        fn_map,
        method_map,
        fn_sigs,
        fn_asts,
    } = items::collect_items(module)?;

    // Pass 4: type-check each function/method body.
    let mut functions = Vec::with_capacity(fn_asts.len());
    for (fn_id, (mangled_name, is_test, f)) in fn_asts.iter().enumerate() {
        let mut checker = FnChecker {
            structs: &structs,
            struct_map: &struct_map,
            enums: &enums,
            enum_map: &enum_map,
            variant_map: &variant_map,
            fn_map: &fn_map,
            method_map: &method_map,
            fn_sigs: &fn_sigs,
            ret_ty: fn_sigs[fn_id].ret_ty.clone(),
            locals: Vec::new(),
            moved: Vec::new(),
            scopes: vec![HashMap::new()],
        };
        let mut hir_params = Vec::with_capacity(f.params.len());
        for (idx, p) in f.params.iter().enumerate() {
            let (conv, ty) = fn_sigs[fn_id].params[idx].clone();
            let is_param_ptr = matches!(conv, ParamConv::Inout) || ty.is_aggregate();
            let mutable = matches!(conv, ParamConv::Inout | ParamConv::Sink);
            let local_id = checker.add_local(p.name.clone(), ty.clone(), mutable, is_param_ptr);
            hir_params.push(HirParam {
                conv,
                name: p.name.clone(),
                ty,
                local_id,
            });
        }
        let body = checker.check_block(&f.body, Some(&checker.ret_ty.clone()))?;
        if body.ty != checker.ret_ty {
            return Err(err(
                format!(
                    "function `{}` returns `{}`, expected `{}`",
                    f.name,
                    body.ty.display(&structs, &enums),
                    checker.ret_ty.display(&structs, &enums)
                ),
                f.body.span,
            ));
        }
        functions.push(HirFn {
            name: mangled_name.clone(),
            is_test: *is_test,
            params: hir_params,
            ret_ty: checker.ret_ty,
            locals: checker.locals,
            body,
        });
    }

    Ok(HirModule {
        structs,
        enums,
        functions,
    })
}
