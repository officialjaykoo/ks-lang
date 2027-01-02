// Workspace loading, read-only std cache, and full `ksc check` analysis for `ksc lsp`.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.names.Names
use check.body.hidden
use check.check_program
use check.check_program.Checked
use check.decl.casing
use check.decl.decls.IN_STD
use check.decl.heads.Sources
use check.diag.hints
use check.diag.hints.Hint
use driver.commands
use driver.fetch
use driver.lock
use driver.manifest.CPackage
use driver.own_files.OwnFiles
use driver.packages
use driver.project
use driver.show.Shown
use driver.system.System
use finish.compile_pipeline.Middle
use lsp.lsp_uri
use mir.lower_program.Program
use parse.loader
use parse.loader.Extra
use parse.loader.Package
use parse.std_files

@derive(Clone)
pub type OpenFile {
    pub path: String,
    pub uri: String,
    pub text: String,
}

pub type Snapshot {
    pub s: Sources,
    pub all: Names,
    pub checked: Option[Checked],
    pub errors: List[Shown],
    pub hints: List[Hint],
    pub root_file: String,
    pub std_cache_dir: String,
    // Canonical keys of all files belonging to this workspace/package.
    pub workspace_files: List[String],
}

fn dir_of(path: Str) -> String {
    var end = 0usize
    for (i, b) in path.as_bytes().iter().enumerate() {
        if b == 47u8 || b == 92u8 { end = i + 1 }
    }
    path[checked ..end].to_string()
}

fn make_dirs_for[S: System + Sync](os: S, path: Str) {
    let norm = path.replaced("\\", "/")
    var at = 0usize
    let bytes = norm.as_bytes()
    while at < bytes.len() {
        if bytes[checked at] == 47u8 && at > 0 {
            let sub = norm.as_str()[checked ..at]
            if !sub.ends_with(":") { os.make_folder(sub) }
        }
        at += 1
    }
}

// Write embedded std files of this `ksc` once into the cache folder, read-only.
pub fn ensure_std_cache[S: System + Sync](os: S, io: BlockingIo, own: OwnFiles) -> String {
    let base = os.cache_folder().unwrap_or(os.temporary_folder()).replaced("\\", "/")
    var total_bytes = 0usize
    let std_list = own.std()
    for name in std_list {
        match own.find(f"std/{name}".to_string().as_str()) {
            Some(text) => { total_bytes += text.byte_len() }
            None => {}
        }
    }
    let root = f"{base}/ks-std-{commands.VERSION}-{total_bytes}".to_string()
    os.make_folder(root.as_str())
    os.make_folder(f"{root}/std".to_string().as_str())
    for name in std_list {
        let dest = f"{root}/std/{name}".to_string()
        if !io.exists(dest.as_str()) {
            make_dirs_for(os, dest.as_str())
            match own.find(f"std/{name}".to_string().as_str()) {
                Some(text) => {
                    if io.write_file(dest.as_str(), text.as_str()).is_ok() {
                        os.set_readonly(dest.as_str())
                    }
                }
                None => {}
            }
        }
    }
    root
}

pub fn std_file_path(cache_dir: Str, std_name: Str) -> String {
    f"{cache_dir}/std/{std_name}.ks".to_string()
}

fn find_nearest_project[S: System + Sync](os: S, io: BlockingIo, target_path: Str) -> Option[project.Project] {
    let start_dir = dir_of(target_path)
    var cur = if start_dir.is_empty() { os.full_path(".").replaced("\\", "/") } else { start_dir }
    if !cur.ends_with("/") { cur.push('/') }
    let depth = cur.as_str().bytes().filter(fn(b) => b == 47u8 || b == 92u8).count()
    for _ in 0..depth + 1 {
        match project.read(io, commands.VERSION, cur.as_str()) {
            Ok(Some(found)) => return Some(found),
            _ => {}
        }
        // Step up one directory.
        let trimmed = if cur.byte_len() > 1 && cur.ends_with("/") { cur.as_str()[checked ..cur.byte_len() - 1] } else { cur.as_str() }
        var slash = 0usize
        for (i, b) in trimmed.as_bytes().iter().enumerate() {
            if b == 47u8 || b == 92u8 { slash = i + 1 }
        }
        if slash == 0 || slash >= trimmed.byte_len() { break }
        cur = trimmed[checked ..slash].to_string()
    }
    None
}

fn shown_of(s: Sources, module: usize, report: Report) -> Shown {
    if module >= IN_STD {
        let file = module - IN_STD
        return Shown(path: f"std/{s.std[checked file].name}.ks".to_string(), src: Some(s.std[checked file].file.src.clone()), is_std: true, report: report.clone())
    }
    Shown(path: s.program.modules[checked module].path.clone(), src: Some(s.program.modules[checked module].file.src.clone()), is_std: false, report: report.clone())
}

// Build `changed` map for `loader.load_with`, matching exact paths against canonical keys of open files.
fn build_changed_map(root_file: Str, others: List[Extra], open_files: Map[String, OpenFile]) -> Map[String, String] {
    var changed = Map[String, String].new()
    for (_, of) in open_files.iter() {
        let norm = of.path.replaced("\\", "/")
        let _ = changed.insert(move norm, of.text.clone())
    }
    let root_key = lsp_uri.canonical_key(root_file)
    match open_files.get(root_key) {
        Some(of) => { let _ = changed.insert(root_file.to_string(), of.text.clone()) }
        None => {}
    }
    for other in others {
        let ok = lsp_uri.canonical_key(other.path.as_str())
        match open_files.get(ok) {
            Some(of) => { let _ = changed.insert(other.path.clone(), of.text.clone()) }
            None => {}
        }
    }
    changed
}

// Resolve root file, extra modules, and packages for `target_path`.
pub fn resolve_root[S: System + Sync](os: S, io: BlockingIo, target_path: Str) -> (String, List[Extra], List[Package]) {
    let norm_target = target_path.replaced("\\", "/")
    let target_key = lsp_uri.canonical_key(norm_target.as_str())
    match find_nearest_project(os, io, norm_target.as_str()) {
        Some(found) => {
            let src_dir = f"{found.folder}src".to_string()
            let src_prefix = lsp_uri.canonical_key(f"{src_dir}/".to_string().as_str())
            let in_src = target_key.starts_with(f"{src_prefix}/".to_string().as_str()) || target_key == src_prefix
            var c_pkgs = List[CPackage].new()
            let pkgs = match fetch.open(io, commands.VERSION, f"{found.folder}{lock.FILE}".to_string().as_str(), false) {
                Ok(store_val) => {
                    var store = store_val
                    packages.find(os, io, commands.VERSION, found.clone(), f"{src_dir}/".to_string().as_str(), &store, &c_pkgs).unwrap_or(List.new())
                }
                Err(_) => List.new(),
            }
            if in_src {
                let is_there = fn(name: Str) => os.files_in(src_dir.as_str()).iter().any(fn(file) => file.name.as_str() == name)
                let (has_main, has_lib) = (is_there("main.ks"), is_there("lib.ks"))
                if has_main || has_lib {
                    let first = if has_main { "main" } else { "lib" }
                    let root_file = f"{src_dir}/{first}.ks".to_string()
                    var all_mods = List[Extra].new()
                    let _ = project.add_modules(os, src_dir.as_str(), "", &all_mods)
                    all_mods.sort_by(fn(a, b) => a.name < b.name)
                    var others = List[Extra].new()
                    let root_k = lsp_uri.canonical_key(root_file.as_str())
                    for m in all_mods.into_iter() {
                        if lsp_uri.canonical_key(m.path.as_str()) != root_k {
                            others.push(move m)
                        }
                    }
                    return (root_file, others, pkgs)
                }
            }
            (norm_target, List.new(), pkgs)
        }
        None => {
            // No `ks.toml`: walk up ancestor directories looking for a compiler/package entry file
            // (`ksc.ks`, `main.ks`, or `lib.ks`) so files inside `compiler/mir/` etc. resolve their modules.
            var dir = parent_dir(norm_target.as_str())
            var depth = 0usize
            while !dir.is_empty() && depth < 6 {
                let candidates = ["ksc.ks", "main.ks", "lib.ks"]
                for cand in candidates[..] {
                    let cand_path = f"{dir}/{cand}".to_string()
                    if lsp_uri.canonical_key(cand_path.as_str()) != target_key && io.exists(cand_path.as_str()) {
                        return (cand_path, List.new(), List.new())
                    }
                }
                let next_dir = parent_dir(dir.as_str())
                if next_dir == dir { break }
                dir = next_dir
                depth += 1
            }
            (norm_target, List.new(), List.new())
        }
    }
}

fn parent_dir(path: Str) -> String {
    let trimmed = match path.strip_suffix("/") {
        Some(t) => t,
        None => path,
    }
    match trimmed.rsplit_once("/") {
        Some((p, _)) => p.to_string(),
        None => String.new(),
    }
}

// Run a full check (parse, type-check, proofs, hints) on the workspace containing `target_path`.
pub fn analyze[S: System + Sync](os: S, io: BlockingIo, target_path: Str, open_files: Map[String, OpenFile], own: OwnFiles, std_cache_dir: Str) -> Snapshot {
    let (root_file, others, pkgs) = resolve_root(os, io, target_path)
    var all = Names.new()
    let std = std_files.parsed(own.std(), os.kind().platform().system, &all, fn(name: Str) -> String => own.find(f"std/{name}".to_string().as_str()).unwrap())
    var changed = build_changed_map(root_file.as_str(), others, open_files)

    // Ensure root file text is in `changed` if readable from disk.
    if !changed.contains_key(root_file) {
        match io.read_file(root_file.as_str()) {
            Ok(text) => { let _ = changed.insert(root_file.clone(), move text) }
            Err(_) => {
                var errs = List[Shown].new()
                errs.push(Shown(path: root_file.clone(), src: None, is_std: false, report: Report.new(Code.E0020, f"cannot read `{root_file}`".to_string().as_str(), None, Span(start: 0, end: 0))))
                let empty_prog = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
                return Snapshot(s: Sources(std: std, program: empty_prog), all: all, checked: None, errors: errs, hints: List.new(), root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: List.new())
            }
        }
    }

    var before = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
    let program = loader.load_with(io, root_file.as_str(), pkgs, others, changed, &before, &all).0
    var ws_files = List[String].new()
    for m in program.modules {
        if m.package == 0 {
            ws_files.push(m.path.clone())
        }
    }

    var errors = List[Shown].new()
    let s = Sources(std: std, program: program)
    if !s.program.errors.is_empty() {
        for of in s.program.errors {
            var text = String.new()
            for module in s.program.modules { if module.path == of.path { text = module.file.src.clone() } }
            errors.push(Shown(path: of.path.clone(), src: Some(text), is_std: false, report: of.report.clone()))
        }
        return Snapshot(s: s, all: all, checked: None, errors: errors, hints: List.new(), root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: ws_files)
    }

    var checked_program = check_program.check_program_with_syms(s, all)
    var found_hints = if checked_program.reports.is_empty() { hints.find(checked_program.heads, checked_program.bodies, s, all) } else { List[Hint].new() }

    if checked_program.heads.has_endless() {
        for of in checked_program.reports { errors.push(shown_of(s, of.0, of.1)) }
        return Snapshot(s: s, all: all, checked: Some(checked_program), errors: errors, hints: found_hints, root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: ws_files)
    }

    // If there are type/borrow errors, keep `checked_program` (valid functions still have HIR for hover/def/symbols!)
    // and also include casing reports.
    if !checked_program.reports.is_empty() {
        for of in checked_program.reports { errors.push(shown_of(s, of.0, of.1)) }
        let cr = casing.reports(s, all)
        for of in cr { errors.push(shown_of(s, of.0, of.1)) }
        return Snapshot(s: s, all: all, checked: Some(checked_program), errors: errors, hints: found_hints, root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: ws_files)
    }

    hidden.add(&checked_program.heads, &checked_program.bodies, s)
    var p = Program.of(move checked_program, s)
    var middle = Middle.new()
    middle.peels = false
    middle.keeps_meant = false
    middle.keeps_std = false
    let proof_reports = middle.run(&p, s, all)
    let wrong_names = casing.reports(s, all)
    for of in proof_reports { errors.push(shown_of(s, of.0, of.1)) }
    for of in wrong_names { errors.push(shown_of(s, of.0, of.1)) }
    if errors.is_empty() {
        match casing.file_hint(s, all) {
            Some(hint) => found_hints.insert(0, move hint),
            None => {}
        }
    }

    Snapshot(s: s, all: all, checked: Some(p.checked_program), errors: errors, hints: found_hints, root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: ws_files)
}

// Blank out any `use ...` lines reported as load errors (preserving byte offsets)
// so completion still works in files with unresolved `use foo.bar`.
fn sanitize_failed_uses(program: loader.Program, inout changed: Map[String, String]) -> bool {
    var patched_any = false
    for err in program.errors {
        let p = err.path.replaced("\\", "/")
        var src = match changed.get(p) {
            Some(t) => t.clone(),
            None => {
                var found = String.new()
                for m in program.modules {
                    if m.path.replaced("\\", "/") == p {
                        found = m.file.src.clone()
                        break
                    }
                }
                found
            }
        }
        if src.is_empty() { continue }
        let b = src.as_bytes()
        let pos = err.report.span.start.to_usize().min(b.len())
        var ls = pos
        while ls > 0 && b[checked ls - 1] != 10u8 { ls -= 1 }
        var le = pos
        while le < b.len() && b[checked le] != 10u8 && b[checked le] != 13u8 { le += 1 }
        let line = src.as_str()[checked ls..le].trim()
        if line == "use" || line.starts_with("use ") {
            var next = String.with_capacity(src.byte_len())
            next.push_str(src.as_str()[checked ..ls])
            for _ in ls..le { next.push(' ') }
            next.push_str(src.as_str()[checked le..])
            let _ = changed.insert(move p, move next)
            patched_any = true
        }
    }
    patched_any
}

// Blank out syntactically incomplete `use` lines (`use` or `use foo.`) before parsing so
// a half-typed `use` higher in the file never breaks completion below it.
fn blank_incomplete_use_lines(src: Str) -> String {
    let b = src.as_bytes()
    var out = String.with_capacity(src.byte_len())
    var i = 0usize
    while i < b.len() {
        let ls = i
        while i < b.len() && b[checked i] != 10u8 { i += 1 }
        var le = i
        if le > ls && b[checked le - 1] == 13u8 { le -= 1 }
        let trimmed = src[checked ls..le].trim()
        let is_bad = trimmed == "use" || (trimmed.starts_with("use ") && (trimmed.ends_with(".") || trimmed.ends_with(",")))
        if is_bad {
            for _ in ls..le { out.push(' ') }
            if le < i { out.push('\r') }
        } else {
            out.push_str(src[checked ls..i])
        }
        if i < b.len() {
            out.push('\n')
            i += 1
        }
    }
    out
}

// Run a fast probed check (no MIR/proofs) with `probe_ident` interned for completion or signature help.
pub fn analyze_probe[S: System + Sync](os: S, io: BlockingIo, target_path: Str, open_files: Map[String, OpenFile], own: OwnFiles, std_cache_dir: Str, probe_ident: Str) -> Snapshot {
    let (root_file, others, pkgs) = resolve_root(os, io, target_path)
    var all = Names.new()
    let probe_name = all.intern(probe_ident.as_bytes(), 0).0
    let std = std_files.parsed(own.std(), os.kind().platform().system, &all, fn(name: Str) -> String => own.find(f"std/{name}".to_string().as_str()).unwrap())
    var changed = build_changed_map(root_file.as_str(), others, open_files)
    if !changed.contains_key(root_file) {
        match io.read_file(root_file.as_str()) {
            Ok(text) => { let _ = changed.insert(root_file.clone(), move text) }
            Err(_) => {
                let empty_prog = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
                return Snapshot(s: Sources(std: std, program: empty_prog), all: all, checked: None, errors: List.new(), hints: List.new(), root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: List.new())
            }
        }
    }
    let norm_target = target_path.replaced("\\", "/")
    match changed.get(norm_target) {
        Some(t) => {
            let cleaned = blank_incomplete_use_lines(t.as_str())
            let _ = changed.insert(move norm_target, move cleaned)
        }
        None => {}
    }
    var before = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
    var program = loader.load_with(io, root_file.as_str(), pkgs, others, changed, &before, &all).0
    if !program.errors.is_empty() && sanitize_failed_uses(program, &changed) {
        var before2 = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
        program = loader.load_with(io, root_file.as_str(), pkgs, others, changed, &before2, &all).0
    }
    let s = Sources(std: std, program: program)
    if !s.program.errors.is_empty() {
        return Snapshot(s: s, all: all, checked: None, errors: List.new(), hints: List.new(), root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: List.new())
    }
    let checked_program = check_program.check_program_probe(s, all, probe_name)
    Snapshot(s: s, all: all, checked: Some(checked_program), errors: List.new(), hints: List.new(), root_file: root_file, std_cache_dir: std_cache_dir.to_string(), workspace_files: List.new())
}
