// LSP documentSymbol (hierarchical) and workspace/symbol (package-wide search).
// Works directly from parsed `File.tree` so symbols remain available even when another
// function or file has type or syntax errors.

use base.errors.Span
use base.names
use base.names.Names
use lsp.lsp_analysis.OpenFile
use lsp.lsp_analysis.Snapshot
use lsp.lsp_json
use lsp.lsp_json.JVal
use lsp.lsp_nav
use lsp.lsp_pos
use lsp.lsp_pos.PosEncoding
use lsp.lsp_uri
use parse.files.File
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

// LSP SymbolKind constants (LSP 3.17).
comptime let SK_CLASS: i64 = 5
comptime let SK_METHOD: i64 = 6
comptime let SK_FIELD: i64 = 8
comptime let SK_ENUM: i64 = 10
comptime let SK_INTERFACE: i64 = 11
comptime let SK_FUNCTION: i64 = 12
comptime let SK_VARIABLE: i64 = 13
comptime let SK_CONSTANT: i64 = 14
comptime let SK_ENUM_MEMBER: i64 = 22
comptime let SK_STRUCT: i64 = 23

fn clamp_span(sp: Span, outer: Span) -> Span {
    let s = if sp.start < outer.start { outer.start } else if sp.start > outer.end { outer.start } else { sp.start }
    let e = if sp.end < s { s } else if sp.end > outer.end { outer.end } else { sp.end }
    Span(start: s, end: e)
}

fn make_doc_symbol(name: Str, kind: i64, src: Str, range: Span, sel: Span, move children: List[JVal], enc: PosEncoding) -> JVal {
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "name", JVal.Str(name.to_string()))
    lsp_json.obj_set(&pairs, "kind", JVal.Int(kind))
    lsp_json.obj_set(&pairs, "range", lsp_pos.range_json(src, range, enc))
    lsp_json.obj_set(&pairs, "selectionRange", lsp_pos.range_json(src, clamp_span(sel, range), enc))
    if !children.is_empty() {
        lsp_json.obj_set(&pairs, "children", JVal.Arr(children))
    }
    JVal.Obj(pairs)
}

fn make_ws_symbol(name: Str, kind: i64, container: Str, uri: Str, src: Str, sp: Span, enc: PosEncoding) -> JVal {
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "name", JVal.Str(name.to_string()))
    lsp_json.obj_set(&pairs, "kind", JVal.Int(kind))
    lsp_json.obj_set(&pairs, "location", lsp_nav.location_json(uri, src, sp, enc))
    if !container.is_empty() {
        lsp_json.obj_set(&pairs, "containerName", JVal.Str(container.to_string()))
    }
    JVal.Obj(pairs)
}

fn impl_label(file: File, part: Part, decl: Node, all: Names) -> String {
    let trait_name = file.tree.number(part, decl.b + 1)
    let type_name = if decl.a != names.NO_NAME { all.name(decl.a) } else { "" }
    if trait_name != names.NO_NAME {
        return f"impl {all.name(trait_name)} for {type_name}".to_string()
    }
    f"impl {type_name}".to_string()
}

pub fn document_symbols(snap: Snapshot, mod_idx: usize, enc: PosEncoding) -> JVal {
    let fid = snap.s.file_of_module(mod_idx)
    document_symbols_in(snap.s.file(fid), snap.all, enc)
}

fn document_symbols_in(file: File, all: Names, enc: PosEncoding) -> JVal {
    var out = List[JVal].new()
    let src = file.src.as_str()
    var pi = 0usize
    while pi < file.tree.parts.len() {
        let part = file.tree.parts[checked pi]
        if part.node_count == 0 {
            pi += 1
            continue
        }
        let decl = file.tree.declaration(part)
        let range = file.span(part, decl.first, decl.last, all)
        if decl.kind == NodeKind.Fn || decl.kind == NodeKind.ExternFn {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                let sel = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                out.push(make_doc_symbol(name, SK_FUNCTION, src, range, sel, List.new(), enc))
            }
            pi += 1
        } else if decl.kind == NodeKind.ComptimeLet {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                let sel = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                out.push(make_doc_symbol(name, SK_CONSTANT, src, range, sel, List.new(), enc))
            }
            pi += 1
        } else if decl.kind == NodeKind.ExternLet {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                let sel = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                out.push(make_doc_symbol(name, SK_VARIABLE, src, range, sel, List.new(), enc))
            }
            pi += 1
        } else if decl.kind == NodeKind.Type {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                let sel = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                var children = List[JVal].new()
                let (from, count) = file.tree.inside(part, decl)
                for i in 0..count {
                    let fn_node = file.tree.node(part, file.tree.number(part, from + i))
                    if fn_node.a == names.NO_NAME { continue }
                    let fname = all.name(fn_node.a)
                    let fr = file.span(part, fn_node.first, fn_node.last, all)
                    let fs = lsp_nav.find_ident_token_span(file, part, fn_node.first, fn_node.last, fname, all)
                    children.push(make_doc_symbol(fname, SK_FIELD, src, fr, fs, List.new(), enc))
                }
                out.push(make_doc_symbol(name, SK_STRUCT, src, range, sel, move children, enc))
            }
            pi += 1
        } else if decl.kind == NodeKind.Enum {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                let sel = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                var children = List[JVal].new()
                let (from, count) = file.tree.inside(part, decl)
                for i in 0..count {
                    let vn = file.tree.node(part, file.tree.number(part, from + i))
                    if vn.a == names.NO_NAME { continue }
                    let vname = all.name(vn.a)
                    let vr = file.span(part, vn.first, vn.last, all)
                    let vs = lsp_nav.find_ident_token_span(file, part, vn.first, vn.last, vname, all)
                    children.push(make_doc_symbol(vname, SK_ENUM_MEMBER, src, vr, vs, List.new(), enc))
                }
                out.push(make_doc_symbol(name, SK_ENUM, src, range, sel, move children, enc))
            }
            pi += 1
        } else if decl.kind == NodeKind.Trait || decl.kind == NodeKind.Impl {
            let member_count = part.members.to_usize()
            var full_range = range
            if part.close > 0 && (part.token + part.close).to_usize() < file.tokens.list.len() {
                let close_sp = file.span(part, decl.first, part.close, all)
                if close_sp.end > full_range.end { full_range = close_sp }
            }
            var children = List[JVal].new()
            for mi in 0..member_count {
                let idx = pi + 1 + mi
                if idx >= file.tree.parts.len() { break }
                let mpart = file.tree.parts[checked idx]
                if mpart.node_count == 0 { continue }
                let mdecl = file.tree.declaration(mpart)
                if mdecl.a == names.NO_NAME { continue }
                let mname = all.name(mdecl.a)
                let mr = file.span(mpart, mdecl.first, mdecl.last, all)
                if mr.end > full_range.end { full_range = Span(start: full_range.start, end: mr.end) }
                let ms = lsp_nav.find_ident_token_span(file, mpart, mdecl.first, mdecl.last, mname, all)
                let mkind = if mdecl.kind == NodeKind.AssocType { SK_STRUCT } else { SK_METHOD }
                children.push(make_doc_symbol(mname, mkind, src, mr, ms, List.new(), enc))
            }
            if decl.kind == NodeKind.Trait {
                if decl.a != names.NO_NAME {
                    let name = all.name(decl.a)
                    let sel = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                    out.push(make_doc_symbol(name, SK_INTERFACE, src, full_range, sel, move children, enc))
                }
            } else {
                let label = impl_label(file, part, decl, all)
                out.push(make_doc_symbol(label.as_str(), SK_CLASS, src, full_range, range, move children, enc))
            }
            pi += 1 + member_count
        } else {
            pi += 1
        }
    }
    JVal.Arr(out)
}

fn matches_query(name: Str, q_lower: Str) -> bool {
    if q_lower.is_empty() { return true }
    name.to_string().lowercased().contains(q_lower)
}

pub fn workspace_symbols(snap: Snapshot, query: Str, enc: PosEncoding, open_files: Map[String, OpenFile]) -> JVal {
    var out = List[JVal].new()
    let q_lower = query.to_string().lowercased()
    for midx in 0..snap.s.program.modules.len() {
        if snap.s.program.modules[checked midx].package != 0 { continue }
        let mpath = snap.s.program.modules[checked midx].path.clone()
        let key = lsp_uri.canonical_key(mpath.as_str())
        let uri = match open_files.get(key) {
            Some(of) => of.uri.clone(),
            None => lsp_uri.path_to_uri(mpath.as_str()),
        }
        let fid = snap.s.file_of_module(midx)
        collect_ws_symbols_in(snap.s.file(fid), snap.all, uri.as_str(), q_lower.as_str(), enc, &out)
    }
    JVal.Arr(out)
}

fn collect_ws_symbols_in(file: File, all: Names, uri: Str, q_lower: Str, enc: PosEncoding, inout out: List[JVal]) {
    let src = file.src.as_str()
    var pi = 0usize
    while pi < file.tree.parts.len() {
        let part = file.tree.parts[checked pi]
        if part.node_count == 0 {
            pi += 1
            continue
        }
        let decl = file.tree.declaration(part)
        if decl.kind == NodeKind.Fn || decl.kind == NodeKind.ExternFn {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                if matches_query(name, q_lower) {
                    let sp = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                    out.push(make_ws_symbol(name, SK_FUNCTION, "", uri, src, sp, enc))
                }
            }
            pi += 1
        } else if decl.kind == NodeKind.ComptimeLet {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                if matches_query(name, q_lower) {
                    let sp = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                    out.push(make_ws_symbol(name, SK_CONSTANT, "", uri, src, sp, enc))
                }
            }
            pi += 1
        } else if decl.kind == NodeKind.ExternLet {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                if matches_query(name, q_lower) {
                    let sp = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                    out.push(make_ws_symbol(name, SK_VARIABLE, "", uri, src, sp, enc))
                }
            }
            pi += 1
        } else if decl.kind == NodeKind.Type {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                if matches_query(name, q_lower) {
                    let sp = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                    out.push(make_ws_symbol(name, SK_STRUCT, "", uri, src, sp, enc))
                }
                let (from, count) = file.tree.inside(part, decl)
                for i in 0..count {
                    let fn_node = file.tree.node(part, file.tree.number(part, from + i))
                    if fn_node.a == names.NO_NAME { continue }
                    let fname = all.name(fn_node.a)
                    if matches_query(fname, q_lower) {
                        let fs = lsp_nav.find_ident_token_span(file, part, fn_node.first, fn_node.last, fname, all)
                        out.push(make_ws_symbol(fname, SK_FIELD, name, uri, src, fs, enc))
                    }
                }
            }
            pi += 1
        } else if decl.kind == NodeKind.Enum {
            if decl.a != names.NO_NAME {
                let name = all.name(decl.a)
                if matches_query(name, q_lower) {
                    let sp = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                    out.push(make_ws_symbol(name, SK_ENUM, "", uri, src, sp, enc))
                }
                let (from, count) = file.tree.inside(part, decl)
                for i in 0..count {
                    let vn = file.tree.node(part, file.tree.number(part, from + i))
                    if vn.a == names.NO_NAME { continue }
                    let vname = all.name(vn.a)
                    if matches_query(vname, q_lower) {
                        let vs = lsp_nav.find_ident_token_span(file, part, vn.first, vn.last, vname, all)
                        out.push(make_ws_symbol(vname, SK_ENUM_MEMBER, name, uri, src, vs, enc))
                    }
                }
            }
            pi += 1
        } else if decl.kind == NodeKind.Trait || decl.kind == NodeKind.Impl {
            let member_count = part.members.to_usize()
            let container = if decl.kind == NodeKind.Trait {
                if decl.a != names.NO_NAME {
                    let name = all.name(decl.a)
                    if matches_query(name, q_lower) {
                        let sp = lsp_nav.find_ident_token_span(file, part, decl.first, decl.last, name, all)
                        out.push(make_ws_symbol(name, SK_INTERFACE, "", uri, src, sp, enc))
                    }
                    name.to_string()
                } else {
                    String.new()
                }
            } else {
                impl_label(file, part, decl, all)
            }
            for mi in 0..member_count {
                let idx = pi + 1 + mi
                if idx >= file.tree.parts.len() { break }
                let mpart = file.tree.parts[checked idx]
                if mpart.node_count == 0 { continue }
                let mdecl = file.tree.declaration(mpart)
                if mdecl.a == names.NO_NAME { continue }
                let mname = all.name(mdecl.a)
                if matches_query(mname, q_lower) {
                    let ms = lsp_nav.find_ident_token_span(file, mpart, mdecl.first, mdecl.last, mname, all)
                    let mkind = if mdecl.kind == NodeKind.AssocType { SK_STRUCT } else { SK_METHOD }
                    out.push(make_ws_symbol(mname, mkind, container.as_str(), uri, src, ms, enc))
                }
            }
            pi += 1 + member_count
        } else {
            pi += 1
        }
    }
}
