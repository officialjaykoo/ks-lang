mod ctors;
mod exprs;
mod items;
mod methods;
mod mono;
mod moves;
mod patterns;
mod prelude;
mod stmts;

use std::collections::HashMap;

use ks_syntax::{Module, ParamConv, Span};

use crate::hir::*;

use self::mono::MonoContext;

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

struct FnSig {
    params: Vec<(ParamConv, Ty)>,
    ret_ty: Ty,
}

struct FnChecker<'a, 'm> {
    mono: &'m mut MonoContext<'a>,
    subst: &'m HashMap<String, Ty>,
    ret_ty: Ty,
    locals: Vec<HirLocal>,
    moved: Vec<bool>,
    scopes: Vec<HashMap<String, usize>>,
}

pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let prelude_mod = ks_syntax::parse(prelude::PRELUDE_SRC)
        .expect("internal error: failed to parse builtin prelude");
    let mut mono = MonoContext::new();
    items::register_items(&mut mono, &prelude_mod, true)?;
    items::register_items(&mut mono, module, false)?;
    items::seed_concrete_roots(&mut mono, module)?;

    // Drain the monomorphization worklist until all reachable instantiations are checked.
    while let Some(task) = mono.worklist.pop_front() {
        let ret_ty = mono.fn_sigs[task.fn_id].ret_ty.clone();
        let param_sigs = mono.fn_sigs[task.fn_id].params.clone();
        let mut checker = FnChecker {
            mono: &mut mono,
            subst: &task.subst,
            ret_ty: ret_ty.clone(),
            locals: Vec::new(),
            moved: Vec::new(),
            scopes: vec![HashMap::new()],
        };
        let mut hir_params = Vec::with_capacity(task.def.params.len());
        for (idx, p) in task.def.params.iter().enumerate() {
            let (conv, ty) = param_sigs[idx].clone();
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
        let body = checker.check_block(&task.def.body, Some(&ret_ty))?;
        if body.ty != ret_ty {
            return Err(err(
                format!(
                    "function `{}` returns `{}`, expected `{}`",
                    task.def.name,
                    body.ty.display(&checker.mono.structs, &checker.mono.enums),
                    ret_ty.display(&checker.mono.structs, &checker.mono.enums)
                ),
                task.def.body.span,
            ));
        }
        let locals = checker.locals;
        mono.functions[task.fn_id] = Some(HirFn {
            name: task.mangled_name,
            is_test: task.is_test,
            params: hir_params,
            ret_ty,
            locals,
            body,
        });
    }

    let functions = mono
        .functions
        .into_iter()
        .map(|f| f.expect("monomorphized function body missing"))
        .collect();

    Ok(HirModule {
        structs: mono.structs,
        enums: mono.enums,
        functions,
    })
}
