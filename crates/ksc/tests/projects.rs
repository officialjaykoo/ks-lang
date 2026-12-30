//! Commands in a folder with `ks.toml`. Only the compiler in KS has them, so with the one in Rust these tests do nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

fn ksc(folder: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(args).current_dir(folder).env("NO_COLOR", "1").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text.replace("\r\n", "\n"))
}

/// An empty folder, or nothing if this compiler has no projects.
fn folder(name: &str) -> Option<PathBuf> {
    let made = std::env::temp_dir().join(format!("ks_projects_{name}"));
    let _ = std::fs::remove_dir_all(&made);
    std::fs::create_dir_all(&made).unwrap();
    if ksc(&made, &["help"]).1.contains("ksc new") {
        return Some(made);
    }
    eprintln!("skipped: this ksc has no projects");
    None
}

fn write(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn right(folder: &Path, args: &[&str]) -> String {
    let (is_right, text) = ksc(folder, args);
    assert!(is_right, "ksc {args:?}: {text}");
    text
}

fn wrong(folder: &Path, args: &[&str], why: &str) {
    let (is_right, text) = ksc(folder, args);
    assert!(!is_right && text.contains(why), "ksc {args:?}: {text}");
}

#[test]
fn a_new_program() {
    let Some(tmp) = folder("program") else { return };
    right(&tmp, &["new", "app"]);
    let app = tmp.join("app");
    assert_eq!(right(&app, &["run"]), "Hello\n");
    // From a folder inside of it, too.
    right(&app.join("src"), &["build"]);
    let exe = app.join("build").join(format!("app{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(Command::new(exe).output().unwrap().stdout, b"Hello\n");
    let left: Vec<_> = std::fs::read_dir(app.join("build")).unwrap().collect();
    assert_eq!(left.len(), 1, "{left:?}");
    right(&app, &["check"]);
    assert!(right(&app, &["test"]).contains("0 passed"));
    // Arguments reach the program.
    write(&app, "src/main.ks", "fn main() {\n    let io = BlockingIo.new()\n    for a in io.args().iter().skip(1) { io.println(f\"{a}\") }\n}\n");
    assert_eq!(right(&app, &["run", "--", "a", "-b"]), "a\n-b\n");

    wrong(&tmp, &["new", "app"], "is there and not empty");
    wrong(&tmp, &["new", "My-App"], "cannot be the name of a package");
    wrong(&tmp, &["new"], "missing name");
}

#[test]
fn a_new_library() {
    let Some(tmp) = folder("library") else { return };
    right(&tmp, &["new", "shapes", "--lib"]);
    let lib = tmp.join("shapes");
    assert!(right(&lib, &["test"]).contains("1 passed"));
    right(&lib, &["check"]);
    wrong(&lib, &["build"], "is a library");
    wrong(&lib, &["run"], "is a library");
}

#[test]
fn all_files_are_looked_at() {
    let Some(tmp) = folder("files") else { return };
    write(&tmp, "ks.toml", "[package]\nname = \"app\"\n");
    write(&tmp, "src/main.ks", "use lib\n\nfn main() {\n    let io = BlockingIo.new()\n    io.println(f\"{lib.one()}\")\n}\n\n@test\nfn own() { assert(lib.one() == 1) }\n");
    write(&tmp, "src/lib.ks", "use deep.used\n\npub fn one() -> i64 { used.one() }\n");
    write(&tmp, "src/deep/used.ks", "pub fn one() -> i64 { 1 }\n\n@test\nfn in_used() { assert(one() == 1) }\n");
    // Nothing uses these two.
    write(&tmp, "src/deep/mod.ks", "use deep.used\n\n@test\nfn in_folder() { assert(used.one() == 1) }\n");
    write(&tmp, "src/alone.ks", "@test\nfn in_alone() { assert(true) }\n");
    let text = right(&tmp, &["test"]);
    for name in ["test own ", "test deep.used.in_used ", "test deep.in_folder ", "test alone.in_alone ", " 4 passed"] {
        assert!(text.contains(name), "{name}: {text}");
    }
    // With a file, only its own tests, as without a project.
    assert!(right(&tmp, &["test", "src/main.ks"]).contains(" 1 passed"));

    write(&tmp, "src/alone.ks", "@test\nfn in_alone() { assert(false) }\n");
    wrong(&tmp, &["test"], "alone.in_alone");

    // An error in a file that nothing uses stops `check` and not `build`, and `fix` repairs it.
    write(&tmp, "src/alone.ks", "pub fn f() -> i64\n{\n    1\n}\n");
    wrong(&tmp, &["check"], "E0002");
    assert_eq!(right(&tmp, &["run"]), "1\n");
    right(&tmp, &["fix"]);
    right(&tmp, &["check"]);
}

#[test]
fn what_is_wrong_with_a_project() {
    let Some(tmp) = folder("wrong") else { return };
    wrong(&tmp, &["build"], "no `ks.toml` is in this folder or above it");
    write(&tmp, "ks.toml", "[package]\nname = \"app\"\nnmae = \"x\"\n");
    wrong(&tmp, &["check"], "ks.toml:3: unknown key `nmae`");
    write(&tmp, "ks.toml", "[package]\nname = \"app\"\n");
    wrong(&tmp, &["check"], "needs a `src/main.ks`");
    write(&tmp, "src/main.ks", "fn main() {}\n");
    write(&tmp, "src/a.ks", "");
    write(&tmp, "src/a/mod.ks", "");
    wrong(&tmp, &["check"], "are both the module `a`");
    std::fs::remove_file(tmp.join("src/a.ks")).unwrap();
    write(&tmp, "src/not-a-name.ks", "");
    wrong(&tmp, &["test"], "has a name that no `use` can have");
}

#[test]
fn folders_for_the_linker() {
    let Some(tmp) = folder("link") else { return };
    write(&tmp, "ks.toml", "[package]\nname = \"app\"\n\n[link]\ndirs = [\"own_libs\"]\n");
    write(&tmp, "src/main.ks", "@link(\"ks_three\")\nextern \"C\" fn three() -> i32\n\nfn main() {\n    let io = BlockingIo.new()\n    // SAFETY: it takes nothing.\n    io.println(f\"{unsafe { three() }}\")\n}\n");
    wrong(&tmp, &["build"], "linking");
    write(&tmp, "three.c", "int three(void) { return 3; }\n");
    std::fs::create_dir(tmp.join("own_libs")).unwrap();
    let cc = std::env::var("KS_CC").unwrap_or("clang".to_string());
    assert!(Command::new(cc).args(["-c", "three.c", "-o", "three.o"]).current_dir(&tmp).status().unwrap().success());
    let ar = if cfg!(windows) { "ar" } else { "llvm-ar-23" };
    assert!(Command::new(ar).args(["rcs", "own_libs/libks_three.a", "three.o"]).current_dir(&tmp).status().unwrap().success());
    assert_eq!(right(&tmp.join("src"), &["run"]), "3\n");
}

/// `KSC_STD`: a compiler takes a newer std than its own, and shows what is wrong in it.
#[test]
fn std_from_a_folder() {
    let Some(tmp) = folder("std") else { return };
    let std = Path::new(env!("CARGO_MANIFEST_DIR")).join("../ks_sema/src/std");
    let mine = tmp.join("std");
    for entry in std::fs::read_dir(&std).unwrap().map(|e| e.unwrap().path()) {
        let inside = if entry.is_dir() { std::fs::read_dir(&entry).unwrap().map(|e| e.unwrap().path()).collect() } else { vec![entry] };
        for path in inside {
            let to = mine.join(path.strip_prefix(&std).unwrap());
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(&path, to).unwrap();
        }
    }
    write(&mine, "newest.ks", "pub fn brand_new() -> i64 { 7 }\n");
    write(&tmp, "a.ks", "use std.newest.brand_new\nfn main() { BlockingIo.new().println(f\"{brand_new()}\") }\n");
    let run = |of: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(["run", "a.ks"]).current_dir(&tmp).env("KSC_STD", of).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    assert_eq!(run(&mine), "7\n");
    wrong(&tmp, &["run", "a.ks"], "std has no module `newest`");
    assert!(run(&tmp.join("none")).contains("there are no files of std"));
    write(&mine, "newest.ks", "pub fn (\n");
    assert!(run(&mine).contains("std/newest.ks:1:8"));
}
