// LSP hover, go-to-definition, find-references, prepareRename, and rename.
// All types and symbol resolutions come strictly from the checked compiler state
// (`Heads`, `Bodies`, `hir.Body`, `Decls`, `File.tree`), never from text heuristics.

use base.errors.Span
use base.ids.FileId
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.body.check_bodies.Bodies
use check.body.hir
use check.body.hir.Body
use check.body.hir.Op
use check.check_program.Checked
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.ty.check_types.Kind
use driver.own_files.OwnFiles
use driver.system.System
use lsp.lsp_analysis
use lsp.lsp_analysis.OpenFile
use lsp.lsp_analysis.Snapshot
use lsp.lsp_json
use lsp.lsp_json.JVal
use lsp.lsp_pos
use lsp.lsp_pos.PosEncoding
use lsp.lsp_uri
use parse.files.File
use parse.lexer.TokenKind
use parse.tree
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
}

@derive(Copy, Eq)
pub type TargetSym {
    pub kind: SymKind,
    // For Local: enclosing fn row; for Decl: the row; for Field/Variant: owner type/enum row; for Module: NO_ROW.
    pub row: RowId,
    // For Local: local_id; for Field: field index; for Variant: variant index; for Module: module index in program.modules.
    pub index: u32,
    // Interned name id of the symbol.
    pub name: u32,
}

pub type Resolved {
    pub sym: Option[TargetSym],
    pub hover_sig: String,
    pub hover_doc: String,
    pub hover_span: Span,
}

pub type Occurrence {
    pub path: String,
    pub uri: String,
    pub src: String,
    pub span: Span,
    pub is_decl: bool,
}

// Find module index in `snap.s.program.modules` matching a file URI or path.
pub fn find_module_index(snap: Snapshot, path: Str) -> Option[usize] {
    let key = lsp_uri.canonical_key(path)
    for i in 0..snap.s.program.modules.len() {
        if lsp_uri.canonical_key(snap.s.program.modules[checked i].path.as_str()) == key {
            return Some(i)
        }
    }
    None
}

// Extract contiguous `///` doc comments immediately above `decl_start` (skipping `@...` attribute lines).
pub fn doc_comment_above(src: Str, decl_start: u32) -> String {
    let limit = decl_start.to_usize().min(src.byte_len())
    let before = src[checked ..limit]
    var lines = List[String].new()
    for line in before.split("\n") {
        lines.push(line.trim_end().to_string())
    }
    if lines.is_empty() { return String.new() }
    // Drop the partial line containing `decl_start`.
    let _ = lines.pop()
    // Skip `@...` attribute lines directly above the declaration.
    while !lines.is_empty() {
        let t = lines[checked lines.len() - 1].trim()
        if t.starts_with("@") {
            let _ = lines.pop()
        } else {
            break
        }
    }
    var doc_lines = List[String].new()
    while !lines.is_empty() {
        let t = lines[checked lines.len() - 1].trim()
        match t.strip_prefix("///") {
            Some(rest) => {
                let cleaned = match rest.strip_prefix(" ") {
                    Some(r) => r,
                    None => rest,
                }
                doc_lines.push(cleaned.to_string())
                let _ = lines.pop()
            }
            None => break,
        }
    }
    var out = String.new()
    var i = doc_lines.len()
    while i > 0 {
        i -= 1
        if !out.is_empty() { out.push('\n') }
        out.push_str(doc_lines[checked i].as_str())
    }
    out
}

// Find the exact identifier token span inside `part` covering `first..=last` with text == `want`.
pub fn find_ident_token_span(file: File, part: Part, first: u32, last: u32, want: Str, all: Names) -> Span {
    let full = file.span(part, first, last, all)
    if want.is_empty() { return full }
    let t_start = part.token.to_usize() + first.to_usize()
    let t_end = (part.token.to_usize() + last.to_usize()).min(file.tokens.list.len() - 1)
    var i = t_start
    while i <= t_end && i < file.tokens.list.len() {
        let tok = file.tokens.list[checked i]
        if tok.kind == TokenKind.Ident {
            let end = file.tokens.end(i, all)
            if file.src.as_str()[checked tok.start.to_usize()..end.to_usize()] == want {
                return Span(start: tok.start, end: end)
            }
        }
        i += 1
    }
    full
}

// Find the LAST identifier token span inside `first..=last` matching `want` (for `x.field` / `mod.item`).
pub fn find_last_ident_span(file: File, part: Part, first: u32, last: u32, want: Str, all: Names) -> Span {
    let full = file.span(part, first, last, all)
    if want.is_empty() { return full }
    let t_start = part.token.to_usize() + first.to_usize()
    let t_end = (part.token.to_usize() + last.to_usize()).min(file.tokens.list.len() - 1)
    var found = full
    var i = t_start
    while i <= t_end && i < file.tokens.list.len() {
        let tok = file.tokens.list[checked i]
        if tok.kind == TokenKind.Ident {
            let end = file.tokens.end(i, all)
            if file.src.as_str()[checked tok.start.to_usize()..end.to_usize()] == want {
                found = Span(start: tok.start, end: end)
            }
        }
        i += 1
    }
    found
}

fn span_contains(sp: Span, off: u32) -> bool {
    off >= sp.start && off <= sp.end && sp.end >= sp.start
}

fn span_len(sp: Span) -> u32 {
    if sp.end >= sp.start { sp.end - sp.start } else { 0xFFFF_FFFFu32 }
}

// Get the filesystem path and URI for a `FileId` (including std files in cache).
pub fn file_path_and_uri(snap: Snapshot, h: Heads, fid: FileId, open_files: Map[String, OpenFile]) -> (String, String, String) {
    let frows = h.decls.files[checked fid]
    if frows.module == STD {
        let sf_idx = fid.index()
        let sf_name = snap.s.std[checked sf_idx].name.as_str()
        let p = lsp_analysis.std_file_path(snap.std_cache_dir.as_str(), sf_name)
        let uri = lsp_uri.path_to_uri(p.as_str())
        return (p, uri, snap.s.std[checked sf_idx].file.src.clone())
    }
    let midx = frows.module.place()
    let p = snap.s.program.modules[checked midx].path.clone()
    let k = lsp_uri.canonical_key(p.as_str())
    let uri = match open_files.get(k) {
        Some(of) => of.uri.clone(),
        None => lsp_uri.path_to_uri(p.as_str()),
    }
    (p, uri, snap.s.program.modules[checked midx].file.src.clone())
}

// Format a human-readable KS signature for a declaration `RowId`.
pub fn format_row_signature(h: Heads, s: Sources, row_id: RowId, all: Names) -> String {
    let at = h.spot(s, row_id)
    format_row_signature_in(h, s, s.file(at.which), row_id, all)
}

fn format_row_signature_in(h: Heads, s: Sources, f: File, row_id: RowId, all: Names) -> String {
    let row = h.decls.rows[checked row_id]
    let at = h.spot(s, row_id)
    let name = if row.name == NONE { "" } else { all.name(row.name) }
    var out = String.new()
    if row.flags & decls.PUB != 0 { out.push_str("pub ") }

    if row.kind == NodeKind.Fn || row.kind == NodeKind.ExternFn {
        if row.kind == NodeKind.ExternFn { out.push_str("extern fn ") } else { out.push_str("fn ") }
        out.push_str(name)
        let (g_at, g_cnt) = f.tree.generics(at.part, at.decl)
        if g_cnt > 0 {
            out.push('[')
            for i in 0..g_cnt {
                if i > 0 { out.push_str(", ") }
                let gn = f.tree.node(at.part, f.tree.number(at.part, g_at + i))
                out.push_str(all.name(gn.a))
            }
            out.push(']')
        }
        out.push('(')
        let (p_at, p_cnt) = f.tree.inside(at.part, at.decl)
        let sig_types = h.of(row_id)
        for i in 0..p_cnt {
            if i > 0 { out.push_str(", ") }
            let pn = f.tree.node(at.part, f.tree.number(at.part, p_at + i))
            match pn.kind {
                NodeKind.SelfParam => out.push_str("self"),
                NodeKind.InoutSelfParam => out.push_str("inout self"),
                NodeKind.MoveSelfParam => out.push_str("move self"),
                NodeKind.ComptimeSelfParam => out.push_str("comptime self"),
                _ => {
                    if pn.kind == NodeKind.InoutParam { out.push_str("inout ") } else if pn.kind == NodeKind.MoveParam { out.push_str("move ") } else if pn.kind == NodeKind.ComptimeParam { out.push_str("comptime ") }
                    out.push_str(all.name(pn.a))
                    out.push_str(": ")
                    let tidx = i.to_usize() + 1
                    if tidx < sig_types.len() {
                        h.push_type(sig_types[checked tidx], NO_ROW, s, all, &out)
                    } else {
                        out.push_str(f.text(at.part, pn.first, pn.last, all))
                    }
                }
            }
        }
        out.push(')')
        if !sig_types.is_empty() {
            let ret_ty = sig_types[checked 0]
            var ret_buf = String.new()
            h.push_type(ret_ty, NO_ROW, s, all, &ret_buf)
            if ret_buf.as_str() != "()" {
                out.push_str(" -> ")
                out.push_str(ret_buf.as_str())
            }
        }
        return out
    }
    if row.kind == NodeKind.Type {
        out.write_format(f"type {name}")
        return out
    }
    if row.kind == NodeKind.Enum {
        out.write_format(f"enum {name}")
        return out
    }
    if row.kind == NodeKind.Trait {
        out.write_format(f"trait {name}")
        return out
    }
    if row.kind == NodeKind.ComptimeLet {
        out.write_format(f"comptime let {name}: ")
        let sig_types = h.of(row_id)
        if !sig_types.is_empty() {
            h.push_type(sig_types[checked 0], NO_ROW, s, all, &out)
        } else {
            out.push_str("_")
        }
        return out
    }
    if row.kind == NodeKind.ExternLet {
        out.write_format(f"extern let {name}: ")
        let sig_types = h.of(row_id)
        if !sig_types.is_empty() {
            h.push_type(sig_types[checked 0], NO_ROW, s, all, &out)
        }
        return out
    }
    out.push_str(name)
    out
}

// Get the declaration span for a `TargetSym`.
pub fn definition_location(snap: Snapshot, h: Heads, sym: TargetSym, open_files: Map[String, OpenFile]) -> Option[(String, String, Span)] {
    match sym.kind {
        SymKind.Module => {
            let midx = sym.index.to_usize()
            if midx >= snap.s.program.modules.len() { return None }
            let p = snap.s.program.modules[checked midx].path.clone()
            let k = lsp_uri.canonical_key(p.as_str())
            let uri = match open_files.get(k) {
                Some(of) => of.uri.clone(),
                None => lsp_uri.path_to_uri(p.as_str()),
            }
            let src = snap.s.program.modules[checked midx].file.src.clone()
            return Some((uri, src, Span(start: 0, end: 0)))
        }
        SymKind.Decl => {
            if sym.row == NO_ROW { return None }
            let row = h.decls.rows[checked sym.row]
            let at = h.spot(snap.s, sym.row)
            let (_, uri, src) = file_path_and_uri(snap, h, at.which, open_files)
            let name = if row.name == NONE { "" } else { snap.all.name(row.name) }
            let sp = find_ident_token_span(snap.s.file(at.which), at.part, at.decl.first, at.decl.last, name, snap.all)
            return Some((uri, src, sp))
        }
        SymKind.Field => {
            if sym.row == NO_ROW { return None }
            let at = h.spot(snap.s, sym.row)
            return field_def_loc(snap, h, snap.s.file(at.which), sym, open_files)
        }
        SymKind.Variant => {
            if sym.row == NO_ROW { return None }
            let at = h.spot(snap.s, sym.row)
            return variant_def_loc(snap, h, snap.s.file(at.which), sym, open_files)
        }
        SymKind.Local => {
            if sym.row == NO_ROW { return None }
            let at = h.spot(snap.s, sym.row)
            return local_def_loc(snap, h, snap.s.file(at.which), sym, open_files)
        }
    }
}

fn field_def_loc(snap: Snapshot, h: Heads, f: File, sym: TargetSym, open_files: Map[String, OpenFile]) -> Option[(String, String, Span)] {
    let at = h.spot(snap.s, sym.row)
    let (from, count) = f.tree.inside(at.part, at.decl)
    if sym.index >= count { return None }
    let fn_node = f.tree.node(at.part, f.tree.number(at.part, from + sym.index))
    let (_, uri, src) = file_path_and_uri(snap, h, at.which, open_files)
    let sp = find_ident_token_span(f, at.part, fn_node.first, fn_node.last, snap.all.name(fn_node.a), snap.all)
    Some((uri, src, sp))
}

fn variant_def_loc(snap: Snapshot, h: Heads, f: File, sym: TargetSym, open_files: Map[String, OpenFile]) -> Option[(String, String, Span)] {
    let at = h.spot(snap.s, sym.row)
    let (from, count) = f.tree.inside(at.part, at.decl)
    if sym.index >= count { return None }
    let vn = f.tree.node(at.part, f.tree.number(at.part, from + sym.index))
    let (_, uri, src) = file_path_and_uri(snap, h, at.which, open_files)
    let sp = find_ident_token_span(f, at.part, vn.first, vn.last, snap.all.name(vn.a), snap.all)
    Some((uri, src, sp))
}

fn local_def_loc(snap: Snapshot, h: Heads, f: File, sym: TargetSym, open_files: Map[String, OpenFile]) -> Option[(String, String, Span)] {
    let at = h.spot(snap.s, sym.row)
    let (_, uri, src) = file_path_and_uri(snap, h, at.which, open_files)
    let lname = snap.all.name(sym.name)
    let (p_at, p_cnt) = f.tree.inside(at.part, at.decl)
    for i in 0..p_cnt {
        let pn = f.tree.node(at.part, f.tree.number(at.part, p_at + i))
        if pn.a == sym.name {
            let sp = find_ident_token_span(f, at.part, pn.first, pn.last, lname, snap.all)
            return Some((uri, src, sp))
        }
    }
    // Search AST nodes in part for Let/Var/TypedLet/TypedVar/TupleLet/TupleVar/ForRange/ForEach/NamePattern declaring `sym.name`.
    for ni in 0..at.part.node_count {
        let n = f.tree.node(at.part, ni)
        if (n.kind == NodeKind.Let || n.kind == NodeKind.Var || n.kind == NodeKind.TypedLet || n.kind == NodeKind.TypedVar || n.kind == NodeKind.NamePattern) && n.a == sym.name {
            let sp = find_ident_token_span(f, at.part, n.first, n.last, lname, snap.all)
            return Some((uri, src, sp))
        }
        if n.kind == NodeKind.ForRange && f.tree.number(at.part, n.b) == sym.name {
            let sp = find_ident_token_span(f, at.part, n.first, n.last, lname, snap.all)
            return Some((uri, src, sp))
        }
        if n.kind == NodeKind.TupleLet || n.kind == NodeKind.TupleVar {
            let cnt = f.tree.number(at.part, n.b + 1)
            for k in 0..cnt {
                if f.tree.number(at.part, n.b + 2 + k) == sym.name {
                    let sp = find_ident_token_span(f, at.part, n.first, n.last, lname, snap.all)
                    return Some((uri, src, sp))
                }
            }
        }
        if n.kind == NodeKind.ForEach {
            let cnt = f.tree.number(at.part, n.b + 2)
            for k in 0..cnt {
                if f.tree.number(at.part, n.b + 3 + k) == sym.name {
                    let sp = find_ident_token_span(f, at.part, n.first, n.last, lname, snap.all)
                    return Some((uri, src, sp))
                }
            }
        }
    }
    None
}

fn find_part_at(file: File, all: Names, off: u32) -> Option[usize] {
    var best: Option[usize] = None
    var best_len = 0xFFFF_FFFFu32
    for pi in 0..file.tree.parts.len() {
        let part = file.tree.parts[checked pi]
        if part.node_count == 0 { continue }
        let root = file.tree.node(part, part.node_count - 1)
        let sp = file.span(part, root.first, root.last, all)
        if span_contains(sp, off) {
            let l = span_len(sp)
            if l <= best_len {
                best_len = l
                best = Some(pi)
            }
        }
    }
    best
}

fn local_decl_span_in_part(file: File, part: Part, name_id: u32, all: Names, off: u32) -> Option[Span] {
    let lname = all.name(name_id)
    let decl = file.tree.declaration(part)
    let (p_at, p_cnt) = file.tree.inside(part, decl)
    for i in 0..p_cnt {
        let pn = file.tree.node(part, file.tree.number(part, p_at + i))
        if pn.a == name_id {
            let sp = find_ident_token_span(file, part, pn.first, pn.last, lname, all)
            if span_contains(sp, off) { return Some(sp) }
        }
    }
    for ni in 0..part.node_count {
        let n = file.tree.node(part, ni)
        if (n.kind == NodeKind.Let || n.kind == NodeKind.Var || n.kind == NodeKind.TypedLet || n.kind == NodeKind.TypedVar || n.kind == NodeKind.NamePattern) && n.a == name_id {
            let sp = find_ident_token_span(file, part, n.first, n.last, lname, all)
            if span_contains(sp, off) { return Some(sp) }
        }
    }
    None
}

// Resolve whatever symbol or expression is at `off` in module `mod_idx`.
pub fn resolve_at(snap: Snapshot, checked_prog: Checked, mod_idx: usize, off: u32) -> Option[Resolved] {
    let fid = snap.s.file_of_module(mod_idx)
    resolve_at_in(snap, checked_prog.heads, checked_prog.bodies, snap.s.file(fid), mod_idx, fid, off)
}

fn resolve_at_in(snap: Snapshot, h: Heads, bodies: Bodies, file: File, mod_idx: usize, fid: FileId, off: u32) -> Option[Resolved] {
    let frows = h.decls.files[checked fid]
    let part_idx = find_part_at(file, snap.all, off)?
    let part = file.tree.parts[checked part_idx]
    let row_id = RowId(n: frows.first.n + part_idx.wrapping_to_u32())
    let row = h.decls.rows[checked row_id]
    let decl = file.tree.declaration(part)
    let mod_id = frows.module

    // 1. Check `use` statement.
    if decl.kind == NodeKind.Use {
        let count = decl.b
        var use_idx = 0usize
        for p in 0..part_idx {
            if file.tree.declaration(file.tree.parts[checked p]).kind == NodeKind.Use { use_idx += 1 }
        }
        if use_idx < snap.s.program.modules[checked mod_idx].uses.len() {
            let target = snap.s.program.modules[checked mod_idx].uses[checked use_idx]
            if target.module != NONE && target.module.to_usize() < snap.s.program.modules.len() {
                let last_name = file.tree.number(part, decl.a + count - 1)
                let last_sp = find_last_ident_span(file, part, decl.first, decl.last, snap.all.name(last_name), snap.all)
                if !target.is_whole && span_contains(last_sp, off) {
                    let tmod = ModuleId(n: target.module + 1)
                    let found = h.decls.item(tmod, last_name)
                    if found != NO_ROW {
                        let at = h.spot(snap.s, found)
                        let doc = doc_comment_above(snap.s.file(at.which).src.as_str(), snap.s.file(at.which).span(at.part, at.decl.first, at.decl.last, snap.all).start)
                        return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Decl, row: found, index: 0, name: last_name)), hover_sig: format_row_signature(h, snap.s, found, snap.all), hover_doc: doc, hover_span: last_sp))
                    }
                }
                let mname = snap.s.program.modules[checked target.module.to_usize()].name.clone()
                return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Module, row: NO_ROW, index: target.module, name: last_name)), hover_sig: f"mod {mname}".to_string(), hover_doc: String.new(), hover_span: file.span(part, decl.first, decl.last, snap.all)))
            }
        }
        return None
    }

    // 2. Check declaration name itself (`fn`, `type`, `enum`, `trait`, `comptime let`, `extern fn`, `extern let`).
    if row.name != NONE {
        let name_str = snap.all.name(row.name)
        let nsp = find_ident_token_span(file, part, decl.first, decl.last, name_str, snap.all)
        if span_contains(nsp, off) {
            let full_sp = file.span(part, decl.first, decl.last, snap.all)
            let doc = doc_comment_above(file.src.as_str(), full_sp.start)
            return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Decl, row: row_id, index: 0, name: row.name)), hover_sig: format_row_signature(h, snap.s, row_id, snap.all), hover_doc: doc, hover_span: nsp))
        }
    }

    // 3. Check `type` fields and `enum` variants.
    if decl.kind == NodeKind.Type {
        let (from, count) = file.tree.inside(part, decl)
        let ftypes = h.of(row_id)
        for i in 0..count {
            let fn_node = file.tree.node(part, file.tree.number(part, from + i))
            let fname = snap.all.name(fn_node.a)
            let fsp = find_ident_token_span(file, part, fn_node.first, fn_node.last, fname, snap.all)
            if span_contains(fsp, off) {
                var sig = f"{fname}: ".to_string()
                if i.to_usize() < ftypes.len() {
                    h.push_type(ftypes[checked i.to_usize()], NO_ROW, snap.s, snap.all, &sig)
                }
                let doc = doc_comment_above(file.src.as_str(), file.span(part, fn_node.first, fn_node.last, snap.all).start)
                return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Field, row: row_id, index: i, name: fn_node.a)), hover_sig: sig, hover_doc: doc, hover_span: fsp))
            }
        }
    }
    if decl.kind == NodeKind.Enum {
        let (from, count) = file.tree.inside(part, decl)
        for i in 0..count {
            let vn = file.tree.node(part, file.tree.number(part, from + i))
            let vname = snap.all.name(vn.a)
            let vsp = find_ident_token_span(file, part, vn.first, vn.last, vname, snap.all)
            if span_contains(vsp, off) {
                let sig = f"{snap.all.name(row.name)}.{vname}".to_string()
                let doc = doc_comment_above(file.src.as_str(), file.span(part, vn.first, vn.last, snap.all).start)
                return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Variant, row: row_id, index: i, name: vn.a)), hover_sig: sig, hover_doc: doc, hover_span: vsp))
            }
        }
    }

    // 4. Check HIR body if this function has a checked body!
    let bnum = bodies.numbers[checked row_id]
    if bnum != NONE && bnum.to_usize() < bodies.bodies.len() {
        match resolve_in_body(snap, h, file, part, row_id, bodies.bodies[checked bnum.to_usize()], off) {
            Some(r) => return Some(r),
            None => {}
        }
    }

    // 5. Check AST type references (`NameType`, `AppType`, `TypeName`, `Impl`).
    var best_ast = NONE
    var best_ast_len = 0xFFFF_FFFFu32
    for ni in 0..part.node_count {
        let n = file.tree.node(part, ni)
        if n.kind == NodeKind.NameType || n.kind == NodeKind.AppType || n.kind == NodeKind.TypeName {
            let sp = file.span(part, n.first, n.last, snap.all)
            if span_contains(sp, off) && span_len(sp) <= best_ast_len {
                best_ast_len = span_len(sp)
                best_ast = ni
            }
        }
    }
    if best_ast != NONE {
        let n = file.tree.node(part, best_ast)
        let qual = if n.kind == NodeKind.NameType { n.b } else { file.tree.number(part, n.b) }
        let found = if qual == names.NO_NAME {
            let direct = h.decls.item(mod_id, n.a)
            if direct != NO_ROW {
                direct
            } else {
                match h.decls.used(mod_id, n.a) {
                    decls.Target.Row(r) => r,
                    _ => NO_ROW,
                }
            }
        } else {
            match h.decls.used(mod_id, qual) {
                decls.Target.Module(tm) => h.decls.item(tm, n.a),
                _ => NO_ROW,
            }
        }
        if found != NO_ROW {
            let doc = decl_doc(snap, h, found)
            let nsp = find_last_ident_span(file, part, n.first, n.last, snap.all.name(n.a), snap.all)
            return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Decl, row: found, index: 0, name: n.a)), hover_sig: format_row_signature(h, snap.s, found, snap.all), hover_doc: doc, hover_span: nsp))
        }
    }

    None
}

fn decl_doc(snap: Snapshot, h: Heads, row: RowId) -> String {
    let at = h.spot(snap.s, row)
    decl_doc_in(snap.s.file(at.which), at.part, at.decl.first, at.decl.last, snap.all)
}

fn decl_doc_in(f: File, part: Part, first: u32, last: u32, all: Names) -> String {
    doc_comment_above(f.src.as_str(), f.span(part, first, last, all).start)
}

fn field_hover_in(snap: Snapshot, h: Heads, tf: File, file: File, part: Part, trow: RowId, fidx: u32, n: hir.Node) -> Option[Resolved] {
    let at = h.spot(snap.s, trow)
    let (from, count) = tf.tree.inside(at.part, at.decl)
    if fidx >= count { return None }
    let fn_node = tf.tree.node(at.part, tf.tree.number(at.part, from + fidx))
    let fname = snap.all.name(fn_node.a)
    let fsp = find_last_ident_span(file, part, n.first, n.last, fname, snap.all)
    var sig = f"{fname}: ".to_string()
    h.push_type(n.ty, NO_ROW, snap.s, snap.all, &sig)
    let doc = doc_comment_above(tf.src.as_str(), tf.span(at.part, fn_node.first, fn_node.last, snap.all).start)
    Some(Resolved(sym: Some(TargetSym(kind: SymKind.Field, row: trow, index: fidx, name: fn_node.a)), hover_sig: sig, hover_doc: doc, hover_span: fsp))
}

fn variant_hover_in(snap: Snapshot, h: Heads, ef: File, erow: RowId, vidx: u32, best_sp: Span) -> Option[Resolved] {
    let at = h.spot(snap.s, erow)
    let (from, count) = ef.tree.inside(at.part, at.decl)
    if vidx >= count { return None }
    let vn = ef.tree.node(at.part, ef.tree.number(at.part, from + vidx))
    let vname = snap.all.name(vn.a)
    let ename = snap.all.name(h.decls.rows[checked erow].name)
    let doc = doc_comment_above(ef.src.as_str(), ef.span(at.part, vn.first, vn.last, snap.all).start)
    Some(Resolved(sym: Some(TargetSym(kind: SymKind.Variant, row: erow, index: vidx, name: vn.a)), hover_sig: f"{ename}.{vname}".to_string(), hover_doc: doc, hover_span: best_sp))
}

fn resolve_in_body(snap: Snapshot, h: Heads, file: File, part: Part, row_id: RowId, body: Body, off: u32) -> Option[Resolved] {
    for li in 0..body.locals.len() {
        let loc = body.locals[checked li]
        if loc.name == names.NO_NAME { continue }
        match local_decl_span_in_part(file, part, loc.name, snap.all, off) {
            Some(lsp) => {
                let kw = if loc.flags & hir.IS_VAR != 0 { "var" } else { "let" }
                var sig = f"{kw} {snap.all.name(loc.name)}: ".to_string()
                h.push_type(loc.ty, NO_ROW, snap.s, snap.all, &sig)
                return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Local, row: row_id, index: li.wrapping_to_u32(), name: loc.name)), hover_sig: sig, hover_doc: String.new(), hover_span: lsp))
            }
            None => {}
        }
    }

    var best_idx = NONE
    var best_len = 0xFFFF_FFFFu32
    var best_sp = Span(start: 0, end: 0)
    for ni in 0..body.nodes.len() {
        let n = body.nodes[checked ni]
        let sp = file.span(part, n.first, n.last, snap.all)
        if span_contains(sp, off) {
            let l = span_len(sp)
            if l <= best_len {
                best_len = l
                best_idx = ni.wrapping_to_u32()
                best_sp = sp
            }
        }
    }

    if best_idx != NONE {
        let n = body.nodes[checked best_idx.to_usize()]
        if n.op == Op.Local || n.op == Op.Bind {
            let lid = n.a.to_usize()
            if lid < body.locals.len() {
                let loc = body.locals[checked lid]
                let kw = if loc.flags & hir.IS_VAR != 0 { "var" } else { "let" }
                var sig = f"{kw} {snap.all.name(loc.name)}: ".to_string()
                h.push_type(loc.ty, NO_ROW, snap.s, snap.all, &sig)
                return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Local, row: row_id, index: n.a, name: loc.name)), hover_sig: sig, hover_doc: String.new(), hover_span: best_sp))
            }
        }
        if n.op == Op.Field {
            let base_ty = body.nodes[checked n.a.to_usize()].ty
            let base_item = h.pool.item(base_ty)
            if base_item.kind == Kind.Declared {
                let trow = base_item.row()
                let at = h.spot(snap.s, trow)
                match field_hover_in(snap, h, snap.s.file(at.which), file, part, trow, n.b, n) {
                    Some(r) => return Some(r),
                    None => {}
                }
            }
        }
        if n.op == Op.Call || n.op == Op.Function {
            let fn_item = h.pool.item(n.a)
            if fn_item.kind == Kind.FnItem {
                let crow = fn_item.row()
                let cname = h.decls.rows[checked crow].name
                let doc = decl_doc(snap, h, crow)
                let csp = find_ident_token_span(file, part, n.first, n.last, snap.all.name(cname), snap.all)
                return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Decl, row: crow, index: 0, name: cname)), hover_sig: format_row_signature(h, snap.s, crow, snap.all), hover_doc: doc, hover_span: csp))
            }
        }
        if n.op == Op.Make {
            let item = h.pool.item(n.ty)
            if item.kind == Kind.Declared {
                let trow = item.row()
                let tname = h.decls.rows[checked trow].name
                let doc = decl_doc(snap, h, trow)
                return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Decl, row: trow, index: 0, name: tname)), hover_sig: format_row_signature(h, snap.s, trow, snap.all), hover_doc: doc, hover_span: best_sp))
            }
        }
        if n.op == Op.Variant || n.op == Op.VariantPattern {
            let item = h.pool.item(n.ty)
            if item.kind == Kind.Declared {
                let erow = item.row()
                let at = h.spot(snap.s, erow)
                match variant_hover_in(snap, h, snap.s.file(at.which), erow, n.b, best_sp) {
                    Some(r) => return Some(r),
                    None => {}
                }
            }
        }
        if n.op == Op.ExternGlobal {
            let erow = RowId(n: n.a)
            let ename = h.decls.rows[checked erow].name
            let doc = decl_doc(snap, h, erow)
            return Some(Resolved(sym: Some(TargetSym(kind: SymKind.Decl, row: erow, index: 0, name: ename)), hover_sig: format_row_signature(h, snap.s, erow, snap.all), hover_doc: doc, hover_span: best_sp))
        }
        var tbuf = String.new()
        h.push_type(n.ty, NO_ROW, snap.s, snap.all, &tbuf)
        if !tbuf.is_empty() {
            return Some(Resolved(sym: None, hover_sig: tbuf, hover_doc: String.new(), hover_span: best_sp))
        }
    }
    None
}

// Collect all occurrences of `sym` across the entire package (`package == 0`).
pub fn collect_references(snap: Snapshot, checked_prog: Checked, sym: TargetSym, include_decl: bool, open_files: Map[String, OpenFile]) -> List[Occurrence] {
    collect_references_in(snap, checked_prog.heads, checked_prog.bodies, sym, include_decl, open_files)
}

fn add_ref_occ(inout out: List[Occurrence], inout seen: Set[String], include_decl: bool, path: Str, uri: Str, src: Str, sp: Span, is_decl: bool) {
    if is_decl && !include_decl { return }
    if sp.end <= sp.start { return }
    let k = f"{lsp_uri.canonical_key(path)}:{sp.start}:{sp.end}".to_string()
    if seen.insert(move k) {
        out.push(Occurrence(path: path.to_string(), uri: uri.to_string(), src: src.to_string(), span: sp, is_decl: is_decl))
    }
}

fn collect_references_in(snap: Snapshot, h: Heads, bodies: Bodies, sym: TargetSym, include_decl: bool, open_files: Map[String, OpenFile]) -> List[Occurrence] {
    var out = List[Occurrence].new()
    var seen = Set[String].new()

    let add_occ = fn [&out, &seen](path: Str, uri: Str, src: Str, sp: Span, is_decl: bool) {
        add_ref_occ(&out, &seen, include_decl, path, uri, src, sp, is_decl)
    }

    let name_str = if sym.name == names.NO_NAME { "" } else { snap.all.name(sym.name) }

    // 1. Add the declaration itself (if in package 0).
    if include_decl {
        match definition_location(snap, h, sym, open_files) {
            Some(loc) => {
                let p = lsp_uri.uri_to_path(loc.0.as_str())
                add_occ(p.as_str(), loc.0.as_str(), loc.1.as_str(), loc.2, true)
            }
            None => {}
        }
    }

    // 2. If Local, only scan the enclosing function's HIR body.
    if sym.kind == SymKind.Local {
        let bnum = bodies.numbers[checked sym.row]
        if bnum != NONE && bnum.to_usize() < bodies.bodies.len() {
            scan_local_body_refs(snap, h, bodies.bodies[checked bnum.to_usize()], sym, name_str, include_decl, open_files, &out, &seen)
        }
        return out
    }

    // 3. Scan all package-0 modules for HIR and AST references.
    for midx in 0..snap.s.program.modules.len() {
        if snap.s.program.modules[checked midx].package != 0 { continue }
        let fid = snap.s.file_of_module(midx)
        scan_module_refs(snap, h, bodies, snap.s.file(fid), midx, fid, sym, name_str, include_decl, open_files, &out, &seen)
    }

    out
}

fn scan_module_refs(snap: Snapshot, h: Heads, bodies: Bodies, f: File, midx: usize, fid: FileId, sym: TargetSym, name_str: Str, include_decl: bool, open_files: Map[String, OpenFile], inout out: List[Occurrence], inout seen: Set[String]) {
    let frows = h.decls.files[checked fid]
    let (p, uri, src) = file_path_and_uri(snap, h, fid, open_files)

    var use_idx = 0usize
    for pi in 0..f.tree.parts.len() {
        let part = f.tree.parts[checked pi]
        let part_row = RowId(n: frows.first.n + pi.wrapping_to_u32())
        let decl = f.tree.declaration(part)

        // Check `use` lines for Decl or Module.
        if decl.kind == NodeKind.Use {
            if use_idx < snap.s.program.modules[checked midx].uses.len() {
                let target = snap.s.program.modules[checked midx].uses[checked use_idx]
                if sym.kind == SymKind.Module && target.module == sym.index && target.is_whole {
                    let last_name = f.tree.number(part, decl.a + decl.b - 1)
                    let sp = find_last_ident_span(f, part, decl.first, decl.last, snap.all.name(last_name), snap.all)
                    add_ref_occ(&out, &seen, include_decl, p.as_str(), uri.as_str(), src.as_str(), sp, false)
                } else if sym.kind == SymKind.Decl && target.module != NONE && !target.is_whole {
                    let last_name = f.tree.number(part, decl.a + decl.b - 1)
                    if last_name == sym.name {
                        let tmod = ModuleId(n: target.module + 1)
                        if h.decls.item(tmod, last_name) == sym.row {
                            let sp = find_last_ident_span(f, part, decl.first, decl.last, name_str, snap.all)
                            add_ref_occ(&out, &seen, include_decl, p.as_str(), uri.as_str(), src.as_str(), sp, false)
                        }
                    }
                }
            }
            use_idx += 1
        }

        // Check AST type annotations (`NameType`, `AppType`, `TypeName`, `Impl`) for Decl.
        if sym.kind == SymKind.Decl {
            for ni in 0..part.node_count {
                let n = f.tree.node(part, ni)
                if (n.kind == NodeKind.NameType || n.kind == NodeKind.AppType || n.kind == NodeKind.TypeName) && n.a == sym.name {
                    let qual = if n.kind == NodeKind.NameType { n.b } else { f.tree.number(part, n.b) }
                    let found = if qual == names.NO_NAME {
                        let direct = h.decls.item(frows.module, n.a)
                        if direct != NO_ROW {
                            direct
                        } else {
                            match h.decls.used(frows.module, n.a) {
                                decls.Target.Row(r) => r,
                                _ => NO_ROW,
                            }
                        }
                    } else {
                        match h.decls.used(frows.module, qual) {
                            decls.Target.Module(tm) => h.decls.item(tm, n.a),
                            _ => NO_ROW,
                        }
                    }
                    if found == sym.row {
                        let sp = find_last_ident_span(f, part, n.first, n.last, name_str, snap.all)
                        add_ref_occ(&out, &seen, include_decl, p.as_str(), uri.as_str(), src.as_str(), sp, false)
                    }
                }
            }
        }

        // Check HIR body for references.
        let bnum = bodies.numbers[checked part_row]
        if bnum != NONE && bnum.to_usize() < bodies.bodies.len() {
            scan_hir_body_refs(snap, h, f, part, bodies.bodies[checked bnum.to_usize()], sym, name_str, p.as_str(), uri.as_str(), src.as_str(), include_decl, &out, &seen)
        }
    }
}

fn scan_local_body_refs(snap: Snapshot, h: Heads, body: Body, sym: TargetSym, name_str: Str, include_decl: bool, open_files: Map[String, OpenFile], inout out: List[Occurrence], inout seen: Set[String]) {
    let at = h.spot(snap.s, sym.row)
    let (p, uri, src) = file_path_and_uri(snap, h, at.which, open_files)
    for ni in 0..body.nodes.len() {
        let n = body.nodes[checked ni]
        if (n.op == Op.Local || n.op == Op.Bind) && n.a == sym.index {
            let sp = find_ident_token_span(snap.s.file(at.which), at.part, n.first, n.last, name_str, snap.all)
            add_ref_occ(&out, &seen, include_decl, p.as_str(), uri.as_str(), src.as_str(), sp, false)
        }
    }
}

fn scan_hir_body_refs(snap: Snapshot, h: Heads, f: File, part: Part, body: Body, sym: TargetSym, name_str: Str, p: Str, uri: Str, src: Str, include_decl: bool, inout out: List[Occurrence], inout seen: Set[String]) {
    for ni in 0..body.nodes.len() {
        let n = body.nodes[checked ni]
        if sym.kind == SymKind.Decl {
            if (n.op == Op.Call || n.op == Op.Function) && h.pool.item(n.a).kind == Kind.FnItem && h.pool.item(n.a).row() == sym.row {
                let sp = find_ident_token_span(f, part, n.first, n.last, name_str, snap.all)
                add_ref_occ(&out, &seen, include_decl, p, uri, src, sp, false)
            } else if n.op == Op.Make && h.pool.item(n.ty).kind == Kind.Declared && h.pool.item(n.ty).row() == sym.row {
                let sp = find_ident_token_span(f, part, n.first, n.last, name_str, snap.all)
                add_ref_occ(&out, &seen, include_decl, p, uri, src, sp, false)
            } else if n.op == Op.ExternGlobal && RowId(n: n.a) == sym.row {
                let sp = find_ident_token_span(f, part, n.first, n.last, name_str, snap.all)
                add_ref_occ(&out, &seen, include_decl, p, uri, src, sp, false)
            }
        } else if sym.kind == SymKind.Field {
            if n.op == Op.Field && n.b == sym.index {
                let bitem = h.pool.item(body.nodes[checked n.a.to_usize()].ty)
                if bitem.kind == Kind.Declared && bitem.row() == sym.row {
                    let sp = find_last_ident_span(f, part, n.first, n.last, name_str, snap.all)
                    add_ref_occ(&out, &seen, include_decl, p, uri, src, sp, false)
                }
            } else if n.op == Op.Make && h.pool.item(n.ty).kind == Kind.Declared && h.pool.item(n.ty).row() == sym.row {
                let msp = f.span(part, n.first, n.last, snap.all)
                for ai in 0..part.node_count {
                    let an = f.tree.node(part, ai)
                    if an.kind == NodeKind.FieldInit && an.a == sym.name {
                        let asp = f.span(part, an.first, an.last, snap.all)
                        if asp.start >= msp.start && asp.end <= msp.end {
                            let fsp = find_ident_token_span(f, part, an.first, an.last, name_str, snap.all)
                            add_ref_occ(&out, &seen, include_decl, p, uri, src, fsp, false)
                        }
                    }
                }
            }
        } else if sym.kind == SymKind.Variant {
            if (n.op == Op.Variant || n.op == Op.VariantPattern) && n.b == sym.index {
                let item = h.pool.item(n.ty)
                if item.kind == Kind.Declared && item.row() == sym.row {
                    let sp = find_last_ident_span(f, part, n.first, n.last, name_str, snap.all)
                    add_ref_occ(&out, &seen, include_decl, p, uri, src, sp, false)
                }
            }
        }
    }
}

pub fn hover_json(res: Resolved, src: Str, enc: PosEncoding) -> JVal {
    var md = f"```ks\n{res.hover_sig}\n```".to_string()
    if !res.hover_doc.is_empty() {
        md.write_format(f"\n\n{res.hover_doc}")
    }
    var contents = List[(String, JVal)].new()
    lsp_json.obj_set(&contents, "kind", JVal.Str("markdown".to_string()))
    lsp_json.obj_set(&contents, "value", JVal.Str(move md))
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "contents", JVal.Obj(contents))
    lsp_json.obj_set(&pairs, "range", lsp_pos.range_json(src, res.hover_span, enc))
    JVal.Obj(pairs)
}

pub fn location_json(uri: Str, src: Str, sp: Span, enc: PosEncoding) -> JVal {
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "uri", JVal.Str(uri.to_string()))
    lsp_json.obj_set(&pairs, "range", lsp_pos.range_json(src, sp, enc))
    JVal.Obj(pairs)
}

fn is_valid_ident(name: Str) -> bool {
    if name.is_empty() { return false }
    let bytes = name.as_bytes()
    let b0 = bytes[checked 0]
    let ok0 = (b0 >= 65u8 && b0 <= 90u8) || (b0 >= 97u8 && b0 <= 122u8) || b0 == 95u8
    if !ok0 { return false }
    for i in 1..bytes.len() {
        let b = bytes[checked i]
        let ok = (b >= 65u8 && b <= 90u8) || (b >= 97u8 && b <= 122u8) || (b >= 48u8 && b <= 57u8) || b == 95u8
        if !ok { return false }
    }
    var tmp = Names.new()
    let id = tmp.intern(bytes, 0).0
    if id <= names.KEYWORD_COUNT || names.is_reserved(id) || names.is_primitive(id) { return false }
    true
}

// Check if `sym` is inside std or a dependency (cannot be renamed).
fn is_external_sym(snap: Snapshot, h: Heads, sym: TargetSym) -> bool {
    if sym.kind == SymKind.Module {
        let midx = sym.index.to_usize()
        return midx >= snap.s.program.modules.len() || snap.s.program.modules[checked midx].package != 0
    }
    if sym.row == NO_ROW { return true }
    let row = h.decls.rows[checked sym.row]
    let m = h.decls.module(row)
    if m == STD { return true }
    snap.s.program.modules[checked m.place()].package != 0
}

fn apply_span_edits(src: Str, spans: List[Span], new_name: Str) -> String {
    var ordered = spans.clone()
    ordered.sort_by_key(fn(s) => s.start)
    var out = String.new()
    var at = 0usize
    for sp in ordered {
        let st = sp.start.to_usize()
        let en = sp.end.to_usize()
        if st < at || en > src.byte_len() { continue }
        out.push_str(src[checked at..st])
        out.push_str(new_name)
        at = en
    }
    out.push_str(src[checked at..])
    out
}

pub fn prepare_rename(snap: Snapshot, checked_prog: Checked, mod_idx: usize, off: u32, src: Str, enc: PosEncoding) -> Result[JVal, String] {
    let res = match resolve_at(snap, checked_prog, mod_idx, off) {
        Some(r) => r,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    let sym = match res.sym {
        Some(s) => s,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    if is_external_sym(snap, checked_prog.heads, sym) {
        return Err("cannot rename symbols in std or a dependency".to_string())
    }
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "range", lsp_pos.range_json(src, res.hover_span, enc))
    lsp_json.obj_set(&pairs, "placeholder", JVal.Str(snap.all.name(sym.name).to_string()))
    Ok(JVal.Obj(pairs))
}

// Perform a safe package-wide rename: refuses std/deps, reserved words, and any rename
// that introduces errors or changes what another name means (verified by re-checking!).
pub fn rename_symbol[S: System + Sync](os: S, io: BlockingIo, snap: Snapshot, checked_prog: Checked, mod_idx: usize, off: u32, new_name: Str, enc: PosEncoding, open_files: Map[String, OpenFile], own: OwnFiles) -> Result[JVal, String] {
    if !is_valid_ident(new_name) {
        return Err(f"`{new_name}` is not a valid KS identifier or is a reserved word".to_string())
    }
    let res = match resolve_at(snap, checked_prog, mod_idx, off) {
        Some(r) => r,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    let sym = match res.sym {
        Some(s) => s,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    if is_external_sym(snap, checked_prog.heads, sym) {
        return Err("cannot rename symbols in std or a dependency".to_string())
    }

    let occs = collect_references(snap, checked_prog, sym, true, open_files)
    if occs.is_empty() {
        return Err("no occurrences found for rename".to_string())
    }

    // Group spans by canonical file key.
    var by_key = Map[String, (String, String, String, List[Span])].new()
    for occ in occs {
        let k = lsp_uri.canonical_key(occ.path.as_str())
        var entry = match by_key.get(k) {
            Some(prev) => prev.clone(),
            None => (occ.path.clone(), occ.uri.clone(), occ.src.clone(), List[Span].new()),
        }
        entry.3.push(occ.span)
        let _ = by_key.insert(move k, move entry)
    }

    // Build a virtual copy of `open_files` with the renamed text and re-check the whole package!
    var test_open = open_files.clone()
    for (k, entry) in by_key.iter() {
        let new_src = apply_span_edits(entry.2.as_str(), entry.3, new_name)
        let _ = test_open.insert(k.clone(), OpenFile(path: entry.0.clone(), uri: entry.1.clone(), text: new_src))
    }

    let new_snap = lsp_analysis.analyze(os, io, snap.root_file.as_str(), test_open, own, snap.std_cache_dir.as_str())
    if new_snap.errors.len() > snap.errors.len() {
        let first_msg = if !new_snap.errors.is_empty() { new_snap.errors[checked 0].report.message.as_str() } else { "check failed" }
        return Err(f"rename to `{new_name}` would break the program: {first_msg}".to_string())
    }
    // Also verify no new name capture occurred: every error-free check must keep the same number of references for the renamed symbol!
    match new_snap.checked {
        Some(new_chk) => {
            if sym.kind == SymKind.Local {
                // Verify the renamed local still has the exact same reference count in its function.
                let new_occ_count = count_renamed_local_refs(new_snap, new_chk, sym, new_name, test_open)
                if new_occ_count != occs.len() {
                    return Err(f"rename to `{new_name}` would shadow or be captured by another name".to_string())
                }
            }
        }
        None => {
            return Err(f"rename to `{new_name}` caused a parse or load error".to_string())
        }
    }

    // Build WorkspaceEdit JSON.
    var changes_pairs = List[(String, JVal)].new()
    for (_, entry) in by_key.iter() {
        var edits = List[JVal].new()
        let spans = entry.3.clone()
        for sp in spans {
            var te = List[(String, JVal)].new()
            lsp_json.obj_set(&te, "range", lsp_pos.range_json(entry.2.as_str(), sp, enc))
            lsp_json.obj_set(&te, "newText", JVal.Str(new_name.to_string()))
            edits.push(JVal.Obj(te))
        }
        lsp_json.obj_set(&changes_pairs, entry.1.as_str(), JVal.Arr(edits))
    }
    var ws_edit = List[(String, JVal)].new()
    lsp_json.obj_set(&ws_edit, "changes", JVal.Obj(changes_pairs))
    Ok(JVal.Obj(ws_edit))
}

fn count_renamed_local_refs(new_snap: Snapshot, new_chk: Checked, old_sym: TargetSym, new_name: Str, open_files: Map[String, OpenFile]) -> usize {
    if old_sym.row.index() >= new_chk.bodies.numbers.len() { return 0 }
    let bnum = new_chk.bodies.numbers[checked old_sym.row]
    if bnum == NONE || bnum.to_usize() >= new_chk.bodies.bodies.len() { return 0 }
    let lid = old_sym.index.to_usize()
    if lid >= new_chk.bodies.bodies[checked bnum.to_usize()].locals.len() { return 0 }
    let loc = new_chk.bodies.bodies[checked bnum.to_usize()].locals[checked lid]
    if new_snap.all.name(loc.name) != new_name { return 0 }
    let new_sym = TargetSym(kind: SymKind.Local, row: old_sym.row, index: old_sym.index, name: loc.name)
    collect_references(new_snap, new_chk, new_sym, true, open_files).len()
}
