// Packages from GitHub: their files in the cache of this user, with the git that is installed.
//
//     var store = fetch.open(os, io, own, "ks.lock", false)?      // with `true` for `ksc add`
//     store.need_all(os, io, sources)?                            // these and all that they need, into `store.all`
//
// In the cache, `ksc/packages/github.com/owner/name` has a folder for each commit, a file `COMMIT.hash` with the hash that it had when it was
// fetched, and `git`, a repository without files of its own. All of it can be deleted at any time.

use base.sha256
use driver.lock
use driver.lock.Line
use driver.manifest.Manifest
use driver.project
use driver.system.System
use driver.package_versions
use driver.package_versions.Source
use driver.package_versions.Version
use parse.loader.Extra
use std.sync.AtomicBool
use std.sync.Ordering
use std.thread.thread_scope
use std.time.Duration

// One version, and where its files are.
@derive(Clone)
pub type Fetched {
    pub line: Line,
    // With a `/` at the end.
    pub folder: String,
    pub manifest: Manifest,
}

type Tag {
    version: Version,
    commit: String,
}

// The versions of a repository, by its key.
type Tags {
    key: String,
    all: List[Tag],
}

pub type Store {
    own: String,
    // The name of the lock file, for errors, and what is in it.
    path: String,
    locked: List[Line],
    // Of `ksc add`: asks GitHub for tags, and takes what the lock file does not have.
    adds: bool,
    asked: List[Tags],
    // The program, once it was needed.
    git: String,
    pub all: List[Fetched],
}

// They would send git to another repository or index, as they are there if git itself has started this program from a hook.
comptime let OF_GIT: Array[Str, 10] = ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_OBJECT_DIRECTORY", "GIT_ALTERNATE_OBJECT_DIRECTORIES", "GIT_COMMON_DIR", "GIT_PREFIX", "GIT_SHALLOW_FILE", "GIT_NAMESPACE", "GIT_LITERAL_PATHSPECS"]
// It must not ask for a name or a password, neither here nor in a window: nobody may be there to answer. What the user has stored counts.
comptime let ASKING: Array[Str, 2] = ["GIT_ASKPASS", "SSH_ASKPASS"]
comptime let QUIET: Array[(Str, Str), 2] = [("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never")]
// Git gives up if nothing comes for 30 seconds. It waits 5 minutes for the start of a connection, and there is no setting for that: so `ksc`
// itself ends after a time that is enough for a large package.
comptime let LIMITS: Array[Str, 6] = ["-c", "core.askPass=", "-c", "http.lowSpeedLimit=1", "-c", "http.lowSpeedTime=30"]
comptime let MOST_SECONDS: u64 = 120

pub fn open(io: BlockingIo, own: Str, path: Str, adds: bool) -> Result[Store, String] {
    let locked = match io.read_file(path) {
        Ok(text) => match lock.read(text.as_str()) {
            Ok(found) => found,
            Err(line) => return Err(f"{path}:{line}: this line is wrong: `ksc add` writes this file, so delete the line and run `ksc add`".to_string()),
        },
        Err(IoError.NotFound) => List.new(),
        Err(_) => return Err(f"cannot read `{path}`".to_string()),
    }
    Ok(Store(own: own.to_string(), path: path.to_string(), locked: locked, adds: adds, asked: List.new(), git: String.new(), all: List.new()))
}

// The hash of a package: that of a list with a line for `ks.toml` and each `.ks` file in `src`, sorted by path. `folder` ends with a `/`.
fn hash_of[S: System + Sync](os: S, io: BlockingIo, folder: Str) -> Result[String, String] {
    var files = List[Extra].new()
    project.add_modules(os, f"{folder}src".to_string().as_str(), "", &files)?
    files.push(Extra(name: String.new(), path: f"{folder}{project.FILE}".to_string()))
    files.sort_by(fn(a, b) => a.path < b.path)
    var made = String.new()
    for file in files {
        match io.read_file_bytes(file.path.as_str()) {
            Ok(bytes) => made.write_format(f"{sha256.hex(bytes.as_slice())}  {file.path.as_str()[checked folder.byte_len()..]}\n"),
            Err(_) => return Err(f"cannot read `{file.path}`".to_string()),
        }
    }
    Ok(sha256.hex(made.as_bytes()))
}

// Removes a folder of its own with all that is in it.
fn remove_all[S: System + Sync](os: S, folder: Str) {
    for file in os.files_in(folder).into_iter() { os.remove(os.inside(folder, file.name.as_str()).as_str()) }
    for inner in os.folders_in(folder).into_iter() { remove_all(os, os.inside(folder, inner.as_str()).as_str()) }
    os.remove_folder(folder)
}

fn texts(of: Slice[Str]) -> List[String] {
    var made = List[String].with_capacity(of.len())
    for one in of { made.push(one.to_string()) }
    made
}

impl Store {
    // Finds git, and starts it. What it says about errors goes to the user. With a name, what it prints goes into that file.
    fn run_git[S: System + Sync](inout self, os: S, io: BlockingIo, args: Slice[Str], into: Str) -> Result[bool, String] {
        if self.git.is_empty() {
            self.git = match os.find_program("git") {
                Some(path) => path,
                None => return Err("fetching packages needs `git`, and there is none in `PATH`".to_string()),
            }
            for name in OF_GIT[..] { os.unset(name) }
            for name in ASKING[..] { os.unset(name) }
            for (name, value) in QUIET[..] { os.set(name, value) }
        }
        var list = texts(LIMITS[..])
        for arg in args { list.push(arg.to_string()) }
        let git = self.git.clone()
        let is_done = AtomicBool.new(false)
        var code: Option[i32] = None
        thread_scope(fn [&code](scope) {
            scope.spawn(fn() {
                let start = io.now()
                while io.now().since(start).as_millis() < MOST_SECONDS * 1000 {
                    let _ = io.sleep(Duration.from_millis(10))
                    if is_done.load(Ordering.Acquire) { return }
                }
                io.eprintln(f"error: git did not end within {MOST_SECONDS} seconds, so the network or the server does not answer")
                os.exit(1)
            })
            code = if into.is_empty() { os.run(git.as_str(), list) } else { os.run_for_output(git.as_str(), list, into) }
            is_done.store(true, Ordering.Release)
        })
        match code {
            Some(code) => Ok(code == 0),
            None => Err(f"cannot start `{self.git}`".to_string()),
        }
    }

    // The number in `asked` of the versions of a repository.
    fn ask[S: System + Sync](inout self, os: S, io: BlockingIo, repo: Str) -> Result[usize, String] {
        let key = repo.to_string().lowercased()
        for (i, one) in self.asked.iter().enumerate() { if one.key == key { return Ok(i) } }
        let file = os.inside(os.temporary_folder().as_str(), f"ksc_tags_{os.process()}".to_string().as_str())
        let url = f"https://{repo}".to_string()
        let is_right = self.run_git(os, io, ["ls-remote", "--tags", url.as_str()][..], file.as_str())
        let text = io.read_file(file.as_str())
        os.remove(file.as_str())
        if !is_right? { return Err(f"git cannot read the versions of `{repo}`: is the name right, and may you read it?".to_string()) }
        let found = match text {
            Ok(text) => text,
            Err(_) => return Err(f"cannot read what git found in `{repo}`".to_string()),
        }
        self.asked.push(Tags(key: key, all: tags(found.as_str())))
        Ok(self.asked.len() - 1)
    }

    // The newest version that is no pre-release.
    pub fn newest[S: System + Sync](inout self, os: S, io: BlockingIo, repo: Str) -> Result[Version, String] {
        let at = self.ask(os, io, repo)?
        var best: Option[Version] = None
        for tag in self.asked[checked at].all[..] {
            if !tag.version.pre.is_empty() { continue }
            let is_better = match best {
                Some(before) => before.is_before(tag.version),
                None => true,
            }
            if is_better { best = Some(tag.version.clone()) }
        }
        match best {
            Some(found) => Ok(found),
            None => Err(f"`{repo}` has no version: that is a tag like `v1.0.0`. One with a `-` has to be named, as `{repo}@1.0.0-beta`".to_string()),
        }
    }

    // The commit of a version on GitHub.
    fn commit_of[S: System + Sync](inout self, os: S, io: BlockingIo, of: Source) -> Result[String, String] {
        let at = self.ask(os, io, of.repo.as_str())?
        for tag in self.asked[checked at].all[..] { if tag.version == of.version { return Ok(tag.commit.clone()) } }
        Err(f"`{of.repo}` has no tag `v{of.version.text()}`".to_string())
    }

    // Puts the files of a commit into the cache. `place` is the folder of the repository there.
    fn fetch[S: System + Sync](inout self, os: S, io: BlockingIo, of: Source, commit: Str, place: Str) -> Result[(), String] {
        io.eprintln(f"fetching {of.repo} {of.version.text()}")
        let (bare, made) = (f"{place}/git".to_string(), f"{place}/{commit}.{os.process()}.new".to_string())
        let failed = f"git cannot fetch the commit {commit} of `{of.text()}`".to_string()
        // No hooks of a template, and SHA-1 as GitHub has it.
        if !self.run_git(os, io, ["-c", "init.defaultObjectFormat=sha1", "init", "--quiet", "--bare", "--template=", bare.as_str()][..], "")? { return Err(failed) }
        // The bytes of the commit on every system. This file wins over the settings of the user and over a `.gitattributes`.
        os.make_folder(f"{bare}/info".to_string().as_str())
        if io.write_file(f"{bare}/info/attributes".to_string().as_str(), "* -text -ident -filter -working-tree-encoding\n").is_err() { return Err(f"cannot write in `{bare}`".to_string()) }
        let (git_dir, url) = (f"--git-dir={bare}".to_string(), f"https://{of.repo}".to_string())
        if !self.run_git(os, io, [git_dir.as_str(), "-c", "gc.auto=0", "fetch", "--quiet", "--depth", "1", "--no-tags", "--no-recurse-submodules", url.as_str(), commit][..], "")? { return Err(failed) }
        remove_all(os, made.as_str())
        os.make_folder(made.as_str())
        // That of another version.
        os.remove(f"{bare}/index".to_string().as_str())
        let hooks = f"core.hooksPath={bare}/none".to_string()
        let is_there = self.run_git(os, io, ["-C", made.as_str(), git_dir.as_str(), "--work-tree=.", "-c", hooks.as_str(), "-c", "core.symlinks=false", "checkout", "--quiet", "--force", commit, "--", project.FILE, "src"][..], "")?
        let hash = if is_there { hash_of(os, io, f"{made}/".to_string().as_str()) } else { Err(f"`{of.text()}` is no package of KS: it needs a `{project.FILE}` and a folder `src`".to_string()) }
        let end = f"{place}/{commit}".to_string()
        let result: Result[(), String] = match hash {
            Ok(hash) => {
                // First the hash: so a folder that is there always has one.
                let is_kept = io.write_file(f"{end}.hash".to_string().as_str(), hash.as_str()).is_ok() && os.rename(made.as_str(), end.as_str())
                // Another ksc can have done the same just now.
                if is_kept || !os.files_in(end.as_str()).is_empty() { Ok(()) } else { Err(f"cannot write `{end}`".to_string()) }
            }
            Err(why) => Err(why),
        }
        remove_all(os, made.as_str())
        result
    }

    // One version with its files, right as the lock file or the time of its fetch says.
    pub fn take[S: System + Sync](inout self, os: S, io: BlockingIo, of: Source) -> Result[Fetched, String] {
        for one in self.all { if one.line.of.key() == of.key() && one.line.of.version == of.version { return Ok(one.clone()) } }
        let locked = lock.find(self.locked, of)
        let commit = if self.adds {
            let found = self.commit_of(os, io, of)?
            match locked {
                Some(line) => if line.commit != found {
                    return Err(f"the tag `v{of.version.text()}` of `{of.repo}` was moved: `{self.path}` has the commit {line.commit}, and now it is {found}. If that is right, delete the line and run `ksc add`".to_string())
                },
                None => {}
            }
            found
        } else {
            match locked {
                Some(line) => line.commit.clone(),
                None => return Err(f"`{self.path}` has no line for `{of.text()}`: run `ksc add`".to_string()),
            }
        }
        var place = match os.cache_folder() {
            Some(folder) => os.full_path(folder.as_str()).replaced("\\", "/"),
            None => return Err("there is no folder for a cache: set `HOME`, or `LOCALAPPDATA` on Windows".to_string()),
        }
        os.make_folder(place.as_str())
        let key = of.key()
        for part in ["ksc", "packages"][..] {
            place = f"{place}/{part}".to_string()
            os.make_folder(place.as_str())
        }
        for part in key.split("/") {
            place = f"{place}/{part}".to_string()
            os.make_folder(place.as_str())
        }
        let folder = f"{place}/{commit}/".to_string()
        if os.files_in(folder.as_str()).is_empty() { self.fetch(os, io, of, commit.as_str(), place.as_str())? }
        let hash = hash_of(os, io, folder.as_str())?
        let right = io.read_file(f"{place}/{commit}.hash".to_string().as_str()).unwrap_or(String.new())
        if hash != right { return Err(f"the files of `{of.text()}` are not as they were fetched: delete the folder `{place}/{commit}`, and it is fetched again".to_string()) }
        match locked {
            Some(line) => if line.hash != hash { return Err(f"the files of `{of.text()}` do not have the hash in `{self.path}`".to_string()) },
            None => {}
        }
        let found = match project.read(io, self.own.as_str(), folder.as_str())? {
            Some(found) => found,
            None => return Err(f"cannot read `{folder}{project.FILE}`".to_string()),
        }
        for d in found.manifest.dependencies {
            if d.source.is_none() { return Err(f"`{of.text()}` needs the folder `{d.from}`, which only the project that is built can: its `{d.name}` has to be a repository too".to_string()) }
        }
        let made = Fetched(line: Line(of: of.clone(), commit: commit, hash: hash), folder: folder, manifest: found.manifest.clone())
        self.all.push(made.clone())
        Ok(made)
    }

    // Takes these and all that they need, in every version that is asked for.
    pub fn need_all[S: System + Sync](inout self, os: S, io: BlockingIo, move wanted: List[Source]) -> Result[(), String] {
        self.all = List.new()
        var next = 0usize
        while next < wanted.len() {
            let of = wanted[checked next].clone()
            next += 1
            if wanted[checked ..next - 1].iter().any(fn(before) => before.key() == of.key() && before.version == of.version) { continue }
            let found = self.take(os, io, of)?
            for d in found.manifest.dependencies {
                match d.source {
                    Some(source) => wanted.push(source.clone()),
                    None => {}
                }
            }
        }
        if self.adds { return Ok(()) }
        for line in self.locked {
            if !wanted.iter().any(fn(of) => of.key() == line.of.key() && of.version == line.of.version) { return Err(f"`{self.path}` has a line for `{line.of.text()}`, which nothing needs: run `ksc add`".to_string()) }
        }
        Ok(())
    }

    // The version that is used where this one is needed.
    pub fn used(self, of: Source) -> Option[Fetched] {
        var sources = List[Source].new()
        for one in self.all { sources.push(one.line.of.clone()) }
        let best = package_versions.highest(sources, of)
        for one in self.all { if one.line.of.key() == best.key() && one.line.of.version == best.version { return Some(one.clone()) } }
        None
    }

    // The new lock file, empty if nothing was fetched.
    pub fn lock_text(self) -> String {
        var lines = List[Line].new()
        for one in self.all { lines.push(one.line.clone()) }
        lock.write(lines)
    }
}

// The versions in what `git ls-remote --tags` prints. A tag with a text of its own has a second line, that ends with `^{}` and has the commit.
fn tags(text: Str) -> List[Tag] {
    var made = List[Tag].new()
    for line in text.split("\n") {
        let (commit, name) = line.trim().split_once("\trefs/tags/v").unwrap_or(("", ""))
        let version = match package_versions.version(name.strip_suffix("^{}").unwrap_or(name.clone())) {
            Some(version) => version,
            None => continue,
        }
        if !lock.is_hex(commit, 40) { continue }
        if name.ends_with("^{}") { let _ = made.pop() }
        made.push(Tag(version: version, commit: commit.to_string()))
    }
    made
}
