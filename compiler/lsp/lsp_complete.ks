// LSP completion and signature help via compiler placeholder probe (`__ks_lsp_probe__`).
// Works on unfinished code like `p.`, `mod.`, `foo(`, and `foo(a, ` by injecting a
// placeholder identifier at the cursor and running the real KS type-checker probe.

use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.body.probe.ProbeKind
use check.body.probe.ProbeResult
use check.check_program.Checked
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Heads
use check.ty.check_types.Kind
use driver.own_files.OwnFiles
use driver.system.System
use lsp.lsp_analysis
use lsp.lsp_analysis.OpenFile
use lsp.lsp_analysis.Snapshot
use lsp.lsp_json
use lsp.lsp_json.JVal
use lsp.lsp_nav
use lsp.lsp_uri
use parse.files.File
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

comptime let PROBE_IDENT: Str = "__ks_lsp_probe__"

// LSP CompletionItemKind constants.
comptime let CK_METHOD: i64 = 2
comptime let CK_FUNCTION: i64 = 3
comptime let CK_FIELD: i64 = 5
comptime let CK_VARIABLE: i64 = 6
comptime let CK_INTERFACE: i64 = 8
comptime let CK_MODULE: i64 = 9
comptime let CK_ENUM: i64 = 13
comptime let CK_KEYWORD: i64 = 14
comptime let CK_ENUM_MEMBER: i64 = 20
comptime let CK_CONSTANT: i64 = 21
comptime let CK_STRUCT: i64 = 22

fn is_ident_byte(b: u8) -> bool {
    (b >= 65u8 && b <= 90u8) || (b >= 97u8 && b <= 122u8) || (b >= 48u8 && b <= 57u8) || b == 95u8
}

fn prefix_matches(label: Str, prefix_lower: Str) -> bool {
    if prefix_lower.is_empty() { return true }
    label.to_string().lowercased().starts_with(prefix_lower)
}

fn make_comp_item(label: Str, kind: i64, detail: Str, doc: Str) -> JVal {
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "label", JVal.Str(label.to_string()))
    lsp_json.obj_set(&pairs, "kind", JVal.Int(kind))
    if !detail.is_empty() {
        lsp_json.obj_set(&pairs, "detail", JVal.Str(detail.to_string()))
    }
    if !doc.is_empty() {
        var d = List[(String, JVal)].new()
        lsp_json.obj_set(&d, "kind", JVal.Str("markdown".to_string()))
        lsp_json.obj_set(&d, "value", JVal.Str(doc.to_string()))
        lsp_json.obj_set(&pairs, "documentation", JVal.Obj(d))
    }
    JVal.Obj(pairs)
}

fn decl_comp_kind(k: NodeKind) -> i64 {
    match k {
        NodeKind.Fn => CK_FUNCTION,
        NodeKind.ExternFn => CK_FUNCTION,
        NodeKind.Type => CK_STRUCT,
        NodeKind.Enum => CK_ENUM,
        NodeKind.Trait => CK_INTERFACE,
        NodeKind.ComptimeLet => CK_CONSTANT,
        NodeKind.ExternLet => CK_VARIABLE,
        _ => CK_VARIABLE,
    }
}

fn decl_doc(snap: Snapshot, h: Heads, row: RowId) -> String {
    let at = h.spot(snap.s, row)
    decl_doc_in(snap.s.file(at.which), at.part, at.decl.first, at.decl.last, snap.all)
}

fn decl_doc_in(f: File, part: Part, first: u32, last: u32, all: Names) -> String {
    lsp_nav.doc_comment_above(f.src.as_str(), f.span(part, first, last, all).start)
}

// Check if an `Impl` row's method takes `self`.
fn fn_has_self(h: Heads, snap: Snapshot, fn_row: RowId) -> bool {
    let at = h.spot(snap.s, fn_row)
    fn_has_self_in(snap.s.file(at.which), at.part, at.decl)
}

fn fn_has_self_in(f: File, part: Part, decl: Node) -> bool {
    let (from, count) = f.tree.inside(part, decl)
    if count == 0 { return false }
    let p0 = f.tree.node(part, f.tree.number(part, from))
    p0.kind == NodeKind.SelfParam || p0.kind == NodeKind.InoutSelfParam || p0.kind == NodeKind.MoveSelfParam || p0.kind == NodeKind.ComptimeSelfParam
}

// Check whether an `Impl` row targets `target_row` (declared type) or `target_ty` (primitive/slice/str).
fn impl_matches_target(h: Heads, snap: Snapshot, impl_row: RowId, target_row: RowId, target_ty: u32) -> bool {
    let row = h.decls.rows[checked impl_row]
    if target_row != NO_ROW {
        let tname = h.decls.rows[checked target_row].name
        return row.name == tname
    }
    if target_ty == NONE { return false }
    let name_str = if row.name != names.NO_NAME { snap.all.name(row.name) } else { "" }
    var tbuf = String.new()
    h.push_type(target_ty, NO_ROW, snap.s, snap.all, &tbuf)
    let ts = tbuf.as_str()
    if name_str == ts { return true }
    match ts.split_once("[") {
        Some((head, _)) => name_str == head,
        None => false,
    }
}

// Add fields of a `Type` row to completion list.
fn add_type_fields(snap: Snapshot, h: Heads, f: File, trow: RowId, same_mod: bool, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let at = h.spot(snap.s, trow)
    let (from, count) = f.tree.inside(at.part, at.decl)
    for i in 0..count {
        let fn_node = f.tree.node(at.part, f.tree.number(at.part, from + i))
        if fn_node.a == names.NO_NAME { continue }
        if !same_mod && fn_node.kind != NodeKind.PubFieldDef { continue }
        let fname = snap.all.name(fn_node.a)
        if !prefix_matches(fname, prefix_lower) { continue }
        if !seen.insert(fname.to_string()) { continue }
        let detail = if fn_node.b != NONE {
            let tn = f.tree.node(at.part, fn_node.b)
            let tsp = f.span(at.part, tn.first, tn.last, snap.all)
            f.src.as_str()[checked tsp.start.to_usize()..tsp.end.to_usize()].trim().to_string()
        } else {
            String.new()
        }
        let doc = lsp_nav.doc_comment_above(f.src.as_str(), f.span(at.part, fn_node.first, fn_node.last, snap.all).start)
        out.push(make_comp_item(fname, CK_FIELD, detail.as_str(), doc.as_str()))
    }
}

// Add enum variants of an `Enum` row to completion list.
fn add_enum_variants(snap: Snapshot, h: Heads, f: File, erow: RowId, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let at = h.spot(snap.s, erow)
    let (from, count) = f.tree.inside(at.part, at.decl)
    let ename = snap.all.name(h.decls.rows[checked erow].name)
    for i in 0..count {
        let vn = f.tree.node(at.part, f.tree.number(at.part, from + i))
        if vn.a == names.NO_NAME { continue }
        let vname = snap.all.name(vn.a)
        if !prefix_matches(vname, prefix_lower) { continue }
        if !seen.insert(vname.to_string()) { continue }
        let doc = lsp_nav.doc_comment_above(f.src.as_str(), f.span(at.part, vn.first, vn.last, snap.all).start)
        out.push(make_comp_item(vname, CK_ENUM_MEMBER, f"{ename}.{vname}".to_string().as_str(), doc.as_str()))
    }
}

// Add methods (if `want_self`) or associated functions (if `!want_self`) from all impls of `target_row`/`target_ty`.
fn add_impl_methods(snap: Snapshot, h: Heads, target_row: RowId, target_ty: u32, cur_mod: ModuleId, want_self: bool, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let n_rows = h.decls.rows.len()
    var i = 0usize
    while i < n_rows {
        let rid = RowId(n: i.wrapping_to_u32())
        let row = h.decls.rows[checked rid]
        if row.kind == NodeKind.Impl && impl_matches_target(h, snap, rid, target_row, target_ty) {
            let impl_mod = h.decls.module(row)
            let same_mod = impl_mod == cur_mod
            let at = h.spot(snap.s, rid)
            let mcnt = at.part.members.to_usize()
            for mi in 0..mcnt {
                let mrow_idx = i + 1 + mi
                if mrow_idx >= n_rows { break }
                let mrid = RowId(n: mrow_idx.wrapping_to_u32())
                let mrow = h.decls.rows[checked mrid]
                if mrow.kind != NodeKind.Fn || mrow.name == names.NO_NAME { continue }
                if !same_mod && (mrow.flags & decls.PUB) == 0 { continue }
                let has_self = fn_has_self(h, snap, mrid)
                if has_self != want_self { continue }
                let mname = snap.all.name(mrow.name)
                if !prefix_matches(mname, prefix_lower) { continue }
                if !seen.insert(mname.to_string()) { continue }
                let sig = lsp_nav.format_row_signature(h, snap.s, mrid, snap.all)
                let doc = decl_doc(snap, h, mrid)
                let kind = if want_self { CK_METHOD } else { CK_FUNCTION }
                out.push(make_comp_item(mname, kind, sig.as_str(), doc.as_str()))
            }
            i += 1 + mcnt
        } else {
            i += 1
        }
    }
}

fn add_module_decls(snap: Snapshot, h: Heads, target_mod: ModuleId, only_pub: bool, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let n_rows = h.decls.rows.len()
    var i = 0usize
    while i < n_rows {
        let rid = RowId(n: i.wrapping_to_u32())
        let row = h.decls.rows[checked rid]
        if row.kind == NodeKind.Impl || row.kind == NodeKind.Trait {
            let at = h.spot(snap.s, rid)
            let mcnt = at.part.members.to_usize()
            if row.kind == NodeKind.Trait && h.decls.module(row) == target_mod && row.name != names.NO_NAME {
                if !only_pub || (row.flags & decls.PUB) != 0 {
                    let tname = snap.all.name(row.name)
                    if prefix_matches(tname, prefix_lower) && seen.insert(tname.to_string()) {
                        let sig = lsp_nav.format_row_signature(h, snap.s, rid, snap.all)
                        let doc = decl_doc(snap, h, rid)
                        out.push(make_comp_item(tname, CK_INTERFACE, sig.as_str(), doc.as_str()))
                    }
                }
            }
            i += 1 + mcnt
            continue
        }
        if h.decls.module(row) == target_mod && row.kind != NodeKind.Use && row.name != names.NO_NAME {
            if !only_pub || (row.flags & decls.PUB) != 0 {
                let dname = snap.all.name(row.name)
                if prefix_matches(dname, prefix_lower) && seen.insert(dname.to_string()) {
                    let sig = lsp_nav.format_row_signature(h, snap.s, rid, snap.all)
                    let doc = decl_doc(snap, h, rid)
                    out.push(make_comp_item(dname, decl_comp_kind(row.kind), sig.as_str(), doc.as_str()))
                }
            }
        }
        i += 1
    }
}

fn add_keywords(prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let kws = [
        "let", "var", "fn", "pub", "type", "enum", "trait", "impl", "use",
        "if", "else", "match", "for", "while", "loop", "return", "break",
        "continue", "move", "inout", "comptime", "unsafe", "defer",
        "true", "false", "self", "in", "as",
    ]
    for kw in kws[..] {
        if prefix_matches(kw, prefix_lower) && seen.insert(kw.to_string()) {
            out.push(make_comp_item(kw, CK_KEYWORD, "", ""))
        }
    }
}

// Build `CompletionItem[]` JSON from a probed snapshot.
fn build_completion_items(snap: Snapshot, h: Heads, probe: ProbeResult, prefix: Str) -> JVal {
    var out = List[JVal].new()
    var seen = Set[String].new()
    let prefix_lower = prefix.to_string().lowercased()

    match probe.kind {
        ProbeKind.ValueMember => {
            let item = h.pool.item(probe.receiver_ty)
            if item.kind == Kind.Declared {
                let trow = item.row()
                let tmod = h.decls.module(h.decls.rows[checked trow])
                let same_mod = tmod == probe.module
                if h.decls.rows[checked trow].kind == NodeKind.Type {
                    let at = h.spot(snap.s, trow)
                    add_type_fields(snap, h, snap.s.file(at.which), trow, same_mod, prefix_lower.as_str(), &seen, &out)
                }
                add_impl_methods(snap, h, trow, probe.receiver_ty, probe.module, true, prefix_lower.as_str(), &seen, &out)
            } else {
                add_impl_methods(snap, h, NO_ROW, probe.receiver_ty, probe.module, true, prefix_lower.as_str(), &seen, &out)
            }
        }
        ProbeKind.TypeMember => {
            let trow = probe.target_row
            if trow != NO_ROW {
                let tkind = h.decls.rows[checked trow].kind
                if tkind == NodeKind.Enum {
                    let at = h.spot(snap.s, trow)
                    add_enum_variants(snap, h, snap.s.file(at.which), trow, prefix_lower.as_str(), &seen, &out)
                }
                add_impl_methods(snap, h, trow, NONE, probe.module, false, prefix_lower.as_str(), &seen, &out)
            }
        }
        ProbeKind.ModuleMember => {
            let only_pub = probe.target_module != probe.module
            add_module_decls(snap, h, probe.target_module, only_pub, prefix_lower.as_str(), &seen, &out)
        }
        ProbeKind.Scope => {
            // 1. Locals in scope.
            for loc in probe.locals {
                let lname = snap.all.name(loc.name)
                if !prefix_matches(lname, prefix_lower.as_str()) { continue }
                if !seen.insert(lname.to_string()) { continue }
                var tbuf = String.new()
                h.push_type(loc.ty, NO_ROW, snap.s, snap.all, &tbuf)
                out.push(make_comp_item(lname, CK_VARIABLE, tbuf.as_str(), ""))
            }
            // 2. Declarations in the current module.
            add_module_decls(snap, h, probe.module, false, prefix_lower.as_str(), &seen, &out)
            // 3. Imported modules and items (`use` lines of current module).
            let n_rows = h.decls.rows.len()
            for i in 0..n_rows {
                let rid = RowId(n: i.wrapping_to_u32())
                let row = h.decls.rows[checked rid]
                if h.decls.module(row) == probe.module && row.kind == NodeKind.Use && row.name != names.NO_NAME {
                    let uname = snap.all.name(row.name)
                    if !prefix_matches(uname, prefix_lower.as_str()) { continue }
                    if !seen.insert(uname.to_string()) { continue }
                    match h.decls.used(probe.module, row.name) {
                        decls.Target.Module(_) => out.push(make_comp_item(uname, CK_MODULE, "module", "")),
                        decls.Target.Row(tr) => {
                            let sig = lsp_nav.format_row_signature(h, snap.s, tr, snap.all)
                            let doc = decl_doc(snap, h, tr)
                            out.push(make_comp_item(uname, decl_comp_kind(h.decls.rows[checked tr].kind), sig.as_str(), doc.as_str()))
                        }
                        _ => {}
                    }
                }
            }
            // 4. Std prelude items.
            add_module_decls(snap, h, STD, true, prefix_lower.as_str(), &seen, &out)
            // 5. Keywords.
            add_keywords(prefix_lower.as_str(), &seen, &out)
        }
        ProbeKind.None => {}
    }

    JVal.Arr(out)
}

pub fn completion[S: System + Sync](os: S, io: BlockingIo, path: Str, uri: Str, orig_text: Str, off: u32, open_files: Map[String, OpenFile], own: OwnFiles, std_cache_dir: Str) -> JVal {
    let bytes = orig_text.as_bytes()
    let cursor = off.to_usize().min(bytes.len())
    var prefix_start = cursor
    while prefix_start > 0 && is_ident_byte(bytes[checked prefix_start - 1]) {
        prefix_start -= 1
    }
    let prefix = orig_text[checked prefix_start..cursor]

    var patched = String.with_capacity(orig_text.byte_len() + PROBE_IDENT.byte_len() + 2)
    patched.push_str(orig_text[checked ..prefix_start])
    patched.push_str(PROBE_IDENT)
    patched.push_str(orig_text[checked cursor..])

    var probe_open = open_files.clone()
    let key = lsp_uri.canonical_key(path)
    let _ = probe_open.insert(move key, OpenFile(path: path.to_string(), uri: uri.to_string(), text: patched))

    let snap = lsp_analysis.analyze_probe(os, io, path, probe_open, own, std_cache_dir, PROBE_IDENT)
    match snap.checked {
        Some(chk) => build_completion_items(snap, chk.heads, chk.bodies.probe, prefix),
        None => JVal.Arr(List.new()),
    }
}

// Find the enclosing unclosed `(` before `cursor`, returning `(lparen_pos, active_param)`.
fn find_enclosing_call(text: Str, cursor: usize) -> Option[(usize, i64)] {
    let bytes = text.as_bytes()
    var i = cursor
    var depth_paren = 0i32
    var depth_bracket = 0i32
    var depth_brace = 0i32
    var commas = 0i64
    while i > 0 {
        i -= 1
        let b = bytes[checked i]
        if b == 41u8 {
            depth_paren += 1
        } else if b == 40u8 {
            if depth_paren == 0 && depth_bracket == 0 && depth_brace == 0 {
                return Some((i, commas))
            }
            if depth_paren > 0 { depth_paren -= 1 }
        } else if b == 93u8 {
            depth_bracket += 1
        } else if b == 91u8 {
            if depth_bracket > 0 { depth_bracket -= 1 }
        } else if b == 125u8 {
            depth_brace += 1
        } else if b == 123u8 {
            if depth_brace > 0 { depth_brace -= 1 }
        } else if b == 44u8 && depth_paren == 0 && depth_bracket == 0 && depth_brace == 0 {
            commas += 1
        }
    }
    None
}

// Extract parameter label strings for a `Fn` or `ExternFn` row.
fn extract_param_labels(snap: Snapshot, h: Heads, fn_row: RowId) -> List[String] {
    let at = h.spot(snap.s, fn_row)
    extract_param_labels_in(snap.s.file(at.which), at.part, at.decl, snap.all)
}

fn extract_param_labels_in(f: File, part: Part, decl: Node, all: Names) -> List[String] {
    var params = List[String].new()
    let (from, count) = f.tree.inside(part, decl)
    for i in 0..count {
        let pn = f.tree.node(part, f.tree.number(part, from + i))
        // Skip `self` receiver parameter in signature help for method calls? Keep or check!
        // Include every non-self parameter so activeParameter matches call argument index 1-to-1.
        if pn.kind == NodeKind.SelfParam || pn.kind == NodeKind.InoutSelfParam || pn.kind == NodeKind.MoveSelfParam || pn.kind == NodeKind.ComptimeSelfParam {
            continue
        }
        let sp = f.span(part, pn.first, pn.last, all)
        params.push(f.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()].trim().to_string())
    }
    params
}

fn find_method_row(snap: Snapshot, h: Heads, target_row: RowId, target_ty: u32, method_name: u32) -> RowId {
    let n_rows = h.decls.rows.len()
    var i = 0usize
    while i < n_rows {
        let rid = RowId(n: i.wrapping_to_u32())
        let row = h.decls.rows[checked rid]
        if row.kind == NodeKind.Impl && impl_matches_target(h, snap, rid, target_row, target_ty) {
            let at = h.spot(snap.s, rid)
            let mcnt = at.part.members.to_usize()
            for mi in 0..mcnt {
                let mrow_idx = i + 1 + mi
                if mrow_idx >= n_rows { break }
                let mrid = RowId(n: mrow_idx.wrapping_to_u32())
                let mrow = h.decls.rows[checked mrid]
                if mrow.kind == NodeKind.Fn && mrow.name == method_name {
                    return mrid
                }
            }
            i += 1 + mcnt
        } else {
            i += 1
        }
    }
    NO_ROW
}

fn build_signature_help(snap: Snapshot, h: Heads, fn_row: RowId, active_param: i64) -> JVal {
    let sig_label = lsp_nav.format_row_signature(h, snap.s, fn_row, snap.all)
    let doc = decl_doc(snap, h, fn_row)
    let plabels = extract_param_labels(snap, h, fn_row)
    var param_objs = List[JVal].new()
    for pl in plabels {
        var po = List[(String, JVal)].new()
        lsp_json.obj_set(&po, "label", JVal.Str(pl.clone()))
        param_objs.push(JVal.Obj(po))
    }
    var sig_obj = List[(String, JVal)].new()
    lsp_json.obj_set(&sig_obj, "label", JVal.Str(sig_label))
    if !doc.is_empty() {
        var d = List[(String, JVal)].new()
        lsp_json.obj_set(&d, "kind", JVal.Str("markdown".to_string()))
        lsp_json.obj_set(&d, "value", JVal.Str(doc))
        lsp_json.obj_set(&sig_obj, "documentation", JVal.Obj(d))
    }
    lsp_json.obj_set(&sig_obj, "parameters", JVal.Arr(param_objs))

    var sigs = List[JVal].new()
    sigs.push(JVal.Obj(sig_obj))

    var res = List[(String, JVal)].new()
    lsp_json.obj_set(&res, "signatures", JVal.Arr(sigs))
    lsp_json.obj_set(&res, "activeSignature", JVal.Int(0))
    lsp_json.obj_set(&res, "activeParameter", JVal.Int(active_param))
    JVal.Obj(res)
}

pub fn signature_help[S: System + Sync](os: S, io: BlockingIo, path: Str, uri: Str, orig_text: Str, off: u32, open_files: Map[String, OpenFile], own: OwnFiles, std_cache_dir: Str) -> JVal {
    let bytes = orig_text.as_bytes()
    let cursor = off.to_usize().min(bytes.len())
    let (lparen, active_param) = match find_enclosing_call(orig_text, cursor) {
        Some(v) => v,
        None => return JVal.Null,
    }

    // Walk backward before `(` to find the callee name.
    var name_end = lparen
    while name_end > 0 && (bytes[checked name_end - 1] == 32u8 || bytes[checked name_end - 1] == 9u8) {
        name_end -= 1
    }
    var name_start = name_end
    while name_start > 0 && is_ident_byte(bytes[checked name_start - 1]) {
        name_start -= 1
    }
    if name_start == name_end { return JVal.Null }
    let callee_name = orig_text[checked name_start..name_end]

    // Find end of the unfinished call statement (newline or `)`), so replacing from `name_start..call_end`
    // with `__ks_lsp_probe__` leaves valid syntax for the type-checker!
    var call_end = cursor
    while call_end < bytes.len() && bytes[checked call_end] != 10u8 && bytes[checked call_end] != 13u8 && bytes[checked call_end] != 125u8 {
        call_end += 1
    }

    var patched = String.with_capacity(orig_text.byte_len() + PROBE_IDENT.byte_len())
    patched.push_str(orig_text[checked ..name_start])
    patched.push_str(PROBE_IDENT)
    patched.push_str(orig_text[checked call_end..])

    var probe_open = open_files.clone()
    let key = lsp_uri.canonical_key(path)
    let _ = probe_open.insert(move key, OpenFile(path: path.to_string(), uri: uri.to_string(), text: patched))

    let snap = lsp_analysis.analyze_probe(os, io, path, probe_open, own, std_cache_dir, PROBE_IDENT)
    match snap.checked {
        Some(chk) => resolve_sig_from_probe(snap, chk.heads, chk.bodies.probe, callee_name, active_param),
        None => JVal.Null,
    }
}

fn resolve_sig_from_probe(snap: Snapshot, h: Heads, probe: ProbeResult, callee_name: Str, active_param: i64) -> JVal {
    // Look up interned id for `callee_name` in `snap.all` (linear scan on existing names, or intern via copy).
    var cname_id = names.NO_NAME
    for id in 0..snap.all.len() {
        if snap.all.name(id.wrapping_to_u32()) == callee_name {
            cname_id = id.wrapping_to_u32()
            break
        }
    }
    if cname_id == names.NO_NAME { return JVal.Null }

    let found_row = match probe.kind {
        ProbeKind.ValueMember => {
            let item = h.pool.item(probe.receiver_ty)
            if item.kind == Kind.Declared {
                find_method_row(snap, h, item.row(), probe.receiver_ty, cname_id)
            } else {
                find_method_row(snap, h, NO_ROW, probe.receiver_ty, cname_id)
            }
        }
        ProbeKind.TypeMember => {
            find_method_row(snap, h, probe.target_row, NONE, cname_id)
        }
        ProbeKind.ModuleMember => {
            h.decls.item(probe.target_module, cname_id)
        }
        ProbeKind.Scope => {
            let direct = h.decls.item(probe.module, cname_id)
            if direct != NO_ROW {
                direct
            } else {
                match h.decls.used(probe.module, cname_id) {
                    decls.Target.Row(r) => r,
                    _ => h.decls.item(STD, cname_id),
                }
            }
        }
        ProbeKind.None => NO_ROW,
    }

    if found_row == NO_ROW { return JVal.Null }
    let rkind = h.decls.rows[checked found_row].kind
    if rkind != NodeKind.Fn && rkind != NodeKind.ExternFn { return JVal.Null }
    build_signature_help(snap, h, found_row, active_param)
}
