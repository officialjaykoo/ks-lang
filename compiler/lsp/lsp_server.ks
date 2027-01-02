// `ksc lsp`: JSON-RPC 2.0 / LSP 3.17 language server over binary stdin/stdout.
// Architecture:
// - Reader thread reads Content-Length framed messages, records `$/cancelRequest` immediately,
//   and forwards messages over an unbounded channel.
// - Worker thread drains queued messages, merges consecutive `didChange` edits per document
//   so the newest text always wins, runs full workspace analysis, and replies.

use base.errors.Span
use driver.commands
use driver.own_files.OwnFiles
use driver.system.System
use lsp.lsp_actions
use lsp.lsp_analysis
use lsp.lsp_analysis.OpenFile
use lsp.lsp_analysis.Snapshot
use lsp.lsp_complete
use lsp.lsp_json
use lsp.lsp_json.JVal
use lsp.lsp_nav
use lsp.lsp_pos
use lsp.lsp_pos.PosEncoding
use lsp.lsp_symbols
use lsp.lsp_uri
use std.sync.Mutex
use std.sync.Receiver
use std.sync.Sender
use std.sync.channel
use std.thread.ThreadScope
use std.thread.thread_scope

enum Incoming {
    Message(JVal),
    ParseError(String),
    Eof,
}

fn id_key(id: JVal) -> String {
    match id {
        JVal.Int(n) => f"i:{n}".to_string(),
        JVal.Str(s) => f"s:{s}".to_string(),
        _ => String.new(),
    }
}

fn send_frame[S: System + Sync](os: S, body: Str) {
    let header = f"Content-Length: {body.byte_len()}\r\n\r\n".to_string()
    let _ = os.write_stdout(header.as_bytes())
    let _ = os.write_stdout(body.as_bytes())
}

fn send_result[S: System + Sync](os: S, id: JVal, move result: JVal) {
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "jsonrpc", JVal.Str("2.0".to_string()))
    lsp_json.obj_set(&pairs, "id", id.clone())
    lsp_json.obj_set(&pairs, "result", move result)
    send_frame(os, JVal.Obj(pairs).to_json().as_str())
}

fn send_error[S: System + Sync](os: S, id: JVal, code: i64, msg: Str) {
    var err_pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&err_pairs, "code", JVal.Int(code))
    lsp_json.obj_set(&err_pairs, "message", JVal.Str(msg.to_string()))
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "jsonrpc", JVal.Str("2.0".to_string()))
    lsp_json.obj_set(&pairs, "id", id.clone())
    lsp_json.obj_set(&pairs, "error", JVal.Obj(err_pairs))
    send_frame(os, JVal.Obj(pairs).to_json().as_str())
}

fn send_notification[S: System + Sync](os: S, method: Str, move params: JVal) {
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "jsonrpc", JVal.Str("2.0".to_string()))
    lsp_json.obj_set(&pairs, "method", JVal.Str(method.to_string()))
    lsp_json.obj_set(&pairs, "params", move params)
    send_frame(os, JVal.Obj(pairs).to_json().as_str())
}

// Buffered binary reader for Content-Length framing on stdin.
type FrameReader {
    buf: List[u8],
    pos: usize,
    eof: bool,
}

impl FrameReader {
    fn new() -> FrameReader {
        FrameReader(buf: List.new(), pos: 0, eof: false)
    }

    fn compact(inout self) {
        if self.pos > 0 {
            let rem = self.buf.len() - self.pos
            for i in 0..rem {
                self.buf[checked i] = self.buf[checked self.pos + i]
            }
            self.buf.truncate(rem)
            self.pos = 0
        }
    }

    fn fill[S: System + Sync](inout self, os: S) -> bool {
        if self.eof { return false }
        if self.pos > 4096 { self.compact() }
        let chunk = os.read_stdin(4096)
        if chunk.is_empty() {
            self.eof = true
            return false
        }
        self.buf.extend_from_slice(chunk[..])
        true
    }

    fn read_line[S: System + Sync](inout self, os: S) -> Option[String] {
        loop {
            for i in self.pos..self.buf.len() {
                if self.buf[checked i] == 10u8 {
                    let end = if i > self.pos && self.buf[checked i - 1] == 13u8 { i - 1 } else { i }
                    let line = String.try_from_utf8(Bytes.from_slice(self.buf[checked self.pos..end])).unwrap_or(String.new())
                    self.pos = i + 1
                    return Some(line)
                }
            }
            if !self.fill(os) { return None }
        }
    }

    fn read_exact[S: System + Sync](inout self, os: S, n: usize) -> Option[String] {
        while self.buf.len() - self.pos < n {
            if !self.fill(os) { return None }
        }
        let s = String.try_from_utf8(Bytes.from_slice(self.buf[checked self.pos..self.pos + n])).unwrap_or(String.new())
        self.pos += n
        Some(s)
    }

    fn next_message[S: System + Sync](inout self, os: S) -> Incoming {
        var content_len = 0usize
        var has_len = false
        loop {
            let line = match self.read_line(os) {
                Some(l) => l,
                None => return Incoming.Eof,
            }
            if line.is_empty() {
                if has_len { break }
                continue
            }
            let lower = line.lowercased()
            match lower.strip_prefix("content-length:") {
                Some(rest) => {
                    match rest.trim().try_parse_usize() {
                        Some(n) => {
                            content_len = n
                            has_len = true
                        }
                        None => {}
                    }
                }
                None => {}
            }
        }
        let body = match self.read_exact(os, content_len) {
            Some(s) => s,
            None => return Incoming.Eof,
        }
        match lsp_json.parse(body.as_str()) {
            Ok(val) => Incoming.Message(val),
            Err(why) => Incoming.ParseError(why),
        }
    }
}

fn reader_loop[S: System + Sync](os: S, tx: Sender[Incoming], cancelled: Mutex[Set[String]]) {
    var reader = FrameReader.new()
    loop {
        let msg = reader.next_message(os)
        match msg {
            Incoming.Eof => {
                let _ = tx.send(Incoming.Eof)
                break
            }
            Incoming.ParseError(why) => {
                let _ = tx.send(Incoming.ParseError(why))
            }
            Incoming.Message(val) => {
                let is_cancel = match val.get_str("method") {
                    Some(m) => m.as_str() == "$/cancelRequest",
                    None => false,
                }
                if is_cancel {
                    match val.get("params") {
                        Some(p) => match p.get("id") {
                            Some(cid) => {
                                let k = id_key(cid)
                                if !k.is_empty() {
                                    var g = cancelled.lock()
                                    let _ = g.value_mut().insert(move k)
                                }
                            }
                            None => {}
                        },
                        None => {}
                    }
                    continue
                }
                let _ = tx.send(Incoming.Message(val))
            }
        }
    }
}

// Apply incremental or full `contentChanges` to `text`.
fn apply_changes(orig: Str, changes: List[JVal], enc: PosEncoding) -> String {
    var cur = orig.to_string()
    for ch in changes {
        let new_text = match ch.get_str("text") {
            Some(t) => t,
            None => continue,
        }
        match ch.get("range") {
            Some(range) => {
                let start_obj = match range.get("start") {
                    Some(s) => s,
                    None => {
                        cur = new_text
                        continue
                    }
                }
                let end_obj = match range.get("end") {
                    Some(e) => e,
                    None => {
                        cur = new_text
                        continue
                    }
                }
                let sl = start_obj.get_i64("line").unwrap_or(0).max(0).wrapping_to_u32()
                let sc = start_obj.get_i64("character").unwrap_or(0).max(0).wrapping_to_u32()
                let el = end_obj.get_i64("line").unwrap_or(0).max(0).wrapping_to_u32()
                let ec = end_obj.get_i64("character").unwrap_or(0).max(0).wrapping_to_u32()
                let so = lsp_pos.pos_to_offset(cur.as_str(), sl, sc, enc).to_usize()
                let eo = lsp_pos.pos_to_offset(cur.as_str(), el, ec, enc).to_usize().max(so)
                var next = String.with_capacity(cur.byte_len() - (eo - so) + new_text.byte_len())
                next.push_str(cur.as_str()[checked ..so])
                next.push_str(new_text.as_str())
                next.push_str(cur.as_str()[checked eo..])
                cur = next
            }
            None => {
                cur = new_text
            }
        }
    }
    cur
}

fn build_initialize_result(enc: PosEncoding) -> JVal {
    var sync_pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&sync_pairs, "openClose", JVal.Bool(true))
    lsp_json.obj_set(&sync_pairs, "change", JVal.Int(2))
    lsp_json.obj_set(&sync_pairs, "save", JVal.Bool(true))

    var rename_opts = List[(String, JVal)].new()
    lsp_json.obj_set(&rename_opts, "prepareProvider", JVal.Bool(true))

    var caps = List[(String, JVal)].new()
    lsp_json.obj_set(&caps, "positionEncoding", JVal.Str(match enc { PosEncoding.Utf8 => "utf-8".to_string(), PosEncoding.Utf16 => "utf-16".to_string() }))
    lsp_json.obj_set(&caps, "textDocumentSync", JVal.Obj(sync_pairs))
    lsp_json.obj_set(&caps, "documentFormattingProvider", JVal.Bool(true))
    lsp_json.obj_set(&caps, "codeActionProvider", JVal.Bool(true))
    lsp_json.obj_set(&caps, "hoverProvider", JVal.Bool(true))
    lsp_json.obj_set(&caps, "definitionProvider", JVal.Bool(true))
    lsp_json.obj_set(&caps, "referencesProvider", JVal.Bool(true))
    lsp_json.obj_set(&caps, "renameProvider", JVal.Obj(rename_opts))
    var comp_triggers = List[JVal].new()
    comp_triggers.push(JVal.Str(".".to_string()))
    var comp_opts = List[(String, JVal)].new()
    lsp_json.obj_set(&comp_opts, "triggerCharacters", JVal.Arr(comp_triggers))

    var sig_triggers = List[JVal].new()
    sig_triggers.push(JVal.Str("(".to_string()))
    sig_triggers.push(JVal.Str(",".to_string()))
    var sig_opts = List[(String, JVal)].new()
    lsp_json.obj_set(&sig_opts, "triggerCharacters", JVal.Arr(sig_triggers))

    lsp_json.obj_set(&caps, "documentSymbolProvider", JVal.Bool(true))
    lsp_json.obj_set(&caps, "workspaceSymbolProvider", JVal.Bool(true))
    lsp_json.obj_set(&caps, "completionProvider", JVal.Obj(comp_opts))
    lsp_json.obj_set(&caps, "signatureHelpProvider", JVal.Obj(sig_opts))

    var info = List[(String, JVal)].new()
    let ver = commands.VERSION
    lsp_json.obj_set(&info, "name", JVal.Str("ksc".to_string()))
    lsp_json.obj_set(&info, "version", JVal.Str(ver.to_string()))

    var res = List[(String, JVal)].new()
    lsp_json.obj_set(&res, "capabilities", JVal.Obj(caps))
    lsp_json.obj_set(&res, "serverInfo", JVal.Obj(info))
    JVal.Obj(res)
}

fn pick_encoding(params: Option[JVal]) -> PosEncoding {
    let p = match params {
        Some(v) => v.clone(),
        None => return PosEncoding.Utf16,
    }
    let caps = match p.get("capabilities") {
        Some(v) => v,
        None => return PosEncoding.Utf16,
    }
    let gen = match caps.get("general") {
        Some(v) => v,
        None => return PosEncoding.Utf16,
    }
    let encs = match gen.get("positionEncodings") {
        Some(v) => match v.as_arr() {
            Some(xs) => xs,
            None => return PosEncoding.Utf16,
        },
        None => return PosEncoding.Utf16,
    }
    for e in encs {
        match e.as_str() {
            Some(s) => if s.as_str() == "utf-8" { return PosEncoding.Utf8 },
            None => {}
        }
    }
    PosEncoding.Utf16
}

fn client_supports_rename_file(params: Option[JVal]) -> bool {
    let p = match params {
        Some(v) => v.clone(),
        None => return false,
    }
    let caps = match p.get("capabilities") {
        Some(v) => v,
        None => return false,
    }
    let ws = match caps.get("workspace") {
        Some(v) => v,
        None => return false,
    }
    let we = match ws.get("workspaceEdit") {
        Some(v) => v,
        None => return false,
    }
    let ops = match we.get("resourceOperations") {
        Some(v) => match v.as_arr() {
            Some(xs) => xs,
            None => return false,
        },
        None => return false,
    }
    for op in ops {
        match op.as_str() {
            Some(s) => if s.as_str() == "rename" { return true },
            None => {}
        }
    }
    false
}

fn publish_diagnostics[S: System + Sync](os: S, snap: Snapshot, enc: PosEncoding, inout published: Set[String], open_files: Map[String, OpenFile]) {
    // Group diagnostics by canonical path key.
    var by_key = Map[String, (String, List[JVal])].new()

    // Seed all workspace files so cleared diagnostics get an empty list.
    for p in snap.workspace_files {
        let k = lsp_uri.canonical_key(p.as_str())
        let uri = match open_files.get(k) {
            Some(of) => of.uri.clone(),
            None => lsp_uri.path_to_uri(p.as_str()),
        }
        let _ = by_key.insert(move k, (uri, List.new()))
    }

    // Add errors (severity 1 = Error).
    for err in snap.errors {
        if err.is_std { continue }
        let k = lsp_uri.canonical_key(err.path.as_str())
        let uri = match open_files.get(k) {
            Some(of) => of.uri.clone(),
            None => lsp_uri.path_to_uri(err.path.as_str()),
        }
        let src = match err.src {
            Some(t) => t.clone(),
            None => String.new(),
        }
        var msg = err.report.message.clone()
        match err.report.hint {
            Some(h) => {
                if !h.is_empty() { msg.write_format(f"\nhint: {h}") }
            }
            None => {}
        }
        var d = List[(String, JVal)].new()
        lsp_json.obj_set(&d, "range", lsp_pos.range_json(src.as_str(), err.report.span, enc))
        lsp_json.obj_set(&d, "severity", JVal.Int(1))
        lsp_json.obj_set(&d, "code", JVal.Str(f"{err.report.code}".to_string()))
        lsp_json.obj_set(&d, "source", JVal.Str("ksc".to_string()))
        lsp_json.obj_set(&d, "message", JVal.Str(move msg))
        var list = match by_key.get(k) {
            Some(entry) => entry.1.clone(),
            None => List.new(),
        }
        list.push(JVal.Obj(d))
        let _ = by_key.insert(move k, (uri, move list))
    }

    // Add hints (severity 4 = Hint).
    for h in snap.hints {
        if h.module >= snap.s.program.modules.len() { continue }
        let mpath = snap.s.program.modules[checked h.module].path.clone()
        let msrc = snap.s.program.modules[checked h.module].file.src.clone()
        let k = lsp_uri.canonical_key(mpath.as_str())
        let uri = match open_files.get(k) {
            Some(of) => of.uri.clone(),
            None => lsp_uri.path_to_uri(mpath.as_str()),
        }
        var msg = h.message.clone()
        if !h.faster.is_empty() { msg.write_format(f"\nfaster: {h.faster}") }
        var d = List[(String, JVal)].new()
        lsp_json.obj_set(&d, "range", lsp_pos.range_json(msrc.as_str(), h.span, enc))
        lsp_json.obj_set(&d, "severity", JVal.Int(4))
        lsp_json.obj_set(&d, "code", JVal.Str(h.rule.clone()))
        lsp_json.obj_set(&d, "source", JVal.Str("ksc".to_string()))
        lsp_json.obj_set(&d, "message", JVal.Str(move msg))
        var list = match by_key.get(k) {
            Some(entry) => entry.1.clone(),
            None => List.new(),
        }
        list.push(JVal.Obj(d))
        let _ = by_key.insert(move k, (uri, move list))
    }

    // Clear any previously published file that is no longer in `by_key`.
    var stale = List[String].new()
    for prev_uri in published.iter() {
        let pk = lsp_uri.canonical_key(lsp_uri.uri_to_path(prev_uri.as_str()).as_str())
        if !by_key.contains_key(pk) {
            stale.push(prev_uri.clone())
        }
    }
    for uri in stale {
        var params = List[(String, JVal)].new()
        lsp_json.obj_set(&params, "uri", JVal.Str(uri.clone()))
        lsp_json.obj_set(&params, "diagnostics", JVal.Arr(List.new()))
        send_notification(os, "textDocument/publishDiagnostics", JVal.Obj(params))
        let _ = published.remove(uri)
    }

    // Publish all current files.
    for (_, entry) in by_key.iter() {
        var params = List[(String, JVal)].new()
        lsp_json.obj_set(&params, "uri", JVal.Str(entry.0.clone()))
        lsp_json.obj_set(&params, "diagnostics", JVal.Arr(entry.1.clone()))
        send_notification(os, "textDocument/publishDiagnostics", JVal.Obj(params))
        let _ = published.insert(entry.0.clone())
    }
}

pub fn run[S: System + Sync](os: S, io: BlockingIo, args: List[String]) -> Result[(), String] {
    let _ = args.len()
    os.set_binary_stdio()
    let own = OwnFiles.with_std(os, io)?
    let std_cache_dir = lsp_analysis.ensure_std_cache(os, io, own)

    let (tx, rx) = channel[Incoming](0)
    let cancelled = Mutex[Set[String]].new(Set.new())

    thread_scope(fn(scope: ThreadScope) {
        scope.spawn(fn() {
            reader_loop(os, tx, cancelled)
        })

        var initialized = false
        var shutting_down = false
        var enc = PosEncoding.Utf16
        var supports_rename_file = false
        var open_files = Map[String, OpenFile].new()
        var published = Set[String].new()
        var last_snap: Option[Snapshot] = None
        var dirty_path = String.new()
        var queue = List[Incoming].new()

        loop {
            if queue.is_empty() {
                match rx.recv() {
                    Ok(m) => queue.push(move m),
                    Err(_) => break,
                }
            }
            // Drain any additional waiting messages so edits can be merged.
            loop {
                match rx.try_recv() {
                    Ok(m) => queue.push(move m),
                    Err(_) => break,
                }
            }

            // First pass: apply all waiting document sync notifications so newest text always wins.
            var remaining = List[Incoming].new()
            for item in queue.into_iter() {
                match item {
                    Incoming.Message(val) => {
                        let method = val.get_str("method").unwrap_or(String.new())
                        let has_id = val.get("id").is_some()
                        if !has_id && (method.as_str() == "textDocument/didOpen" || method.as_str() == "textDocument/didChange" || method.as_str() == "textDocument/didClose" || method.as_str() == "textDocument/didSave") {
                            if initialized {
                                match val.get("params") {
                                    Some(params) => {
                                        if method.as_str() == "textDocument/didOpen" {
                                            match params.get("textDocument") {
                                                Some(td) => {
                                                    let uri = td.get_str("uri").unwrap_or(String.new())
                                                    let text = td.get_str("text").unwrap_or(String.new())
                                                    if !uri.is_empty() {
                                                        let path = lsp_uri.uri_to_path(uri.as_str())
                                                        let key = lsp_uri.canonical_key(path.as_str())
                                                        let _ = open_files.insert(move key, OpenFile(path: path.clone(), uri: uri, text: text))
                                                        dirty_path = path
                                                    }
                                                }
                                                None => {}
                                            }
                                        } else if method.as_str() == "textDocument/didChange" {
                                            match params.get("textDocument") {
                                                Some(td) => {
                                                    let uri = td.get_str("uri").unwrap_or(String.new())
                                                    if !uri.is_empty() {
                                                        let path = lsp_uri.uri_to_path(uri.as_str())
                                                        let key = lsp_uri.canonical_key(path.as_str())
                                                        let changes = match params.get("contentChanges") {
                                                            Some(c) => c.as_arr().unwrap_or(List.new()),
                                                            None => List.new(),
                                                        }
                                                        let prev_text = match open_files.get(key) {
                                                            Some(of) => of.text.clone(),
                                                            None => String.new(),
                                                        }
                                                        let prev_path = match open_files.get(key) {
                                                            Some(of) => of.path.clone(),
                                                            None => path.clone(),
                                                        }
                                                        let prev_uri = match open_files.get(key) {
                                                            Some(of) => of.uri.clone(),
                                                            None => uri.clone(),
                                                        }
                                                        let new_t = apply_changes(prev_text.as_str(), changes, enc)
                                                        let _ = open_files.insert(move key, OpenFile(path: prev_path.clone(), uri: prev_uri, text: new_t))
                                                        dirty_path = prev_path
                                                    }
                                                }
                                                None => {}
                                            }
                                        } else if method.as_str() == "textDocument/didClose" {
                                            match params.get("textDocument") {
                                                Some(td) => {
                                                    let uri = td.get_str("uri").unwrap_or(String.new())
                                                    if !uri.is_empty() {
                                                        let path = lsp_uri.uri_to_path(uri.as_str())
                                                        let key = lsp_uri.canonical_key(path.as_str())
                                                        let _ = open_files.remove(key)
                                                        if !io.exists(path.as_str()) {
                                                            var cp = List[(String, JVal)].new()
                                                            lsp_json.obj_set(&cp, "uri", JVal.Str(uri.clone()))
                                                            lsp_json.obj_set(&cp, "diagnostics", JVal.Arr(List.new()))
                                                            send_notification(os, "textDocument/publishDiagnostics", JVal.Obj(cp))
                                                            let _ = published.remove(uri)
                                                        } else {
                                                            dirty_path = path
                                                        }
                                                    }
                                                }
                                                None => {}
                                            }
                                        } else if method.as_str() == "textDocument/didSave" {
                                            match params.get("textDocument") {
                                                Some(td) => {
                                                    let uri = td.get_str("uri").unwrap_or(String.new())
                                                    if !uri.is_empty() {
                                                        dirty_path = lsp_uri.uri_to_path(uri.as_str())
                                                    }
                                                }
                                                None => {}
                                            }
                                        }
                                    }
                                    None => {}
                                }
                            }
                        } else {
                            remaining.push(Incoming.Message(val))
                        }
                    }
                    other => remaining.push(move other),
                }
            }
            queue = List.new()

            // Re-analyze once if any document changed, BEFORE answering any requests.
            if initialized && !dirty_path.is_empty() {
                let snap = lsp_analysis.analyze(os, io, dirty_path.as_str(), open_files, own, std_cache_dir.as_str())
                publish_diagnostics(os, snap, enc, &published, open_files)
                last_snap = Some(snap)
                dirty_path = String.new()
            }

            var should_exit = false
            for item in remaining.into_iter() {
                match item {
                    Incoming.Eof => {
                        should_exit = true
                        break
                    }
                    Incoming.ParseError(why) => {
                        send_error(os, JVal.Null, -32700, why.as_str())
                    }
                    Incoming.Message(val) => {
                        let method = val.get_str("method").unwrap_or(String.new())
                        let id_opt = val.get("id")
                        if method.as_str() == "exit" {
                            os.exit(if shutting_down { 0 } else { 1 })
                        }
                        if method.as_str() == "initialized" { continue }
                        if method.as_str() == "initialize" {
                            enc = pick_encoding(val.get("params"))
                            supports_rename_file = client_supports_rename_file(val.get("params"))
                            initialized = true
                            match id_opt {
                                Some(id) => send_result(os, id, build_initialize_result(enc)),
                                None => {}
                            }
                            continue
                        }
                        if !initialized {
                            match id_opt {
                                Some(id) => send_error(os, id, -32002, "server not initialized"),
                                None => {}
                            }
                            continue
                        }
                        if method.as_str() == "shutdown" {
                            shutting_down = true
                            match id_opt {
                                Some(id) => send_result(os, id, JVal.Null),
                                None => {}
                            }
                            continue
                        }
                        if shutting_down {
                            match id_opt {
                                Some(id) => send_error(os, id, -32600, "server is shutting down"),
                                None => {}
                            }
                            continue
                        }
                        match id_opt {
                            Some(id) => {
                                let k = id_key(id)
                                var is_cancelled = false
                                if !k.is_empty() {
                                    var g = cancelled.lock()
                                    if g.value().contains(k) {
                                        let _ = g.value_mut().remove(k)
                                        is_cancelled = true
                                    }
                                }
                                if is_cancelled {
                                    send_error(os, id, -32800, "request cancelled")
                                    continue
                                }
                                let params = val.get("params").unwrap_or(JVal.Null)
                                if method.as_str() == "textDocument/formatting" {
                                    let uri = match params.get("textDocument") {
                                        Some(td) => td.get_str("uri").unwrap_or(String.new()),
                                        None => String.new(),
                                    }
                                    if uri.is_empty() {
                                        send_result(os, id, JVal.Arr(List.new()))
                                        continue
                                    }
                                    let path = lsp_uri.uri_to_path(uri.as_str())
                                    let key = lsp_uri.canonical_key(path.as_str())
                                    let text_opt = match open_files.get(key) {
                                        Some(of) => Some(of.text.clone()),
                                        None => io.read_file(path.as_str()).ok(),
                                    }
                                    match text_opt {
                                        Some(text) => send_result(os, id, lsp_actions.format_document(text.as_str(), enc)),
                                        None => send_result(os, id, JVal.Arr(List.new())),
                                    }
                                    continue
                                }
                                if method.as_str() == "textDocument/codeAction" {
                                    let uri = match params.get("textDocument") {
                                        Some(td) => td.get_str("uri").unwrap_or(String.new()),
                                        None => String.new(),
                                    }
                                    if uri.is_empty() {
                                        send_result(os, id, JVal.Arr(List.new()))
                                        continue
                                    }
                                    let path = lsp_uri.uri_to_path(uri.as_str())
                                    let key = lsp_uri.canonical_key(path.as_str())
                                    let text = match open_files.get(key) {
                                        Some(of) => of.text.clone(),
                                        None => io.read_file(path.as_str()).unwrap_or(String.new()),
                                    }
                                    let (rs, re) = match params.get("range") {
                                        Some(rng) => {
                                            let s_obj = rng.get("start").unwrap_or(JVal.Null)
                                            let e_obj = rng.get("end").unwrap_or(JVal.Null)
                                            let sl = s_obj.get_i64("line").unwrap_or(0).max(0).wrapping_to_u32()
                                            let sc = s_obj.get_i64("character").unwrap_or(0).max(0).wrapping_to_u32()
                                            let el = e_obj.get_i64("line").unwrap_or(0).max(0).wrapping_to_u32()
                                            let ec = e_obj.get_i64("character").unwrap_or(0).max(0).wrapping_to_u32()
                                            (lsp_pos.pos_to_offset(text.as_str(), sl, sc, enc), lsp_pos.pos_to_offset(text.as_str(), el, ec, enc))
                                        }
                                        None => (0u32, text.byte_len().wrapping_to_u32()),
                                    }
                                    if last_snap.is_none() {
                                        let snap = lsp_analysis.analyze(os, io, path.as_str(), open_files, own, std_cache_dir.as_str())
                                        last_snap = Some(snap)
                                    }
                                    match last_snap {
                                        Some(snap) => send_result(os, id, lsp_actions.code_actions(io, snap, uri.as_str(), text.as_str(), rs, re, enc, open_files)),
                                        None => send_result(os, id, JVal.Arr(List.new())),
                                    }
                                    continue
                                }
                                if method.as_str() == "textDocument/hover" || method.as_str() == "textDocument/definition" || method.as_str() == "textDocument/references" || method.as_str() == "textDocument/prepareRename" || method.as_str() == "textDocument/rename" {
                                    let uri = match params.get("textDocument") {
                                        Some(td) => td.get_str("uri").unwrap_or(String.new()),
                                        None => String.new(),
                                    }
                                    if uri.is_empty() {
                                        send_result(os, id, JVal.Null)
                                        continue
                                    }
                                    let path = lsp_uri.uri_to_path(uri.as_str())
                                    let need_reanalyze = match last_snap {
                                        Some(s) => lsp_nav.find_module_index(s, path.as_str()).is_none(),
                                        None => true,
                                    }
                                    if need_reanalyze {
                                        let fresh = lsp_analysis.analyze(os, io, path.as_str(), open_files, own, std_cache_dir.as_str())
                                        last_snap = Some(fresh)
                                    }
                                    match last_snap {
                                        Some(snap) => {
                                            let mod_idx = match lsp_nav.find_module_index(snap, path.as_str()) {
                                                Some(i) => i,
                                                None => {
                                                    send_result(os, id, JVal.Null)
                                                    continue
                                                }
                                            }
                                            let pos_obj = params.get("position").unwrap_or(JVal.Null)
                                            let line = pos_obj.get_i64("line").unwrap_or(0).max(0).wrapping_to_u32()
                                            let col = pos_obj.get_i64("character").unwrap_or(0).max(0).wrapping_to_u32()
                                            let src = snap.s.program.modules[checked mod_idx].file.src.clone()
                                            let off = lsp_pos.pos_to_offset(src.as_str(), line, col, enc)
                                            match snap.checked {
                                                Some(chk) => {
                                                    if method.as_str() == "textDocument/hover" {
                                                        match lsp_nav.resolve_at(snap, chk, mod_idx, off) {
                                                            Some(res) => send_result(os, id, lsp_nav.hover_json(res, src.as_str(), enc)),
                                                            None => send_result(os, id, JVal.Null),
                                                        }
                                                    } else if method.as_str() == "textDocument/definition" {
                                                        let loc = match lsp_nav.resolve_at(snap, chk, mod_idx, off) {
                                                            Some(res) => match res.sym {
                                                                Some(sym) => lsp_nav.definition_location(snap, chk, sym, open_files),
                                                                None => None,
                                                            },
                                                            None => None,
                                                        }
                                                        match loc {
                                                            Some(d) => send_result(os, id, lsp_nav.location_json(d.0.as_str(), d.1.as_str(), d.2, enc)),
                                                            None => send_result(os, id, JVal.Null),
                                                        }
                                                    } else if method.as_str() == "textDocument/references" {
                                                        let inc_decl = match params.get("context") {
                                                            Some(ctx) => ctx.get_bool("includeDeclaration").unwrap_or(true),
                                                            None => true,
                                                        }
                                                        var arr = List[JVal].new()
                                                        match lsp_nav.resolve_at(snap, chk, mod_idx, off) {
                                                            Some(res) => match res.sym {
                                                                Some(sym) => {
                                                                    let occs = lsp_nav.collect_references(snap, chk, sym, inc_decl, open_files)
                                                                    for occ in occs {
                                                                        arr.push(lsp_nav.location_json(occ.uri.as_str(), occ.src.as_str(), occ.span, enc))
                                                                    }
                                                                }
                                                                None => {}
                                                            },
                                                            None => {}
                                                        }
                                                        send_result(os, id, JVal.Arr(arr))
                                                    } else if method.as_str() == "textDocument/prepareRename" {
                                                        match lsp_nav.prepare_rename(snap, chk, mod_idx, off, src.as_str(), enc) {
                                                            Ok(v) => send_result(os, id, move v),
                                                            Err(why) => send_error(os, id, -32602, why.as_str()),
                                                        }
                                                    } else {
                                                        let new_name = params.get_str("newName").unwrap_or(String.new())
                                                        match lsp_nav.rename_symbol(os, io, snap, chk, mod_idx, off, new_name.as_str(), enc, open_files, own, supports_rename_file) {
                                                            Ok(v) => send_result(os, id, move v),
                                                            Err(why) => send_error(os, id, -32602, why.as_str()),
                                                        }
                                                    }
                                                }
                                                None => send_result(os, id, JVal.Null),
                                            }
                                        }
                                        None => send_result(os, id, JVal.Null),
                                    }
                                    continue
                                }
                                if method.as_str() == "textDocument/documentSymbol" {
                                    let uri = match params.get("textDocument") {
                                        Some(td) => td.get_str("uri").unwrap_or(String.new()),
                                        None => String.new(),
                                    }
                                    if uri.is_empty() {
                                        send_result(os, id, JVal.Arr(List.new()))
                                        continue
                                    }
                                    let path = lsp_uri.uri_to_path(uri.as_str())
                                    let need_reanalyze = match last_snap {
                                        Some(s) => lsp_nav.find_module_index(s, path.as_str()).is_none(),
                                        None => true,
                                    }
                                    if need_reanalyze {
                                        let fresh = lsp_analysis.analyze(os, io, path.as_str(), open_files, own, std_cache_dir.as_str())
                                        last_snap = Some(fresh)
                                    }
                                    match last_snap {
                                        Some(snap) => match lsp_nav.find_module_index(snap, path.as_str()) {
                                            Some(mod_idx) => send_result(os, id, lsp_symbols.document_symbols(snap, mod_idx, enc)),
                                            None => send_result(os, id, JVal.Arr(List.new())),
                                        },
                                        None => send_result(os, id, JVal.Arr(List.new())),
                                    }
                                    continue
                                }
                                if method.as_str() == "workspace/symbol" {
                                    let query = params.get_str("query").unwrap_or(String.new())
                                    match last_snap {
                                        Some(snap) => send_result(os, id, lsp_symbols.workspace_symbols(snap, query.as_str(), enc, open_files)),
                                        None => send_result(os, id, JVal.Arr(List.new())),
                                    }
                                    continue
                                }
                                if method.as_str() == "textDocument/completion" || method.as_str() == "textDocument/signatureHelp" {
                                    let uri = match params.get("textDocument") {
                                        Some(td) => td.get_str("uri").unwrap_or(String.new()),
                                        None => String.new(),
                                    }
                                    if uri.is_empty() {
                                        send_result(os, id, JVal.Null)
                                        continue
                                    }
                                    let path = lsp_uri.uri_to_path(uri.as_str())
                                    let key = lsp_uri.canonical_key(path.as_str())
                                    let text = match open_files.get(key) {
                                        Some(of) => of.text.clone(),
                                        None => io.read_file(path.as_str()).unwrap_or(String.new()),
                                    }
                                    let pos_obj = params.get("position").unwrap_or(JVal.Null)
                                    let line = pos_obj.get_i64("line").unwrap_or(0).max(0).wrapping_to_u32()
                                    let col = pos_obj.get_i64("character").unwrap_or(0).max(0).wrapping_to_u32()
                                    let off = lsp_pos.pos_to_offset(text.as_str(), line, col, enc)
                                    if method.as_str() == "textDocument/completion" {
                                        send_result(os, id, lsp_complete.completion(os, io, path.as_str(), uri.as_str(), text.as_str(), off, open_files, own, std_cache_dir.as_str()))
                                    } else {
                                        send_result(os, id, lsp_complete.signature_help(os, io, path.as_str(), uri.as_str(), text.as_str(), off, open_files, own, std_cache_dir.as_str()))
                                    }
                                    continue
                                }
                                send_error(os, id, -32601, f"method not found: {method}".to_string().as_str())
                            }
                            None => {}
                        }
                    }
                }
            }
            if should_exit { break }
        }
    })

    Ok(())
}
