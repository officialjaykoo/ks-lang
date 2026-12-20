use std::collections::{BTreeMap, HashSet};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::path::Path;
use std::sync::Once;

use inkwell::context::{AsContextRef, Context};
use llvm_sys::core::{
    LLVMContextSetDiagnosticHandler, LLVMDisposeMessage, LLVMGetDiagInfoDescription,
    LLVMGetDiagInfoSeverity,
};
use llvm_sys::prelude::LLVMDiagnosticInfoRef;
use llvm_sys::support::LLVMParseCommandLineOptions;
use llvm_sys::LLVMDiagnosticSeverity;

use ks_sema::HirModule;

/// Controls `--why-slow` optimization remark collection and filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WhySlowMode {
    pub enabled: bool,
    /// Include remarks pointing into stdlib (`<prelude>`). Enabled by `--why-slow=all`.
    pub include_std: bool,
    /// Include passed/success and informational remarks. Enabled by `--why-slow=verbose`.
    pub verbose: bool,
}

impl WhySlowMode {
    pub const OFF: Self = Self {
        enabled: false,
        include_std: false,
        verbose: false,
    };

    pub fn is_enabled(self) -> bool {
        self.enabled
    }

    pub fn parse_flag(arg: &str) -> Result<Self, String> {
        if arg == "--why-slow" {
            return Ok(Self {
                enabled: true,
                include_std: false,
                verbose: false,
            });
        }
        let Some(rest) = arg.strip_prefix("--why-slow=") else {
            return Err(format!("invalid --why-slow flag `{arg}`"));
        };
        let mut mode = Self {
            enabled: true,
            include_std: false,
            verbose: false,
        };
        for part in rest.split(',') {
            match part.trim() {
                "all" => mode.include_std = true,
                "verbose" => mode.verbose = true,
                "" => {}
                other => {
                    return Err(format!(
                        "unknown --why-slow option `{other}` (expected `all` and/or `verbose`)"
                    ));
                }
            }
        }
        Ok(mode)
    }
}

/// One captured, structured LLVM optimization remark mapped back to KS source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptRemark {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub fn_name: String,
    pub pass: &'static str,
    pub reason: String,
}

static INIT_REMARK_FLAGS: Once = Once::new();

pub(crate) fn enable_llvm_remark_flags() {
    INIT_REMARK_FLAGS.call_once(|| {
        let args = [
            b"ksc\0".as_ptr() as *const c_char,
            b"-pass-remarks-missed=loop-vectorize|slp-vectorizer|inline|licm|gvn|loop-load-elim|loop-unroll|loop-interchange\0"
                .as_ptr() as *const c_char,
            b"-pass-remarks-analysis=loop-vectorize|slp-vectorizer|inline|licm|gvn|loop-load-elim|loop-unroll|loop-interchange\0"
                .as_ptr() as *const c_char,
        ];
        unsafe {
            LLVMParseCommandLineOptions(
                args.len() as c_int,
                args.as_ptr(),
                std::ptr::null(),
            );
        }
    });
}

extern "C" fn remark_diag_handler(info: LLVMDiagnosticInfoRef, ctx: *mut c_void) {
    if info.is_null() || ctx.is_null() {
        return;
    }
    unsafe {
        let sev = LLVMGetDiagInfoSeverity(info);
        let msg_ptr = LLVMGetDiagInfoDescription(info);
        if msg_ptr.is_null() {
            return;
        }
        let msg = CStr::from_ptr(msg_ptr).to_string_lossy().into_owned();
        LLVMDisposeMessage(msg_ptr);
        match sev {
            LLVMDiagnosticSeverity::LLVMDSRemark => {
                let out = &mut *(ctx as *mut Vec<String>);
                out.push(msg);
            }
            LLVMDiagnosticSeverity::LLVMDSError => {
                eprintln!("llvm error: {msg}");
            }
            LLVMDiagnosticSeverity::LLVMDSWarning => {
                eprintln!("llvm warning: {msg}");
            }
            LLVMDiagnosticSeverity::LLVMDSNote => {}
        }
    }
}

/// Guard that installs a temporary diagnostic handler on `ctx` to capture LLVM remarks
/// during `run_passes`, and uninstalls it cleanly on drop.
pub(crate) struct RemarkCapture<'ctx> {
    ctx: &'ctx Context,
    raw: *mut Vec<String>,
}

impl<'ctx> RemarkCapture<'ctx> {
    pub(crate) fn start(ctx: &'ctx Context) -> Self {
        enable_llvm_remark_flags();
        let raw = Box::into_raw(Box::new(Vec::<String>::new()));
        unsafe {
            LLVMContextSetDiagnosticHandler(
                ctx.as_ctx_ref(),
                Some(remark_diag_handler),
                raw as *mut c_void,
            );
        }
        Self { ctx, raw }
    }

    pub(crate) fn finish(
        mut self,
        mode: WhySlowMode,
        hir: &HirModule,
        source_files: &[(String, String)],
    ) -> Vec<OptRemark> {
        let messages = unsafe {
            LLVMContextSetDiagnosticHandler(self.ctx.as_ctx_ref(), None, std::ptr::null_mut());
            let ptr = std::mem::replace(&mut self.raw, std::ptr::null_mut());
            if ptr.is_null() {
                Vec::new()
            } else {
                *Box::from_raw(ptr)
            }
        };
        process_raw_remarks(messages, mode, hir, source_files)
    }
}

impl Drop for RemarkCapture<'_> {
    fn drop(&mut self) {
        unsafe {
            LLVMContextSetDiagnosticHandler(self.ctx.as_ctx_ref(), None, std::ptr::null_mut());
            if !self.raw.is_null() {
                let ptr = std::mem::replace(&mut self.raw, std::ptr::null_mut());
                drop(Box::from_raw(ptr));
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RemarkKind {
    Missed,
    AnalysisExplanation,
    AnalysisInfo,
    Passed,
}

fn classify_remark(reason: &str) -> RemarkKind {
    let lower = reason.to_ascii_lowercase();

    // Pure summary / informational remarks that never explain a missed optimization.
    if lower.contains("instructions in function") {
        return RemarkKind::Passed;
    }

    // Missed optimization remarks (always shown).
    if lower.contains("not inlined")
        || lower.contains("will not be inlined")
        || lower.contains("loop not vectorized")
        || lower.contains("not vectorized")
        || lower.contains("cannot vectorize")
        || lower.contains("cannot slp vectorize")
        || lower.contains("not beneficial")
        || lower.contains("not unrolled")
        || lower.contains("not interchanged")
        || lower.contains("not eliminated")
        || lower.contains("cannot eliminate")
        || lower.contains("failed to ")
        || lower.contains("cannot hoist")
        || lower.contains("cannot sink")
        || lower.contains("cannot promote")
        || lower.contains("could not ")
        || lower.contains("unable to ")
        || lower.contains("missed")
    {
        return RemarkKind::Missed;
    }

    // Passed / success remarks (hidden by default, shown under --why-slow=verbose).
    if lower.contains("inlined into")
        || lower.contains("slp vectorized")
        || lower.contains("stores slp vectorized")
        || lower.contains("vectorized with cost")
        || lower.contains("vectorized loop")
        || lower.contains("interleaved loop")
        || lower.contains("completely unrolled")
        || lower.contains("unrolled loop")
        || lower.starts_with("hoisting ")
        || lower.contains(" hoisted ")
        || lower.starts_with("sinking ")
        || lower.contains(" sunk ")
        || lower.starts_with("moving ")
        || lower.contains("load eliminated")
        || lower.contains("eliminated")
        || lower.contains("deleted loop")
        || lower.contains("loop deleted")
        || lower.contains("promoted ")
        || lower.contains("replaced ")
        || lower.contains("marked as tail")
        || lower.contains("converted to tail")
        || lower.contains("recognized as ")
    {
        return RemarkKind::Passed;
    }

    // Analysis remarks that explain why an optimization could not apply.
    if lower.contains("unsafe dependent memory")
        || lower.contains("cannot identify array bounds")
        || lower.contains("floating-point recurrence")
        || lower.contains("safe to reorder")
        || lower.contains("loop control flow")
        || lower.contains("identified as reduction")
        || lower.contains("clobbered by")
        || lower.contains("too costly")
        || lower.contains("never be inlined")
        || lower.contains("cannot prove")
        || lower.contains("cannot ")
        || lower.contains("dependence")
        || lower.contains("alias")
    {
        return RemarkKind::AnalysisExplanation;
    }

    RemarkKind::AnalysisInfo
}

fn infer_pass(reason: &str) -> &'static str {
    let lower = reason.to_ascii_lowercase();
    if lower.contains("inlined") || lower.contains("inline") || lower.contains("too costly") {
        "inline"
    } else if lower.contains("unroll") {
        "loop-unroll"
    } else if lower.contains("interchang") {
        "loop-interchange"
    } else if lower.contains("deleted loop") || lower.contains("loop deleted") {
        "loop-delete"
    } else if lower.contains("loop idiom")
        || lower.contains("recognized as memset")
        || lower.contains("recognized as memcpy")
    {
        "loop-idiom"
    } else if lower.contains("slp")
        || lower.contains("list vectorization")
        || lower.contains("not beneficial with cost")
        || lower.contains("vectorized with cost")
    {
        "slp-vectorizer"
    } else if lower.contains("vectoriz")
        || lower.contains("interleav")
        || lower.contains("loop not ")
        || lower.contains("unsafe dependent memory")
        || lower.contains("cannot identify array bounds")
        || lower.contains("floating-point recurrence")
        || lower.contains("safe to reorder memory")
        || lower.contains("loop control flow")
        || lower.contains("identified as reduction")
        || lower.contains("runtime pointer check")
        || lower.contains("loop contains a switch")
    {
        "loop-vectorize"
    } else if lower.contains("distribut") {
        "loop-distribute"
    } else if lower.contains("hoist")
        || lower.contains("sink")
        || lower.contains("loop-invariant")
        || lower.contains("invariant")
        || lower.contains("promot")
        || lower.contains("failed to move load")
        || lower.contains("failed to move store")
        || lower.starts_with("moving ")
    {
        "licm"
    } else if lower.contains("loop-load-elim") || lower.contains("load in loop") {
        "loop-load-elim"
    } else if lower.contains("load of type")
        || lower.contains("load eliminated")
        || lower.contains("load not eliminated")
        || lower.contains("clobber")
        || lower.contains("gvn")
    {
        "gvn"
    } else if lower.contains("sroa") || lower.contains("scalar replacement") {
        "sroa"
    } else if lower.contains("tail call") {
        "tailcallelim"
    } else if lower.contains("instructions in function") {
        "asm-printer"
    } else {
        "opt"
    }
}

fn line_starts(src: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, &b) in src.as_bytes().iter().enumerate() {
        if b == b'\n' {
            starts.push(i + 1);
        }
    }
    starts
}

fn offset_to_line(starts: &[usize], offset: usize) -> u32 {
    let idx = starts.partition_point(|&s| s <= offset).saturating_sub(1);
    (idx + 1) as u32
}

fn basename(path: &str) -> String {
    Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
        .to_string()
}

fn normalize_fn_name(name: &str) -> String {
    if name == "__ks_main" {
        "main".to_string()
    } else {
        name.to_string()
    }
}

fn parse_raw_remark(raw: &str) -> Option<(String, u32, u32, String)> {
    // LLVM formats DiagnosticInfoOptimizationBase as `<file>:<line>:<col>: <message>`.
    let (loc_part, msg_part) = raw.split_once(": ")?;
    let mut parts = loc_part.rsplitn(3, ':');
    let col: u32 = parts.next()?.trim().parse().ok()?;
    let line: u32 = parts.next()?.trim().parse().ok()?;
    let file = parts.next()?.trim().to_string();
    let reason = msg_part
        .trim()
        .replace('\n', " ")
        .replace("__ks_main", "main");
    Some((file, line, col, reason))
}

fn parse_inline_callee_caller(reason: &str) -> Option<(String, String)> {
    let rest = reason.strip_prefix('\'')?;
    let (callee, after_callee) = rest.split_once('\'')?;
    let (_, after_into) = after_callee.split_once("into '")?;
    let (caller, _) = after_into.split_once('\'')?;
    Some((normalize_fn_name(callee), normalize_fn_name(caller)))
}

/// Replaces numeric literals (including signed ints and decimals) with `#` so
/// remarks at the same `(file, line, col, pass)` differing only in cost numbers collapse.
fn normalize_cost_numbers(reason: &str) -> String {
    let bytes = reason.as_bytes();
    let mut out = String::with_capacity(reason.len());
    let mut i = 0;
    while i < bytes.len() {
        let is_signed_num = bytes[i] == b'-'
            && i + 1 < bytes.len()
            && bytes[i + 1].is_ascii_digit()
            && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric());
        if is_signed_num || bytes[i].is_ascii_digit() {
            if is_signed_num {
                i += 1;
            }
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            out.push('#');
        } else {
            let ch = reason[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

struct FnRange {
    mod_idx: usize,
    file: String,
    start_line: u32,
    end_line: u32,
    name: String,
}

fn build_fn_ranges(hir: &HirModule, source_files: &[(String, String)]) -> Vec<FnRange> {
    let tables: Vec<(String, Vec<usize>)> = source_files
        .iter()
        .map(|(path, src)| (basename(path), line_starts(src)))
        .collect();
    let mut ranges = Vec::new();
    for f in &hir.functions {
        if let Some(mi) = f.mod_idx
            && let Some((file, starts)) = tables.get(mi)
        {
            let start_line = offset_to_line(starts, f.span.start);
            let end_line = offset_to_line(starts, f.span.end);
            let name = normalize_fn_name(&f.name);
            ranges.push(FnRange {
                mod_idx: mi,
                file: file.clone(),
                start_line,
                end_line,
                name,
            });
        }
    }
    ranges
}

fn lookup_fn_name(ranges: &[FnRange], file: &str, line: u32) -> String {
    let file_base = basename(file);
    let mut best: Option<(u32, &str)> = None;
    for r in ranges {
        if r.file == file_base && r.start_line <= line && line <= r.end_line {
            let span_len = r.end_line.saturating_sub(r.start_line);
            if best.is_none_or(|(b_len, _)| span_len < b_len) {
                best = Some((span_len, &r.name));
            }
        }
    }
    if let Some((_, name)) = best {
        normalize_fn_name(name)
    } else if file == "<prelude>" {
        "<std>".to_string()
    } else {
        "<unknown>".to_string()
    }
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Searches `caller`'s source lines for a call expression invoking `callee`.
fn find_callsite_in_caller(
    caller: &FnRange,
    callee: &str,
    source_files: &[(String, String)],
) -> Option<(u32, u32)> {
    let (_, src) = source_files.get(caller.mod_idx)?;
    let mut candidates: Vec<&str> = Vec::new();
    candidates.push(callee);
    if let Some((base, _)) = callee.split_once("__")
        && !base.is_empty()
    {
        candidates.push(base);
    }
    if let Some((_, tail)) = callee.rsplit_once("__")
        && !tail.is_empty()
    {
        candidates.push(tail);
    }
    if let Some((_, tail)) = callee.rsplit_once('.')
        && !tail.is_empty()
    {
        candidates.push(tail);
    }

    for (idx, line_text) in src.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        if line_no < caller.start_line || line_no > caller.end_line {
            continue;
        }
        let trimmed = line_text.trim_start();
        if trimmed.starts_with("fn ") || trimmed.starts_with("pub fn ") {
            continue;
        }
        let bytes = line_text.as_bytes();
        for cand in &candidates {
            let needle = format!("{cand}(");
            let mut search_from = 0;
            while let Some(rel) = line_text[search_from..].find(&needle) {
                let pos = search_from + rel;
                let left_ok = pos == 0 || !is_ident_byte(bytes[pos - 1]);
                if left_ok {
                    return Some((line_no, (pos + 1) as u32));
                }
                search_from = pos + 1;
            }
        }
    }
    None
}

fn process_raw_remarks(
    messages: Vec<String>,
    mode: WhySlowMode,
    hir: &HirModule,
    source_files: &[(String, String)],
) -> Vec<OptRemark> {
    let user_files: HashSet<String> = source_files.iter().map(|(p, _)| basename(p)).collect();
    let fn_ranges = build_fn_ranges(hir, source_files);

    struct Candidate {
        remark: OptRemark,
        kind: RemarkKind,
    }

    let mut candidates: Vec<Candidate> = Vec::new();
    let mut missed_lines: HashSet<(String, u32)> = HashSet::new();

    for raw in messages {
        let Some((mut file, mut line, mut col, reason)) = parse_raw_remark(&raw) else {
            continue;
        };
        let pass = infer_pass(&reason);
        let kind = classify_remark(&reason);

        if !mode.verbose && kind == RemarkKind::Passed {
            continue;
        }

        let is_bad_loc = file == "<unknown>" || line == 0 || (line == 1 && col == 1);
        let mut resolved_fn: Option<String> = None;

        if pass == "inline" && is_bad_loc {
            let mut attributed = false;
            if let Some((callee, caller_name)) = parse_inline_callee_caller(&reason)
                && let Some(caller_range) = fn_ranges.iter().find(|r| r.name == caller_name)
                && let Some((cs_line, cs_col)) =
                    find_callsite_in_caller(caller_range, &callee, source_files)
            {
                file = caller_range.file.clone();
                line = cs_line;
                col = cs_col;
                resolved_fn = Some(caller_range.name.clone());
                attributed = true;
            }
            if !attributed {
                if !mode.verbose {
                    continue;
                }
                if file == "<unknown>" || line == 0 {
                    continue;
                }
            }
        } else if file == "<unknown>" || line == 0 {
            continue;
        }

        let file_base = basename(&file);
        if !mode.include_std && !user_files.contains(&file_base) {
            continue;
        }

        if kind == RemarkKind::Missed {
            missed_lines.insert((file_base.clone(), line));
        }

        let fn_name = resolved_fn.unwrap_or_else(|| lookup_fn_name(&fn_ranges, &file_base, line));
        candidates.push(Candidate {
            remark: OptRemark {
                file: file_base,
                line,
                col,
                fn_name,
                pass,
                reason,
            },
            kind,
        });
    }

    // Track (file, line, col) that have a detailed "loop not vectorized: <why>" remark
    // so we can drop redundant bare "loop not vectorized" lines at the same location.
    let mut detailed_lv: HashSet<(String, u32, u32)> = HashSet::new();
    for c in &candidates {
        if c.remark.pass == "loop-vectorize"
            && c.remark
                .reason
                .to_ascii_lowercase()
                .starts_with("loop not vectorized:")
        {
            detailed_lv.insert((c.remark.file.clone(), c.remark.line, c.remark.col));
        }
    }

    let mut seen: HashSet<(String, u32, u32, &'static str, String)> = HashSet::new();
    let mut remarks: Vec<OptRemark> = Vec::new();

    for c in candidates {
        if !mode.verbose {
            match c.kind {
                RemarkKind::Missed | RemarkKind::AnalysisExplanation => {}
                RemarkKind::AnalysisInfo => {
                    if !missed_lines.contains(&(c.remark.file.clone(), c.remark.line)) {
                        continue;
                    }
                }
                RemarkKind::Passed => continue,
            }
        }

        if c.remark.pass == "loop-vectorize"
            && c.remark.reason.eq_ignore_ascii_case("loop not vectorized")
            && detailed_lv.contains(&(c.remark.file.clone(), c.remark.line, c.remark.col))
        {
            continue;
        }

        let norm = normalize_cost_numbers(&c.remark.reason);
        let dedup_key = (
            c.remark.file.clone(),
            c.remark.line,
            c.remark.col,
            c.remark.pass,
            norm,
        );
        if !seen.insert(dedup_key) {
            continue;
        }
        remarks.push(c.remark);
    }

    // Group by KS function (ordered by earliest file:line:col in each group),
    // and sort within each group by (file, line, col, pass, reason).
    let mut groups: BTreeMap<String, Vec<OptRemark>> = BTreeMap::new();
    for r in remarks {
        groups.entry(r.fn_name.clone()).or_default().push(r);
    }
    let mut ordered_groups: Vec<((String, u32, u32), Vec<OptRemark>)> = groups
        .into_values()
        .map(|mut v| {
            v.sort_by(|a, b| {
                (&a.file, a.line, a.col, a.pass, &a.reason)
                    .cmp(&(&b.file, b.line, b.col, b.pass, &b.reason))
            });
            let first = &v[0];
            ((first.file.clone(), first.line, first.col), v)
        })
        .collect();
    ordered_groups.sort_by(|a, b| a.0.cmp(&b.0));

    ordered_groups.into_iter().flat_map(|(_, v)| v).collect()
}
