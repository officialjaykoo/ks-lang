mod ctors;
mod exprs;
mod items;
mod methods;
mod modules;
mod mono;
mod moves;
mod patterns;
mod prelude;
mod stmts;
mod traits;

use std::collections::HashMap;

use ks_syntax::{Module, ParamConv, Span};

use crate::hir::*;

pub use self::modules::SourceModule;
use self::modules::PRELUDE_MOD;
use self::mono::MonoContext;

#[derive(Debug, Clone)]
pub struct SemaError {
    pub message: String,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ModuleError {
    /// Index into the user `SourceModule` slice (`None` if originating in the prelude).
    pub mod_idx: Option<usize>,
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
    mod_id: usize,
    subst: &'m HashMap<String, Ty>,
    ret_ty: Ty,
    locals: Vec<HirLocal>,
    moved: Vec<bool>,
    scopes: Vec<HashMap<String, usize>>,
}

/// Single-module entry point (backwards compatible with existing tests).
pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let wrapped = [SourceModule {
        name: "main".into(),
        ast: module.clone(),
    }];
    check_modules(&wrapped).map_err(|e| SemaError {
        message: e.message,
        span: e.span,
    })
}

/// Multi-file entry point: `modules[0]` is the root module, `modules[1..]` are imported modules.
pub fn check_modules(modules: &[SourceModule]) -> Result<HirModule, ModuleError> {
    let prelude_mod = ks_syntax::parse(prelude::PRELUDE_SRC)
        .expect("internal error: failed to parse builtin prelude");
    let mut mono = MonoContext::new();

    let to_mod_err = |mod_id: usize, e: SemaError| ModuleError {
        mod_idx: if mod_id == PRELUDE_MOD {
            None
        } else {
            Some(mod_id - 1)
        },
        message: e.message,
        span: e.span,
    };

    // Pass 1: register top-level items in prelude (mod 0) and user modules (1..=N).
    items::register_module_items(&mut mono, PRELUDE_MOD, "prelude".into(), &prelude_mod)
        .map_err(|e| to_mod_err(PRELUDE_MOD, e))?;

    let mut name_to_mod: HashMap<String, usize> = HashMap::new();
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        name_to_mod.insert(sm.name.clone(), mid);
        items::register_module_items(&mut mono, mid, sm.name.clone(), &sm.ast)
            .map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 2: resolve `use` imports and check item visibility.
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        items::resolve_module_imports(&mut mono, mid, &sm.ast, &name_to_mod)
            .map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 3: register impl blocks (inherent and `impl Trait for Type`, enforcing coherence & orphan rule).
    items::register_module_impls(&mut mono, PRELUDE_MOD, &prelude_mod)
        .map_err(|e| to_mod_err(PRELUDE_MOD, e))?;
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        items::register_module_impls(&mut mono, mid, &sm.ast).map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 4: seed concrete roots from all user modules.
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        items::seed_concrete_roots(&mut mono, mid, &sm.ast).map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 5: drain the monomorphization worklist until all reachable instantiations are checked.
    while let Some(task) = mono.worklist.pop_front() {
        let ret_ty = mono.fn_sigs[task.fn_id].ret_ty.clone();
        let param_sigs = mono.fn_sigs[task.fn_id].params.clone();
        let task_mod = task.mod_id;
        let mut checker = FnChecker {
            mono: &mut mono,
            mod_id: task_mod,
            subst: &task.subst,
            ret_ty: ret_ty.clone(),
            locals: Vec::new(),
            moved: Vec::new(),
            scopes: vec![HashMap::new()],
        };
        let mut hir_params = Vec::with_capacity(task.body.params().len());
        for (idx, p) in task.body.params().iter().enumerate() {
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
        let body = checker
            .check_block(task.body.block(), Some(&ret_ty))
            .map_err(|e| to_mod_err(task_mod, e))?;
        if body.ty != ret_ty {
            return Err(to_mod_err(
                task_mod,
                err(
                    format!(
                        "function `{}` returns `{}`, expected `{}`",
                        task.body.name(),
                        body.ty.display(&checker.mono.structs, &checker.mono.enums),
                        ret_ty.display(&checker.mono.structs, &checker.mono.enums)
                    ),
                    task.body.block().span,
                ),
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
