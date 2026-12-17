use ks_syntax::{ItemKind, Module};

use super::mono::MonoContext;
use super::{err, SemaError};

pub(super) fn register_items<'a>(
    mono: &mut MonoContext<'a>,
    module: &'a Module,
    is_prelude: bool,
) -> Result<(), SemaError> {
    for item in &module.items {
        match &item.kind {
            ItemKind::Type(t) => {
                if mono.type_defs.contains_key(&t.name) || mono.enum_defs.contains_key(&t.name) {
                    return Err(err(format!("duplicate type `{}`", t.name), t.span));
                }
                mono.type_defs.insert(t.name.clone(), t);
            }
            ItemKind::Enum(e) => {
                if mono.type_defs.contains_key(&e.name) || mono.enum_defs.contains_key(&e.name) {
                    return Err(err(format!("duplicate type `{}`", e.name), e.span));
                }
                if !is_prelude {
                    for v in &e.variants {
                        mono.user_variant_owner
                            .entry(v.name.clone())
                            .or_insert_with(|| e.name.clone());
                    }
                }
                mono.enum_defs.insert(e.name.clone(), e);
            }
            ItemKind::Fn(f) => {
                if mono.fn_defs.contains_key(&f.name) {
                    return Err(err(format!("duplicate function `{}`", f.name), f.span));
                }
                let is_test = item.attrs.iter().any(|a| a.name == "test");
                mono.fn_defs.insert(f.name.clone(), (is_test, f));
            }
            ItemKind::Impl(imp) => {
                mono.impl_defs
                    .entry(imp.target.clone())
                    .or_default()
                    .push(imp);
            }
            ItemKind::Use(_) => {}
        }
    }
    Ok(())
}

/// Instantiates all non-generic items in the user module as monomorphization roots.
pub(super) fn seed_concrete_roots<'a>(
    mono: &mut MonoContext<'a>,
    module: &'a Module,
) -> Result<(), SemaError> {
    for item in &module.items {
        match &item.kind {
            ItemKind::Type(t) if t.generics.is_empty() => {
                mono.instantiate_struct(&t.name, Vec::new(), t.span)?;
            }
            ItemKind::Enum(e) if e.generics.is_empty() => {
                mono.instantiate_enum(&e.name, Vec::new(), e.span)?;
            }
            ItemKind::Fn(f) if f.generics.is_empty() => {
                mono.instantiate_fn(&f.name, Vec::new(), f.span)?;
            }
            ItemKind::Impl(imp) => {
                if !mono.type_defs.contains_key(&imp.target)
                    && !mono.enum_defs.contains_key(&imp.target)
                {
                    return Err(err(
                        format!("unknown impl target type `{}`", imp.target),
                        imp.span,
                    ));
                }
                // Check duplicate method names within the same impl block.
                let mut seen = std::collections::HashSet::new();
                for m in &imp.methods {
                    if !seen.insert(m.name.as_str()) {
                        return Err(err(
                            format!("duplicate method `{}` on `{}`", m.name, imp.target),
                            m.span,
                        ));
                    }
                }
                if imp.generics.is_empty() {
                    for m in &imp.methods {
                        if m.generics.is_empty() {
                            mono.instantiate_method(
                                &imp.target,
                                Vec::new(),
                                &m.name,
                                Vec::new(),
                                m.span,
                            )?;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}
