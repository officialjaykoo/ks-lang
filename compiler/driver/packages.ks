// The packages of a program: a project, its dependencies and theirs, each once.
//
//     let all = packages.find(os, io, own, project, "src/", &store)?      // `own` is the version of this compiler, `store` that of `fetch.ks`

use driver.fetch.Store
use driver.manifest
use driver.manifest.CPackage
use driver.project
use driver.project.Project
use driver.system.System
use driver.package_versions.Source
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
        if !is_file && !folders.contains(d.name) { continue }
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

// Where a folder is that a package above it names, with a `/` at the end.
fn folder_of(above: Str, from: Str) -> String {
    let own = from.replaced("\\", "/")
    let there = if project.is_absolute(from) { own } else { f"{above}{own}".to_string() }
    if there.ends_with("/") { there } else { f"{there}/".to_string() }
}

fn read(io: BlockingIo, own: Str, above: Str, d: manifest.Dependency, to: Str) -> Result[Project, String] {
    match project.read(io, own, to)? {
        Some(found) => Ok(found),
        None => Err(f"{above}{project.FILE}:{d.line}: the folder `{d.from}` of `{d.name}` has no `{project.FILE}`".to_string()),
    }
}

// The repositories that the project and the folders it needs ask for.
fn sources[S: System + Sync](os: S, io: BlockingIo, own: Str, root: Project) -> Result[List[Source], String] {
    var (made, projects, wholes) = (List[Source].new(), List[Project].new(), List[String].new())
    projects.push(root.clone())
    var next = 0usize
    while next < projects.len() {
        let of = projects[checked next].clone()
        next += 1
        for d in of.manifest.dependencies {
            match d.source {
                Some(source) => {
                    made.push(source.clone())
                    continue
                }
                None => {}
            }
            let to = folder_of(of.folder.as_str(), d.from.as_str())
            let id = whole(os, to.as_str())
            if wholes.contains(id) { continue }
            wholes.push(move id)
            projects.push(read(io, own, of.folder.as_str(), d, to.as_str())?)
        }
    }
    Ok(made)
}

// Gives nothing if the project has no dependencies. `src` is the folder of the root file.
// Also collects all `[c]` sections from the root package and every dependency into `c_packages`.
pub fn find[S: System + Sync](os: S, io: BlockingIo, own: Str, move root: Project, src: Str, inout store: Store, inout c_packages: List[CPackage]) -> Result[List[Package], String] {
    var all = List[Package].new()
    if !root.manifest.c.sources.is_empty() {
        c_packages.push(CPackage(name: root.manifest.name.clone(), folder: root.folder.clone(), c: root.manifest.c.clone()))
    }
    if root.manifest.dependencies.is_empty() { return Ok(all) }
    store.need_all(os, io, sources(os, io, own, root)?)?
    var (projects, wholes) = (List[Project].new(), List[String].new())
    // Of a repository: its key, the version that was asked for first, and by whom.
    var repos = List[(String, Source, String)].new()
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
            let name = d.name.clone()
            let to = match d.source {
                Some(of) => {
                    let who = all[checked next].name.clone()
                    for before in repos {
                        if before.0 == of.key() && !before.1.is_same_line(of) { return Err(f"`{before.2}` needs {before.1.text()}, and `{who}` needs {of.version.text()}: a program can only have one of them".to_string()) }
                    }
                    repos.push((of.key(), of.clone(), who))
                    match store.used(of) {
                        Some(found) => found.folder.clone(),
                        None => return Err(f"`{of.text()}` was not fetched".to_string()),
                    }
                }
                None => folder_of(above.as_str(), d.from.as_str()),
            }
            let id = whole(os, to.as_str())
            var number = 0usize
            while number < wholes.len() && wholes[checked number] != id { number += 1 }
            if number == wholes.len() {
                let found = read(io, own, above.as_str(), d, to.as_str())?
                // In errors it has the name that the user knows.
                let own_name = if next == 0 { name.clone() } else { found.manifest.name.clone() }
                var (shown, count) = (own_name.clone(), 1usize)
                while all.iter().any(fn(other) => other.name == shown) {
                    count += 1
                    shown = f"{own_name}_{count}".to_string()
                }
                all.push(Package(name: shown, folder: f"{to}src/".to_string(), dependencies: List.new()))
                if !found.manifest.c.sources.is_empty() {
                    c_packages.push(CPackage(name: found.manifest.name.clone(), folder: found.folder.clone(), c: found.manifest.c.clone()))
                }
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
