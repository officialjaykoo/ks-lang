// `ksc fmt`: formats KS source files in place, checks formatting, or formats stdin to stdout.

use driver.commands
use driver.format_code
use driver.format_code.FormatResult
use driver.options
use driver.project
use driver.show
use driver.show.Shown
use driver.system.System

fn should_skip_dir(name: Str) -> bool {
    name.starts_with(".") || name == "build" || name == "target" || name == "deps" || name == "vendor" || name == "node_modules"
}

fn collect_dir[S: System + Sync](os: S, folder: Str, inout out: List[String]) {
    var files = os.files_in(folder)
    files.sort_by(fn(a, b) => a.name < b.name)
    for f in files {
        if f.name.ends_with(".ks") || f.name.ends_with(".pa") {
            let p = if folder == "." || folder.is_empty() { f.name.clone() } else { f"{folder}/{f.name}".to_string() }
            out.push(move p)
        }
    }
    var dirs = os.folders_in(folder)
    dirs.sort()
    for d in dirs {
        if should_skip_dir(d.as_str()) { continue }
        let sub = if folder == "." || folder.is_empty() { d.clone() } else { f"{folder}/{d}".to_string() }
        collect_dir(os, sub.as_str(), &out)
    }
}

fn read_all_stdin[S: System + Sync](os: S) -> Result[String, String] {
    var all = List[u8].new()
    loop {
        let chunk = os.read_stdin(65536)
        if chunk.is_empty() { break }
        all.extend_from_slice(chunk[..])
    }
    match String.try_from_utf8(Bytes.from_slice(all[..])) {
        Ok(s) => Ok(s),
        Err(_) => Err("stdin is not valid UTF-8".to_string()),
    }
}

fn trim_trailing_sep(path: Str) -> Str {
    var end = path.byte_len()
    while end > 1 && (path.as_bytes()[checked end - 1] == 47u8 || path.as_bytes()[checked end - 1] == 92u8) {
        end -= 1
    }
    path[checked ..end]
}

fn find_project_src[S: System + Sync](os: S, io: BlockingIo) -> Result[String, String] {
    let here = os.full_path(".")
    let depth = here.as_str().bytes().filter(fn(byte) => byte == 47 || byte == 92).count()
    var folder = String.new()
    for _ in 0..depth + 1 {
        match project.read(io, commands.VERSION, folder.as_str())? {
            Some(found) => {
                let src = f"{found.folder}src".to_string()
                return Ok(src)
            }
            None => folder.push_str("../"),
        }
    }
    Err(f"no `{project.FILE}` in this folder or above it; pass paths to `ksc fmt PATH...`".to_string())
}

pub fn run[S: System + Sync](os: S, io: BlockingIo, args: List[String]) -> Result[(), String] {
    var check_only = false
    var use_stdin = false
    var inputs = List[String].new()

    for i in 2..args.len() {
        let a = args[checked i].as_str()
        if a == "--check" {
            check_only = true
        } else if a == "--stdin" {
            use_stdin = true
        } else if a.starts_with("-") {
            return Err(options.unknown_flag_msg(a, ["--check", "--stdin", "--help", "-h"][..]))
        } else {
            inputs.push(a.to_string())
        }
    }

    if use_stdin {
        if !inputs.is_empty() {
            return Err("cannot pass paths together with `--stdin`".to_string())
        }
        os.set_binary_stdio()
        let src = read_all_stdin(os)?
        match format_code.format_source(src.as_str()) {
            FormatResult.Ok(formatted) => {
                if check_only {
                    if formatted != src { return Err(String.new()) }
                    return Ok(())
                }
                if !os.write_stdout(formatted.as_bytes()) {
                    return Err("failed to write formatted output to stdout".to_string())
                }
                return Ok(())
            }
            FormatResult.SyntaxErrors(errs) => {
                var shown = List[Shown].new()
                for e in errs {
                    shown.push(Shown(path: "<stdin>".to_string(), src: Some(src.clone()), is_std: false, report: e.clone()))
                }
                io.eprint(show.all(shown, false).as_str())
                return Err(String.new())
            }
            FormatResult.Bug(why) => {
                return Err(f"internal formatter bug (ksc bug, nothing written): {why}".to_string())
            }
        }
    }

    var files = List[String].new()
    if inputs.is_empty() {
        let src_dir = find_project_src(os, io)?
        collect_dir(os, src_dir.as_str(), &files)
    } else {
        for raw in inputs {
            let p = trim_trailing_sep(raw.as_str())
            match io.stat(p) {
                Ok(info) => {
                    if info.is_dir {
                        collect_dir(os, p, &files)
                    } else {
                        files.push(p.to_string())
                    }
                }
                Err(_) => return Err(f"cannot access `{p}`".to_string()),
            }
        }
    }

    var had_error = false
    var changed_count = 0usize

    for path in files {
        let src = match io.read_file(path.as_str()) {
            Ok(s) => s,
            Err(_) => {
                io.eprintln(f"error: cannot read `{path}`")
                had_error = true
                continue
            }
        }
        match format_code.format_source(src.as_str()) {
            FormatResult.Ok(formatted) => {
                if formatted != src {
                    changed_count += 1
                    if check_only {
                        io.println(path.as_str())
                    } else if io.write_file(path.as_str(), formatted.as_str()).is_err() {
                        io.eprintln(f"error: cannot write `{path}`")
                        had_error = true
                    }
                }
            }
            FormatResult.SyntaxErrors(errs) => {
                var shown = List[Shown].new()
                for e in errs {
                    shown.push(Shown(path: path.clone(), src: Some(src.clone()), is_std: false, report: e.clone()))
                }
                io.eprint(show.all(shown, false).as_str())
                had_error = true
            }
            FormatResult.Bug(why) => {
                io.eprintln(f"error: internal formatter bug on `{path}` (ksc bug, nothing written): {why}")
                had_error = true
            }
        }
    }

    if had_error || (check_only && changed_count > 0) {
        return Err(String.new())
    }
    Ok(())
}
