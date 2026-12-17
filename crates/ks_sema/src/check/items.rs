use std::collections::{HashMap, HashSet};

use ks_syntax::{ItemKind, Module};

use crate::hir::Ty;

use super::modules::{ModScope, TargetKey, PRELUDE_MOD};
use super::mono::MonoContext;
use super::{err, SemaError};

/// Pass 1: register all top-level items (types, enums, traits, functions) per module.
pub(super) fn register_module_items<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    mod_name: String,
    module: &'a Module,
) -> Result<(), SemaError> {
    while mono.mod_scopes.len() <= mod_id {
        mono.mod_scopes.push(ModScope::new(String::new()));
    }
    mono.mod_scopes[mod_id].name = mod_name;

    for item in &module.items {
        let is_pub = item.is_pub || mod_id == PRELUDE_MOD;
        match &item.kind {
            ItemKind::Type(t) => {
                let key = (mod_id, t.name.clone());
                if mono.type_defs.contains_key(&key) || mono.enum_defs.contains_key(&key) {
                    return Err(err(format!("duplicate type `{}`", t.name), t.span));
                }
                mono.type_defs.insert(key, (is_pub, t));
            }
            ItemKind::Enum(e) => {
                let key = (mod_id, e.name.clone());
                if mono.type_defs.contains_key(&key) || mono.enum_defs.contains_key(&key) {
                    return Err(err(format!("duplicate type `{}`", e.name), e.span));
                }
                if mod_id != PRELUDE_MOD {
                    for v in &e.variants {
                        mono.user_variant_owner
                            .entry((mod_id, v.name.clone()))
                            .or_insert_with(|| e.name.clone());
                    }
                }
                mono.enum_defs.insert(key, (is_pub, e));
            }
            ItemKind::Trait(tr) => {
                let key = (mod_id, tr.name.clone());
                if mono.trait_defs.contains_key(&key) {
                    return Err(err(format!("duplicate trait `{}`", tr.name), tr.span));
                }
                mono.trait_defs.insert(key, (is_pub, tr));
            }
            ItemKind::Fn(f) => {
                let key = (mod_id, f.name.clone());
                if mono.fn_defs.contains_key(&key) {
                    return Err(err(format!("duplicate function `{}`", f.name), f.span));
                }
                let is_test = item.attrs.iter().any(|a| a.name == "test");
                mono.fn_defs.insert(key, (is_pub, is_test, f));
            }
            ItemKind::Impl(_) | ItemKind::Use(_) => {}
        }
    }
    Ok(())
}

/// Pass 2: resolve `use` declarations across modules and enforce `pub` visibility on item imports.
pub(super) fn resolve_module_imports(
    mono: &mut MonoContext<'_>,
    mod_id: usize,
    module: &Module,
    name_to_mod: &HashMap<String, usize>,
) -> Result<(), SemaError> {
    for item in &module.items {
        let ItemKind::Use(segments) = &item.kind else {
            continue;
        };
        if segments.is_empty() {
            continue;
        }
        let full = segments.join(".");
        if let Some(&target_mod) = name_to_mod.get(&full) {
            let alias = segments.last().unwrap().clone();
            mono.mod_scopes[mod_id].imported_mods.insert(alias, target_mod);
            continue;
        }
        if segments.len() >= 2 {
            let prefix = segments[..segments.len() - 1].join(".");
            let item_name = segments.last().unwrap();
            if let Some(&target_mod) = name_to_mod.get(&prefix) {
                let key = (target_mod, item_name.clone());
                let found_vis = if let Some(&(is_pub, _)) = mono.type_defs.get(&key) {
                    Some(("type", is_pub))
                } else if let Some(&(is_pub, _)) = mono.enum_defs.get(&key) {
                    Some(("enum", is_pub))
                } else if let Some(&(is_pub, _)) = mono.trait_defs.get(&key) {
                    Some(("trait", is_pub))
                } else if let Some(&(is_pub, _, _)) = mono.fn_defs.get(&key) {
                    Some(("function", is_pub))
                } else {
                    None
                };
                match found_vis {
                    Some((kind, is_pub)) => {
                        mono.check_visibility(mod_id, target_mod, is_pub, kind, item_name, item.span)?;
                        mono.mod_scopes[mod_id]
                            .imported_items
                            .insert(item_name.clone(), (target_mod, item_name.clone()));
                        continue;
                    }
                    None => {
                        return Err(err(
                            format!("no item `{item_name}` in module `{prefix}`"),
                            item.span,
                        ));
                    }
                }
            }
        }
        return Err(err(format!("cannot find module `{full}`"), item.span));
    }
    Ok(())
}

/// Pass 3: register all `impl` blocks (both inherent and `impl Trait for Type`, enforcing
/// coherence and orphan rules).
pub(super) fn register_module_impls<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    module: &'a Module,
) -> Result<(), SemaError> {
    for item in &module.items {
        let ItemKind::Impl(imp) = &item.kind else {
            continue;
        };
        let mut seen = HashSet::new();
        for m in &imp.methods {
            if !seen.insert(m.def.name.as_str()) {
                return Err(err(
                    format!("duplicate method `{}` on `{}`", m.def.name, imp.target),
                    m.def.span,
                ));
            }
        }
        if imp.trait_name.is_some() {
            mono.register_trait_impl(mod_id, imp)?;
        } else {
            let target_key = mono.resolve_target_key(
                mod_id,
                imp.target_mod.as_deref(),
                &imp.target,
                imp.span,
            )?;
            mono.impl_defs
                .entry(target_key)
                .or_default()
                .push((mod_id, imp));
        }
    }
    Ok(())
}

/// Pass 4: seed concrete non-generic roots from user modules onto the monomorphization worklist.
pub(super) fn seed_concrete_roots<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    module: &'a Module,
) -> Result<(), SemaError> {
    for item in &module.items {
        match &item.kind {
            ItemKind::Type(t) if t.generics.is_empty() => {
                mono.instantiate_struct(mod_id, &t.name, Vec::new(), t.span)?;
            }
            ItemKind::Enum(e) if e.generics.is_empty() => {
                mono.instantiate_enum(mod_id, &e.name, Vec::new(), e.span)?;
            }
            ItemKind::Fn(f) if f.generics.is_empty() && !fn_has_fn_param(f) => {
                mono.instantiate_fn(mod_id, &f.name, Vec::new(), f.span)?;
            }
            ItemKind::Impl(imp) if imp.generics.is_empty() => {
                let target_key = mono.resolve_target_key(
                    mod_id,
                    imp.target_mod.as_deref(),
                    &imp.target,
                    imp.span,
                )?;
                let target_ty = match &target_key {
                    TargetKey::Named(tm, tn) => {
                        if mono.type_defs.contains_key(&(*tm, tn.clone())) {
                            if !mono.type_defs[&(*tm, tn.clone())].1.generics.is_empty() {
                                continue;
                            }
                            Ty::Struct(mono.instantiate_struct(*tm, tn, Vec::new(), imp.span)?)
                        } else {
                            if !mono.enum_defs[&(*tm, tn.clone())].1.generics.is_empty() {
                                continue;
                            }
                            Ty::Enum(mono.instantiate_enum(*tm, tn, Vec::new(), imp.span)?)
                        }
                    }
                    TargetKey::Primitive(p) => match Ty::from_primitive_name(p) {
                        Some(ty) => ty,
                        None => continue,
                    },
                    TargetKey::Slice | TargetKey::SliceMut => continue,
                };
                if let Some(tname) = &imp.trait_name {
                    let tkey = mono.resolve_trait_target(
                        mod_id,
                        imp.trait_mod.as_deref(),
                        tname,
                        imp.span,
                    )?;
                    for m in &imp.methods {
                        if m.def.generics.is_empty() && !fn_has_fn_param(&m.def) {
                            mono.instantiate_trait_method(
                                &tkey,
                                &target_ty,
                                &m.def.name,
                                Vec::new(),
                                m.def.span,
                            )?;
                        }
                    }
                } else {
                    for m in &imp.methods {
                        if m.def.generics.is_empty() && !fn_has_fn_param(&m.def) {
                            mono.instantiate_inherent_method(
                                mod_id,
                                &target_key,
                                &target_ty,
                                Vec::new(),
                                &m.def.name,
                                Vec::new(),
                                m.def.span,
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

pub(super) fn fn_has_fn_param(f: &ks_syntax::FnDef) -> bool {
    f.params
        .iter()
        .any(|p| matches!(p.ty.kind, ks_syntax::TypeExprKind::Fn { .. }))
}
