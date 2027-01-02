// Checker-recorded symbol index for `ksc lsp` (A1).
// Recorded ONLY when `Bodies.record_syms == true` (zero overhead during normal compiles).
// Every resolved name gets its exact file, byte span (including inside f-strings),
// and semantic target (`SymTarget`) directly from the compiler's own resolution.

use base.errors.Span
use base.ids.FileId
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use parse.files.File
use parse.lexer.TokenKind
use parse.tree
use parse.tree.INNER
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

@derive(Copy, Eq, Show)
pub enum SymKind {
    Local,
    Decl,
    Field,
    Variant,
    Module,
    GenericParam,
}

@derive(Copy, Eq)
pub type SymTarget {
    pub kind: SymKind,
    // Local: enclosing fn row; Decl: decl row; Field/Variant: owner type/enum row; Module: NO_ROW; GenericParam: owner decl row.
    pub row: RowId,
    // Local: local_id; Field: field_idx; Variant: variant_idx; Module: module index in program.modules; GenericParam: generic index.
    pub index: u32,
    // Interned name id.
    pub name: u32,
}

@derive(Copy, Eq)
pub type SymEntry {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
    pub target: SymTarget,
    pub is_decl: bool,
}

@derive(Clone)
pub type SymIndex {
    pub entries: List[SymEntry],
}

impl SymIndex {
    pub fn new() -> SymIndex {
        SymIndex(entries: List.new())
    }

    pub fn add(inout self, file: FileId, sp: Span, target: SymTarget, is_decl: bool) {
        if sp.end <= sp.start { return }
        self.entries.push(SymEntry(file: file, start: sp.start, end: sp.end, target: target, is_decl: is_decl))
    }

    // Deduplicate identical (file, start, end) entries, preferring `is_decl == true`.
    pub fn finish(inout self) {
        if self.entries.is_empty() { return }
        self.entries.sort_by(fn(a, b) {
            if a.file.n != b.file.n { return a.file.n < b.file.n }
            if a.start != b.start { return a.start < b.start }
            if a.end != b.end { return a.end < b.end }
            a.is_decl && !b.is_decl
        })
        var out = List[SymEntry].with_capacity(self.entries.len())
        for e in self.entries {
            if !out.is_empty() {
                let prev = out[checked out.len() - 1]
                if prev.file == e.file && prev.start == e.start && prev.end == e.end {
                    continue
                }
            }
            out.push(e)
        }
        self.entries = out
    }
}

// Helper: exact span of a single token (works for both normal and f-string INNER tokens).
pub fn tok_span(file: File, part: Part, tok: u32, all: Names) -> Span {
    file.span(part, tok, tok, all)
}

// Helper: exact span of the first identifier token matching `name_id` at or after `after_tok + 1`
// (handles both normal tokens and f-string INNER tokens, skipping `.` and newlines).
pub fn token_after(file: File, part: Part, after_tok: u32, name_id: u32, all: Names) -> Span {
    if name_id == names.NO_NAME { return Span(start: 0, end: 0) }
    let want = all.name(name_id)
    if after_tok & INNER != 0 {
        var cur = after_tok + 1
        var steps = 0usize
        while steps < 8 {
            let sp = file.span(part, cur, cur, all)
            if sp.end > sp.start && sp.end.to_usize() <= file.src.byte_len() {
                if file.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()] == want {
                    return sp
                }
            }
            cur += 1
            steps += 1
        }
        return Span(start: 0, end: 0)
    }
    var idx = (part.token + after_tok + 1).to_usize()
    var steps = 0usize
    while idx < file.tokens.list.len() && steps < 8 {
        let tok = file.tokens.list[checked idx]
        if tok.kind == TokenKind.Ident {
            let sp = file.tokens.span(idx, idx, all)
            if file.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()] == want {
                return sp
            }
        }
        idx += 1
        steps += 1
    }
    Span(start: 0, end: 0)
}

// Helper: find the exact identifier token matching `name_id` in `first..=last` of `part`.
pub fn ident_token_span(file: File, part: Part, first: u32, last: u32, name_id: u32, all: Names) -> Span {
    if name_id == names.NO_NAME { return Span(start: 0, end: 0) }
    let want = all.name(name_id)
    if first & INNER != 0 || last & INNER != 0 {
        var cur = first
        var steps = 0usize
        while cur <= last && steps < 32 {
            let sp = file.span(part, cur, cur, all)
            if sp.end > sp.start && sp.end.to_usize() <= file.src.byte_len() {
                if file.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()] == want {
                    return sp
                }
            }
            cur += 1
            steps += 1
        }
        return file.span(part, first, last, all)
    }
    var t = first
    while t <= last {
        let idx = (part.token + t).to_usize()
        if idx >= file.tokens.list.len() { break }
        let tok = file.tokens.list[checked idx]
        if tok.kind == TokenKind.Ident {
            let sp = file.tokens.span(idx, idx, all)
            if file.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()] == want {
                return sp
            }
        }
        t += 1
    }
    Span(start: 0, end: 0)
}

pub fn last_ident_token_span(file: File, part: Part, first: u32, last: u32, name_id: u32, all: Names) -> Span {
    if name_id == names.NO_NAME { return Span(start: 0, end: 0) }
    if first & INNER != 0 || last & INNER != 0 {
        return file.span(part, last, last, all)
    }
    let want = all.name(name_id)
    var found = Span(start: 0, end: 0)
    var t = first
    while t <= last {
        let idx = (part.token + t).to_usize()
        if idx >= file.tokens.list.len() { break }
        let tok = file.tokens.list[checked idx]
        if tok.kind == TokenKind.Ident {
            let sp = file.tokens.span(idx, idx, all)
            if file.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()] == want {
                found = sp
            }
        }
        t += 1
    }
    found
}

// Collect all declaration-level, `use`-line, generic-param, field/variant-def, and AST type-annotation
// symbols from `Heads` across all program modules. Runs once after body checking when `record_syms == true`.
pub fn collect_heads_syms(h: Heads, s: Sources, all: Names, inout syms: SymIndex) {
    for midx in 0..s.program.modules.len() {
        let fid = s.file_of_module(midx)
        collect_file_heads(h, s, s.file(fid), midx, fid, all, &syms)
    }
}

fn resolve_type_name_row(h: Heads, mod_id: ModuleId, name: u32, qual: u32) -> RowId {
    if qual == names.NO_NAME {
        let direct = h.decls.item(mod_id, name)
        if direct != NO_ROW { return direct }
        match h.decls.used(mod_id, name) {
            decls.Target.Row(r) => return r,
            _ => {}
        }
        return h.decls.item(STD, name)
    }
    match h.decls.used(mod_id, qual) {
        decls.Target.Module(tm) => h.decls.item(tm, name),
        _ => NO_ROW,
    }
}

fn collect_file_heads(h: Heads, s: Sources, file: File, midx: usize, fid: FileId, all: Names, inout syms: SymIndex) {
    let frows = h.decls.files[checked fid]
    let mod_id = frows.module
    var use_idx = 0usize

    for pi in 0..file.tree.parts.len() {
        let part = file.tree.parts[checked pi]
        if part.node_count == 0 { continue }
        let row_id = RowId(n: frows.first.n + pi.wrapping_to_u32())
        let row = h.decls.rows[checked row_id]
        let decl = file.tree.declaration(part)

        // 1. `use` statements: record module segment and optional imported item.
        if decl.kind == NodeKind.Use {
            if use_idx < s.program.modules[checked midx].uses.len() {
                let target = s.program.modules[checked midx].uses[checked use_idx]
                if target.module != NONE && target.module.to_usize() < s.program.modules.len() {
                    let count = decl.b
                    if target.is_whole && count > 0 {
                        let last_name = file.tree.number(part, decl.a + count - 1)
                        let sp = last_ident_token_span(file, part, decl.first, decl.last, last_name, all)
                        syms.add(fid, sp, SymTarget(kind: SymKind.Module, row: NO_ROW, index: target.module, name: last_name), false)
                    } else if !target.is_whole && count >= 2 {
                        let mod_name = file.tree.number(part, decl.a + count - 2)
                        let item_name = file.tree.number(part, decl.a + count - 1)
                        let tmod = ModuleId(n: target.module + 1)
                        let found = h.decls.item(tmod, item_name)
                        if found != NO_ROW {
                            let isp = last_ident_token_span(file, part, decl.first, decl.last, item_name, all)
                            syms.add(fid, isp, SymTarget(kind: SymKind.Decl, row: found, index: 0, name: item_name), false)
                        }
                        // Also record the module name token right before `.item`.
                        let msp = ident_token_span(file, part, decl.first, decl.last, mod_name, all)
                        syms.add(fid, msp, SymTarget(kind: SymKind.Module, row: NO_ROW, index: target.module, name: mod_name), false)
                    }
                }
            }
            use_idx += 1
            continue
        }

        // 2. Declaration's own name token (`fn`, `extern fn`, `extern let`, `type`, `enum`, `trait`, `comptime let`, `assoc type`).
        if decl.kind != NodeKind.Impl && row.name != names.NO_NAME && row.name != NONE {
            let nsp = ident_token_span(file, part, decl.first, decl.last, row.name, all)
            syms.add(fid, nsp, SymTarget(kind: SymKind.Decl, row: row_id, index: 0, name: row.name), true)
        }

        // 3. `impl` target type & trait name.
        if decl.kind == NodeKind.Impl {
            let tr_mod = file.tree.number(part, decl.b)
            let tr_name = file.tree.number(part, decl.b + 1)
            let ty_mod = file.tree.number(part, decl.b + 2)
            if tr_name != names.NO_NAME {
                let tr_row = resolve_type_name_row(h, mod_id, tr_name, tr_mod)
                if tr_row != NO_ROW {
                    let tsp = ident_token_span(file, part, decl.first, decl.last, tr_name, all)
                    syms.add(fid, tsp, SymTarget(kind: SymKind.Decl, row: tr_row, index: 0, name: tr_name), false)
                }
                if tr_mod != names.NO_NAME {
                    match h.decls.used(mod_id, tr_mod) {
                        decls.Target.Module(tm) => if tm != STD {
                            let msp = ident_token_span(file, part, decl.first, decl.last, tr_mod, all)
                            syms.add(fid, msp, SymTarget(kind: SymKind.Module, row: NO_ROW, index: tm.place().wrapping_to_u32(), name: tr_mod), false)
                        },
                        _ => {}
                    }
                }
            }
            if decl.a != names.NO_NAME {
                let ty_row = resolve_type_name_row(h, mod_id, decl.a, ty_mod)
                if ty_row != NO_ROW {
                    let tsp = last_ident_token_span(file, part, decl.first, decl.last, decl.a, all)
                    syms.add(fid, tsp, SymTarget(kind: SymKind.Decl, row: ty_row, index: 0, name: decl.a), false)
                }
                if ty_mod != names.NO_NAME {
                    match h.decls.used(mod_id, ty_mod) {
                        decls.Target.Module(tm) => if tm != STD {
                            let msp = ident_token_span(file, part, decl.first, decl.last, ty_mod, all)
                            syms.add(fid, msp, SymTarget(kind: SymKind.Module, row: NO_ROW, index: tm.place().wrapping_to_u32(), name: ty_mod), false)
                        },
                        _ => {}
                    }
                }
            }
        }

        // 4. Generic parameters on `fn`, `type`, `enum`, `trait`, `impl`.
        let (g_from, g_cnt) = file.tree.generics(part, decl)
        for gi in 0..g_cnt {
            let gn = file.tree.node(part, file.tree.number(part, g_from + gi))
            if (gn.kind == NodeKind.Generic || gn.kind == NodeKind.ComptimeGeneric) && gn.a != names.NO_NAME {
                let gsp = ident_token_span(file, part, gn.first, gn.last, gn.a, all)
                syms.add(fid, gsp, SymTarget(kind: SymKind.GenericParam, row: row_id, index: gi, name: gn.a), true)
            }
            // Trait bounds on generic parameter.
            if gn.kind == NodeKind.Generic {
                let bcnt = file.tree.number(part, gn.b)
                for bi in 0..bcnt {
                    let bname = file.tree.number(part, gn.b + 1 + bi)
                    let brow = resolve_type_name_row(h, mod_id, bname, names.NO_NAME)
                    if brow != NO_ROW {
                        let bsp = ident_token_span(file, part, gn.first, gn.last, bname, all)
                        syms.add(fid, bsp, SymTarget(kind: SymKind.Decl, row: brow, index: 0, name: bname), false)
                    }
                }
            }
        }

        // 5. `type` field definitions and `enum` variant definitions.
        if decl.kind == NodeKind.Type {
            let (from, count) = file.tree.inside(part, decl)
            for i in 0..count {
                let fn_node = file.tree.node(part, file.tree.number(part, from + i))
                if fn_node.a != names.NO_NAME {
                    let fsp = ident_token_span(file, part, fn_node.first, fn_node.last, fn_node.a, all)
                    syms.add(fid, fsp, SymTarget(kind: SymKind.Field, row: row_id, index: i, name: fn_node.a), true)
                }
            }
        } else if decl.kind == NodeKind.Enum {
            let (from, count) = file.tree.inside(part, decl)
            for i in 0..count {
                let vn = file.tree.node(part, file.tree.number(part, from + i))
                if vn.a != names.NO_NAME {
                    let vsp = ident_token_span(file, part, vn.first, vn.last, vn.a, all)
                    syms.add(fid, vsp, SymTarget(kind: SymKind.Variant, row: row_id, index: i, name: vn.a), true)
                }
            }
        }

        // 6. AST type references (`NameType`, `AppType`) in signatures, fields, bodies.
        for ni in 0..part.node_count {
            let n = file.tree.node(part, ni)
            if n.kind == NodeKind.NameType || n.kind == NodeKind.AppType {
                if n.a == names.NO_NAME { continue }
                let qual = if n.kind == NodeKind.NameType { n.b } else { file.tree.number(part, n.b) }
                // Check generic parameter in scope first if unqualified.
                if qual == names.NO_NAME {
                    var matched_gen = false
                    for gi in 0..g_cnt {
                        let gn = file.tree.node(part, file.tree.number(part, g_from + gi))
                        if (gn.kind == NodeKind.Generic || gn.kind == NodeKind.ComptimeGeneric) && gn.a == n.a {
                            let gsp = ident_token_span(file, part, n.first, n.last, n.a, all)
                            syms.add(fid, gsp, SymTarget(kind: SymKind.GenericParam, row: row_id, index: gi, name: n.a), false)
                            matched_gen = true
                            break
                        }
                    }
                    if matched_gen { continue }
                }
                if qual != names.NO_NAME {
                    match h.decls.used(mod_id, qual) {
                        decls.Target.Module(tm) => if tm != STD {
                            let msp = ident_token_span(file, part, n.first, n.last, qual, all)
                            syms.add(fid, msp, SymTarget(kind: SymKind.Module, row: NO_ROW, index: tm.place().wrapping_to_u32(), name: qual), false)
                        },
                        _ => {}
                    }
                }
                let found = resolve_type_name_row(h, mod_id, n.a, qual)
                if found != NO_ROW {
                    let tsp = if n.kind == NodeKind.NameType {
                        last_ident_token_span(file, part, n.first, n.last, n.a, all)
                    } else {
                        ident_token_span(file, part, n.first, n.last, n.a, all)
                    }
                    syms.add(fid, tsp, SymTarget(kind: SymKind.Decl, row: found, index: 0, name: n.a), false)
                }
            }
        }
    }
}
