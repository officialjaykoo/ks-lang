use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::path::Path;
use std::sync::Once;

use inkwell::context::{AsContextRef, Context};
use inkwell::module::Module;
use inkwell::values::AsValueRef;
use llvm_sys::core::{
    LLVMConstIntGetZExtValue, LLVMContextSetDiagnosticHandler, LLVMDisposeMessage,
    LLVMGetBasicBlockTerminator, LLVMGetCalledValue, LLVMGetDiagInfoDescription,
    LLVMGetDiagInfoSeverity, LLVMGetEnumAttributeAtIndex, LLVMGetEnumAttributeKindForName,
    LLVMGetFirstBasicBlock, LLVMGetFirstInstruction, LLVMGetGlobalParent, LLVMGetInstructionOpcode,
    LLVMGetNextBasicBlock, LLVMGetNextInstruction, LLVMGetNumOperands, LLVMGetNumSuccessors,
    LLVMGetOperand, LLVMGetSuccessor, LLVMGetTypeKind, LLVMGetValueName2, LLVMIsAConstantInt,
    LLVMIsAInstruction, LLVMTypeIsSized, LLVMTypeOf,
};
use llvm_sys::debuginfo::{
    LLVMDIFileGetFilename, LLVMDILocationGetColumn, LLVMDILocationGetInlinedAt,
    LLVMDILocationGetLine, LLVMDILocationGetScope, LLVMDIScopeGetFile, LLVMInstructionGetDebugLoc,
};
use llvm_sys::prelude::{
    LLVMBasicBlockRef, LLVMDiagnosticInfoRef, LLVMMetadataRef, LLVMValueRef,
};
use llvm_sys::support::LLVMParseCommandLineOptions;
use llvm_sys::target::{LLVMGetModuleDataLayout, LLVMStoreSizeOfType};
use llvm_sys::{LLVMAttributeFunctionIndex, LLVMDiagnosticSeverity, LLVMOpcode, LLVMTypeKind};

use ks_mir::MirModule;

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

/// One captured optimization remark or KS-specific finding mapped back to KS source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptRemark {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub fn_name: String,
    /// One of `"llvm-missed"`, `"bounds-check"`, `"alloc-in-loop"`, `"call-in-loop"`, `"copy-in-loop"`.
    pub kind: &'static str,
    pub pass: &'static str,
    pub reason: String,
    pub hint: Option<String>,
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
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Formats `--why-slow` findings as a JSON array.
pub fn format_remarks_json(remarks: &[OptRemark]) -> String {
    let mut out = String::from("[\n");
    for (idx, r) in remarks.iter().enumerate() {
        out.push_str("  {\n");
        out.push_str(&format!("    \"file\": {},\n", json_escape(&r.file)));
        out.push_str(&format!("    \"line\": {},\n", r.line));
        out.push_str(&format!("    \"col\": {},\n", r.col));
        out.push_str(&format!("    \"function\": {},\n", json_escape(&r.fn_name)));
        out.push_str(&format!("    \"kind\": {},\n", json_escape(r.kind)));
        out.push_str(&format!("    \"pass\": {},\n", json_escape(r.pass)));
        out.push_str(&format!("    \"reason\": {},\n", json_escape(&r.reason)));
        match &r.hint {
            Some(h) => out.push_str(&format!("    \"hint\": {}\n", json_escape(h))),
            None => out.push_str("    \"hint\": null\n"),
        }
        if idx + 1 < remarks.len() {
            out.push_str("  },\n");
        } else {
            out.push_str("  }\n");
        }
    }
    out.push_str("]\n");
    out
}

static INIT_TUNING_FLAGS: Once = Once::new();

/// Two LLVM limits, changed for every KS program (`PassBuilderOptions` has no setting for them).
/// Neither changes a result: no floating-point operation is reordered.
///
/// - SLP may join loop-carried values into one phi only up to a 256-bit register: 4 lanes of
///   `f64`, times the 2 ways into a loop. LLVM's own limit lets it build `<16 x double>` phis,
///   which are split again into registers, with shuffles and spills on every turn (2.3x slower on
///   four biquad filters, 1.2x on a 4-body step).
/// - A loop with a constant trip count is fully unrolled up to a size of 350, not 300: a struct
///   copied out of an array and back counts each field's load and store.
///
/// With `is_large`, for a program that is split into parts:
/// - A loop with a constant trip count above 16 is not fully unrolled. LLVM also does it if there is
///   another loop in it, as in `iter.filter(..).take(20).sum()`: that gives 20 loops, whose start
///   depends on the end of the one before, and Loop Strength Reduction and `IndVarSimplify` took a
///   fifth of the build for them.
pub(crate) fn set_llvm_tuning_flags(is_large: bool) {
    INIT_TUNING_FLAGS.call_once(|| {
        let mut args = vec![
            c"ksc".as_ptr(),
            c"-slp-phi-vectorization-budget=8".as_ptr(),
            c"-unroll-threshold=350".as_ptr(),
        ];
        if is_large {
            args.push(c"-unroll-full-max-count=16".as_ptr());
        }
        unsafe {
            LLVMParseCommandLineOptions(args.len() as c_int, args.as_ptr(), std::ptr::null());
        }
    });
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
    pre_opt_large_copies: HashMap<(String, u32), u64>,
}

impl<'ctx> RemarkCapture<'ctx> {
    pub(crate) fn start(
        ctx: &'ctx Context,
        module: &Module<'ctx>,
        source_files: &[(String, String)],
    ) -> Self {
        enable_llvm_remark_flags();
        let user_files: HashSet<String> = source_files.iter().map(|(p, _)| basename(p)).collect();
        let pre_opt_large_copies = collect_pre_opt_large_copies(module, &user_files);
        let raw = Box::into_raw(Box::new(Vec::<String>::new()));
        unsafe {
            LLVMContextSetDiagnosticHandler(
                ctx.as_ctx_ref(),
                Some(remark_diag_handler),
                raw as *mut c_void,
            );
        }
        Self {
            ctx,
            raw,
            pre_opt_large_copies,
        }
    }

    pub(crate) fn finish(
        mut self,
        module: &Module<'ctx>,
        mode: WhySlowMode,
        mir: &MirModule,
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
        let mut all = process_raw_remarks(messages, module, mode, mir, source_files);
        let ks_findings =
            analyze_ks_findings(module, mode, mir, source_files, &self.pre_opt_large_copies);
        all.extend(ks_findings);
        group_and_sort_remarks(all)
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
    if lower.contains("instructions in function")
        || lower.contains("computed dependence info, invoking the transform")
    {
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

fn build_fn_ranges(mir: &MirModule, source_files: &[(String, String)]) -> Vec<FnRange> {
    let tables: Vec<(String, Vec<usize>)> = source_files
        .iter()
        .map(|(path, src)| (basename(path), line_starts(src)))
        .collect();
    let mut ranges = Vec::new();
    for f in &mir.functions {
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

fn is_std_or_cold_callee(callee: &str, cold_or_std_fns: &HashSet<String>) -> bool {
    cold_or_std_fns.contains(callee)
        || callee.starts_with("__ks_")
        || callee.contains("__grow")
        || callee.contains("__rehash")
        || callee.contains("__bump_alloc_slow")
}

struct InlinedLocIndex {
    by_inner: HashMap<(String, u32, u32), HashSet<(String, u32, u32)>>,
    by_fn_inner: HashMap<(String, String, u32, u32), HashSet<(String, u32, u32)>>,
    by_fn_callee: HashMap<(String, String), HashSet<(String, u32, u32)>>,
}

impl InlinedLocIndex {
    fn build(module: &Module<'_>, user_files: &HashSet<String>) -> Self {
        let mut by_inner: HashMap<(String, u32, u32), HashSet<(String, u32, u32)>> = HashMap::new();
        let mut by_fn_inner: HashMap<(String, String, u32, u32), HashSet<(String, u32, u32)>> =
            HashMap::new();
        let mut by_fn_callee: HashMap<(String, String), HashSet<(String, u32, u32)>> =
            HashMap::new();

        for func in module.get_functions() {
            if func.count_basic_blocks() == 0 {
                continue;
            }
            let fn_name = normalize_fn_name(&func.get_name().to_string_lossy());
            let fn_ref = func.as_value_ref();
            unsafe {
                let mut bb = LLVMGetFirstBasicBlock(fn_ref);
                while !bb.is_null() {
                    let mut inst = LLVMGetFirstInstruction(bb);
                    while !inst.is_null() {
                        let loc = LLVMInstructionGetDebugLoc(inst);
                        if !loc.is_null()
                            && let Some((inner_file, inner_line, inner_col)) =
                                diloc_file_line_col(loc)
                            && !user_files.contains(&inner_file)
                            && let Some(user_loc) = walk_inlined_to_user(loc, user_files)
                        {
                            by_inner
                                .entry((inner_file.clone(), inner_line, inner_col))
                                .or_default()
                                .insert(user_loc.clone());
                            by_fn_inner
                                .entry((fn_name.clone(), inner_file, inner_line, inner_col))
                                .or_default()
                                .insert(user_loc.clone());
                            let op = LLVMGetInstructionOpcode(inst);
                            if op == LLVMOpcode::LLVMCall || op == LLVMOpcode::LLVMInvoke {
                                let callee_raw = value_name(LLVMGetCalledValue(inst));
                                if !callee_raw.is_empty() {
                                    by_fn_callee
                                        .entry((fn_name.clone(), normalize_fn_name(&callee_raw)))
                                        .or_default()
                                        .insert(user_loc);
                                }
                            }
                        }
                        inst = LLVMGetNextInstruction(inst);
                    }
                    bb = LLVMGetNextBasicBlock(bb);
                }
            }
        }

        Self {
            by_inner,
            by_fn_inner,
            by_fn_callee,
        }
    }

    fn unique(set: Option<&HashSet<(String, u32, u32)>>) -> Option<(String, u32, u32)> {
        let set = set?;
        if set.len() == 1 {
            set.iter().next().cloned()
        } else {
            None
        }
    }

    fn resolve_fn_callee(&self, fn_name: &str, callee: &str) -> Option<(String, u32, u32)> {
        Self::unique(self.by_fn_callee.get(&(fn_name.to_string(), callee.to_string())))
    }

    fn resolve_fn_inner(
        &self,
        fn_name: &str,
        file: &str,
        line: u32,
        col: u32,
    ) -> Option<(String, u32, u32)> {
        Self::unique(self.by_fn_inner.get(&(fn_name.to_string(), file.to_string(), line, col)))
    }

    fn resolve_inner(&self, file: &str, line: u32, col: u32) -> Option<(String, u32, u32)> {
        Self::unique(self.by_inner.get(&(file.to_string(), line, col)))
    }
}

fn process_raw_remarks(
    messages: Vec<String>,
    module: &Module<'_>,
    mode: WhySlowMode,
    mir: &MirModule,
    source_files: &[(String, String)],
) -> Vec<OptRemark> {
    let user_files: HashSet<String> = source_files.iter().map(|(p, _)| basename(p)).collect();
    let inlined_locs = InlinedLocIndex::build(module, &user_files);
    let fn_ranges = build_fn_ranges(mir, source_files);
    let cold_or_std_fns: HashSet<String> = mir
        .functions
        .iter()
        .filter(|f| f.is_cold || f.noinline || f.mod_idx.is_none())
        .map(|f| normalize_fn_name(&f.name))
        .collect();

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
        let lower = reason.to_ascii_lowercase();

        if !mode.verbose {
            if kind == RemarkKind::Passed {
                continue;
            }
            // Drop noisy zero-cost SLP lines ("possible but not beneficial with cost 0 >= 0").
            if pass == "slp-vectorizer" && lower.contains("not beneficial with cost 0 >= 0") {
                continue;
            }
            // Drop expected noinline remarks for std or @cold callees.
            if pass == "inline"
                && (lower.contains("should never be inlined")
                    || lower.contains("noinline")
                    || lower.contains("cost=never"))
                && let Some((callee, _)) = parse_inline_callee_caller(&reason)
                && is_std_or_cold_callee(&callee, &cold_or_std_fns)
            {
                continue;
            }
        }

        let mut file_base = basename(&file);
        let is_bad_loc = file == "<unknown>" || line == 0 || (line == 1 && col == 1);
        let mut resolved_fn: Option<String> = None;

        if !user_files.contains(&file_base) {
            if pass == "inline" {
                let mut attributed = false;
                if let Some((callee, caller_name)) = parse_inline_callee_caller(&reason) {
                    if let Some((u_file, u_line, u_col)) = inlined_locs
                        .resolve_fn_callee(&caller_name, &callee)
                        .or_else(|| {
                            inlined_locs.resolve_fn_inner(&caller_name, &file_base, line, col)
                        })
                    {
                        file = u_file.clone();
                        file_base = u_file;
                        line = u_line;
                        col = u_col;
                        resolved_fn = Some(caller_name);
                        attributed = true;
                    } else if let Some(caller_range) =
                        fn_ranges.iter().find(|r| r.name == caller_name)
                        && let Some((cs_line, cs_col)) =
                            find_callsite_in_caller(caller_range, &callee, source_files)
                    {
                        file = caller_range.file.clone();
                        file_base = caller_range.file.clone();
                        line = cs_line;
                        col = cs_col;
                        resolved_fn = Some(caller_range.name.clone());
                        attributed = true;
                    }
                }
                if !attributed && is_bad_loc {
                    if !mode.verbose {
                        continue;
                    }
                    if file == "<unknown>" || line == 0 {
                        continue;
                    }
                }
            } else if file == "<unknown>" || line == 0 {
                continue;
            } else if let Some((u_file, u_line, u_col)) =
                inlined_locs.resolve_inner(&file_base, line, col)
            {
                file = u_file.clone();
                file_base = u_file;
                line = u_line;
                col = u_col;
            }
        }

        if file == "<unknown>" || line == 0 {
            continue;
        }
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
                kind: "llvm-missed",
                pass,
                reason,
                hint: None,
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

    remarks
}

fn group_and_sort_remarks(remarks: Vec<OptRemark>) -> Vec<OptRemark> {
    let mut groups: BTreeMap<String, Vec<OptRemark>> = BTreeMap::new();
    for r in remarks {
        groups.entry(r.fn_name.clone()).or_default().push(r);
    }
    let mut ordered_groups: Vec<((String, u32, u32), Vec<OptRemark>)> = groups
        .into_values()
        .map(|mut v| {
            v.sort_by(|a, b| {
                (&a.file, a.line, a.col, a.kind, a.pass, &a.reason)
                    .cmp(&(&b.file, b.line, b.col, b.kind, b.pass, &b.reason))
            });
            let first = &v[0];
            ((first.file.clone(), first.line, first.col), v)
        })
        .collect();
    ordered_groups.sort_by(|a, b| a.0.cmp(&b.0));

    ordered_groups.into_iter().flat_map(|(_, v)| v).collect()
}

// ---------------------------------------------------------------------------
// Stage 4.0 step 4b: KS-specific post-O3 IR analysis
// ---------------------------------------------------------------------------

unsafe fn value_name(val: LLVMValueRef) -> String {
    if val.is_null() {
        return String::new();
    }
    let mut len: usize = 0;
    let ptr = unsafe { LLVMGetValueName2(val, &mut len) };
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
    String::from_utf8_lossy(slice).into_owned()
}

/// Extracts `(basename(file), line, col)` from a `DILocation` metadata node.
unsafe fn diloc_file_line_col(loc: LLVMMetadataRef) -> Option<(String, u32, u32)> {
    if loc.is_null() {
        return None;
    }
    let line = unsafe { LLVMDILocationGetLine(loc) };
    if line == 0 {
        return None;
    }
    let col = unsafe { LLVMDILocationGetColumn(loc) };
    let scope = unsafe { LLVMDILocationGetScope(loc) };
    if scope.is_null() {
        return None;
    }
    let di_file = unsafe { LLVMDIScopeGetFile(scope) };
    if di_file.is_null() {
        return None;
    }
    let mut len: c_uint = 0;
    let ptr = unsafe { LLVMDIFileGetFilename(di_file, &mut len) };
    if ptr.is_null() || len == 0 {
        return None;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr as *const u8, len as usize) };
    let file = String::from_utf8_lossy(slice);
    if file == "<unknown>" {
        return None;
    }
    Some((basename(&file), line, col))
}

/// Walks `DILocation::inlinedAt` starting from `loc` to find the first frame
/// whose file is a user `.ks` file in `user_files`.
unsafe fn walk_inlined_to_user(
    mut loc: LLVMMetadataRef,
    user_files: &HashSet<String>,
) -> Option<(String, u32, u32)> {
    for _ in 0..128 {
        if loc.is_null() {
            break;
        }
        if let Some((file, line, col)) = unsafe { diloc_file_line_col(loc) }
            && user_files.contains(&file)
        {
            return Some((file, line, col));
        }
        loc = unsafe { LLVMDILocationGetInlinedAt(loc) };
    }
    None
}

/// Resolves an instruction's debug location by walking `DILocation::inlinedAt`
/// to the first frame whose file is in `user_files`. Falls back to the innermost
/// valid location (e.g. `<prelude>`) if no user frame is in the inline chain.
unsafe fn inst_debug_loc(
    val: LLVMValueRef,
    user_files: &HashSet<String>,
) -> Option<(String, u32, u32)> {
    if val.is_null() || unsafe { LLVMIsAInstruction(val) }.is_null() {
        return None;
    }
    let mut loc = unsafe { LLVMInstructionGetDebugLoc(val) };
    let mut first_valid: Option<(String, u32, u32)> = None;
    for _ in 0..128 {
        if loc.is_null() {
            break;
        }
        if let Some((file, line, col)) = unsafe { diloc_file_line_col(loc) } {
            if user_files.contains(&file) {
                return Some((file, line, col));
            }
            if first_valid.is_none() {
                first_valid = Some((file, line, col));
            }
        }
        loc = unsafe { LLVMDILocationGetInlinedAt(loc) };
    }
    first_valid
}

/// Returns `true` if `cond` is a pointer comparison (such as an inlined OOM null check
/// `icmp eq ptr %p, null`), which is not a bounds check.
unsafe fn is_ptr_null_check(cond: LLVMValueRef) -> bool {
    if cond.is_null() || unsafe { LLVMIsAInstruction(cond) }.is_null() {
        return false;
    }
    if unsafe { LLVMGetInstructionOpcode(cond) } == LLVMOpcode::LLVMICmp
        && unsafe { LLVMGetNumOperands(cond) } >= 2
    {
        let op0 = unsafe { LLVMGetOperand(cond, 0) };
        let op1 = unsafe { LLVMGetOperand(cond, 1) };
        let ty0 = (!op0.is_null()).then(|| unsafe { LLVMGetTypeKind(LLVMTypeOf(op0)) });
        let ty1 = (!op1.is_null()).then(|| unsafe { LLVMGetTypeKind(LLVMTypeOf(op1)) });
        return ty0 == Some(LLVMTypeKind::LLVMPointerTypeKind)
            || ty1 == Some(LLVMTypeKind::LLVMPointerTypeKind);
    }
    false
}

fn is_assert_source_line(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed
        .strip_prefix("assert")
        .is_some_and(|rest| rest.trim_start().starts_with('('))
}

unsafe fn fn_has_enum_attr(fn_val: LLVMValueRef, attr_name: &str) -> bool {
    if fn_val.is_null() {
        return false;
    }
    let kind = unsafe {
        LLVMGetEnumAttributeKindForName(attr_name.as_ptr() as *const c_char, attr_name.len())
    };
    if kind == 0 {
        return false;
    }
    let attr = unsafe { LLVMGetEnumAttributeAtIndex(fn_val, LLVMAttributeFunctionIndex, kind) };
    !attr.is_null()
}

unsafe fn is_trap_block(mut bb: LLVMBasicBlockRef) -> bool {
    for _ in 0..3 {
        if bb.is_null() {
            return false;
        }
        let term = unsafe { LLVMGetBasicBlockTerminator(bb) };
        if term.is_null() {
            return false;
        }
        let op = unsafe { LLVMGetInstructionOpcode(term) };
        if op == LLVMOpcode::LLVMUnreachable {
            // Check whether this block calls `__ks_flush_before_trap` or `llvm.trap`.
            let mut inst = unsafe { LLVMGetFirstInstruction(bb) };
            while !inst.is_null() {
                let iop = unsafe { LLVMGetInstructionOpcode(inst) };
                if iop == LLVMOpcode::LLVMCall || iop == LLVMOpcode::LLVMInvoke {
                    let callee = unsafe { value_name(LLVMGetCalledValue(inst)) };
                    if callee == "__ks_flush_before_trap" || callee == "llvm.trap" {
                        return true;
                    }
                }
                inst = unsafe { LLVMGetNextInstruction(inst) };
            }
            return false;
        }
        if matches!(op, LLVMOpcode::LLVMUncondBr | LLVMOpcode::LLVMCondBr) && unsafe { LLVMGetNumSuccessors(term) } == 1 {
            bb = unsafe { LLVMGetSuccessor(term, 0) };
            continue;
        }
        return false;
    }
    false
}

/// Returns the innermost `DILocation` filename (basename) of an instruction without walking
/// `inlinedAt`. Used to determine whether a loop header/latch itself belongs to user code
/// rather than an inlined stdlib loop (such as `__collect_args` inside `env.args()`).
unsafe fn inst_innermost_file(val: LLVMValueRef) -> Option<String> {
    if val.is_null() || unsafe { LLVMIsAInstruction(val) }.is_null() {
        return None;
    }
    let loc = unsafe { LLVMInstructionGetDebugLoc(val) };
    unsafe { diloc_file_line_col(loc) }.map(|(file, _, _)| file)
}

/// Returns `true` if the natural loop `(header, latches)` belongs to user code rather than
/// an inlined `<prelude>` / stdlib loop.
unsafe fn is_user_loop(
    header: usize,
    latches: &[usize],
    bbs: &[LLVMBasicBlockRef],
    user_files: &HashSet<String>,
) -> bool {
    let check_bb_term = |bb: LLVMBasicBlockRef| -> Option<bool> {
        let term = unsafe { LLVMGetBasicBlockTerminator(bb) };
        if term.is_null() {
            return None;
        }
        if let Some(f) = unsafe { inst_innermost_file(term) } {
            return Some(user_files.contains(&f));
        }
        if unsafe { LLVMGetNumOperands(term) } > 0
            && let Some(f) = unsafe { inst_innermost_file(LLVMGetOperand(term, 0)) }
        {
            return Some(user_files.contains(&f));
        }
        None
    };

    // Check the loop header terminator and every backedge latch terminator.
    // Checking latches handles LoopRotate where the rotated header's terminator may belong
    // to an inlined std call at the start of the loop body while the backedge stays in user code.
    let mut saw_any_loc = false;
    if let Some(is_user) = check_bb_term(bbs[header]) {
        if is_user {
            return true;
        }
        saw_any_loc = true;
    }
    for &u in latches {
        if let Some(is_user) = check_bb_term(bbs[u]) {
            if is_user {
                return true;
            }
            saw_any_loc = true;
        }
    }
    if saw_any_loc {
        return false;
    }
    // Fallback if neither header nor latch terminators carry a debug location: scan header insts.
    let mut inst = unsafe { LLVMGetFirstInstruction(bbs[header]) };
    while !inst.is_null() {
        if let Some(f) = unsafe { inst_innermost_file(inst) } {
            return user_files.contains(&f);
        }
        inst = unsafe { LLVMGetNextInstruction(inst) };
    }
    false
}

/// Records pre-optimization large aggregate copies (`store` of >64-byte aggregates or
/// `memcpy`/`memmove` >64 bytes) keyed by resolved `(file, line)` so post-O3 analysis can
/// still detect copies that LLVM expanded into scalar/vector loads and stores.
fn collect_pre_opt_large_copies(
    module: &Module<'_>,
    user_files: &HashSet<String>,
) -> HashMap<(String, u32), u64> {
    let mut copies: HashMap<(String, u32), u64> = HashMap::new();
    for func in module.get_functions() {
        if func.count_basic_blocks() == 0 {
            continue;
        }
        let fn_ref = func.as_value_ref();
        let td = unsafe { LLVMGetModuleDataLayout(LLVMGetGlobalParent(fn_ref)) };
        if td.is_null() {
            continue;
        }
        unsafe {
            let mut bb = LLVMGetFirstBasicBlock(fn_ref);
            while !bb.is_null() {
                let mut inst = LLVMGetFirstInstruction(bb);
                while !inst.is_null() {
                    let op = LLVMGetInstructionOpcode(inst);
                    let copy_bytes = if op == LLVMOpcode::LLVMStore && LLVMGetNumOperands(inst) >= 1
                    {
                        let val = LLVMGetOperand(inst, 0);
                        if !val.is_null() {
                            let ty = LLVMTypeOf(val);
                            if !ty.is_null() && LLVMTypeIsSized(ty) != 0 {
                                Some(LLVMStoreSizeOfType(td, ty) as u64)
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else if (op == LLVMOpcode::LLVMCall || op == LLVMOpcode::LLVMInvoke)
                        && LLVMGetNumOperands(inst) >= 3
                    {
                        let callee = value_name(LLVMGetCalledValue(inst));
                        if callee.starts_with("llvm.memcpy.")
                            || callee.starts_with("llvm.memmove.")
                            || callee == "memcpy"
                            || callee == "memmove"
                        {
                            let len_op = LLVMGetOperand(inst, 2);
                            if !LLVMIsAConstantInt(len_op).is_null() {
                                Some(LLVMConstIntGetZExtValue(len_op))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };

                    if let Some(bytes) = copy_bytes
                        && bytes > 64
                        && let Some((file, line, _col)) = inst_debug_loc(inst, user_files)
                    {
                        copies
                            .entry((file, line))
                            .and_modify(|b| *b = (*b).max(bytes))
                            .or_insert(bytes);
                    }
                    inst = LLVMGetNextInstruction(inst);
                }
                bb = LLVMGetNextBasicBlock(bb);
            }
        }
    }
    copies
}

struct LoopInfo {
    in_loop: Vec<bool>,
    in_innermost: Vec<bool>,
    qualifying_loops: Vec<HashSet<usize>>,
}

/// Computes natural loops and innermost-loop membership for all basic blocks in a function.
/// When `include_std` is `false`, only loops whose header/latch belongs to user code qualify.
fn compute_loop_info(
    bbs: &[LLVMBasicBlockRef],
    succs: &[Vec<usize>],
    user_files: &HashSet<String>,
    include_std: bool,
) -> LoopInfo {
    let n = bbs.len();
    let mut in_loop = vec![false; n];
    let mut in_innermost = vec![false; n];
    if n == 0 {
        return LoopInfo {
            in_loop,
            in_innermost,
            qualifying_loops: Vec::new(),
        };
    }

    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (u, su) in succs.iter().enumerate() {
        for &v in su {
            preds[v].push(u);
        }
    }

    // Reachability from entry block 0.
    let mut reachable = vec![false; n];
    let mut q = VecDeque::new();
    reachable[0] = true;
    q.push_back(0usize);
    while let Some(u) = q.pop_front() {
        for &v in &succs[u] {
            if !reachable[v] {
                reachable[v] = true;
                q.push_back(v);
            }
        }
    }

    // Iterative bitset dominators.
    let words = (n + 63) / 64;
    let mut all_reach = vec![0u64; words];
    for (i, &r) in reachable.iter().enumerate() {
        if r {
            all_reach[i / 64] |= 1u64 << (i % 64);
        }
    }
    let mut dom: Vec<Vec<u64>> = vec![all_reach.clone(); n];
    dom[0].fill(0);
    dom[0][0] = 1u64;

    let mut tmp = vec![0u64; words];
    let mut changed = true;
    while changed {
        changed = false;
        for u in 1..n {
            if !reachable[u] {
                continue;
            }
            let mut first = true;
            for &p in &preds[u] {
                if !reachable[p] {
                    continue;
                }
                if first {
                    tmp.copy_from_slice(&dom[p]);
                    first = false;
                } else {
                    for w in 0..words {
                        tmp[w] &= dom[p][w];
                    }
                }
            }
            if first {
                tmp.fill(0);
            }
            tmp[u / 64] |= 1u64 << (u % 64);
            if tmp != dom[u] {
                dom[u].copy_from_slice(&tmp);
                changed = true;
            }
        }
    }

    // Collect natural loops keyed by header block index, tracking backedge latches.
    let mut loops_by_header: BTreeMap<usize, (HashSet<usize>, Vec<usize>)> = BTreeMap::new();
    for u in 0..n {
        if !reachable[u] {
            continue;
        }
        for &h in &succs[u] {
            if !reachable[h] {
                continue;
            }
            // Backedge u -> h iff h dominates u.
            if (dom[u][h / 64] & (1u64 << (h % 64))) != 0 {
                let (blocks, latches) = loops_by_header.entry(h).or_default();
                latches.push(u);
                blocks.insert(h);
                if blocks.insert(u) {
                    let mut stack = vec![u];
                    while let Some(x) = stack.pop() {
                        for &p in &preds[x] {
                            if reachable[p] && blocks.insert(p) {
                                stack.push(p);
                            }
                        }
                    }
                }
            }
        }
    }

    // Filter to user loops unless --why-slow=all is enabled.
    let qualifying: Vec<(usize, HashSet<usize>)> = loops_by_header
        .into_iter()
        .filter(|(h, (_, latches))| include_std || unsafe { is_user_loop(*h, latches, bbs, user_files) })
        .map(|(h, (blocks, _))| (h, blocks))
        .collect();

    let headers: Vec<usize> = qualifying.iter().map(|(h, _)| *h).collect();
    for (h, blocks) in &qualifying {
        for &b in blocks {
            in_loop[b] = true;
        }
        let has_nested = headers
            .iter()
            .any(|&h2| h2 != *h && blocks.contains(&h2));
        if !has_nested {
            for &b in blocks {
                in_innermost[b] = true;
            }
        }
    }

    LoopInfo {
        in_loop,
        in_innermost,
        qualifying_loops: qualifying.into_iter().map(|(_, blocks)| blocks).collect(),
    }
}

fn is_allocator_callee(name: &str) -> bool {
    matches!(
        name,
        "__alloc"
            | "__alloc_aligned"
            | "__alloc_zeroed"
            | "__alloc_zeroed_aligned"
            | "__realloc"
            | "__realloc_aligned"
            | "malloc"
            | "calloc"
            | "realloc"
            | "aligned_alloc"
            | "_aligned_malloc"
    )
}

fn source_line_text<'a>(
    source_lines: &'a HashMap<String, Vec<&'a str>>,
    file: &str,
    line: u32,
) -> Option<&'a str> {
    let lines = source_lines.get(file)?;
    lines.get(line.checked_sub(1)? as usize).copied()
}

fn analyze_ks_findings(
    module: &Module<'_>,
    mode: WhySlowMode,
    mir: &MirModule,
    source_files: &[(String, String)],
    pre_opt_large_copies: &HashMap<(String, u32), u64>,
) -> Vec<OptRemark> {
    let user_files: HashSet<String> = source_files.iter().map(|(p, _)| basename(p)).collect();
    let source_lines: HashMap<String, Vec<&str>> = source_files
        .iter()
        .map(|(p, s)| (basename(p), s.lines().collect()))
        .collect();
    let fn_ranges = build_fn_ranges(mir, source_files);

    // Track cold and stdlib functions from HIR.
    let cold_fns: HashSet<String> = mir
        .functions
        .iter()
        .filter(|f| f.is_cold)
        .map(|f| normalize_fn_name(&f.name))
        .collect();
    let user_ks_fns: HashSet<String> = mir
        .functions
        .iter()
        .filter(|f| f.mod_idx.is_some())
        .map(|f| normalize_fn_name(&f.name))
        .collect();

    // Map defined LLVM function names in this module so we can distinguish KS functions from libc.
    let mut defined_fns: HashMap<String, LLVMValueRef> = HashMap::new();
    for f in module.get_functions() {
        if f.count_basic_blocks() > 0 {
            let name = f.get_name().to_string_lossy().into_owned();
            defined_fns.insert(name, f.as_value_ref());
        }
    }

    let mut seen: HashSet<(String, u32, u32, &'static str, String)> = HashSet::new();
    let mut findings: Vec<OptRemark> = Vec::new();

    for func in module.get_functions() {
        if func.count_basic_blocks() == 0 {
            continue;
        }
        let fn_ref = func.as_value_ref();

        // Collect basic blocks and CFG.
        let mut bbs: Vec<LLVMBasicBlockRef> = Vec::new();
        let mut bb_index: HashMap<LLVMBasicBlockRef, usize> = HashMap::new();
        unsafe {
            let mut bb = LLVMGetFirstBasicBlock(fn_ref);
            while !bb.is_null() {
                bb_index.insert(bb, bbs.len());
                bbs.push(bb);
                bb = LLVMGetNextBasicBlock(bb);
            }
        }
        if bbs.is_empty() {
            continue;
        }
        let mut succs: Vec<Vec<usize>> = vec![Vec::new(); bbs.len()];
        for (u, &bb) in bbs.iter().enumerate() {
            unsafe {
                let term = LLVMGetBasicBlockTerminator(bb);
                if !term.is_null() {
                    let ns = LLVMGetNumSuccessors(term);
                    for s_idx in 0..ns {
                        let s_bb = LLVMGetSuccessor(term, s_idx);
                        if let Some(&v) = bb_index.get(&s_bb) {
                            succs[u].push(v);
                        }
                    }
                }
            }
        }

        let td = unsafe { LLVMGetModuleDataLayout(LLVMGetGlobalParent(fn_ref)) };
        let loop_info = compute_loop_info(&bbs, &succs, &user_files, mode.include_std);
        let mut reported_memcpy_lines: HashSet<(String, u32)> = HashSet::new();
        let mut per_bb_copy_bytes: Vec<HashMap<(String, u32), (u64, u32)>> =
            vec![HashMap::new(); bbs.len()];

        for (u, &bb) in bbs.iter().enumerate() {
            if !loop_info.in_loop[u] {
                continue;
            }
            let is_innermost = loop_info.in_innermost[u];

            // 1. Bounds checks left inside loops.
            unsafe {
                let term = LLVMGetBasicBlockTerminator(bb);
                if !term.is_null()
                    && matches!(LLVMGetInstructionOpcode(term), LLVMOpcode::LLVMUncondBr | LLVMOpcode::LLVMCondBr)
                    && LLVMGetNumSuccessors(term) == 2
                {
                    let has_trap_target = (0..2).any(|s_idx| is_trap_block(LLVMGetSuccessor(term, s_idx)));
                    let cond = if LLVMGetNumOperands(term) > 0 {
                        LLVMGetOperand(term, 0)
                    } else {
                        std::ptr::null_mut()
                    };
                    if has_trap_target && !is_ptr_null_check(cond) {
                        let loc = inst_debug_loc(term, &user_files)
                            .or_else(|| inst_debug_loc(cond, &user_files));
                        if let Some((file, line, col)) = loc
                            && (mode.include_std || user_files.contains(&file))
                        {
                            let src_line = source_line_text(&source_lines, &file, line);
                            let is_assert_line = src_line.is_some_and(is_assert_source_line);
                            if !is_assert_line {
                                let fn_name = lookup_fn_name(&fn_ranges, &file, line);
                                let reason = if is_innermost {
                                    "bounds check survived inside innermost loop".to_string()
                                } else {
                                    "bounds check survived inside outer loop".to_string()
                                };
                                let key = (file.clone(), line, col, "bounds-check", reason.clone());
                                if seen.insert(key) {
                                    findings.push(OptRemark {
                                        file,
                                        line,
                                        col,
                                        fn_name,
                                        kind: "bounds-check",
                                        pass: "ks-bounds",
                                        reason,
                                        hint: Some(
                                            "index is not provably < len; iterate the slice or bound the loop by len"
                                                .to_string(),
                                        ),
                                    });
                                }
                            }
                        }
                    }
                }
            }

            // Walk instructions in `bb` for checks 2, 3, and 4.
            unsafe {
                let mut inst = LLVMGetFirstInstruction(bb);
                while !inst.is_null() {
                    let op = LLVMGetInstructionOpcode(inst);
                    if op == LLVMOpcode::LLVMCall || op == LLVMOpcode::LLVMInvoke {
                        let callee_val = LLVMGetCalledValue(inst);
                        let callee_raw = value_name(callee_val);
                        if !callee_raw.is_empty()
                            && let Some((file, line, col)) = inst_debug_loc(inst, &user_files)
                            && (mode.include_std || user_files.contains(&file))
                        {
                            let fn_name = lookup_fn_name(&fn_ranges, &file, line);

                            // 2. Allocations inside loops.
                            if is_allocator_callee(&callee_raw) {
                                let reason =
                                    format!("heap allocation (`{callee_raw}`) inside loop");
                                let key =
                                    (file.clone(), line, col, "alloc-in-loop", reason.clone());
                                if seen.insert(key) {
                                    findings.push(OptRemark {
                                        file: file.clone(),
                                        line,
                                        col,
                                        fn_name: fn_name.clone(),
                                        kind: "alloc-in-loop",
                                        pass: "ks-alloc",
                                        reason,
                                        hint: Some(
                                            "hoist the allocation out of the loop or reuse a buffer"
                                                .to_string(),
                                        ),
                                    });
                                }
                            }

                            // 4. Hidden copies: memcpy/memmove of aggregates > 64 bytes inside loops.
                            if (callee_raw.starts_with("llvm.memcpy.")
                                || callee_raw.starts_with("llvm.memmove.")
                                || callee_raw == "memcpy"
                                || callee_raw == "memmove")
                                && LLVMGetNumOperands(inst) >= 3
                            {
                                let len_op = LLVMGetOperand(inst, 2);
                                if !LLVMIsAConstantInt(len_op).is_null() {
                                    let bytes = LLVMConstIntGetZExtValue(len_op);
                                    if pre_opt_large_copies.contains_key(&(file.clone(), line)) {
                                        per_bb_copy_bytes[u]
                                            .entry((file.clone(), line))
                                            .and_modify(|(sum, c)| {
                                                *sum += bytes;
                                                *c = (*c).min(col);
                                            })
                                            .or_insert((bytes, col));
                                    }
                                    if bytes > 64 {
                                        reported_memcpy_lines.insert((file.clone(), line));
                                        let reason = format!(
                                            "aggregate copy ({bytes} bytes via memcpy) inside loop"
                                        );
                                        let key = (
                                            file.clone(),
                                            line,
                                            col,
                                            "copy-in-loop",
                                            reason.clone(),
                                        );
                                        if seen.insert(key) {
                                            findings.push(OptRemark {
                                                file: file.clone(),
                                                line,
                                                col,
                                                fn_name: fn_name.clone(),
                                                kind: "copy-in-loop",
                                                pass: "ks-copy",
                                                reason,
                                                hint: Some(
                                                    "pass by `inout` or slice to avoid copying a large aggregate each iteration"
                                                        .to_string(),
                                                ),
                                            });
                                        }
                                    }
                                }
                            }

                            // 3. Non-inlined calls inside innermost loops to KS functions
                            // (not std cold paths, not @cold fns, not runtime helpers).
                            if is_innermost
                                && !callee_raw.starts_with("llvm.")
                                && !callee_raw.starts_with("__ks_")
                                && !is_allocator_callee(&callee_raw)
                                && let Some(&def_ref) = defined_fns.get(&callee_raw)
                            {
                                let norm_callee = normalize_fn_name(&callee_raw);
                                let is_cold_attr = fn_has_enum_attr(def_ref, "cold");
                                let is_cold_or_std_cold = cold_fns.contains(&norm_callee)
                                    || is_cold_attr
                                    || (!user_ks_fns.contains(&norm_callee)
                                        && (callee_raw.contains("__grow")
                                            || callee_raw.contains("__rehash")
                                            || callee_raw.contains("_slow")));
                                if !is_cold_or_std_cold {
                                    let reason = format!(
                                        "non-inlined call to `{norm_callee}` inside innermost loop"
                                    );
                                    let key = (
                                        file.clone(),
                                        line,
                                        col,
                                        "call-in-loop",
                                        reason.clone(),
                                    );
                                    if seen.insert(key) {
                                        findings.push(OptRemark {
                                            file,
                                            line,
                                            col,
                                            fn_name,
                                            kind: "call-in-loop",
                                            pass: "ks-call",
                                            reason,
                                            hint: Some(
                                                "simplify or split the callee so LLVM can inline it, or hoist work out of the loop"
                                                    .to_string(),
                                            ),
                                        });
                                    }
                                }
                            }
                        }
                    } else if op == LLVMOpcode::LLVMStore
                        && !td.is_null()
                        && LLVMGetNumOperands(inst) >= 1
                        && let Some((file, line, col)) = inst_debug_loc(inst, &user_files)
                        && (mode.include_std || user_files.contains(&file))
                        && pre_opt_large_copies.contains_key(&(file.clone(), line))
                    {
                        let val = LLVMGetOperand(inst, 0);
                        if !val.is_null() {
                            let ty = LLVMTypeOf(val);
                            if !ty.is_null() && LLVMTypeIsSized(ty) != 0 {
                                let bytes = LLVMStoreSizeOfType(td, ty) as u64;
                                per_bb_copy_bytes[u]
                                    .entry((file, line))
                                    .and_modify(|(sum, c)| {
                                        *sum += bytes;
                                        *c = (*c).min(col);
                                    })
                                    .or_insert((bytes, col));
                            }
                        }
                    }
                    inst = LLVMGetNextInstruction(inst);
                }
            }
        }

        // 4b. Expanded aggregate copies (> 64 bytes) whose memcpy/aggregate store was lowered
        // by LLVM into scalar or vector stores inside a qualifying loop.
        for loop_blocks in &loop_info.qualifying_loops {
            let mut loop_totals: HashMap<(String, u32), (u64, u32)> = HashMap::new();
            for &b in loop_blocks {
                for ((file, line), &(bytes, col)) in &per_bb_copy_bytes[b] {
                    loop_totals
                        .entry((file.clone(), *line))
                        .and_modify(|(sum, c)| {
                            *sum += bytes;
                            *c = (*c).min(col);
                        })
                        .or_insert((bytes, col));
                }
            }
            for ((file, line), (sum_bytes, col)) in loop_totals {
                if reported_memcpy_lines.contains(&(file.clone(), line)) {
                    continue;
                }
                if sum_bytes > 64
                    && let Some(&orig_bytes) = pre_opt_large_copies.get(&(file.clone(), line))
                {
                    let reported_bytes = sum_bytes.min(orig_bytes);
                    let fn_name = lookup_fn_name(&fn_ranges, &file, line);
                    let reason = format!("aggregate copy ({reported_bytes} bytes) inside loop");
                    let key = (file.clone(), line, col, "copy-in-loop", reason.clone());
                    if seen.insert(key) {
                        findings.push(OptRemark {
                            file,
                            line,
                            col,
                            fn_name,
                            kind: "copy-in-loop",
                            pass: "ks-copy",
                            reason,
                            hint: Some(
                                "pass by `inout` or slice to avoid copying a large aggregate each iteration"
                                    .to_string(),
                            ),
                        });
                    }
                }
            }
        }
    }

    findings
}
