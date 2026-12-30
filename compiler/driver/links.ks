// Links the objects to a program.

use base.names
use check.attributes
use check.decls.STD
use code.whole.Whole
use driver.options.Options
use driver.options.Pgo
use driver.system.System

pub fn without_ending(path: Str) -> Str {
    var end = path.byte_len()
    for (i, byte) in path.as_bytes().iter().enumerate() { if byte == 46 { end = i } else if byte == 47 || byte == 92 { end = path.byte_len() } }
    path[checked ..end]
}

// The libraries that `@link` names.
fn libraries(w: Whole) -> List[String] {
    var made = List[String].new()
    for (row, of) in w.p.checked_program.heads.decls.rows.iter().enumerate() {
        if w.p.checked_program.heads.decls.module(of) == STD || !w.p.checked_program.heads.has_attribute(w.s, row.wrapping_to_u32(), names.LINK) { continue }
        let name = w.name_in(row.wrapping_to_u32(), names.LINK)
        if !made.iter().any(fn(other) => other == name) { made.push(move name) }
    }
    made
}

// For an error: the packages that need a library, except the one that is built.
fn needing(w: Whole) -> String {
    var made = List[String].new()
    for (row, of) in w.p.checked_program.heads.decls.rows.iter().enumerate() {
        let module = w.p.checked_program.heads.decls.module(of)
        if module == STD || w.p.checked_program.heads.decls.package(module) == 0 || !w.p.checked_program.heads.has_attribute(w.s, row.wrapping_to_u32(), names.LINK) { continue }
        let text = f"`{w.s.program.packages[checked w.p.checked_program.heads.decls.package(module).to_usize()].name}` needs `{w.name_in(row.wrapping_to_u32(), names.LINK)}`".to_string()
        if !made.iter().any(fn(other) => other == text) { made.push(move text) }
    }
    if made.is_empty() { return String.new() }
    let all = made.joined(", ")
    f"; libraries for other packages: {all}".to_string()
}

// The C compiler that links.
pub fn driver[S: System + Sync](os: S) -> String {
    os.variable("KS_CC").unwrap_or("clang".to_string())
}

pub fn link[S: System + Sync](os: S, io: BlockingIo, w: Whole, objects: List[String], o: Options, exe: Str) -> Result[(), String] {
    var words = List[String].new()
    // For the other kind of CPU. The C compiler has to know where the libraries for it are.
    if w.options.system != os.kind() { words.push(f"--target={w.options.system.platform().triple}".to_string()) }
    if o.pgo == Pgo.Train { words.push("-fprofile-generate".to_string()) }
    if o.debug != 0 { words.push("-g".to_string()) }
    // The names of many objects can be longer than a command line.
    let list = f"{exe}.objects".to_string()
    if objects.len() > 1 {
        var lines = String.new()
        for path in objects {
            let name = path.replaced("\\", "/")
            lines.write_format(f"\"{name}\"\n")
        }
        if io.write_file(list.as_str(), lines.as_str()).is_err() { return Err(f"cannot write `{list}`".to_string()) }
        words.push(f"@{list}".to_string())
    } else { for path in objects { words.push(path.clone()) } }
    for dir in o.dirs { words.push(f"-L{dir}".to_string()) }
    var all = libraries(w)
    for lib in o.libs { if !all.iter().any(fn(other) => other == lib) { all.push(lib.clone()) } }
    for lib in all { words.push(f"-l{lib}".to_string()) }
    for word in os.linked().split(" ") { words.push(word.to_string()) }
    words.push("-o".to_string())
    words.push(exe.to_string())
    let linker = driver(os)
    let code = os.run(linker.as_str(), words)
    if objects.len() > 1 { os.remove(list.as_str()) }
    match code {
        Some(0) => Ok(()),
        Some(_) => Err(f"linking with `{linker}` failed{needing(w)}".to_string()),
        None => Err(f"cannot run `{linker}`".to_string()),
    }
}
