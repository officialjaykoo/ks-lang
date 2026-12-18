use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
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

fn check_source(src: &str) -> Result<(), (&'static str, String)> {
    let module = ks_syntax::parse(src).map_err(|e| (e.code, e.message))?;
    ks_sema::check_module(&module).map_err(|e| (e.code, e.message))?;
    Ok(())
}

#[test]
fn error_pages_readme_and_files_match_catalog() {
    let errors_dir = repo_root().join("docs").join("errors");
    let ksc = env!("CARGO_BIN_EXE_ksc");

    // 1. README.md matches `ksc explain --list --markdown` exactly.
    let md_out = Command::new(ksc)
        .args(["explain", "--list", "--markdown"])
        .output()
        .expect("run ksc explain --list --markdown");
    assert!(md_out.status.success());
    let generated = String::from_utf8_lossy(&md_out.stdout).replace("\r\n", "\n");
    let readme = std::fs::read_to_string(errors_dir.join("README.md"))
        .expect("read docs/errors/README.md")
        .replace("\r\n", "\n");
    assert_eq!(
        readme, generated,
        "docs/errors/README.md is out of sync with `ksc explain --list --markdown`"
    );

    // 2. `ksc explain --list` lists every code and title.
    let list_out = Command::new(ksc)
        .args(["explain", "--list"])
        .output()
        .expect("run ksc explain --list");
    assert!(list_out.status.success());
    let list_text = String::from_utf8_lossy(&list_out.stdout);
    for info in ks_syntax::ERROR_CATALOG {
        let expected_line = format!("{}: {}", info.code, info.title);
        assert!(
            list_text.lines().any(|l| l == expected_line),
            "`ksc explain --list` missing `{expected_line}`"
        );
    }

    // 3. Exact 1-to-1 match between ERROR_CATALOG and docs/errors/E*.md pages.
    let expected_files: BTreeSet<String> = ks_syntax::ERROR_CATALOG
        .iter()
        .map(|info| format!("{}.md", info.code))
        .collect();
    let actual_files: BTreeSet<String> = std::fs::read_dir(&errors_dir)
        .expect("read docs/errors")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| name != "README.md" && name.ends_with(".md"))
        .collect();
    assert_eq!(
        actual_files, expected_files,
        "docs/errors/*.md files do not match ERROR_CATALOG"
    );

    // 4. `ksc explain <code>` prints the page content for every catalog entry.
    for info in ks_syntax::ERROR_CATALOG {
        let page_path = errors_dir.join(format!("{}.md", info.code));
        let on_disk = std::fs::read_to_string(&page_path)
            .expect("read error page")
            .replace("\r\n", "\n");
        let exp = Command::new(ksc)
            .args(["explain", info.code])
            .output()
            .expect("run ksc explain <code>");
        assert!(exp.status.success(), "`ksc explain {}` failed", info.code);
        let printed = String::from_utf8_lossy(&exp.stdout).replace("\r\n", "\n");
        assert_eq!(
            printed.trim_end(),
            on_disk.trim_end(),
            "`ksc explain {}` output differs from {}",
            info.code,
            page_path.display()
        );
    }
}

#[test]
fn error_page_bad_and_good_examples_match_codes() {
    let errors_dir = repo_root().join("docs").join("errors");
    let mut checked_pages = 0usize;

    for info in ks_syntax::ERROR_CATALOG {
        let page_path = errors_dir.join(format!("{}.md", info.code));
        let md = std::fs::read_to_string(&page_path)
            .unwrap_or_else(|e| panic!("read {}: {e}", page_path.display()));
        let bad_blocks = extract_fenced_blocks(&md, "bad");
        let good_blocks = extract_fenced_blocks(&md, "good");

        if bad_blocks.is_empty() && good_blocks.is_empty() {
            continue;
        }
        assert!(
            !bad_blocks.is_empty() && !good_blocks.is_empty(),
            "{} must have both ```bad and ```good blocks when examples are present",
            page_path.display()
        );

        for (idx, bad) in bad_blocks.iter().enumerate() {
            match check_source(bad) {
                Ok(()) => panic!(
                    "{} bad example #{idx} compiled unexpectedly; expected {}",
                    info.code, info.code
                ),
                Err((got_code, msg)) => assert_eq!(
                    got_code, info.code,
                    "{} bad example #{idx} produced {} instead of {}: {}",
                    info.code, got_code, info.code, msg
                ),
            }
        }

        for (idx, good) in good_blocks.iter().enumerate() {
            if let Err((got_code, msg)) = check_source(good) {
                panic!(
                    "{} good example #{idx} failed to compile with {}: {}",
                    info.code, got_code, msg
                );
            }
        }

        checked_pages += 1;
    }

    assert!(
        checked_pages >= 18,
        "expected at least 18 error pages with bad/good examples, got {checked_pages}"
    );
}
