use std::env;
use std::path::{Path, PathBuf};

use crate::diag::{emit_diagnostic, format_diagnostic_json, resolve_prelude_span, ErrorFormat};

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

pub(crate) fn fix_cmd(args: &[String]) -> Result<(), String> {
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