use std::collections::HashMap;

use ks_syntax::{Applicability, Fix, Module, Span};

use crate::hir::{BuiltinType, Ty};
use crate::std_index::{self, Decl, Kind};

use super::mono::MonoContext;
use super::{err, err_with_fix, SemaError};

pub const PRELUDE_MOD: usize = 0;

/// In front of a name in code that the compiler wrote: it is that of std, whatever the program
/// declares. A name in a source has no `.`.
pub(crate) const OF_STD: &str = "std.";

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

/// The module that `name`, written in `from_mod`, is looked up from, and the name. See `OF_STD`.
pub(super) fn side(from_mod: usize, name: &str) -> (usize, &str) {
    name.strip_prefix(OF_STD).map_or((from_mod, name), |name| (PRELUDE_MOD, name))
}

/// Where a new `use` line goes: in front of the first one, or at the start of the file.
pub(super) fn use_at(module: &Module) -> usize {
    let first = module.items.iter().find(|i| matches!(i.kind, ks_syntax::ItemKind::Use(_)));
    first.map_or(0, |i| i.span.start)
}

#[derive(Debug, Clone, Copy)]
pub(super) enum ImportedMod {
    /// A file of the program.
    Own(usize),
    /// `use std.net` -> `Std("net")`.
    Std(&'static str),
}

pub(super) struct ModScope {
    pub(super) name: String,
    /// Imported module alias -> the module (e.g. `use math` -> `"math" -> Own(2)`).
    pub(super) imported_mods: HashMap<String, ImportedMod>,
    /// Imported item alias -> `(owner_mod_id, item_name)` (e.g. `use math.add` -> `"add" -> (2, "add")`).
    pub(super) imported_items: HashMap<String, (usize, String)>,
    /// Where a new `use` line goes.
    pub(super) use_at: usize,
}

impl ModScope {
    pub(super) fn new(name: String) -> Self {
        Self {
            name,
            imported_mods: HashMap::new(),
            imported_items: HashMap::new(),
            use_at: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) enum ResolvedTypeTarget {
    Struct(usize, String),
    Enum(usize, String),
}

/// What `use std.x` and `use std.x.Name` name: the module, and the item.
pub(super) fn std_import(path: &[String], span: Span) -> Result<(&'static str, Option<&'static str>), SemaError> {
    let modules = || std_index::modules().iter().filter(|m| **m != std_index::CORE);
    let list = || modules().map(|m| format!("`std.{m}`")).collect::<Vec<_>>().join(", ");
    let wrong = |message: String, hint: String| {
        let mut e = err(message, span);
        e.code = "E0020";
        e.hint = Some(hint);
        e
    };
    // The name is somewhere else than the line says.
    let elsewhere = |message: String, name: &str| {
        let d = public(name)?;
        let line = format!("use {}", path_of(d));
        if d.module == std_index::CORE {
            return Some(wrong(format!("`{name}` is always there, without a `use` line"), "remove this line".into()));
        }
        let mut e = wrong(message, format!("write `{line}`"));
        e.fixes.push(Fix::single(format!("write `{line}`"), Applicability::MachineApplicable, span, line));
        Some(e)
    };
    let Some(name) = path.get(1) else {
        return Err(wrong("`use std` names no module".into(), format!("std has {}", list())));
    };
    let last = path.last().expect("it starts with `std`");
    if name == std_index::CORE {
        return Err(wrong("the names of `std.core` are always there".into(), "remove this line".into()));
    }
    let Some(module) = modules().find(|m| *m == name) else {
        let message = format!("std has no module `{name}`");
        return Err(elsewhere(message.clone(), last)
            .unwrap_or_else(|| wrong(message, format!("std has {}; everything else in it needs no `use`", list()))));
    };
    if path.len() == 2 {
        return Ok((module, None));
    }
    if let Some(d) = public(last).filter(|d| d.module == *module && path.len() == 3) {
        return Ok((module, Some(d.name)));
    }
    let message = format!("no item `{}` in module `std.{module}`", path[2..].join("."));
    Err(elsewhere(message.clone(), last).unwrap_or_else(|| wrong(message, names_in(module))))
}

/// The public item of std with this name. There are no two, whatever their kinds and modules.
fn public(name: &str) -> Option<&'static Decl> {
    const KINDS: [Kind; 6] = [Kind::Type, Kind::Fn, Kind::Enum, Kind::Trait, Kind::Const, Kind::ExternFn];
    KINDS.iter().find_map(|kind| std_index::find(*kind, name).filter(|d| d.is_pub))
}

/// What a `use` line needs for this name of std, like `std.sync.Mutex`; `None` for names that are always there.
pub fn std_path(name: &str) -> Option<String> {
    public(name).filter(|d| d.module != std_index::CORE).map(path_of)
}

/// Says which names a module of std has, for `ksc doc`.
pub fn std_module_names(module: &str) -> Option<String> {
    let is_module = module != std_index::CORE && std_index::modules().contains(&module);
    is_module.then(|| names_in(module))
}

fn path_of(d: &Decl) -> String {
    format!("std.{}.{}", d.module, d.name)
}

fn names_in(module: &str) -> String {
    let names = std_index::decls().iter().filter(|d| d.is_pub && d.module == module).map(|d| format!("`{}`", d.name));
    format!("`std.{module}` has {}", names.collect::<Vec<_>>().join(", "))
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

    /// The item of std that module `from_mod` means with `name`. It is an error if the module that has
    /// it is not in a `use` line, and the error says which line to write.
    fn std_decl(&self, from_mod: usize, kind: Kind, name: &str, span: Span) -> Result<Option<&'static Decl>, SemaError> {
        let Some(d) = std_index::find(kind, name).filter(|d| is_visible(from_mod, PRELUDE_MOD, d.is_pub)) else {
            return Ok(None);
        };
        if from_mod == PRELUDE_MOD || d.module == std_index::CORE {
            return Ok(Some(d));
        }
        if self.extern_fn_defs.contains_key(&(from_mod, name.to_string())) {
            return Ok(None);
        }
        Err(self.missing_use(from_mod, d, span))
    }

    fn missing_use(&self, from_mod: usize, d: &Decl, span: Span) -> SemaError {
        let line = format!("use {}", path_of(d));
        let scope = &self.mod_scopes[from_mod];
        let at = Span::new(scope.use_at, scope.use_at);
        let fix = Fix::single(format!("add `{line}`"), Applicability::MachineApplicable, at, format!("{line}\n"));
        let mut e = err_with_fix(format!("`{}` is in the module `std.{}`, and no `use` line of this file names it", d.name, d.module), span, fix);
        e.code = "E0020";
        let alias = scope.imported_mods.iter().find(|(_, m)| matches!(m, ImportedMod::Std(m) if *m == d.module));
        let or = alias.map_or(String::new(), |(alias, _)| format!(", or write `{alias}.{}`", d.name));
        e.hint = Some(format!("add the line `{line}` at the top of the file{or}"));
        e
    }

    /// The module that `alias.name` looks into. For one of std, `name` is a public item of it.
    pub(super) fn lookup_imported_mod(&self, from_mod: usize, alias: &str, name: &str, span: Span) -> Result<Option<usize>, SemaError> {
        let module = match self.mod_scopes[from_mod].imported_mods.get(alias) {
            None => return Ok(None),
            Some(ImportedMod::Own(m)) => return Ok(Some(*m)),
            Some(ImportedMod::Std(module)) => *module,
        };
        match public(name) {
            Some(d) if d.module == module => Ok(Some(PRELUDE_MOD)),
            found => {
                let mut e = err(format!("no item `{name}` in module `std.{module}`"), span);
                e.hint = Some(match found {
                    Some(d) if d.module == std_index::CORE => format!("`{name}` is always there: write it without `{alias}.`"),
                    Some(d) => format!("it is `{}`", path_of(d)),
                    None => names_in(module),
                });
                Err(e)
            }
        }
    }

    pub(super) fn is_imported_mod(&self, from_mod: usize, alias: &str) -> bool {
        self.mod_scopes[from_mod].imported_mods.contains_key(alias)
    }

    pub(super) fn resolve_type_target(
        &self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<Option<ResolvedTypeTarget>, SemaError> {
        if let Some(q) = qualifier {
            let Some(target_mod) = self.lookup_imported_mod(from_mod, q, name, span)? else {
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

        let (from_mod, name) = side(from_mod, name);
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

        // 3. The standard library
        if self.std_decl(from_mod, Kind::Type, name, span)?.is_some() {
            return Ok(Some(ResolvedTypeTarget::Struct(PRELUDE_MOD, name.to_string())));
        }
        if self.std_decl(from_mod, Kind::Enum, name, span)?.is_some() {
            return Ok(Some(ResolvedTypeTarget::Enum(PRELUDE_MOD, name.to_string())));
        }

        Ok(None)
    }

    /// True if the program declares a function that `name` means in `from_mod`, or if `from_mod` is std.
    pub(super) fn declares_fn(&self, from_mod: usize, name: &str) -> bool {
        let is_fn = |key: &(usize, String)| self.fn_defs.contains_key(key) || self.extern_fn_defs.contains_key(key);
        is_fn(&(from_mod, name.to_string()))
            || self.mod_scopes[from_mod].imported_items.get(name).is_some_and(|key| key.0 != PRELUDE_MOD && is_fn(key))
    }

    pub(super) fn resolve_fn_target(
        &self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<Option<(usize, String)>, SemaError> {
        if let Some(q) = qualifier {
            let Some(target_mod) = self.lookup_imported_mod(from_mod, q, name, span)? else {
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
        if self.std_decl(from_mod, Kind::Fn, name, span)?.is_some() {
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
            let Some(target_mod) = self.lookup_imported_mod(from_mod, q, name, span)? else {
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
        if !self.declares_fn(from_mod, name) && self.std_decl(from_mod, Kind::ExternFn, name, span)?.is_some() {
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
                .lookup_imported_mod(from_mod, q, name, span)?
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

        let (from_mod, name) = side(from_mod, name);
        if self.trait_defs.contains_key(&(from_mod, name.to_string())) {
            return Ok((from_mod, name.to_string()));
        }
        if let Some((owner_mod, orig_name)) = self.mod_scopes[from_mod].imported_items.get(name)
            && self.trait_defs.contains_key(&(*owner_mod, orig_name.clone()))
        {
            return Ok((*owner_mod, orig_name.clone()));
        }
        if self.std_decl(from_mod, Kind::Trait, name, span)?.is_some() {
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
