use std::path::Path;

use ariadne::{Color, Label, Report, ReportKind, Source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ErrorFormat {
    #[default]
    Human,
    Json,
}

impl ErrorFormat {
    pub(crate) fn parse(val: &str) -> Result<Self, String> {
        match val {
            "human" => Ok(Self::Human),
            "json" => Ok(Self::Json),
            other => Err(format!(
                "unknown --error-format `{other}` (expected `human` or `json`)"
            )),
        }
    }
}

fn offset_to_line_col(src: &str, offset: usize) -> (usize, usize) {
    let mut clamped = offset.min(src.len());
    while clamped > 0 && !src.is_char_boundary(clamped) {
        clamped -= 1;
    }
    let mut line = 1usize;
    let mut col = 1usize;
    for ch in src[..clamped].chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

fn format_span_json(src: &str, span: ks_syntax::Span) -> String {
    let (line_start, col_start) = offset_to_line_col(src, span.start);
    let (line_end, col_end) = offset_to_line_col(src, span.end);
    format!(
        "{{\"start\":{},\"end\":{},\"line_start\":{},\"col_start\":{},\"line_end\":{},\"col_end\":{}}}",
        span.start, span.end, line_start, col_start, line_end, col_end
    )
}

pub(crate) fn format_diagnostic_json(
    path: &str,
    src: Option<&str>,
    code: &str,
    message: &str,
    hint: Option<&str>,
    span: Option<ks_syntax::Span>,
    fixes: &[ks_syntax::Fix],
) -> String {
    use ks_syntax::json_escape;
    let mut out = String::from("{\"severity\":\"error\"");
    out.push_str(&format!(",\"code\":{}", json_escape(code)));
    out.push_str(&format!(",\"message\":{}", json_escape(message)));
    match hint {
        Some(h) => out.push_str(&format!(",\"hint\":{}", json_escape(h))),
        None => out.push_str(",\"hint\":null"),
    }
    out.push_str(&format!(",\"topic\":{}", ks_syntax::error_topic(code).map_or("null".into(), json_escape)));
    out.push_str(&format!(",\"file\":{}", json_escape(path)));
    match (src, span) {
        (Some(s), Some(sp)) => out.push_str(&format!(",\"span\":{}", format_span_json(s, sp))),
        _ => out.push_str(",\"span\":null"),
    }
    out.push_str(",\"fixes\":[");
    for (fi, fix) in fixes.iter().enumerate() {
        if fi > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            "{{\"label\":{},\"applicability\":{},\"edits\":[",
            json_escape(&fix.label),
            json_escape(fix.applicability.as_str())
        ));
        for (ei, edit) in fix.edits.iter().enumerate() {
            if ei > 0 {
                out.push(',');
            }
            let edit_span = match src {
                Some(s) => format_span_json(s, edit.span),
                None => format!(
                    "{{\"start\":{},\"end\":{},\"line_start\":1,\"col_start\":1,\"line_end\":1,\"col_end\":1}}",
                    edit.span.start, edit.span.end
                ),
            };
            out.push_str(&format!(
                "{{\"span\":{},\"replacement\":{},\"label\":{}}}",
                edit_span,
                json_escape(&edit.replacement),
                json_escape(&edit.label)
            ));
        }
        out.push_str("]}");
    }
    out.push_str("]}");
    out
}

fn byte_to_char_offset(src: &str, offset: usize) -> usize {
    let mut clamped = offset.min(src.len());
    while clamped > 0 && !src.is_char_boundary(clamped) {
        clamped -= 1;
    }
    src[..clamped].chars().count()
}

#[allow(clippy::too_many_arguments)]
fn emit_diagnostic(
    error_format: ErrorFormat,
    path: &str,
    src: &str,
    code: &str,
    message: &str,
    hint: Option<&str>,
    topic: Option<&str>,
    span: ks_syntax::Span,
    fixes: &[ks_syntax::Fix],
) {
    if error_format == ErrorFormat::Json {
        eprintln!(
            "{}",
            format_diagnostic_json(path, Some(src), code, message, hint, Some(span), fixes)
        );
        return;
    }
    let char_len = src.chars().count();
    let range = if char_len == 0 {
        0..0
    } else {
        let start = byte_to_char_offset(src, span.start).min(char_len - 1);
        let end = byte_to_char_offset(src, span.end)
            .max(start + 1)
            .min(char_len);
        start..end
    };
    let mut builder = Report::build(ReportKind::Error, (path, range.clone()))
        .with_code(code)
        .with_message(message)
        .with_label(
            Label::new((path, range))
                .with_message(message)
                .with_color(Color::Red),
        );
    if let Some(h) = hint {
        builder = builder.with_help(h);
    }
    if let Some(t) = topic {
        builder = builder.with_note(format!("read `ksc doc {t}`"));
    }
    let _ = builder.finish().eprint((path, Source::from(src)));
}

/// Resolves a byte span inside the concatenated builtin prelude back to its
/// `(std_file_name, std_file_source, local_span)` so human and JSON diagnostics
/// report the exact `std/*.ks:line:col` location.
pub(crate) fn resolve_prelude_span(
    span: ks_syntax::Span,
) -> Option<(&'static str, &'static str, ks_syntax::Span)> {
    let mut offset = ks_sema::STD_START;
    for (idx, &(name, src)) in ks_sema::prelude_files().iter().enumerate() {
        if idx > 0 {
            offset += 1; // '\n' separator inserted by prelude_source()
        }
        let end = offset + src.len();
        if span.start >= offset && span.start <= end {
            let local_start = span.start - offset;
            let local_end = span.end.saturating_sub(offset).min(src.len());
            return Some((name, src, ks_syntax::Span::new(local_start, local_end)));
        }
        offset = end;
    }
    None
}

pub(crate) fn emit_mir_error(
    error_format: ErrorFormat,
    file_sources: &[(String, String)],
    e: ks_mir::MirError,
) -> String {
    match e {
        ks_mir::MirError::Program(all) => emit_module_errors(error_format, file_sources, &all),
        ks_mir::MirError::Internal(e) => e,
    }
}

/// An error and the text of its file.
pub(crate) struct Diagnostic<'a> {
    pub(crate) path: &'a str,
    pub(crate) src: Option<&'a str>,
    pub(crate) code: &'a str,
    pub(crate) message: &'a str,
    pub(crate) hint: Option<&'a str>,
    pub(crate) span: Option<ks_syntax::Span>,
    pub(crate) fixes: &'a [ks_syntax::Fix],
}

impl<'a> Diagnostic<'a> {
    pub(crate) fn of_load_error(e: &'a ks_sema::LoadError) -> Self {
        Diagnostic {
            path: &e.file_path,
            src: e.src.as_deref(),
            code: e.code,
            message: &e.message,
            hint: e.hint.as_deref(),
            span: e.span,
            fixes: &e.fixes,
        }
    }

    pub(crate) fn of_module_error(e: &'a ks_sema::ModuleError, file_sources: &'a [(String, String)]) -> Self {
        let (path, src, span) = match e.mod_idx.and_then(|idx| file_sources.get(idx)) {
            Some((path, src)) => (path.as_str(), Some(src.as_str()), Some(e.span)),
            None => match resolve_prelude_span(e.span) {
                Some((path, src, span)) => (path, Some(src), Some(span)),
                None => ("<prelude>", None, None),
            },
        };
        Diagnostic { path, src, code: e.code, message: &e.message, hint: e.hint.as_deref(), span, fixes: &e.fixes }
    }
}

/// More errors than this are only counted for a reader. A program gets them all with `json`.
const MAX_SHOWN: usize = 50;

pub(crate) fn emit_module_errors(
    error_format: ErrorFormat,
    file_sources: &[(String, String)],
    all: &[ks_sema::ModuleError],
) -> String {
    emit_all(error_format, all.iter().map(|e| Diagnostic::of_module_error(e, file_sources)))
}

/// Prints the errors, except for text without a place in a source, which is the result.
pub(crate) fn emit_all<'a>(error_format: ErrorFormat, all: impl ExactSizeIterator<Item = Diagnostic<'a>>) -> String {
    let is_json = error_format == ErrorFormat::Json;
    let shown = if is_json { all.len() } else { MAX_SHOWN };
    let rest = all.len().saturating_sub(shown);
    let mut without_place = Vec::new();
    // A topic is named once.
    let mut named = std::collections::BTreeSet::new();
    for d in all.take(shown) {
        match (d.src, d.span) {
            (Some(src), Some(span)) => {
                let topic = ks_syntax::error_topic(d.code).filter(|t| named.insert(*t));
                emit_diagnostic(error_format, d.path, src, d.code, d.message, d.hint, topic, span, d.fixes)
            }
            _ if is_json => {
                eprintln!("{}", format_diagnostic_json(d.path, None, d.code, d.message, d.hint, None, d.fixes));
            }
            _ => without_place.push(format!("[{}] {}", d.code, d.message)),
        }
    }
    if rest > 0 {
        eprintln!("and {rest} more error{}", if rest == 1 { "" } else { "s" });
    }
    without_place.join("\n")
}

pub(crate) fn print_time_report(
    input: &Path,
    load_parse: std::time::Duration,
    sema: ks_sema::SemaTimings,
    mir: std::time::Duration,
    cg: &ks_codegen::CodegenTimings,
    link_dur: std::time::Duration,
    total: std::time::Duration,
) {
    let total_ms = total.as_secs_f64() * 1000.0;
    let pct = |d: std::time::Duration| -> f64 {
        if total_ms > 0.0 {
            (d.as_secs_f64() * 1000.0 / total_ms) * 100.0
        } else {
            0.0
        }
    };
    eprintln!("=== ksc time report ({}) ===", input.display());
    eprintln!("{:<28} {:>10} {:>7}", "Phase", "Time (ms)", "%");
    let rows: [(&str, std::time::Duration); 8] = [
        ("module loading + parsing", load_parse),
        ("semantic check", sema.semantic_check),
        ("monomorphization", sema.monomorphization),
        ("MIR and proofs", mir),
        ("LLVM IR generation", cg.ir_gen),
        ("LLVM optimization pipeline", cg.llvm_opt),
        ("object emission", cg.obj_emit),
        ("linking (clang)", link_dur),
    ];
    for (name, dur) in rows {
        eprintln!("{:<28} {:>10.1} {:>6.1}%", name, dur.as_secs_f64() * 1000.0, pct(dur));
    }
    eprintln!("{:<28} {:>10.1} {:>6.1}%", "total", total_ms, 100.0);
    if cg.modules > 1 {
        let (modules, threads, wall) = (cg.modules, cg.threads, cg.wall.as_secs_f64() * 1000.0);
        eprintln!("The three phases of LLVM are sums over {modules} modules on {threads} threads. All of it took {wall:.1} ms.");
        eprintln!("The objects of {} modules are from an earlier build.", cg.reused);
    }
    eprintln!();
    eprintln!("Top {} largest LLVM IR functions (pre-opt):", cg.largest_fns.len());
    for (i, (name, count)) in cg.largest_fns.iter().enumerate() {
        eprintln!("  {:>2}. {:>6} insts  {}", i + 1, count, name);
    }
}

pub(crate) fn print_why_slow_report(input: &Path, remarks: &[ks_codegen::OptRemark]) {
    eprintln!("=== ksc --why-slow ({}) ===", input.display());
    if remarks.is_empty() {
        eprintln!("(no missed/analysis optimization remarks)");
        return;
    }
    let mut cur_fn: Option<&str> = None;
    for r in remarks {
        if cur_fn != Some(r.fn_name.as_str()) {
            eprintln!("[{}]", r.fn_name);
            cur_fn = Some(r.fn_name.as_str());
        }
        if let Some(hint) = &r.hint {
            eprintln!(
                "  {}:{}:{}  {}  {}  {}  (hint: {})",
                r.file, r.line, r.col, r.fn_name, r.pass, r.reason, hint
            );
        } else {
            eprintln!(
                "  {}:{}:{}  {}  {}  {}",
                r.file, r.line, r.col, r.fn_name, r.pass, r.reason
            );
        }
    }
}

/// Lists the accesses that need a runtime check, one per line, on stdout. Without `all` only those
/// outside of the standard library. Those with `checked` in the program are only counted.
pub(crate) fn print_unproven(
    error_format: ErrorFormat,
    file_sources: &[(String, String)],
    hir: &ks_sema::HirModule,
    list: &[ks_mir::UnprovenAccess],
    all: bool,
) {
    use ks_syntax::json_escape;
    let mut lines = std::collections::BTreeSet::new();
    let mut meant = std::collections::BTreeSet::new();
    for u in list {
        let f = &hir.functions[u.fn_id];
        let (path, src, span) = match f.mod_idx.and_then(|i| file_sources.get(i)) {
            Some((path, src)) => (path.as_str(), src.as_str(), u.span),
            None => match resolve_prelude_span(u.span) {
                Some(found) if all => found,
                _ => continue,
            },
        };
        let (line, col) = offset_to_line_col(src, span.start);
        // The module after `use` is joined with `\` there, and the argument may have `/`.
        let path = if cfg!(windows) { path.replace('\\', "/") } else { path.to_string() };
        // Instances of a generic function have the same accesses.
        let lines = if u.is_meant { &mut meant } else { &mut lines };
        lines.insert((path, line, col, u.kind, u.missing.as_str(), u.note));
    }
    for (path, line, col, kind, missing, note) in &lines {
        if error_format == ErrorFormat::Json {
            let note = note.map_or("null".into(), json_escape);
            println!(
                "{{\"file\":{},\"line\":{line},\"col\":{col},\"kind\":\"{kind}\",\"missing\":{},\"note\":{note}}}",
                json_escape(path),
                json_escape(missing)
            );
        } else {
            let note = note.map_or(String::new(), |n| format!("  ({n})"));
            println!("{path}:{line}:{col}: {kind}: cannot prove `{missing}`{note}");
        }
    }
    if error_format == ErrorFormat::Human {
        let meant = match meant.len() {
            0 => String::new(),
            n => format!(", and {n} with `checked`"),
        };
        println!("runtime checks left: {}{meant}", lines.len());
    }
}
