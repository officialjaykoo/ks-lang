//! The tables of declarations: those of the program, and those of std behind them (see `std_index`).

use std::collections::{HashMap, HashSet};
use std::ops::Index;

use ks_syntax::{ImplDef, TraitDef};

use crate::std_index::{self, Kind};

use super::modules::{TargetKey, PRELUDE_MOD};

type Key = (usize, String);

/// The declarations of one kind, by module and name.
pub(super) struct Defs<'a, V> {
    own: HashMap<Key, V>,
    kind: Kind,
    /// Parses it if it is new.
    of_std: fn(&str) -> Option<&'a V>,
    /// For tests that put the files of another platform in front of those of this one.
    #[cfg(test)]
    std_is_last: bool,
}

impl<'a, V> Defs<'a, V> {
    pub(super) fn new(kind: Kind, of_std: fn(&str) -> Option<&'a V>) -> Self {
        Self {
            own: HashMap::new(),
            kind,
            of_std,
            #[cfg(test)]
            std_is_last: false,
        }
    }

    pub(super) fn get(&self, key: &Key) -> Option<&V> {
        #[cfg(test)]
        if self.std_is_last && let Some(own) = self.own.get(key) {
            return Some(own);
        }
        let std = if key.0 == PRELUDE_MOD { (self.of_std)(&key.1) } else { None };
        std.or_else(|| self.own.get(key))
    }

    pub(super) fn contains_key(&self, key: &Key) -> bool {
        key.0 == PRELUDE_MOD && std_index::find(self.kind, &key.1).is_some() || self.own.contains_key(key)
    }

    pub(super) fn insert(&mut self, key: Key, value: V) {
        self.own.insert(key, value);
    }

    pub(super) fn insert_first(&mut self, key: Key, value: V) {
        self.own.entry(key).or_insert(value);
    }

    #[cfg(test)]
    pub(super) fn std_comes_last(&mut self) {
        self.std_is_last = true;
    }

    /// Those of the program.
    pub(super) fn own(&self) -> impl Iterator<Item = (&Key, &V)> {
        self.own.iter()
    }
}

impl<V> Index<&Key> for Defs<'_, V> {
    type Output = V;

    fn index(&self, key: &Key) -> &V {
        self.get(key).unwrap_or_else(|| panic!("no declaration of `{}`", key.1))
    }
}

/// The module of an `impl` block, and the block.
pub(super) type ImplIn<'a> = (usize, &'a ImplDef);

/// The `impl` blocks, by type.
#[derive(Default)]
pub(super) struct Impls<'a> {
    /// `impl Type`
    inherent: HashMap<TargetKey, Vec<ImplIn<'a>>>,
    /// `impl Trait for Type`
    of_traits: HashMap<TargetKey, Vec<(Key, ImplIn<'a>)>>,
    /// The methods of the program: those of its `impl Type` blocks and of its traits.
    program_names: HashSet<&'a str>,
}

/// The name that the index of std has for a type.
fn std_name(target: &TargetKey) -> Option<&str> {
    match target {
        TargetKey::Named(PRELUDE_MOD, name) => Some(name),
        TargetKey::Named(..) | TargetKey::Tuple(_) => None,
        TargetKey::Primitive(_) | TargetKey::Slice | TargetKey::SliceMut | TargetKey::Array => Some(target.display_name()),
    }
}

fn std_impls(target: &TargetKey) -> &'static [std_index::Impl] {
    std_name(target).map_or(&[], std_index::impls)
}

impl<'a> Impls<'a> {
    pub(super) fn add_inherent(&mut self, target: TargetKey, block: ImplIn<'a>) {
        if block.0 != PRELUDE_MOD {
            self.program_names.extend(block.1.methods.iter().map(|m| m.def.name.as_str()));
        }
        self.inherent.entry(target).or_default().push(block);
    }

    pub(super) fn add_program_trait(&mut self, def: &'a TraitDef) {
        self.program_names.extend(def.methods.iter().map(|m| m.name.as_str()));
    }

    /// False if the program declares no method of this name, for any type.
    pub(super) fn program_has(&self, method: &str) -> bool {
        self.program_names.contains(method)
    }

    pub(super) fn add_of_trait(&mut self, of: Key, target: TargetKey, block: ImplIn<'a>) {
        let known = self.of_traits.entry(target).or_default();
        match known.iter_mut().find(|(k, _)| *k == of) {
            Some(old) => old.1 = block,
            None => known.push((of, block)),
        }
    }

    /// The `impl Type` blocks with this method, those of std first. See `MonoContext::inherent_method`
    /// for the one that a call means.
    pub(super) fn with_method(&self, target: &TargetKey, method: &str) -> Vec<ImplIn<'a>> {
        let std = std_impls(target).iter().filter(|i| i.of.is_none() && i.methods.iter().any(|m| m.name == method));
        let own = self.inherent.get(target).into_iter().flatten().filter(|(_, i)| i.methods.iter().any(|m| m.def.name == method));
        std.map(|i| *i.def()).chain(own.copied()).collect()
    }

    /// Name, `pub` and `self` of each method in the `impl Type` blocks, with the module of the block.
    pub(super) fn methods(&self, target: &TargetKey) -> Vec<(usize, &str, bool, bool)> {
        let std = std_impls(target).iter().filter(|i| i.of.is_none()).flat_map(|i| i.methods);
        let own = self.inherent.get(target).into_iter().flatten().flat_map(|(module, i)| i.methods.iter().map(|m| (*module, m)));
        std.map(|m| (PRELUDE_MOD, m.name, m.is_pub, m.on_value))
            .chain(own.map(|(module, m)| (module, m.def.name.as_str(), m.is_pub, m.def.params.first().is_some_and(|p| p.is_self))))
            .collect()
    }

    fn own_of(&self, target: &TargetKey) -> &[(Key, ImplIn<'a>)] {
        self.of_traits.get(target).map_or(&[], Vec::as_slice)
    }

    /// The `impl` of a trait for a type.
    pub(super) fn of_trait(&self, of: &Key, target: &TargetKey) -> Option<ImplIn<'a>> {
        if of.0 == PRELUDE_MOD {
            let found = match target {
                TargetKey::Tuple(parts) => std_index::tuple_impl_of(*parts, &of.1),
                _ => std_impls(target).iter().find(|i| i.of == Some(&of.1)).map(|i| i.def()),
            };
            if let Some(found) = found {
                return Some(*found);
            }
        }
        self.own_of(target).iter().find(|(k, _)| k == of).map(|(_, block)| *block)
    }

    pub(super) fn has_trait(&self, of: &Key, target: &TargetKey) -> bool {
        let in_std = || match target {
            TargetKey::Tuple(parts) => std_index::tuple_traits(*parts).contains(&of.1.as_str()),
            _ => std_impls(target).iter().any(|i| i.of == Some(&of.1)),
        };
        of.0 == PRELUDE_MOD && in_std() || self.own_of(target).iter().any(|(k, _)| k == of)
    }

    /// The traits with an `impl` for the type.
    pub(super) fn traits_of(&self, target: &TargetKey) -> Vec<Key> {
        let in_tuples = if let TargetKey::Tuple(parts) = target { std_index::tuple_traits(*parts) } else { &[] };
        let std = std_impls(target).iter().filter_map(|i| i.of).chain(in_tuples.iter().copied());
        std.map(|of| (PRELUDE_MOD, of.to_string())).chain(self.own_of(target).iter().map(|(of, _)| of.clone())).collect()
    }

    /// The `impl Trait for Type` blocks of the program.
    pub(super) fn own_of_traits(&self) -> impl Iterator<Item = (&Key, ImplIn<'a>)> {
        self.of_traits.values().flatten().map(|(of, block)| (of, *block))
    }
}
