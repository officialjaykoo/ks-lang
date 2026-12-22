use std::collections::HashMap;

use ks_syntax::{BinOp, GenericParam, ImplDef, Span};

use crate::hir::Ty;

use super::modules::{TargetKey, PRELUDE_MOD};
use super::mono::{MonoBody, MonoContext, MonoTask};
use super::prelude::primitive_implements_prelude_trait;
use super::{err, FnSig, SemaError};

impl<'a> MonoContext<'a> {
    pub(super) fn register_trait_impl(
        &mut self,
        impl_mod: usize,
        imp: &'a ImplDef,
    ) -> Result<(), SemaError> {
        let trait_name = imp.trait_name.as_deref().unwrap();
        let trait_key =
            self.resolve_trait_target(impl_mod, imp.trait_mod.as_deref(), trait_name, imp.span)?;
        let target_key =
            self.resolve_target_key(impl_mod, imp.target_mod.as_deref(), &imp.target, imp.span)?;

        // Orphan rule (RFC 2451, package-level):
        // Cannot implement a prelude/foreign trait for a primitive/prelude/foreign type.
        if impl_mod != PRELUDE_MOD
            && trait_key.0 == PRELUDE_MOD
            && target_key.is_foreign_to_package()
        {
            return Err(err(
                format!(
                    "orphan rule violation: cannot implement foreign trait `{}` for `{}` (either the trait or the type must be defined in the current package)",
                    trait_key.1,
                    target_key.display_name()
                ),
                imp.span,
            ));
        }

        // Coherence: at most one impl per (trait, type) pair globally.
        let coh_key = (trait_key.clone(), target_key.clone());
        if self.trait_impls.contains_key(&coh_key) {
            return Err(err(
                format!(
                    "conflicting implementations of trait `{}` for type `{}`",
                    trait_key.1,
                    target_key.display_name()
                ),
                imp.span,
            ));
        }

        let (_, tdef) = self.trait_defs[&trait_key];

        // Validate associated type bindings.
        for (aname, _, aspan) in &imp.assoc_types {
            if !tdef.assoc_types.iter().any(|a| a == aname) {
                return Err(err(
                    format!("trait `{}` has no associated type `{aname}`", tdef.name),
                    *aspan,
                ));
            }
        }
        for req_assoc in &tdef.assoc_types {
            if !imp.assoc_types.iter().any(|(n, _, _)| n == req_assoc) {
                return Err(err(
                    format!(
                        "missing associated type `{req_assoc}` in `impl {} for {}`",
                        tdef.name,
                        target_key.display_name()
                    ),
                    imp.span,
                ));
            }
        }

        // Validate required methods and signatures.
        for im in &imp.methods {
            let Some(tm) = tdef.methods.iter().find(|tm| tm.name == im.def.name) else {
                return Err(err(
                    format!("method `{}` is not a member of trait `{}`", im.def.name, tdef.name),
                    im.def.span,
                ));
            };
            if im.def.params.len() != tm.params.len() {
                return Err(err(
                    format!(
                        "method `{}` in `impl {}` has {} parameter(s), trait expects {}",
                        im.def.name,
                        tdef.name,
                        im.def.params.len(),
                        tm.params.len()
                    ),
                    im.def.span,
                ));
            }
            for (ip, tp) in im.def.params.iter().zip(tm.params.iter()) {
                if ip.conv != tp.conv {
                    return Err(err(
                        format!(
                            "parameter `{}` in method `{}` has convention `{:?}`, trait expects `{:?}`",
                            ip.name, im.def.name, ip.conv, tp.conv
                        ),
                        ip.span,
                    ));
                }
            }
        }

        for tm in &tdef.methods {
            if tm.default_body.is_none() && !imp.methods.iter().any(|im| im.def.name == tm.name) {
                return Err(err(
                    format!(
                        "missing required method `{}` in `impl {} for {}`",
                        tm.name,
                        tdef.name,
                        target_key.display_name()
                    ),
                    imp.span,
                ));
            }
        }

        self.trait_impls.insert(coh_key, (impl_mod, imp));
        Ok(())
    }

    pub(super) fn implements_trait(&self, trait_key: &(usize, String), ty: &Ty) -> bool {
        let mut visited = Vec::new();
        self.implements_trait_inner(trait_key, ty, &mut visited)
    }

    fn implements_trait_inner(
        &self,
        trait_key: &(usize, String),
        ty: &Ty,
        visited: &mut Vec<((usize, String), Ty)>,
    ) -> bool {
        if trait_key.0 == PRELUDE_MOD {
            if trait_key.1 == "Copyable" && self.ty_is_copy(ty) {
                return true;
            }
            if matches!(trait_key.1.as_str(), "Show" | "Debug")
                && let Ty::Tuple(elems) = ty
            {
                return elems
                    .iter()
                    .all(|e| self.implements_trait_inner(trait_key, e, visited));
            }
            if primitive_implements_prelude_trait(&trait_key.1, ty) {
                return true;
            }
        }
        let Some(tk) = TargetKey::from_ty(ty, self) else {
            return false;
        };
        let Some(&(impl_mod, imp)) = self.trait_impls.get(&(trait_key.clone(), tk)) else {
            return false;
        };
        if imp.generics.is_empty() {
            return true;
        }
        let visit_key = (trait_key.clone(), ty.clone());
        if visited.contains(&visit_key) {
            return true;
        }
        visited.push(visit_key);
        let target_args = self.target_type_args(ty);
        let ok = imp.generics.iter().zip(target_args.iter()).all(|(gp, cty)| {
            if gp.is_comptime {
                return matches!(cty, Ty::Comptime(_));
            }
            gp.bounds.iter().all(|bound| {
                self.resolve_trait_target(impl_mod, None, bound, gp.span)
                    .is_ok_and(|bk| self.implements_trait_inner(&bk, cty, visited))
            })
        });
        visited.pop();
        ok
    }

    pub(super) fn ty_has_own_drop(&self, ty: &Ty) -> bool {
        let drop_key = (PRELUDE_MOD, "Drop".to_string());
        if let Some(tk) = TargetKey::from_ty(ty, self) {
            self.trait_impls.contains_key(&(drop_key, tk))
        } else {
            false
        }
    }

    pub(super) fn ty_needs_drop(&self, ty: &Ty) -> bool {
        let mut visited_structs = Vec::new();
        let mut visited_enums = Vec::new();
        self.ty_needs_drop_inner(ty, &mut visited_structs, &mut visited_enums)
    }

    fn ty_needs_drop_inner(
        &self,
        ty: &Ty,
        visited_s: &mut Vec<usize>,
        visited_e: &mut Vec<usize>,
    ) -> bool {
        let drop_key = (PRELUDE_MOD, "Drop".to_string());
        match ty {
            Ty::BoxedFn { .. } => true,
            Ty::Closure(cid) => {
                let sid = self.closures[*cid].env_struct_id;
                self.ty_needs_drop_inner(&Ty::Struct(sid), visited_s, visited_e)
            }
            Ty::Struct(id) => {
                if let Some(tk) = TargetKey::from_ty(ty, self)
                    && self.trait_impls.contains_key(&(drop_key.clone(), tk))
                {
                    return true;
                }
                if visited_s.contains(id) {
                    return false;
                }
                visited_s.push(*id);
                self.structs[*id]
                    .fields
                    .iter()
                    .any(|(_, fty)| self.ty_needs_drop_inner(fty, visited_s, visited_e))
            }
            Ty::Enum(id) => {
                if let Some(tk) = TargetKey::from_ty(ty, self)
                    && self.trait_impls.contains_key(&(drop_key.clone(), tk))
                {
                    return true;
                }
                if visited_e.contains(id) {
                    return false;
                }
                visited_e.push(*id);
                self.enums[*id].variants.iter().any(|v| {
                    v.fields
                        .iter()
                        .any(|(_, fty)| self.ty_needs_drop_inner(fty, visited_s, visited_e))
                })
            }
            Ty::Tuple(elems) => elems
                .iter()
                .any(|t| self.ty_needs_drop_inner(t, visited_s, visited_e)),
            Ty::Array { elem, len } => {
                *len > 0 && self.ty_needs_drop_inner(elem, visited_s, visited_e)
            }
            _ => false,
        }
    }

    pub(super) fn ty_is_copy(&self, ty: &Ty) -> bool {
        !self.ty_needs_drop(ty)
    }

    /// If `ty` is prelude `List[T]`, returns `Some(T)`.
    pub(super) fn list_elem_ty(&self, ty: &Ty) -> Option<Ty> {
        if let Ty::Struct(id) = ty {
            let (m, name, targs) = &self.struct_origin[*id];
            if *m == PRELUDE_MOD && name == "List" && targs.len() == 1 {
                return Some(targs[0].clone());
            }
        }
        None
    }

    /// True if a user function may return a `ty`. Read-only views may be returned, alone or in a
    /// tuple; the loan check makes sure that they borrow from a parameter.
    pub(super) fn ty_is_returnable(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Slice(elem) => self.ty_is_returnable(elem),
            Ty::Tuple(elems) => elems.iter().all(|t| self.ty_is_returnable(t)),
            _ => !self.ty_is_second_class(ty),
        }
    }

    /// True if a value of type `ty` can point into storage owned by another value.
    pub(super) fn ty_holds_view(&self, ty: &Ty) -> bool {
        self.ty_is_second_class(ty) || self.ty_contains_str(ty, &mut Vec::new())
    }

    fn ty_contains_str(&self, ty: &Ty, visited: &mut Vec<Ty>) -> bool {
        match ty {
            Ty::Str => true,
            Ty::Struct(_) | Ty::Enum(_) => {
                if visited.contains(ty) {
                    return false;
                }
                visited.push(ty.clone());
                match ty {
                    Ty::Struct(id) => {
                        self.struct_origin[*id]
                            .2
                            .iter()
                            .any(|t| self.ty_contains_str(t, visited))
                            || self.structs[*id]
                                .fields
                                .iter()
                                .any(|(_, t)| self.ty_contains_str(t, visited))
                    }
                    Ty::Enum(id) => self.enums[*id]
                        .variants
                        .iter()
                        .flat_map(|v| &v.fields)
                        .any(|(_, t)| self.ty_contains_str(t, visited)),
                    _ => false,
                }
            }
            Ty::Tuple(es) => es.iter().any(|t| self.ty_contains_str(t, visited)),
            Ty::Array { elem, .. } => self.ty_contains_str(elem, visited),
            _ => false,
        }
    }

    /// Returns true if `ty` is a second-class view, non-escaping closure, or borrowing iterator.
    pub(super) fn ty_is_second_class(&self, ty: &Ty) -> bool {
        let mut visited_s = Vec::new();
        let mut visited_e = Vec::new();
        self.ty_is_second_class_inner(ty, &mut visited_s, &mut visited_e)
    }

    fn ty_is_second_class_inner(
        &self,
        ty: &Ty,
        visited_s: &mut Vec<usize>,
        visited_e: &mut Vec<usize>,
    ) -> bool {
        match ty {
            Ty::Slice(_) | Ty::SliceMut(_) | Ty::FnSig { .. } | Ty::CapturePtr { .. } => true,
            Ty::Closure(_) => true,
            Ty::Struct(id) => {
                let (m, name, targs) = &self.struct_origin[*id];
                if *m == PRELUDE_MOD
                    && matches!(
                        name.as_str(),
                        "SliceIter"
                            | "SliceRevIter"
                            | "SliceMutIter"
                            | "MutElem"
                            | "Chars"
                            | "Lines"
                            | "Split"
                            | "MapIter"
                            | "MapIterMut"
                            | "MapKeys"
                            | "MapValues"
                            | "SetIter"
                            | "UnionIter"
                            | "IntersectionIter"
                            | "DifferenceIter"
                            | "MutexGuard"
                            | "RwLockReadGuard"
                            | "RwLockWriteGuard"
                            | "ThreadScope"
                            | "TaskGroup"
                            | "Region"
                            | "RegionBox"
                    )
                {
                    return true;
                }
                if visited_s.contains(id) {
                    return false;
                }
                visited_s.push(*id);
                targs
                    .iter()
                    .any(|t| self.ty_is_second_class_inner(t, visited_s, visited_e))
                    || self.structs[*id]
                        .fields
                        .iter()
                        .any(|(_, ft)| self.ty_is_second_class_inner(ft, visited_s, visited_e))
            }
            Ty::Enum(id) => {
                if visited_e.contains(id) {
                    return false;
                }
                visited_e.push(*id);
                self.enums[*id].variants.iter().any(|v| {
                    v.fields
                        .iter()
                        .any(|(_, ft)| self.ty_is_second_class_inner(ft, visited_s, visited_e))
                })
            }
            Ty::Tuple(es) => es
                .iter()
                .any(|t| self.ty_is_second_class_inner(t, visited_s, visited_e)),
            Ty::Array { elem, .. } => self.ty_is_second_class_inner(elem, visited_s, visited_e),
            _ => false,
        }
    }

    /// Returns true if a value of type `ty` may safely be moved across thread boundaries (`Sendable`).
    pub(super) fn ty_is_sendable(&self, ty: &Ty) -> bool {
        let mut visited_s = Vec::new();
        let mut visited_e = Vec::new();
        self.ty_is_sendable_inner(ty, &mut visited_s, &mut visited_e)
    }

    fn ty_is_sendable_inner(
        &self,
        ty: &Ty,
        visited_s: &mut Vec<usize>,
        visited_e: &mut Vec<usize>,
    ) -> bool {
        match ty {
            Ty::Unit
            | Ty::Bool
            | Ty::Char
            | Ty::I8
            | Ty::I16
            | Ty::I32
            | Ty::I64
            | Ty::I128
            | Ty::Isize
            | Ty::U8
            | Ty::U16
            | Ty::U32
            | Ty::U64
            | Ty::U128
            | Ty::Usize
            | Ty::F32
            | Ty::F64
            | Ty::Simd { .. }
            | Ty::Mask { .. }
            | Ty::FnItem(_)
            | Ty::CFn { .. } => true,
            Ty::Ptr(_)
            | Ty::Str
            | Ty::Slice(_)
            | Ty::SliceMut(_)
            | Ty::CapturePtr { .. }
            | Ty::FnSig { .. }
            | Ty::Closure(_)
            | Ty::BoxedFn { .. }
            | Ty::Comptime(_) => false,
            Ty::Struct(id) => {
                let (m, name, targs) = &self.struct_origin[*id];
                if *m == PRELUDE_MOD {
                    match name.as_str() {
                        "MutexGuard"
                        | "RwLockReadGuard"
                        | "RwLockWriteGuard"
                        | "ThreadScope"
                        | "TaskGroup"
                        | "Region"
                        | "RegionBox"
                        | "RegionId"
                        | "Rc"
                        | "RcWeak"
                        | "SliceIter"
                        | "SliceRevIter"
                        | "SliceMutIter"
                        | "MutElem"
                        | "Chars"
                        | "Lines"
                        | "Split"
                        | "MapIter"
                        | "MapIterMut"
                        | "MapKeys"
                        | "MapValues"
                        | "SetIter"
                        | "UnionIter"
                        | "IntersectionIter"
                        | "DifferenceIter" => return false,
                        "AtomicI64" | "AtomicU64" | "AtomicUsize" | "AtomicBool" | "AtomicPtr"
                        | "Handle" => {
                            return true;
                        }
                        "Arc" | "ArcWeak" => {
                            if visited_s.contains(id) {
                                return true;
                            }
                            visited_s.push(*id);
                            return targs.iter().all(|t| {
                                self.ty_is_sendable_inner(t, visited_s, visited_e)
                                    && self.ty_is_sync_inner(t, visited_s, visited_e)
                            });
                        }
                        "Mutex" | "RwLock" | "JoinHandle" | "Box" | "List" | "Map" | "Set"
                        | "Pool" | "MapIntoIter" | "SetIntoIter" | "Sender" | "Receiver" => {
                            if visited_s.contains(id) {
                                return true;
                            }
                            visited_s.push(*id);
                            return targs
                                .iter()
                                .all(|t| self.ty_is_sendable_inner(t, visited_s, visited_e));
                        }
                        "String" | "Bytes" | "CString" => return true,
                        _ => {}
                    }
                }
                if visited_s.contains(id) {
                    return true;
                }
                visited_s.push(*id);
                self.structs[*id]
                    .fields
                    .iter()
                    .all(|(_, ft)| self.ty_is_sendable_inner(ft, visited_s, visited_e))
            }
            Ty::Enum(id) => {
                if visited_e.contains(id) {
                    return true;
                }
                visited_e.push(*id);
                self.enums[*id].variants.iter().all(|v| {
                    v.fields
                        .iter()
                        .all(|(_, ft)| self.ty_is_sendable_inner(ft, visited_s, visited_e))
                })
            }
            Ty::Tuple(es) => es
                .iter()
                .all(|t| self.ty_is_sendable_inner(t, visited_s, visited_e)),
            Ty::Array { elem, .. } => self.ty_is_sendable_inner(elem, visited_s, visited_e),
        }
    }

    /// Returns true if a value of type `ty` may safely be shared read-only (`let`) across scoped threads (`Sync`).
    /// Under KS-Lang's mutable value semantics, immutable sharing of any `Sendable` value is data-race-free,
    /// and `Mutex[T]`, `RwLock[T]`, and `Atomic*` provide synchronized interior mutability.
    pub(super) fn ty_is_sync(&self, ty: &Ty) -> bool {
        self.ty_is_sendable(ty)
    }

    fn ty_is_sync_inner(
        &self,
        ty: &Ty,
        visited_s: &mut Vec<usize>,
        visited_e: &mut Vec<usize>,
    ) -> bool {
        self.ty_is_sendable_inner(ty, visited_s, visited_e)
    }

    /// Returns true if a value of type `ty` can hold a pointer/view into a `Region`.
    /// Plain owned/primitive values (e.g. `i64`, `String`, `List[i64]`, user structs without
    /// views/pointers) return `false` and may freely leave a `region` block.
    pub(super) fn ty_can_carry_region_ref(&self, ty: &Ty) -> bool {
        let mut visited_s = Vec::new();
        let mut visited_e = Vec::new();
        self.ty_can_carry_region_ref_inner(ty, &mut visited_s, &mut visited_e)
    }

    fn ty_can_carry_region_ref_inner(
        &self,
        ty: &Ty,
        visited_s: &mut Vec<usize>,
        visited_e: &mut Vec<usize>,
    ) -> bool {
        match ty {
            Ty::Ptr(_)
            | Ty::Slice(_)
            | Ty::SliceMut(_)
            | Ty::CapturePtr { .. }
            | Ty::Closure(_) => true,
            Ty::Struct(id) => {
                let (m, name, _) = &self.struct_origin[*id];
                if *m == PRELUDE_MOD
                    && matches!(
                        name.as_str(),
                        "Region"
                            | "RegionBox"
                            | "RegionId"
                            | "SliceIter"
                            | "SliceRevIter"
                            | "SliceMutIter"
                            | "MutElem"
                    )
                {
                    return true;
                }
                if visited_s.contains(id) {
                    return false;
                }
                visited_s.push(*id);
                self.structs[*id]
                    .fields
                    .iter()
                    .any(|(_, ft)| self.ty_can_carry_region_ref_inner(ft, visited_s, visited_e))
            }
            Ty::Enum(id) => {
                if visited_e.contains(id) {
                    return false;
                }
                visited_e.push(*id);
                self.enums[*id].variants.iter().any(|v| {
                    v.fields
                        .iter()
                        .any(|(_, ft)| self.ty_can_carry_region_ref_inner(ft, visited_s, visited_e))
                })
            }
            Ty::Tuple(es) => es
                .iter()
                .any(|t| self.ty_can_carry_region_ref_inner(t, visited_s, visited_e)),
            Ty::Array { elem, .. } => {
                self.ty_can_carry_region_ref_inner(elem, visited_s, visited_e)
            }
            _ => false,
        }
    }

    pub(super) fn check_trait_bounds(
        &self,
        from_mod: usize,
        generics: &[GenericParam],
        concrete_args: &[Ty],
        span: Span,
    ) -> Result<(), SemaError> {
        for (gp, cty) in generics.iter().zip(concrete_args.iter()) {
            if gp.is_comptime {
                if !matches!(cty, Ty::Comptime(_)) {
                    return Err(err(
                        format!(
                            "comptime generic parameter `{}` requires a compile-time value, found type `{}`",
                            gp.name,
                            cty.display(&self.structs, &self.enums)
                        ),
                        span,
                    ));
                }
                continue;
            }
            for bound in &gp.bounds {
                let trait_key = self.resolve_trait_target(from_mod, None, bound, gp.span)?;
                if !self.implements_trait(&trait_key, cty) {
                    return Err(err(
                        format!(
                            "type `{}` does not implement trait `{bound}` (required by bound on `{}`)",
                            cty.display(&self.structs, &self.enums),
                            gp.name
                        ),
                        span,
                    ));
                }
            }
        }
        Ok(())
    }

    pub(super) fn target_type_args(&self, ty: &Ty) -> Vec<Ty> {
        match ty {
            Ty::Struct(id) => self.struct_origin[*id].2.clone(),
            Ty::Enum(id) => self.enum_origin[*id].2.clone(),
            Ty::Slice(elem) | Ty::SliceMut(elem) => vec![(**elem).clone()],
            _ => Vec::new(),
        }
    }

    pub(super) fn resolve_assoc_type(
        &mut self,
        ty: &Ty,
        assoc_name: &str,
        span: Span,
    ) -> Result<Ty, SemaError> {
        let Some(tk) = TargetKey::from_ty(ty, self) else {
            return Err(err(
                format!(
                    "type `{}` has no associated type `{assoc_name}`",
                    ty.display(&self.structs, &self.enums)
                ),
                span,
            ));
        };
        let found = self.trait_impls.iter().find_map(|((_, tkey), &(imod, imp))| {
            if *tkey == tk {
                imp.assoc_types
                    .iter()
                    .find(|(n, _, _)| n == assoc_name)
                    .map(|(_, aty, _)| (imod, imp, aty))
            } else {
                None
            }
        });
        let Some((impl_mod, imp, assoc_ty_expr)) = found else {
            return Err(err(
                format!(
                    "type `{}` has no associated type `{assoc_name}`",
                    ty.display(&self.structs, &self.enums)
                ),
                span,
            ));
        };
        let target_args = self.target_type_args(ty);
        let mut subst = HashMap::new();
        subst.insert("Self".into(), ty.clone());
        for (gp, cty) in imp.generics.iter().zip(target_args.iter()) {
            subst.insert(gp.name.clone(), cty.clone());
        }
        self.resolve_type(impl_mod, assoc_ty_expr, &subst)
    }

    pub(super) fn instantiate_trait_method(
        &mut self,
        trait_key: &(usize, String),
        target_ty: &Ty,
        method_name: &str,
        method_args: Vec<Ty>,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        if let Ty::Struct(list_sid) = target_ty
            && let Some(elem_sid) = self.structs[*list_sid].soa_elem
            && trait_key.0 == PRELUDE_MOD
            && matches!(trait_key.1.as_str(), "Drop" | "Copyable")
        {
            if let Some(res) = self.instantiate_soa_list_trait_method(
                *list_sid,
                elem_sid,
                &trait_key.1,
                method_name,
                span,
            )? {
                return Ok(Some(res));
            }
        }
        let Some(tk) = TargetKey::from_ty(target_ty, self) else {
            return Ok(None);
        };
        let Some(&(impl_mod, imp)) = self.trait_impls.get(&(trait_key.clone(), tk)) else {
            return Ok(None);
        };
        let (_, tdef) = self.trait_defs[trait_key];
        let Some(tm) = tdef.methods.iter().find(|m| m.name == method_name) else {
            return Ok(None);
        };
        let target_args = self.target_type_args(target_ty);
        self.check_trait_bounds(impl_mod, &imp.generics, &target_args, span)?;
        let mut all_args = target_args.clone();
        all_args.extend(method_args.iter().cloned());

        let inst_key_name = format!(
            "m{}__{}__for__{}__{}",
            trait_key.0,
            trait_key.1,
            self.mangle_ty(target_ty),
            method_name
        );
        let key = (impl_mod, inst_key_name.clone(), all_args.clone());
        let has_self = tm.params.first().is_some_and(|p| p.is_self);
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(Some((id, has_self)));
        }

        // Build substitution: Self, impl generics, associated types, and method generics.
        let mut subst = HashMap::new();
        subst.insert("Self".into(), target_ty.clone());
        for (gp, cty) in imp.generics.iter().zip(target_args.iter()) {
            subst.insert(gp.name.clone(), cty.clone());
        }
        for (aname, aty_expr, _) in &imp.assoc_types {
            let concrete_assoc = self.resolve_type(impl_mod, aty_expr, &subst)?;
            subst.insert(aname.clone(), concrete_assoc);
        }

        let (body_mod, body, params_ast, ret_ast, m_generics) =
            if let Some(im) = imp.methods.iter().find(|m| m.def.name == method_name) {
                (
                    impl_mod,
                    MonoBody::Fn(&im.def),
                    &im.def.params,
                    &im.def.ret_ty,
                    &im.def.generics,
                )
            } else if tm.default_body.is_some() {
                (
                    trait_key.0,
                    MonoBody::TraitDefault(tm),
                    &tm.params,
                    &tm.ret_ty,
                    &tm.generics,
                )
            } else {
                return Ok(None);
            };

        if method_args.len() != m_generics.len() {
            return Err(err(
                format!(
                    "method `{method_name}` expects {} type argument(s), got {}",
                    m_generics.len(),
                    method_args.len()
                ),
                span,
            ));
        }
        self.check_trait_bounds(body_mod, m_generics, &method_args, span)?;
        for (gp, cty) in m_generics.iter().zip(method_args.iter()) {
            subst.insert(gp.name.clone(), cty.clone());
        }

        let mut params = Vec::with_capacity(params_ast.len());
        for p in params_ast {
            let ty = self.resolve_type(body_mod, &p.ty, &subst)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match ret_ast {
            Some(t) => self.resolve_type(body_mod, t, &subst)?,
            None => Ty::Unit,
        };

        let mangled_name = self.mangle_name(&inst_key_name, &all_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.worklist.push_back(MonoTask {
            fn_id,
            mod_id: body_mod,
            mangled_name,
            is_test: false,
            export_name: None,
            body,
            subst,
        });
        Ok(Some((fn_id, has_self)))
    }

    pub(super) fn find_trait_method_for_ty(
        &mut self,
        recv_ty: &Ty,
        method_name: &str,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let Some(tk) = TargetKey::from_ty(recv_ty, self) else {
            return Ok(None);
        };
        let mut matches: Vec<(usize, String)> = self
            .trait_impls
            .keys()
            .filter_map(|(tkey, target_k)| {
                if *target_k == tk {
                    let (_, tdef) = self.trait_defs[tkey];
                    if tdef.methods.iter().any(|m| m.name == method_name) {
                        return Some(tkey.clone());
                    }
                }
                None
            })
            .collect();
        if matches.is_empty() {
            return Ok(None);
        }
        if matches.len() > 1 {
            matches.sort();
            let names: Vec<&str> = matches.iter().map(|(_, n)| n.as_str()).collect();
            return Err(err(
                format!(
                    "ambiguous trait method `{method_name}` on `{}`: implemented by multiple traits ({})",
                    recv_ty.display(&self.structs, &self.enums),
                    names.join(", ")
                ),
                span,
            ));
        }
        self.instantiate_trait_method(&matches[0], recv_ty, method_name, Vec::new(), span)
    }
}

/// Maps binary operators on user types to `(prelude_trait, method, swap_args, negate_result)`.
pub(super) fn binop_operator_trait(op: BinOp) -> Option<(&'static str, &'static str, bool, bool)> {
    match op {
        BinOp::Add => Some(("Add", "add", false, false)),
        BinOp::Sub => Some(("Sub", "sub", false, false)),
        BinOp::Mul => Some(("Mul", "mul", false, false)),
        BinOp::Div => Some(("Div", "div", false, false)),
        BinOp::Rem => Some(("Rem", "rem", false, false)),
        BinOp::BitAnd => Some(("BitAnd", "bitand", false, false)),
        BinOp::BitOr => Some(("BitOr", "bitor", false, false)),
        BinOp::BitXor => Some(("BitXor", "bitxor", false, false)),
        BinOp::Shl => Some(("Shl", "shl", false, false)),
        BinOp::Shr => Some(("Shr", "shr", false, false)),
        BinOp::Eq => Some(("Eq", "eq", false, false)),
        BinOp::Ne => Some(("Eq", "eq", false, true)),
        BinOp::Lt => Some(("Ord", "lt", false, false)),
        BinOp::Gt => Some(("Ord", "lt", true, false)),
        BinOp::Le => Some(("Ord", "lt", true, true)),
        BinOp::Ge => Some(("Ord", "lt", false, true)),
        BinOp::And | BinOp::Or => None,
    }
}
