// What the functions of a program are called in the text for people, and the fields in that for debuggers.

use base.ids.NO_ROW
use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.c_abi
use code.whole.Whole
use mir.lower_program.InnerKind
use parse.tree.NONE

impl Whole {
    // The name of a field of a type, tuple or closure.
    pub fn field_name(self, ty: u32, number: usize) -> String {
        let of = self.item(ty)
        if of.kind != Kind.Declared { return f"_{number}".to_string() }
        let at = self.p.checked_program.heads.spot(self.s, of.row())
        let (from, count) = self.s.file(at.which).tree.inside(at.part, at.decl)
        if number >= count.to_usize() { return f"_{number}".to_string() }
        self.all.name(self.s.file(at.which).tree.node(at.part, self.s.file(at.which).tree.number(at.part, from + number.wrapping_to_u32())).a).to_string()
    }

    // The type and the name of a function, and what it is called with, as in `List__push__i64`.
    pub fn shown_name(self, unit: u32) -> String {
        let u = self.unit(unit)
        var name = String.new()
        var list = List[u32].new()
        if u.body == NONE {
            name.push_str("__drop")
            list.push(u.item)
        } else if u.inner != NONE {
            name.push_str(match self.p.inner(u.inner).kind {
                InnerKind.Closure => "__closure",
                InnerKind.Kernel => "__ks_par_chunk",
                InnerKind.Join => "__ks_par_join",
            })
        } else {
            let row = self.head(unit).row
            let owner = self.p.checked_program.heads.decls.rows[checked row].owner
            if owner != NO_ROW && !self.p.checked_program.heads.of(owner).is_empty() {
                let of = self.p.checked_program.heads.of(owner)[checked 0]
                let item = self.p.checked_program.heads.pool.item(of)
                push_word(if item.kind == Kind.Declared { self.all.name(self.p.checked_program.heads.decls.rows[checked item.row()].name) } else { "" }, &name)
                if item.kind != Kind.Declared { push_shown(self, of, &name) }
                name.push_str("__")
            }
            name.push_str(self.all.name(self.p.checked_program.heads.decls.rows[checked row].name))
            for ty in self.p.checked_program.heads.pool.list(self.p.checked_program.heads.pool.item(u.item)) { list.push(ty) }
        }
        for ty in list {
            name.push_str("__")
            push_shown(self, ty, &name)
        }
        if self.head(unit).is_export {
            let row = self.head(unit).row
            let outside = self.name_in(row, names.EXPORT)
            if name == outside && c_abi.needs_wrapper(self, self.p.checked_program.heads.of(row)) {
                name.push_str(".__ks")
            }
        }
        name
    }
}

fn push_shown(w: Whole, ty: u32, inout name: String) {
    var shown = String.new()
    w.p.checked_program.heads.push_type(ty, NO_ROW, w.s, w.all, &shown)
    push_word(shown.as_str(), &name)
}

// A name in the text of LLVM has only letters, digits, `_`, `.` and `$`.
fn push_word(shown: Str, inout name: String) {
    var is_first = true
    for c in shown.chars() {
        let is_part = c == '_' || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || (c >= '0' && c <= '9')
        if is_part { name.push(c) } else if !is_first { name.push('_') }
        is_first = !is_part
    }
}
