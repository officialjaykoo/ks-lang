//! `ksc`, the KS-Lang compiler driver.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use ariadne::{Color, Label, Report, ReportKind, Source};

const USAGE: &str = "\
usage:
  ksc build <file.ks> [-o <exe>] [-L <dir>] [-l <lib>] [-g|-g1] [--target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4>] [--emit-llvm] [--count-allocs] [--time-report] [--why-slow[=all,verbose]] [--why-slow-json <path>] [--error-format=human|json]  compile a .ks file to a native executable
  ksc run <file.ks> [-L <dir>] [-l <lib>] [-g|-g1] [--target-cpu=<...>] [--count-allocs] [--time-report] [--why-slow[=all,verbose]] [--why-slow-json <path>] [--error-format=human|json] [-- args...]                                                    compile and run a .ks file
  ksc test <file.ks> [-L <dir>] [-l <lib>] [-g|-g1] [--target-cpu=<...>] [--time-report] [--error-format=human|json]                                                                                                                                      compile and run all @test functions
  ksc check <file.ks> [-L <dir>] [--emit-mir] [--error-format=human|json]                                                                                      parse and type-check a .ks file (optionally dump verified MIR)
  ksc fix <file.ks> [--dry-run] [--maybe-incorrect] [--error-format=human|json]                                                                                apply machine-applicable diagnostic fixes
  ksc explain <code>                                                  explain a compiler error code (e.g. E0011)
  ksc version                                                         print ksc and LLVM versions
  ksc smoke -o <exe> [--emit-llvm]                                    build the toolchain smoke program
  ksc help                                                            show this text

environment:
  KS_CC   C compiler driver used to link (default: clang)";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build(&args[1..]),
        Some("run") => run_cmd(&args[1..]),
        Some("test") => test_cmd(&args[1..]),
        Some("check") => check_cmd(&args[1..]),
        Some("fix") => fix_cmd(&args[1..]),
        Some("explain") => explain_cmd(&args[1..]),
        Some("version" | "--version" | "-V") => {
            print_version();
            Ok(())
        }
        Some("smoke") => smoke(&args[1..]),
        Some("help" | "--help" | "-h") | None => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("error: {msg}");
            }
            ExitCode::FAILURE
        }
    }
}

fn print_version() {
    let (major, minor, patch) = ks_codegen::llvm_version();
    println!(
        "ksc {} (LLVM {major}.{minor}.{patch}, host {})",
        env!("CARGO_PKG_VERSION"),
        ks_codegen::host_triple()
    );
}

fn explain_cmd(args: &[String]) -> Result<(), String> {
    let Some(code) = args.first() else {
        return Err("missing error code (try `ksc explain E0011` or `ksc explain --list`)".into());
    };
    if code == "--list" {
        let markdown = args.iter().any(|a| a == "--markdown");
        if markdown {
            println!("# KS-Lang Error Code Index\n");
            println!("Run `ksc explain <code>` from the CLI to view any page, or `ksc explain --list` to list all codes.\n");
            println!("| Code | Title |");
            println!("| --- | --- |");
            for info in ks_syntax::ERROR_CATALOG {
                println!("| [{}]({}.md) | {} |", info.code, info.code, info.title);
            }
        } else {
            for info in ks_syntax::ERROR_CATALOG {
                println!("{}: {}", info.code, info.title);
            }
        }
        return Ok(());
    }
    let Some(info) = ks_syntax::lookup_error(code) else {
        return Err(format!(
            "unknown error code `{code}` (run `ksc explain --list` to see all codes)"
        ));
    };
    println!("{}", info.explanation.trim_end());
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ErrorFormat {
    #[default]
    Human,
    Json,
}

impl ErrorFormat {
    fn parse(val: &str) -> Result<Self, String> {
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

fn format_diagnostic_json(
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
    let _ = builder.finish().eprint((path, Source::from(src)));
}

/// Resolves a byte span inside the concatenated builtin prelude back to its
/// `(std_file_name, std_file_source, local_span)` so human and JSON diagnostics
/// report the exact `std/*.ks:line:col` location.
fn resolve_prelude_span(
    span: ks_syntax::Span,
) -> Option<(&'static str, &'static str, ks_syntax::Span)> {
    let mut offset = 0usize;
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

fn emit_module_error(
    error_format: ErrorFormat,
    file_sources: &[(String, String)],
    e: &ks_sema::ModuleError,
) -> String {
    if let Some(idx) = e.mod_idx
        && let Some((path, src)) = file_sources.get(idx)
    {
        emit_diagnostic(
            error_format,
            path,
            src,
            e.code,
            &e.message,
            e.hint.as_deref(),
            e.span,
            &e.fixes,
        );
        return String::new();
    }
    if let Some((std_path, std_src, local_span)) = resolve_prelude_span(e.span) {
        emit_diagnostic(
            error_format,
            std_path,
            std_src,
            e.code,
            &e.message,
            e.hint.as_deref(),
            local_span,
            &e.fixes,
        );
        return String::new();
    }
    if error_format == ErrorFormat::Json {
        eprintln!(
            "{}",
            format_diagnostic_json(
                "<prelude>",
                None,
                e.code,
                &e.message,
                e.hint.as_deref(),
                None,
                &e.fixes,
            )
        );
        return String::new();
    }
    format!("[{}] {}", e.code, e.message)
}

#[derive(Default)]
struct LinkOpts {
    lib_dirs: Vec<String>,
    libs: Vec<String>,
    uses_par_pool: bool,
    keep_debug_info: bool,
}

fn print_time_report(
    input: &Path,
    load_parse: std::time::Duration,
    sema: ks_sema::SemaTimings,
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
    let rows: [(&str, std::time::Duration); 7] = [
        ("module loading + parsing", load_parse),
        ("semantic check", sema.semantic_check),
        ("monomorphization", sema.monomorphization),
        ("LLVM IR generation", cg.ir_gen),
        ("LLVM optimization pipeline", cg.llvm_opt),
        ("object emission", cg.obj_emit),
        ("linking (clang)", link_dur),
    ];
    for (name, dur) in rows {
        eprintln!("{:<28} {:>10.1} {:>6.1}%", name, dur.as_secs_f64() * 1000.0, pct(dur));
    }
    eprintln!("{:<28} {:>10.1} {:>6.1}%", "total", total_ms, 100.0);
    eprintln!();
    eprintln!("Top {} largest LLVM IR functions (pre-opt):", cg.largest_fns.len());
    for (i, (name, count)) in cg.largest_fns.iter().enumerate() {
        eprintln!("  {:>2}. {:>6} insts  {}", i + 1, count, name);
    }
}

fn print_why_slow_report(input: &Path, remarks: &[ks_codegen::OptRemark]) {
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

#[allow(clippy::too_many_arguments)]
fn compile_file(
    input: &Path,
    exe: &Path,
    emit_llvm: bool,
    test_mode: bool,
    count_allocs: bool,
    sort_dispatch: bool,
    time_report: bool,
    debug: ks_codegen::DebugInfoLevel,
    why_slow: ks_codegen::WhySlowMode,
    why_slow_json: Option<&Path>,
    target_cpu: ks_codegen::TargetCpu,
    use_mir: bool,
    error_format: ErrorFormat,
    link_opts: &LinkOpts,
) -> Result<Vec<(String, String, usize)>, String> {
    let t_total = time_report.then(std::time::Instant::now);
    let obj = exe.with_extension("o");
    let loaded = match ks_sema::load_program(input) {
        Ok(files) => files,
        Err(e) => {
            if let (Some(src), Some(span)) = (e.src.as_deref(), e.span) {
                emit_diagnostic(
                    error_format,
                    &e.file_path,
                    src,
                    e.code,
                    &e.message,
                    e.hint.as_deref(),
                    span,
                    &e.fixes,
                );
                return Err(String::new());
            }
            if error_format == ErrorFormat::Json {
                eprintln!(
                    "{}",
                    format_diagnostic_json(
                        &e.file_path,
                        None,
                        e.code,
                        &e.message,
                        e.hint.as_deref(),
                        None,
                        &e.fixes,
                    )
                );
                return Err(String::new());
            }
            return Err(format!("[{}] {}", e.code, e.message));
        }
    };
    let (source_mods, file_sources) = ks_sema::into_source_modules(loaded);
    let load_parse_dur = t_total.map(|t| t.elapsed());

    let (hir, sema_timings) = if time_report {
        match ks_sema::check_modules_timed(&source_mods) {
            Ok((h, t)) => (h, Some(t)),
            Err(e) => return Err(emit_module_error(error_format, &file_sources, &e)),
        }
    } else {
        match ks_sema::check_modules(&source_mods) {
            Ok(h) => (h, None),
            Err(e) => return Err(emit_module_error(error_format, &file_sources, &e)),
        }
    };

    let mod_name = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ks_module");
    let effective_why_slow = if why_slow.is_enabled() {
        why_slow
    } else if why_slow_json.is_some() {
        ks_codegen::WhySlowMode {
            enabled: true,
            include_std: false,
            verbose: false,
        }
    } else {
        ks_codegen::WhySlowMode::OFF
    };
    let enable_mir = use_mir || env::var_os("KS_MIR").is_some_and(|v| v == "1");
    let mir_mod = if enable_mir {
        let m = ks_mir::lower_module(&hir);
        if let Err(errs) = ks_mir::verify_module(&m) {
            let msg = errs
                .into_iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            return Err(msg);
        }
        Some(m)
    } else {
        None
    };
    let output = ks_codegen::emit_module_with_mir(
        &hir,
        mir_mod.as_ref(),
        mod_name,
        &obj,
        test_mode,
        test_mode || count_allocs,
        sort_dispatch,
        time_report,
        debug,
        effective_why_slow,
        target_cpu,
        &file_sources,
    )
    .map_err(|e| e.to_string())?;
    if emit_llvm {
        let ll = exe.with_extension("ll");
        std::fs::write(&ll, output.ir).map_err(|e| format!("writing {}: {e}", ll.display()))?;
    }
    let mut all_libs = hir.link_libs.clone();
    for l in &link_opts.libs {
        if !all_libs.contains(l) {
            all_libs.push(l.clone());
        }
    }
    let merged = LinkOpts {
        lib_dirs: link_opts.lib_dirs.clone(),
        libs: all_libs,
        uses_par_pool: hir.uses_par_pool,
        keep_debug_info: debug != ks_codegen::DebugInfoLevel::None,
    };
    let t_link = time_report.then(std::time::Instant::now);
    link(&obj, exe, &merged)?;
    if let (Some(total_start), Some(load_parse), Some(sema_t), Some(cg_t), Some(link_start)) =
        (t_total, load_parse_dur, sema_timings, output.timings.as_ref(), t_link)
    {
        let link_dur = link_start.elapsed();
        let total_dur = total_start.elapsed();
        print_time_report(input, load_parse, sema_t, cg_t, link_dur, total_dur);
    }
    if why_slow.is_enabled() {
        print_why_slow_report(input, &output.remarks);
    }
    if let Some(json_path) = why_slow_json {
        let json = ks_codegen::format_remarks_json(&output.remarks);
        std::fs::write(json_path, json)
            .map_err(|e| format!("writing {}: {e}", json_path.display()))?;
    }
    let ref_summary = if test_mode {
        hir.reference_checks
            .iter()
            .map(|c| {
                (
                    c.fast_name.clone(),
                    c.ref_name.clone(),
                    ks_codegen::reference_case_count(c),
                )
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(ref_summary)
}

fn build(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut emit_llvm = false;
    let mut count_allocs = false;
    let mut sort_dispatch = true;
    let mut time_report = false;
    let mut debug = ks_codegen::DebugInfoLevel::None;
    let mut why_slow = ks_codegen::WhySlowMode::OFF;
    let mut why_slow_json: Option<PathBuf> = None;
    let mut target_cpu = ks_codegen::TargetCpu::Native;
    let mut use_mir = false;
    let mut error_format = ErrorFormat::Human;
    let mut link_opts = LinkOpts::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" => out = Some(it.next().ok_or("`-o` needs a path")?.into()),
            "-L" => link_opts.lib_dirs.push(it.next().ok_or("`-L` needs a directory")?.clone()),
            "-l" => link_opts.libs.push(it.next().ok_or("`-l` needs a library name")?.clone()),
            "-g" => debug = ks_codegen::DebugInfoLevel::Full,
            "-g1" => debug = ks_codegen::DebugInfoLevel::LinesOnly,
            "--emit-llvm" => emit_llvm = true,
            "--mir" => use_mir = true,
            "--count-allocs" => count_allocs = true,
            "--no-sort-dispatch" => sort_dispatch = false,
            "--time-report" => time_report = true,
            "--target-cpu" => {
                let v = it.next().ok_or("`--target-cpu` needs a value")?;
                target_cpu = ks_codegen::TargetCpu::parse_flag(v)?;
            }
            s if s.starts_with("--target-cpu=") => {
                target_cpu = ks_codegen::TargetCpu::parse_flag(&s["--target-cpu=".len()..])?;
            }
            "--why-slow-json" => {
                let p: PathBuf = it.next().ok_or("`--why-slow-json` needs a path")?.into();
                why_slow_json = Some(p);
            }
            "--error-format" => {
                let v = it.next().ok_or("`--error-format` needs `human` or `json`")?;
                error_format = ErrorFormat::parse(v)?;
            }
            s if s.starts_with("--error-format=") => {
                error_format = ErrorFormat::parse(&s["--error-format=".len()..])?;
            }
            s if s == "--why-slow" || s.starts_with("--why-slow=") => {
                why_slow = ks_codegen::WhySlowMode::parse_flag(s)?;
            }
            s if s.starts_with("-L") => link_opts.lib_dirs.push(s[2..].to_string()),
            s if s.starts_with("-l") => link_opts.libs.push(s[2..].to_string()),
            s if s.starts_with('-') => return Err(format!("unknown flag `{s}`")),
            path => {
                if input.is_some() {
                    return Err(format!("unexpected extra input `{path}`"));
                }
                input = Some(PathBuf::from(path));
            }
        }
    }

    let input = input.ok_or("missing input `.ks` file")?;
    let exe = out.unwrap_or_else(|| {
        if cfg!(windows) {
            input.with_extension("exe")
        } else {
            input.with_extension("")
        }
    });
    let _ = compile_file(
        &input,
        &exe,
        emit_llvm,
        false,
        count_allocs,
        sort_dispatch,
        time_report,
        debug,
        why_slow,
        why_slow_json.as_deref(),
        target_cpu,
        use_mir,
        error_format,
        &link_opts,
    )?;
    Ok(())
}

fn run_cmd(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut count_allocs = false;
    let mut sort_dispatch = true;
    let mut time_report = false;
    let mut debug = ks_codegen::DebugInfoLevel::None;
    let mut why_slow = ks_codegen::WhySlowMode::OFF;
    let mut why_slow_json: Option<PathBuf> = None;
    let mut target_cpu = ks_codegen::TargetCpu::Native;
    let mut use_mir = false;
    let mut error_format = ErrorFormat::Human;
    let mut link_opts = LinkOpts::default();
    let mut prog_args: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--" {
            prog_args.extend_from_slice(&args[i + 1..]);
            break;
        } else if input.is_some()
            && !arg.starts_with("-L")
            && !arg.starts_with("-l")
            && arg != "-g"
            && arg != "-g1"
            && arg != "--count-allocs"
            && arg != "--no-sort-dispatch"
            && arg != "--time-report"
            && arg != "--target-cpu"
            && !arg.starts_with("--target-cpu=")
            && arg != "--why-slow"
            && !arg.starts_with("--why-slow=")
            && arg != "--why-slow-json"
            && arg != "--error-format"
            && !arg.starts_with("--error-format=")
        {
            prog_args.extend_from_slice(&args[i..]);
            break;
        }
        match arg {
            "-g" => {
                debug = ks_codegen::DebugInfoLevel::Full;
            }
            "-g1" => {
                debug = ks_codegen::DebugInfoLevel::LinesOnly;
            }
            "--mir" => {
                use_mir = true;
            }
            "--count-allocs" => {
                count_allocs = true;
            }
            "--no-sort-dispatch" => {
                sort_dispatch = false;
            }
            "--time-report" => {
                time_report = true;
            }
            "--target-cpu" => {
                i += 1;
                let v = args.get(i).ok_or("`--target-cpu` needs a value")?;
                target_cpu = ks_codegen::TargetCpu::parse_flag(v)?;
            }
            s if s.starts_with("--target-cpu=") => {
                target_cpu = ks_codegen::TargetCpu::parse_flag(&s["--target-cpu=".len()..])?;
            }
            "--why-slow-json" => {
                i += 1;
                let p: PathBuf = args
                    .get(i)
                    .ok_or("`--why-slow-json` needs a path")?
                    .into();
                why_slow_json = Some(p);
            }
            "--error-format" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("`--error-format` needs `human` or `json`")?;
                error_format = ErrorFormat::parse(v)?;
            }
            s if s.starts_with("--error-format=") => {
                error_format = ErrorFormat::parse(&s["--error-format=".len()..])?;
            }
            s if s == "--why-slow" || s.starts_with("--why-slow=") => {
                why_slow = ks_codegen::WhySlowMode::parse_flag(s)?;
            }
            "-L" => {
                i += 1;
                link_opts
                    .lib_dirs
                    .push(args.get(i).ok_or("`-L` needs a directory")?.clone());
            }
            "-l" => {
                i += 1;
                link_opts
                    .libs
                    .push(args.get(i).ok_or("`-l` needs a library name")?.clone());
            }
            s if s.starts_with("-L") => link_opts.lib_dirs.push(s[2..].to_string()),
            s if s.starts_with("-l") => link_opts.libs.push(s[2..].to_string()),
            path => {
                input = Some(PathBuf::from(path));
            }
        }
        i += 1;
    }
    let input = input.ok_or("missing input `.ks` file")?;
    let tmp_dir = env::temp_dir().join(format!("ksc_run_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("creating temp dir: {e}"))?;
    let exe = tmp_dir.join(if cfg!(windows) { "prog.exe" } else { "prog" });
    let _ = compile_file(
        &input,
        &exe,
        false,
        false,
        count_allocs,
        sort_dispatch,
        time_report,
        debug,
        why_slow,
        why_slow_json.as_deref(),
        target_cpu,
        use_mir,
        error_format,
        &link_opts,
    )?;
    let status = Command::new(&exe)
        .args(&prog_args)
        .status()
        .map_err(|e| format!("running {}: {e}", exe.display()))?;
    let _ = std::fs::remove_dir_all(&tmp_dir);
    if status.success() {
        Ok(())
    } else {
        Err(format!("program exited with {status}"))
    }
}

fn test_cmd(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut time_report = false;
    let mut debug = ks_codegen::DebugInfoLevel::None;
    let mut target_cpu = ks_codegen::TargetCpu::Native;
    let mut use_mir = false;
    let mut error_format = ErrorFormat::Human;
    let mut link_opts = LinkOpts::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-L" => link_opts.lib_dirs.push(it.next().ok_or("`-L` needs a directory")?.clone()),
            "-l" => link_opts.libs.push(it.next().ok_or("`-l` needs a library name")?.clone()),
            "-g" => debug = ks_codegen::DebugInfoLevel::Full,
            "-g1" => debug = ks_codegen::DebugInfoLevel::LinesOnly,
            "--mir" => use_mir = true,
            "--time-report" => time_report = true,
            "--target-cpu" => {
                let v = it.next().ok_or("`--target-cpu` needs a value")?;
                target_cpu = ks_codegen::TargetCpu::parse_flag(v)?;
            }
            s if s.starts_with("--target-cpu=") => {
                target_cpu = ks_codegen::TargetCpu::parse_flag(&s["--target-cpu=".len()..])?;
            }
            "--error-format" => {
                let v = it.next().ok_or("`--error-format` needs `human` or `json`")?;
                error_format = ErrorFormat::parse(v)?;
            }
            s if s.starts_with("--error-format=") => {
                error_format = ErrorFormat::parse(&s["--error-format=".len()..])?;
            }
            s if s.starts_with("-L") => link_opts.lib_dirs.push(s[2..].to_string()),
            s if s.starts_with("-l") => link_opts.libs.push(s[2..].to_string()),
            s if s.starts_with('-') => return Err(format!("unknown flag `{s}`")),
            path => {
                if input.is_some() {
                    return Err(format!("unexpected extra input `{path}`"));
                }
                input = Some(PathBuf::from(path));
            }
        }
    }
    let input = input.ok_or("missing input `.ks` file")?;
    let tmp_dir = env::temp_dir().join(format!("ksc_test_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("creating temp dir: {e}"))?;
    let exe = tmp_dir.join(if cfg!(windows) { "tests.exe" } else { "tests" });
    let ref_checks = compile_file(
        &input,
        &exe,
        false,
        true,
        true,
        true,
        time_report,
        debug,
        ks_codegen::WhySlowMode::OFF,
        None,
        target_cpu,
        use_mir,
        error_format,
        &link_opts,
    )?;
    let status = Command::new(&exe)
        .status()
        .map_err(|e| format!("running tests {}: {e}", exe.display()))?;
    let mut any_failed = !status.success();

    for (check_idx, (fast_name, ref_name, num_cases)) in ref_checks.iter().enumerate() {
        let bulk = Command::new(&exe)
            .args(["--__ks-ref-all", &check_idx.to_string()])
            .status()
            .map_err(|e| format!("running @reference check {}: {e}", fast_name))?;
        if bulk.success() {
            continue;
        }
        any_failed = true;
        if bulk.code() == Some(2) {
            // Value mismatch already printed by the harness.
            continue;
        }
        // One or both sides aborted (panic/bounds/trap): isolate the first aborting case.
        let mut failing_case = None;
        for k in 0..*num_cases {
            let st = Command::new(&exe)
                .args([
                    "--__ks-ref-case",
                    &check_idx.to_string(),
                    &k.to_string(),
                    "0",
                ])
                .output()
                .map_err(|e| format!("isolating @reference case {k}: {e}"))?;
            if !st.status.success() {
                failing_case = Some(k);
                break;
            }
        }
        if let Some(k) = failing_case {
            let inp_out = Command::new(&exe)
                .args([
                    "--__ks-ref-case",
                    &check_idx.to_string(),
                    &k.to_string(),
                    "3",
                ])
                .output()
                .ok();
            let inputs = inp_out
                .and_then(|o| String::from_utf8(o.stdout).ok())
                .and_then(|s| {
                    s.lines()
                        .find_map(|l| l.strip_prefix("INPUTS:"))
                        .map(str::to_string)
                })
                .unwrap_or_else(|| format!("case #{k}"));
            let run_side = |side: &str| -> String {
                match Command::new(&exe)
                    .args([
                        "--__ks-ref-case",
                        &check_idx.to_string(),
                        &k.to_string(),
                        side,
                    ])
                    .output()
                {
                    Ok(o) if o.status.success() => String::from_utf8(o.stdout)
                        .ok()
                        .and_then(|s| {
                            s.lines()
                                .find_map(|l| l.strip_prefix("VALUE:"))
                                .map(str::to_string)
                        })
                        .unwrap_or_else(|| "<ok>".into()),
                    _ => "<aborted>".into(),
                }
            };
            let fast_str = run_side("1");
            let ref_str = run_side("2");
            println!("FAIL @reference: {fast_name} vs {ref_name}");
            println!("  inputs: {inputs}");
            println!("  {fast_name}: {fast_str}");
            println!("  {ref_name}: {ref_str}");
        } else {
            println!("FAIL @reference: {fast_name} vs {ref_name} (<aborted>)");
        }
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !any_failed {
        Ok(())
    } else if !status.success() {
        Err(format!("test suite failed with {status}"))
    } else {
        Err("@reference equivalence check failed".into())
    }
}

fn apply_fix_to_source(src: &str, fix: &ks_syntax::Fix) -> Option<String> {
    if fix.edits.is_empty() {
        return None;
    }
    let mut edits = fix.edits.clone();
    edits.sort_by(|a, b| {
        b.span
            .start
            .cmp(&a.span.start)
            .then_with(|| b.span.end.cmp(&a.span.end))
    });
    let mut out = src.to_string();
    let mut prev_start = usize::MAX;
    for edit in &edits {
        if edit.span.start > edit.span.end
            || edit.span.end > out.len()
            || edit.span.end > prev_start
            || !out.is_char_boundary(edit.span.start)
            || !out.is_char_boundary(edit.span.end)
        {
            return None;
        }
        out.replace_range(edit.span.start..edit.span.end, &edit.replacement);
        prev_start = edit.span.start;
    }
    if out == src {
        None
    } else {
        Some(out)
    }
}

fn print_unified_diff(path: &Path, old: &str, new: &str) {
    let display = path.display();
    println!("--- a/{display}");
    println!("+++ b/{display}");
    let old_lines: Vec<&str> = old.lines().collect();
    let new_lines: Vec<&str> = new.lines().collect();
    let max_len = old_lines.len().max(new_lines.len());
    let mut i = 0;
    while i < max_len {
        let ol = old_lines.get(i).copied();
        let nl = new_lines.get(i).copied();
        if ol == nl {
            i += 1;
            continue;
        }
        let start = i;
        while i < max_len && old_lines.get(i).copied() != new_lines.get(i).copied() {
            i += 1;
        }
        let old_count = old_lines.len().min(i).saturating_sub(start);
        let new_count = new_lines.len().min(i).saturating_sub(start);
        println!("@@ -{},{} +{},{} @@", start + 1, old_count, start + 1, new_count);
        for line in old_lines.iter().take(i).skip(start) {
            println!("-{line}");
        }
        for line in new_lines.iter().take(i).skip(start) {
            println!("+{line}");
        }
    }
}

struct RemainingDiag {
    file_path: String,
    src: Option<String>,
    code: &'static str,
    message: String,
    hint: Option<String>,
    span: Option<ks_syntax::Span>,
    fixes: Vec<ks_syntax::Fix>,
}

fn pick_fix(fixes: &[ks_syntax::Fix], allow_maybe_incorrect: bool) -> Option<&ks_syntax::Fix> {
    fixes.iter().find(|f| {
        !f.edits.is_empty()
            && match f.applicability {
                ks_syntax::Applicability::MachineApplicable => true,
                ks_syntax::Applicability::MaybeIncorrect => allow_maybe_incorrect,
            }
    })
}

fn fix_cmd(args: &[String]) -> Result<(), String> {
    use std::collections::HashMap;

    let mut input: Option<PathBuf> = None;
    let mut dry_run = false;
    let mut allow_maybe_incorrect = false;
    let mut error_format = ErrorFormat::Human;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            "--maybe-incorrect" => allow_maybe_incorrect = true,
            "--error-format" => {
                let v = it.next().ok_or("`--error-format` needs `human` or `json`")?;
                error_format = ErrorFormat::parse(v)?;
            }
            s if s.starts_with("--error-format=") => {
                error_format = ErrorFormat::parse(&s["--error-format=".len()..])?;
            }
            s if s.starts_with('-') => return Err(format!("unknown flag `{s}`")),
            path => {
                if input.is_some() {
                    return Err(format!("unexpected extra input `{path}`"));
                }
                input = Some(PathBuf::from(path));
            }
        }
    }
    let input = input.ok_or("missing input `.ks` file")?;

    let max_rounds: usize = env::var("KSC_FIX_MAX_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(50);
    let mut originals: HashMap<PathBuf, String> = HashMap::new();
    let mut overrides: HashMap<PathBuf, String> = HashMap::new();
    let mut applied_fixes: usize = 0;
    let mut remaining: Option<RemainingDiag> = None;

    for round in 0..=max_rounds {
        let can_apply = round < max_rounds;
        let loaded = match ks_sema::load_program_with_overrides(&input, &overrides) {
            Ok(files) => files,
            Err(e) => {
                if can_apply
                    && let (Some(src), Some(fix)) =
                        (e.src.as_deref(), pick_fix(&e.fixes, allow_maybe_incorrect))
                    && let Some(updated) = apply_fix_to_source(src, fix)
                {
                    let p = PathBuf::from(&e.file_path);
                    originals.entry(p.clone()).or_insert_with(|| src.to_string());
                    overrides.insert(p, updated);
                    applied_fixes += 1;
                    continue;
                }
                remaining = Some(RemainingDiag {
                    file_path: e.file_path,
                    src: e.src,
                    code: e.code,
                    message: e.message,
                    hint: e.hint,
                    span: e.span,
                    fixes: e.fixes,
                });
                break;
            }
        };

        let file_paths: Vec<PathBuf> = loaded.iter().map(|f| f.path.clone()).collect();
        let (source_mods, file_sources) = ks_sema::into_source_modules(loaded);
        match ks_sema::check_modules(&source_mods) {
            Ok(_) => {
                remaining = None;
                break;
            }
            Err(e) => {
                if let Some(idx) = e.mod_idx
                    && let Some((path_str, src)) = file_sources.get(idx)
                {
                    if can_apply
                        && let Some(fix) = pick_fix(&e.fixes, allow_maybe_incorrect)
                        && let Some(updated) = apply_fix_to_source(src, fix)
                    {
                        let p = file_paths[idx].clone();
                        originals.entry(p.clone()).or_insert_with(|| src.clone());
                        overrides.insert(p, updated);
                        applied_fixes += 1;
                        continue;
                    }
                    remaining = Some(RemainingDiag {
                        file_path: path_str.clone(),
                        src: Some(src.clone()),
                        code: e.code,
                        message: e.message,
                        hint: e.hint,
                        span: Some(e.span),
                        fixes: e.fixes,
                    });
                } else if let Some((std_path, std_src, local_span)) =
                    resolve_prelude_span(e.span)
                {
                    remaining = Some(RemainingDiag {
                        file_path: std_path.to_string(),
                        src: Some(std_src.to_string()),
                        code: e.code,
                        message: e.message,
                        hint: e.hint,
                        span: Some(local_span),
                        fixes: e.fixes,
                    });
                } else {
                    remaining = Some(RemainingDiag {
                        file_path: "<prelude>".to_string(),
                        src: None,
                        code: e.code,
                        message: e.message,
                        hint: e.hint,
                        span: None,
                        fixes: e.fixes,
                    });
                }
                break;
            }
        }
    }

    let mut changed_paths: Vec<PathBuf> = overrides
        .iter()
        .filter(|(p, new_src)| originals.get(*p).is_some_and(|old| old != *new_src))
        .map(|(p, _)| p.clone())
        .collect();
    changed_paths.sort();

    if dry_run {
        for p in &changed_paths {
            print_unified_diff(p, &originals[p], &overrides[p]);
        }
        eprintln!(
            "ksc fix: {} fix(es) would be applied across {} file(s) (dry run)",
            applied_fixes,
            changed_paths.len()
        );
    } else {
        for p in &changed_paths {
            std::fs::write(p, &overrides[p])
                .map_err(|e| format!("writing {}: {e}", p.display()))?;
        }
        eprintln!(
            "ksc fix: applied {} fix(es) to {} file(s)",
            applied_fixes,
            changed_paths.len()
        );
    }

    if let Some(rem) = remaining {
        if let (Some(src), Some(span)) = (rem.src.as_deref(), rem.span) {
            emit_diagnostic(
                error_format,
                &rem.file_path,
                src,
                rem.code,
                &rem.message,
                rem.hint.as_deref(),
                span,
                &rem.fixes,
            );
            return Err(String::new());
        }
        if error_format == ErrorFormat::Json {
            eprintln!(
                "{}",
                format_diagnostic_json(
                    &rem.file_path,
                    None,
                    rem.code,
                    &rem.message,
                    rem.hint.as_deref(),
                    None,
                    &rem.fixes,
                )
            );
            return Err(String::new());
        }
        return Err(format!("[{}] {}", rem.code, rem.message));
    }

    Ok(())
}

fn check_cmd(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut emit_mir = false;
    let mut error_format = ErrorFormat::Human;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-L" => {
                let _ = it.next().ok_or("`-L` needs a directory")?;
            }
            "--emit-mir" => emit_mir = true,
            "--error-format" => {
                let v = it.next().ok_or("`--error-format` needs `human` or `json`")?;
                error_format = ErrorFormat::parse(v)?;
            }
            s if s.starts_with("--error-format=") => {
                error_format = ErrorFormat::parse(&s["--error-format=".len()..])?;
            }
            s if s.starts_with("-L") => {}
            s if s.starts_with('-') => return Err(format!("unknown flag `{s}`")),
            path => {
                if input.is_some() {
                    return Err(format!("unexpected extra input `{path}`"));
                }
                input = Some(PathBuf::from(path));
            }
        }
    }
    let input = input.ok_or("missing input `.ks` file")?;

    let loaded = match ks_sema::load_program(&input) {
        Ok(files) => files,
        Err(e) => {
            if let (Some(src), Some(span)) = (e.src.as_deref(), e.span) {
                emit_diagnostic(
                    error_format,
                    &e.file_path,
                    src,
                    e.code,
                    &e.message,
                    e.hint.as_deref(),
                    span,
                    &e.fixes,
                );
                return Err(String::new());
            }
            if error_format == ErrorFormat::Json {
                eprintln!(
                    "{}",
                    format_diagnostic_json(
                        &e.file_path,
                        None,
                        e.code,
                        &e.message,
                        e.hint.as_deref(),
                        None,
                        &e.fixes,
                    )
                );
                return Err(String::new());
            }
            return Err(format!("[{}] {}", e.code, e.message));
        }
    };
    let (source_mods, file_sources) = ks_sema::into_source_modules(loaded);
    match ks_sema::check_modules(&source_mods) {
        Ok(hir) => {
            if emit_mir {
                let mir = ks_mir::lower_module(&hir);
                if let Err(errs) = ks_mir::verify_module(&mir) {
                    let msg = errs
                        .into_iter()
                        .map(|e| e.to_string())
                        .collect::<Vec<_>>()
                        .join("\n");
                    return Err(msg);
                }
                print!("{}", ks_mir::format_mir_module(&mir, &hir));
            }
            Ok(())
        }
        Err(e) => Err(emit_module_error(error_format, &file_sources, &e)),
    }
}

fn smoke(args: &[String]) -> Result<(), String> {
    let mut out: Option<PathBuf> = None;
    let mut emit_llvm = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" => out = Some(it.next().ok_or("`-o` needs a path")?.into()),
            "--emit-llvm" => emit_llvm = true,
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    let exe = out.ok_or("missing `-o <exe>`")?;
    let obj = exe.with_extension("o");

    let output = ks_codegen::emit_smoke(&obj).map_err(|e| e.to_string())?;
    if emit_llvm {
        let ll = exe.with_extension("ll");
        std::fs::write(&ll, output.ir).map_err(|e| format!("writing {}: {e}", ll.display()))?;
    }
    link(&obj, &exe, &LinkOpts::default())
}

fn ensure_pool_runtime_obj(cc: &str) -> Result<PathBuf, String> {
    let dir = env::temp_dir().join("ks_pool_rt_cache");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating pool cache dir: {e}"))?;
    // Hash the source length + contents (simple FNV-1a) so edits automatically invalidate the cache.
    let mut h: u64 = 14695981039346656037;
    for b in ks_codegen::KS_POOL_C_SOURCE.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    let obj_path = dir.join(format!("ks_pool_{h:016x}.o"));
    if obj_path.exists() {
        return Ok(obj_path);
    }
    let pid = std::process::id();
    let c_path = dir.join(format!("ks_pool_{h:016x}_{pid}.c"));
    let tmp_obj = dir.join(format!("ks_pool_{h:016x}_{pid}.o"));
    std::fs::write(&c_path, ks_codegen::KS_POOL_C_SOURCE)
        .map_err(|e| format!("writing pool runtime C source: {e}"))?;
    let status = Command::new(cc)
        .args([
            "-std=c11",
            "-O3",
            "-c",
            c_path.to_str().unwrap(),
            "-o",
            tmp_obj.to_str().unwrap(),
        ])
        .status()
        .map_err(|e| format!("compiling pool runtime with `{cc}`: {e}"))?;
    let _ = std::fs::remove_file(&c_path);
    if !status.success() {
        let _ = std::fs::remove_file(&tmp_obj);
        return Err(format!("compiling pool runtime with `{cc}` failed with {status}"));
    }
    let _ = std::fs::rename(&tmp_obj, &obj_path);
    if obj_path.exists() {
        Ok(obj_path)
    } else {
        Ok(tmp_obj)
    }
}

/// Links one object into an executable with the C compiler driver, which
/// supplies the platform C runtime (MinGW-w64 on Windows).
fn link(obj: &Path, exe: &Path, link_opts: &LinkOpts) -> Result<(), String> {
    let cc = env::var("KS_CC").unwrap_or_else(|_| "clang".to_string());
    let mut cmd = Command::new(&cc);
    if link_opts.keep_debug_info {
        cmd.arg("-g");
    }
    cmd.arg(obj);
    if link_opts.uses_par_pool {
        let pool_obj = ensure_pool_runtime_obj(&cc)?;
        cmd.arg(pool_obj);
    }
    for dir in &link_opts.lib_dirs {
        cmd.arg(format!("-L{dir}"));
    }
    for lib in &link_opts.libs {
        cmd.arg(format!("-l{lib}"));
    }
    #[cfg(windows)]
    {
        cmd.arg("-lsynchronization");
    }
    #[cfg(not(windows))]
    {
        cmd.arg("-lpthread");
    }
    cmd.arg("-o").arg(exe);
    let status = cmd
        .status()
        .map_err(|e| format!("running linker driver `{cc}`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("linker driver `{cc}` failed with {status}"))
    }
}
