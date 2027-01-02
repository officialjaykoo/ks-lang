use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn ksc_bin() -> &'static str {
    env!("CARGO_BIN_EXE_ksc")
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks_lsp_test_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn path_to_file_uri(p: &Path) -> String {
    let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mut s = abs.to_string_lossy().replace('\\', "/");
    if let Some(stripped) = s.strip_prefix("//?/") {
        s = stripped.to_string();
    }
    let mut encoded = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                encoded.push(b as char);
            }
            b':' => encoded.push_str("%3A"),
            _ => encoded.push_str(&format!("%{:02X}", b)),
        }
    }
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

/// Minimal strict JSON value + parser/serializer (zero external crates).
#[derive(Debug, Clone, PartialEq)]
enum JVal {
    Null,
    Bool(bool),
    Num(i64),
    Str(String),
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
}

impl JVal {
    fn get(&self, key: &str) -> Option<&JVal> {
        let JVal::Obj(entries) = self else {
            return None;
        };
        entries.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            JVal::Str(s) => Some(s),
            _ => None,
        }
    }
    fn as_num(&self) -> Option<i64> {
        match self {
            JVal::Num(n) => Some(*n),
            _ => None,
        }
    }
    fn as_bool(&self) -> Option<bool> {
        match self {
            JVal::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn as_arr(&self) -> Option<&[JVal]> {
        match self {
            JVal::Arr(a) => Some(a),
            _ => None,
        }
    }
    fn as_obj(&self) -> Option<&[(String, JVal)]> {
        match self {
            JVal::Obj(o) => Some(o),
            _ => None,
        }
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct JParser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> JParser<'a> {
    fn skip_ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn parse_val(&mut self) -> Result<JVal, String> {
        self.skip_ws();
        if self.i >= self.b.len() {
            return Err("EOF".into());
        }
        match self.b[self.i] {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => self.parse_str().map(JVal::Str),
            b'n' => {
                self.i += 4;
                Ok(JVal::Null)
            }
            b't' => {
                self.i += 4;
                Ok(JVal::Bool(true))
            }
            b'f' => {
                self.i += 5;
                Ok(JVal::Bool(false))
            }
            b'-' | b'0'..=b'9' => self.parse_num(),
            c => Err(format!("unexpected byte {c} at {}", self.i)),
        }
    }
    fn parse_num(&mut self) -> Result<JVal, String> {
        let start = self.i;
        if self.b[self.i] == b'-' {
            self.i += 1;
        }
        while self.i < self.b.len() && self.b[self.i].is_ascii_digit() {
            self.i += 1;
        }
        let s = std::str::from_utf8(&self.b[start..self.i]).map_err(|e| e.to_string())?;
        Ok(JVal::Num(s.parse::<i64>().map_err(|e| e.to_string())?))
    }
    fn parse_hex4(&mut self) -> Result<u32, String> {
        if self.i + 4 > self.b.len() {
            return Err("short \\u".into());
        }
        let s = std::str::from_utf8(&self.b[self.i..self.i + 4]).map_err(|e| e.to_string())?;
        self.i += 4;
        u32::from_str_radix(s, 16).map_err(|e| e.to_string())
    }
    fn parse_str(&mut self) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        while self.i < self.b.len() {
            let b = self.b[self.i];
            if b == b'"' {
                self.i += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.i += 1;
                let esc = *self.b.get(self.i).ok_or("EOF in escape")?;
                self.i += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'u' => {
                        let u1 = self.parse_hex4()?;
                        if (0xD800..=0xDBFF).contains(&u1)
                            && self.i + 2 <= self.b.len()
                            && self.b[self.i] == b'\\'
                            && self.b[self.i + 1] == b'u'
                        {
                            self.i += 2;
                            let u2 = self.parse_hex4()?;
                            let cp = 0x10000 + ((u1 - 0xD800) << 10) + (u2 - 0xDC00);
                            out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                        } else {
                            out.push(char::from_u32(u1).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => out.push(esc as char),
                }
            } else {
                let s = std::str::from_utf8(&self.b[self.i..]).map_err(|e| e.to_string())?;
                let ch = s.chars().next().unwrap();
                out.push(ch);
                self.i += ch.len_utf8();
            }
        }
        Err("unterminated string".into())
    }
    fn parse_arr(&mut self) -> Result<JVal, String> {
        self.i += 1;
        let mut xs = Vec::new();
        self.skip_ws();
        if self.b.get(self.i) == Some(&b']') {
            self.i += 1;
            return Ok(JVal::Arr(xs));
        }
        loop {
            xs.push(self.parse_val()?);
            self.skip_ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(JVal::Arr(xs));
                }
                _ => return Err("expected , or ]".into()),
            }
        }
    }
    fn parse_obj(&mut self) -> Result<JVal, String> {
        self.i += 1;
        let mut xs = Vec::new();
        self.skip_ws();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(JVal::Obj(xs));
        }
        loop {
            self.skip_ws();
            let k = self.parse_str()?;
            self.skip_ws();
            if self.b.get(self.i) != Some(&b':') {
                return Err("expected :".into());
            }
            self.i += 1;
            let v = self.parse_val()?;
            xs.push((k, v));
            self.skip_ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(JVal::Obj(xs));
                }
                _ => return Err("expected , or }".into()),
            }
        }
    }
}

fn parse_json(s: &str) -> JVal {
    let mut p = JParser {
        b: s.as_bytes(),
        i: 0,
    };
    p.parse_val().unwrap_or_else(|e| panic!("invalid JSON ({e}): {s}"))
}

struct LspClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: i64,
    diags: Vec<(String, Vec<JVal>)>,
}

impl LspClient {
    fn start() -> Self {
        let mut child = Command::new(ksc_bin())
            .args(["lsp"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn ksc lsp");
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
            next_id: 1,
            diags: Vec::new(),
        }
    }

    fn send_raw(&mut self, body: &str) {
        let frame = format!("Content-Length: {}\r\n\r\n{}", body.len(), body);
        self.stdin.write_all(frame.as_bytes()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn read_msg(&mut self) -> JVal {
        let mut content_len: Option<usize> = None;
        loop {
            let mut line = String::new();
            let n = self.stdout.read_line(&mut line).expect("read header");
            assert!(n > 0, "unexpected EOF from ksc lsp");
            let trimmed = line.trim();
            if trimmed.is_empty() {
                if content_len.is_some() {
                    break;
                }
                continue;
            }
            if let Some(rest) = trimmed.to_ascii_lowercase().strip_prefix("content-length:") {
                content_len = Some(rest.trim().parse().unwrap());
            }
        }
        let len = content_len.expect("missing Content-Length");
        let mut buf = vec![0u8; len];
        self.stdout.read_exact(&mut buf).expect("read body");
        let text = String::from_utf8(buf).expect("valid utf-8 JSON body");
        parse_json(&text)
    }

    fn request(&mut self, method: &str, params_json: &str) -> JVal {
        let id = self.next_id;
        self.next_id += 1;
        let body = format!(
            "{{\"jsonrpc\":\"2.0\",\"id\":{id},\"method\":{},\"params\":{params_json}}}",
            json_escape(method)
        );
        self.send_raw(&body);
        loop {
            let msg = self.read_msg();
            if msg.get("method").and_then(|v| v.as_str()) == Some("textDocument/publishDiagnostics")
            {
                if let Some(p) = msg.get("params") {
                    let uri = p.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let list = p
                        .get("diagnostics")
                        .and_then(|v| v.as_arr())
                        .map(|a| a.to_vec())
                        .unwrap_or_default();
                    self.diags.push((uri, list));
                }
                continue;
            }
            if msg.get("id").and_then(|v| v.as_num()) == Some(id) {
                return msg;
            }
        }
    }

    fn notify(&mut self, method: &str, params_json: &str) {
        let body = format!(
            "{{\"jsonrpc\":\"2.0\",\"method\":{},\"params\":{params_json}}}",
            json_escape(method)
        );
        self.send_raw(&body);
    }

    fn initialize(&mut self, utf8: bool) -> JVal {
        let enc = if utf8 {
            "{\"general\":{\"positionEncodings\":[\"utf-8\",\"utf-16\"]}}"
        } else {
            "{\"general\":{\"positionEncodings\":[\"utf-16\"]}}"
        };
        let res = self.request("initialize", &format!("{{\"processId\":null,\"rootUri\":null,\"capabilities\":{enc}}}"));
        self.notify("initialized", "{}");
        res
    }

    fn did_open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            &format!(
                "{{\"textDocument\":{{\"uri\":{},\"languageId\":\"ks\",\"version\":1,\"text\":{}}}}}",
                json_escape(uri),
                json_escape(text)
            ),
        );
    }

    fn did_change_full(&mut self, uri: &str, version: i64, text: &str) {
        self.notify(
            "textDocument/didChange",
            &format!(
                "{{\"textDocument\":{{\"uri\":{},\"version\":{version}}},\"contentChanges\":[{{\"text\":{}}}]}}",
                json_escape(uri),
                json_escape(text)
            ),
        );
    }

    fn wait_diag_for(&mut self, uri: &str) -> Vec<JVal> {
        let needle = uri.to_ascii_lowercase();
        if let Some(pos) = self
            .diags
            .iter()
            .position(|(u, _)| u.to_ascii_lowercase() == needle)
        {
            return self.diags.remove(pos).1;
        }
        loop {
            let msg = self.read_msg();
            if msg.get("method").and_then(|v| v.as_str()) == Some("textDocument/publishDiagnostics")
            {
                if let Some(p) = msg.get("params") {
                    let u = p.get("uri").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let list = p
                        .get("diagnostics")
                        .and_then(|v| v.as_arr())
                        .map(|a| a.to_vec())
                        .unwrap_or_default();
                    if u.to_ascii_lowercase() == needle {
                        return list;
                    }
                    self.diags.push((u, list));
                }
            }
        }
    }

    fn shutdown_and_exit(mut self) {
        let res = self.request("shutdown", "null");
        assert!(res.get("error").is_none(), "shutdown error: {res:?}");
        self.notify("exit", "null");
        let status = self.child.wait().expect("wait ksc lsp exit");
        assert!(status.success(), "ksc lsp exit status: {status}");
    }
}

#[test]
fn lsp_lifecycle_and_error_handling() {
    let mut c = LspClient::start();

    // Pre-initialize request must fail with -32002.
    let pre = c.request("textDocument/hover", "{}");
    assert_eq!(
        pre.get("error").and_then(|e| e.get("code")).and_then(|v| v.as_num()),
        Some(-32002),
        "expected -32002 before initialize, got {pre:?}"
    );

    // Invalid JSON must return -32700 parse error and keep server alive.
    c.send_raw("{not valid json");
    let parse_err = c.read_msg();
    assert_eq!(
        parse_err.get("error").and_then(|e| e.get("code")).and_then(|v| v.as_num()),
        Some(-32700),
        "expected -32700 parse error, got {parse_err:?}"
    );

    // Initialize advertises all capabilities.
    let init = c.initialize(false);
    let caps = init.get("result").and_then(|r| r.get("capabilities")).unwrap();
    assert_eq!(caps.get("hoverProvider").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(caps.get("definitionProvider").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(caps.get("referencesProvider").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(caps.get("documentSymbolProvider").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(caps.get("workspaceSymbolProvider").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(caps.get("documentFormattingProvider").and_then(|v| v.as_bool()), Some(true));
    assert_eq!(caps.get("codeActionProvider").and_then(|v| v.as_bool()), Some(true));
    assert!(caps.get("renameProvider").is_some());
    assert!(caps.get("completionProvider").is_some());
    assert!(caps.get("signatureHelpProvider").is_some());

    // Unknown method returns -32601.
    let unk = c.request("ks/noSuchMethod", "{}");
    assert_eq!(
        unk.get("error").and_then(|e| e.get("code")).and_then(|v| v.as_num()),
        Some(-32601),
        "expected -32601, got {unk:?}"
    );

    c.shutdown_and_exit();
}

#[test]
fn lsp_diagnostics_code_action_and_formatting() {
    let dir = test_dir("diag_fix_fmt");
    let file = dir.join("main.ks");
    let broken = "\
fn main() {
    var xs = List[List[i64]].new()
    var row = List[i64].new()
    row.push(1)
    xs.push(row)
}
";
    std::fs::write(&file, broken).unwrap();
    let uri = path_to_file_uri(&file);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, broken);

    let diags = c.wait_diag_for(&uri);
    assert!(
        diags.iter().any(|d| d.get("code").and_then(|v| v.as_str()) == Some("E0009")),
        "expected E0009 diagnostic, got {diags:?}"
    );

    // CodeAction on line 4 (`xs.push(row)`) should offer a QuickFix inserting `move `.
    let ca = c.request(
        "textDocument/codeAction",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"range\":{{\"start\":{{\"line\":4,\"character\":0}},\"end\":{{\"line\":4,\"character\":20}}}},\"context\":{{\"diagnostics\":[]}}}}",
            json_escape(&uri)
        ),
    );
    let actions = ca.get("result").and_then(|v| v.as_arr()).expect("codeAction array");
    assert!(!actions.is_empty(), "expected at least one code action for E0009");
    let has_move_fix = actions.iter().any(|a| {
        a.get("edit")
            .and_then(|e| e.get("changes"))
            .and_then(|ch| ch.as_obj())
            .map(|entries| {
                entries.iter().any(|(_, edits)| {
                    edits.as_arr().map(|arr| {
                        arr.iter().any(|ed| {
                            ed.get("newText")
                                .and_then(|t| t.as_str())
                                .map(|s| s.contains("move"))
                                .unwrap_or(false)
                        })
                    }).unwrap_or(false)
                })
            })
            .unwrap_or(false)
    });
    assert!(has_move_fix, "expected QuickFix with `move`, got {actions:?}");

    // Fix the error via didChange -> diagnostics must clear!
    let fixed = "\
fn main() {
    var xs = List[List[i64]].new()
    var row = List[i64].new()
    row.push(1)
    xs.push(move row)
}
";
    c.did_change_full(&uri, 2, fixed);
    let cleared = c.wait_diag_for(&uri);
    assert!(
        cleared.iter().all(|d| d.get("severity").and_then(|v| v.as_num()) != Some(1)),
        "expected errors cleared after fix, got {cleared:?}"
    );

    // Formatting unformatted code returns TextEdit with formatted result.
    let messy = "fn main() {\n  let x=1+2\n  assert(x==3)\n}\n";
    c.did_change_full(&uri, 3, messy);
    let _ = c.wait_diag_for(&uri);
    let fmt_res = c.request(
        "textDocument/formatting",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"options\":{{\"tabSize\":4,\"insertSpaces\":true}}}}",
            json_escape(&uri)
        ),
    );
    let edits = fmt_res.get("result").and_then(|v| v.as_arr()).expect("formatting edits");
    assert!(!edits.is_empty(), "expected formatting edit");
    let new_text = edits[0].get("newText").and_then(|v| v.as_str()).unwrap();
    assert_eq!(new_text, "fn main() {\n    let x = 1 + 2\n    assert(x == 3)\n}\n");

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_hover_definition_references_rename_and_conflicts() {
    let dir = test_dir("nav_rename");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("ks.toml"), "[package]\nname = \"navpkg\"\n").unwrap();

    let util_path = dir.join("src/util.ks");
    let util_src = "\
/// Adds two integers.
pub fn helper(a: i64, b: i64) -> i64 {
    a + b
}

pub fn other_fn(x: i64) -> i64 {
    x * 2
}
";
    let main_path = dir.join("src/main.ks");
    let main_src = "\
use util.helper

fn good() -> i64 {
    let s = String.new()
    let _ = s.byte_len()
    helper(10, 20)
}

fn broken() -> i64 {
    let bad: i64 = \"not_an_int\"
    bad
}

fn main() {
    let total = good()
    assert(total == 30)
}
";
    std::fs::write(&util_path, util_src).unwrap();
    std::fs::write(&main_path, main_src).unwrap();
    let main_uri = path_to_file_uri(&main_path);
    let util_uri = path_to_file_uri(&util_path);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&main_uri, main_src);
    let _ = c.wait_diag_for(&main_uri);

    // 1. Hover on `helper` in `good()` (line 5, col 5) STILL works even though `broken()` has a type error!
    let hov = c.request(
        "textDocument/hover",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":5,\"character\":6}}}}",
            json_escape(&main_uri)
        ),
    );
    let hov_val = hov
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|ct| ct.get("value"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        hov_val.contains("fn helper(a: i64, b: i64) -> i64") && hov_val.contains("Adds two integers."),
        "hover should include signature and doc comment even with error in sibling fn, got: {hov_val:?}"
    );

    // 2. Definition of `helper` jumps to `src/util.ks` line 1.
    let def = c.request(
        "textDocument/definition",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":5,\"character\":6}}}}",
            json_escape(&main_uri)
        ),
    );
    let def_uri = def
        .get("result")
        .and_then(|r| r.get("uri"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let def_line = def
        .get("result")
        .and_then(|r| r.get("range"))
        .and_then(|r| r.get("start"))
        .and_then(|p| p.get("line"))
        .and_then(|v| v.as_num());
    assert_eq!(
        def_uri.to_ascii_lowercase().replace("%3a", ":"),
        util_uri.to_ascii_lowercase().replace("%3a", ":")
    );
    assert_eq!(def_line, Some(1));

    // 3. Definition of `String` (line 3, col 14) jumps into read-only cached std!
    let std_def = c.request(
        "textDocument/definition",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":3,\"character\":14}}}}",
            json_escape(&main_uri)
        ),
    );
    let std_uri = std_def
        .get("result")
        .and_then(|r| r.get("uri"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        std_uri.to_ascii_lowercase().contains("std") && std_uri.ends_with(".ks"),
        "expected definition into std cache .ks file, got: {std_def:?}"
    );

    // Now fix `broken()` so clean package-wide rename & conflict checks run on a valid program.
    let main_clean = "\
use util.helper

fn good() -> i64 {
    let s = String.new()
    let _ = s.byte_len()
    helper(10, 20)
}

fn main() {
    let total = good()
    assert(total == 30)
}
";
    c.did_change_full(&main_uri, 2, main_clean);
    let _ = c.wait_diag_for(&main_uri);

    // 4. References to `helper` find declaration in util.ks + use/call in main.ks.
    let refs = c.request(
        "textDocument/references",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":5,\"character\":6}},\"context\":{{\"includeDeclaration\":true}}}}",
            json_escape(&main_uri)
        ),
    );
    let ref_arr = refs.get("result").and_then(|v| v.as_arr()).expect("references array");
    assert!(
        ref_arr.len() >= 3,
        "expected >=3 references (decl + use + call), got {ref_arr:?}"
    );

    // 5. Valid rename `helper` -> `compute_sum` edits BOTH main.ks and util.ks.
    let ren_ok = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":5,\"character\":6}},\"newName\":\"compute_sum\"}}",
            json_escape(&main_uri)
        ),
    );
    let changes = ren_ok
        .get("result")
        .and_then(|r| r.get("changes"))
        .and_then(|c| c.as_obj())
        .expect("rename WorkspaceEdit changes");
    assert!(changes.len() >= 2, "expected edits in both main.ks and util.ks, got {changes:?}");

    // 6. Rename to reserved word `fn` must be refused.
    let ren_kw = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":5,\"character\":6}},\"newName\":\"fn\"}}",
            json_escape(&main_uri)
        ),
    );
    assert!(ren_kw.get("error").is_some(), "renaming to keyword must fail: {ren_kw:?}");

    // 7. Rename to conflicting name `other_fn` (already defined in util.ks) must be refused!
    let ren_conflict = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":5,\"character\":6}},\"newName\":\"other_fn\"}}",
            json_escape(&main_uri)
        ),
    );
    assert!(
        ren_conflict.get("error").is_some(),
        "renaming to conflicting name must fail: {ren_conflict:?}"
    );

    // 8. Rename on std symbol (`String`) must be refused.
    let ren_std = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":3,\"character\":14}},\"newName\":\"MyString\"}}",
            json_escape(&main_uri)
        ),
    );
    assert!(ren_std.get("error").is_some(), "renaming std symbol must fail: {ren_std:?}");

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_symbols_completion_and_signature_help() {
    let dir = test_dir("sym_comp_sig");
    let file = dir.join("main.ks");
    let src = "\
type Point {
    pub x: i64,
    pub y: i64,
}

impl Point {
    pub fn sum(self) -> i64 {
        self.x + self.y
    }
}

fn add(left: i64, right: i64) -> i64 {
    left + right
}

fn main() {
    let p = Point(x: 3, y: 4)
    let _ = p.sum()
    let _ = add(1, 2)
}
";
    std::fs::write(&file, src).unwrap();
    let uri = path_to_file_uri(&file);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, src);
    let _ = c.wait_diag_for(&uri);

    // 1. Document symbols: Point (with children x, y), impl Point (sum), add, main.
    let dsym = c.request(
        "textDocument/documentSymbol",
        &format!("{{\"textDocument\":{{\"uri\":{}}}}}", json_escape(&uri)),
    );
    let syms = dsym.get("result").and_then(|v| v.as_arr()).expect("documentSymbol array");
    let point_sym = syms
        .iter()
        .find(|s| s.get("name").and_then(|v| v.as_str()) == Some("Point"))
        .expect("Point symbol");
    let children = point_sym.get("children").and_then(|v| v.as_arr()).expect("Point children");
    assert_eq!(children.len(), 2, "Point should have 2 field children: {children:?}");

    // 2. Workspace symbol query "sum" finds `sum`.
    let wsym = c.request("workspace/symbol", "{\"query\":\"sum\"}");
    let warr = wsym.get("result").and_then(|v| v.as_arr()).expect("workspace/symbol array");
    assert!(
        warr.iter().any(|s| s.get("name").and_then(|v| v.as_str()) == Some("sum")),
        "workspace/symbol should find `sum`, got {warr:?}"
    );

    // 3. Completion on unfinished `p.` returns fields `x`, `y` and method `sum` with signature!
    let unfinished_dot = "\
type Point {
    pub x: i64,
    pub y: i64,
}

impl Point {
    pub fn sum(self) -> i64 {
        self.x + self.y
    }
}

fn add(left: i64, right: i64) -> i64 {
    left + right
}

fn main() {
    let p = Point(x: 3, y: 4)
    let _ = p.
}
";
    c.did_change_full(&uri, 2, unfinished_dot);
    let _ = c.wait_diag_for(&uri);
    let comp = c.request(
        "textDocument/completion",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":17,\"character\":14}}}}",
            json_escape(&uri)
        ),
    );
    let items = comp.get("result").and_then(|v| v.as_arr()).expect("completion array");
    let labels: Vec<&str> = items
        .iter()
        .filter_map(|it| it.get("label").and_then(|v| v.as_str()))
        .collect();
    assert!(
        labels.contains(&"x") && labels.contains(&"y") && labels.contains(&"sum"),
        "expected x, y, sum completions after `p.`, got {labels:?}"
    );

    // 4. Signature help on unfinished `add(1, ` returns `add` signature with activeParameter == 1!
    let unfinished_call = "\
type Point {
    pub x: i64,
    pub y: i64,
}

fn add(left: i64, right: i64) -> i64 {
    left + right
}

fn main() {
    let _ = add(1, 
}
";
    c.did_change_full(&uri, 3, unfinished_call);
    let _ = c.wait_diag_for(&uri);
    let sig = c.request(
        "textDocument/signatureHelp",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":10,\"character\":19}}}}",
            json_escape(&uri)
        ),
    );
    let sig_res = sig.get("result").expect("signatureHelp result");
    assert_eq!(
        sig_res.get("activeParameter").and_then(|v| v.as_num()),
        Some(1),
        "expected activeParameter 1 after comma, got {sig_res:?}"
    );
    let sig_label = sig_res
        .get("signatures")
        .and_then(|v| v.as_arr())
        .and_then(|a| a.first())
        .and_then(|s| s.get("label"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        sig_label.contains("fn add(left: i64, right: i64) -> i64"),
        "unexpected signature label: {sig_label:?}"
    );

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_korean_emoji_utf16_and_utf8_positions() {
    // Also test path with spaces and Korean characters!
    let dir = test_dir("한글 path");
    let file = dir.join("한글 파일.ks");
    // Line 1: `    let msg = "안녕😀"; let val = 42` -> no semicolons in KS, put comment + ident on same line:
    // Actually: `    let s = "안녕😀" + target` -> `target` after Korean (2 UTF-16, 6 UTF-8) + emoji (2 UTF-16, 4 UTF-8)!
    let src = "\
fn greet(target: Str) -> String {
    f\"안녕😀 {target}\".to_string()
}

fn main() {
    let _ = greet(\"world\")
}
";
    std::fs::write(&file, src).unwrap();
    let uri = path_to_file_uri(&file);

    // Line 1 is: `    f"안녕😀 {target}".to_string()`
    // Bytes before `target`:
    //   `    f"` = 6 bytes, 6 UTF-16
    //   `안녕`   = 6 bytes, 2 UTF-16
    //   `😀`     = 4 bytes, 2 UTF-16 (surrogate pair!)
    //   ` {`     = 2 bytes, 2 UTF-16
    // Total before `target`: 12 UTF-16 code units, 18 UTF-8 bytes!

    // UTF-16 mode (default):
    let mut c16 = LspClient::start();
    c16.initialize(false);
    c16.did_open(&uri, src);
    let _ = c16.wait_diag_for(&uri);
    let hov16 = c16.request(
        "textDocument/hover",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":1,\"character\":13}}}}",
            json_escape(&uri)
        ),
    );
    let h16 = hov16
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|ct| ct.get("value"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        h16.contains("target") && h16.contains("Str"),
        "UTF-16 hover after Korean+emoji failed, got: {hov16:?}"
    );
    c16.shutdown_and_exit();

    // UTF-8 mode:
    let mut c8 = LspClient::start();
    let init8 = c8.initialize(true);
    assert_eq!(
        init8
            .get("result")
            .and_then(|r| r.get("capabilities"))
            .and_then(|c| c.get("positionEncoding"))
            .and_then(|v| v.as_str()),
        Some("utf-8")
    );
    c8.did_open(&uri, src);
    let _ = c8.wait_diag_for(&uri);
    let hov8 = c8.request(
        "textDocument/hover",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":1,\"character\":19}}}}",
            json_escape(&uri)
        ),
    );
    let h8 = hov8
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|ct| ct.get("value"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        h8.contains("target") && h8.contains("Str"),
        "UTF-8 hover after Korean+emoji failed, got: {hov8:?}"
    );
    c8.shutdown_and_exit();

    let _ = std::fs::remove_dir_all(&dir);
}

fn process_rss_kb(pid: u32) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:") {
                let num = rest.split_whitespace().next()?;
                return num.parse::<u64>().ok();
            }
        }
        None
    }
    #[cfg(windows)]
    {
        let out = Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout);
        let last = s.trim().rsplit(',').next()?.trim().trim_matches('"');
        let digits: String = last.chars().filter(|c| c.is_ascii_digit()).collect();
        digits.parse::<u64>().ok()
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = pid;
        None
    }
}

#[test]
fn lsp_500_quick_edits_merge_and_memory() {
    let dir = test_dir("burst_500");
    let file = dir.join("main.ks");
    let initial = "fn main() {\n    let v0: i64 = 0\n    assert(v0 == 0)\n}\n";
    std::fs::write(&file, initial).unwrap();
    let uri = path_to_file_uri(&file);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, initial);
    let _ = c.wait_diag_for(&uri);

    let pid = c.child.id();
    let mem_before = process_rss_kb(pid);

    // Send 500 rapid edits without waiting in between.
    for i in 1..=500i64 {
        let text = format!("fn main() {{\n    let v{i}: i64 = {i}\n    assert(v{i} == {i})\n}}\n");
        c.did_change_full(&uri, i + 1, &text);
    }

    // Request hover on `v500` (line 1, col 9) — analysis MUST reflect edit #500!
    let hov = c.request(
        "textDocument/hover",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":1,\"character\":9}}}}",
            json_escape(&uri)
        ),
    );
    let hv = hov
        .get("result")
        .and_then(|r| r.get("contents"))
        .and_then(|ct| ct.get("value"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        hv.contains("v500") && hv.contains("i64"),
        "expected hover for newest edit v500 after 500 quick edits, got: {hov:?}"
    );

    let mem_after = process_rss_kb(pid);
    if let (Some(b), Some(a)) = (mem_before, mem_after) {
        assert!(
            a < b.saturating_add(256 * 1024),
            "memory grew too much over 500 quick edits: before={b} KB, after={a} KB"
        );
    }

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}
