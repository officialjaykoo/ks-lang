// Compiler probe for LSP completion and signature help on unfinished code.
// When `Bodies.probe_name != names.NO_NAME`, checking a placeholder identifier records
// the exact scope locals, module target, type/enum row, or checked receiver type.

use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.check_bodies.Checker
use check.body.hir
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy, Eq, Show)
pub enum ProbeKind {
    None,
    Scope,
    ModuleMember,
    TypeMember,
    ValueMember,
}

@derive(Copy, Clone)
pub type ProbeLocal {
    pub name: u32,
    pub ty: u32,
    pub is_var: bool,
}

@derive(Clone)
pub type ProbeResult {
    pub kind: ProbeKind,
    pub module: ModuleId,
    pub target_module: ModuleId,
    pub target_row: RowId,
    pub receiver_ty: u32,
    pub locals: List[ProbeLocal],
}

impl ProbeResult {
    pub fn empty() -> ProbeResult {
        ProbeResult(
            kind: ProbeKind.None,
            module: STD,
            target_module: STD,
            target_row: NO_ROW,
            receiver_ty: NONE,
            locals: List.new(),
        )
    }
}

impl Checker {
    pub fn record_scope_probe(self, inout h: Heads) {
        if h.code.probe.kind != ProbeKind.None { return }
        var locs = List[ProbeLocal].new()
        for name_id in 0..self.locals.len() {
            let slot = self.locals[checked name_id]
            if slot == 0 { continue }
            let lid = (slot - 1).to_usize()
            if lid >= self.body.locals.len() { continue }
            let loc = self.body.locals[checked lid]
            if loc.name == names.NO_NAME { continue }
            locs.push(ProbeLocal(name: loc.name, ty: loc.ty, is_var: (loc.flags & hir.IS_VAR) != 0))
        }
        h.code.probe = ProbeResult(
            kind: ProbeKind.Scope,
            module: self.module,
            target_module: STD,
            target_row: NO_ROW,
            receiver_ty: NONE,
            locals: locs,
        )
    }

    pub fn record_member_probe(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node) {
        if h.code.probe.kind != ProbeKind.None { return }
        let base = self.node(f, node.a)
        let at = self.place()
        if base.kind == NodeKind.Name && self.names_module(h, base.a) {
            match h.decls.used(self.module, base.a) {
                decls.Target.Module(tm) => {
                    h.code.probe = ProbeResult(
                        kind: ProbeKind.ModuleMember,
                        module: self.module,
                        target_module: tm,
                        target_row: NO_ROW,
                        receiver_ty: NONE,
                        locals: List.new(),
                    )
                    return
                }
                _ => {}
            }
        }
        match self.named_type(h, f, base) {
            Some(named) => {
                match h.find_type_or_none(s, at, node.a, named.name, named.qualifier) {
                    Ok(row) => {
                        if row != NO_ROW {
                            h.code.probe = ProbeResult(
                                kind: ProbeKind.TypeMember,
                                module: self.module,
                                target_module: STD,
                                target_row: row,
                                receiver_ty: NONE,
                                locals: List.new(),
                            )
                            return
                        }
                    }
                    Err(_) => {}
                }
            }
            None => {}
        }
        match self.expr(&h, s, f, node.a, NONE) {
            Ok(base_node) => {
                let ty = self.body.node(base_node).ty
                h.code.probe = ProbeResult(
                    kind: ProbeKind.ValueMember,
                    module: self.module,
                    target_module: STD,
                    target_row: NO_ROW,
                    receiver_ty: ty,
                    locals: List.new(),
                )
            }
            Err(_) => {}
        }
    }
}
