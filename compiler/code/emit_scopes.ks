// What LLVM is told about the lists of parameters that stay apart: see `mir/alias.ks`. Each one is a scope of `alias.scope`, and a read or a write of
// its elements says that it is none of the others. Where a list starts and how long it is changes by no write to these elements.
//
//     self.find_scopes(whole)                       // at the start of a unit
//     self.mark_place(whole, place)                 // the next load or store is of this place
//     self.mark_header(whole, list)                 // or of the pointer or the length in a list of this type

use check.ty.check_types.Kind
use code.whole.Whole
use code.writer
use code.writer.Writer
use mir.alias
use mir.mir_types.Path
use mir.mir_types.Step
use mir.mir_types
use mir.known
use mir.summaries
use parse.tree.NONE

pub type Scope {
    local: u32,
    // `NONE` for the parameter itself.
    field: u32,
    // The array of this field of the elements, in a list with columns.
    column: u32,
    ty: u32,
    node: u32,
    // What a load or a store of its elements says.
    words: String,
}

// The same for the header of a list of this type.
pub type Header {
    ty: u32,
    words: String,
}

impl Writer {
    pub fn find_scopes(inout self, w: Whole) {
        self.scopes.clear()
        self.headers.clear()
        let ends = w.middle.facts.apart_ends[..]
        let at = self.unit.to_usize()
        let first = if at == 0 { 0u32 } else { ends[checked at - 1] }
        if first == ends[checked at] { return }
        let domain = self.text.own_node("")
        for i in first..ends[checked at] {
            let of = w.middle.facts.apart[checked i.to_usize()]
            let count = if of.field == NONE { alias.columns(w.p, of.ty).wrapping_to_u32() } else { 1 }
            let has_columns = of.field == NONE && w.p.has(of.ty, known.HAS_COLUMNS)
            for column in 0..count {
                let node = self.text.own_node(f", !{domain}".to_string().as_str())
                self.scopes.push(Scope(local: of.param + 1, field: of.field, column: if has_columns { column } else { NONE }, ty: of.ty, node: node, words: String.new()))
            }
        }
        for i in 0..self.scopes.len() {
            let own = self.text.node(f"!{self.scopes[checked i].node}".to_string().as_str())
            let others = self.nodes(fn(k) => k != i)
            self.scopes[checked i].words = f", !alias.scope !{own}, !noalias !{others}".to_string()
        }
    }

    // The number of the list of some scopes.
    fn nodes(inout self, takes: fn(usize) -> bool) -> u32 {
        var inside = String.new()
        for (k, scope) in self.scopes.iter().enumerate() {
            if !takes(k) { continue }
            if !inside.is_empty() { inside.push_str(", ") }
            inside.write_format(f"!{scope.node}")
        }
        self.text.node(inside.as_str())
    }

    pub fn mark_place(inout self, w: Whole, place: u32) {
        if self.scopes.is_empty() { return }
        let of = self.place(w, place)
        self.mark_path(w, of.local, of.path, false)
    }

    // With `inside`, for the elements of the list in the place.
    pub fn mark_elements(inout self, w: Whole, place: u32) {
        if self.scopes.is_empty() { return }
        let of = self.place(w, place)
        self.mark_path(w, of.local, of.path, true)
    }

    fn mark_path(inout self, w: Whole, local: u32, path: u32, inside: bool) {
        self.steps.clear()
        var next = path
        while next != 0 {
            let step = w.lists(self.unit).path(self.u, next)
            next = step.before
            self.steps.push(move step)
        }
        // They are the last one first.
        var at = self.steps.len()
        var field = NONE
        if at > 0 && self.steps[checked at - 1].step == Step.Field {
            at -= 1
            field = self.steps[checked at].number
        }
        if at > 0 {
            if inside || !mir_types.is_index(self.steps[checked at - 1].step) { return }
            at -= 1
        } else if !inside { return }
        for i in 0..self.scopes.len() {
            if self.scopes[checked i].local != local || self.scopes[checked i].field != field { continue }
            var rest = at
            if self.scopes[checked i].column != NONE {
                if at == 0 || self.steps[checked at - 1].step != Step.Field || self.steps[checked at - 1].number != self.scopes[checked i].column { continue }
                rest -= 1
            }
            if self.stays_inside(w, self.scopes[checked i].ty, self.scopes[checked i].column, rest) { self.mark = self.scopes[checked i].words.clone() }
            return
        }
    }

    // Whether the first `count` of `steps` go to a part of the element and not through a pointer in it.
    fn stays_inside(self, w: Whole, list: u32, column: u32, count: usize) -> bool {
        var ty = writer.element_of(w, list)
        if column != NONE { ty = writer.field_of(w, ty, NONE, column) }
        var variant = NONE
        for step in self.steps[checked ..count].iter().rev() {
            match step.step {
                Step.Variant => { variant = step.number }
                Step.Field => {
                    ty = writer.field_of(w, ty, variant, step.number)
                    variant = NONE
                }
                Step.Deref => return false
                _ => {
                    if w.item(ty).kind != Kind.Array { return false }
                    ty = w.item(ty).a
                }
            }
        }
        true
    }

    // The elements of a list of lists have such headers, so its scope is not one of these for the type of its inner lists.
    pub fn mark_header(inout self, w: Whole, list: u32) {
        if self.scopes.is_empty() { return }
        for of in self.headers {
            if of.ty == list {
                self.mark = of.words.clone()
                return
            }
        }
        var apart = List[bool].with_capacity(self.scopes.len())
        for scope in self.scopes {
            var seen = List[u32].filled(w.p.checked_program.heads.pool.len(), 0)
            apart.push(!summaries.leads_to(w.p, writer.element_of(w, scope.ty), list, &seen, 1))
        }
        let words = if apart.iter().any(fn(is) => is) {
            let node = self.nodes(fn(k) => apart[checked k])
            f", !noalias !{node}".to_string()
        } else { String.new() }
        self.mark = words.clone()
        self.headers.push(Header(ty: list, words: move words))
    }
}
