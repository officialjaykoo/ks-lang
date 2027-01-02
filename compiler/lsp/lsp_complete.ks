// LSP completion and signature help via compiler placeholder probe (`__ks_lsp_probe__`).
// Works on unfinished code like `p.`, `mod.`, `1.to`, `let t: `, `P(`, `match p.`, `if p.`,
// `io.println(p.`, `P.make(1, "a, b(", `, `p.add(p.add(1, ), 3)` by lexing the source,
// repairing incomplete delimiters/blocks on the cursor line, and running the real KS type-checker.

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
use check.decl.lookup
use check.decl.lookup.Found
use check.ty.check_types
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
use parse.lexer
use parse.lexer.TokenKind
use parse.lexer.Tokens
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

// Check if a `Fn` row takes `self`.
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

// Add value methods (inherent + trait + derived + bounds) via `lookup.all_methods_for`.
fn add_value_methods(snap: Snapshot, h: Heads, receiver_ty: u32, cur_mod: ModuleId, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let rows = lookup.all_methods_for(h, snap.s, cur_mod, receiver_ty)
    for mrid in rows {
        let mrow = h.decls.rows[checked mrid]
        if mrow.name == names.NO_NAME { continue }
        if !fn_has_self(h, snap, mrid) { continue }
        let mname = snap.all.name(mrow.name)
        if !prefix_matches(mname, prefix_lower) { continue }
        if !seen.insert(mname.to_string()) { continue }
        let sig = lsp_nav.format_row_signature(h, snap.s, mrid, snap.all)
        let doc = decl_doc(snap, h, mrid)
        out.push(make_comp_item(mname, CK_METHOD, sig.as_str(), doc.as_str()))
    }
    add_builtin_number_methods(h, receiver_ty, prefix_lower, &seen, &out)
}

fn num_type_name(ty: u32) -> Str {
    if ty < check_types.CHAR || ty > check_types.F64 { return "" }
    let names_arr = ["char", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"]
    names_arr[checked (ty - check_types.CHAR).to_usize()]
}

fn num_value_bits(ty: u32) -> u32 {
    if ty < check_types.CHAR || ty > check_types.USIZE { return 0 }
    let bits_arr = [21u32, 7u32, 15u32, 31u32, 63u32, 127u32, 63u32, 8u32, 16u32, 32u32, 64u32, 128u32, 64u32]
    bits_arr[checked (ty - check_types.CHAR).to_usize()]
}

// Add built-in numeric/char conversion methods (`.to_*`, `.wrapping_to_*`, `.truncated_to_*`, `.try_to_*`).
fn add_builtin_number_methods(h: Heads, ty: u32, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let item = h.pool.item(ty)
    if item.kind != Kind.Fixed { return }
    let from = item.a
    if from < check_types.CHAR || from > check_types.F64 { return }
    let from_float = from == check_types.F32 || from == check_types.F64
    let from_signed = from >= check_types.I8 && from <= check_types.ISIZE
    let targets = [
        check_types.CHAR, check_types.I8, check_types.I16, check_types.I32, check_types.I64,
        check_types.I128, check_types.ISIZE, check_types.U8, check_types.U16, check_types.U32,
        check_types.U64, check_types.U128, check_types.USIZE, check_types.F32, check_types.F64,
    ]
    for to in targets[..] {
        let tname = num_type_name(to)
        if tname.is_empty() { continue }
        let to_float = to == check_types.F32 || to == check_types.F64
        let to_signed = to >= check_types.I8 && to <= check_types.ISIZE
        let lossless = from == to || to_float || (to == check_types.CHAR && from == check_types.U8) || (!from_float && to != check_types.CHAR && num_value_bits(from) <= num_value_bits(to) && (to_signed || !from_signed))
        if lossless {
            let mname = f"to_{tname}".to_string()
            if prefix_matches(mname.as_str(), prefix_lower) && seen.insert(mname.clone()) {
                out.push(make_comp_item(mname.as_str(), CK_METHOD, f"fn {mname}(self) -> {tname}".to_string().as_str(), ""))
            }
        } else {
            if to != check_types.CHAR {
                let wname = if from_float { f"truncated_to_{tname}".to_string() } else { f"wrapping_to_{tname}".to_string() }
                if prefix_matches(wname.as_str(), prefix_lower) && seen.insert(wname.clone()) {
                    out.push(make_comp_item(wname.as_str(), CK_METHOD, f"fn {wname}(self) -> {tname}".to_string().as_str(), ""))
                }
            }
            let try_name = f"try_to_{tname}".to_string()
            if prefix_matches(try_name.as_str(), prefix_lower) && seen.insert(try_name.clone()) {
                out.push(make_comp_item(try_name.as_str(), CK_METHOD, f"fn {try_name}(self) -> Option[{tname}]".to_string().as_str(), ""))
            }
        }
    }
}

// Add associated functions on a type row via `lookup.all_assoc_fns_for`.
fn add_type_assoc_fns(snap: Snapshot, h: Heads, trow: RowId, cur_mod: ModuleId, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let rows = lookup.all_assoc_fns_for(h, snap.s, cur_mod, trow)
    for mrid in rows {
        let mrow = h.decls.rows[checked mrid]
        if mrow.name == names.NO_NAME { continue }
        if fn_has_self(h, snap, mrid) { continue }
        let mname = snap.all.name(mrow.name)
        if !prefix_matches(mname, prefix_lower) { continue }
        if !seen.insert(mname.to_string()) { continue }
        let sig = lsp_nav.format_row_signature(h, snap.s, mrid, snap.all)
        let doc = decl_doc(snap, h, mrid)
        out.push(make_comp_item(mname, CK_FUNCTION, sig.as_str(), doc.as_str()))
    }
}

fn add_module_decls(snap: Snapshot, h: Heads, target_mod: ModuleId, only_pub: bool, only_types: bool, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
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
            let is_ty = row.kind == NodeKind.Type || row.kind == NodeKind.Enum
            if (!only_types || is_ty) && (!only_pub || (row.flags & decls.PUB) != 0) {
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

fn add_primitive_types(prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let prims = [
        "bool", "char", "i8", "i16", "i32", "i64", "i128", "isize",
        "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "Str",
    ]
    for pt in prims[..] {
        if prefix_matches(pt, prefix_lower) && seen.insert(pt.to_string()) {
            out.push(make_comp_item(pt, CK_STRUCT, "primitive", ""))
        }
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

fn add_imports(snap: Snapshot, h: Heads, cur_mod: ModuleId, only_types: bool, prefix_lower: Str, inout seen: Set[String], inout out: List[JVal]) {
    let n_rows = h.decls.rows.len()
    for i in 0..n_rows {
        let rid = RowId(n: i.wrapping_to_u32())
        let row = h.decls.rows[checked rid]
        if h.decls.module(row) == cur_mod && row.kind == NodeKind.Use && row.name != names.NO_NAME {
            let uname = snap.all.name(row.name)
            if !prefix_matches(uname, prefix_lower) { continue }
            match h.decls.used(cur_mod, row.name) {
                decls.Target.Module(_) => {
                    if seen.insert(uname.to_string()) {
                        out.push(make_comp_item(uname, CK_MODULE, "module", ""))
                    }
                }
                decls.Target.Row(tr) => {
                    let tk = h.decls.rows[checked tr].kind
                    let is_ty = tk == NodeKind.Type || tk == NodeKind.Enum || tk == NodeKind.Trait
                    if only_types && !is_ty { continue }
                    if seen.insert(uname.to_string()) {
                        let sig = lsp_nav.format_row_signature(h, snap.s, tr, snap.all)
                        let doc = decl_doc(snap, h, tr)
                        out.push(make_comp_item(uname, decl_comp_kind(tk), sig.as_str(), doc.as_str()))
                    }
                }
                _ => {}
            }
        }
    }
}

fn lookup_name_id(all: Names, name: Str) -> u32 {
    for id in 0..all.len() {
        if all.name(id.wrapping_to_u32()) == name {
            return id.wrapping_to_u32()
        }
    }
    names.NO_NAME
}

fn resolve_type_row_in_mod(h: Heads, cur_mod: ModuleId, name_id: u32) -> RowId {
    if name_id == names.NO_NAME { return NO_ROW }
    let direct = h.decls.item(cur_mod, name_id)
    if direct != NO_ROW { return direct }
    match h.decls.used(cur_mod, name_id) {
        decls.Target.Row(r) => r,
        _ => h.decls.item(STD, name_id),
    }
}

// Build `CompletionItem[]` JSON from a probed snapshot, with optional struct constructor fields prepended.
fn build_completion_items(snap: Snapshot, h: Heads, probe: ProbeResult, fallback_mod: ModuleId, prefix: Str, ctor_type_name: Str) -> JVal {
    var out = List[JVal].new()
    var seen = Set[String].new()
    let prefix_lower = prefix.to_string().lowercased()

    // If inside a struct constructor `P(` or `P(x: 1, ` at argument-start position, prepend fields of `P`.
    if !ctor_type_name.is_empty() && (probe.kind == ProbeKind.Scope || probe.kind == ProbeKind.None) {
        let cur_m = if probe.kind == ProbeKind.Scope { probe.module } else { fallback_mod }
        let tid = lookup_name_id(snap.all, ctor_type_name)
        let trow = resolve_type_row_in_mod(h, cur_m, tid)
        if trow != NO_ROW && h.decls.rows[checked trow].kind == NodeKind.Type {
            let tmod = h.decls.module(h.decls.rows[checked trow])
            let same_mod = tmod == cur_m
            let at = h.spot(snap.s, trow)
            add_type_fields(snap, h, snap.s.file(at.which), trow, same_mod, prefix_lower.as_str(), &seen, &out)
        }
    }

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
            }
            add_value_methods(snap, h, probe.receiver_ty, probe.module, prefix_lower.as_str(), &seen, &out)
        }
        ProbeKind.TypeMember => {
            let trow = probe.target_row
            if trow != NO_ROW {
                let tkind = h.decls.rows[checked trow].kind
                if tkind == NodeKind.Enum {
                    let at = h.spot(snap.s, trow)
                    add_enum_variants(snap, h, snap.s.file(at.which), trow, prefix_lower.as_str(), &seen, &out)
                }
                add_type_assoc_fns(snap, h, trow, probe.module, prefix_lower.as_str(), &seen, &out)
            }
        }
        ProbeKind.ModuleMember => {
            let only_pub = probe.target_module != probe.module
            add_module_decls(snap, h, probe.target_module, only_pub, false, prefix_lower.as_str(), &seen, &out)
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
            add_module_decls(snap, h, probe.module, false, false, prefix_lower.as_str(), &seen, &out)
            // 3. Imported modules and items (`use` lines of current module).
            add_imports(snap, h, probe.module, false, prefix_lower.as_str(), &seen, &out)
            // 4. Std prelude items.
            add_module_decls(snap, h, STD, true, false, prefix_lower.as_str(), &seen, &out)
            // 5. Keywords.
            add_keywords(prefix_lower.as_str(), &seen, &out)
        }
        ProbeKind.None => {}
    }

    JVal.Arr(out)
}

// Build type completions when cursor is in a type annotation (`let t: `, `fn f(x: `, `-> `, or `let t: mod.`).
fn build_type_completions(snap: Snapshot, h: Heads, cur_mod: ModuleId, mod_qual: Str, prefix: Str) -> JVal {
    var out = List[JVal].new()
    var seen = Set[String].new()
    let prefix_lower = prefix.to_string().lowercased()

    if !mod_qual.is_empty() {
        let qid = lookup_name_id(snap.all, mod_qual)
        if qid != names.NO_NAME {
            match h.decls.used(cur_mod, qid) {
                decls.Target.Module(tm) => {
                    let only_pub = tm != cur_mod
                    add_module_decls(snap, h, tm, only_pub, true, prefix_lower.as_str(), &seen, &out)
                }
                _ => {}
            }
        }
        return JVal.Arr(out)
    }

    add_module_decls(snap, h, cur_mod, false, true, prefix_lower.as_str(), &seen, &out)
    add_imports(snap, h, cur_mod, true, prefix_lower.as_str(), &seen, &out)
    add_module_decls(snap, h, STD, true, true, prefix_lower.as_str(), &seen, &out)
    add_primitive_types(prefix_lower.as_str(), &seen, &out)
    JVal.Arr(out)
}

// Information about an enclosing call `callee(arg0, arg1, ...` discovered from lexed tokens.
type EnclosingCall {
    lparen_tok: usize,
    lparen_byte: usize,
    active_param: i64,
    name_start: usize,
    name_end: usize,
    // Matching `)` byte end if already present on the same statement, else `NONE`.
    rparen_end: usize,
    // True if cursor is at the start of an argument (right after `(` or `,` plus optional prefix), not after `:`.
    at_arg_start: bool,
}

@derive(Copy)
type ParenFrame {
    tok_idx: usize,
    byte_pos: usize,
    commas: i64,
    bracket_depth: i32,
    brace_depth: i32,
    last_sep_tok: usize,
}

// Lex `text` and find the innermost unclosed `(` enclosing `cursor`, ignoring strings, chars, and comments.
fn find_enclosing_call_tokens(text: Str, cursor: usize) -> Option[EnclosingCall] {
    var tmp_names = Names.new()
    let toks = lexer.lex(text, &tmp_names)
    var stack = List[ParenFrame].new()

    var i = 0usize
    let n = toks.list.len()
    while i < n {
        let tok = toks.list[checked i]
        if tok.kind == TokenKind.Eof || tok.start.to_usize() >= cursor { break }
        match tok.kind {
            TokenKind.LParen => {
                stack.push(ParenFrame(
                    tok_idx: i,
                    byte_pos: tok.start.to_usize(),
                    commas: 0,
                    bracket_depth: 0,
                    brace_depth: 0,
                    last_sep_tok: i,
                ))
            }
            TokenKind.RParen => {
                if !stack.is_empty() {
                    let top_idx = stack.len() - 1
                    if stack[checked top_idx].bracket_depth == 0 && stack[checked top_idx].brace_depth == 0 {
                        let _ = stack.pop()
                    }
                }
            }
            TokenKind.LBracket => {
                if !stack.is_empty() {
                    let top_idx = stack.len() - 1
                    stack[checked top_idx].bracket_depth += 1
                }
            }
            TokenKind.RBracket => {
                if !stack.is_empty() {
                    let top_idx = stack.len() - 1
                    if stack[checked top_idx].bracket_depth > 0 {
                        stack[checked top_idx].bracket_depth -= 1
                    }
                }
            }
            TokenKind.LBrace => {
                if !stack.is_empty() {
                    let top_idx = stack.len() - 1
                    stack[checked top_idx].brace_depth += 1
                }
            }
            TokenKind.RBrace => {
                if !stack.is_empty() {
                    let top_idx = stack.len() - 1
                    if stack[checked top_idx].brace_depth > 0 {
                        stack[checked top_idx].brace_depth -= 1
                    }
                }
            }
            TokenKind.Comma => {
                if !stack.is_empty() {
                    let top_idx = stack.len() - 1
                    if stack[checked top_idx].bracket_depth == 0 && stack[checked top_idx].brace_depth == 0 {
                        stack[checked top_idx].commas += 1
                        stack[checked top_idx].last_sep_tok = i
                    }
                }
            }
            _ => {}
        }
        i += 1
    }

    if stack.is_empty() { return None }
    let frame = stack[checked stack.len() - 1]
    if frame.bracket_depth != 0 || frame.brace_depth != 0 { return None }

    // Determine whether cursor is at argument start (only optional Ident between `(` / `,` and cursor).
    var at_arg_start = true
    var seen_ident = false
    var k = frame.last_sep_tok + 1
    while k < i {
        let tk = toks.list[checked k].kind
        if tk == TokenKind.Nl {
            k += 1
            continue
        }
        if tk == TokenKind.Ident && !seen_ident {
            seen_ident = true
            k += 1
            continue
        }
        at_arg_start = false
        break
    }

    // Walk backward before `(` (skipping optional generic `[...]`) to find callee `Ident`.
    if frame.tok_idx == 0 { return None }
    var p = frame.tok_idx - 1
    while p > 0 && toks.list[checked p].kind == TokenKind.Nl { p -= 1 }
    if toks.list[checked p].kind == TokenKind.RBracket {
        var bdepth = 1i32
        while p > 0 && bdepth > 0 {
            p -= 1
            let tk = toks.list[checked p].kind
            if tk == TokenKind.RBracket { bdepth += 1 } else if tk == TokenKind.LBracket { bdepth -= 1 }
        }
        if p == 0 { return None }
        p -= 1
        while p > 0 && toks.list[checked p].kind == TokenKind.Nl { p -= 1 }
    }
    if toks.list[checked p].kind != TokenKind.Ident { return None }
    let nsp = toks.span(p, p, tmp_names)

    // Scan forward from `frame.tok_idx + 1` to see if this call already has a matching `)`.
    var depth = 1i32
    var rparen_end = NONE.to_usize()
    var j = frame.tok_idx + 1
    while j < n {
        let tk = toks.list[checked j].kind
        if tk == TokenKind.Eof { break }
        if tk == TokenKind.LParen {
            depth += 1
        } else if tk == TokenKind.RParen {
            depth -= 1
            if depth == 0 {
                rparen_end = toks.end(j, tmp_names).to_usize()
                break
            }
        } else if tk == TokenKind.LBrace || tk == TokenKind.RBrace {
            break
        }
        j += 1
    }

    Some(EnclosingCall(
        lparen_tok: frame.tok_idx,
        lparen_byte: frame.byte_pos,
        active_param: frame.commas,
        name_start: nsp.start.to_usize(),
        name_end: nsp.end.to_usize(),
        rparen_end: rparen_end,
        at_arg_start: at_arg_start,
    ))
}

// Check if `prefix_start` is in a type annotation position (`let x: `, `var x: `, `fn f(a: `, `-> `, `let x: mod.`).
// Returns `Some(mod_qualifier)` (empty string if unqualified) when in type position, else `None`.
fn detect_type_position(text: Str, prefix_start: usize) -> Option[String] {
    var tmp_names = Names.new()
    let toks = lexer.lex(text[checked ..prefix_start], &tmp_names)
    // Collect non-Nl, non-Eof tokens.
    var non_nl = List[usize].new()
    for i in 0..toks.list.len() {
        let k = toks.list[checked i].kind
        if k != TokenKind.Nl && k != TokenKind.Eof {
            non_nl.push(i)
        }
    }
    if non_nl.is_empty() { return None }

    var end_idx = non_nl.len()
    var mod_qual = String.new()
    // Handle `mod.` qualifier right before cursor in type position (`let t: tools.`).
    if end_idx >= 2 {
        let last_t = toks.list[checked non_nl[checked end_idx - 1]]
        let prev_t = toks.list[checked non_nl[checked end_idx - 2]]
        if last_t.kind == TokenKind.Dot && prev_t.kind == TokenKind.Ident {
            let sp = toks.span(non_nl[checked end_idx - 2], non_nl[checked end_idx - 2], tmp_names)
            mod_qual = text[checked sp.start.to_usize()..sp.end.to_usize()].to_string()
            end_idx -= 2
        }
    }
    if end_idx == 0 { return None }

    let prev = toks.list[checked non_nl[checked end_idx - 1]]
    if prev.kind == TokenKind.Arrow {
        return Some(mod_qual)
    }
    if prev.kind == TokenKind.Colon {
        // Distinguish `let x: ` / `var x: ` / `fn f(x: ` from struct literal `P(x: ` or named arg `f(x: `.
        if end_idx >= 3 {
            let before_ident = toks.list[checked non_nl[checked end_idx - 3]].kind
            let ident_tok = toks.list[checked non_nl[checked end_idx - 2]].kind
            if ident_tok == TokenKind.Ident && (before_ident == TokenKind.Let || before_ident == TokenKind.Var || before_ident == TokenKind.Inout || before_ident == TokenKind.Move || before_ident == TokenKind.Comptime || before_ident == TokenKind.Pub) {
                return Some(mod_qual)
            }
        }
        // Check if inside a `fn name(...` header parameter list.
        var pdepth = 0i32
        var scan = end_idx - 1
        while scan > 0 {
            scan -= 1
            let tk = toks.list[checked non_nl[checked scan]].kind
            if tk == TokenKind.RParen {
                pdepth += 1
            } else if tk == TokenKind.LParen {
                if pdepth == 0 {
                    // Check if `fn` precedes the `(`.
                    var fscan = scan
                    while fscan > 0 {
                        fscan -= 1
                        let fk = toks.list[checked non_nl[checked fscan]].kind
                        if fk == TokenKind.Fn { return Some(mod_qual) }
                        if fk == TokenKind.LBrace || fk == TokenKind.RBrace || fk == TokenKind.Let || fk == TokenKind.Var || fk == TokenKind.Eq {
                            break
                        }
                    }
                    break
                }
                pdepth -= 1
            } else if tk == TokenKind.LBrace || tk == TokenKind.RBrace {
                break
            }
        }
    }
    None
}

// Compute suffix needed right after `PROBE_IDENT` (on the cursor line) so unfinished calls/blocks parse cleanly:
// closes unclosed `(` / `[` opened on the cursor line before `cut_pos`, and appends ` {}` for `if`/`match`/`while`/`for`
// when there is no `{` on the rest of the line.
fn compute_line_repair(orig_text: Str, cut_pos: usize, rest_start: usize) -> (String, bool) {
    let bytes = orig_text.as_bytes()
    var line_start = cut_pos
    while line_start > 0 && bytes[checked line_start - 1] != 10u8 {
        line_start -= 1
    }
    var line_end = rest_start
    while line_end < bytes.len() && bytes[checked line_end] != 10u8 && bytes[checked line_end] != 13u8 {
        line_end += 1
    }

    // Lex the whole cursor line with PROBE_IDENT spliced in so f-string delimiters like
    // `io.println(f"{p.}")` do not mis-lex the closing `"` as a new string literal.
    var full_line = String.with_capacity((cut_pos - line_start) + PROBE_IDENT.byte_len() + (line_end - rest_start))
    full_line.push_str(orig_text[checked line_start..cut_pos])
    full_line.push_str(PROBE_IDENT)
    full_line.push_str(orig_text[checked rest_start..line_end])

    var tmp_names = Names.new()
    let line_toks = lexer.lex(full_line.as_str(), &tmp_names)

    var open_stack = List[u8].new()
    var first_kw = TokenKind.Eof
    var has_lbrace = false
    for i in 0..line_toks.list.len() {
        let tk = line_toks.list[checked i].kind
        if first_kw == TokenKind.Eof && tk != TokenKind.Nl && tk != TokenKind.Eof {
            first_kw = tk
        }
        if tk == TokenKind.LBrace { has_lbrace = true }
        if tk == TokenKind.LParen {
            open_stack.push(41u8) // ')'
        } else if tk == TokenKind.LBracket {
            open_stack.push(93u8) // ']'
        } else if tk == TokenKind.RParen && !open_stack.is_empty() && open_stack[checked open_stack.len() - 1] == 41u8 {
            let _ = open_stack.pop()
        } else if tk == TokenKind.RBracket && !open_stack.is_empty() && open_stack[checked open_stack.len() - 1] == 93u8 {
            let _ = open_stack.pop()
        }
    }

    var repair = String.new()
    while !open_stack.is_empty() {
        let ch = open_stack.pop().unwrap_or(41u8)
        repair.push(if ch == 41u8 { ')' } else { ']' })
    }
    let needs_block = first_kw == TokenKind.If || first_kw == TokenKind.While || first_kw == TokenKind.Match || first_kw == TokenKind.For || first_kw == TokenKind.Else
    if needs_block && !has_lbrace {
        if first_kw == TokenKind.Match {
            repair.push_str(" { _ => {} }")
        } else {
            repair.push_str(" {}")
        }
    }
    (move repair, first_kw == TokenKind.Match)
}

pub fn completion[S: System + Sync](os: S, io: BlockingIo, path: Str, uri: Str, orig_text: Str, off: u32, open_files: Map[String, OpenFile], own: OwnFiles, std_cache_dir: Str) -> JVal {
    let bytes = orig_text.as_bytes()
    let cursor = off.to_usize().min(bytes.len())
    var prefix_start = cursor
    while prefix_start > 0 && is_ident_byte(bytes[checked prefix_start - 1]) {
        prefix_start -= 1
    }
    let prefix = orig_text[checked prefix_start..cursor]

    // 1. Check for type annotation position (`let t: `, `fn f(x: `, `-> `, `let t: mod.`).
    match detect_type_position(orig_text, prefix_start) {
        Some(mod_qual) => {
            var patched = String.with_capacity(orig_text.byte_len() + 16)
            let cut = if mod_qual.is_empty() {
                prefix_start
            } else if prefix_start >= mod_qual.byte_len() + 1 {
                prefix_start - mod_qual.byte_len() - 1
            } else {
                prefix_start
            }
            // If this is an unfinished `let t: ` or `var t: ` line with no `=`, supply `= 0` so it parses.
            var lstart = cut
            while lstart > 0 && bytes[checked lstart - 1] != 10u8 { lstart -= 1 }
            var lend = cursor
            while lend < bytes.len() && bytes[checked lend] != 10u8 && bytes[checked lend] != 13u8 { lend += 1 }
            let lhead = orig_text[checked lstart..cut].trim_start()
            let ltail = orig_text[checked cursor..lend]
            let needs_eq = (lhead.starts_with("let ") || lhead.starts_with("var ")) && !ltail.contains("=")
            patched.push_str(orig_text[checked ..cut])
            patched.push_str(if needs_eq { "i64 = 0" } else { "i64" })
            patched.push_str(orig_text[checked cursor..])
            var probe_open = open_files.clone()
            let key = lsp_uri.canonical_key(path)
            let _ = probe_open.insert(move key, OpenFile(path: path.to_string(), uri: uri.to_string(), text: patched))
            let snap = lsp_analysis.analyze_probe(os, io, path, probe_open, own, std_cache_dir, PROBE_IDENT)
            match snap.checked {
                Some(chk) => {
                    match lsp_nav.find_module_index(snap, path) {
                        Some(midx) => return build_type_completions(snap, chk.heads, ModuleId(n: (midx + 1).wrapping_to_u32()), mod_qual.as_str(), prefix),
                        None => return JVal.Arr(List.new()),
                    }
                }
                None => return JVal.Arr(List.new()),
            }
        }
        None => {}
    }

    // 2. Detect if cursor is inside a struct constructor `P(` or `P(x: 1, ` at argument-start position.
    var ctor_type_name = String.new()
    var ctor_has_named = false
    match find_enclosing_call_tokens(orig_text, cursor) {
        Some(ec) => {
            if ec.at_arg_start {
                ctor_type_name = orig_text[checked ec.name_start..ec.name_end].to_string()
                if ec.lparen_byte < prefix_start && orig_text[checked ec.lparen_byte..prefix_start].contains(":") {
                    ctor_has_named = true
                }
            }
        }
        None => {}
    }

    // 3. Patch with `PROBE_IDENT` + delimiter/block repair for unfinished expressions.
    let (repair, is_match_line) = compute_line_repair(orig_text, prefix_start, cursor)
    var patched = String.with_capacity(orig_text.byte_len() + PROBE_IDENT.byte_len() + repair.byte_len() + 24)
    patched.push_str(orig_text[checked ..prefix_start])
    patched.push_str(PROBE_IDENT)
    if ctor_has_named {
        patched.push_str(": 0")
    }
    patched.push_str(repair.as_str())
    // Handle empty `match p. {\n}` by inserting a dummy arm `_ => {}` right after `{`.
    let tail_str = orig_text[checked cursor..]
    let trimmed_tail = tail_str.trim_start()
    if is_match_line && trimmed_tail.starts_with("{") {
        let after_lbrace = trimmed_tail[checked 1..].trim_start()
        if after_lbrace.starts_with("}") {
            let brace_rel = tail_str.byte_len() - trimmed_tail.byte_len() + 1
            patched.push_str(tail_str[checked ..brace_rel])
            patched.push_str(" _ => {} ")
            patched.push_str(tail_str[checked brace_rel..])
        } else {
            patched.push_str(tail_str)
        }
    } else {
        patched.push_str(tail_str)
    }
    // Close any unclosed `{` at EOF (e.g. cursor at end of file inside an unclosed `fn main() {`).
    var tmp_names_bal = Names.new()
    let bal_toks = lexer.lex(patched.as_str(), &tmp_names_bal)
    var brace_bal = 0i32
    for bi in 0..bal_toks.list.len() {
        let btk = bal_toks.list[checked bi].kind
        if btk == TokenKind.LBrace {
            brace_bal += 1
        } else if btk == TokenKind.RBrace && brace_bal > 0 {
            brace_bal -= 1
        }
    }
    while brace_bal > 0 {
        patched.push_str("\n}")
        brace_bal -= 1
    }

    var probe_open = open_files.clone()
    let key = lsp_uri.canonical_key(path)
    let _ = probe_open.insert(move key, OpenFile(path: path.to_string(), uri: uri.to_string(), text: patched))

    let snap = lsp_analysis.analyze_probe(os, io, path, probe_open, own, std_cache_dir, PROBE_IDENT)
    let fallback_mod = match lsp_nav.find_module_index(snap, path) {
        Some(midx) => ModuleId(n: (midx + 1).wrapping_to_u32()),
        None => STD,
    }
    match snap.checked {
        Some(chk) => build_completion_items(snap, chk.heads, chk.bodies.probe, fallback_mod, prefix, ctor_type_name.as_str()),
        None => JVal.Arr(List.new()),
    }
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
        if pn.kind == NodeKind.SelfParam || pn.kind == NodeKind.InoutSelfParam || pn.kind == NodeKind.MoveSelfParam || pn.kind == NodeKind.ComptimeSelfParam {
            continue
        }
        let sp = f.span(part, pn.first, pn.last, all)
        params.push(f.src.as_str()[checked sp.start.to_usize()..sp.end.to_usize()].trim().to_string())
    }
    params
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
    let ec = match find_enclosing_call_tokens(orig_text, cursor) {
        Some(v) => v,
        None => return JVal.Null,
    }
    let callee_name = orig_text[checked ec.name_start..ec.name_end]

    // Determine end of the call expression to replace with `PROBE_IDENT`.
    // If a matching `)` already exists (e.g. `p.add(p.add(1, ), 3)` or `if p.add(1, ) > 2 { }`),
    // replace only `callee(...)` so surrounding outer calls and `if`/`match` blocks remain valid!
    var call_end = ec.rparen_end
    var repair = String.new()
    if call_end == NONE.to_usize() {
        call_end = cursor
        while call_end < bytes.len() && bytes[checked call_end] != 10u8 && bytes[checked call_end] != 13u8 && bytes[checked call_end] != 125u8 {
            call_end += 1
        }
        let (rep, _) = compute_line_repair(orig_text, ec.name_start, call_end)
        repair = move rep
    }

    var patched = String.with_capacity(orig_text.byte_len() + PROBE_IDENT.byte_len() + repair.byte_len())
    patched.push_str(orig_text[checked ..ec.name_start])
    patched.push_str(PROBE_IDENT)
    patched.push_str(repair.as_str())
    patched.push_str(orig_text[checked call_end..])

    var probe_open = open_files.clone()
    let key = lsp_uri.canonical_key(path)
    let _ = probe_open.insert(move key, OpenFile(path: path.to_string(), uri: uri.to_string(), text: patched))

    let snap = lsp_analysis.analyze_probe(os, io, path, probe_open, own, std_cache_dir, PROBE_IDENT)
    match snap.checked {
        Some(chk) => resolve_sig_from_probe(snap, chk.heads, chk.bodies.probe, callee_name, ec.active_param),
        None => JVal.Null,
    }
}

fn resolve_sig_from_probe(snap: Snapshot, h: Heads, probe: ProbeResult, callee_name: Str, active_param: i64) -> JVal {
    let cname_id = lookup_name_id(snap.all, callee_name)
    if cname_id == names.NO_NAME { return JVal.Null }

    let found_row = match probe.kind {
        ProbeKind.ValueMember => {
            match lookup.find(h, snap.s, probe.module, probe.receiver_ty, cname_id) {
                Ok(Found.One(m)) => m.row,
                Ok(Found.Several(m)) => m.row,
                _ => NO_ROW,
            }
        }
        ProbeKind.TypeMember => {
            let own_m = lookup.own(h, probe.module, probe.target_row.n, cname_id)
            if own_m != NO_ROW {
                own_m
            } else {
                // Check associated trait methods implemented for `target_row`.
                var found = NO_ROW
                let assoc = lookup.all_assoc_fns_for(h, snap.s, probe.module, probe.target_row)
                for r in assoc {
                    if h.decls.rows[checked r].name == cname_id {
                        found = r
                        break
                    }
                }
                found
            }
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
