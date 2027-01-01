// LSP code actions (from compiler diagnostic fixes) and document formatting (`format_code`).

use base.errors.Applicability
use base.errors.Span
use driver.format_code
use driver.format_code.FormatResult
use lsp.lsp_analysis.OpenFile
use lsp.lsp_analysis.Snapshot
use lsp.lsp_json
use lsp.lsp_json.JVal
use lsp.lsp_pos
use lsp.lsp_pos.PosEncoding
use lsp.lsp_uri

pub fn format_document(src: Str, enc: PosEncoding) -> JVal {
    match format_code.format_source(src) {
        FormatResult.Ok(formatted) => {
            if formatted.as_str() == src {
                return JVal.Arr(List.new())
            }
            let full_span = Span(start: 0, end: src.byte_len().wrapping_to_u32())
            var edit = List[(String, JVal)].new()
            lsp_json.obj_set(&edit, "range", lsp_pos.range_json(src, full_span, enc))
            lsp_json.obj_set(&edit, "newText", JVal.Str(move formatted))
            var out = List[JVal].new()
            out.push(JVal.Obj(edit))
            JVal.Arr(out)
        }
        _ => JVal.Arr(List.new()),
    }
}

pub fn code_actions(io: BlockingIo, snap: Snapshot, uri: Str, src: Str, req_start: u32, req_end: u32, enc: PosEncoding, open_files: Map[String, OpenFile]) -> JVal {
    let target_key = lsp_uri.canonical_key(lsp_uri.uri_to_path(uri).as_str())
    var actions = List[JVal].new()

    for err in snap.errors {
        if err.is_std { continue }
        if lsp_uri.canonical_key(err.path.as_str()) != target_key { continue }
        let sp = err.report.span
        if sp.start > req_end || req_start > sp.end { continue }
        let err_src = match err.src {
            Some(s) => s.clone(),
            None => src.to_string(),
        }
        for fix in err.report.fixes {
            if fix.edits.is_empty() && fix.elsewhere.is_empty() { continue }
            var by_uri = Map[String, List[JVal]].new()

            if !fix.edits.is_empty() {
                var edits = List[JVal].new()
                for e in fix.edits {
                    var te = List[(String, JVal)].new()
                    lsp_json.obj_set(&te, "range", lsp_pos.range_json(err_src.as_str(), e.span, enc))
                    lsp_json.obj_set(&te, "newText", JVal.Str(e.replacement.clone()))
                    edits.push(JVal.Obj(te))
                }
                let _ = by_uri.insert(uri.to_string(), move edits)
            }

            for far in fix.elsewhere {
                let fk = lsp_uri.canonical_key(far.path.as_str())
                let far_uri = match open_files.get(fk) {
                    Some(of) => of.uri.clone(),
                    None => lsp_uri.path_to_uri(far.path.as_str()),
                }
                let far_src = match open_files.get(fk) {
                    Some(of) => of.text.clone(),
                    None => io.read_file(far.path.as_str()).unwrap_or(String.new()),
                }
                var te = List[(String, JVal)].new()
                lsp_json.obj_set(&te, "range", lsp_pos.range_json(far_src.as_str(), far.edit.span, enc))
                lsp_json.obj_set(&te, "newText", JVal.Str(far.edit.replacement.clone()))
                var list = match by_uri.get(far_uri) {
                    Some(prev) => prev.clone(),
                    None => List.new(),
                }
                list.push(JVal.Obj(te))
                let _ = by_uri.insert(move far_uri, move list)
            }

            var changes_pairs = List[(String, JVal)].new()
            for (u, edits) in by_uri.iter() {
                lsp_json.obj_set(&changes_pairs, u.as_str(), JVal.Arr(edits.clone()))
            }
            var ws_edit = List[(String, JVal)].new()
            lsp_json.obj_set(&ws_edit, "changes", JVal.Obj(changes_pairs))

            var action = List[(String, JVal)].new()
            lsp_json.obj_set(&action, "title", JVal.Str(fix.label.clone()))
            lsp_json.obj_set(&action, "kind", JVal.Str("quickfix".to_string()))
            if fix.applicability == Applicability.MachineApplicable {
                lsp_json.obj_set(&action, "isPreferred", JVal.Bool(true))
            }
            lsp_json.obj_set(&action, "edit", JVal.Obj(ws_edit))
            actions.push(JVal.Obj(action))
        }
    }

    JVal.Arr(actions)
}
