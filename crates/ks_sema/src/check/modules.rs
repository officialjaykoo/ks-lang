use std::collections::HashMap;

use ks_syntax::{Module, Span};

use crate::hir::{BuiltinType, Ty};

use super::mono::MonoContext;
use super::{err, SemaError};

pub const PRELUDE_MOD: usize = 0;

/// A parsed module with its canonical dotted name (e.g. `"main"`, `"math"`, `"util.vec"`).
pub struct SourceModule {
    pub name: String,
    pub ast: Module,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum TargetKey {
    Named(usize, String),
    Primitive(&'static str),
    Slice,
    SliceMut,
    /// With this number of parts.
    Tuple(usize),
    Array,
}

impl TargetKey {
    pub(super) fn from_ty(ty: &Ty, mono: &MonoContext<'_>) -> Option<Self> {
        if let Some(p) = ty.primitive_name() {
            return Some(TargetKey::Primitive(p));
        }
        match ty {
            Ty::Struct(id) => {
                let (m, n, _) = &mono.struct_origin[*id];
                Some(TargetKey::Named(*m, n.clone()))
            }
            Ty::Enum(id) => {
                let (m, n, _) = &mono.enum_origin[*id];
                Some(TargetKey::Named(*m, n.clone()))
            }
            Ty::Slice(_) => Some(TargetKey::Slice),
            Ty::SliceMut(_) => Some(TargetKey::SliceMut),
            Ty::Tuple(ts) => Some(TargetKey::Tuple(ts.len())),
            Ty::Array { .. } => Some(TargetKey::Array),
            _ => None,
        }
    }

    pub(super) fn display_name(&self) -> &str {
        match self {
            TargetKey::Named(_, n) => n,
            TargetKey::Primitive(p) => p,
            TargetKey::Slice => "Slice",
            TargetKey::SliceMut => "SliceMut",
            TargetKey::Tuple(_) => "tuple",
            TargetKey::Array => "Array",
        }
    }

    pub(super) fn is_foreign_to_package(&self) -> bool {
        match self {
            TargetKey::Named(m, _) => *m == PRELUDE_MOD,
            TargetKey::Primitive(_) | TargetKey::Slice | TargetKey::SliceMut | TargetKey::Tuple(_) | TargetKey::Array => true,
        }
    }
}

pub(super) struct ModScope {
    pub(super) name: String,
    /// Imported module alias -> `mod_id` (e.g. `use math` -> `"math" -> 2`).
    pub(super) imported_mods: HashMap<String, usize>,
    /// Imported item alias -> `(owner_mod_id, item_name)` (e.g. `use math.add` -> `"add" -> (2, "add")`).
    pub(super) imported_items: HashMap<String, (usize, String)>,
}

impl ModScope {
    pub(super) fn new(name: String) -> Self {
        Self {
            name,
            imported_mods: HashMap::new(),
            imported_items: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum ResolvedTypeTarget {
    Struct(usize, String),
    Enum(usize, String),
}

/// Whether code in `from_mod` may name an item of `owner_mod`. The standard library follows the same
/// rule as user modules.
pub(super) fn is_visible(from_mod: usize, owner_mod: usize, is_pub: bool) -> bool {
    is_pub || owner_mod == from_mod
}

impl<'a> MonoContext<'a> {
    pub(super) fn check_visibility(
        &self,
        from_mod: usize,
        owner_mod: usize,
        is_pub: bool,
        kind: &str,
        name: &str,
        span: Span,
    ) -> Result<(), SemaError> {
        if !is_visible(from_mod, owner_mod, is_pub) {
            let mod_name = &self.mod_scopes[owner_mod].name;
            return Err(err(
                format!("{kind} `{name}` in module `{mod_name}` is private"),
                span,
            ));
        }
        Ok(())
    }

    pub(super) fn lookup_imported_mod(&self, from_mod: usize, alias: &str) -> Option<usize> {
        self.mod_scopes[from_mod].imported_mods.get(alias).copied()
    }

    pub(super) fn resolve_type_target(
        &self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<Option<ResolvedTypeTarget>, SemaError> {
        if let Some(q) = qualifier {
            let Some(target_mod) = self.lookup_imported_mod(from_mod, q) else {
                return Ok(None);
            };
            if let Some(&(is_pub, _)) = self.type_defs.get(&(target_mod, name.to_string())) {
                self.check_visibility(from_mod, target_mod, is_pub, "type", name, span)?;
                return Ok(Some(ResolvedTypeTarget::Struct(target_mod, name.to_string())));
            }
            if let Some(&(is_pub, _)) = self.enum_defs.get(&(target_mod, name.to_string())) {
                self.check_visibility(from_mod, target_mod, is_pub, "enum", name, span)?;
                return Ok(Some(ResolvedTypeTarget::Enum(target_mod, name.to_string())));
            }
            let mod_name = &self.mod_scopes[target_mod].name;
            return Err(err(
                format!("no type `{name}` in module `{mod_name}`"),
                span,
            ));
        }

        // 1. Current module
        if self.type_defs.contains_key(&(from_mod, name.to_string())) {
            return Ok(Some(ResolvedTypeTarget::Struct(from_mod, name.to_string())));
        }
        if self.enum_defs.contains_key(&(from_mod, name.to_string())) {
            return Ok(Some(ResolvedTypeTarget::Enum(from_mod, name.to_string())));
        }

        // 2. Imported item (`use math.Point`)
        if let Some((owner_mod, orig_name)) = self.mod_scopes[from_mod].imported_items.get(name) {
            if self.type_defs.contains_key(&(*owner_mod, orig_name.clone())) {
                return Ok(Some(ResolvedTypeTarget::Struct(*owner_mod, orig_name.clone())));
            }
            if self.enum_defs.contains_key(&(*owner_mod, orig_name.clone())) {
                return Ok(Some(ResolvedTypeTarget::Enum(*owner_mod, orig_name.clone())));
            }
        }

        // 3. Prelude
        let visible = |is_pub: bool| is_visible(from_mod, PRELUDE_MOD, is_pub);
        if self.type_defs.get(&(PRELUDE_MOD, name.to_string())).is_some_and(|d| visible(d.0)) {
            return Ok(Some(ResolvedTypeTarget::Struct(PRELUDE_MOD, name.to_string())));
        }
        if self.enum_defs.get(&(PRELUDE_MOD, name.to_string())).is_some_and(|d| visible(d.0)) {
            return Ok(Some(ResolvedTypeTarget::Enum(PRELUDE_MOD, name.to_string())));
        }

        Ok(None)
    }

    pub(super) fn resolve_fn_target(
        &self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<Option<(usize, String)>, SemaError> {
        if let Some(q) = qualifier {
            let Some(target_mod) = self.lookup_imported_mod(from_mod, q) else {
                return Ok(None);
            };
            if let Some(&(is_pub, _, _)) = self.fn_defs.get(&(target_mod, name.to_string())) {
                self.check_visibility(from_mod, target_mod, is_pub, "function", name, span)?;
                return Ok(Some((target_mod, name.to_string())));
            }
            let mod_name = &self.mod_scopes[target_mod].name;
            return Err(err(
                format!("no function `{name}` in module `{mod_name}`"),
                span,
            ));
        }

        if self.fn_defs.contains_key(&(from_mod, name.to_string())) {
            return Ok(Some((from_mod, name.to_string())));
        }
        if let Some((owner_mod, orig_name)) = self.mod_scopes[from_mod].imported_items.get(name)
            && self.fn_defs.contains_key(&(*owner_mod, orig_name.clone()))
        {
            return Ok(Some((*owner_mod, orig_name.clone())));
        }
        if self
            .fn_defs
            .get(&(PRELUDE_MOD, name.to_string()))
            .is_some_and(|d| is_visible(from_mod, PRELUDE_MOD, d.0))
        {
            return Ok(Some((PRELUDE_MOD, name.to_string())));
        }
        Ok(None)
    }

    pub(super) fn resolve_extern_fn_target(
        &self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<Option<(usize, String)>, SemaError> {
        if let Some(q) = qualifier {
            let Some(target_mod) = self.lookup_imported_mod(from_mod, q) else {
                return Ok(None);
            };
            if let Some(&(is_pub, _)) = self.extern_fn_defs.get(&(target_mod, name.to_string())) {
                self.check_visibility(from_mod, target_mod, is_pub, "extern function", name, span)?;
                return Ok(Some((target_mod, name.to_string())));
            }
            return Ok(None);
        }
        if self.extern_fn_defs.contains_key(&(from_mod, name.to_string())) {
            return Ok(Some((from_mod, name.to_string())));
        }
        if let Some((owner_mod, orig_name)) = self.mod_scopes[from_mod].imported_items.get(name)
            && self.extern_fn_defs.contains_key(&(*owner_mod, orig_name.clone()))
        {
            return Ok(Some((*owner_mod, orig_name.clone())));
        }
        if self
            .extern_fn_defs
            .get(&(PRELUDE_MOD, name.to_string()))
            .is_some_and(|d| is_visible(from_mod, PRELUDE_MOD, d.0))
        {
            return Ok(Some((PRELUDE_MOD, name.to_string())));
        }
        Ok(None)
    }

    pub(super) fn resolve_trait_target(
        &self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<(usize, String), SemaError> {
        if let Some(q) = qualifier {
            let target_mod = self
                .lookup_imported_mod(from_mod, q)
                .ok_or_else(|| err(format!("unknown module `{q}`"), span))?;
            if let Some(&(is_pub, _)) = self.trait_defs.get(&(target_mod, name.to_string())) {
                self.check_visibility(from_mod, target_mod, is_pub, "trait", name, span)?;
                return Ok((target_mod, name.to_string()));
            }
            let mod_name = &self.mod_scopes[target_mod].name;
            return Err(err(
                format!("no trait `{name}` in module `{mod_name}`"),
                span,
            ));
        }

        if self.trait_defs.contains_key(&(from_mod, name.to_string())) {
            return Ok((from_mod, name.to_string()));
        }
        if let Some((owner_mod, orig_name)) = self.mod_scopes[from_mod].imported_items.get(name)
            && self.trait_defs.contains_key(&(*owner_mod, orig_name.clone()))
        {
            return Ok((*owner_mod, orig_name.clone()));
        }
        if self
            .trait_defs
            .get(&(PRELUDE_MOD, name.to_string()))
            .is_some_and(|d| is_visible(from_mod, PRELUDE_MOD, d.0))
        {
            return Ok((PRELUDE_MOD, name.to_string()));
        }
        Err(err(format!("unknown trait `{name}`"), span))
    }

    pub(super) fn resolve_target_key(
        &self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<TargetKey, SemaError> {
        if qualifier.is_none() {
            match BuiltinType::parse(name) {
                Some(BuiltinType::Slice) => return Ok(TargetKey::Slice),
                Some(BuiltinType::SliceMut) => return Ok(TargetKey::SliceMut),
                _ => {}
            }
            if let Some(p) = Ty::from_primitive_name(name).and_then(|t| t.primitive_name()) {
                return Ok(TargetKey::Primitive(p));
            }
        }
        if from_mod == PRELUDE_MOD {
            if name == "Array" {
                return Ok(TargetKey::Array);
            }
            // From `derive::tuple_impls`.
            if let Some(n) = name.strip_prefix('(').and_then(|n| n.strip_suffix(')')) {
                return Ok(TargetKey::Tuple(n.parse().expect("the number of parts")));
            }
        }
        match self.resolve_type_target(from_mod, qualifier, name, span)? {
            Some(ResolvedTypeTarget::Struct(m, n)) | Some(ResolvedTypeTarget::Enum(m, n)) => {
                Ok(TargetKey::Named(m, n))
            }
            None => Err(err(format!("unknown type `{name}`"), span)),
        }
    }
}
