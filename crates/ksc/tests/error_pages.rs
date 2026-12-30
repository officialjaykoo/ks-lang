use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Errors that only the KS compiler has, with their titles.
const ONLY_KS: [(&str, &str); 1] = [("E0065", "Name in the wrong casing")];

fn is_ks_compiler() -> bool {
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("help").output().unwrap();
    String::from_utf8_lossy(&out.stdout).contains("ksc new")
}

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

/// Splits a code block into `(filename, contents)` entries if it contains `// file: <name>`
/// markers; otherwise returns a single `main.ks` file.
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
        vec![("main.ks".to_string(), src.to_string())]
    }
}

fn check_mir(hir: &ks_sema::HirModule) -> Result<(), (&'static str, String)> {
    match ks_mir::lower_and_verify(hir) {
        Ok(_) => Ok(()),
        Err(ks_mir::MirError::Program(all)) => Err((all[0].code, all[0].message.clone())),
        Err(ks_mir::MirError::Internal(e)) => panic!("MIR: {e}"),
    }
}

fn check_source(case_id: &str, src: &str) -> Result<(), (&'static str, String)> {
    let files = split_example_files(src);
    let needs_loader = files.len() > 1 || src.lines().any(|l| l.trim_start().starts_with("use "));
    if !needs_loader {
        let module = ks_syntax::parse(src).map_err(|e| (e.code, e.message))?;
        let hir = ks_sema::check_module(&module).map_err(|e| (e.code, e.message))?;
        return check_mir(&hir);
    }

    let tmp_dir = std::env::temp_dir().join(format!(
        "ks_error_pages_{}_{}",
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

    let root_file = tmp_dir.join("main.ks");
    let res = match ks_sema::load_program(&root_file) {
        Err(mut all) => {
            let e = all.remove(0);
            Err((e.code, e.message))
        }
        Ok(loaded) => {
            let (mods, _) = ks_sema::into_source_modules(loaded);
            let hir = ks_sema::check_modules(&mods).map_err(|mut failure| {
                let e = failure.errors.remove(0);
                (e.code, e.message)
            });
            hir.and_then(|hir| check_mir(&hir))
        }
    };
    let _ = std::fs::remove_dir_all(&tmp_dir);
    res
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
    let readme: String = readme
        .split_inclusive('\n')
        .filter(|l| is_ks_compiler() || !ONLY_KS.iter().any(|(code, _)| l.contains(code)))
        .collect();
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
        .map(|info| info.code)
        .chain(ONLY_KS.iter().map(|(code, _)| *code))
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

    for info in ks_syntax::ERROR_CATALOG {
        let page_path = errors_dir.join(format!("{}.md", info.code));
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
            let case_id = format!("{}_bad_{idx}", info.code);
            match check_source(&case_id, bad) {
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
            let case_id = format!("{}_good_{idx}", info.code);
            if let Err((got_code, msg)) = check_source(&case_id, good) {
                panic!(
                    "{} good example #{idx} failed to compile with {}: {}",
                    info.code, got_code, msg
                );
            }
        }
    }
}

#[test]
fn pages_of_the_ks_compiler_alone() {
    if !is_ks_compiler() {
        return;
    }
    let ksc = env!("CARGO_BIN_EXE_ksc");
    for (code, title) in ONLY_KS {
        let md = std::fs::read_to_string(repo_root().join(format!("docs/errors/{code}.md"))).unwrap().replace("\r\n", "\n");
        assert!(md.starts_with(&format!("# {code}: {title}\n")));
        let shown = Command::new(ksc).args(["explain", code]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&shown.stdout).replace("\r\n", "\n").trim_end(), md.trim_end());
        for (tag, is_right) in [("bad", false), ("good", true)] {
            let blocks = extract_fenced_blocks(&md, tag);
            assert!(!blocks.is_empty());
            for (i, text) in blocks.iter().enumerate() {
                let path = std::env::temp_dir().join(format!("ks_page_{code}_{tag}_{i}_{}.ks", std::process::id()));
                std::fs::write(&path, text).unwrap();
                let out = Command::new(ksc).arg("check").arg(&path).output().unwrap();
                let _ = std::fs::remove_file(&path);
                let said = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
                assert_eq!(out.status.success(), is_right, "{said}");
                assert_eq!(said.contains(code), !is_right, "{said}");
            }
        }
    }
}
