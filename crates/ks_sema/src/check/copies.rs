//! Which types are `Copy`.
//!
//! Numbers, views, and tuples, arrays and std types of `Copy` parts are. A `type` or `enum` of a program is
//! only with `@derive(Copy)`: otherwise a new field that owns something would break the code that uses the
//! type. How a value is stored and passed depends on `owns_nothing` alone, so a type without the derive is
//! as fast.

use ks_syntax::{Applicability, Attr, Fix, Item, ItemKind, Span, TextEdit, TypeExpr, TypeExprKind};

use crate::comptime::ComptimeVal;
use crate::hir::{LangItem, Ty};

use super::modules::{ResolvedTypeTarget, TargetKey, PRELUDE_MOD};
use super::mono::MonoContext;
use super::{err, FnChecker, SemaError};

/// What the `@derive` of a type of the program says about copies.
pub(super) struct Declared {
    pub(super) is_copy: bool,
    /// It has no `Copyable` that a person wrote.
    derives_copyable: bool,
    /// Where `Copy` can be written, and the text to write there.
    place: (Span, &'static str),
}

pub(super) fn declared(item: &Item) -> Declared {
    let derives: Vec<&Attr> = item.attrs.iter().filter(|a| a.name == "derive").collect();
    let has = |name: &str| derives.iter().any(|a| a.args.iter().any(|t| t == name));
    let at = |pos: usize| Span::new(pos, pos);
    let place = match derives.last() {
        // In front of the `)`.
        Some(a) => (at(a.span.end - 1), ", Copy"),
        None => (at(item.span.start), "@derive(Copy)\n"),
    };
    Declared { is_copy: has("Copy"), derives_copyable: has("Copy") || has("Copyable"), place }
}

impl FnChecker<'_, '_> {
    pub(super) fn or_derive_copy(&self, e: SemaError, ty: &Ty) -> SemaError {
        self.mono.or_derive_copy(self.mod_id, e, ty)
    }
}

impl MonoContext<'_> {
    /// `e`, in `mod_id`, is about a value of type `ty` that has to be `Copy`: says how it can be.
    pub(super) fn or_derive_copy(&self, mod_id: usize, mut e: SemaError, ty: &Ty) -> SemaError {
        if let Some(fix) = self.derive_copy_fix(mod_id, ty) {
            e.hint = Some(match e.hint {
                Some(hint) => format!("{}; or: {hint}", fix.label),
                None => fix.label.clone(),
            });
            e.fixes = vec![fix];
        }
        e
    }

    /// The type of the program that `ty` is, with its type arguments.
    fn of_program(&self, ty: &Ty) -> Option<&(usize, String, Vec<Ty>)> {
        let origin = match ty {
            Ty::Struct(id) => &self.struct_origin[*id],
            Ty::Enum(id) => &self.enum_origin[*id],
            _ => return None,
        };
        (origin.0 != PRELUDE_MOD).then_some(origin)
    }

    pub(super) fn is_of_program(&self, ty: &Ty) -> bool {
        self.of_program(ty).is_some()
    }

    /// The types of the values in a `ty`.
    fn parts(&self, ty: &Ty) -> Vec<Ty> {
        match ty {
            Ty::Struct(id) => self.structs[*id].fields.iter().map(|(_, t)| t.clone()).collect(),
            Ty::Enum(id) => self.enums[*id].variants.iter().flat_map(|v| &v.fields).map(|(_, t)| t.clone()).collect(),
            Ty::Closure(id) => vec![Ty::Struct(self.closures[*id].env_struct_id)],
            Ty::Tuple(parts) => parts.clone(),
            Ty::Array { elem, .. } => vec![(**elem).clone()],
            _ => Vec::new(),
        }
    }

    /// `ty` and all types of values in it, each once.
    fn all_parts(&self, ty: &Ty) -> Vec<Ty> {
        let mut all = vec![ty.clone()];
        let mut next = 0;
        while next < all.len() {
            for part in self.parts(&all[next]) {
                if !all.contains(&part) {
                    all.push(part);
                }
            }
            next += 1;
        }
        all
    }

    /// Nothing happens when a value of the type goes away, so its bits can be copied.
    pub(super) fn owns_nothing(&self, ty: &Ty) -> bool {
        !self.ty_needs_drop(ty)
    }

    /// True if a use of a value that needs to own it copies the value instead of moving it.
    pub(super) fn ty_is_copy(&self, ty: &Ty) -> bool {
        self.owns_nothing(ty) && self.all_parts(ty).iter().all(|t| self.is_declared_copy(t))
    }

    /// False for a type of the program without `@derive(Copy)`, or with it for other type arguments.
    fn is_declared_copy(&self, ty: &Ty) -> bool {
        let Some((owner, name, args)) = self.of_program(ty) else {
            return true;
        };
        if self.is_stand_in(ty) {
            return true;
        }
        self.declared_copies.get(&(*owner, name.clone())).is_some_and(|d| d.is_copy)
            && args.iter().all(|t| matches!(t, Ty::Comptime(_)) || self.ty_is_copy(t))
    }

    /// True if `.copy()` of a `ty` does no more than copy the bits. A `Copyable` that a person wrote may.
    pub(super) fn copies_bits(&self, ty: &Ty) -> bool {
        self.owns_nothing(ty) && !self.all_parts(ty).iter().any(|t| self.has_written_copy(t))
    }

    /// True if a person wrote the `Copyable` of `ty` itself.
    pub(super) fn has_written_copy(&self, ty: &Ty) -> bool {
        let key = self.lang_key(LangItem::Copyable);
        self.of_program(ty).is_some_and(|(owner, name, _)| {
            !self.declared_copies.get(&(*owner, name.clone())).is_some_and(|d| d.derives_copyable)
                && TargetKey::from_ty(ty, self).is_some_and(|tk| self.impls.has_trait(&key, &tk))
        })
    }

    /// Adds `@derive(Copy)` to the types in `ty` that lack it, if that makes `ty` be `Copy`.
    pub(super) fn derive_copy_fix(&self, mod_id: usize, ty: &Ty) -> Option<Fix> {
        if !self.owns_nothing(ty) || self.is_exclusive(ty) {
            return None;
        }
        let copyable = self.lang_key(LangItem::Copyable);
        let mut edits = Vec::new();
        let mut names = Vec::new();
        let mut all = self.all_parts(ty);
        let mut next = 0;
        while next < all.len() {
            let part = all[next].clone();
            next += 1;
            let Some((owner, name, args)) = self.of_program(&part).filter(|_| !self.is_stand_in(&part)) else {
                continue;
            };
            // The type arguments have to be `Copy` too, whether there is a value of them or not.
            for arg in args.iter().filter(|t| !matches!(t, Ty::Comptime(_))).flat_map(|t| self.all_parts(t)) {
                if !self.owns_nothing(&arg) {
                    return None;
                }
                if !all.contains(&arg) {
                    all.push(arg);
                }
            }
            let declared = self.declared_copies.get(&(*owner, name.clone()))?;
            if declared.is_copy {
                continue;
            }
            // A `Copyable` that a person wrote would be there twice.
            let has_own = !declared.derives_copyable
                && TargetKey::from_ty(&part, self).is_some_and(|tk| self.impls.has_trait(&copyable, &tk));
            if *owner != mod_id || has_own {
                return None;
            }
            if !names.contains(name) {
                let (span, text) = declared.place;
                edits.push(TextEdit { span, replacement: text.into(), label: format!("make `{name}` `Copy`") });
                names.push(name.clone());
            }
        }
        if edits.is_empty() {
            return None;
        }
        let label = format!("add `@derive(Copy)` to `{}`", names.join("` and `"));
        Some(Fix { label, applicability: Applicability::MachineApplicable, edits })
    }

    /// Lets the next use of a type that was made after so many others find its error again.
    fn forget_broken(&mut self, structs: usize, enums: usize) {
        self.struct_insts.retain(|_, id| *id < structs || !self.broken_structs.contains(id));
        self.enum_insts.retain(|_, id| *id < enums || !self.broken_enums.contains(id));
    }

    /// Fails if a type with `@derive(Copy)` has a part that is not `Copy`. A type parameter stands for a
    /// type that is.
    pub(super) fn check_derived_copy(&mut self, mod_id: usize, item: &Item) -> Result<(), SemaError> {
        let (name, generics, parts): (_, _, Vec<(String, &TypeExpr)>) = match &item.kind {
            ItemKind::Type(t) => (&t.name, &t.generics, t.fields.iter().map(|f| (format!("the field `{}`", f.name), &f.ty)).collect()),
            ItemKind::Enum(e) => {
                let parts = e.variants.iter().flat_map(|v| v.fields.iter().map(move |f| (format!("the variant `{}`", v.name), &f.ty)));
                (&e.name, &e.generics, parts.collect())
            }
            _ => return Ok(()),
        };
        if !self.declared_copies.get(&(mod_id, name.clone())).is_some_and(|d| d.is_copy) {
            return Ok(());
        }
        let fails = |message: String, hint: String, span: Span| {
            let mut e = err(message, span);
            (e.code, e.hint) = ("E0063", Some(hint));
            e
        };
        let drop_key = self.lang_key(LangItem::Drop);
        if self.impls.has_trait(&drop_key, &TargetKey::Named(mod_id, name.clone())) {
            return Err(fails(
                format!("`{name}` cannot be `Copy`: it implements `Drop`"),
                "each copy would be dropped; remove `Copy` from the `@derive`".into(),
                item.span,
            ));
        }
        let any = generics.iter().map(|g| {
            let value = if g.is_comptime { Ty::Comptime(Box::new(ComptimeVal::UInt { val: 1, ty: Ty::Usize })) } else { Ty::I64 };
            (g.name.clone(), value)
        });
        let any = any.collect();
        for (part, ty) in parts {
            let (structs, enums) = (self.structs.len(), self.enums.len());
            let Ok(found) = self.resolve_type(mod_id, ty, &any) else {
                // `i64` lacks a bound, or the type is wrong, which is found where it is used.
                self.forget_broken(structs, enums);
                if let TypeExprKind::Named { qualifier, name: of, .. } = &ty.kind
                    && let Ok(Some(ResolvedTypeTarget::Struct(owner, real) | ResolvedTypeTarget::Enum(owner, real))) =
                        self.resolve_type_target(mod_id, qualifier.as_deref(), of, ty.span)
                    && self.declared_copies.get(&(owner, real)).is_some_and(|d| !d.is_copy)
                {
                    return Err(fails(
                        format!("`{name}` cannot be `Copy`: {part} has the type `{of}`, which is not"),
                        format!("add `@derive(Copy)` to `{of}`, or remove `Copy` from the `@derive`"),
                        ty.span,
                    ));
                }
                continue;
            };
            if self.ty_is_copy(&found) && !self.is_exclusive(&found) {
                continue;
            }
            let shown = found.display(&self.structs, &self.enums);
            let fix = self.derive_copy_fix(mod_id, &found);
            let hint = match &fix {
                Some(fix) => format!("{}, or remove `Copy` from the `@derive`", fix.label),
                None => "remove `Copy` from the `@derive`; `@derive(Copyable)` gives the type a `.copy()`".into(),
            };
            let mut e = fails(format!("`{name}` cannot be `Copy`: {part} has the type `{shown}`, which is not"), hint, ty.span);
            e.fixes.extend(fix);
            return Err(e);
        }
        Ok(())
    }
}
