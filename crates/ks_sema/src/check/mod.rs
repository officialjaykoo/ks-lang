mod closures;
mod ctors;
mod exprs;
mod fmt;
mod intrinsics;
mod items;
mod iter_dispatch;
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
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct ModuleError {
    /// Index into the user `SourceModule` slice (`None` if originating in the prelude).
    pub mod_idx: Option<usize>,
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
}

pub(super) fn err(message: impl Into<String>, span: Span) -> SemaError {
    let message = message.into();
    let (code, hint) = classify_sema_error(&message);
    SemaError {
        code,
        message,
        hint,
        span,
    }
}

fn classify_sema_error(msg: &str) -> (&'static str, Option<String>) {
    if msg.contains("undefined variable") {
        ("E0003", Some("check the spelling or declare the binding with `let` / `var`".into()))
    } else if msg.contains("undefined function") || msg.contains("unknown method") {
        ("E0004", Some("check the name, receiver type, or `use` imports".into()))
    } else if msg.contains("unknown type") || msg.contains("unknown trait") || msg.contains("unknown struct") || msg.contains("unknown enum") {
        ("E0005", Some("import the type/trait with `use` or check its spelling".into()))
    } else if msg.contains("duplicate ") {
        ("E0007", Some("rename one of the duplicate definitions".into()))
    } else if msg.contains("cannot mutate immutable") || msg.contains("cannot pass immutable") || msg.contains("cannot call mutating method") || msg.contains("cannot capture immutable") {
        ("E0008", Some("declare the binding with `var` instead of `let`".into()))
    } else if msg.contains("parameter is `inout`") {
        ("E0009", Some("prefix the argument with `&` at the call site".into()))
    } else if msg.contains("parameter is `sink`") {
        ("E0009", Some("prefix the argument with `move` (or pass `x.copy()`)".into()))
    } else if msg.contains("unexpected `&`") {
        ("E0009", Some("remove `&` from this argument".into()))
    } else if msg.contains("exclusivity violation") {
        ("E0010", Some("pass distinct variables or copy one argument first with `.copy()`".into()))
    } else if msg.contains("use of moved value") || msg.contains("cannot move out of borrowed") {
        ("E0011", Some("call `.copy()` before moving, or re-assign the `var` before reusing it".into()))
    } else if msg.contains("non-exhaustive `match`") {
        ("E0012", Some("add arms for the missing cases or a catch-all `_ => ...` arm".into()))
    } else if msg.contains("must be qualified as") {
        ("E0013", Some("prefix user enum variants with their enum name (`Enum.Variant`)".into()))
    } else if msg.contains("cannot infer type") || msg.contains("type argument(s)") {
        ("E0014", Some("specify explicit type arguments in brackets, e.g. `f[i64](...)`".into()))
    } else if msg.contains("does not implement trait") {
        ("E0015", Some("add `impl Trait for Type { ... }` for this type".into()))
    } else if msg.contains("missing required method") || msg.contains("missing associated type") || msg.contains("not a member of trait") || msg.contains("has no associated type") || msg.contains("has convention") {
        ("E0016", Some("check the trait definition and implement all required methods and associated types".into()))
    } else if msg.contains("conflicting implementations") {
        ("E0017", Some("keep at most one `impl Trait for Type` per `(Trait, Type)` pair".into()))
    } else if msg.contains("orphan rule violation") {
        ("E0018", Some("define either the trait or a local wrapper `type` in the current package".into()))
    } else if msg.contains("`?`") {
        ("E0019", Some("use `?` only on `Option`/`Result` inside a function returning a matching `Option`/`Result`".into()))
    } else if msg.contains("cannot find module") || msg.contains("no item `") || msg.contains("no function `") || msg.contains("no type `") || msg.contains("no trait `") || msg.contains("unknown module") {
        ("E0020", Some("verify the `.ks` file path and exported item name".into()))
    } else if msg.contains("is private") {
        ("E0021", Some("mark the item or method with `pub` in its defining module".into()))
    } else if msg.contains("cannot call `.to_") || msg.contains("cannot call `.try_to_") || msg.contains("cannot call `.wrapping_to_") || msg.contains("cannot call `.truncated_to_") || msg.contains("cannot apply unary") || msg.contains("is not implemented for") || msg.contains("cannot index type") || msg.contains("cannot slice type") || msg.contains("arithmetic operator") || msg.contains("compound assignment") {
        ("E0022", Some("use a numeric type or implement the corresponding operator trait".into()))
    } else if msg.contains("inside `defer`") || msg.contains("`errdefer`") {
        ("E0023", Some("keep `defer`/`errdefer` blocks free of `return`, `?`, `break`, and `continue`".into()))
    } else if msg.contains("second-class") {
        ("E0024", Some("use an owned type such as `List[T]` or `String` when storing in fields or returning".into()))
    } else if msg.contains("`Drop.drop`") || msg.contains("compiler intrinsic") {
        ("E0025", Some("let scope exit call `Drop.drop` automatically; do not call internal intrinsics from user code".into()))
    } else if msg.contains("closure") || msg.contains("Box[fn") {
        ("E0026", Some("capture outer variables with `move` for escaping `Box[fn(..)]` closures, or add parameter type annotations".into()))
    } else if msg.contains("format string") || msg.contains("format placeholder") || msg.contains("format specifier") || msg.contains("format precision") || msg.contains("format argument") {
        ("E0027", Some("ensure placeholder types implement `Show` (or `Debug` for `:?`), integer types for `:x`/`:X`/`:b`, and float types for `:.N`".into()))
    } else if msg.contains("`@derive`") {
        ("E0028", Some("supported `@derive` traits on `type`/`enum` are `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Copyable`".into()))
    } else {
        ("E0006", None)
    }
}

#[derive(Clone)]
struct FnSig {
    params: Vec<(ParamConv, Ty)>,
    ret_ty: Ty,
}

struct FnChecker<'a, 'm> {
    mono: &'m mut MonoContext<'a>,
    mod_id: usize,
    subst: &'m HashMap<String, Ty>,
    ret_ty: Ty,
    in_defer: bool,
    locals: Vec<HirLocal>,
    moved: Vec<bool>,
    borrowed: Vec<bool>,
    scopes: Vec<HashMap<String, usize>>,
    capture_map: HashMap<String, closures::CaptureBinding>,
}

/// Single-module entry point (backwards compatible with existing tests).
pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let wrapped = [SourceModule {
        name: "main".into(),
        ast: module.clone(),
    }];
    check_modules(&wrapped).map_err(|e| SemaError {
        code: e.code,
        message: e.message,
        hint: e.hint,
        span: e.span,
    })
}

/// Multi-file entry point: `modules[0]` is the root module, `modules[1..]` are imported modules.
pub fn check_modules(modules: &[SourceModule]) -> Result<HirModule, ModuleError> {
    let prelude_src = prelude::prelude_source();
    let prelude_mod = ks_syntax::parse(&prelude_src)
        .expect("internal error: failed to parse builtin prelude");
    let mut mono = MonoContext::new();

    let to_mod_err = |mod_id: usize, e: SemaError| ModuleError {
        mod_idx: if mod_id == PRELUDE_MOD {
            None
        } else {
            Some(mod_id - 1)
        },
        code: e.code,
        message: e.message,
        hint: e.hint,
        span: e.span,
    };

    // Expand `@derive(...)` attributes into AST `impl` blocks before registration.
    let mut expanded_mods: Vec<SourceModule> = Vec::with_capacity(modules.len());
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        let expanded_ast =
            crate::derive::expand_derives(&sm.ast).map_err(|e| to_mod_err(mid, e))?;
        expanded_mods.push(SourceModule {
            name: sm.name.clone(),
            ast: expanded_ast,
        });
    }
    let modules = &expanded_mods;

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

    // Pass 5: drain the monomorphization worklist, instantiating `Drop.drop` impls
    // for all reachable structs/enums until a fixpoint is reached.
    let mut struct_drops: Vec<Option<usize>> = Vec::new();
    let mut enum_drops: Vec<Option<usize>> = Vec::new();
    let drop_trait_key = (PRELUDE_MOD, "Drop".to_string());

    loop {
        while let Some(task) = mono.worklist.pop_front() {
            let ret_ty = mono.fn_sigs[task.fn_id].ret_ty.clone();
            let param_sigs = mono.fn_sigs[task.fn_id].params.clone();
            let task_mod = task.mod_id;
            let mut checker = FnChecker {
                mono: &mut mono,
                mod_id: task_mod,
                subst: &task.subst,
                ret_ty: ret_ty.clone(),
                in_defer: false,
                locals: Vec::new(),
                moved: Vec::new(),
                borrowed: Vec::new(),
                scopes: vec![HashMap::new()],
                capture_map: HashMap::new(),
            };
            let mut hir_params = Vec::with_capacity(task.body.params().len());
            for (idx, p) in task.body.params().iter().enumerate() {
                let (conv, ty) = param_sigs[idx].clone();
                let is_param_ptr = matches!(conv, ParamConv::Inout) || ty.is_aggregate();
                let mutable = matches!(conv, ParamConv::Inout | ParamConv::Sink);
                let needs_drop =
                    conv == ParamConv::Sink && checker.mono.ty_needs_drop(&ty);
                let local_id = checker.add_local_with_drop(
                    p.name.clone(),
                    ty.clone(),
                    mutable,
                    is_param_ptr,
                    needs_drop,
                );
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

        // Instantiate `Drop.drop` for any newly created concrete structs and enums.
        let mut added_drop = false;
        while struct_drops.len() < mono.structs.len() {
            let sid = struct_drops.len();
            let ty = Ty::Struct(sid);
            let span = Span::new(0, 0);
            let drop_fid = mono
                .instantiate_trait_method(&drop_trait_key, &ty, "drop", Vec::new(), span)
                .map_err(|e| to_mod_err(mono.struct_origin[sid].0, e))?
                .map(|(fid, _)| fid);
            if drop_fid.is_some() {
                added_drop = true;
            }
            struct_drops.push(drop_fid);
        }
        while enum_drops.len() < mono.enums.len() {
            let eid = enum_drops.len();
            let ty = Ty::Enum(eid);
            let span = Span::new(0, 0);
            let drop_fid = mono
                .instantiate_trait_method(&drop_trait_key, &ty, "drop", Vec::new(), span)
                .map_err(|e| to_mod_err(mono.enum_origin[eid].0, e))?
                .map(|(fid, _)| fid);
            if drop_fid.is_some() {
                added_drop = true;
            }
            enum_drops.push(drop_fid);
        }
        if !added_drop && mono.worklist.is_empty() {
            break;
        }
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
        closures: mono.closures,
        struct_drops,
        enum_drops,
    })
}
