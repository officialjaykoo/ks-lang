// What a name means in a module: a type, a trait, a function or a constant that is declared there, brought in or of std.

use base.names
use check.decls
use check.decls.STD
use check.decls.Target
use check.head_errors.ErrorKind
use check.heads.Fail
use check.heads.Heads
use check.heads.is_known
use check.heads.is_type
use check.heads.Place
use check.heads.Sources
use check.heads.State
use check.types
use parse.tree.NodeKind
use parse.tree.NONE

impl Heads {
    // Fails if the constant is wrong, or if its value is not known.
    pub fn find_constant(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        var found = NONE
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NONE { return Ok(NONE) }
            found = self.decls.item(module, name)
            if found == NONE || self.decls.rows[checked found.to_usize()].kind != NodeKind.ComptimeLet || !self.has_value(found) { return Ok(NONE) }
            if !self.is_visible(at, found) { return self.fail(s, at, ErrorKind.Private, id, name, found, types.ERROR) }
            return Ok(found)
        }
        found = self.decls.item(at.module, name)
        if found == NONE {
            match self.decls.used(at.module, name) {
                Target.Row(row) => { found = row }
                _ => {}
            }
        }
        if found != NONE && self.decls.rows[checked found.to_usize()].kind == NodeKind.ComptimeLet { Ok(found) } else { Ok(NONE) }
    }

    // Whether a constant is there: one of std always is, and nobody can name another one before its turn.
    fn has_value(self, row: u32) -> bool {
        if self.decls.module(self.decls.rows[checked row.to_usize()]) == STD || !self.early.is_ready { return true }
        let state = self.state(row)
        state != State.New && state != State.Running && state != State.Wrong
    }

    pub fn is_visible(self, at: Place, row: u32) -> bool {
        let r = self.decls.rows[checked row.to_usize()]
        r.flags & decls.PUB != 0 || self.decls.module(r) == at.module
    }

    // The module that `alias.name` looks into, or `NONE`.
    fn module_of(inout self, s: Sources, at: Place, id: u32, name: u32, alias: u32) -> Result[u32, Fail] {
        match self.decls.used(at.module, alias) {
            Target.Module(module) => Ok(module),
            Target.StdModule(module) => {
                let item = self.decls.std_item(name)
                if item != NONE && self.decls.std_name(item) == module { return Ok(STD) }
                self.fail(s, at, ErrorKind.NoStdItem, id, name, module, types.ERROR)
            }
            _ => Ok(NONE),
        }
    }

    // The type or trait that a name means in a module: declared there, brought in, or of std. `false` if the file needs a
    // `use` line for it.
    pub fn look_up(self, module: u32, name: u32, is_trait: bool) -> (u32, bool) {
        let own = self.decls.item(module, name)
        if own != NONE && self.is_a(own, is_trait) { return (own, true) }
        match self.decls.used(module, name) {
            Target.Row(row) => { if self.is_a(row, is_trait) { return (row, true) } }
            _ => {}
        }
        let found = if module == STD { NONE } else { self.decls.std_item(name) }
        if found == NONE || !self.is_a(found, is_trait) { return (NONE, true) }
        if self.decls.std_name(found) == names.CORE { return (found, true) }
        let is_c = own != NONE && self.decls.rows[checked own.to_usize()].kind == NodeKind.ExternFn
        if is_c { (NONE, true) } else { (found, false) }
    }

    fn is_a(self, row: u32, is_trait: bool) -> bool {
        let kind = self.decls.rows[checked row.to_usize()].kind
        if is_trait { kind == NodeKind.Trait } else { is_type(kind) }
    }

    pub fn find_type(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        self.find(s, at, id, name, qualifier, false)
    }

    pub fn find_trait(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        self.find(s, at, id, name, qualifier, true)
    }

    fn find(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32, is_trait: bool) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NONE {
                if is_trait { return self.fail(s, at, ErrorKind.UnknownModule, id, qualifier, NONE, types.ERROR) }
                // The text has both names.
                if self.decls.is_broken(qualifier) { return Err(Fail.Reported) }
                return self.fail(s, at, ErrorKind.UnknownType, id, name, qualifier, types.ERROR)
            }
            let found = self.decls.item(module, name)
            if found == NONE || !self.is_a(found, is_trait) {
                return self.fail(s, at, if is_trait { ErrorKind.NoTraitIn } else { ErrorKind.NoTypeIn }, id, name, module, types.ERROR)
            }
            return if self.is_visible(at, found) { Ok(found) } else { self.fail(s, at, ErrorKind.Private, id, name, found, types.ERROR) }
        }
        let (found, is_known) = self.look_up(at.module, name, is_trait)
        if !is_known { return self.fail(s, at, ErrorKind.MissingUse, id, name, found, types.ERROR) }
        if found != NONE { return Ok(found) }
        self.fail(s, at, if is_trait { ErrorKind.UnknownTrait } else { ErrorKind.UnknownType }, id, name, names.NO_NAME, types.ERROR)
    }

    // The type that a name in an expression means, or `NONE`: it can mean something else then.
    pub fn find_type_or_none(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME {
            return if self.module_of(s, at, id, name, qualifier)? == NONE { Ok(NONE) } else { self.find_type(s, at, id, name, qualifier) }
        }
        let (found, is_known) = self.look_up(at.module, name, false)
        if is_known { Ok(found) } else { self.fail(s, at, ErrorKind.MissingUse, id, name, found, types.ERROR) }
    }

    fn is_fn(self, row: u32) -> bool {
        row != NONE && (self.decls.rows[checked row.to_usize()].kind == NodeKind.Fn || self.decls.rows[checked row.to_usize()].kind == NodeKind.ExternFn)
    }

    // The function that the program declares and that a name means in a module, or `NONE`.
    pub fn own_fn(self, module: u32, name: u32) -> u32 {
        let own = self.decls.fn_item(module, name)
        if own != NONE { return own }
        match self.decls.used(module, name) {
            Target.Row(row) => if self.is_fn(row) { row } else { NONE },
            _ => NONE,
        }
    }

    // The function that a name in an expression means, or `NONE`.
    pub fn find_fn(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NONE { return Ok(NONE) }
            let found = self.decls.fn_item(module, name)
            if found == NONE { return self.fail(s, at, ErrorKind.NoFnIn, id, name, module, types.ERROR) }
            return if self.is_visible(at, found) { Ok(found) } else { self.fail(s, at, ErrorKind.Private, id, name, found, types.ERROR) }
        }
        let own = self.own_fn(at.module, name)
        if own != NONE || at.module == STD { return Ok(own) }
        let found = self.decls.std_item(name)
        if !self.is_fn(found) { return Ok(NONE) }
        if self.decls.std_name(found) == names.CORE { return Ok(found) }
        self.fail(s, at, ErrorKind.MissingUse, id, name, found, types.ERROR)
    }

    // The row of the type that an impl names. Its message has no module.
    pub fn find_target(inout self, s: Sources, at: Place, name: u32, qualifier: u32) -> Result[u32, Fail] {
        if qualifier != names.NO_NAME && self.module_of(s, at, NONE, name, qualifier)? == NONE {
            return self.fail(s, at, ErrorKind.UnknownType, NONE, name, names.NO_NAME, types.ERROR)
        }
        self.find_type(s, at, NONE, name, qualifier)
    }
}
