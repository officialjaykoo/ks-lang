use std::collections::{HashMap, VecDeque};

use ks_syntax::{EnumDef, FnDef, ImplDef, Span, TypeArg, TypeDef, TypeExpr, TypeExprKind};

use crate::hir::*;

use super::{err, FnSig, SemaError};

pub(super) struct MonoTask<'a> {
    pub(super) fn_id: usize,
    pub(super) mangled_name: String,
    pub(super) is_test: bool,
    pub(super) def: &'a FnDef,
    pub(super) subst: HashMap<String, Ty>,
}

/// Demand-driven monomorphization collector (inspired by `rustc_monomorphize::collector`).
///
/// Concrete roots (`main`, `@test` functions, and non-generic functions/methods) seed
/// `worklist`; instantiating generic structs, enums, functions, and methods during
/// type-checking memoizes concrete `HirStruct` / `HirEnum` / `HirFn` entries and enqueues
/// newly discovered function bodies onto `worklist`.
pub(super) struct MonoContext<'a> {
    pub(super) type_defs: HashMap<String, &'a TypeDef>,
    pub(super) enum_defs: HashMap<String, &'a EnumDef>,
    pub(super) fn_defs: HashMap<String, (bool, &'a FnDef)>,
    pub(super) impl_defs: HashMap<String, Vec<&'a ImplDef>>,
    /// Maps unqualified user enum variant name -> owning enum name (for suggestion diagnostics).
    pub(super) user_variant_owner: HashMap<String, String>,

    pub(super) structs: Vec<HirStruct>,
    pub(super) struct_insts: HashMap<(String, Vec<Ty>), usize>,
    pub(super) struct_origin: Vec<(String, Vec<Ty>)>,

    pub(super) enums: Vec<HirEnum>,
    pub(super) enum_insts: HashMap<(String, Vec<Ty>), usize>,
    pub(super) enum_origin: Vec<(String, Vec<Ty>)>,

    pub(super) fn_sigs: Vec<FnSig>,
    pub(super) fn_insts: HashMap<(String, Vec<Ty>), usize>,
    pub(super) functions: Vec<Option<HirFn>>,
    pub(super) worklist: VecDeque<MonoTask<'a>>,
}

impl<'a> MonoContext<'a> {
    pub(super) fn new() -> Self {
        Self {
            type_defs: HashMap::new(),
            enum_defs: HashMap::new(),
            fn_defs: HashMap::new(),
            impl_defs: HashMap::new(),
            user_variant_owner: HashMap::new(),
            structs: Vec::new(),
            struct_insts: HashMap::new(),
            struct_origin: Vec::new(),
            enums: Vec::new(),
            enum_insts: HashMap::new(),
            enum_origin: Vec::new(),
            fn_sigs: Vec::new(),
            fn_insts: HashMap::new(),
            functions: Vec::new(),
            worklist: VecDeque::new(),
        }
    }

    pub(super) fn mangle_ty(&self, ty: &Ty) -> String {
        match ty {
            Ty::Unit => "unit".into(),
            Ty::Bool => "bool".into(),
            Ty::U8 => "u8".into(),
            Ty::I64 => "i64".into(),
            Ty::Usize => "usize".into(),
            Ty::F64 => "f64".into(),
            Ty::Str => "Str".into(),
            Ty::Struct(id) => self.structs[*id].name.clone(),
            Ty::Enum(id) => self.enums[*id].name.clone(),
            Ty::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|e| self.mangle_ty(e)).collect();
                format!("tup_{}", parts.join("_"))
            }
            Ty::Array { elem, len } => format!("arr_{}_{}", self.mangle_ty(elem), len),
        }
    }

    pub(super) fn mangle_name(&self, base: &str, args: &[Ty]) -> String {
        if args.is_empty() {
            base.to_string()
        } else {
            let parts: Vec<String> = args.iter().map(|t| self.mangle_ty(t)).collect();
            format!("{base}__{}", parts.join("__"))
        }
    }

    pub(super) fn resolve_type(
        &mut self,
        ty: &TypeExpr,
        subst: &HashMap<String, Ty>,
    ) -> Result<Ty, SemaError> {
        match &ty.kind {
            TypeExprKind::Unit => Ok(Ty::Unit),
            TypeExprKind::Tuple(elems) => {
                if elems.is_empty() {
                    return Ok(Ty::Unit);
                }
                let mut resolved = Vec::with_capacity(elems.len());
                for e in elems {
                    resolved.push(self.resolve_type(e, subst)?);
                }
                Ok(Ty::Tuple(resolved))
            }
            TypeExprKind::Named { name, args } => {
                if let Some(t) = subst.get(name) {
                    if !args.is_empty() {
                        return Err(err(
                            format!("type parameter `{name}` does not take type arguments"),
                            ty.span,
                        ));
                    }
                    return Ok(t.clone());
                }
                match name.as_str() {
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
                            TypeArg::Type(t) => self.resolve_type(t, subst)?,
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
                        let resolved_args = self.resolve_type_args(args, subst)?;
                        if self.type_defs.contains_key(other) {
                            let id = self.instantiate_struct(other, resolved_args, ty.span)?;
                            Ok(Ty::Struct(id))
                        } else if self.enum_defs.contains_key(other) {
                            let id = self.instantiate_enum(other, resolved_args, ty.span)?;
                            Ok(Ty::Enum(id))
                        } else {
                            Err(err(format!("unknown type `{other}`"), ty.span))
                        }
                    }
                }
            }
        }
    }

    pub(super) fn resolve_type_args(
        &mut self,
        args: &[TypeArg],
        subst: &HashMap<String, Ty>,
    ) -> Result<Vec<Ty>, SemaError> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            match a {
                TypeArg::Type(t) => out.push(self.resolve_type(t, subst)?),
                TypeArg::ConstInt(_, s) => {
                    return Err(err("const generic arguments are only supported on `Array`", *s));
                }
            }
        }
        Ok(out)
    }

    pub(super) fn instantiate_struct(
        &mut self,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (name.to_string(), type_args.clone());
        if let Some(&id) = self.struct_insts.get(&key) {
            return Ok(id);
        }
        let def = *self
            .type_defs
            .get(name)
            .ok_or_else(|| err(format!("unknown struct `{name}`"), span))?;
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!(
                    "`{name}` expects {} type argument(s), got {}",
                    def.generics.len(),
                    type_args.len()
                ),
                span,
            ));
        }
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        let mangled = self.mangle_name(name, &type_args);
        let id = self.structs.len();
        self.structs.push(HirStruct {
            name: mangled,
            fields: Vec::new(),
        });
        self.struct_origin.push((name.to_string(), type_args));
        self.struct_insts.insert(key, id);

        let mut fields = Vec::with_capacity(def.fields.len());
        for f in &def.fields {
            let ty = self.resolve_type(&f.ty, &subst)?;
            fields.push((f.name.clone(), ty));
        }
        self.structs[id].fields = fields;
        Ok(id)
    }

    pub(super) fn instantiate_enum(
        &mut self,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (name.to_string(), type_args.clone());
        if let Some(&id) = self.enum_insts.get(&key) {
            return Ok(id);
        }
        let def = *self
            .enum_defs
            .get(name)
            .ok_or_else(|| err(format!("unknown enum `{name}`"), span))?;
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!(
                    "`{name}` expects {} type argument(s), got {}",
                    def.generics.len(),
                    type_args.len()
                ),
                span,
            ));
        }
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        let mangled = self.mangle_name(name, &type_args);
        let id = self.enums.len();
        self.enums.push(HirEnum {
            name: mangled,
            variants: Vec::new(),
        });
        self.enum_origin.push((name.to_string(), type_args));
        self.enum_insts.insert(key, id);

        let mut variants = Vec::with_capacity(def.variants.len());
        for v in &def.variants {
            let mut fields = Vec::with_capacity(v.fields.len());
            for f in &v.fields {
                let ty = self.resolve_type(&f.ty, &subst)?;
                fields.push((f.name.clone(), ty));
            }
            variants.push(HirVariant {
                name: v.name.clone(),
                fields,
            });
        }
        self.enums[id].variants = variants;
        Ok(id)
    }

    pub(super) fn instantiate_fn(
        &mut self,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (name.to_string(), type_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(id);
        }
        let (is_test, def) = *self
            .fn_defs
            .get(name)
            .ok_or_else(|| err(format!("undefined function `{name}`"), span))?;
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!(
                    "function `{name}` expects {} type argument(s), got {}",
                    def.generics.len(),
                    type_args.len()
                ),
                span,
            ));
        }
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        let mut params = Vec::with_capacity(def.params.len());
        for p in &def.params {
            let ty = self.resolve_type(&p.ty, &subst)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match &def.ret_ty {
            Some(t) => self.resolve_type(t, &subst)?,
            None => Ty::Unit,
        };
        if is_test && (!params.is_empty() || ret_ty != Ty::Unit || !def.generics.is_empty()) {
            return Err(err(
                "`@test` functions must take no parameters, no generics, and return `()`",
                def.span,
            ));
        }
        let mangled_name = self.mangle_name(name, &type_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.worklist.push_back(MonoTask {
            fn_id,
            mangled_name,
            is_test,
            def,
            subst,
        });
        Ok(fn_id)
    }

    pub(super) fn instantiate_method(
        &mut self,
        target_name: &str,
        target_args: Vec<Ty>,
        method_name: &str,
        method_args: Vec<Ty>,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let Some(impls) = self.impl_defs.get(target_name).cloned() else {
            return Ok(None);
        };
        let mut found: Option<(&'a ImplDef, &'a FnDef)> = None;
        for imp in impls {
            if let Some(m) = imp.methods.iter().find(|m| m.name == method_name) {
                found = Some((imp, m));
                break;
            }
        }
        let Some((imp, m)) = found else {
            return Ok(None);
        };
        let has_self = m.params.first().is_some_and(|p| p.is_self);

        let mut all_args = target_args.clone();
        all_args.extend(method_args.iter().cloned());
        let inst_key_name = format!("{target_name}__{method_name}");
        let key = (inst_key_name.clone(), all_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(Some((id, has_self)));
        }

        if target_args.len() != imp.generics.len() {
            return Err(err(
                format!(
                    "impl for `{target_name}` expects {} type argument(s), got {}",
                    imp.generics.len(),
                    target_args.len()
                ),
                span,
            ));
        }
        if method_args.len() != m.generics.len() {
            return Err(err(
                format!(
                    "method `{method_name}` expects {} type argument(s), got {}",
                    m.generics.len(),
                    method_args.len()
                ),
                span,
            ));
        }

        let mut subst = HashMap::new();
        for (gp, ty) in imp.generics.iter().zip(target_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        for (gp, ty) in m.generics.iter().zip(method_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }

        let mut params = Vec::with_capacity(m.params.len());
        for p in &m.params {
            let ty = self.resolve_type(&p.ty, &subst)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match &m.ret_ty {
            Some(t) => self.resolve_type(t, &subst)?,
            None => Ty::Unit,
        };

        let mangled_name = self.mangle_name(&inst_key_name, &all_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.worklist.push_back(MonoTask {
            fn_id,
            mangled_name,
            is_test: false,
            def: m,
            subst,
        });
        Ok(Some((fn_id, has_self)))
    }

    /// Best-effort unification of a generic `TypeExpr` pattern against a concrete `Ty`
    /// to infer omitted type arguments (e.g. `id(42)` -> `T = i64`, `Some(42)` -> `T = i64`).
    pub(super) fn unify_type_expr(
        &self,
        pat: &TypeExpr,
        actual: &Ty,
        generic_names: &[String],
        inferred: &mut HashMap<String, Ty>,
    ) {
        match &pat.kind {
            TypeExprKind::Named { name, args } => {
                if generic_names.iter().any(|g| g == name) {
                    inferred.entry(name.clone()).or_insert_with(|| actual.clone());
                    return;
                }
                match actual {
                    Ty::Struct(sid) => {
                        let (orig_name, orig_args) = &self.struct_origin[*sid];
                        if orig_name == name && args.len() == orig_args.len() {
                            for (a, ct) in args.iter().zip(orig_args.iter()) {
                                if let TypeArg::Type(t) = a {
                                    self.unify_type_expr(t, ct, generic_names, inferred);
                                }
                            }
                        }
                    }
                    Ty::Enum(eid) => {
                        let (orig_name, orig_args) = &self.enum_origin[*eid];
                        if orig_name == name && args.len() == orig_args.len() {
                            for (a, ct) in args.iter().zip(orig_args.iter()) {
                                if let TypeArg::Type(t) = a {
                                    self.unify_type_expr(t, ct, generic_names, inferred);
                                }
                            }
                        }
                    }
                    Ty::Array { elem, .. } if name == "Array" => {
                        if let Some(TypeArg::Type(t)) = args.first() {
                            self.unify_type_expr(t, elem, generic_names, inferred);
                        }
                    }
                    _ => {}
                }
            }
            TypeExprKind::Tuple(pat_elems) => {
                if let Ty::Tuple(act_elems) = actual
                    && pat_elems.len() == act_elems.len()
                {
                    for (pe, ae) in pat_elems.iter().zip(act_elems.iter()) {
                        self.unify_type_expr(pe, ae, generic_names, inferred);
                    }
                }
            }
            TypeExprKind::Unit => {}
        }
    }
}
