use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::diag::{
    emit_diagnostic, emit_mir_error, emit_module_error, emit_module_errors, format_diagnostic_json, print_time_report,
    print_unproven, print_why_slow_report, ErrorFormat,
};
use crate::link::{link, LinkOpts};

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
    error_format: ErrorFormat,
    overflow: ks_codegen::OverflowMode,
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
    let mir = ks_mir::lower_and_verify(&hir).map_err(|e| emit_mir_error(error_format, &file_sources, e))?;
    let output = ks_codegen::emit_module(
        &mir,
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
        overflow,
    )
    .map_err(|e| e.to_string())?;
    if emit_llvm {
        let ll = exe.with_extension("ll");
        std::fs::write(&ll, output.ir).map_err(|e| format!("writing {}: {e}", ll.display()))?;
    }
    let mut all_libs = mir.link_libs.clone();
    for l in &link_opts.libs {
        if !all_libs.contains(l) {
            all_libs.push(l.clone());
        }
    }
    let merged = LinkOpts {
        lib_dirs: link_opts.lib_dirs.clone(),
        libs: all_libs,
        uses_par_pool: mir.uses_par_pool,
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
        mir.reference_checks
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

pub(crate) fn build(args: &[String]) -> Result<(), String> {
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
    let mut error_format = ErrorFormat::Human;
    let mut link_opts = LinkOpts::default();
    let mut overflow = ks_codegen::OverflowMode::Wrap;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" => out = Some(it.next().ok_or("`-o` needs a path")?.into()),
            "-L" => link_opts.lib_dirs.push(it.next().ok_or("`-L` needs a directory")?.clone()),
            "-l" => link_opts.libs.push(it.next().ok_or("`-l` needs a library name")?.clone()),
            "-g" => debug = ks_codegen::DebugInfoLevel::Full,
            "-g1" => debug = ks_codegen::DebugInfoLevel::LinesOnly,
            "--emit-llvm" => emit_llvm = true,
            "--mir" => {},
            "--count-allocs" => count_allocs = true,
            "--no-sort-dispatch" => sort_dispatch = false,
            "--time-report" => time_report = true,
            s if s.starts_with("--check-overflow") => overflow = ks_codegen::OverflowMode::parse_flag(s)?,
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
        error_format,
        overflow,
        &link_opts,
    )?;
    Ok(())
}

pub(crate) fn run_cmd(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut count_allocs = false;
    let mut sort_dispatch = true;
    let mut time_report = false;
    let mut debug = ks_codegen::DebugInfoLevel::None;
    let mut why_slow = ks_codegen::WhySlowMode::OFF;
    let mut why_slow_json: Option<PathBuf> = None;
    let mut target_cpu = ks_codegen::TargetCpu::Native;
    let mut error_format = ErrorFormat::Human;
    let mut link_opts = LinkOpts::default();
    let mut overflow = ks_codegen::OverflowMode::Wrap;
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
            && arg != "--mir"
            && arg != "--count-allocs"
            && arg != "--no-sort-dispatch"
            && arg != "--time-report"
            && !arg.starts_with("--check-overflow")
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
            "--mir" => {}
            "--count-allocs" => {
                count_allocs = true;
            }
            "--no-sort-dispatch" => {
                sort_dispatch = false;
            }
            "--time-report" => {
                time_report = true;
            }
            s if s.starts_with("--check-overflow") => overflow = ks_codegen::OverflowMode::parse_flag(s)?,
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
        error_format,
        overflow,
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

pub(crate) fn test_cmd(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut time_report = false;
    let mut debug = ks_codegen::DebugInfoLevel::None;
    let mut target_cpu = ks_codegen::TargetCpu::Native;
    let mut error_format = ErrorFormat::Human;
    let mut link_opts = LinkOpts::default();
    let mut overflow = ks_codegen::OverflowMode::Wrap;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-L" => link_opts.lib_dirs.push(it.next().ok_or("`-L` needs a directory")?.clone()),
            "-l" => link_opts.libs.push(it.next().ok_or("`-l` needs a library name")?.clone()),
            "-g" => debug = ks_codegen::DebugInfoLevel::Full,
            "-g1" => debug = ks_codegen::DebugInfoLevel::LinesOnly,
            "--mir" => {},
            "--time-report" => time_report = true,
            s if s.starts_with("--check-overflow") => overflow = ks_codegen::OverflowMode::parse_flag(s)?,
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
        error_format,
        overflow,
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

pub(crate) fn check_cmd(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut emit_mir = false;
    // With `Some(true)` the standard library too.
    let mut unproven = None;
    let mut error_format = ErrorFormat::Human;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-L" => {
                let _ = it.next().ok_or("`-L` needs a directory")?;
            }
            "--emit-mir" => emit_mir = true,
            "--unproven" => unproven = Some(false),
            "--unproven=all" => unproven = Some(true),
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
                let mir = ks_mir::lower_and_verify(&hir).map_err(|e| emit_mir_error(error_format, &file_sources, e))?;
                print!("{}", ks_mir::format_mir_module(&mir));
                // Lowering for a build raises the same errors.
                if unproven.is_none() {
                    return Ok(());
                }
            }
            // Only MIR can tell if accesses are in bounds, and calls have what their callees require.
            let list = ks_mir::unproven_accesses(&hir, unproven == Some(true))
                .map_err(|e| emit_mir_error(error_format, &file_sources, e.into()))?;
            let errors = ks_mir::unproven_errors(&hir, &list, unproven.is_none());
            if !errors.is_empty() {
                return Err(emit_module_errors(error_format, &file_sources, &errors));
            }
            if let Some(all) = unproven {
                print_unproven(error_format, &file_sources, &hir, &list, all);
            }
            Ok(())
        }
        Err(e) => Err(emit_module_error(error_format, &file_sources, &e)),
    }
}