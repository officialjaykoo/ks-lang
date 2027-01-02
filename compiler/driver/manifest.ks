// What a `ks.toml` says.
//
//     let found = manifest.read(text, "0.1.0")?      // for this version of ksc

use base.names
use base.names.Names
use driver.toml
use driver.toml.Entry
use driver.toml.Wrong
use driver.package_versions
use driver.package_versions.Source

pub type Dependency {
    pub name: String,
    // As it is written: a folder, or a repository with a version.
    pub from: String,
    // Of a repository.
    pub source: Option[Source],
    pub line: usize,
}

impl Clone for Dependency {
    fn clone(self) -> Dependency {
        let source = match self.source {
            Some(of) => Some(of.clone()),
            None => None,
        }
        Dependency(name: self.name.clone(), from: self.from.clone(), source: source, line: self.line)
    }
}

@derive(Clone)
pub type CConfig {
    pub sources: List[String],
    pub include: List[String],
    pub defines: List[String],
    pub flags: List[String],
    pub line: usize,
}

@derive(Clone)
pub type CPackage {
    pub name: String,
    // Package root folder (empty or ending with `/`).
    pub folder: String,
    pub c: CConfig,
}

@derive(Clone)
pub type Manifest {
    pub name: String,
    pub dependencies: List[Dependency],
    // Folders with libraries of C, as they are written.
    pub dirs: List[String],
    pub c: CConfig,
}

fn wrong[T](line: usize, move text: String) -> Result[T, Wrong] { Err(Wrong(line: line, text: text)) }

// The three numbers of a version.
pub fn version(text: Str) -> Option[(usize, usize, usize)] {
    var numbers = List[usize].with_capacity(3)
    for part in text.split(".") {
        let is_number = !part.is_empty() && part.bytes().all(fn(byte) => byte >= 48 && byte <= 57)
        if !is_number || (part.byte_len() > 1 && part.starts_with("0")) { return None }
        numbers.push(part.try_parse_usize()?)
    }
    if numbers.len() == 3 { Some((numbers[0], numbers[1], numbers[2])) } else { None }
}

// Whether a package can have the name: a word in lower case.
pub fn is_name(text: Str) -> bool {
    if text.is_empty() || text == "std" { return false }
    let first = text.as_bytes()[checked 0]
    if !(first >= 97 && first <= 122 && text.bytes().all(fn(byte) => (byte >= 97 && byte <= 122) || (byte >= 48 && byte <= 57) || byte == 95)) { return false }
    var all = Names.new()
    let (id, _) = all.intern(text.as_bytes(), 0)
    id > names.LAST_RESERVED
}

pub fn not_a_name(text: Str) -> String { f"`{text}` cannot be the name of a package: use letters in lower case, digits and `_`, with a letter first".to_string() }

fn only(entry: Entry) -> Result[String, Wrong] {
    if entry.is_list || entry.values.len() != 1 { return wrong(entry.line, f"`{entry.key}` is one string".to_string()) }
    Ok(entry.values[checked 0].clone())
}

// Whether a relative path stays inside the package folder (not absolute, never climbs above root).
pub fn is_inside_package(path: Str) -> bool {
    if path.is_empty() || path.starts_with("/") || path.starts_with("\\") || path.contains(":") { return false }
    var depth = 0isize
    for part in path.replaced("\\", "/").split("/") {
        if part == ".." {
            depth -= 1
            if depth < 0 { return false }
        } else if !part.is_empty() && part != "." {
            depth += 1
        }
    }
    true
}

fn is_c_ident(text: Str) -> bool {
    if text.is_empty() { return false }
    let bs = text.as_bytes()
    let b0 = bs[checked 0]
    if !((b0 >= 65 && b0 <= 90) || (b0 >= 97 && b0 <= 122) || b0 == 95) { return false }
    for b in bs {
        if !((b >= 65 && b <= 90) || (b >= 97 && b <= 122) || (b >= 48 && b <= 57) || b == 95) { return false }
    }
    true
}

// Strict whitelist of harmless C compiler flags for `[c].flags`. Refuses plugins, code loading, file writing, etc.
pub fn is_safe_c_flag(flag: Str) -> bool {
    let allowed = [
        "-ansi", "-w",
        "-std=c89", "-std=c90", "-std=c99", "-std=c11", "-std=c17", "-std=c18", "-std=c23",
        "-std=gnu89", "-std=gnu90", "-std=gnu99", "-std=gnu11", "-std=gnu17", "-std=gnu18", "-std=gnu23",
        "-funsigned-char", "-fsigned-char", "-fno-strict-aliasing", "-fstrict-aliasing",
        "-fno-math-errno", "-fno-trapping-math", "-fwrapv", "-fno-common", "-fcommon",
        "-fno-omit-frame-pointer", "-fomit-frame-pointer", "-fPIC", "-fpic",
        "-fno-exceptions", "-fno-asynchronous-unwind-tables", "-ffunction-sections", "-fdata-sections",
        "-fvisibility=hidden", "-fvisibility=default", "-ffast-math", "-fno-fast-math",
    ]
    if allowed[..].contains(flag) { return true }
    // Warning flags `-W...` except driver pass-throughs (`-Wl,`, `-Wa,`, `-Wp,`).
    if flag.starts_with("-W") && flag.byte_len() >= 3 && !flag.contains(",") {
        let rest = flag[checked 2..]
        if rest.bytes().all(fn(b) => (b >= 65 && b <= 90) || (b >= 97 && b <= 122) || (b >= 48 && b <= 57) || b == 45 || b == 95 || b == 61) {
            return true
        }
    }
    // `-U<ident>`
    if flag.starts_with("-U") && flag.byte_len() >= 3 {
        return is_c_ident(flag[checked 2..])
    }
    false
}

fn is_valid_define(def: Str) -> bool {
    if def.is_empty() { return false }
    match def.split_once("=") {
        Some((name, _)) => is_c_ident(name),
        None => is_c_ident(def),
    }
}

// What a `ks.toml` says. `own` is the version of this compiler.
pub fn read(text: Str, own: Str) -> Result[Manifest, Wrong] {
    var made = Manifest(name: String.new(), dependencies: List.new(), dirs: List.new(), c: CConfig(sources: List.new(), include: List.new(), defines: List.new(), flags: List.new(), line: 0))
    var last = 1usize
    for table in toml.read(text)?.into_iter() {
        if table.name.as_str() == "package" { last = table.line }
        if table.name.as_str() == "c" { made.c.line = table.line }
        if !["", "package", "dependencies", "link", "c"][..].contains(table.name.as_str()) { return wrong(table.line, f"unknown table `[{table.name}]`".to_string()) }
        for entry in table.entries {
            if table.name.as_str() == "package" && entry.key.as_str() == "name" {
                made.name = only(entry)?
                if !is_name(made.name.as_str()) { return wrong(entry.line, not_a_name(made.name.as_str())) }
            } else if table.name.as_str() == "package" && (entry.key.as_str() == "ksc" || entry.key.as_str() == "pado") {
                let least = only(entry)?
                match version(least.as_str()) {
                    Some(numbers) => if version(own).unwrap() < numbers { return wrong(entry.line, f"this package needs ksc {least} or later, and this is ksc {own}".to_string()) },
                    None => return wrong(entry.line, f"`{least}` is no version: it has three numbers, as `0.1.0`".to_string()),
                }
            } else if table.name.as_str() == "link" && entry.key.as_str() == "dirs" {
                if !entry.is_list { return wrong(entry.line, "`dirs` is a list of strings".to_string()) }
                made.dirs = entry.values.clone()
            } else if table.name.as_str() == "c" && entry.key.as_str() == "sources" {
                if !entry.is_list { return wrong(entry.line, "`sources` is a list of strings".to_string()) }
                for s in entry.values {
                    if !is_inside_package(s.as_str()) { return wrong(entry.line, f"C source path `{s}` must stay inside the package".to_string()) }
                }
                made.c.sources = entry.values.clone()
            } else if table.name.as_str() == "c" && entry.key.as_str() == "include" {
                if !entry.is_list { return wrong(entry.line, "`include` is a list of strings".to_string()) }
                for s in entry.values {
                    if !is_inside_package(s.as_str()) { return wrong(entry.line, f"C include path `{s}` must stay inside the package".to_string()) }
                }
                made.c.include = entry.values.clone()
            } else if table.name.as_str() == "c" && entry.key.as_str() == "defines" {
                if !entry.is_list { return wrong(entry.line, "`defines` is a list of strings".to_string()) }
                for d in entry.values {
                    if !is_valid_define(d.as_str()) { return wrong(entry.line, f"invalid C define `{d}` in `[c].defines`".to_string()) }
                }
                made.c.defines = entry.values.clone()
            } else if table.name.as_str() == "c" && entry.key.as_str() == "flags" {
                if !entry.is_list { return wrong(entry.line, "`flags` is a list of strings".to_string()) }
                for fl in entry.values {
                    if !is_safe_c_flag(fl.as_str()) { return wrong(entry.line, f"flag `{fl}` is not allowed in `[c].flags`".to_string()) }
                }
                made.c.flags = entry.values.clone()
            } else if table.name.as_str() == "dependencies" {
                let from = only(entry)?
                if !is_name(entry.key.as_str()) { return wrong(entry.line, not_a_name(entry.key.as_str())) }
                if from.is_empty() { return wrong(entry.line, f"`{entry.key}` needs a repository, as `github.com/OWNER/NAME@1.2.0`, or a folder, as `../shapes`".to_string()) }
                var source: Option[Source] = None
                if package_versions.is_source(from.as_str()) {
                    match package_versions.source(from.as_str()) {
                        Ok(found) => { source = Some(found) }
                        Err(why) => return wrong(entry.line, move why),
                    }
                }
                made.dependencies.push(Dependency(name: entry.key.clone(), from: from, source: source, line: entry.line))
            } else {
                let place = if table.name.is_empty() { "in front of the first table".to_string() } else { f"in `[{table.name}]`".to_string() }
                return wrong(entry.line, f"unknown key `{entry.key}` {place}".to_string())
            }
        }
    }
    if made.name.is_empty() { return wrong(last, "`[package]` needs a `name`".to_string()) }
    Ok(made)
}

// The text of a `ks.toml` with this dependency, as a new line or in the one that has the name. All else stays as it is.
pub fn with_dependency(text: Str, name: Str, from: Str) -> Result[String, Wrong] {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" }
    let new = f"{name} = \"{from}\"".to_string()
    // The line that the new one comes behind.
    var after = 0usize
    for table in toml.read(text)?.into_iter() {
        if table.name.as_str() != "dependencies" { continue }
        after = table.line
        for entry in table.entries {
            if entry.key.as_str() == name { return Ok(with_line(text, entry.line, fn(old: Str) => old.replaced(only_value(entry).as_str(), from))) }
            after = entry.line
        }
    }
    if after > 0 { return Ok(with_line(text, after, fn(old: Str) => f"{old}{end}{new}".to_string())) }
    let gap = if text.is_empty() || text.ends_with("\n") { "" } else { end }
    Ok(f"{text}{gap}{end}[dependencies]{end}{new}{end}".to_string())
}

fn only_value(entry: Entry) -> String { entry.values[checked 0].clone() }

// With another text for one line, the first being 1.
fn with_line(text: Str, number: usize, change: fn(Str) -> String) -> String {
    var made = String.new()
    for (i, line) in text.split("\n").enumerate() {
        if i > 0 { made.push('\n') }
        if i + 1 != number {
            made.push_str(line)
            continue
        }
        let own = line.strip_suffix("\r").unwrap_or(line.clone())
        made.push_str(change(own).as_str())
        if own.byte_len() < line.byte_len() { made.push('\r') }
    }
    made
}
