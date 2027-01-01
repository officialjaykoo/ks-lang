// What a name means in a module: a type, a trait, a function or a constant that is declared there, brought in or of std.

use base.ids.ModuleId
use base.ids.NO_MODULE
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.decl.decls
use check.decl.decls.STD
use check.decl.decls.Target
use check.decl.head_errors.ErrorKind
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.is_known
use check.decl.heads.is_type
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.State
use check.ty.check_types
use parse.tree.NodeKind
use parse.tree.NONE

impl Heads {
    // The constant that a name means, or `NO_ROW`.
    pub fn find_constant(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[RowId, Fail] {
        var found = NO_ROW
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NO_MODULE { return Ok(NO_ROW) }
            found = self.decls.item(module, name)
            if found == NO_ROW || self.decls.rows[checked found].kind != NodeKind.ComptimeLet { return Ok(NO_ROW) }
            if !self.is_visible(at, found) { return self.fail_row(s, at, ErrorKind.Private, id, name, found.n, check_types.ERROR) }
            return Ok(found)
        }
        found = self.decls.item(at.module, name)
        if found == NO_ROW {
            match self.decls.used(at.module, name) {
                Target.Row(row) => { found = row }
                _ => {}
            }
        }
        if found != NO_ROW && self.decls.rows[checked found].kind == NodeKind.ComptimeLet { Ok(found) } else { Ok(NO_ROW) }
    }

    // The `extern "C" let` global that a name means, or `NO_ROW`.
    pub fn find_extern_global(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[RowId, Fail] {
        var found = NO_ROW
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NO_MODULE { return Ok(NO_ROW) }
            found = self.decls.item(module, name)
            if found == NO_ROW || self.decls.rows[checked found].kind != NodeKind.ExternLet { return Ok(NO_ROW) }
            if !self.is_visible(at, found) { return self.fail_row(s, at, ErrorKind.Private, id, name, found.n, check_types.ERROR) }
            return Ok(found)
        }
        found = self.decls.item(at.module, name)
        if found == NO_ROW {
            match self.decls.used(at.module, name) {
                Target.Row(row) => { found = row }
                _ => {}
            }
        }
        if found != NO_ROW && self.decls.rows[checked found].kind == NodeKind.ExternLet { Ok(found) } else { Ok(NO_ROW) }
    }

    pub fn is_visible(self, at: Place, row: RowId) -> bool {
        let r = self.decls.rows[checked row]
        r.flags & decls.PUB != 0 || self.decls.module(r) == at.module
    }

    // The module that `alias.name` looks into, or `NO_MODULE`.
    fn module_of(inout self, s: Sources, at: Place, id: u32, name: u32, alias: u32) -> Result[ModuleId, Fail] {
        match self.decls.used(at.module, alias) {
            Target.Module(module) => Ok(module),
            Target.StdModule(module) => {
                let item = self.decls.std_item(name)
                if item != NO_ROW && self.decls.std_name(item) == module { return Ok(STD) }
                let _ = self.fail(s, at, ErrorKind.NoStdItem, id, name, module, check_types.ERROR)?
                Ok(NO_MODULE)
            }
            _ => Ok(NO_MODULE),
        }
    }

    // The type or trait that a name means in a module: declared there, brought in, or of std. `false` if the file needs a
    // `use` line for it.
    pub fn look_up(self, module: ModuleId, name: u32, is_trait: bool) -> (RowId, bool) {
        let own = self.decls.item(module, name)
        if own != NO_ROW && self.is_a(own, is_trait) { return (own, true) }
        match self.decls.used(module, name) {
            Target.Row(row) => { if self.is_a(row, is_trait) { return (row, true) } }
            _ => {}
        }
        let found = if module == STD { NO_ROW } else { self.decls.std_item(name) }
        if found == NO_ROW || !self.is_a(found, is_trait) { return (NO_ROW, true) }
        if self.decls.std_name(found) == names.CORE { return (found, true) }
        let is_c = own != NO_ROW && self.decls.rows[checked own].kind == NodeKind.ExternFn
        if is_c { (NO_ROW, true) } else { (found, false) }
    }

    fn is_a(self, row: RowId, is_trait: bool) -> bool {
        let kind = self.decls.rows[checked row].kind
        if is_trait { kind == NodeKind.Trait } else { is_type(kind) }
    }

    pub fn find_type(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[RowId, Fail] {
        self.find(s, at, id, name, qualifier, false)
    }

    pub fn find_trait(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[RowId, Fail] {
        self.find(s, at, id, name, qualifier, true)
    }

    fn find(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32, is_trait: bool) -> Result[RowId, Fail] {
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NO_MODULE {
                if is_trait { return self.fail_row(s, at, ErrorKind.UnknownModule, id, qualifier, NONE, check_types.ERROR) }
                // The text has both names.
                if self.decls.is_broken(qualifier) { return Err(Fail.Reported) }
                return self.fail_row(s, at, ErrorKind.UnknownType, id, name, qualifier, check_types.ERROR)
            }
            let found = self.decls.item(module, name)
            if found == NO_ROW || !self.is_a(found, is_trait) {
                return self.fail_row(s, at, if is_trait { ErrorKind.NoTraitIn } else { ErrorKind.NoTypeIn }, id, name, module.n, check_types.ERROR)
            }
            return if self.is_visible(at, found) { Ok(found) } else { self.fail_row(s, at, ErrorKind.Private, id, name, found.n, check_types.ERROR) }
        }
        let (found, is_known) = self.look_up(at.module, name, is_trait)
        if !is_known { return self.fail_row(s, at, ErrorKind.MissingUse, id, name, found.n, check_types.ERROR) }
        if found != NO_ROW { return Ok(found) }
        self.fail_row(s, at, if is_trait { ErrorKind.UnknownTrait } else { ErrorKind.UnknownType }, id, name, names.NO_NAME, check_types.ERROR)
    }

    // The type that a name in an expression means, or `NO_ROW`: it can mean something else then.
    pub fn find_type_or_none(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[RowId, Fail] {
        if qualifier != names.NO_NAME {
            return if self.module_of(s, at, id, name, qualifier)? == NO_MODULE { Ok(NO_ROW) } else { self.find_type(s, at, id, name, qualifier) }
        }
        let (found, is_known) = self.look_up(at.module, name, false)
        if is_known { Ok(found) } else { self.fail_row(s, at, ErrorKind.MissingUse, id, name, found.n, check_types.ERROR) }
    }

    fn is_fn(self, row: RowId) -> bool {
        row != NO_ROW && (self.decls.rows[checked row].kind == NodeKind.Fn || self.decls.rows[checked row].kind == NodeKind.ExternFn)
    }

    // The function that the program declares and that a name means in a module, or `NO_ROW`.
    pub fn own_fn(self, module: ModuleId, name: u32) -> RowId {
        let own = self.decls.fn_item(module, name)
        if own != NO_ROW { return own }
        match self.decls.used(module, name) {
            Target.Row(row) => if self.is_fn(row) { row } else { NO_ROW },
            _ => NO_ROW,
        }
    }

    // The function that a name in an expression means, or `NO_ROW`.
    pub fn find_fn(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32) -> Result[RowId, Fail] {
        if qualifier != names.NO_NAME {
            let module = self.module_of(s, at, id, name, qualifier)?
            if module == NO_MODULE { return Ok(NO_ROW) }
            let found = self.decls.fn_item(module, name)
            if found == NO_ROW { return self.fail_row(s, at, ErrorKind.NoFnIn, id, name, module.n, check_types.ERROR) }
            return if self.is_visible(at, found) { Ok(found) } else { self.fail_row(s, at, ErrorKind.Private, id, name, found.n, check_types.ERROR) }
        }
        let own = self.own_fn(at.module, name)
        if own != NO_ROW || at.module == STD { return Ok(own) }
        let found = self.decls.std_item(name)
        if !self.is_fn(found) { return Ok(NO_ROW) }
        if self.decls.std_name(found) == names.CORE { return Ok(found) }
        self.fail_row(s, at, ErrorKind.MissingUse, id, name, found.n, check_types.ERROR)
    }

    // The row of the type that an impl names. Its message has no module.
    pub fn find_target(inout self, s: Sources, at: Place, name: u32, qualifier: u32) -> Result[RowId, Fail] {
        if qualifier != names.NO_NAME && self.module_of(s, at, NONE, name, qualifier)? == NO_MODULE {
            return self.fail_row(s, at, ErrorKind.UnknownType, NONE, name, names.NO_NAME, check_types.ERROR)
        }
        self.find_type(s, at, NONE, name, qualifier)
    }
}
