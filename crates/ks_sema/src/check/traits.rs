use std::collections::{HashMap, HashSet};

use ks_syntax::{Applicability, BinOp, Fix, GenericParam, ImplDef, Param, Span, TypeArg, TypeExpr, TypeExprKind};

use crate::hir::{LangItem, OfTrait, Ty};

use super::modules::{TargetKey, PRELUDE_MOD};
use super::mono::{MonoBody, MonoContext, MonoTask, ProgramMethod};
use super::prelude::primitive_implements_prelude_trait;
use super::{err, err_with_fix, FnSig, SemaError};

pub(super) const DROP_IO_HINT: &str = "do the work that waits in a method like `fn close(move self, io: Io)` and call it; `drop` only gives back what needs no wait";

/// Where `name` is in `ty`, alone or in front of a `.`.
pub(super) fn place_of(ty: &TypeExpr, name: &str) -> Option<Span> {
    let first = |ts: &[TypeExpr]| ts.iter().find_map(|t| place_of(t, name));
    match &ty.kind {
        TypeExprKind::Unit => None,
        TypeExprKind::Tuple(parts) => first(parts),
        TypeExprKind::Ptr(to) => place_of(to, name),
        TypeExprKind::Fn { params, ret, .. } | TypeExprKind::CFn { params, ret } => first(params).or_else(|| place_of(ret, name)),
        TypeExprKind::Named { qualifier, name: own, .. } if qualifier.as_ref().unwrap_or(own) == name => Some(ty.span),
        TypeExprKind::Named { args, .. } => args.iter().find_map(|a| match a {
            TypeArg::Type(t) => place_of(t, name),
            _ => None,
        }),
    }
}

impl<'a> MonoContext<'a> {
    pub(super) fn register_trait_impl(
        &mut self,
        impl_mod: usize,
        imp: &'a ImplDef,
    ) -> Result<(), SemaError> {
        let (trait_key, target_key) = self.check_trait_impl(impl_mod, imp)?;
        self.impls.add_of_trait(trait_key, target_key, (impl_mod, imp));
        Ok(())
    }

    /// Compares an `impl` with its trait, and gives the trait and the type.
    pub(super) fn check_trait_impl(&self, impl_mod: usize, imp: &ImplDef) -> Result<((usize, String), TargetKey), SemaError> {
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

        self.check_marker_impl(&trait_key, &target_key, imp)?;
        if impl_mod != PRELUDE_MOD {
            self.check_covers_type(imp, &target_key)?;
        }
        if let Some(a) = imp.generics.iter().flat_map(|g| &g.assoc).next() {
            let mut e = err("bounds on associated types cannot decide which types an `impl` of a trait covers".to_string(), a.span);
            e.code = "E0016";
            e.hint = Some("put the bound on the functions that need it, or give the type a parameter for the associated type".into());
            return Err(e);
        }
        if let Some(m) = imp.methods.iter().find(|m| m.def.ret_place.is_some()) {
            return Err(err(
                format!(
                    "`{}` implements a trait method and cannot return a second-class place",
                    m.def.name
                ),
                m.def.span,
            ));
        }

        // Callers that only know the trait could not see it.
        if let Some(m) = imp.methods.iter().find(|m| m.def.is_unsafe) {
            return Err(err(
                format!("unsafe operation: `{}` implements a trait method, which is safe to call, so it cannot be `unsafe fn`", m.def.name),
                m.def.span,
            ));
        }

        // Std calls the methods of its own traits, except for `Index`, and could not prove anything.
        if trait_key.0 == PRELUDE_MOD
            && self.trait_lang(&trait_key) != Some(LangItem::Index)
            && let Some(cond) = imp.methods.iter().find_map(|m| m.def.requires())
        {
            let mut e = err(format!("a method of `{}` cannot have `requires`: std calls it too", trait_key.1), cond.span);
            e.code = "E0047";
            e.hint = Some("check the condition in the body with `if` or `assert`".into());
            return Err(e);
        }

        // Coherence: at most one impl per (trait, type) pair globally.
        if impl_mod != PRELUDE_MOD && self.impls.has_trait(&trait_key, &target_key) {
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
            if im.is_pub && impl_mod != PRELUDE_MOD {
                let mut e = err("`pub` has no meaning on a method of a trait: who sees the trait can call it".to_string(), im.def.span);
                (e.code, e.hint) = ("E0002", Some("remove `pub`".into()));
                return Err(e);
            }
            let Some(tm) = tdef.methods.iter().find(|tm| tm.name == im.def.name) else {
                return Err(err(
                    format!("method `{}` is not a member of trait `{}`", im.def.name, tdef.name),
                    im.def.span,
                ));
            };
            if im.def.params.len() > tm.params.len()
                && im.def.generics.iter().any(|g| g.bounds.iter().any(|b| b == "Io"))
                && self.trait_lang(&trait_key) == Some(LangItem::Drop)
            {
                let mut e = err(
                    "`drop` cannot take an `Io`: it runs without a call in the source, so nobody would see that it may wait".to_string(),
                    im.def.span,
                );
                e.code = "E0044";
                e.hint = Some(DROP_IO_HINT.into());
                return Err(e);
            }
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

        Ok((trait_key, target_key))
    }

    /// `Sendable` and `Sync` are implemented with `unsafe impl`, for every instance of the type,
    /// and no other trait is.
    /// True if `ty` is an `Io` or a value that keeps one. What a closure does with an `Io` shows
    /// when its body runs; with `in_closures`, also a closure that keeps or makes one counts.
    pub(super) fn uses_io(&self, ty: &Ty, in_closures: bool, seen: &mut HashSet<Ty>) -> bool {
        let io = (PRELUDE_MOD, "Io".to_string());
        if self.implements_trait(&io, ty) {
            return true;
        }
        let fields = |id: usize| self.structs[id].fields.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>();
        let parts = match ty {
            Ty::CapturePtr { ty, .. } | Ty::Array { elem: ty, .. } => vec![(**ty).clone()],
            Ty::Tuple(ts) => ts.clone(),
            Ty::Closure(id) if in_closures => {
                let c = &self.closures[*id];
                if c.makes_io {
                    return true;
                }
                fields(c.env_struct_id)
            }
            Ty::Struct(_) | Ty::Enum(_) if !seen.insert(ty.clone()) => return false,
            Ty::Struct(id) if self.struct_origin[*id].0 != PRELUDE_MOD => fields(*id),
            Ty::Enum(id) if self.enum_origin[*id].0 != PRELUDE_MOD => {
                self.enums[*id].variants.iter().flat_map(|v| &v.fields).map(|(_, t)| t.clone()).collect()
            }
            // Std containers keep what they are made of.
            Ty::Struct(_) | Ty::Enum(_) | Ty::Slice(_) | Ty::SliceMut(_) => self.target_type_args(ty),
            _ => return false,
        };
        parts.iter().any(|t| self.uses_io(t, in_closures, seen))
    }

    /// True if the target of `imp` is written with one type parameter of the `impl` for each of its own, in order.
    fn covers_type(&self, imp: &ImplDef, target_key: &TargetKey) -> bool {
        let declared = match target_key {
            TargetKey::Named(m, n) => {
                let key = (*m, n.clone());
                self.type_defs
                    .get(&key)
                    .map(|(_, t)| t.generics.len())
                    .or_else(|| self.enum_defs.get(&key).map(|(_, e)| e.generics.len()))
            }
            TargetKey::Slice | TargetKey::SliceMut => Some(1),
            TargetKey::Primitive(_) => Some(0),
            TargetKey::Tuple(_) | TargetKey::Array => None,
        };
        let same = |(arg, gp): (&TypeArg, &GenericParam)| {
            matches!(arg, TypeArg::Type(t) if matches!(
                &t.kind,
                TypeExprKind::Named { qualifier: None, name, args } if *name == gp.name && args.is_empty()
            ))
        };
        declared == Some(imp.generics.len())
            && imp.target_args.len() == imp.generics.len()
            && imp.target_args.iter().zip(&imp.generics).all(same)
    }

    /// An `impl` belongs to a type with whatever arguments: `impl Q for List[i64]` would be there for a
    /// `List[bool]` too.
    pub(super) fn check_covers_type(&self, imp: &ImplDef, target_key: &TargetKey) -> Result<(), SemaError> {
        if self.covers_type(imp, target_key) {
            return Ok(());
        }
        let target = target_key.display_name();
        let of = imp.trait_name.as_ref().map(|t| format!("{t} for ")).unwrap_or_default();
        let TargetKey::Named(owner, name) = target_key else {
            let mut e = err(format!("an `impl` is for every `{target}`, not for one with certain type arguments"), imp.span);
            (e.code, e.hint) = ("E0016", Some(format!("write `impl[T] {of}{target}[T] {{ ... }}`")));
            return Err(e);
        };
        let key = (*owner, name.clone());
        let declared = self.type_defs.get(&key).map(|(_, t)| &t.generics).or_else(|| self.enum_defs.get(&key).map(|(_, e)| &e.generics));
        let declared = declared.map_or(&[][..], |g| g);
        let names = |with_type: bool| {
            let one = |g: &GenericParam| if with_type && g.is_comptime { format!("comptime {}: usize", g.name) } else { g.name.clone() };
            declared.iter().map(one).collect::<Vec<_>>().join(", ")
        };
        let mut e = err(format!("an `impl` is for every `{target}`, not for one with certain type arguments"), imp.span);
        e.code = "E0016";
        e.hint = Some(if declared.is_empty() {
            format!("`{target}` has no type parameters: write `impl {of}{target} {{ ... }}`")
        } else {
            format!("write `impl[{}] {of}{target}[{}] {{ ... }}`, with bounds if the methods need them", names(true), names(false))
        });
        Err(e)
    }

    fn check_marker_impl(
        &self,
        trait_key: &(usize, String),
        target_key: &TargetKey,
        imp: &ImplDef,
    ) -> Result<(), SemaError> {
        let name = &trait_key.1;
        let target = target_key.display_name();
        if self.trait_lang(trait_key).is_some_and(LangItem::is_built_in) {
            let mut e = err(format!("`{name}` cannot be implemented: the compiler knows which types have it"), imp.span);
            e.code = "E0016";
            e.hint = Some("remove the `impl`; use the trait only as a bound, as in `[T: Copy]`".into());
            return Err(e);
        }
        if !self.trait_lang(trait_key).is_some_and(LangItem::is_marker) {
            if imp.is_unsafe {
                return Err(misplaced_unsafe_impl(imp));
            }
            return Ok(());
        }
        if !imp.is_unsafe {
            let title = "write `unsafe impl`";
            let at = Span::new(imp.span.start, imp.span.start);
            let mut e = err_with_fix(
                format!("unsafe operation: the compiler cannot check `impl {name} for {target}`"),
                imp.span,
                Fix::single(title, Applicability::MaybeIncorrect, at, "unsafe "),
            );
            e.hint = Some(format!(
                "remove it if the fields of `{target}` already have the trait; write `unsafe impl` only if `{target}` synchronizes every access that threads can make at the same time"
            ));
            return Err(e);
        }
        if !self.covers_type(imp, target_key) {
            let mut e = err(
                format!("`unsafe impl {name} for {target}` must name the type parameters of `{target}` in order"),
                imp.span,
            );
            e.code = "E0016";
            e.hint = Some(format!(
                "write `unsafe impl[T: {name}] {name} for {target}[T] {{}}`, with one parameter for each of the type"
            ));
            return Err(e);
        }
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
        if let Some(item) = self.trait_lang(trait_key) {
            if item == LangItem::Copyable && self.ty_is_copy(ty) {
                return true;
            }
            if item == LangItem::Copy {
                return self.ty_is_copy(ty) && !self.is_exclusive(ty);
            }
            if item == LangItem::SimdElem {
                return ty.is_simd_elem();
            }
            if matches!(item, LangItem::Show | LangItem::Debug)
                && let Ty::Tuple(elems) = ty
            {
                return elems
                    .iter()
                    .all(|e| self.implements_trait_inner(trait_key, e, visited));
            }
            if primitive_implements_prelude_trait(item, ty) {
                return true;
            }
            // A lent element is read in place, so it has the traits that only read.
            if matches!(item, LangItem::Show | LangItem::Debug | LangItem::Eq | LangItem::Ord)
                && let Ty::CapturePtr { ty, .. } = ty
            {
                return self.implements_trait_inner(trait_key, ty, visited);
            }
            if item.is_marker() {
                return self.has_marker(item, trait_key, ty, visited);
            }
        }
        let visit_key = (trait_key.clone(), ty.clone());
        if visited.contains(&visit_key) {
            return true;
        }
        visited.push(visit_key);
        self.impl_applies(trait_key, ty, visited) == Some(true)
    }

    /// Whether the bounds of the `impl` of the trait for `ty` hold, or `None` without an `impl`.
    fn impl_applies(
        &self,
        trait_key: &(usize, String),
        ty: &Ty,
        visited: &mut Vec<((usize, String), Ty)>,
    ) -> Option<bool> {
        let tk = TargetKey::from_ty(ty, self)?;
        let (impl_mod, imp) = self.impls.of_trait(trait_key, &tk)?;
        if imp.generics.is_empty() {
            return Some(true);
        }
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
        Some(ok)
    }

    /// The type argument and the bound that keep an existing `impl` of the trait from covering `ty`.
    pub(super) fn unmet_impl_bound(&self, trait_key: &(usize, String), ty: &Ty) -> Option<(Ty, String)> {
        let tk = TargetKey::from_ty(ty, self)?;
        let (impl_mod, imp) = self.impls.of_trait(trait_key, &tk)?;
        let args = self.target_type_args(ty);
        imp.generics.iter().zip(args.iter()).filter(|(g, _)| !g.is_comptime).find_map(|(g, arg)| {
            let unmet = g.bounds.iter().find(|bound| {
                !self
                    .resolve_trait_target(impl_mod, None, bound, g.span)
                    .is_ok_and(|bk| self.implements_trait(&bk, arg))
            })?;
            Some((arg.clone(), unmet.to_string()))
        })
    }

    /// A view that may write, or a lent element: a second one of the same place is no copy.
    pub(super) fn is_exclusive(&self, ty: &Ty) -> bool {
        match ty {
            Ty::SliceMut(_) | Ty::CapturePtr { .. } | Ty::Closure(_) => true,
            Ty::Struct(id) => {
                let def = &self.structs[*id];
                matches!(def.lang, Some(LangItem::MutElem | LangItem::SliceMutIter | LangItem::MapIterMut))
                    || def.fields.iter().any(|(_, t)| !matches!(t, Ty::Ptr(_)) && self.is_exclusive(t))
            }
            Ty::Tuple(ts) => ts.iter().any(|t| self.is_exclusive(t)),
            Ty::Array { elem, .. } => self.is_exclusive(elem),
            Ty::Enum(_) => self.target_type_args(ty).iter().any(|t| self.is_exclusive(t)),
            _ => false,
        }
    }

    pub(super) fn ty_has_own_drop(&self, ty: &Ty) -> bool {
        let drop_key = self.lang_key(LangItem::Drop);
        if let Some(tk) = TargetKey::from_ty(ty, self) {
            self.impls.has_trait(&drop_key, &tk)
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
        let drop_key = self.lang_key(LangItem::Drop);
        match ty {
            Ty::BoxedFn { .. } => true,
            Ty::Closure(cid) => {
                let sid = self.closures[*cid].env_struct_id;
                self.ty_needs_drop_inner(&Ty::Struct(sid), visited_s, visited_e)
            }
            // It may stand for a type that owns something, unless its bounds say no.
            Ty::Struct(id) if self.stand_ins.contains(id) => {
                let copy_key = self.lang_key(LangItem::Copy);
                !TargetKey::from_ty(ty, self).is_some_and(|tk| self.impls.has_trait(&copy_key, &tk))
            }
            Ty::Struct(id) => {
                if let Some(tk) = TargetKey::from_ty(ty, self)
                    && self.impls.has_trait(&drop_key, &tk)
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
                    && self.impls.has_trait(&drop_key, &tk)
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

    /// If `ty` is prelude `List[T]`, returns `Some(T)`.
    pub(super) fn list_elem_ty(&self, ty: &Ty) -> Option<Ty> {
        if let Ty::Struct(id) = ty {
            if self.structs[*id].lang == Some(LangItem::List) {
                return Some(self.struct_origin[*id].2[0].clone());
            }
        }
        None
    }

    pub(super) fn is_deque(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Struct(id) if self.struct_origin[*id].0 == PRELUDE_MOD && self.struct_origin[*id].1 == "Deque")
    }

    /// What a borrowing iterator over `elem` yields: the element itself if it is `Copy`, else a
    /// pointer to it.
    pub(super) fn lent_elem(&self, elem: Ty) -> Ty {
        if self.ty_is_copy(&elem) { elem } else { Ty::CapturePtr { ty: Box::new(elem), mutable: false } }
    }

    /// True if `ty` is a lent element, or a tuple or generic type with one in it.
    pub(super) fn holds_lent(&self, ty: &Ty) -> bool {
        match ty {
            Ty::CapturePtr { .. } => true,
            Ty::Tuple(ts) => ts.iter().any(|t| self.holds_lent(t)),
            Ty::Enum(id) => self.enum_origin[*id].2.iter().any(|t| self.holds_lent(t)),
            Ty::Struct(id) => self.struct_origin[*id].2.iter().any(|t| self.holds_lent(t)),
            _ => false,
        }
    }

    /// `ty` as a program writes it: a lent element, alone or in a tuple, has the type of the element.
    pub(super) fn written_ty(&self, ty: &Ty) -> Ty {
        match ty {
            Ty::CapturePtr { ty, .. } => (**ty).clone(),
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| self.written_ty(t)).collect()),
            _ => ty.clone(),
        }
    }

    /// The type of an element inside `ty` that an iterator lends out.
    pub(super) fn lent_part<'t>(&self, ty: &'t Ty) -> Option<&'t Ty> {
        match ty {
            Ty::CapturePtr { ty, .. } => Some(ty),
            Ty::Tuple(ts) => ts.iter().find_map(|t| self.lent_part(t)),
            _ => None,
        }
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

    /// True if the only views in a `ty` are `Str`s that nothing outside the value can replace. An
    /// `Arc[Mutex[Str]]` can be reached through another handle.
    pub(super) fn ty_owns_only_strs(&self, ty: &Ty) -> bool {
        let shared = |id: &usize| self.struct_origin[*id].0 == PRELUDE_MOD && self.structs[*id].lang != Some(LangItem::List);
        let mut seen = std::collections::HashSet::new();
        let mut todo = vec![ty.clone()];
        while let Some(t) = todo.pop() {
            if !self.ty_holds_view(&t) || !seen.insert(t.clone()) {
                continue;
            }
            match &t {
                Ty::Str => {}
                _ if self.list_elem_ty(&t).is_some() => todo.extend(self.list_elem_ty(&t)),
                Ty::Struct(id) if !shared(id) => todo.extend(self.structs[*id].fields.iter().map(|(_, t)| t.clone())),
                Ty::Enum(id) => {
                    todo.extend(self.enums[*id].variants.iter().flat_map(|v| &v.fields).map(|(_, t)| t.clone()));
                }
                Ty::Tuple(ts) => todo.extend(ts.iter().cloned()),
                Ty::Array { elem, .. } => todo.push((**elem).clone()),
                _ => return false,
            }
        }
        true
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
                let targs = &self.struct_origin[*id].2;
                if self.structs[*id].flags.second_class {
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

    /// True if a value of type `ty` may move to another thread (`Sendable`).
    pub(super) fn ty_is_sendable(&self, ty: &Ty) -> bool {
        self.implements_trait(&self.lang_key(LangItem::Sendable), ty)
    }

    /// True if several threads may read a value of type `ty` at the same time (`Sync`).
    pub(super) fn ty_is_sync(&self, ty: &Ty) -> bool {
        self.implements_trait(&self.lang_key(LangItem::Sync), ty)
    }

    /// True if an `unsafe impl` gives `ty` the marker trait `item`, whatever is in it.
    pub(super) fn vouches(&self, item: LangItem, ty: &Ty) -> bool {
        self.impl_applies(&self.lang_key(item), ty, &mut Vec::new()) == Some(true)
    }

    /// Whether `ty` has the marker trait `item`: from its `unsafe impl` if there is one, or else
    /// if everything in it has the trait. A type that contains itself is assumed to have it.
    fn has_marker(
        &self,
        item: LangItem,
        trait_key: &(usize, String),
        ty: &Ty,
        visited: &mut Vec<((usize, String), Ty)>,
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
            | Ty::Never
            | Ty::FnItem(_)
            | Ty::CFn { .. } => true,
            Ty::Ptr(_)
            | Ty::Str
            | Ty::Slice(_)
            | Ty::SliceMut(_)
            | Ty::CapturePtr { .. }
            | Ty::FnSig { .. }
            | Ty::Closure(_)
            | Ty::Comptime(_) => false,
            Ty::BoxedFn { marks, .. } => if item == LangItem::Sync { marks.sync } else { marks.sendable },
            Ty::Tuple(es) => es.iter().all(|t| self.has_marker(item, trait_key, t, visited)),
            Ty::Array { elem, .. } => self.has_marker(item, trait_key, elem, visited),
            Ty::Struct(_) | Ty::Enum(_) => {
                if let Ty::Struct(id) = ty {
                    let def = &self.structs[*id];
                    let shared_cell = item == LangItem::Sync && def.lang == Some(LangItem::UnsafeCell);
                    if def.flags.second_class || shared_cell {
                        return false;
                    }
                }
                let visit_key = (trait_key.clone(), ty.clone());
                if visited.contains(&visit_key) {
                    return true;
                }
                visited.push(visit_key);
                if let Some(ok) = self.impl_applies(trait_key, ty, visited) {
                    return ok;
                }
                if self.is_stand_in(ty) {
                    return false;
                }
                match ty {
                    // The region may be gone, or in use, on the other thread.
                    Ty::Struct(id) if self.structs[*id].flags.region_ref => false,
                    Ty::Struct(id) => self.structs[*id]
                        .fields
                        .iter()
                        .all(|(_, t)| self.has_marker(item, trait_key, t, visited)),
                    Ty::Enum(id) => self.enums[*id]
                        .variants
                        .iter()
                        .flat_map(|v| &v.fields)
                        .all(|(_, t)| self.has_marker(item, trait_key, t, visited)),
                    _ => unreachable!(),
                }
            }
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
            if matches!(cty, Ty::Comptime(_)) {
                return Err(err(format!("generic parameter `{}` requires a type, found a value", gp.name), span));
            }
            for bound in &gp.bounds {
                let trait_key = self.resolve_trait_target(from_mod, None, bound, gp.span)?;
                if let Some(item) = self.trait_lang(&trait_key).filter(|i| i.is_marker()) {
                    let place = format!("cannot be used for `{}: {bound}`", gp.name);
                    self.require_marker(item, cty, &place, span)?;
                } else if !self.implements_trait(&trait_key, cty) {
                    let mut e = err(
                        format!(
                            "type `{}` does not implement trait `{bound}` (required by bound on `{}`)",
                            cty.display(&self.structs, &self.enums),
                            gp.name
                        ),
                        span,
                    );
                    e.hint = built_in_hint(self.trait_lang(&trait_key));
                    if matches!(self.trait_lang(&trait_key), Some(LangItem::Copy | LangItem::Copyable)) {
                        self.lacks_copy.replace(Some((span, cty.clone())));
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    /// Checks what `generics` asks of associated types, with `subst` for all parameters in scope.
    pub(super) fn check_assoc_bounds(
        &mut self,
        from_mod: usize,
        generics: &[GenericParam],
        subst: &HashMap<String, Ty>,
        span: Span,
    ) -> Result<(), SemaError> {
        for gp in generics {
            for a in &gp.assoc {
                let Some(owner) = subst.get(&gp.name).cloned() else {
                    continue;
                };
                let found = self.resolve_assoc_type(from_mod, &owner, &a.name, span)?;
                let shown = |mono: &Self, t: &Ty| t.display(&mono.structs, &mono.enums);
                if let Some(want) = &a.equals {
                    let want = self.resolve_type(from_mod, want, subst)?;
                    if found != want {
                        let message = format!(
                            "`{}.{}` is `{}` for `{}`, but the bound `{}.{} = {}` asks for `{}`",
                            gp.name, a.name, shown(self, &found), shown(self, &owner), gp.name, a.name, shown(self, &want), shown(self, &want)
                        );
                        return Err(SemaError { code: "E0015", message, hint: None, span, fixes: Vec::new() });
                    }
                }
                for bound in &a.bounds {
                    let key = self.resolve_trait_target(from_mod, None, bound, a.span)?;
                    if !self.implements_trait(&key, &found) {
                        let message = format!(
                            "type `{}` does not implement trait `{bound}` (required by bound on `{}.{}`)",
                            shown(self, &found), gp.name, a.name
                        );
                        let hint = built_in_hint(self.trait_lang(&key));
                        return Err(SemaError { code: "E0015", message, hint, span, fixes: Vec::new() });
                    }
                }
            }
        }
        Ok(())
    }

    /// Rejects `ty` without the marker trait `item`. If a type is still being declared, its fields
    /// may be unknown, so the check runs again when it is complete.
    pub(super) fn require_marker(
        &self,
        item: LangItem,
        ty: &Ty,
        place: &str,
        span: Span,
    ) -> Result<(), SemaError> {
        if !self.implements_trait(&self.lang_key(item), ty) {
            return Err(err(
                format!(
                    "data-race error: `{}` is not `{}` and {place}",
                    ty.display(&self.structs, &self.enums),
                    item.text()
                ),
                span,
            ));
        }
        if self.open_types > 0 {
            self.marker_checks.borrow_mut().push((item, ty.clone(), place.to_string(), span));
        }
        Ok(())
    }

    /// Runs the checks that waited for the types being declared.
    pub(super) fn finish_marker_checks(&self) -> Result<(), SemaError> {
        if self.open_types > 0 {
            return Ok(());
        }
        let checks = self.marker_checks.take();
        checks.iter().try_for_each(|(item, ty, place, span)| self.require_marker(*item, ty, place, *span))
    }

    pub(super) fn target_type_args(&self, ty: &Ty) -> Vec<Ty> {
        match ty {
            Ty::Struct(id) => self.struct_origin[*id].2.clone(),
            Ty::Enum(id) => self.enum_origin[*id].2.clone(),
            Ty::Slice(elem) | Ty::SliceMut(elem) => vec![(**elem).clone()],
            Ty::Tuple(parts) => parts.clone(),
            Ty::Array { elem, len } => {
                let len = crate::comptime::ComptimeVal::UInt { val: *len as u128, ty: Ty::Usize };
                vec![(**elem).clone(), Ty::Comptime(Box::new(len))]
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn resolve_assoc_type(
        &mut self,
        from_mod: usize,
        ty: &Ty,
        assoc_name: &str,
        span: Span,
    ) -> Result<Ty, SemaError> {
        if let Some(t) = self.stand_in_assoc.get(&(ty.clone(), assoc_name.to_string())) {
            return Ok(t.clone());
        }
        let Some(tk) = TargetKey::from_ty(ty, self) else {
            return Err(err(
                format!(
                    "type `{}` has no associated type `{assoc_name}`",
                    ty.display(&self.structs, &self.enums)
                ),
                span,
            ));
        };
        let Some((impl_mod, imp, assoc_ty_expr)) = self.assoc_type_of(from_mod, &tk, assoc_name) else {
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
        let found = self.resolve_type_of_impl(impl_mod, imp, assoc_name, assoc_ty_expr, &subst, span);
        self.at_declaration(impl_mod, span, found)
    }

    /// `ty` behind `type name = ` in an `impl`, for what is at `span`. It may name the associated types in front of it.
    fn resolve_type_of_impl(
        &mut self,
        impl_mod: usize,
        imp: &'a ImplDef,
        name: &str,
        ty: &'a TypeExpr,
        subst: &HashMap<String, Ty>,
        span: Span,
    ) -> Result<Ty, SemaError> {
        let of = subst["Self"].clone();
        let key = (of, name.to_string());
        if self.open_assoc.contains(&key) {
            return Err(SemaError {
                code: "E0016",
                message: format!("associated type `{name}` of `{}` stands for itself", key.0.display(&self.structs, &self.enums)),
                hint: Some("write the type that it stands for".into()),
                span,
                fixes: Vec::new(),
            });
        }
        self.open_assoc.push(key);
        let mut known = subst.clone();
        let mut found = Ok(());
        for (earlier, of, _) in imp.assoc_types.iter().take_while(|(n, _, _)| n != name) {
            // That of a parameter with the same name comes first.
            let Some(at) = place_of(ty, earlier).filter(|_| !known.contains_key(earlier)) else { continue };
            match self.resolve_type_of_impl(impl_mod, imp, earlier, of, subst, at) {
                Ok(t) => _ = known.insert(earlier.clone(), t),
                Err(e) => {
                    found = Err(e);
                    break;
                }
            }
        }
        let found = found.and_then(|()| self.resolve_type(impl_mod, ty, &known));
        self.open_assoc.pop();
        found
    }

    /// The associated type `name` of a type, with the `impl` that gives it.
    pub(super) fn assoc_type_of(&self, from_mod: usize, of: &TargetKey, name: &str) -> Option<(usize, &'a ImplDef, &'a TypeExpr)> {
        let has_it = |key: &(usize, String)| self.trait_defs[key].1.assoc_types.iter().any(|n| n == name);
        let traits = of_one_side(from_mod, self.impls.traits_of(of).into_iter().filter(has_it).collect());
        traits.iter().find_map(|key| {
            let (module, imp) = self.impls.of_trait(key, of)?;
            let (_, ty, _) = imp.assoc_types.iter().find(|(n, _, _)| n == name)?;
            Some((module, imp, ty))
        })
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
            && let Some(item @ (LangItem::Drop | LangItem::Copyable)) = self.trait_lang(trait_key)
        {
            if let Some(res) = self.instantiate_soa_list_trait_method(
                *list_sid,
                elem_sid,
                item,
                method_name,
                span,
            )? {
                return Ok(Some(res));
            }
        }
        if let Ty::Struct(list_sid) = target_ty
            && let Some(elem_sid) = self.structs[*list_sid].soa_elem
            && self.trait_lang(trait_key) == Some(LangItem::Index)
        {
            return Err(self.no_soa_element(elem_sid, span));
        }
        let Some(tk) = TargetKey::from_ty(target_ty, self) else {
            return Ok(None);
        };
        let Some((impl_mod, imp)) = self.impls.of_trait(trait_key, &tk) else {
            return Ok(None);
        };
        let (_, tdef) = self.trait_defs[trait_key];
        let Some(tm) = tdef.methods.iter().find(|m| m.name == method_name) else {
            return Ok(None);
        };
        if !self.wrong_methods.is_empty()
            && let Some(m) = imp.methods.iter().find(|m| m.def.name == method_name)
            && self.wrong_methods.contains(&(impl_mod, m.def.span.start))
        {
            return Err(super::recover::reported());
        }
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
        let own = subst.clone();
        for (aname, aty_expr, _) in &imp.assoc_types {
            let concrete_assoc = match self.stand_in_assoc.get(&(target_ty.clone(), aname.clone())) {
                Some(t) => t.clone(),
                None => {
                    let ty = self.resolve_type_of_impl(impl_mod, imp, aname, aty_expr, &own, span);
                    self.at_declaration(impl_mod, span, ty)?
                }
            };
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
        self.check_assoc_bounds(body_mod, m_generics, &subst, span)?;

        let mut params = Vec::with_capacity(params_ast.len());
        for p in params_ast {
            let ty = self.resolve_type(body_mod, &p.ty, &subst);
            let ty = self.at_declaration(body_mod, span, ty)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match ret_ast {
            Some(t) => {
                let ty = self.resolve_ret_type(body_mod, t, &subst);
                self.at_declaration(body_mod, span, ty)?
            }
            None => Ty::Unit,
        };

        let mangled_name = self.mangle_name(&inst_key_name, &all_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        let method = OfTrait {
            of: trait_key.clone(),
            ty: target_ty.clone(),
            name: method_name.to_string(),
            args: method_args,
            module: impl_mod,
            is_default: matches!(body, MonoBody::TraitDefault(_)),
        };
        self.trait_methods.insert(fn_id, method);
        self.queue(MonoTask {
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
        from_mod: usize,
        recv_ty: &Ty,
        method_name: &str,
        method_args: Vec<Ty>,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        let mut matches = self.traits_with_method(from_mod, recv_ty, method_name);
        if matches.is_empty() {
            return Ok(None);
        }
        if matches.len() > 1 {
            matches.sort();
            let names: Vec<&str> = matches.iter().map(|(_, n)| n.as_str()).collect();
            let mut e = err(
                format!(
                    "ambiguous trait method `{method_name}` on `{}`: implemented by multiple traits ({})",
                    recv_ty.display(&self.structs, &self.enums),
                    names.join(", ")
                ),
                span,
            );
            e.hint = Some(format!(
                "rename one of the methods, or call it in a function with only one of the bounds: `fn f[T: {}](x: T) {{ x.{method_name}(..) }}`",
                names[0]
            ));
            return Err(e);
        }
        self.instantiate_trait_method(&matches[0], recv_ty, method_name, method_args, span)
    }

    /// Whether std keeps the trait to itself and `from_mod` is not of std.
    pub(super) fn is_private_of_std(&self, from_mod: usize, key: &(usize, String)) -> bool {
        key.0 == PRELUDE_MOD && !super::modules::is_visible(from_mod, key.0, self.trait_defs[key].0)
    }

    /// The traits that `ty` implements and that have the method: those of the program if there are
    /// any, or else those of std. In std, only those of std. A program does not see private traits of std.
    pub(super) fn traits_with_method(&self, from_mod: usize, ty: &Ty, method_name: &str) -> Vec<(usize, String)> {
        let Some(tk) = TargetKey::from_ty(ty, self) else {
            return Vec::new();
        };
        if let Some(of) = self.trait_of_call(from_mod, &tk, method_name) {
            return vec![of.clone()];
        }
        let has_it = |key: &(usize, String)| {
            !self.is_private_of_std(from_mod, key) && self.trait_defs[key].1.methods.iter().any(|m| m.name == method_name)
        };
        of_one_side(from_mod, self.impls.traits_of(&tk).into_iter().filter(has_it).collect())
    }

    /// Module, type parameters, parameters and return type of the method that `x.method_name()`
    /// calls on an `x` of type `ty`, and the types of the names from around it.
    #[allow(clippy::type_complexity)]
    pub(super) fn method_signature(
        &self,
        from_mod: usize,
        ty: &Ty,
        method_name: &str,
    ) -> Option<(usize, &'a [GenericParam], &'a [Param], &'a Option<TypeExpr>, HashMap<String, Ty>)> {
        let tk = TargetKey::from_ty(ty, self)?;
        let known = |imp: &ImplDef| {
            let mut known = HashMap::from([("Self".to_string(), ty.clone())]);
            known.extend(imp.generics.iter().map(|g| g.name.clone()).zip(self.target_type_args(ty)));
            known
        };
        if self.program_method(from_mod, ty, method_name) != Some(ProgramMethod::OfTrait)
            && let Some((module, imp, m)) = self.inherent_method(from_mod, &tk, method_name)
        {
            return Some((module, &m.def.generics, &m.def.params, &m.def.ret_ty, known(imp)));
        }
        let [key] = &self.traits_with_method(from_mod, ty, method_name)[..] else {
            return None;
        };
        let (module, imp) = self.impls.of_trait(key, &tk)?;
        if let Some(m) = imp.methods.iter().find(|m| m.def.name == method_name) {
            return Some((module, &m.def.generics, &m.def.params, &m.def.ret_ty, known(imp)));
        }
        let tm = self.trait_defs[key].1.methods.iter().find(|m| m.name == method_name)?;
        Some((key.0, &tm.generics, &tm.params, &tm.ret_ty, known(imp)))
    }
}

/// The traits of the program among `traits`, or else those of std. In std, only those of std.
fn of_one_side(from_mod: usize, mut traits: Vec<(usize, String)>) -> Vec<(usize, String)> {
    let of_program = from_mod != PRELUDE_MOD && traits.iter().any(|t| t.0 != PRELUDE_MOD);
    traits.retain(|t| (t.0 != PRELUDE_MOD) == of_program);
    traits
}

/// What to do about a type without a trait that only the compiler gives.
fn built_in_hint(item: Option<LangItem>) -> Option<String> {
    let text = match item? {
        LangItem::Copy => "a `type` or `enum` is `Copy` with `@derive(Copy)`, if all its parts are; pass a `Copy` value, or let the function take it by `move`",
        LangItem::SimdElem => "only `i8`, `i16`, `i32`, `i64`, `u8`, `u16`, `u32`, `u64`, `f32` and `f64` are `SimdElem`",
        _ => return None,
    };
    Some(text.into())
}

/// `unsafe impl` where a plain `impl` is meant.
pub(super) fn misplaced_unsafe_impl(imp: &ImplDef) -> SemaError {
    let mut e = err("`unsafe impl` is only for `Sendable` and `Sync`", imp.span);
    e.code = "E0016";
    e.hint = Some("remove `unsafe`; mark the methods that need it `unsafe fn`".into());
    e
}

/// Maps binary operators on user types to `(prelude_trait, method, swap_args, negate_result)`.
pub(super) fn binop_operator_trait(op: BinOp) -> Option<(LangItem, &'static str, bool, bool)> {
    match op {
        BinOp::Add => Some((LangItem::Add, "add", false, false)),
        BinOp::Sub => Some((LangItem::Sub, "sub", false, false)),
        BinOp::Mul => Some((LangItem::Mul, "mul", false, false)),
        BinOp::Div => Some((LangItem::Div, "div", false, false)),
        BinOp::Rem => Some((LangItem::Rem, "rem", false, false)),
        BinOp::BitAnd => Some((LangItem::BitAnd, "bitand", false, false)),
        BinOp::BitOr => Some((LangItem::BitOr, "bitor", false, false)),
        BinOp::BitXor => Some((LangItem::BitXor, "bitxor", false, false)),
        BinOp::Shl => Some((LangItem::Shl, "shl", false, false)),
        BinOp::Shr => Some((LangItem::Shr, "shr", false, false)),
        BinOp::Eq => Some((LangItem::Eq, "eq", false, false)),
        BinOp::Ne => Some((LangItem::Eq, "eq", false, true)),
        BinOp::Lt => Some((LangItem::Ord, "lt", false, false)),
        BinOp::Gt => Some((LangItem::Ord, "lt", true, false)),
        BinOp::Le => Some((LangItem::Ord, "lt", true, true)),
        BinOp::Ge => Some((LangItem::Ord, "lt", false, true)),
        BinOp::And | BinOp::Or => None,
    }
}
