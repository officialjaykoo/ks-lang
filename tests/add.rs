//! `pado add`, `pado.lock` and the cache, with git repositories in a temporary folder and no network: git itself is told to look there for
//! `https://github.com/`. Only the compiler in Pado has them, so with the one in Rust these tests do nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

struct Place {
    folder: PathBuf,
}

/// An empty folder, or nothing if this compiler has no packages.
fn place(name: &str) -> Option<Place> {
    let folder = std::env::temp_dir().join(format!("pado_add_{name}"));
    if folder.exists() {
        remove(&folder);
    }
    std::fs::create_dir_all(folder.join("cache")).unwrap();
    let made = Place { folder };
    // With settings that change the ends of lines, run a program after each checkout, and make the tests fail if any of it is used.
    let here = made.folder.to_string_lossy().replace('\\', "/");
    let config = format!("[user]\nname = t\nemail = t@example.com\n[core]\nautocrlf = true\nhooksPath = \"{here}/hooks\"\n[url \"{here}/hub/\"]\ninsteadOf = https://github.com/\n[url \"{here}/hub/a/\"]\ninsteadOf = https://github.com/A/\n[uploadpack]\nallowAnySHA1InWant = true\n");
    write(&made.folder, "gitconfig", &config);
    write(&made.folder, "hooks/post-checkout", "#!/bin/sh\necho hook > \"$(dirname \"$0\")/ran\"\n");
    #[cfg(unix)]
    std::fs::set_permissions(made.folder.join("hooks/post-checkout"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    if made.pado("", &["help"]).1.contains("pado.lock") {
        return Some(made);
    }
    eprintln!("skipped: this pado has no packages");
    None
}

/// Also the objects of git, which cannot be written.
fn remove(folder: &Path) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            remove(&path);
            continue;
        }
        let mut rights = std::fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        rights.set_readonly(false);
        std::fs::set_permissions(&path, rights).unwrap();
        std::fs::remove_file(&path).unwrap();
    }
    std::fs::remove_dir(folder).unwrap();
}

fn write(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Place {
    fn command(&self, program: &str, folder: &str) -> Command {
        let mut made = Command::new(program);
        made.current_dir(self.folder.join(folder)).env("NO_COLOR", "1");
        made.env("GIT_CONFIG_GLOBAL", self.folder.join("gitconfig")).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0");
        made.env("XDG_CACHE_HOME", self.folder.join("cache")).env("LOCALAPPDATA", self.folder.join("cache"));
        made
    }

    fn git(&self, folder: &str, args: &[&str]) -> String {
        let out = self.command("git", folder).args(["-c", "core.autocrlf=false", "-c", "core.hooksPath=none"]).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn pado(&self, folder: &str, args: &[&str]) -> (bool, String) {
        let out = self.command(env!("CARGO_BIN_EXE_pado"), folder).args(args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        (out.status.success(), text.replace("\r\n", "\n"))
    }

    fn right(&self, args: &[&str]) -> String {
        let (is_right, text) = self.pado("app", args);
        assert!(is_right, "pado {args:?}: {text}");
        text
    }

    fn wrong(&self, args: &[&str], why: &str) {
        let (is_right, text) = self.pado("app", args);
        assert!(!is_right && text.contains(why), "pado {args:?}: {text}");
    }

    /// A version of the package `a/NAME`, whose `it()` gives a number, with these lines under `[dependencies]`.
    fn publish(&self, name: &str, version: &str, number: i64, needs: &str) {
        let folder = format!("hub/a/{name}");
        if !self.folder.join(&folder).exists() {
            std::fs::create_dir_all(self.folder.join(&folder)).unwrap();
            self.git(&folder, &["init", "-q"]);
        }
        self.write(&format!("{folder}/pado.toml"), &format!("[package]\nname = \"{name}\"\n\n[dependencies]\n{needs}"));
        self.write(&format!("{folder}/src/lib.pa"), &format!("pub fn it() -> i64 {{ {number} }}\n"));
        self.commit(&folder, version);
    }

    fn commit(&self, folder: &str, version: &str) {
        self.git(folder, &["add", "."]);
        self.git(folder, &["commit", "-q", "--allow-empty", "-m", "x"]);
        self.git(folder, &["tag", &format!("v{version}")]);
    }

    /// The program that is built, which prints the number of each of these packages.
    fn app(&self, needs: &str, uses: &[&str]) {
        self.write("app/pado.toml", &format!("[package]\nname = \"app\"\n{needs}"));
        let (mut head, mut body) = (String::new(), String::new());
        for name in uses {
            head += &format!("use {name}\n");
            body += &format!("    io.println(f\"{{{name}.it()}}\")\n");
        }
        self.write("app/src/main.pa", &format!("{head}\nfn main() {{\n    let io = BlockingIo.new()\n{body}}}\n"));
    }

    fn write(&self, name: &str, text: &str) {
        write(&self.folder, name, text);
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.folder.join(name)).unwrap()
    }

    /// Where a commit of `a/NAME` is in the cache.
    fn cached(&self, name: &str, tag: &str) -> String {
        format!("cache/pado/packages/github.com/a/{name}/{}", self.git(&format!("hub/a/{name}"), &["rev-parse", &format!("{tag}^{{commit}}")]))
    }
}

#[test]
fn adds_and_changes() {
    let Some(p) = place("adds") else { return };
    p.publish("json", "1.2.0", 12, "");
    p.publish("json", "1.10.0", 110, "");
    p.publish("json", "2.0.0-beta.1", 200, "");
    p.app("", &["json"]);
    p.wrong(&["check"], "cannot find module `json`");
    // The newest that is no pre-release.
    let text = p.right(&["add", "github.com/a/json"]);
    assert!(text.contains("fetching github.com/a/json 1.10.0") && text.contains("added json = \"github.com/a/json@1.10.0\""), "{text}");
    assert_eq!(p.read("app/pado.toml"), "[package]\nname = \"app\"\n\n[dependencies]\njson = \"github.com/a/json@1.10.0\"\n");
    assert_eq!(p.right(&["run"]), "110\n");
    let lock = p.read("app/pado.lock");
    assert!(lock.starts_with("github.com/a/json 1.10.0 ") && lock.lines().count() == 1, "{lock}");
    // Another version keeps the name that the line has, and an older one is no error.
    let own = p.read("app/pado.toml").replace("json =", "j =").replace("0\"\n", "0\" # mine\n");
    p.write("app/pado.toml", &own);
    p.right(&["add", "https://github.com/A/json.git@v1.2.0"]);
    assert!(p.read("app/pado.toml").ends_with("j = \"github.com/A/json@1.2.0\" # mine\n"), "{}", p.read("app/pado.toml"));
    p.wrong(&["run"], "cannot find module `json`");
    // From a folder inside of the project, and a pre-release by its name.
    let (is_right, text) = p.pado("app/src", &["add", "github.com/a/json@2.0.0-beta.1"]);
    assert!(is_right, "{text}");
    assert!(p.read("app/pado.lock").starts_with("github.com/a/json 2.0.0-beta.1 "));
    // After an edit by hand.
    p.app("[dependencies]\njson = \"github.com/a/json@1.2.0\"\n", &["json"]);
    p.wrong(&["run"], "has no line for `github.com/a/json 1.2.0`: run `pado add`");
    p.right(&["add"]);
    assert_eq!(p.right(&["run"]), "12\n");
    p.app("[dependencies]\n", &[]);
    p.right(&["add"]);
    assert!(!p.folder.join("app/pado.lock").exists());

    let before = p.read("app/pado.toml");
    for (args, why) in [
        (&["add", "github.com/a/json@1.3.0"][..], "has no tag `v1.3.0`"),
        (&["add", "github.com/a/json@1.3"], "`1.3` is no version"),
        (&["add", "github.com/a/none"], "git cannot read the versions of `github.com/a/none`"),
        (&["add", "github.com/a/--upload-pack=x"], "is no repository"),
        (&["add", "../json"], "A folder is a line under `[dependencies]`"),
        (&["add", "--all"], "unknown flag"),
        (&["add", "a", "b"], "unexpected extra input"),
    ] {
        p.wrong(args, why);
    }
    assert_eq!(p.read("app/pado.toml"), before);
    assert!(!p.folder.join("app/pado.lock").exists());
    assert!(!p.folder.join("hooks/ran").exists());
}

#[test]
fn versions_of_a_program() {
    let Some(p) = place("versions") else { return };
    let need = |name: &str, version: &str| format!("{name} = \"github.com/a/{name}@{version}\"\n");
    for (version, number) in [("1.0.0", 100), ("1.1.0", 110), ("1.2.0", 120), ("2.0.0", 200)] {
        p.publish("base", version, number, "");
    }
    p.publish("one", "1.0.0", 1, &need("base", "1.1.0"));
    p.publish("two", "1.0.0", 2, &need("base", "2.0.0"));
    p.app(&format!("[dependencies]\n{}{}", need("base", "1.0.0"), need("one", "1.0.0")), &["base", "one"]);
    p.right(&["add"]);
    // The highest that is asked for, and not the newest. The other one has a line too.
    assert_eq!(p.right(&["run"]), "110\n1\n");
    let lock = p.read("app/pado.lock");
    assert_eq!(lock.lines().map(|line| line.split(' ').nth(1).unwrap()).collect::<Vec<_>>(), ["1.0.0", "1.1.0", "1.0.0"]);
    let text = p.right(&["add", "github.com/a/base@1.0.0"]);
    assert!(text.contains("note: 1.1.0 is used"), "{text}");
    // A build needs neither the repositories nor the network, and never writes the file.
    std::fs::rename(p.folder.join("hub"), p.folder.join("away")).unwrap();
    assert_eq!(p.right(&["run"]), "110\n1\n");
    p.right(&["check"]);
    assert_eq!(p.read("app/pado.lock"), lock);
    std::fs::rename(p.folder.join("away"), p.folder.join("hub")).unwrap();
    // On a new machine it fetches the same.
    remove(&p.folder.join("cache"));
    std::fs::create_dir(p.folder.join("cache")).unwrap();
    let text = p.right(&["run"]);
    assert!(text.contains("110\n1\n") && text.contains("fetching github.com/a/one 1.0.0"), "{text}");
    // A line too many.
    p.app(&format!("[dependencies]\n{}", need("base", "1.0.0")), &["base"]);
    p.wrong(&["run"], "which nothing needs: run `pado add`");
    p.right(&["add"]);
    assert_eq!(p.right(&["run"]), "100\n");
    // Two that do not fit.
    let before = p.read("app/pado.toml");
    p.wrong(&["add", "github.com/a/two"], "`app` needs github.com/a/base 1.0.0, and `two` needs 2.0.0: a program can only have one of them");
    assert_eq!(p.read("app/pado.toml"), before);
    // A folder that needs a repository. The lock file is that of the project.
    p.write("near/pado.toml", &format!("[package]\nname = \"near\"\n\n[dependencies]\n{}", need("base", "1.2.0")));
    p.write("near/src/lib.pa", "use base\n\npub fn it() -> i64 { base.it() }\n");
    p.app(&format!("[dependencies]\n{}near = \"../near\"\n", need("base", "1.0.0")), &["base", "near"]);
    p.right(&["add"]);
    assert_eq!(p.right(&["run"]), "120\n120\n");
    // One from a repository cannot need a folder.
    p.publish("bad", "1.0.0", 1, "near = \"../near\"\n");
    p.wrong(&["add", "github.com/a/bad"], "`github.com/a/bad 1.0.0` needs the folder `../near`");
}

#[test]
fn what_was_changed_is_found() {
    let Some(p) = place("changed") else { return };
    p.publish("json", "1.0.0", 1, "");
    p.app("[dependencies]\njson = \"github.com/a/json@1.0.0\"\n", &["json"]);
    p.right(&["add"]);
    assert_eq!(p.right(&["run"]), "1\n");
    // In the cache: a file with other text, and one that was not there.
    let folder = p.cached("json", "v1.0.0");
    let text = p.read(&format!("{folder}/src/lib.pa"));
    p.write(&format!("{folder}/src/lib.pa"), "pub fn it() -> i64 { 2 }\n");
    p.wrong(&["run"], "are not as they were fetched: delete the folder");
    p.wrong(&["add"], "are not as they were fetched");
    p.write(&format!("{folder}/src/lib.pa"), &text);
    p.write(&format!("{folder}/src/more.pa"), "");
    p.wrong(&["run"], "are not as they were fetched");
    remove(&p.folder.join(&folder));
    assert!(p.right(&["run"]).contains("1\n"));
    // In the lock file.
    let lock = p.read("app/pado.lock");
    p.write("app/pado.lock", &format!("{}{}\n", &lock[..lock.len() - 65], "0".repeat(64)));
    p.wrong(&["run"], "do not have the hash in `pado.lock`");
    p.write("app/pado.lock", "<<<<<<< HEAD\n");
    p.wrong(&["run"], "pado.lock:1: this line is wrong");
    p.write("app/pado.lock", &lock);
    // A tag that was moved: who has the line builds what was there.
    p.write("hub/a/json/src/lib.pa", "pub fn it() -> i64 { 3 }\n");
    p.git("hub/a/json", &["commit", "-q", "-a", "-m", "x"]);
    p.git("hub/a/json", &["tag", "-f", "v1.0.0"]);
    remove(&p.folder.join("cache"));
    std::fs::create_dir(p.folder.join("cache")).unwrap();
    assert!(p.right(&["run"]).contains("1\n"));
    p.wrong(&["add"], "the tag `v1.0.0` of `github.com/a/json` was moved");
    std::fs::remove_file(p.folder.join("app/pado.lock")).unwrap();
    p.right(&["add"]);
    assert_eq!(p.right(&["run"]), "3\n");
}

#[test]
fn the_bytes_of_the_commit() {
    let Some(p) = place("bytes") else { return };
    p.publish("json", "0.1.0", 1, "");
    // A repository that wants other ends of lines, and text put in.
    p.write("hub/a/json/.gitattributes", "* text eol=crlf ident\n");
    let text = "// $Id$\npub fn it() -> i64 { 2 }\n";
    p.write("hub/a/json/src/lib.pa", text);
    p.write("hub/a/json/README.md", "x\n");
    p.git("hub/a/json", &["add", "."]);
    p.git("hub/a/json", &["commit", "-q", "-m", "x"]);
    // A tag with a text of its own.
    p.git("hub/a/json", &["tag", "-a", "v0.2.0", "-m", "x"]);
    p.app("", &["json"]);
    // As if a hook of git had started it: the index of that repository stays as it is.
    let index = std::fs::read(p.folder.join("hub/a/json/.git/index")).unwrap();
    let mut command = p.command(env!("CARGO_BIN_EXE_pado"), "app");
    command.env("GIT_DIR", p.folder.join("hub/a/json/.git")).env("GIT_INDEX_FILE", p.folder.join("hub/a/json/.git/index"));
    let out = command.args(["add", "github.com/a/json"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read(p.folder.join("hub/a/json/.git/index")).unwrap(), index);
    let folder = p.cached("json", "v0.2.0");
    assert_eq!(p.read(&format!("{folder}/src/lib.pa")), text);
    // Only what the hash is over.
    assert!(!p.folder.join(&folder).join("README.md").exists());
    assert_eq!(p.right(&["run"]), "2\n");
    assert!(!p.folder.join("hooks/ran").exists());

    // Not a package, and a file that no `use` can name.
    p.write("hub/a/other/README.md", "x\n");
    p.git("hub/a/other", &["init", "-q"]);
    p.commit("hub/a/other", "1.0.0");
    p.wrong(&["add", "github.com/a/other"], "is no package of Pado");
    p.write("hub/a/json/src/a-b.pa", "");
    p.commit("hub/a/json", "0.3.0");
    p.wrong(&["add", "github.com/a/json"], "has a name that no `use` can have");
    let left: Vec<_> = std::fs::read_dir(p.folder.join("cache/pado/packages/github.com/a/json")).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).filter(|name| name.contains(".new")).collect();
    assert!(left.is_empty(), "{left:?}");
    // The name is taken.
    p.app("[dependencies]\njson = \"../json\"\n", &[]);
    p.write("json/pado.toml", "[package]\nname = \"json\"\n");
    p.write("json/src/lib.pa", "");
    p.wrong(&["add", "github.com/a/json@0.2.0"], "`json` is already another dependency");
    // Without git. The other folders stay: on Windows one has the DLLs of `pado`.
    let folders = std::env::var_os("PATH").unwrap();
    let path = std::env::join_paths(std::env::split_paths(&folders).filter(|folder| !folder.join(format!("git{}", std::env::consts::EXE_SUFFIX)).exists())).unwrap();
    let mut command = p.command(env!("CARGO_BIN_EXE_pado"), "app");
    let out = command.env("PATH", path).args(["add", "github.com/a/json"]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stderr).contains("needs `git`"));
}

#[test]
fn c_files_must_stay_in_src_and_are_hashed() {
    let Some(p) = place("c_src") else { return };
    let host = ["github", "com"].join(".");
    // Package with C source outside `src` is refused.
    p.write("hub/a/badsrc/pado.toml", "[package]\nname = \"badsrc\"\n\n[c]\nsources = [\"c/foo.c\"]\n");
    p.write("hub/a/badsrc/src/lib.pa", "pub fn it() -> i64 { 1 }\n");
    p.write("hub/a/badsrc/c/foo.c", "int foo(void) { return 1; }\n");
    p.git("hub/a/badsrc", &["init", "-q"]);
    p.commit("hub/a/badsrc", "1.0.0");
    p.app("", &[]);
    p.wrong(&["add", &format!("{host}/a/badsrc")], "outside `src`");

    // Package with C include folder outside `src` is refused.
    p.write("hub/a/badinc/pado.toml", "[package]\nname = \"badinc\"\n\n[c]\nsources = [\"src/foo.c\"]\ninclude = [\"inc\"]\n");
    p.write("hub/a/badinc/src/lib.pa", "pub fn it() -> i64 { 1 }\n");
    p.write("hub/a/badinc/src/foo.c", "int foo(void) { return 1; }\n");
    p.write("hub/a/badinc/inc/foo.h", "#define FOO 1\n");
    p.git("hub/a/badinc", &["init", "-q"]);
    p.commit("hub/a/badinc", "1.0.0");
    p.wrong(&["add", &format!("{host}/a/badinc")], "outside `src`");

    // Package with C source and header inside `src` succeeds, and changes to `.c` or `.h` change its hash.
    p.write("hub/a/goodc/pado.toml", "[package]\nname = \"goodc\"\n\n[c]\nsources = [\"src/c/foo.c\"]\ninclude = [\"src/c\"]\n");
    p.write("hub/a/goodc/src/lib.pa", "extern \"C\" fn goodc_val() -> i64\npub fn it() -> i64 { unsafe { goodc_val() } }\n");
    p.write("hub/a/goodc/src/c/foo.h", "#define GOODC_VAL 7\n");
    p.write("hub/a/goodc/src/c/foo.c", "#include \"foo.h\"\nlong long goodc_val(void) { return GOODC_VAL; }\n");
    p.git("hub/a/goodc", &["init", "-q"]);
    p.commit("hub/a/goodc", "1.0.0");
    p.app("", &["goodc"]);
    p.right(&["add", &format!("{host}/a/goodc")]);
    assert_eq!(p.right(&["run"]), "7\n");
    let folder = p.cached("goodc", "v1.0.0");
    let orig_c = p.read(&format!("{folder}/src/c/foo.c"));
    let orig_h = p.read(&format!("{folder}/src/c/foo.h"));
    p.write(&format!("{folder}/src/c/foo.c"), "long long goodc_val(void) { return 9; }\n");
    p.wrong(&["run"], "are not as they were fetched");
    p.write(&format!("{folder}/src/c/foo.c"), &orig_c);
    p.write(&format!("{folder}/src/c/foo.h"), "#define GOODC_VAL 9\n");
    p.wrong(&["run"], "are not as they were fetched");
    p.write(&format!("{folder}/src/c/foo.h"), &orig_h);
    // Part 1.8: any non-`.pa` file under `src` (not only `.c` and `.h`) affects the hash.
    p.write(&format!("{folder}/src/c/extra.txt"), "extra\n");
    p.wrong(&["run"], "are not as they were fetched");
    std::fs::remove_file(p.folder.join(&folder).join("src/c/extra.txt")).unwrap();
    assert_eq!(p.right(&["run"]), "7\n");
}

#[test]
fn subfolder_packages() {
    let Some(p) = place("subfolders") else { return };
    let host = ["github", "com"].join(".");
    let repo = "hub/a/mono";
    std::fs::create_dir_all(p.folder.join(repo)).unwrap();
    p.git(repo, &["init", "-q"]);
    p.write(&format!("{repo}/README.md"), "monorepo\n");

    // Commit 1: json 0.1.0 and regex 0.1.0
    p.write(&format!("{repo}/json/pado.toml"), "[package]\nname = \"json\"\n");
    p.write(&format!("{repo}/json/src/lib.pa"), "pub fn it() -> i64 { 10 }\n");
    p.write(&format!("{repo}/json/README.md"), "json readme\n");
    p.write(&format!("{repo}/regex/pado.toml"), "[package]\nname = \"regex\"\n");
    p.write(&format!("{repo}/regex/src/lib.pa"), "pub fn it() -> i64 { 30 }\n");
    p.git(repo, &["add", "."]);
    p.git(repo, &["commit", "-q", "-m", "v0.1.0"]);
    p.git(repo, &["tag", "json/v0.1.0"]);
    p.git(repo, &["tag", "regex/v0.1.0"]);

    // Commit 2: json 0.2.0, regex 0.3.0 (annotated), nested extra/deep 1.0.0, plus pre-release json/v1.0.0-beta.1
    p.write(&format!("{repo}/json/src/lib.pa"), "pub fn it() -> i64 { 20 }\n");
    p.write(&format!("{repo}/regex/src/lib.pa"), "pub fn it() -> i64 { 40 }\n");
    p.write(&format!("{repo}/extra/deep/pado.toml"), "[package]\nname = \"deep\"\n");
    p.write(&format!("{repo}/extra/deep/src/lib.pa"), "pub fn it() -> i64 { 50 }\n");
    p.write(&format!("{repo}/empty/README.md"), "no manifest here\n");
    p.git(repo, &["add", "."]);
    p.git(repo, &["commit", "-q", "-m", "v0.2.0"]);
    p.git(repo, &["tag", "json/v0.2.0"]);
    p.git(repo, &["tag", "json/v1.0.0-beta.1"]);
    p.git(repo, &["tag", "-a", "regex/v0.3.0", "-m", "annotated"]);
    p.git(repo, &["tag", "extra/deep/v1.0.0"]);
    p.git(repo, &["tag", "ghost/v1.0.0"]);
    p.git(repo, &["tag", "empty/v1.0.0"]);

    // Commit 3: sibling dependency by full address vs relative path
    p.write(&format!("{repo}/uses_json/pado.toml"), &format!("[package]\nname = \"uses_json\"\n\n[dependencies]\njson = \"{host}/a/mono/json@0.2.0\"\n"));
    p.write(&format!("{repo}/uses_json/src/lib.pa"), "use json\npub fn it() -> i64 { json.it() + 5 }\n");
    p.write(&format!("{repo}/bad_rel/pado.toml"), "[package]\nname = \"bad_rel\"\n\n[dependencies]\njson = \"../json\"\n");
    p.write(&format!("{repo}/bad_rel/src/lib.pa"), "use json\npub fn it() -> i64 { json.it() }\n");
    p.git(repo, &["add", "."]);
    p.git(repo, &["commit", "-q", "-m", "sibling deps"]);
    p.git(repo, &["tag", "uses_json/v0.1.0"]);
    p.git(repo, &["tag", "bad_rel/v0.1.0"]);

    // Adding without version picks newest non-prerelease for that folder.
    p.app("", &["json", "deep"]);
    let text = p.right(&["add", &format!("{host}/a/mono/json")]);
    assert!(text.contains(&format!("added json = \"{host}/a/mono/json@0.2.0\"")), "{text}");
    p.right(&["add", &format!("{host}/a/mono/extra/deep")]);
    assert_eq!(p.right(&["run"]), "20\n50\n");
    let lock = p.read("app/pado.lock");
    assert!(lock.contains(&format!("{host}/a/mono/json 0.2.0 ")), "{lock}");
    assert!(lock.contains(&format!("{host}/a/mono/extra/deep 1.0.0 ")), "{lock}");

    // Two packages from the same repo at different versions/commits in one program, fetched via one shared bare repo.
    p.app(
        &format!("[dependencies]\njson = \"{host}/a/mono/json@0.1.0\"\nregex = \"{host}/a/mono/regex@0.3.0\"\n"),
        &["json", "regex"],
    );
    p.right(&["add"]);
    // Cold cache build fetches both commits into the single shared bare repo.
    remove(&p.folder.join("cache"));
    std::fs::create_dir(p.folder.join("cache")).unwrap();
    assert!(p.right(&["run"]).contains("10\n40\n"));
    let mono_cache = p.folder.join("cache/pado/packages").join(&host).join("a/mono");
    assert!(mono_cache.join("git").is_dir());
    assert!(!mono_cache.join("json/git").exists());
    assert!(!mono_cache.join("regex/git").exists());
    let c1 = p.git(repo, &["rev-parse", "json/v0.1.0^{commit}"]);
    let c2 = p.git(repo, &["rev-parse", "regex/v0.3.0^{commit}"]);
    let json_dir = mono_cache.join("json").join(&c1);
    let regex_dir = mono_cache.join("regex").join(&c2);
    assert!(json_dir.join("pado.toml").is_file() && json_dir.join("src/lib.pa").is_file());
    assert!(!json_dir.join("README.md").exists() && !json_dir.join("regex").exists());
    assert!(regex_dir.join("pado.toml").is_file() && regex_dir.join("src/lib.pa").is_file());
    assert!(!regex_dir.join("json").exists());

    // Sibling dependency by full address works; relative ../json in fetched package is an error.
    p.app("", &["uses_json"]);
    p.right(&["add", &format!("{host}/a/mono/uses_json")]);
    assert_eq!(p.right(&["run"]), "25\n");
    p.wrong(&["add", &format!("{host}/a/mono/bad_rel")], "needs the folder `../json`");

    // Root ignores subfolder tags and names the folders that have tags.
    let (ok, err) = p.pado("app", &["add", &format!("{host}/a/mono")]);
    assert!(!ok && err.contains("has no version at the root") && err.contains("`json`") && err.contains("`regex`") && err.contains("`extra/deep`"), "{err}");

    // No tag for this folder, while tags exist for others.
    let (ok, err) = p.pado("app", &["add", &format!("{host}/a/mono/missing")]);
    assert!(!ok && err.contains("Tags exist for:") && err.contains("`json`") && err.contains("`regex`"), "{err}");

    // Tag exists, but folder does not exist in that commit.
    p.wrong(&["add", &format!("{host}/a/mono/ghost")], "has no folder `ghost`");

    // Folder exists in that commit, but has no pado.toml.
    p.wrong(&["add", &format!("{host}/a/mono/empty")], "has no `pado.toml`");

    // Invalid folder names are rejected.
    for bad in [
        format!("{host}/a/mono/.."),
        format!("{host}/a/mono/.hidden"),
        format!("{host}/a/mono/-dash"),
        format!("{host}/a/mono/a//b"),
        format!("{host}/a/mono/a\\b"),
    ] {
        p.wrong(&["add", &bad], "is no repository");
    }
}
