use std::collections::{HashMap, VecDeque};

use ks_syntax::{
    Block, EnumDef, FnDef, ImplDef, Param, Span, TraitDef, TraitMethod, TypeArg, TypeDef, TypeExpr,
    TypeExprKind,
};

use crate::hir::*;

use super::modules::{ModScope, ResolvedTypeTarget, TargetKey, PRELUDE_MOD};
use super::{err, FnSig, SemaError};

pub(super) enum MonoBody<'a> {
    Fn(&'a FnDef),
    TraitDefault(&'a TraitMethod),
}

impl<'a> MonoBody<'a> {
    pub(super) fn name(&self) -> &str {
        match self {
            MonoBody::Fn(f) => &f.name,
            MonoBody::TraitDefault(m) => &m.name,
        }
    }

    pub(super) fn params(&self) -> &[Param] {
        match self {
            MonoBody::Fn(f) => &f.params,
            MonoBody::TraitDefault(m) => &m.params,
        }
    }

    pub(super) fn block(&self) -> &'a Block {
        match self {
            MonoBody::Fn(f) => &f.body,
            MonoBody::TraitDefault(m) => m.default_body.as_ref().unwrap(),
        }
    }
}

pub(super) struct MonoTask<'a> {
    pub(super) fn_id: usize,
    pub(super) mod_id: usize,
    pub(super) mangled_name: String,
    pub(super) is_test: bool,
    pub(super) body: MonoBody<'a>,
    pub(super) subst: HashMap<String, Ty>,
}

/// Demand-driven monomorphization collector (inspired by `rustc_monomorphize::collector`).
pub(super) struct MonoContext<'a> {
    pub(super) mod_scopes: Vec<ModScope>,

    pub(super) type_defs: HashMap<(usize, String), (bool, &'a TypeDef)>,
    pub(super) enum_defs: HashMap<(usize, String), (bool, &'a EnumDef)>,
    pub(super) trait_defs: HashMap<(usize, String), (bool, &'a TraitDef)>,
    pub(super) fn_defs: HashMap<(usize, String), (bool, bool, &'a FnDef)>,
    pub(super) impl_defs: HashMap<TargetKey, Vec<(usize, &'a ImplDef)>>,
    pub(super) trait_impls: HashMap<((usize, String), TargetKey), (usize, &'a ImplDef)>,
    /// Per-module unqualified user enum variant name -> owning enum name (for suggestion diagnostics).
    pub(super) user_variant_owner: HashMap<(usize, String), String>,

    pub(super) structs: Vec<HirStruct>,
    pub(super) struct_insts: HashMap<(usize, String, Vec<Ty>), usize>,
    pub(super) struct_origin: Vec<(usize, String, Vec<Ty>)>,

    pub(super) enums: Vec<HirEnum>,
    pub(super) enum_insts: HashMap<(usize, String, Vec<Ty>), usize>,
    pub(super) enum_origin: Vec<(usize, String, Vec<Ty>)>,

    pub(super) fn_sigs: Vec<FnSig>,
    pub(super) fn_insts: HashMap<(usize, String, Vec<Ty>), usize>,
    pub(super) functions: Vec<Option<HirFn>>,
    pub(super) closures: Vec<HirClosure>,
    pub(super) worklist: VecDeque<MonoTask<'a>>,
}

impl<'a> MonoContext<'a> {
    pub(super) fn new() -> Self {
        Self {
            mod_scopes: Vec::new(),
            type_defs: HashMap::new(),
            enum_defs: HashMap::new(),
            trait_defs: HashMap::new(),
            fn_defs: HashMap::new(),
            impl_defs: HashMap::new(),
            trait_impls: HashMap::new(),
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
            closures: Vec::new(),
            worklist: VecDeque::new(),
        }
    }

    pub(super) fn mangle_ty(&self, ty: &Ty) -> String {
        if let Some(p) = ty.primitive_name() {
            return p.into();
        }
        match ty {
            Ty::Unit => "unit".into(),
            Ty::Struct(id) => self.structs[*id].name.clone(),
            Ty::Enum(id) => self.enums[*id].name.clone(),
            Ty::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|e| self.mangle_ty(e)).collect();
                format!("tup_{}", parts.join("_"))
            }
            Ty::Array { elem, len } => format!("arr_{}_{}", self.mangle_ty(elem), len),
            Ty::Slice(elem) => format!("slice_{}", self.mangle_ty(elem)),
            Ty::SliceMut(elem) => format!("slicemut_{}", self.mangle_ty(elem)),
            Ty::CapturePtr { ty, .. } => format!("cptr_{}", self.mangle_ty(ty)),
            Ty::Closure(id) => format!("cls_{id}"),
            Ty::FnItem(id) => format!("fni_{id}"),
            Ty::FnSig { params, ret } => {
                let ps: Vec<String> = params.iter().map(|p| self.mangle_ty(p)).collect();
                format!("fn_{}_r_{}", ps.join("_"), self.mangle_ty(ret))
            }
            Ty::BoxedFn { params, ret } => {
                let ps: Vec<String> = params.iter().map(|p| self.mangle_ty(p)).collect();
                format!("boxfn_{}_r_{}", ps.join("_"), self.mangle_ty(ret))
            }
            _ => unreachable!(),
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

    pub(super) fn mod_prefixed_name(&self, mod_id: usize, name: &str) -> String {
        if mod_id <= 1 {
            name.to_string()
        } else {
            let m = self.mod_scopes[mod_id].name.replace('.', "_");
            format!("{m}__{name}")
        }
    }

    pub(super) fn resolve_type(
        &mut self,
        from_mod: usize,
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
                    let et = self.resolve_type(from_mod, e, subst)?;
                    if et.is_slice_view() {
                        return Err(err(
                            format!(
                                "`{}` is second-class and cannot be stored in a tuple",
                                et.display(&self.structs, &self.enums)
                            ),
                            e.span,
                        ));
                    }
                    resolved.push(et);
                }
                Ok(Ty::Tuple(resolved))
            }
            TypeExprKind::Fn { params, ret } => {
                let mut ps = Vec::with_capacity(params.len());
                for p in params {
                    ps.push(self.resolve_type(from_mod, p, subst)?);
                }
                let r = self.resolve_type(from_mod, ret, subst)?;
                Ok(Ty::FnSig {
                    params: ps,
                    ret: Box::new(r),
                })
            }
            TypeExprKind::Named {
                qualifier,
                name,
                args,
            } => {
                // Associated type projection `T.Item` or `Self.Item`
                if let Some(q) = qualifier
                    && let Some(base_ty) = subst.get(q).cloned()
                {
                    return self.resolve_assoc_type(&base_ty, name, ty.span);
                }
                if qualifier.is_none()
                    && let Some(t) = subst.get(name)
                {
                    if !args.is_empty() {
                        return Err(err(
                            format!("type parameter `{name}` does not take type arguments"),
                            ty.span,
                        ));
                    }
                    return Ok(t.clone());
                }
                if qualifier.is_none() {
                    if let Some(prim) = Ty::from_primitive_name(name) {
                        return Ok(prim);
                    }
                    if name == "Slice" || name == "SliceMut" {
                        if args.len() != 1 {
                            return Err(err(
                                format!("`{name}` expects 1 type argument: `{name}[T]`"),
                                ty.span,
                            ));
                        }
                        let elem = match &args[0] {
                            TypeArg::Type(t) => self.resolve_type(from_mod, t, subst)?,
                            TypeArg::ConstInt(_, s) => {
                                return Err(err(format!("argument to `{name}` must be a type"), *s));
                            }
                        };
                        if elem.is_slice_view() {
                            return Err(err(
                                format!(
                                    "`{}` is second-class and cannot be nested inside `{name}`",
                                    elem.display(&self.structs, &self.enums)
                                ),
                                ty.span,
                            ));
                        }
                        return Ok(if name == "Slice" {
                            Ty::Slice(Box::new(elem))
                        } else {
                            Ty::SliceMut(Box::new(elem))
                        });
                    }
                    if name == "Array" {
                        if args.len() != 2 {
                            return Err(err(
                                "`Array` expects 2 arguments: `Array[T, N]`",
                                ty.span,
                            ));
                        }
                        let elem = match &args[0] {
                            TypeArg::Type(t) => self.resolve_type(from_mod, t, subst)?,
                            TypeArg::ConstInt(_, s) => {
                                return Err(err("first argument to `Array` must be a type", *s));
                            }
                        };
                        if elem.is_slice_view() {
                            return Err(err(
                                format!(
                                    "`{}` is second-class and cannot be stored in an `Array`",
                                    elem.display(&self.structs, &self.enums)
                                ),
                                ty.span,
                            ));
                        }
                        let len = match &args[1] {
                            TypeArg::ConstInt(n, _) => *n as usize,
                            TypeArg::Type(t) => {
                                return Err(err(
                                    "second argument to `Array` must be a constant integer",
                                    t.span,
                                ));
                            }
                        };
                        return Ok(Ty::Array {
                            elem: Box::new(elem),
                            len,
                        });
                    }
                }
                let resolved_args = self.resolve_type_args(from_mod, args, subst)?;
                if qualifier.is_none()
                    && name == "Box"
                    && resolved_args.len() == 1
                    && let Ty::FnSig { params, ret } = &resolved_args[0]
                {
                    return Ok(Ty::BoxedFn {
                        params: params.clone(),
                        ret: ret.clone(),
                    });
                }
                match self.resolve_type_target(from_mod, qualifier.as_deref(), name, ty.span)? {
                    Some(ResolvedTypeTarget::Struct(m, n)) => {
                        let id = self.instantiate_struct(m, &n, resolved_args, ty.span)?;
                        Ok(Ty::Struct(id))
                    }
                    Some(ResolvedTypeTarget::Enum(m, n)) => {
                        let id = self.instantiate_enum(m, &n, resolved_args, ty.span)?;
                        Ok(Ty::Enum(id))
                    }
                    None => {
                        let full = match qualifier {
                            Some(q) => format!("{q}.{name}"),
                            None => name.clone(),
                        };
                        Err(err(format!("unknown type `{full}`"), ty.span))
                    }
                }
            }
        }
    }

    pub(super) fn resolve_type_args(
        &mut self,
        from_mod: usize,
        args: &[TypeArg],
        subst: &HashMap<String, Ty>,
    ) -> Result<Vec<Ty>, SemaError> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            match a {
                TypeArg::Type(t) => out.push(self.resolve_type(from_mod, t, subst)?),
                TypeArg::ConstInt(_, s) => {
                    return Err(err(
                        "const generic arguments are only supported on `Array`",
                        *s,
                    ));
                }
            }
        }
        Ok(out)
    }

    pub(super) fn instantiate_struct(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        if let Some(&id) = self.struct_insts.get(&key) {
            return Ok(id);
        }
        let (_, def) = *self
            .type_defs
            .get(&(mod_id, name.to_string()))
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
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled = self.mangle_name(&base, &type_args);
        let id = self.structs.len();
        self.structs.push(HirStruct {
            name: mangled,
            fields: Vec::new(),
        });
        self.struct_origin.push((mod_id, name.to_string(), type_args));
        self.struct_insts.insert(key, id);

        let mut fields = Vec::with_capacity(def.fields.len());
        for f in &def.fields {
            let ty = self.resolve_type(mod_id, &f.ty, &subst)?;
            if ty.is_slice_view() || (mod_id != PRELUDE_MOD && self.ty_is_second_class(&ty)) {
                return Err(err(
                    format!(
                        "`{}` is second-class and cannot be stored in struct `{name}` field `{}`",
                        ty.display(&self.structs, &self.enums),
                        f.name
                    ),
                    f.span,
                ));
            }
            if mod_id != PRELUDE_MOD && ty == Ty::Str {
                return Err(err(
                    format!(
                        "`Str` is second-class and cannot be stored in struct `{name}` field `{}`; use `String` instead",
                        f.name
                    ),
                    f.span,
                ));
            }
            fields.push((f.name.clone(), ty));
        }
        self.structs[id].fields = fields;
        Ok(id)
    }

    pub(super) fn instantiate_enum(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        if let Some(&id) = self.enum_insts.get(&key) {
            return Ok(id);
        }
        let (_, def) = *self
            .enum_defs
            .get(&(mod_id, name.to_string()))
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
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled = self.mangle_name(&base, &type_args);
        let id = self.enums.len();
        self.enums.push(HirEnum {
            name: mangled,
            variants: Vec::new(),
        });
        self.enum_origin.push((mod_id, name.to_string(), type_args));
        self.enum_insts.insert(key, id);

        let mut variants = Vec::with_capacity(def.variants.len());
        for v in &def.variants {
            let mut fields = Vec::with_capacity(v.fields.len());
            for f in &v.fields {
                let ty = self.resolve_type(mod_id, &f.ty, &subst)?;
                if ty.is_slice_view() {
                    return Err(err(
                        format!(
                            "`{}` is second-class and cannot be stored in enum `{name}` variant `{}`",
                            ty.display(&self.structs, &self.enums),
                            v.name
                        ),
                        f.span,
                    ));
                }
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
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(id);
        }
        let (_, is_test, def) = *self
            .fn_defs
            .get(&(mod_id, name.to_string()))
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
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        let mut params = Vec::with_capacity(def.params.len());
        for p in &def.params {
            let ty = self.resolve_type(mod_id, &p.ty, &subst)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match &def.ret_ty {
            Some(t) => self.resolve_type(mod_id, t, &subst)?,
            None => Ty::Unit,
        };
        if mod_id != PRELUDE_MOD && self.ty_is_second_class(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from function `{name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                def.span,
            ));
        }
        if is_test && (!params.is_empty() || ret_ty != Ty::Unit || !def.generics.is_empty()) {
            return Err(err(
                "`@test` functions must take no parameters, no generics, and return `()`",
                def.span,
            ));
        }
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled_name = self.mangle_name(&base, &type_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.worklist.push_back(MonoTask {
            fn_id,
            mod_id,
            mangled_name,
            is_test: is_test && mod_id == 1,
            body: MonoBody::Fn(def),
            subst,
        });
        Ok(fn_id)
    }

    pub(super) fn instantiate_inherent_method(
        &mut self,
        from_mod: usize,
        target_key: &TargetKey,
        target_ty: &Ty,
        target_args: Vec<Ty>,
        method_name: &str,
        method_args: Vec<Ty>,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let Some(impls) = self.impl_defs.get(target_key).cloned() else {
            return Ok(None);
        };
        let mut found = None;
        for (impl_mod, imp) in impls {
            if let Some(m) = imp.methods.iter().find(|m| m.def.name == method_name) {
                found = Some((impl_mod, imp, m));
                break;
            }
        }
        let Some((impl_mod, imp, m)) = found else {
            return Ok(None);
        };
        if impl_mod != from_mod && impl_mod != PRELUDE_MOD && !m.is_pub {
            let mod_name = &self.mod_scopes[impl_mod].name;
            return Err(err(
                format!(
                    "method `{method_name}` on `{}` in module `{mod_name}` is private",
                    target_key.display_name()
                ),
                span,
            ));
        }
        let has_self = m.def.params.first().is_some_and(|p| p.is_self);

        let mut all_args = target_args.clone();
        all_args.extend(method_args.iter().cloned());
        let inst_key_name = format!(
            "{}__{}",
            self.mod_prefixed_name(impl_mod, target_key.display_name()),
            method_name
        );
        let key = (impl_mod, inst_key_name.clone(), all_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(Some((id, has_self)));
        }

        if target_args.len() != imp.generics.len() {
            return Err(err(
                format!(
                    "impl for `{}` expects {} type argument(s), got {}",
                    target_key.display_name(),
                    imp.generics.len(),
                    target_args.len()
                ),
                span,
            ));
        }
        if method_args.len() != m.def.generics.len() {
            return Err(err(
                format!(
                    "method `{method_name}` expects {} type argument(s), got {}",
                    m.def.generics.len(),
                    method_args.len()
                ),
                span,
            ));
        }
        self.check_trait_bounds(impl_mod, &imp.generics, &target_args, span)?;
        self.check_trait_bounds(impl_mod, &m.def.generics, &method_args, span)?;

        let mut subst = HashMap::new();
        subst.insert("Self".into(), target_ty.clone());
        for (gp, ty) in imp.generics.iter().zip(target_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        for (gp, ty) in m.def.generics.iter().zip(method_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }

        let mut params = Vec::with_capacity(m.def.params.len());
        for p in &m.def.params {
            let ty = self.resolve_type(impl_mod, &p.ty, &subst)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match &m.def.ret_ty {
            Some(t) => self.resolve_type(impl_mod, t, &subst)?,
            None => Ty::Unit,
        };
        if impl_mod != PRELUDE_MOD && self.ty_is_second_class(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from method `{method_name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                m.def.span,
            ));
        }

        let mangled_name = self.mangle_name(&inst_key_name, &all_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.worklist.push_back(MonoTask {
            fn_id,
            mod_id: impl_mod,
            mangled_name,
            is_test: false,
            body: MonoBody::Fn(&m.def),
            subst,
        });
        Ok(Some((fn_id, has_self)))
    }

    pub(super) fn unify_type_expr(
        &self,
        pat: &TypeExpr,
        actual: &Ty,
        generic_names: &[String],
        inferred: &mut HashMap<String, Ty>,
    ) {
        match &pat.kind {
            TypeExprKind::Named {
                qualifier: None,
                name,
                args,
            } => {
                if generic_names.iter().any(|g| g == name) {
                    inferred.entry(name.clone()).or_insert_with(|| actual.clone());
                    return;
                }
                match actual {
                    Ty::Struct(sid) => {
                        let (_, orig_name, orig_args) = &self.struct_origin[*sid];
                        if orig_name == name && args.len() == orig_args.len() {
                            for (a, ct) in args.iter().zip(orig_args.iter()) {
                                if let TypeArg::Type(t) = a {
                                    self.unify_type_expr(t, ct, generic_names, inferred);
                                }
                            }
                        }
                    }
                    Ty::Enum(eid) => {
                        let (_, orig_name, orig_args) = &self.enum_origin[*eid];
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
                    Ty::Slice(elem) if name == "Slice" => {
                        if let Some(TypeArg::Type(t)) = args.first() {
                            self.unify_type_expr(t, elem, generic_names, inferred);
                        }
                    }
                    Ty::SliceMut(elem) if name == "SliceMut" => {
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
            _ => {}
        }
    }
}
