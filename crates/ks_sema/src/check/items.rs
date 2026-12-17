use std::collections::HashMap;

use ks_syntax::{FnDef, ItemKind, Module, TypeArg, TypeExpr, TypeExprKind};

use crate::hir::*;

use super::{err, FnSig, MethodEntry, SemaError};

pub(super) struct CollectedItems<'a> {
    pub(super) struct_map: HashMap<String, usize>,
    pub(super) structs: Vec<HirStruct>,
    pub(super) enum_map: HashMap<String, usize>,
    pub(super) enums: Vec<HirEnum>,
    pub(super) variant_map: HashMap<String, (usize, usize)>,
    pub(super) fn_map: HashMap<String, usize>,
    pub(super) method_map: HashMap<(Ty, String), MethodEntry>,
    pub(super) fn_sigs: Vec<FnSig>,
    pub(super) fn_asts: Vec<(String, bool, &'a FnDef)>,
}

pub(super) fn collect_items<'a>(module: &'a Module) -> Result<CollectedItems<'a>, SemaError> {
    let mut struct_map: HashMap<String, usize> = HashMap::new();
    let mut structs: Vec<HirStruct> = Vec::new();
    let mut enum_map: HashMap<String, usize> = HashMap::new();
    let mut enums: Vec<HirEnum> = Vec::new();
    let mut variant_map: HashMap<String, (usize, usize)> = HashMap::new();

    // Pass 1: register struct and enum names.
    for item in &module.items {
        match &item.kind {
            ItemKind::Type(t) => {
                if struct_map.contains_key(&t.name) || enum_map.contains_key(&t.name) {
                    return Err(err(format!("duplicate type `{}`", t.name), t.span));
                }
                let id = structs.len();
                struct_map.insert(t.name.clone(), id);
                structs.push(HirStruct {
                    name: t.name.clone(),
                    fields: Vec::new(),
                });
            }
            ItemKind::Enum(e) => {
                if struct_map.contains_key(&e.name) || enum_map.contains_key(&e.name) {
                    return Err(err(format!("duplicate type `{}`", e.name), e.span));
                }
                let id = enums.len();
                enum_map.insert(e.name.clone(), id);
                enums.push(HirEnum {
                    name: e.name.clone(),
                    variants: Vec::new(),
                });
            }
            _ => {}
        }
    }

    // Pass 2: resolve struct fields and enum variants.
    for item in &module.items {
        match &item.kind {
            ItemKind::Type(t) => {
                let id = struct_map[&t.name];
                let mut fields = Vec::with_capacity(t.fields.len());
                for f in &t.fields {
                    let ty = resolve_type(&f.ty, &struct_map, &enum_map)?;
                    fields.push((f.name.clone(), ty));
                }
                structs[id].fields = fields;
            }
            ItemKind::Enum(e) => {
                let eid = enum_map[&e.name];
                let mut variants = Vec::with_capacity(e.variants.len());
                for (vidx, v) in e.variants.iter().enumerate() {
                    let mut fields = Vec::with_capacity(v.fields.len());
                    for f in &v.fields {
                        let ty = resolve_type(&f.ty, &struct_map, &enum_map)?;
                        fields.push((f.name.clone(), ty));
                    }
                    variant_map.insert(v.name.clone(), (eid, vidx));
                    variants.push(HirVariant {
                        name: v.name.clone(),
                        fields,
                    });
                }
                enums[eid].variants = variants;
            }
            _ => {}
        }
    }

    // Pass 3: register free functions and impl methods.
    let mut fn_map: HashMap<String, usize> = HashMap::new();
    let mut method_map: HashMap<(Ty, String), MethodEntry> = HashMap::new();
    let mut fn_sigs: Vec<FnSig> = Vec::new();
    let mut fn_asts: Vec<(String, bool, &'a FnDef)> = Vec::new();

    for item in &module.items {
        match &item.kind {
            ItemKind::Fn(f) => {
                if fn_map.contains_key(&f.name) {
                    return Err(err(format!("duplicate function `{}`", f.name), f.span));
                }
                let is_test = item.attrs.iter().any(|a| a.name == "test");
                let mut params = Vec::with_capacity(f.params.len());
                for p in &f.params {
                    let ty = resolve_type(&p.ty, &struct_map, &enum_map)?;
                    params.push((p.conv, ty));
                }
                let ret_ty = match &f.ret_ty {
                    Some(t) => resolve_type(t, &struct_map, &enum_map)?,
                    None => Ty::Unit,
                };
                if is_test && (!params.is_empty() || ret_ty != Ty::Unit) {
                    return Err(err(
                        "`@test` functions must take no parameters and return `()`",
                        f.span,
                    ));
                }
                let id = fn_sigs.len();
                fn_map.insert(f.name.clone(), id);
                fn_sigs.push(FnSig { params, ret_ty });
                fn_asts.push((f.name.clone(), is_test, f));
            }
            ItemKind::Impl(imp) => {
                let target_ty = if let Some(&sid) = struct_map.get(&imp.target) {
                    Ty::Struct(sid)
                } else if let Some(&eid) = enum_map.get(&imp.target) {
                    Ty::Enum(eid)
                } else {
                    return Err(err(
                        format!("unknown impl target type `{}`", imp.target),
                        imp.span,
                    ));
                };
                for m in &imp.methods {
                    let key = (target_ty.clone(), m.name.clone());
                    if method_map.contains_key(&key) {
                        return Err(err(
                            format!("duplicate method `{}` on `{}`", m.name, imp.target),
                            m.span,
                        ));
                    }
                    let has_self = m.params.first().is_some_and(|p| p.is_self);
                    let mut params = Vec::with_capacity(m.params.len());
                    for p in &m.params {
                        let ty = resolve_type(&p.ty, &struct_map, &enum_map)?;
                        params.push((p.conv, ty));
                    }
                    let ret_ty = match &m.ret_ty {
                        Some(t) => resolve_type(t, &struct_map, &enum_map)?,
                        None => Ty::Unit,
                    };
                    let id = fn_sigs.len();
                    let mangled = format!("{}__{}", imp.target, m.name);
                    method_map.insert(
                        key,
                        MethodEntry {
                            fn_id: id,
                            has_self,
                        },
                    );
                    fn_sigs.push(FnSig { params, ret_ty });
                    fn_asts.push((mangled, false, m));
                }
            }
            _ => {}
        }
    }

    Ok(CollectedItems {
        struct_map,
        structs,
        enum_map,
        enums,
        variant_map,
        fn_map,
        method_map,
        fn_sigs,
        fn_asts,
    })
}

pub(super) fn resolve_type(
    ty: &TypeExpr,
    struct_map: &HashMap<String, usize>,
    enum_map: &HashMap<String, usize>,
) -> Result<Ty, SemaError> {
    match &ty.kind {
        TypeExprKind::Unit => Ok(Ty::Unit),
        TypeExprKind::Named { name, args } => match name.as_str() {
            "bool" => Ok(Ty::Bool),
            "u8" => Ok(Ty::U8),
            "i64" => Ok(Ty::I64),
            "usize" => Ok(Ty::Usize),
            "f64" => Ok(Ty::F64),
            "Str" => Ok(Ty::Str),
            "Array" => {
                if args.len() != 2 {
                    return Err(err("`Array` expects 2 arguments: `Array[T, N]`", ty.span));
                }
                let elem = match &args[0] {
                    TypeArg::Type(t) => resolve_type(t, struct_map, enum_map)?,
                    TypeArg::ConstInt(_, s) => {
                        return Err(err("first argument to `Array` must be a type", *s));
                    }
                };
                let len = match &args[1] {
                    TypeArg::ConstInt(n, _) => *n as usize,
                    TypeArg::Type(t) => {
                        return Err(err(
                            "second argument to `Array` must be a constant integer",
                            t.span,
                        ));
                    }
                };
                Ok(Ty::Array {
                    elem: Box::new(elem),
                    len,
                })
            }
            other => {
                if let Some(&id) = struct_map.get(other) {
                    Ok(Ty::Struct(id))
                } else if let Some(&id) = enum_map.get(other) {
                    Ok(Ty::Enum(id))
                } else {
                    Err(err(format!("unknown type `{other}`"), ty.span))
                }
            }
        },
        TypeExprKind::Tuple(_) => Err(err("tuple types are not yet implemented in stage 1", ty.span)),
    }
}
