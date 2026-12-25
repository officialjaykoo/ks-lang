use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use ks_syntax::{Fix, ItemKind, Module, Span};

use crate::check::SourceModule;

/// A loaded `.ks` source file with its original text (for `ariadne` diagnostics).
pub struct LoadedFile {
    pub name: String,
    pub path: PathBuf,
    pub src: String,
    pub ast: Module,
}

#[derive(Debug, Clone)]
pub struct LoadError {
    pub code: &'static str,
    pub file_path: String,
    pub src: Option<String>,
    pub span: Option<Span>,
    pub hint: Option<String>,
    pub message: String,
    pub fixes: Vec<Fix>,
}

/// Loads `root_file` and recursively resolves all `use` declarations relative to `root_file`'s
/// parent directory. One `.ks` file = one module (`use foo` -> `foo.ks` or `foo/mod.ks`;
/// `use foo.Item` -> loads `foo.ks` and imports `Item` during sema). With an error in one file, the
/// others are still read, and all errors are in the order of the files.
pub fn load_program(root_file: &Path) -> Result<Vec<LoadedFile>, Vec<LoadError>> {
    load_program_with_overrides(root_file, &HashMap::new())
}

/// Same as [`load_program`], but reads any path present in `overrides` from memory instead of disk.
pub fn load_program_with_overrides(
    root_file: &Path,
    overrides: &HashMap<PathBuf, String>,
) -> Result<Vec<LoadedFile>, Vec<LoadError>> {
    let root_dir = root_file
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let root_name = root_file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("main")
        .to_string();

    let mut files: Vec<LoadedFile> = Vec::new();
    let mut errors: Vec<LoadError> = Vec::new();
    let mut loaded_by_name: HashMap<String, usize> = HashMap::new();
    let mut queue: VecDeque<(String, PathBuf)> = VecDeque::new();

    loaded_by_name.insert(root_name.clone(), 0);
    queue.push_back((root_name, root_file.to_path_buf()));

    // All files that are known so far at once.
    let read = |(_, path): &(String, PathBuf)| {
        let src = overrides.get(path).map_or_else(|| std::fs::read_to_string(path), |text| Ok(text.clone()))?;
        let parsed = ks_syntax::parse_all(&src);
        Ok::<_, std::io::Error>((src, parsed))
    };
    let mut parsed = VecDeque::new();
    while !queue.is_empty() {
        if parsed.is_empty() {
            parsed.extend(crate::parallel::map(queue.len(), 1, |i| read(&queue[i])));
        }
        let Some(((mod_name, path), file)) = queue.pop_front().zip(parsed.pop_front()) else { break };
        let (src, (ast, parse_errors)) = {
            match file {
                Ok(file) => file,
                Err(e) => {
                    errors.push(LoadError {
                        code: "E0020",
                        file_path: path.to_string_lossy().into_owned(),
                        src: None,
                        span: None,
                        hint: None,
                        message: format!("reading {}: {e}", path.display()),
                        fixes: Vec::new(),
                    });
                    continue;
                }
            }
        };
        let in_file = errors.len();
        errors.extend(parse_errors.into_iter().map(|e| LoadError {
            code: e.code,
            file_path: path.to_string_lossy().into_owned(),
            src: Some(src.clone()),
            span: Some(e.span),
            hint: e.hint,
            message: e.message,
            fixes: e.fixes,
        }));

        for item in &ast.items {
            if let ItemKind::Use(segments) = &item.kind {
                // Those of std have no file, and the check looks at them.
                if segments.is_empty() || segments[0] == "std" {
                    continue;
                }
                // 1. Try full path as a module (`use a.b` -> `a/b.ks` or `a/b/mod.ks`).
                if let Some(target_path) = resolve_mod_file(&root_dir, segments) {
                    let target_name = segments.join(".");
                    if !loaded_by_name.contains_key(&target_name) {
                        let next_id = loaded_by_name.len();
                        loaded_by_name.insert(target_name.clone(), next_id);
                        queue.push_back((target_name, target_path));
                    }
                    continue;
                }
                // 2. Otherwise, if >= 2 segments, try prefix as a module (`use a.Item` -> `a.ks`).
                if segments.len() >= 2 {
                    let prefix = &segments[..segments.len() - 1];
                    if let Some(target_path) = resolve_mod_file(&root_dir, prefix) {
                        let target_name = prefix.join(".");
                        if !loaded_by_name.contains_key(&target_name) {
                            let next_id = loaded_by_name.len();
                            loaded_by_name.insert(target_name.clone(), next_id);
                            queue.push_back((target_name, target_path));
                        }
                        continue;
                    }
                }
                let joined = segments.join(".");
                errors.push(LoadError {
                    code: "E0020",
                    file_path: path.to_string_lossy().into_owned(),
                    src: Some(src.clone()),
                    span: Some(item.span),
                    hint: Some(format!("create `{}.ks` relative to the root module", segments.join("/"))),
                    message: format!("cannot find module `{joined}`"),
                    fixes: Vec::new(),
                });
            }
        }

        errors[in_file..].sort_by_key(|e| e.span.map(|s| s.start));
        files.push(LoadedFile {
            name: mod_name,
            path,
            src,
            ast,
        });
    }

    if errors.is_empty() { Ok(files) } else { Err(errors) }
}

fn resolve_mod_file(root_dir: &Path, segments: &[String]) -> Option<PathBuf> {
    let mut rel = root_dir.to_path_buf();
    for seg in segments {
        rel.push(seg);
    }
    let file_candidate = rel.with_extension("ks");
    if file_candidate.is_file() {
        return Some(file_candidate);
    }
    let mod_candidate = rel.join("mod.ks");
    if mod_candidate.is_file() {
        return Some(mod_candidate);
    }
    None
}

pub fn into_source_modules(files: Vec<LoadedFile>) -> (Vec<SourceModule>, Vec<(String, String)>) {
    let mut mods = Vec::with_capacity(files.len());
    let mut sources = Vec::with_capacity(files.len());
    for f in files {
        sources.push((f.path.to_string_lossy().into_owned(), f.src));
        mods.push(SourceModule {
            name: f.name,
            ast: f.ast,
        });
    }
    (mods, sources)
}
