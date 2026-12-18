use std::path::{Path, PathBuf};
use std::process::Command;

struct DocBlock {
    file_attr: Option<String>,
    code: String,
}

fn extract_ks_blocks(md: &str) -> Vec<DocBlock> {
    let mut blocks = Vec::new();
    let mut in_ks = false;
    let mut current_file: Option<String> = None;
    let mut buf = String::new();

    for line in md.lines() {
        let trimmed = line.trim();
        if !in_ks {
            if let Some(rest) = trimmed.strip_prefix("```ks") {
                let rest = rest.trim();
                if rest.is_empty() || rest.starts_with("file=") {
                    in_ks = true;
                    current_file = rest.strip_prefix("file=").map(|s| s.trim().to_string());
                    buf.clear();
                }
            }
        } else if trimmed == "```" {
            blocks.push(DocBlock {
                file_attr: current_file.take(),
                code: std::mem::take(&mut buf),
            });
            in_ks = false;
        } else {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    blocks
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn all_guide_examples_compile_and_pass() {
    let guide_dir = repo_root().join("docs").join("guide");
    let mut md_files: Vec<PathBuf> = std::fs::read_dir(&guide_dir)
        .expect("read docs/guide")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().and_then(|s| s.to_str()) == Some("md")
                && p.file_name().and_then(|s| s.to_str()) != Some("README.md")
        })
        .collect();
    md_files.sort();
    assert_eq!(md_files.len(), 17, "expected 17 guide chapters");

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let base_tmp = std::env::temp_dir().join("ks_doc_examples");
    let _ = std::fs::remove_dir_all(&base_tmp);
    std::fs::create_dir_all(&base_tmp).unwrap();

    let mut total_examples = 0usize;

    for md_path in &md_files {
        let stem = md_path.file_stem().unwrap().to_str().unwrap();
        let md = std::fs::read_to_string(md_path).unwrap();
        let blocks = extract_ks_blocks(&md);
        assert!(
            !blocks.is_empty(),
            "guide file {} has no runnable ```ks examples",
            md_path.display()
        );

        let mut i = 0;
        while i < blocks.len() {
            let ex_dir = base_tmp.join(format!("{stem}_ex_{i}"));
            std::fs::create_dir_all(&ex_dir).unwrap();

            let (entry_file, has_test) = if blocks[i].file_attr.is_some() {
                // Multi-file example group: write consecutive `file=...` blocks together.
                let mut root_file = None;
                let mut root_has_test = false;
                while i < blocks.len() && blocks[i].file_attr.is_some() {
                    let fname = blocks[i].file_attr.as_ref().unwrap();
                    let full = ex_dir.join(fname);
                    if let Some(parent) = full.parent() {
                        std::fs::create_dir_all(parent).unwrap();
                    }
                    std::fs::write(&full, &blocks[i].code).unwrap();
                    if fname == "main.ks" || blocks[i].code.contains("@test") || blocks[i].code.contains("fn main(") {
                        root_file = Some(full);
                        root_has_test = blocks[i].code.contains("@test");
                    }
                    i += 1;
                }
                (root_file.expect("multi-file example missing main/test entry"), root_has_test)
            } else {
                let code = &blocks[i].code;
                let full = ex_dir.join("example.ks");
                std::fs::write(&full, code).unwrap();
                let is_test = code.contains("@test");
                i += 1;
                (full, is_test)
            };

            let subcmd = if has_test { "test" } else { "run" };
            let out = Command::new(ksc)
                .current_dir(&ex_dir)
                .args([subcmd, entry_file.to_str().unwrap()])
                .output()
                .expect("invoke ksc");
            assert!(
                out.status.success(),
                "doc example failed ({} {}):\nstdout:\n{}\nstderr:\n{}",
                stem,
                entry_file.display(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            total_examples += 1;
        }
    }

    assert!(total_examples >= 15, "expected at least 15 runnable examples, got {total_examples}");
    let _ = std::fs::remove_dir_all(&base_tmp);
}

#[test]
fn docs_errors_md_matches_ksc_explain_catalog() {
    let ksc = env!("CARGO_BIN_EXE_ksc");
    let out = Command::new(ksc)
        .args(["explain", "--list", "--markdown"])
        .output()
        .expect("run ksc explain --list --markdown");
    assert!(out.status.success());
    let generated = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let checked_in = std::fs::read_to_string(repo_root().join("docs").join("errors.md"))
        .expect("read docs/errors.md")
        .replace("\r\n", "\n");
    assert_eq!(
        checked_in, generated,
        "docs/errors.md is out of sync with `ksc explain --list --markdown`"
    );
}
