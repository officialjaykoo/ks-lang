//! `io: Io` in a parameter list.
//!
//! `Io` is a trait, so `fn f(io: Io)` is short for `fn f[I: Io](io: I)`: each such parameter gets
//! a type parameter of its own, which callers never name. Only `Io` can be written this way.

use ks_syntax::*;

use crate::hir::Ty;

use super::modules::PRELUDE_MOD;
use super::{FnChecker, SemaError};

const IO: &str = "Io";

/// The name of the type parameter behind parameter `param`. No source text can spell it.
fn hidden_name(param: &str) -> String {
    format!("{IO}({param})")
}

pub(super) fn is_hidden(g: &GenericParam) -> bool {
    g.name.starts_with("Io(")
}

/// Gives every `io: Io` parameter in `module` its type parameter, unless `Io` is something else there.
pub(super) fn expand_io_params(module: &mut Module) {
    // A module with an `Io` of its own means that one.
    let own = |item: &Item| match &item.kind {
        ItemKind::Type(t) => t.name == IO,
        ItemKind::Enum(e) => e.name == IO,
        ItemKind::Trait(t) => t.name == IO,
        ItemKind::Use(path) => path.last().is_some_and(|n| n == IO),
        _ => false,
    };
    if !module.items.iter().any(own) {
        expand_items(module);
    }
}

/// `expand_io_params` also if the module declares `Io`, as std does.
pub(crate) fn expand_items(module: &mut Module) {
    for item in &mut module.items {
        match &mut item.kind {
            ItemKind::Fn(f) => expand(&[], &mut f.generics, &mut f.params),
            ItemKind::Trait(t) => {
                for m in &mut t.methods {
                    expand(&t.generics, &mut m.generics, &mut m.params);
                }
            }
            ItemKind::Impl(i) => {
                for m in &mut i.methods {
                    expand(&i.generics, &mut m.def.generics, &mut m.def.params);
                }
            }
            _ => {}
        }
    }
}

fn expand(outer: &[GenericParam], generics: &mut Vec<GenericParam>, params: &mut [Param]) {
    if outer.iter().chain(generics.iter()).any(|g| g.name == IO) {
        return;
    }
    for p in params {
        let TypeExprKind::Named { qualifier: None, name, args } = &mut p.ty.kind else {
            continue;
        };
        if name != IO || !args.is_empty() || p.conv == ParamConv::Comptime {
            continue;
        }
        *name = hidden_name(&p.name);
        generics.push(GenericParam {
            is_comptime: false,
            name: name.clone(),
            const_ty: None,
            bounds: vec![IO.into()],
            assoc: Vec::new(),
            span: p.ty.span,
        });
    }
}

impl FnChecker<'_, '_> {
    /// Adds the types of `io: Io` parameters to the type arguments a call gives.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn add_io_type_args(
        &mut self,
        def_mod: usize,
        generics: &[GenericParam],
        mut known: std::collections::HashMap<String, Ty>,
        params: &[Param],
        args: &[CallArg],
        mut given: Vec<Ty>,
    ) -> Result<Vec<Ty>, SemaError> {
        let Some(hidden) = generics.get(given.len()..).filter(|h| !h.is_empty() && h.iter().all(is_hidden)) else {
            return Ok(given);
        };
        known.extend(generics.iter().map(|g| g.name.clone()).zip(given.iter().cloned()));
        let found = self.infer_type_args(def_mod, hidden, known, params, &None, args, None)?;
        given.extend(hidden.iter().filter_map(|g| found.get(&g.name).cloned()));
        Ok(given)
    }

    /// `main` and tests may make an `Io` without a parameter that says so, so nothing may call them.
    pub(super) fn check_not_program_start(&self, mod_id: usize, name: &str, span: Span) -> Result<(), SemaError> {
        let (_, is_test, _) = self.mono.fn_defs[&(mod_id, name.to_string())];
        if !(is_test || name == "main" && mod_id == 1) {
            return Ok(());
        }
        Err(SemaError {
            code: "E0042",
            message: format!("`{name}` starts a program or a test, so other code cannot call it"),
            hint: Some("move what both need into a function that takes `io: Io`".into()),
            span,
            fixes: Vec::new(),
        })
    }

    /// `BlockingIo.new()` is where a program gets its `Io`, so only `main` and tests may call it.
    pub(super) fn check_makes_io(&mut self, type_mod: usize, type_name: &str, method: &str, span: Span) -> Result<(), SemaError> {
        let makes_io = type_mod == PRELUDE_MOD && (type_name == "BlockingIo" || type_name == "EventedIo") && method == "new";
        self.makes_io |= makes_io;
        if !makes_io || self.may_make_io || self.mod_id == PRELUDE_MOD {
            return Ok(());
        }
        Err(SemaError {
            code: "E0042",
            message: format!("`{type_name}.new()` is only allowed in `main` and in `@test` functions"),
            hint: Some("take `io: Io` as a parameter and pass it on from `main`".into()),
            span,
            fixes: Vec::new(),
        })
    }
}

/// True if `f` of module `mod_id` is the program's `main` or a test.
pub(super) fn starts_program(mono: &super::mono::MonoContext<'_>, mod_id: usize, body: &super::mono::MonoBody<'_>) -> bool {
    let super::mono::MonoBody::Fn(f) = body else {
        return false;
    };
    let Some((_, is_test, def)) = mono.fn_defs.get(&(mod_id, f.name.clone())) else {
        return false;
    };
    // Not a method of the same name.
    std::ptr::eq(*def, *f) && (*is_test || f.name == "main" && mod_id == 1)
}
