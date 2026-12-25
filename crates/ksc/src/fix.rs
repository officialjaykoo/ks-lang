use std::collections::HashMap;
use std::env;
use std::path::{Path, PathBuf};

use crate::diag::{emit_all, Diagnostic, ErrorFormat};
use crate::driver::all_errors;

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
            // Several new lines at one place are in the order of the alphabet.
            .then_with(|| b.replacement.cmp(&a.replacement))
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

fn pick_fix(fixes: &[ks_syntax::Fix], allow_maybe_incorrect: bool) -> Option<&ks_syntax::Fix> {
    fixes.iter().find(|f| {
        !f.edits.is_empty()
            && match f.applicability {
                ks_syntax::Applicability::MachineApplicable => true,
                ks_syntax::Applicability::MaybeIncorrect => allow_maybe_incorrect,
            }
    })
}

/// Applies a fix for each error that has one, in the order of the errors, except where it overlaps
/// one before it. Gives the number of fixes, and the new text of each file.
fn apply_all<'a>(all: &[Diagnostic<'a>], allow_maybe_incorrect: bool) -> (usize, HashMap<&'a str, String>) {
    let mut files: HashMap<&str, (&str, ks_syntax::Fix)> = HashMap::new();
    let mut count = 0;
    for d in all {
        // An error in std has no file to change.
        let is_std = ks_sema::prelude_files().iter().any(|(name, _)| *name == d.path);
        let (Some(src), Some(fix), false) = (d.src, pick_fix(d.fixes, allow_maybe_incorrect), is_std) else { continue };
        if apply_fix_to_source(src, fix).is_none() {
            continue;
        }
        let nothing = || (src, ks_syntax::Fix { edits: Vec::new(), ..fix.clone() });
        let (_, together) = files.entry(d.path).or_insert_with(nothing);
        let is_new_line = |e: &ks_syntax::TextEdit| e.span.start == e.span.end && e.replacement.ends_with('\n');
        let overlaps = |a: &ks_syntax::TextEdit| {
            together.edits.iter().any(|b| {
                a.span.start < b.span.end && b.span.start < a.span.end
                    || a.span.start == b.span.start && !(is_new_line(a) && is_new_line(b) && a.replacement != b.replacement)
            })
        };
        if !fix.edits.iter().any(overlaps) {
            together.edits.extend(fix.edits.iter().cloned());
            count += 1;
        }
    }
    let updated = files.into_iter().filter_map(|(path, (src, fix))| Some((path, apply_fix_to_source(src, &fix)?)));
    (count, updated.collect())
}

pub(crate) fn fix_cmd(args: &[String]) -> Result<(), String> {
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
    let mut load_errors = Vec::new();
    let mut errors = Vec::new();
    let mut file_sources = Vec::new();

    // Each round finds what the errors before it did hide.
    for round in 0..=max_rounds {
        (load_errors, errors) = (Vec::new(), Vec::new());
        match ks_sema::load_program_with_overrides(&input, &overrides) {
            Ok(files) => {
                let (source_mods, sources) = ks_sema::into_source_modules(files);
                file_sources = sources;
                errors = match ks_sema::check_modules(&source_mods) {
                    Ok(hir) => match ks_mir::unproven_accesses(&hir, false) {
                        Ok(list) => ks_mir::unproven_errors(&hir, &list, true),
                        Err(e) => return Err(format!("{e:?}")),
                    },
                    Err(failure) => all_errors(failure),
                };
            }
            Err(all) => load_errors = all,
        }
        if round == max_rounds {
            break;
        }
        let all = diagnostics(&load_errors, &errors, &file_sources);
        let (count, updated) = apply_all(&all, allow_maybe_incorrect);
        if updated.is_empty() {
            break;
        }
        applied_fixes += count;
        for (path, text) in updated {
            let old = all.iter().find(|d| d.path == path).and_then(|d| d.src).unwrap_or_default();
            originals.entry(path.into()).or_insert_with(|| old.to_string());
            overrides.insert(path.into(), text);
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

    let remaining = diagnostics(&load_errors, &errors, &file_sources);
    if remaining.is_empty() { Ok(()) } else { Err(emit_all(error_format, remaining.into_iter())) }
}

fn diagnostics<'a>(
    load_errors: &'a [ks_sema::LoadError],
    errors: &'a [ks_sema::ModuleError],
    file_sources: &'a [(String, String)],
) -> Vec<Diagnostic<'a>> {
    let in_modules = errors.iter().map(|e| Diagnostic::of_module_error(e, file_sources));
    load_errors.iter().map(Diagnostic::of_load_error).chain(in_modules).collect()
}
