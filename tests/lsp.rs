use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn pado_bin() -> &'static str {
    env!("CARGO_BIN_EXE_pado")
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_lsp_test_{name}_{}", std::process::id()));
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
        let mut child = Command::new(pado_bin())
            .args(["lsp"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn pado lsp");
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
            assert!(n > 0, "unexpected EOF from pado lsp");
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
                "{{\"textDocument\":{{\"uri\":{},\"languageId\":\"pado\",\"version\":1,\"text\":{}}}}}",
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
        let status = self.child.wait().expect("wait pado lsp exit");
        assert!(status.success(), "pado lsp exit status: {status}");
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
    let unk = c.request("pado/noSuchMethod", "{}");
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
    let file = dir.join("main.pa");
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
    std::fs::write(dir.join("pado.toml"), "[package]\nname = \"navpkg\"\n").unwrap();

    let util_path = dir.join("src/util.pa");
    let util_src = "\
/// Adds two integers.
pub fn helper(a: i64, b: i64) -> i64 {
    a + b
}

pub fn other_fn(x: i64) -> i64 {
    x * 2
}
";
    let main_path = dir.join("src/main.pa");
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

    // 2. Definition of `helper` jumps to `src/util.pa` line 1.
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
        std_uri.to_ascii_lowercase().contains("std") && std_uri.ends_with(".pa"),
        "expected definition into std cache .pa file, got: {std_def:?}"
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

    // 4. References to `helper` find declaration in util.pa + use/call in main.pa.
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

    // 5. Valid rename `helper` -> `compute_sum` edits BOTH main.pa and util.pa.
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
    assert!(changes.len() >= 2, "expected edits in both main.pa and util.pa, got {changes:?}");

    // 6. Rename to reserved word `fn` must be refused.
    let ren_kw = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":5,\"character\":6}},\"newName\":\"fn\"}}",
            json_escape(&main_uri)
        ),
    );
    assert!(ren_kw.get("error").is_some(), "renaming to keyword must fail: {ren_kw:?}");

    // 7. Rename to conflicting name `other_fn` (already defined in util.pa) must be refused!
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
    let file = dir.join("main.pa");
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
    let file = dir.join("한글 파일.pa");
    // Line 1: `    let msg = "안녕😀"; let val = 42` -> no semicolons in Pado, put comment + ident on same line:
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
    let file = dir.join("main.pa");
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

/// Find (line, utf16_col) of the `nth` (0-based) occurrence of `needle` in `text`.
fn find_pos(text: &str, needle: &str, nth: usize) -> (i64, i64) {
    let mut start = 0usize;
    let mut found = None;
    for _ in 0..=nth {
        let idx = text[start..]
            .find(needle)
            .unwrap_or_else(|| panic!("could not find occurrence #{nth} of `{needle}` in:\n{text}"));
        found = Some(start + idx);
        start += idx + needle.len();
    }
    let byte_off = found.unwrap();
    let prefix = &text[..byte_off];
    let line = prefix.bytes().filter(|&b| b == b'\n').count() as i64;
    let line_start = prefix.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let col = text[line_start..byte_off].encode_utf16().count() as i64;
    (line, col)
}

fn uri_to_path(uri: &str) -> PathBuf {
    let s = uri.strip_prefix("file:///").or_else(|| uri.strip_prefix("file://")).unwrap_or(uri);
    let mut out = String::new();
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(hex as char);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    #[cfg(not(windows))]
    let out = if !out.starts_with('/') { format!("/{out}") } else { out };
    PathBuf::from(out)
}

fn line_col_to_byte(text: &str, line: usize, utf16_col: usize) -> usize {
    let mut cur_line = 0usize;
    let mut line_start = 0usize;
    for (idx, b) in text.bytes().enumerate() {
        if cur_line == line {
            break;
        }
        if b == b'\n' {
            cur_line += 1;
            line_start = idx + 1;
        }
    }
    let mut u16_acc = 0usize;
    for (rel, ch) in text[line_start..].char_indices() {
        if u16_acc >= utf16_col || ch == '\n' {
            return line_start + rel;
        }
        u16_acc += ch.len_utf16();
    }
    text.len()
}

fn apply_text_edits(orig: &str, edits: &[JVal]) -> String {
    let mut spans: Vec<(usize, usize, String)> = edits
        .iter()
        .map(|ed| {
            let r = ed.get("range").unwrap();
            let s = r.get("start").unwrap();
            let e = r.get("end").unwrap();
            let sb = line_col_to_byte(
                orig,
                s.get("line").unwrap().as_num().unwrap() as usize,
                s.get("character").unwrap().as_num().unwrap() as usize,
            );
            let eb = line_col_to_byte(
                orig,
                e.get("line").unwrap().as_num().unwrap() as usize,
                e.get("character").unwrap().as_num().unwrap() as usize,
            );
            let nt = ed.get("newText").unwrap().as_str().unwrap().to_string();
            (sb, eb, nt)
        })
        .collect();
    spans.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = orig.to_string();
    for (sb, eb, nt) in spans {
        out.replace_range(sb..eb, &nt);
    }
    out
}

fn apply_workspace_edit_to_disk(res: &JVal) {
    let edit = res.get("result").expect("WorkspaceEdit result");
    if let Some(changes) = edit.get("changes").and_then(|v| v.as_obj()) {
        for (uri, edits_val) in changes {
            let p = uri_to_path(uri);
            let orig = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
            let updated = apply_text_edits(&orig, edits_val.as_arr().unwrap());
            std::fs::write(&p, updated).unwrap();
        }
    }
    if let Some(doc_changes) = edit.get("documentChanges").and_then(|v| v.as_arr()) {
        for dc in doc_changes {
            if dc.get("kind").and_then(|v| v.as_str()) == Some("rename") {
                let old_p = uri_to_path(dc.get("oldUri").unwrap().as_str().unwrap());
                let new_p = uri_to_path(dc.get("newUri").unwrap().as_str().unwrap());
                std::fs::rename(&old_p, &new_p).unwrap();
            } else if let Some(td) = dc.get("textDocument") {
                let p = uri_to_path(td.get("uri").unwrap().as_str().unwrap());
                let orig = std::fs::read_to_string(&p).unwrap();
                let updated = apply_text_edits(&orig, dc.get("edits").unwrap().as_arr().unwrap());
                std::fs::write(&p, updated).unwrap();
            }
        }
    }
}

fn assert_pado_check_ok(dir: &Path) {
    let out = Command::new(pado_bin())
        .args(["check"])
        .current_dir(dir)
        .output()
        .expect("run pado check");
    assert!(
        out.status.success(),
        "pado check failed in {}:\n{}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn lsp_a1_shadowed_local_and_error_refuses_rename() {
    let dir = test_dir("a1_shadow_err");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("pado.toml"), "[package]\nname = \"shpkg\"\n").unwrap();
    let main_path = dir.join("src/main.pa");
    let src = "\
fn use_it(v: i64) -> i64 {
    v + 1
}

fn main() {
    let x = 1
    if x == 1 {
        let x = 2
        let _ = use_it(x)
    }
    let _ = use_it(x)
}
";
    std::fs::write(&main_path, src).unwrap();
    let uri = path_to_file_uri(&main_path);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, src);
    let _ = c.wait_diag_for(&uri);

    // Cursor on inner `let x = 2` (line 7, col 12) must rename ONLY inner `x`, NOT outer `x`!
    let (line, col) = find_pos(src, "let x = 2", 0);
    let ren = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}},\"newName\":\"inner_x\"}}",
            json_escape(&uri),
            col + 4
        ),
    );
    assert!(ren.get("error").is_none(), "inner x rename failed: {ren:?}");
    apply_workspace_edit_to_disk(&ren);
    let updated = std::fs::read_to_string(&main_path).unwrap();
    assert!(updated.contains("let x = 1\n    if x == 1 {\n        let inner_x = 2\n        let _ = use_it(inner_x)\n    }\n    let _ = use_it(x)"), "shadowed rename edited wrong binding:\n{updated}");
    assert_pado_check_ok(&dir);

    // With an error in one function, rename must be REFUSED instead of silently dropping uses.
    let broken = "\
fn helper(v: i64) -> i64 {
    v + 1
}

fn broken() -> i64 {
    let bad: i64 = \"oops\"
    helper(bad)
}

fn main() {
    let _ = helper(1)
}
";
    c.did_change_full(&uri, 2, broken);
    let _ = c.wait_diag_for(&uri);
    let (hline, hcol) = find_pos(broken, "helper(1)", 0);
    let ren_broken = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{hline},\"character\":{hcol}}},\"newName\":\"helper2\"}}",
            json_escape(&uri)
        ),
    );
    assert!(
        ren_broken.get("error").is_some(),
        "rename must be refused when package has check errors, got: {ren_broken:?}"
    );

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_a1_multimodule_rename_every_kind_and_pado_check() {
    let dir = test_dir("a1_all_kinds");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("pado.toml"), "[package]\nname = \"allkinds\"\n").unwrap();

    let tools_path = dir.join("src/tools.pa");
    let tools_src = "\
pub comptime let LIMIT: i64 = 10

@derive(Copy, Clone, Eq)
pub enum Color {
    Red,
    Blue,
}

@derive(Copy, Clone)
pub type P {
    pub x: i64,
}

impl P {
    pub fn new(x: i64) -> P {
        P(x: x)
    }

    pub fn add(self, d: i64) -> P {
        P(x: self.x + d)
    }
}

pub fn grow(v: i64) -> i64 {
    v + LIMIT
}
";
    let main_path = dir.join("src/main.pa");
    let main_src = "\
use tools
use tools.Color
use tools.LIMIT
use tools.P

fn id[T](move v: T) -> T {
    v
}

fn main() {
    let p = P.new(1).add(2).add(3)
    let c = Color.Red
    let _ = match c {
        Color.Red => LIMIT,
        Color.Blue => 0,
    }
    let msg = f\"{tools.grow(p.x)} {id[i64](p.x)}\".to_string()
    assert(!msg.is_empty())
    let xs = [1i64, 2i64]
    var total = 0i64
    for item in xs[..] {
        total += item
    }
    let pairs = [(1i64, 2i64)]
    for (k, v) in pairs[..] {
        total += k + v
    }
    let f = fn(acc: i64) -> i64 => acc + 1
    assert(f(total) > 0)
}
";
    std::fs::write(&tools_path, tools_src).unwrap();
    std::fs::write(&main_path, main_src).unwrap();
    assert_pado_check_ok(&dir);

    let main_uri = path_to_file_uri(&main_path);
    let tools_uri = path_to_file_uri(&tools_path);

    let mut c = LspClient::start();
    // Initialize WITH resourceOperations: ["rename"] for module rename.
    let init = c.request(
        "initialize",
        "{\"processId\":null,\"rootUri\":null,\"capabilities\":{\"workspace\":{\"workspaceEdit\":{\"resourceOperations\":[\"rename\"]}}}}",
    );
    assert!(init.get("error").is_none());
    c.notify("initialized", "{}");
    c.did_open(&main_uri, main_src);
    c.did_open(&tools_uri, tools_src);
    let _ = c.wait_diag_for(&main_uri);

    let mut ver = 1i64;
    let renames: Vec<(&str, usize, usize, &str)> = vec![
        ("P.new", 0, 0, "Pt"),
        ("Color.Red", 0, 0, "Hue"),
        ("LIMIT", 1, 0, "MAX_VAL"),
        (".add(2)", 0, 1, "bump"),
        ("id[i64]", 0, 0, "ident"),
        ("p.x", 0, 2, "val"),
        ("item", 0, 0, "elem"),
        ("(k, v)", 0, 1, "key"),
        ("acc: i64", 0, 0, "num"),
        ("tools.grow", 0, 6, "scale"),
    ];

    for (needle, nth, offset, new_name) in renames {
        let cur_main = std::fs::read_to_string(&main_path).unwrap();
        let (line, col) = find_pos(&cur_main, needle, nth);
        let ren = c.request(
            "textDocument/rename",
            &format!(
                "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}},\"newName\":{}}}",
                json_escape(&main_uri),
                col + offset as i64,
                json_escape(new_name)
            ),
        );
        assert!(
            ren.get("error").is_none(),
            "rename `{needle}` -> `{new_name}` failed: {ren:?}"
        );
        apply_workspace_edit_to_disk(&ren);
        assert_pado_check_ok(&dir);

        // Sync both files into LSP before next rename.
        ver += 1;
        let nm = std::fs::read_to_string(&main_path).unwrap();
        let nt = std::fs::read_to_string(&tools_path).unwrap();
        c.did_change_full(&main_uri, ver, &nm);
        c.did_change_full(&tools_uri, ver, &nt);
        let _ = c.wait_diag_for(&main_uri);
    }

    // Module rename (`tools` -> `helpers`): must return documentChanges with `"rename"` op AND pass `pado check`!
    let cur_main = std::fs::read_to_string(&main_path).unwrap();
    let (mline, mcol) = find_pos(&cur_main, "tools.scale", 0);
    let mod_ren = c.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{mline},\"character\":{mcol}}},\"newName\":\"helpers\"}}",
            json_escape(&main_uri)
        ),
    );
    assert!(mod_ren.get("error").is_none(), "module rename failed: {mod_ren:?}");
    let dcs = mod_ren
        .get("result")
        .and_then(|r| r.get("documentChanges"))
        .and_then(|v| v.as_arr())
        .expect("module rename must emit documentChanges");
    assert!(
        dcs.iter().any(|d| d.get("kind").and_then(|v| v.as_str()) == Some("rename")),
        "module rename must include file rename op: {dcs:?}"
    );
    apply_workspace_edit_to_disk(&mod_ren);
    assert!(dir.join("src/helpers.pa").exists(), "helpers.pa should exist after module rename");
    assert_pado_check_ok(&dir);
    c.shutdown_and_exit();

    // Without `resourceOperations: ["rename"]`, module rename must be refused clearly.
    let mut c2 = LspClient::start();
    c2.initialize(false);
    let helpers_main = std::fs::read_to_string(&main_path).unwrap();
    c2.did_open(&main_uri, &helpers_main);
    let _ = c2.wait_diag_for(&main_uri);
    let (hline, hcol) = find_pos(&helpers_main, "helpers.scale", 0);
    let refused = c2.request(
        "textDocument/rename",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{hline},\"character\":{hcol}}},\"newName\":\"mod2\"}}",
            json_escape(&main_uri)
        ),
    );
    assert!(
        refused.get("error").is_some(),
        "module rename without client file-rename capability must be refused: {refused:?}"
    );
    c2.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_a2_unresolved_use_no_crash_and_completion() {
    let dir = test_dir("a2_bad_use");
    let file = dir.join("main.pa");
    let src = "\
use foo.bar

type Point {
    pub x: i64,
    pub y: i64,
}

fn main() {
    let p = Point(x: 1, y: 2)
    let _ = p.
}
";
    std::fs::write(&file, src).unwrap();
    let uri = path_to_file_uri(&file);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, src);
    let _ = c.wait_diag_for(&uri);

    let (line, col) = find_pos(src, "p.", 0);
    let comp = c.request(
        "textDocument/completion",
        &format!(
            "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}}}}",
            json_escape(&uri),
            col + 2
        ),
    );
    assert!(comp.get("error").is_none(), "completion crashed/errored on bad use: {comp:?}");
    let labels: Vec<&str> = comp
        .get("result")
        .and_then(|v| v.as_arr())
        .unwrap_or(&[])
        .iter()
        .filter_map(|it| it.get("label").and_then(|v| v.as_str()))
        .collect();
    assert!(
        labels.contains(&"x") && labels.contains(&"y"),
        "expected x, y even with unresolved `use foo.bar`, got: {labels:?}"
    );

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_a3_completion_traits_bounds_derives_numbers_types_ctors_unclosed_and_same_name() {
    let dir = test_dir("a3_comp");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("pado.toml"), "[package]\nname = \"compkg\"\n").unwrap();

    let mod_a = "\
pub type Dup {
    pub a: i64,
}
impl Dup {
    pub fn only_a(self) -> i64 { self.a }
}
";
    let mod_b = "\
pub type Dup {
    pub b: i64,
}
impl Dup {
    pub fn only_b(self) -> i64 { self.b }
}
";
    std::fs::write(dir.join("src/mod_a.pa"), mod_a).unwrap();
    std::fs::write(dir.join("src/mod_b.pa"), mod_b).unwrap();

    let main_path = dir.join("src/main.pa");
    let base_header = "\
use mod_a
use mod_b

trait Area {
    fn area(self) -> i64
}

@derive(Clone)
type Boxed {
    pub w: i64,
}

impl Area for Boxed {
    fn area(self) -> i64 { self.w * self.w }
}

fn check_bound[T: Area](v: T) -> i64 {
    v.area()
}
";
    let main_init = format!("{base_header}\nfn main() {{\n    let _ = 1\n}}\n");
    std::fs::write(&main_path, &main_init).unwrap();
    let uri = path_to_file_uri(&main_path);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, &main_init);
    let _ = c.wait_diag_for(&uri);

    let mut ver = 1i64;
    let mut query_comp = |body: &str, marker: &str, extra_col: i64| -> Vec<String> {
        ver += 1;
        let full = format!("{base_header}\n{body}");
        c.did_change_full(&uri, ver, &full);
        let _ = c.wait_diag_for(&uri);
        let (line, col) = find_pos(&full, marker, 0);
        let res = c.request(
            "textDocument/completion",
            &format!(
                "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}}}}",
                json_escape(&uri),
                col + extra_col
            ),
        );
        res.get("result")
            .and_then(|v| v.as_arr())
            .unwrap_or(&[])
            .iter()
            .filter_map(|it| it.get("label").and_then(|v| v.as_str()).map(|s| s.to_string()))
            .collect()
    };

    // 1. `io.` on BlockingIo (trait methods)
    let io_labels = query_comp("fn main() {\n    let io = BlockingIo.new()\n    io.\n}\n", "io.", 3);
    assert!(io_labels.iter().any(|s| s == "println"), "expected println on BlockingIo, got: {io_labels:?}");

    // 2. `v.` on generic `T: Area`
    let bound_labels = query_comp("fn f[T: Area](v: T) {\n    let _ = v.\n}\n", "let _ = v.", 10);
    assert!(bound_labels.iter().any(|s| s == "area"), "expected area on T: Area, got: {bound_labels:?}");

    // 3. Derived `clone` on `@derive(Clone) type Boxed`
    let drv_labels = query_comp("fn main() {\n    let b = Boxed(w: 3)\n    let _ = b.\n}\n", "b.", 2);
    assert!(drv_labels.iter().any(|s| s == "clone") && drv_labels.iter().any(|s| s == "area"), "expected clone & area on Boxed, got: {drv_labels:?}");

    // 4. Number methods `1.to`
    let num_labels = query_comp("fn main() {\n    let _ = 1.to\n}\n", "1.to", 4);
    assert!(
        num_labels.iter().any(|s| s == "to_f64") && num_labels.iter().any(|s| s == "to_i128"),
        "expected to_f64 and to_i128 on 1.to, got: {num_labels:?}"
    );

    // 5. Type completion after `let t: `
    let ty_labels = query_comp("fn main() {\n    let t: \n}\n", "let t: ", 7);
    assert!(ty_labels.iter().any(|s| s == "Boxed") && ty_labels.iter().any(|s| s == "i64"), "expected Boxed & i64 after `let t: `, got: {ty_labels:?}");

    // 6. Struct constructor field names `Boxed(`
    let ctor_labels = query_comp("fn main() {\n    let _ = Boxed(\n}\n", "Boxed(", 6);
    assert!(ctor_labels.iter().any(|s| s == "w"), "expected field `w` in `Boxed(`, got: {ctor_labels:?}");

    // 7. Unclosed `match b.`, `io.println(b.`, `if b.`
    let match_labels = query_comp("fn main() {\n    let b = Boxed(w: 3)\n    match b.\n}\n", "match b.", 8);
    assert!(match_labels.iter().any(|s| s == "w"), "expected `w` in `match b.`, got: {match_labels:?}");

    let call_labels = query_comp("fn main() {\n    let io = BlockingIo.new()\n    let b = Boxed(w: 3)\n    io.println(b.\n}\n", "io.println(b.", 13);
    assert!(call_labels.iter().any(|s| s == "w"), "expected `w` in `io.println(b.`, got: {call_labels:?}");

    let if_labels = query_comp("fn main() {\n    let b = Boxed(w: 3)\n    if b.\n}\n", "if b.", 5);
    assert!(if_labels.iter().any(|s| s == "w"), "expected `w` in `if b.`, got: {if_labels:?}");

    // 8. Same-named types in two modules do not mix up methods
    let dup_labels = query_comp("fn main() {\n    let x = mod_a.Dup(a: 1)\n    let _ = x.\n}\n", "x.", 2);
    assert!(
        dup_labels.iter().any(|s| s == "only_a") && !dup_labels.iter().any(|s| s == "only_b"),
        "mod_a.Dup must have only_a and NOT only_b, got: {dup_labels:?}"
    );

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_a4_signature_help_strings_nested_if_and_clean_labels() {
    let dir = test_dir("a4_sig");
    let file = dir.join("main.pa");
    let base = "\
type P {
    pub x: i64,
}

impl P {
    pub fn make(a: i64, b: Str, c: i64) -> P {
        let _ = b
        P(x: a + c)
    }

    pub fn add(self, d: i64, e: i64) -> i64 {
        self.x + d + e
    }
}
";
    let init_src = format!("{base}\nfn main() {{\n    let _ = 1\n}}\n");
    std::fs::write(&file, &init_src).unwrap();
    let uri = path_to_file_uri(&file);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, &init_src);
    let _ = c.wait_diag_for(&uri);

    let mut ver = 1i64;
    let mut query_sig = |body: &str, marker: &str, extra_col: i64| -> JVal {
        ver += 1;
        let full = format!("{base}\n{body}");
        c.did_change_full(&uri, ver, &full);
        let _ = c.wait_diag_for(&uri);
        let (line, col) = find_pos(&full, marker, 0);
        c.request(
            "textDocument/signatureHelp",
            &format!(
                "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}}}}",
                json_escape(&uri),
                col + extra_col
            ),
        )
    };

    // 1. Comma and `(` inside string literal ignored: `P.make(1, "a, b(", ` -> activeParameter == 2
    let s1 = query_sig("fn main() {\n    let _ = P.make(1, \"a, b(\", \n}\n", "\"a, b(\", ", 9);
    let r1 = s1.get("result").expect("sig1 result");
    assert_eq!(r1.get("activeParameter").and_then(|v| v.as_num()), Some(2), "string comma/paren must be ignored: {s1:?}");

    // 2. Nested inner call: `p.add(p.add(1, ), 3)` -> activeParameter == 1 on inner `add`
    let s2 = query_sig("fn main() {\n    let p = P(x: 1)\n    let _ = p.add(p.add(1, ), 3)\n}\n", "p.add(1, ", 9);
    let r2 = s2.get("result").expect("sig2 result");
    assert_eq!(r2.get("activeParameter").and_then(|v| v.as_num()), Some(1), "inner nested call sig help failed: {s2:?}");

    // 3. Call inside `if` condition: `if p.add(1, ) > 2 { }` -> activeParameter == 1
    let s3 = query_sig("fn main() {\n    let p = P(x: 1)\n    if p.add(1, ) > 2 { }\n}\n", "p.add(1, ", 9);
    let r3 = s3.get("result").expect("sig3 result");
    assert_eq!(r3.get("activeParameter").and_then(|v| v.as_num()), Some(1), "if-condition call sig help failed: {s3:?}");

    // 4. Std method `replaced(from: Str, to: Str)` has clean parameter labels (no `from: from: Str`)
    let s4 = query_sig("fn main() {\n    let s = \"abc\".to_string()\n    let _ = s.replaced(\"a\", \n}\n", "replaced(\"a\", ", 14);
    let r4 = s4.get("result").expect("sig4 result");
    let label4 = r4
        .get("signatures")
        .and_then(|v| v.as_arr())
        .and_then(|a| a.first())
        .and_then(|s| s.get("label"))
        .and_then(|v| v.as_str())
        .unwrap_or("");
    assert!(
        label4.contains("from: Str") && !label4.contains("from: from:"),
        "duplicate parameter label detected: {label4:?}"
    );

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_a6_compiler_file_opened_alone_finds_root() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let target = manifest_dir.join("compiler/lsp/lsp_pos.pa");
    let src = std::fs::read_to_string(&target).unwrap();
    let uri = path_to_file_uri(&target);

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, &src);
    let diags = c.wait_diag_for(&uri);
    let missing_mod = diags.iter().any(|d| {
        d.get("message")
            .and_then(|v| v.as_str())
            .map(|m| m.contains("cannot find module"))
            .unwrap_or(false)
    });
    assert!(
        !missing_mod,
        "opening compiler/lsp/lsp_pos.pa alone must find compiler/pado.pa root with zero missing-module errors, got: {diags:?}"
    );
    c.shutdown_and_exit();
}

fn start_lsp_with_threads(threads: Option<&str>) -> LspClient {
    let mut cmd = Command::new(pado_bin());
    cmd.args(["lsp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(t) = threads {
        cmd.env("PADO_THREADS", t);
    } else {
        cmd.env_remove("PADO_THREADS");
    }
    let mut child = cmd.spawn().expect("spawn pado lsp");
    let stdin = child.stdin.take().unwrap();
    let stdout = BufReader::new(child.stdout.take().unwrap());
    LspClient {
        child,
        stdin,
        stdout,
        next_id: 1,
        diags: Vec::new(),
    }
}

#[test]
fn lsp_p1_parallel_260_fns_matches_single_thread() {
    // Point 1: >256 functions triggers parallel_check.pa; references and rename of a local,
    // field, method, and function must give the exact same result with PADO_THREADS=1 vs default.
    let dir = test_dir("p1_parallel");
    let file = dir.join("main.pa");
    let mut src = String::from(
        "type Counter {\n    pub val: i64,\n}\n\nimpl Counter {\n    pub fn bump(self, d: i64) -> i64 {\n        self.val + d\n    }\n}\n\nfn target_fn(v: i64) -> i64 {\n    let local_x = v + 1\n    local_x * 2\n}\n\n",
    );
    for i in 0..270 {
        src.push_str(&format!(
            "fn worker_{i}(c: Counter) -> i64 {{\n    let local_a = c.val + c.bump(1)\n    target_fn(local_a)\n}}\n\n"
        ));
    }
    src.push_str("fn main() {\n    let c = Counter(val: 1)\n    let _ = worker_0(c)\n    let _ = worker_269(c)\n}\n");
    std::fs::write(&file, &src).unwrap();
    let uri = path_to_file_uri(&file);

    let queries: Vec<(&str, usize, i64, &str)> = vec![
        ("let local_x = v + 1", 0, 4, "local_y"),
        ("c.val + c.bump(1)", 269, 2, "amount"),
        ("c.bump(1)", 269, 2, "step"),
        ("target_fn(local_a)", 269, 0, "calc_fn"),
    ];

    let run_once = |threads: Option<&str>| -> Vec<(Vec<(i64, i64)>, usize)> {
        let mut c = start_lsp_with_threads(threads);
        c.initialize(false);
        c.did_open(&uri, &src);
        let _ = c.wait_diag_for(&uri);
        let mut results = Vec::new();
        for (needle, nth, off, new_name) in &queries {
            let (line, col) = find_pos(&src, needle, *nth);
            let refs = c.request(
                "textDocument/references",
                &format!(
                    "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}},\"context\":{{\"includeDeclaration\":true}}}}",
                    json_escape(&uri),
                    col + off
                ),
            );
            let mut rpos: Vec<(i64, i64)> = refs
                .get("result")
                .and_then(|v| v.as_arr())
                .unwrap_or(&[])
                .iter()
                .map(|loc| {
                    let st = loc.get("range").unwrap().get("start").unwrap();
                    (
                        st.get("line").unwrap().as_num().unwrap(),
                        st.get("character").unwrap().as_num().unwrap(),
                    )
                })
                .collect();
            rpos.sort();

            let ren = c.request(
                "textDocument/rename",
                &format!(
                    "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}},\"newName\":{}}}",
                    json_escape(&uri),
                    col + off,
                    json_escape(new_name)
                ),
            );
            assert!(
                ren.get("error").is_none(),
                "rename `{needle}` failed (threads={threads:?}): {ren:?}"
            );
            let edit_count: usize = ren
                .get("result")
                .and_then(|r| r.get("changes"))
                .and_then(|ch| ch.as_obj())
                .map(|entries| {
                    entries
                        .iter()
                        .map(|(_, eds)| eds.as_arr().map(|a| a.len()).unwrap_or(0))
                        .sum()
                })
                .unwrap_or(0);
            results.push((rpos, edit_count));
        }
        c.shutdown_and_exit();
        results
    };

    let single = run_once(Some("1"));
    let multi = run_once(None);
    assert_eq!(
        multi, single,
        "parallel LSP refs/rename must match PADO_THREADS=1 exactly"
    );
    // Sanity: local has 2 occurrences, field/method/fn each have >270 occurrences!
    assert_eq!(multi[0].0.len(), 2, "local_x should have 2 occurrences");
    assert!(multi[1].0.len() >= 272, "field val should have >=272 occurrences");
    assert!(multi[2].0.len() >= 271, "method bump should have >=271 occurrences");
    assert!(multi[3].0.len() >= 271, "fn target_fn should have >=271 occurrences");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn lsp_p2_completion_table_a_through_i() {
    let dir = test_dir("p2_comp_table");
    let file = dir.join("main.pa");
    std::fs::write(&file, "fn main() {}\n").unwrap();
    let uri = path_to_file_uri(&file);

    let cases: &[(&str, &str, &str, i64, &str)] = &[
        ("a1_for_oneline", "type P { pub x: i64 }\nfn main() {\n    let xs = [P(x: 1)]\n    for x in xs[..] { x. }\n}\n", "x. }", 2, "x"),
        ("a2_if_oneline", "type P { pub x: i64 }\nfn main() {\n    let p = P(x: 1)\n    if true { p. }\n}\n", "p. }", 2, "x"),
        ("b_fstring", "type P { pub x: i64 }\nfn main() {\n    let p = P(x: 1)\n    let _ = f\"{p.}\".to_string()\n}\n", "{p.}", 3, "x"),
        ("c_match_lbrace", "type P { pub x: i64 }\nfn main() {\n    let p = P(x: 1)\n    match p. {\n}\n", "match p. {", 8, "x"),
        ("d_unknown_fn_arg", "type P { pub x: i64 }\nfn main() {\n    let p = P(x: 1)\n    let q = foo(p.)\n}\n", "foo(p.)", 6, "x"),
        ("e1_type_enum", "enum Color { Red, Blue }\nfn main() {\n    let t: \n}\n", "let t: ", 7, "Color"),
        ("e2_type_enum_prefix", "enum Color { Red, Blue }\nfn main() {\n    let t: Co\n}\n", "let t: Co", 9, "Color"),
        ("f_num_1_to", "fn main() {\n    let _ = 1.to\n}\n", "1.to", 4, "to_f64"),
        ("g1_ctor_open", "type P { pub a: i64, pub b: i64 }\nfn main() {\n    let _ = P(\n}\n", "P(", 2, "a"),
        ("g2_ctor_second", "type P { pub a: i64, pub b: i64 }\nfn main() {\n    let _ = P(a: 1, \n}\n", "P(a: 1, ", 8, "b"),
        ("h_eof_unclosed", "type P { pub x: i64 }\nfn main() {\n    let p = P(x: 1)\n    p.", "    p.", 6, "x"),
        ("i_half_use", "use \ntype P { pub x: i64 }\nfn main() {\n    let p = P(x: 1)\n    let _ = p.\n}\n", "let _ = p.", 10, "x"),
        ("j_if_empty_block", "type P { pub x: i64 }\nfn main() {\n    let p = P(x: 1)\n    if p. { }\n}\n", "if p. { }", 5, "x"),
        ("k_println_fstring", "type P { pub x: i64 }\nfn main() {\n    let io = BlockingIo.new()\n    let p = P(x: 1)\n    io.println(f\"{p.}\")\n}\n", "{p.}", 3, "x"),
    ];

    let mut c = LspClient::start();
    c.initialize(false);
    c.did_open(&uri, "fn main() {}\n");
    let _ = c.wait_diag_for(&uri);

    let mut ver = 1i64;
    for (name, src, marker, extra_col, want) in cases {
        ver += 1;
        c.did_change_full(&uri, ver, src);
        let _ = c.wait_diag_for(&uri);
        let (line, col) = find_pos(src, marker, 0);
        let res = c.request(
            "textDocument/completion",
            &format!(
                "{{\"textDocument\":{{\"uri\":{}}},\"position\":{{\"line\":{line},\"character\":{}}}}}",
                json_escape(&uri),
                col + extra_col
            ),
        );
        let labels: Vec<&str> = res
            .get("result")
            .and_then(|v| v.as_arr())
            .unwrap_or(&[])
            .iter()
            .filter_map(|it| it.get("label").and_then(|v| v.as_str()))
            .collect();
        assert!(
            labels.contains(want),
            "case `{name}`: expected `{want}` in completions, got: {labels:?}"
        );
    }

    c.shutdown_and_exit();
    let _ = std::fs::remove_dir_all(&dir);
}
