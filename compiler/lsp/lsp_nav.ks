// LSP hover, go-to-definition, find-references, prepareRename, and safe rename (A1).
// All symbol locations and targets come strictly from the checker-recorded `SymIndex`
// (`Bodies.syms`), with rename verified by re-checking and comparing both symbol tables.

use base.errors.Span
use base.ids.FileId
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.body.check_bodies.Bodies
use check.body.check_bodies.BodyState
use check.body.hir
use check.body.sym_index.SymEntry
use check.body.sym_index.SymIndex
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use check.check_program.Checked
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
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
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

pub type Resolved {
    pub sym: Option[SymTarget],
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
    let _ = lines.pop()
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

// Helper used by `lsp_symbols.ks` to locate the declaration's own identifier token.
pub fn find_ident_token_span(file: File, part: Part, first: u32, last: u32, want: Str, all: Names) -> Span {
    if want.is_empty() { return file.span(part, first, last, all) }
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
    file.span(part, first, last, all)
}

pub fn file_path_and_uri(snap: Snapshot, h: Heads, fid: FileId, open_files: Map[String, OpenFile]) -> (String, String, String) {
    let std_len = snap.s.std.len()
    if fid.index() < std_len {
        let std_name = snap.s.std[checked fid.index()].name.clone()
        let cache_path = if std_name.ends_with(".ks") {
            f"{snap.std_cache_dir}/{std_name}".to_string()
        } else {
            f"{snap.std_cache_dir}/{std_name}.ks".to_string()
        }
        let uri = lsp_uri.path_to_uri(cache_path.as_str())
        let src = snap.s.std[checked fid.index()].file.src.clone()
        return (cache_path, uri, src)
    }
    let midx = fid.index() - std_len
    let p = snap.s.program.modules[checked midx].path.clone()
    let key = lsp_uri.canonical_key(p.as_str())
    let uri = match open_files.get(key) {
        Some(of) => of.uri.clone(),
        None => lsp_uri.path_to_uri(p.as_str()),
    }
    let src = snap.s.program.modules[checked midx].file.src.clone()
    (p, uri, src)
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
                let sp = f.span(at.part, gn.first, gn.last, all)
                out.push_str(f.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()].trim())
            }
            out.push(']')
        }
        out.push('(')
        let (p_at, p_cnt) = f.tree.inside(at.part, at.decl)
        for i in 0..p_cnt {
            if i > 0 { out.push_str(", ") }
            let pn = f.tree.node(at.part, f.tree.number(at.part, p_at + i))
            let sp = f.span(at.part, pn.first, pn.last, all)
            out.push_str(f.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()].trim())
        }
        out.push(')')
        let res_node = if row.kind == NodeKind.ExternFn { f.tree.number(at.part, at.decl.b + 1) } else { f.tree.number(at.part, at.decl.b + 1) }
        if res_node != NONE {
            let rn = f.tree.node(at.part, res_node)
            let sp = f.span(at.part, rn.first, rn.last, all)
            let rt = f.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()].trim()
            if !rt.is_empty() && rt != "()" {
                out.push_str(" -> ")
                out.push_str(rt)
            }
        }
        return out
    }
    if row.kind == NodeKind.Type {
        out.push_str("type ")
        out.push_str(name)
        return out
    }
    if row.kind == NodeKind.Enum {
        out.push_str("enum ")
        out.push_str(name)
        return out
    }
    if row.kind == NodeKind.Trait {
        out.push_str("trait ")
        out.push_str(name)
        return out
    }
    if row.kind == NodeKind.ComptimeLet {
        out.push_str("comptime let ")
        out.push_str(name)
        let types = h.of(row_id)
        if !types.is_empty() {
            out.push_str(": ")
            h.push_type(types[checked 0], NO_ROW, s, all, &out)
        }
        return out
    }
    if row.kind == NodeKind.ExternLet {
        out.push_str("extern let ")
        out.push_str(name)
        let types = h.of(row_id)
        if !types.is_empty() {
            out.push_str(": ")
            h.push_type(types[checked 0], NO_ROW, s, all, &out)
        }
        return out
    }
    out.push_str(name)
    out
}

fn decl_doc(snap: Snapshot, h: Heads, row: RowId) -> String {
    let at = h.spot(snap.s, row)
    let f_src = snap.s.file(at.which).src.as_str()
    let sp = snap.s.file(at.which).span(at.part, at.decl.first, at.decl.last, snap.all)
    doc_comment_above(f_src, sp.start)
}

fn field_doc_and_sig(snap: Snapshot, h: Heads, f: File, trow: RowId, fidx: u32) -> (String, String) {
    let at = h.spot(snap.s, trow)
    let (from, count) = f.tree.inside(at.part, at.decl)
    if fidx >= count { return (String.new(), String.new()) }
    let fn_node = f.tree.node(at.part, f.tree.number(at.part, from + fidx))
    let fname = snap.all.name(fn_node.a)
    var sig = f"{fname}: ".to_string()
    let ftypes = h.of(trow)
    if fidx.to_usize() < ftypes.len() {
        h.push_type(ftypes[checked fidx.to_usize()], NO_ROW, snap.s, snap.all, &sig)
    }
    let doc = doc_comment_above(f.src.as_str(), f.span(at.part, fn_node.first, fn_node.last, snap.all).start)
    (sig, doc)
}

fn variant_doc_and_sig(snap: Snapshot, h: Heads, f: File, erow: RowId, vidx: u32) -> (String, String) {
    let at = h.spot(snap.s, erow)
    let (from, count) = f.tree.inside(at.part, at.decl)
    if vidx >= count { return (String.new(), String.new()) }
    let vn = f.tree.node(at.part, f.tree.number(at.part, from + vidx))
    let vname = snap.all.name(vn.a)
    let ename = snap.all.name(h.decls.rows[checked erow].name)
    let doc = doc_comment_above(f.src.as_str(), f.span(at.part, vn.first, vn.last, snap.all).start)
    (f"{ename}.{vname}".to_string(), doc)
}

// Find the exact `SymEntry` under byte offset `off` in `fid` from the checker symbol index.
fn find_entry_at(syms: SymIndex, fid: FileId, off: u32) -> Option[SymEntry] {
    var best: Option[SymEntry] = None
    var best_len = 0xFFFF_FFFFu32
    var best_exact = false
    for e in syms.entries {
        if e.file != fid { continue }
        if off >= e.start && off <= e.end {
            let exact = off < e.end
            let len = e.end - e.start
            if (exact && !best_exact) || (exact == best_exact && len <= best_len) {
                best = Some(e)
                best_len = len
                best_exact = exact
            }
        }
    }
    best
}

pub fn resolve_at(snap: Snapshot, chk: Checked, mod_idx: usize, off: u32) -> Option[Resolved] {
    let fid = snap.s.file_of_module(mod_idx)
    let entry = find_entry_at(chk.bodies.syms, fid, off)?
    let sym = entry.target
    let sp = Span(start: entry.start, end: entry.end)
    resolve_sym_hover(snap, chk.heads, chk.bodies, sym, sp)
}

fn resolve_sym_hover(snap: Snapshot, h: Heads, bodies: Bodies, sym: SymTarget, sp: Span) -> Option[Resolved] {
    match sym.kind {
        SymKind.Local => {
            var sig = String.new()
            let lname = snap.all.name(sym.name)
            if sym.row != NO_ROW && sym.row.index() < bodies.numbers.len() {
                let bnum = bodies.numbers[checked sym.row]
                if bnum != NONE && bnum.to_usize() < bodies.bodies.len() {
                    let lid = sym.index.to_usize()
                    if lid < bodies.bodies[checked bnum.to_usize()].locals.len() {
                        let loc = bodies.bodies[checked bnum.to_usize()].locals[checked lid]
                        let kw = if loc.flags & hir.IS_VAR != 0 { "var" } else { "let" }
                        sig = f"{kw} {lname}: ".to_string()
                        h.push_type(loc.ty, NO_ROW, snap.s, snap.all, &sig)
                    }
                }
            }
            if sig.is_empty() { sig = f"let {lname}".to_string() }
            Some(Resolved(sym: Some(sym), hover_sig: sig, hover_doc: String.new(), hover_span: sp))
        }
        SymKind.Decl => {
            if sym.row == NO_ROW { return None }
            let sig = format_row_signature(h, snap.s, sym.row, snap.all)
            let doc = decl_doc(snap, h, sym.row)
            Some(Resolved(sym: Some(sym), hover_sig: sig, hover_doc: doc, hover_span: sp))
        }
        SymKind.Field => {
            if sym.row == NO_ROW { return None }
            let at = h.spot(snap.s, sym.row)
            let (sig, doc) = field_doc_and_sig(snap, h, snap.s.file(at.which), sym.row, sym.index)
            Some(Resolved(sym: Some(sym), hover_sig: sig, hover_doc: doc, hover_span: sp))
        }
        SymKind.Variant => {
            if sym.row == NO_ROW { return None }
            let at = h.spot(snap.s, sym.row)
            let (sig, doc) = variant_doc_and_sig(snap, h, snap.s.file(at.which), sym.row, sym.index)
            Some(Resolved(sym: Some(sym), hover_sig: sig, hover_doc: doc, hover_span: sp))
        }
        SymKind.Module => {
            let midx = sym.index.to_usize()
            let mname = if midx < snap.s.program.modules.len() { snap.s.program.modules[checked midx].name.as_str() } else { snap.all.name(sym.name) }
            Some(Resolved(sym: Some(sym), hover_sig: f"mod {mname}".to_string(), hover_doc: String.new(), hover_span: sp))
        }
        SymKind.GenericParam => {
            let gname = snap.all.name(sym.name)
            Some(Resolved(sym: Some(sym), hover_sig: f"type parameter {gname}".to_string(), hover_doc: String.new(), hover_span: sp))
        }
    }
}

pub fn definition_location(snap: Snapshot, chk: Checked, sym: SymTarget, open_files: Map[String, OpenFile]) -> Option[(String, String, Span)] {
    definition_location_in(snap, chk.heads, chk.bodies.syms, sym, open_files)
}

fn definition_location_in(snap: Snapshot, h: Heads, syms: SymIndex, sym: SymTarget, open_files: Map[String, OpenFile]) -> Option[(String, String, Span)] {
    // 1. Check recorded declaration entry in `syms` first (covers all package-0 symbols, locals, generics, fields, variants).
    for e in syms.entries {
        if e.is_decl && e.target == sym {
            let (_, uri, src) = file_path_and_uri(snap, h, e.file, open_files)
            return Some((uri, src, Span(start: e.start, end: e.end)))
        }
    }
    // 2. Module target: jump to start of module file.
    if sym.kind == SymKind.Module {
        let midx = sym.index.to_usize()
        if midx >= snap.s.program.modules.len() { return None }
        let fid = snap.s.file_of_module(midx)
        let (_, uri, src) = file_path_and_uri(snap, h, fid, open_files)
        return Some((uri, src, Span(start: 0, end: 0)))
    }
    // 3. Std or dependency declarations (not recorded in program `syms`): resolve via `h.spot` -> read-only std cache!
    if sym.row == NO_ROW { return None }
    let at = h.spot(snap.s, sym.row)
    let (_, uri, src) = file_path_and_uri(snap, h, at.which, open_files)
    let name = if sym.name == names.NO_NAME { "" } else { snap.all.name(sym.name) }
    let sp = find_ident_token_span(snap.s.file(at.which), at.part, at.decl.first, at.decl.last, name, snap.all)
    Some((uri, src, sp))
}

// Collect all references to `sym` across package 0 directly from the checker `SymIndex`.
pub fn collect_references(snap: Snapshot, chk: Checked, sym: SymTarget, include_decl: bool, open_files: Map[String, OpenFile]) -> List[Occurrence] {
    collect_references_in(snap, chk.heads, chk.bodies.syms, sym, include_decl, open_files)
}

fn collect_references_in(snap: Snapshot, h: Heads, syms: SymIndex, sym: SymTarget, include_decl: bool, open_files: Map[String, OpenFile]) -> List[Occurrence] {
    var out = List[Occurrence].new()
    let std_len = snap.s.std.len()
    for e in syms.entries {
        if e.target != sym { continue }
        if e.is_decl && !include_decl { continue }
        if e.file.index() < std_len { continue }
        let midx = e.file.index() - std_len
        if midx >= snap.s.program.modules.len() || snap.s.program.modules[checked midx].package != 0 { continue }
        let (p, uri, src) = file_path_and_uri(snap, h, e.file, open_files)
        out.push(Occurrence(path: p, uri: uri, src: src, span: Span(start: e.start, end: e.end), is_decl: e.is_decl))
    }
    out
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

fn is_external_sym(snap: Snapshot, h: Heads, sym: SymTarget) -> bool {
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

// Ensure every part of package 0 was checked without errors before allowing rename.
fn package_fully_checked(snap: Snapshot, chk: Checked) -> Result[(), String] {
    if !snap.errors.is_empty() {
        return Err("cannot rename while the package has errors".to_string())
    }
    for i in 0..chk.bodies.states.len() {
        let rid = RowId(n: i.wrapping_to_u32())
        let row = chk.heads.decls.rows[checked rid]
        let m = chk.heads.decls.module(row)
        if m == STD { continue }
        if snap.s.program.modules[checked m.place()].package != 0 { continue }
        let st = chk.bodies.states[checked rid]
        if st == BodyState.Wrong || st == BodyState.Open {
            return Err("cannot rename because part of the package could not be checked".to_string())
        }
    }
    Ok(())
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

// Shift an old byte span `(start, end)` by the cumulative delta of `edits` in that file.
fn shift_span(start: u32, end: u32, edits: List[Span], new_len: i64) -> (u32, u32) {
    var ds = 0i64
    var de = 0i64
    for ed in edits {
        let delta = new_len - (ed.end.to_i64() - ed.start.to_i64())
        if ed.end <= start {
            ds += delta
            de += delta
        } else if ed.start == start && ed.end == end {
            de += delta
        }
    }
    ((start.to_i64() + ds).wrapping_to_u32(), (end.to_i64() + de).wrapping_to_u32())
}

// Compare old vs new `SymIndex` after rename: every symbol occurrence in package 0 must sit at
// its matching shifted position and resolve to the same target (except `renamed_sym`'s own name).
fn verify_syms_proof(old_snap: Snapshot, old_chk: Checked, new_snap: Snapshot, new_chk: Checked, renamed_sym: SymTarget, new_name: Str, edits_by_key: Map[String, (String, String, String, List[Span])]) -> Result[(), String] {
    let old_std_len = old_snap.s.std.len()
    let new_std_len = new_snap.s.std.len()
    let new_len = new_name.byte_len().wrapping_to_i64()

    // Index new entries by `(canonical_file_key, start, end)`.
    var new_map = Map[String, SymEntry].new()
    for ne in new_chk.bodies.syms.entries {
        if ne.file.index() < new_std_len { continue }
        let midx = ne.file.index() - new_std_len
        if midx >= new_snap.s.program.modules.len() || new_snap.s.program.modules[checked midx].package != 0 { continue }
        let fk = lsp_uri.canonical_key(new_snap.s.program.modules[checked midx].path.as_str())
        let k = f"{fk}:{ne.start}:{ne.end}".to_string()
        let _ = new_map.insert(move k, ne)
    }

    for oe in old_chk.bodies.syms.entries {
        if oe.file.index() < old_std_len { continue }
        let midx = oe.file.index() - old_std_len
        if midx >= old_snap.s.program.modules.len() || old_snap.s.program.modules[checked midx].package != 0 { continue }
        let fk = lsp_uri.canonical_key(old_snap.s.program.modules[checked midx].path.as_str())
        let (ns, ne) = match edits_by_key.get(fk) {
            Some(entry) => shift_span(oe.start, oe.end, entry.3, new_len),
            None => (oe.start, oe.end),
        }
        let k = f"{fk}:{ns}:{ne}".to_string()
        let found = match new_map.get(k) {
            Some(v) => v,
            None => {
                let oname = old_snap.all.name(oe.target.name)
                return Err(f"rename to `{new_name}` would break resolution of `{oname}`".to_string())
            }
        }
        if found.target.kind != oe.target.kind {
            let oname = old_snap.all.name(oe.target.name)
            return Err(f"rename to `{new_name}` would change what `{oname}` means".to_string())
        }
        if oe.target == renamed_sym {
            if new_snap.all.name(found.target.name) != new_name {
                return Err(f"rename to `{new_name}` was captured by another symbol".to_string())
            }
            if oe.target.kind == SymKind.Local && found.target.index != oe.target.index {
                return Err(f"rename to `{new_name}` would shadow or be captured by another local".to_string())
            }
        } else {
            let old_tname = old_snap.all.name(oe.target.name)
            let new_tname = new_snap.all.name(found.target.name)
            if old_tname != new_tname || found.target.index != oe.target.index {
                return Err(f"rename to `{new_name}` would change what `{old_tname}` means".to_string())
            }
        }
    }
    Ok(())
}

pub fn prepare_rename(snap: Snapshot, chk: Checked, mod_idx: usize, off: u32, src: Str, enc: PosEncoding) -> Result[JVal, String] {
    package_fully_checked(snap, chk)?
    let res = match resolve_at(snap, chk, mod_idx, off) {
        Some(r) => r,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    let sym = match res.sym {
        Some(s) => s,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    if is_external_sym(snap, chk.heads, sym) {
        return Err("cannot rename symbols in std or a dependency".to_string())
    }
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "range", lsp_pos.range_json(src, res.hover_span, enc))
    lsp_json.obj_set(&pairs, "placeholder", JVal.Str(snap.all.name(sym.name).to_string()))
    Ok(JVal.Obj(pairs))
}

pub fn rename_symbol[S: System + Sync](os: S, io: BlockingIo, snap: Snapshot, chk: Checked, mod_idx: usize, off: u32, new_name: Str, enc: PosEncoding, open_files: Map[String, OpenFile], own: OwnFiles, supports_rename_file: bool) -> Result[JVal, String] {
    if !is_valid_ident(new_name) {
        return Err(f"`{new_name}` is not a valid KS identifier or is a reserved word".to_string())
    }
    package_fully_checked(snap, chk)?
    let res = match resolve_at(snap, chk, mod_idx, off) {
        Some(r) => r,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    let sym = match res.sym {
        Some(s) => s,
        None => return Err("no renameable symbol at cursor".to_string()),
    }
    if is_external_sym(snap, chk.heads, sym) {
        return Err("cannot rename symbols in std or a dependency".to_string())
    }

    // Module rename: requires client `documentChanges` + `resourceOperations: ["rename"]`.
    if sym.kind == SymKind.Module {
        if !supports_rename_file {
            return Err("client does not support file rename operations; cannot rename module".to_string())
        }
        let target_midx = sym.index.to_usize()
        let old_path = snap.s.program.modules[checked target_midx].path.replaced("\\", "/")
        let old_uri = lsp_uri.path_to_uri(old_path.as_str())
        let parent = match old_path.rsplit_once("/") {
            Some((p, _)) => p.to_string(),
            None => String.new(),
        }
        let new_path = if parent.is_empty() { f"{new_name}.ks".to_string() } else { f"{parent}/{new_name}.ks".to_string() }
        if io.exists(new_path.as_str()) {
            return Err(f"cannot rename module: `{new_path}` already exists".to_string())
        }
        let new_uri = lsp_uri.path_to_uri(new_path.as_str())
        let occs = collect_references(snap, chk, sym, true, open_files)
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
        var doc_changes = List[JVal].new()
        for (_, entry) in by_key.iter() {
            var edits = List[JVal].new()
            let spans = entry.3.clone()
            for sp in spans {
                var te = List[(String, JVal)].new()
                lsp_json.obj_set(&te, "range", lsp_pos.range_json(entry.2.as_str(), sp, enc))
                lsp_json.obj_set(&te, "newText", JVal.Str(new_name.to_string()))
                edits.push(JVal.Obj(te))
            }
            var td = List[(String, JVal)].new()
            lsp_json.obj_set(&td, "uri", JVal.Str(entry.1.clone()))
            lsp_json.obj_set(&td, "version", JVal.Null)
            var tde = List[(String, JVal)].new()
            lsp_json.obj_set(&tde, "textDocument", JVal.Obj(td))
            lsp_json.obj_set(&tde, "edits", JVal.Arr(edits))
            doc_changes.push(JVal.Obj(tde))
        }
        var ren_op = List[(String, JVal)].new()
        lsp_json.obj_set(&ren_op, "kind", JVal.Str("rename".to_string()))
        lsp_json.obj_set(&ren_op, "oldUri", JVal.Str(old_uri))
        lsp_json.obj_set(&ren_op, "newUri", JVal.Str(new_uri))
        doc_changes.push(JVal.Obj(ren_op))

        var ws_edit = List[(String, JVal)].new()
        lsp_json.obj_set(&ws_edit, "documentChanges", JVal.Arr(doc_changes))
        return Ok(JVal.Obj(ws_edit))
    }

    let occs = collect_references(snap, chk, sym, true, open_files)
    if occs.is_empty() {
        return Err("no occurrences found for rename".to_string())
    }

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

    // Build virtual edited package and re-check with symbol recording to PROVE rename safety!
    var test_open = open_files.clone()
    for (k, entry) in by_key.iter() {
        let new_src = apply_span_edits(entry.2.as_str(), entry.3, new_name)
        let _ = test_open.insert(k.clone(), OpenFile(path: entry.0.clone(), uri: entry.1.clone(), text: new_src))
    }

    let new_snap = lsp_analysis.analyze(os, io, snap.root_file.as_str(), test_open, own, snap.std_cache_dir.as_str())
    if !new_snap.errors.is_empty() {
        let first_msg = new_snap.errors[checked 0].report.message.as_str()
        return Err(f"rename to `{new_name}` would break the program: {first_msg}".to_string())
    }
    match new_snap.checked {
        Some(new_chk) => {
            verify_syms_proof(snap, chk, new_snap, new_chk, sym, new_name, by_key)?
        }
        None => {
            return Err(f"rename to `{new_name}` caused a parse or load error".to_string())
        }
    }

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
