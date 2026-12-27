// What the attributes of a declaration say.

use base.names
use check.decls
use check.decls.STD
use check.heads.Heads
use check.heads.is_known
use check.heads.is_type
use check.heads.Sources
use check.heads.Spot
use parse.files.File
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

impl Heads {
    // Whether a row was not wrong before its types, and has only attributes whose checks could not fail before them.
    pub fn is_whole(self, s: Sources, id: u32) -> bool {
        self.decls.rows[checked id.to_usize()].flags & decls.WRONG == 0 && self.has_known_attributes(s, id)
    }

    pub fn has_known_attributes(self, s: Sources, id: u32) -> bool {
        let row = self.decls.rows[checked id.to_usize()]
        if self.decls.module(row) == STD { return true }
        let which = row.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let root = s.file(which).tree.node(part, part.node_count - 1)
        if root.kind != NodeKind.Item { return true }
        for a in 0..s.file(which).tree.number(part, root.b + 1) {
            let attr = s.file(which).tree.node(part, s.file(which).tree.number(part, root.b + 2 + a))
            let args = s.file(which).tree.number(part, attr.b)
            let is_known = if attr.a == names.DERIVE {
                var all_known = is_type(row.kind)
                for k in 0..args {
                    let trait_name = argument(s.file(which), part, attr, k)
                    if trait_name < names.EQ || trait_name > names.COPY { all_known = false }
                }
                all_known
            } else if attr.a == names.SOA {
                // Without a field it is wrong.
                args == 0 && row.kind == NodeKind.Type && s.file(which).tree.inside(part, s.file(which).tree.declaration(part)).1 > 0
            } else {
                (attr.a == names.TEST || attr.a == names.COLD) && args == 0 && row.kind == NodeKind.Fn
            }
            if !is_known { return false }
        }
        true
    }

    pub fn has_attribute(self, s: Sources, id: u32, name: u32) -> bool {
        let at = self.spot(s, id)
        let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
        if root.kind != NodeKind.Item { return false }
        for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
            if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, root.b + 2 + a)).a == name { return true }
        }
        false
    }

    // What `@lang` says of a type of std: its name for the compiler, and whether it is second-class.
    pub fn lang(self, s: Sources, row: u32) -> (u32, bool) {
        let (at, attr) = self.lang_attribute(s, row)
        if attr == NONE { return (names.NO_NAME, false) }
        let node = s.file(at.which).tree.node(at.part, attr)
        (argument(s.file(at.which), at.part, node, 0), self.has_flag(s, row, names.SECOND_CLASS))
    }

    // The name of a trait of std, which is one that a type can derive or not. `NO_NAME` for those of the program.
    pub fn std_trait(self, row: u32) -> u32 {
        let of = self.decls.rows[checked row.to_usize()]
        if self.decls.module(of) == STD { of.name } else { names.NO_NAME }
    }

    pub fn has_flag(self, s: Sources, row: u32, name: u32) -> bool {
        let (at, attr) = self.lang_attribute(s, row)
        if attr == NONE { return false }
        let node = s.file(at.which).tree.node(at.part, attr)
        for k in 1..s.file(at.which).tree.number(at.part, node.b) { if argument(s.file(at.which), at.part, node, k) == name { return true } }
        false
    }

    fn lang_attribute(self, s: Sources, row: u32) -> (Spot, u32) {
        let at = self.spot(s, row)
        if self.decls.module(self.decls.rows[checked row.to_usize()]) != STD { return (at, NONE) }
        let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
        if root.kind != NodeKind.Item { return (at, NONE) }
        for a in 0..s.file(at.which).tree.number(at.part, root.b + 1) {
            let id = s.file(at.which).tree.number(at.part, root.b + 2 + a)
            if s.file(at.which).tree.node(at.part, id).a == names.LANG { return (at, id) }
        }
        (at, NONE)
    }

    // Whether a type has a trait in its `@derive`.
    pub fn derives(self, s: Sources, id: u32, name: u32) -> bool {
        let which = self.decls.rows[checked id.to_usize()].file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let root = s.file(which).tree.node(part, part.node_count - 1)
        for a in 0..s.file(which).tree.number(part, root.b + 1) {
            let attr = s.file(which).tree.node(part, s.file(which).tree.number(part, root.b + 2 + a))
            if attr.a != names.DERIVE { continue }
            for k in 0..s.file(which).tree.number(part, attr.b) { if argument(s.file(which), part, attr, k) == name { return true } }
        }
        false
    }
}

// The name that is argument `k` of an attribute, or no name.
pub fn argument(file: File, part: Part, attr: Node, k: u32) -> u32 {
    if k >= file.tree.number(part, attr.b) { return names.NO_NAME }
    let token = part.token + file.tree.number(part, attr.b + 2 + k)
    file.tokens.list[checked token.to_usize()].value
}
