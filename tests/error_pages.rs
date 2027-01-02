use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "support/check.rs"]
mod support;

/// Each error with its title, as `pado explain --list` says.
fn catalog() -> Vec<(String, String)> {
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["explain", "--list"]).output().unwrap();
    assert!(out.status.success());
    let all: Vec<_> = String::from_utf8(out.stdout).unwrap().lines().filter_map(|l| l.split_once(": ").map(|(code, title)| (code.to_string(), title.to_string()))).collect();
    assert!(all.len() > 50, "{all:?}");
    all
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .to_path_buf()
}

fn extract_fenced_blocks(md: &str, tag: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut active = false;
    let mut buf = String::new();
    let fence = format!("```{tag}");

    for line in md.lines() {
        let trimmed = line.trim();
        if !active {
            if trimmed == fence {
                active = true;
                buf.clear();
            }
        } else if trimmed == "```" {
            blocks.push(std::mem::take(&mut buf));
            active = false;
        } else {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    assert!(!active, "unterminated ```{tag} code block");
    blocks
}

/// Splits a code block into `(filename, contents)` entries if it contains `// file: <name>`
/// markers; otherwise returns a single `main.pa` file.
fn split_example_files(src: &str) -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = Vec::new();
    let mut current_name: Option<String> = None;
    let mut buf = String::new();

    for line in src.lines() {
        if let Some(rest) = line.trim().strip_prefix("// file:") {
            if let Some(name) = current_name.take() {
                files.push((name, std::mem::take(&mut buf)));
            }
            current_name = Some(rest.trim().to_string());
        } else {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    if let Some(name) = current_name {
        files.push((name, buf));
        files
    } else {
        vec![("main.pa".to_string(), src.to_string())]
    }
}

fn check_source(case_id: &str, src: &str) -> Result<(), (String, String)> {
    let files = split_example_files(src);
    let tmp_dir = std::env::temp_dir().join(format!(
        "pado_error_pages_{}_{}",
        std::process::id(),
        case_id
    ));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("create temp dir for multi-file error example");

    for (fname, content) in &files {
        let path = tmp_dir.join(fname);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, content).unwrap();
    }

    let root_file = tmp_dir.join("main.pa");
    let res = support::check_file(&root_file, true).map_err(|e| (e.code, e.message));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    res
}

#[test]
fn error_pages_readme_and_files_match_catalog() {
    let errors_dir = repo_root().join("docs").join("errors");
    let pado = env!("CARGO_BIN_EXE_pado");

    // 1. README.md matches `pado explain --list --markdown` exactly.
    let md_out = Command::new(pado)
        .args(["explain", "--list", "--markdown"])
        .output()
        .expect("run pado explain --list --markdown");
    assert!(md_out.status.success());
    let generated = String::from_utf8_lossy(&md_out.stdout).replace("\r\n", "\n");
    let readme = std::fs::read_to_string(errors_dir.join("README.md"))
        .expect("read docs/errors/README.md")
        .replace("\r\n", "\n");
    assert_eq!(
        readme, generated,
        "docs/errors/README.md is out of sync with `pado explain --list --markdown`"
    );

    // 2. A page for each error, and no other.
    let expected_files: BTreeSet<String> = catalog()
        .iter()
        .map(|(code, _)| code)
        .map(|code| format!("{code}.md"))
        .collect();
    let actual_files: BTreeSet<String> = std::fs::read_dir(&errors_dir)
        .expect("read docs/errors")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name != "README.md" && name.ends_with(".md"))
        .collect();
    assert_eq!(
        actual_files, expected_files,
        "docs/errors/*.md files do not match `pado explain --list`"
    );

    // 3. `pado explain <code>` prints the page, which begins with the title.
    for (code, title) in catalog() {
        let page_path = errors_dir.join(format!("{}.md", code));
        let on_disk = std::fs::read_to_string(&page_path)
            .expect("read error page")
            .replace("\r\n", "\n");
        assert!(on_disk.starts_with(&format!("# {code}: {title}\n")), "{code}");
        let exp = Command::new(pado)
            .args(["explain", &code])
            .output()
            .expect("run pado explain <code>");
        assert!(exp.status.success(), "`pado explain {}` failed", code);
        let printed = String::from_utf8_lossy(&exp.stdout).replace("\r\n", "\n");
        assert_eq!(
            printed.trim_end(),
            on_disk.trim_end(),
            "`pado explain {}` output differs from {}",
            code,
            page_path.display()
        );
    }
}

#[test]
fn error_page_bad_and_good_examples_match_codes() {
    let errors_dir = repo_root().join("docs").join("errors");

    for (code, _) in catalog() {
        let page_path = errors_dir.join(format!("{}.md", code));
        let md = std::fs::read_to_string(&page_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", page_path.display()));
        let bad_blocks = extract_fenced_blocks(&md, "bad");
        let good_blocks = extract_fenced_blocks(&md, "good");

        assert!(
            !bad_blocks.is_empty() && !good_blocks.is_empty(),
            "{} must have both ```bad and ```good example blocks",
            page_path.display()
        );

        for (idx, bad) in bad_blocks.iter().enumerate() {
            let case_id = format!("{}_bad_{idx}", code);
            match check_source(&case_id, bad) {
                Ok(()) => panic!(
                    "{} bad example #{idx} compiled unexpectedly; expected {}",
                    code, code
                ),
                Err((got_code, msg)) => assert_eq!(
                    got_code, code,
                    "{} bad example #{idx} produced {} instead of {}: {}",
                    code, got_code, code, msg
                ),
            }
        }

        for (idx, good) in good_blocks.iter().enumerate() {
            let case_id = format!("{}_good_{idx}", code);
            if let Err((got_code, msg)) = check_source(&case_id, good) {
                panic!(
                    "{} good example #{idx} failed to compile with {}: {}",
                    code, got_code, msg
                );
            }
        }
    }
}
