// The packages of a program: a project, its dependencies and theirs, each once.
//
//     let all = packages.find(os, io, own, project, "src/")?      // `own` is the version of this compiler

use driver.project
use driver.project.Project
use driver.system.System
use parse.loader.Dependency
use parse.loader.Package

// One and the same text for a folder, whatever the way to it is.
fn whole[S: System + Sync](os: S, folder: Str) -> String {
    let full = os.full_path(folder).replaced("\\", "/")
    var parts = List[String].new()
    for part in full.split("/") {
        if part == ".." { let _ = parts.pop() } else if !part.is_empty() && part != "." { parts.push(part.to_string()) }
    }
    var made = String.new()
    for part in parts { made.write_format(f"/{part}") }
    // With a drive it is Windows, which does not tell `A` from `a`.
    if full.starts_with("/") { made } else { made.lowercased() }
}

// The name of a dependency must not mean a module of the package too.
fn check_names[S: System + Sync](os: S, of: Project, src: Str) -> Result[(), String] {
    let (files, folders) = (os.files_in(src), os.folders_in(src))
    for d in of.manifest.dependencies {
        let file = f"{d.name}.ks".to_string()
        let is_file = files.iter().any(fn(other) => other.name == file)
        if !is_file && !folders.iter().any(fn(other) => other == d.name) { continue }
        let other = if is_file { file } else { d.name.clone() }
        return Err(f"{of.folder}{project.FILE}:{d.line}: `{d.name}` is a dependency, and also `{src}{other}`: change one of the names".to_string())
    }
    Ok(())
}

// Fails if a package needs itself. `way` has those that lead to it.
fn check_circles(all: List[Package], at: u32, inout way: List[u32], inout done: Set[u32]) -> Result[(), String] {
    if done.contains(at) { return Ok(()) }
    for (i, before) in way.iter().enumerate() {
        if before != at { continue }
        var text = "packages need each other in a circle: ".to_string()
        for number in way[checked i..] { text.write_format(f"`{all[checked number.to_usize()].name}` -> ") }
        text.write_format(f"`{all[checked at.to_usize()].name}`")
        return Err(text)
    }
    way.push(at)
    for of in all[checked at.to_usize()].dependencies[..] { check_circles(all, of.package, &way, &done)? }
    let _ = way.pop()
    let _ = done.insert(at)
    Ok(())
}

// Gives nothing if the project has no dependencies. `src` is the folder of the root file.
pub fn find[S: System + Sync](os: S, io: BlockingIo, own: Str, move root: Project, src: Str) -> Result[List[Package], String] {
    var all = List[Package].new()
    if root.manifest.dependencies.is_empty() { return Ok(all) }
    var (projects, wholes) = (List[Project].new(), List[String].new())
    wholes.push(whole(os, if root.folder.is_empty() { "." } else { root.folder.as_str() }))
    all.push(Package(name: root.manifest.name.clone(), folder: src.to_string(), dependencies: List.new()))
    projects.push(move root)
    var next = 0usize
    while next < projects.len() {
        let folder = all[checked next].folder.clone()
        check_names(os, projects[checked next], folder.as_str())?
        for i in 0..projects[checked next].manifest.dependencies.len() {
            let above = projects[checked next].folder.clone()
            let d = projects[checked next].manifest.dependencies[checked i].clone()
            let (name, from, line) = (d.name.clone(), d.from.replaced("\\", "/"), d.line)
            let there = if project.is_absolute(from.as_str()) { from.clone() } else { f"{above}{from}".to_string() }
            let to = if there.ends_with("/") { there } else { f"{there}/".to_string() }
            let id = whole(os, to.as_str())
            var number = 0usize
            while number < wholes.len() && wholes[checked number] != id { number += 1 }
            if number == wholes.len() {
                let found = match project.read(io, own, to.as_str())? {
                    Some(found) => found,
                    None => return Err(f"{above}{project.FILE}:{line}: the folder `{from}` of `{name}` has no `{project.FILE}`".to_string()),
                }
                // In errors it has the name that the user knows.
                let own_name = if next == 0 { name.clone() } else { found.manifest.name.clone() }
                var (shown, count) = (own_name.clone(), 1usize)
                while all.iter().any(fn(other) => other.name == shown) {
                    count += 1
                    shown = f"{own_name}_{count}".to_string()
                }
                all.push(Package(name: shown, folder: f"{to}src/".to_string(), dependencies: List.new()))
                projects.push(move found)
                wholes.push(move id)
            }
            all[checked next].dependencies.push(Dependency(name: name, package: number.wrapping_to_u32()))
        }
        next += 1
    }
    var (way, done) = (List[u32].new(), Set[u32].new())
    check_circles(all, 0, &way, &done)?
    Ok(all)
}
