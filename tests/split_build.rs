//! Large programs are split into parts that become objects of their own. `PADO_SPLIT` does that to a
//! small one too.

use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_split_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Keeps no objects for later builds.
fn pado(split: &str, args: &[&str]) -> std::process::Output {
    pado_with(&[("PADO_CACHE", "0")], split, args)
}

fn pado_with(vars: &[(&str, &str)], split: &str, args: &[&str]) -> std::process::Output {
    let mut pado = Command::new(env!("CARGO_BIN_EXE_pado"));
    for name in ["PADO_CACHE_LIMIT", "PADO_CHECK_CACHE"] {
        pado.env_remove(name);
    }
    let out = pado.env("PADO_SPLIT", split).envs(vars.iter().copied()).args(args).output().unwrap();
    assert!(out.status.success(), "PADO_SPLIT={split} {args:?}:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    out
}

/// How many of the modules that the report is about are new, and how many from an earlier build.
fn made_and_reused(report: &str) -> (usize, usize) {
    let number = |before: &str| report.split(before).nth(1).map(|r| r.split(' ').next().unwrap().parse().unwrap());
    let reused = number("The objects of ").unwrap_or(0);
    (number("sums over ").unwrap_or(1) - reused, reused)
}

/// Builds the program and returns what it prints, and how many modules it had.
fn build_and_run(dir: &Path, split: &str, more: &[&str]) -> (String, usize) {
    let exe = dir.join(format!("main{split}.exe"));
    let main = dir.join("main.pa");
    let args = [&["build", "--time-report", main.to_str().unwrap(), "-o", exe.to_str().unwrap()], more].concat();
    let report = String::from_utf8(pado(split, &args).stderr).unwrap();
    let modules = report.split("sums over ").nth(1).map_or(1, |r| r.split(' ').next().unwrap().parse().unwrap());
    let run = Command::new(&exe).args(["one", "two"]).output().unwrap();
    assert!(run.status.success(), "PADO_SPLIT={split}:\n{}", String::from_utf8_lossy(&run.stderr));
    (String::from_utf8(run.stdout).unwrap(), modules)
}

const SHAPES: &str = r#"
use std.sync.Arc
use std.sync.Mutex
pub type Noisy { pub name: String, pub log: Arc[Mutex[List[String]]] }

impl Drop for Noisy {
    fn drop(inout self) {
        var g = self.log.get().lock()
        g.value_mut().push(self.name.clone())
    }
}

pub fn noisy(name: Str, log: Arc[Mutex[List[String]]]) -> Noisy {
    Noisy(name: name.to_string(), log: log.clone())
}

pub fn count_words(text: Str) -> Map[String, i64] {
    var counts = Map[String, i64].new()
    for w in text.split(" ") {
        counts.update(w.to_string(), 0, fn(c) => c + 1)
    }
    counts
}

pub fn sorted(xs: List[i64]) -> List[i64] {
    var ys = xs.clone()
    ys.sort_by(fn(a, b) => b < a)
    ys
}

@cold
pub fn rare(x: i64) -> i64 { x * 3 }
"#;

const WORK: &str = r#"
use std.sync.Arc
use std.sync.Mutex
use shapes

pub fn total(n: usize) -> i64 {
    var xs = List[i64].new()
    for i in 0..n { xs.push((i * 7919 % 1000).wrapping_to_i64()) }
    let ys = shapes.sorted(xs)
    let sum = par for y in ys reduce(+: 0) { y }
    sum + shapes.rare(ys[checked 0])
}

pub fn boxed(by: i64, log: Arc[Mutex[List[String]]]) -> Box[fn(i64) -> i64] {
    let kept = shapes.noisy("captured", log)
    Box.new(fn[move kept, move by](x: i64) -> i64 { x * by + kept.name.byte_len().wrapping_to_i64() })
}
"#;

const MAIN: &str = r#"
use std.sync.Arc
use std.sync.Mutex
use shapes
use work

fn main() {
    let io = BlockingIo.new()
    io.println(f"{io.args().len()} arguments")
    let log = Arc.new(Mutex[List[String]].new(List[String].new()))
    let first = shapes.noisy("first", log)
    let counts = shapes.count_words("a b a c b a")
    var keys: List[(String, i64)] = List.new()
    for (k, v) in counts.iter() { keys.push((k.clone(), v)) }
    keys.sort_by_key(fn(p) => p.1)
    for p in keys.iter() { io.println(f"{p.0} {p.1}") }
    io.println(f"{work.total(5000)}")
    {
        let f = work.boxed(5, log)
        io.println(f"{f(8)}")
    }
    let dropped = {
        let names = log.get().lock()
        names.value().clone()
    }
    for name in dropped.iter() { io.println(f"dropped {name}") }
    io.println(f"{first.name}")
}

@test
fn words() {
    assert(shapes.count_words("x y x").len() == 2)
}

@test
fn total_of_ten() {
    assert(work.total(10) > 0)
}
"#;

#[test]
fn a_split_program_does_the_same() {
    let dir = temp_dir("same");
    for (name, text) in [("shapes", SHAPES), ("work", WORK), ("main", MAIN)] {
        std::fs::write(dir.join(format!("{name}.pa")), text).unwrap();
    }
    let (expected, modules) = build_and_run(&dir, "0", &[]);
    assert_eq!(modules, 1);
    assert!(expected.contains("3 arguments\n") && expected.contains("dropped captured\n") && expected.ends_with("first\n"), "{expected}");
    for split in ["1", "300", "3000"] {
        let (out, modules) = build_and_run(&dir, split, &["-g"]);
        assert!(modules > 1, "PADO_SPLIT={split}");
        assert_eq!(out, expected, "PADO_SPLIT={split}");
    }
    let main = dir.join("main.pa");
    for split in ["0", "300"] {
        let out = String::from_utf8(pado(split, &["test", main.to_str().unwrap()]).stdout).unwrap();
        assert!(out.contains("2 passed; 0 failed"), "{out}");
    }
    let objects = std::fs::read_dir(&dir).unwrap().filter(|f| f.as_ref().unwrap().path().to_string_lossy().contains(".0."));
    assert_eq!(objects.count(), 0, "the objects of the parts are removed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A function that waits and those it waits for share a frame, so they are in one part.
#[test]
fn a_split_program_waits() {
    for name in ["results", "frames", "channels"] {
        let dir = temp_dir(name);
        std::fs::copy(format!("{}/tests/waiting/{name}.pa", env!("CARGO_MANIFEST_DIR")), dir.join("main.pa")).unwrap();
        let (expected, _) = build_and_run(&dir, "0", &["--count-allocs"]);
        let (out, modules) = build_and_run(&dir, "300", &["--count-allocs"]);
        assert!(modules > 1, "{name}");
        assert_eq!(out, expected, "{name}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The parts of a program do not depend on what happens at the same time.
#[test]
fn two_builds_are_the_same() {
    let dir = temp_dir("twice");
    for (name, text) in [("shapes", SHAPES), ("work", WORK), ("main", MAIN)] {
        std::fs::write(dir.join(format!("{name}.pa")), text).unwrap();
    }
    let main = dir.join("main.pa");
    let exe = dir.join("main.exe");
    let ir = || {
        pado("500", &["build", "--emit-llvm", main.to_str().unwrap(), "-o", exe.to_str().unwrap()]);
        std::fs::read_to_string(dir.join("main.ll")).unwrap()
    };
    assert!(ir() == ir());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that is built with a folder for its objects.
struct Kept {
    dir: PathBuf,
    texts: Vec<(&'static str, String)>,
}

impl Kept {
    fn new(name: &str) -> Self {
        let kept = Self {
            dir: temp_dir(name),
            texts: [("shapes", SHAPES), ("work", WORK), ("main", MAIN), ("facts", FACTS)].map(|(n, t)| (n, t.to_string())).into(),
        };
        for (name, text) in &kept.texts {
            std::fs::write(kept.dir.join(format!("{name}.pa")), text).unwrap();
        }
        kept
    }

    fn objects(&self) -> Vec<PathBuf> {
        std::fs::read_dir(self.dir.join("kept")).unwrap().map(|f| f.unwrap().path()).collect()
    }

    fn edit(&mut self, file: &str, from: &str, to: &str) {
        let (_, text) = self.texts.iter_mut().find(|(n, _)| *n == file).unwrap();
        assert_eq!(text.matches(from).count(), 1, "{from}");
        *text = text.replace(from, to);
        std::fs::write(self.dir.join(format!("{file}.pa")), text).unwrap();
    }

    fn args(&self, exe: &str) -> [String; 5] {
        let path = |name: &str| self.dir.join(name).to_str().unwrap().to_string();
        ["build".into(), "--time-report".into(), path("main.pa"), "-o".into(), path(exe)]
    }

    /// Builds with the folder. Returns how many modules are new and how many are not.
    fn build(&self, vars: &[(&str, &str)], more: &[&str]) -> (usize, usize) {
        let folder = self.dir.join("kept");
        let vars = [&[("PADO_CACHE", folder.to_str().unwrap())], vars].concat();
        let args = self.args("main.exe");
        let args: Vec<&str> = args.iter().map(String::as_str).chain(more.iter().copied()).collect();
        made_and_reused(&String::from_utf8(pado_with(&vars, "300", &args).stderr).unwrap())
    }

    /// The program that was built last, without the time that the linker writes into it.
    fn program(&self) -> Vec<u8> {
        let mut bytes = std::fs::read(self.dir.join("main.exe")).unwrap();
        if cfg!(windows) {
            let at = u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()) as usize;
            assert_eq!(&bytes[at..at + 4], b"PE\0\0");
            bytes[at + 8..at + 12].fill(0);
            bytes[at + 88..at + 92].fill(0);
        }
        bytes
    }

    /// Builds with the folder, and asserts that it is the program of a build without one.
    fn build_like_clean(&self, what: &str, more: &[&str]) -> (usize, usize) {
        let counts = self.build(&[], more);
        let program = self.program();
        let args = self.args("main.exe");
        let args: Vec<&str> = args.iter().map(String::as_str).chain(more.iter().copied()).collect();
        pado("300", &args);
        assert!(program == self.program(), "{what}: not the program of a clean build");
        counts
    }

    fn run(&self) -> String {
        let out = Command::new(self.dir.join("main.exe")).output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const FACTS: &str = r#"
use shapes

comptime let SCALE: i64 = 3

pub type Pair { a: i64, b: f64 }

pub fn small(x: i64) -> i64 { x * 2 + 1 }

pub fn make(x: i64) -> Pair { Pair(a: x * SCALE, b: 1.5) }

pub fn first(n: i64) -> i64 {
    var sum = 0
    for i in 0..n { sum = sum + small(i) ^ make(i).a }
    sum
}

pub fn second(p: Pair) -> i64 {
    assert(p.a < 1000)
    small(p.a)
}

pub fn third(text: Str) -> i64 {
    let counts = shapes.count_words(text)
    var n = 0
    for (_, v) in counts.iter() { n = n + v }
    n
}
"#;

/// The objects of parts that did not change are used again, and never one that is not right.
#[test]
fn parts_that_did_not_change_are_used_again() {
    let mut p = Kept::new("again");
    p.edit("main", "use work\n", "use work\nuse facts\n");
    p.edit("main", "    let first = shapes", "    let words = facts.third(\"a b\")\n    io.println(f\"{facts.first(9)} {facts.second(facts.make(5))} {words}\")\n    let first = shapes");
    let (all, reused) = p.build_like_clean("the first build", &[]);
    assert!(all > 5 && reused == 0, "{all} new, {reused} reused");
    assert_eq!(p.build_like_clean("the same again", &[]), (0, all));

    let edits = [
        ("a function", "facts", "n = n + v }", "n = n + v * 2 }"),
        ("a small function that is copied", "facts", "x * 2 + 1", "x * 2 + 5"),
        ("a constant", "facts", "SCALE: i64 = 3", "SCALE: i64 = 4"),
        ("the layout of a struct", "facts", "a: i64, b: f64 }", "b: f64, a: i64 }"),
        ("a field", "shapes", "Noisy { pub name", "Noisy { pub extra: Array[i64, 3], pub name"),
        ("the text of an `assert`", "facts", "p.a < 1000", "p.a < 1001"),
        ("a text", "main", "a b a c b a", "a b a c b b"),
        ("a closure", "shapes", "fn(c) => c + 1", "fn(c) => c + 2"),
        ("an attribute", "shapes", "@cold\n", ""),
    ];
    for (what, file, from, to) in edits {
        if what == "a field" {
            p.edit("shapes", "Noisy(name:", "Noisy(extra: [1, 2, 3], name:");
        }
        let before = p.run();
        p.edit(file, from, to);
        let (new, reused) = p.build_like_clean(what, &[]);
        assert!(new > 0 && reused > 0, "{what}: {new} new, {reused} reused");
        let same = ["the layout of a struct", "a field", "the text of an `assert`", "an attribute"].contains(&what);
        assert_eq!(p.run() == before, same, "{what}");
        assert_eq!(p.build(&[("PADO_CHECK_CACHE", "1")], &[]).0, 0, "{what}");
    }

    // The options are part of the key. Back to the old ones, nothing is new.
    let (new, _) = p.build_like_clean("-g", &["-g"]);
    assert!(new > 0);
// The compiler in Pado uses a part again if its code is the same with the option.
    let (new, _) = p.build_like_clean("--check-overflow", &["--check-overflow"]);
    assert!(new > 0);
    assert_eq!(p.build(&[], &[]).0, 0);
}

/// Only the parts with the function that has a new closure are new, not those with later closures.
#[test]
fn a_new_closure_does_not_rename_the_others() {
    let mut p = Kept::new("closure");
    p.build(&[], &[]);
    p.edit("work", "    let sum = par", "    let more = ys.iter().map(fn(y) => y * 3).sum()\n    let sum = par");
    p.edit("work", "sum + shapes", "more + sum + shapes");
    let (new, reused) = p.build_like_clean("a new closure", &[]);
    assert!(new > 0 && reused > new, "{new} new, {reused} reused");
}

/// Files that a killed build left, or that are damaged, do no harm, nor do builds at the same time.
#[test]
fn damaged_objects_are_built_again() {
    let mut p = Kept::new("damaged");
    let (all, _) = p.build(&[], &[]);
    for (i, path) in p.objects().into_iter().enumerate() {
        let mut bytes = std::fs::read(&path).unwrap();
        match i % 4 {
            0 => bytes.truncate(bytes.len() / 2),
            1 => bytes.clear(),
            2 => bytes[100] ^= 1,
            // Those of another part.
            _ => bytes = std::fs::read(&p.objects()[i - 1]).unwrap(),
        }
        std::fs::write(&path, bytes).unwrap();
    }
    std::fs::write(p.dir.join("kept").join("0123.77.new"), "half").unwrap();
    assert_eq!(p.build_like_clean("damaged objects", &[]), (all, 0));
    assert_eq!(p.build(&[], &[]), (0, all));

    p.edit("shapes", "x * 3", "x * 5");
    std::thread::scope(|s| {
        for n in 0..4 {
            let p = &p;
            s.spawn(move || {
                let folder = p.dir.join("kept");
                let args = p.args(&format!("at_once{n}.exe"));
                pado_with(&[("PADO_CACHE", folder.to_str().unwrap())], "300", &args.each_ref().map(String::as_str));
            });
        }
    });
    assert_eq!(p.build_like_clean("after four at once", &[]).0, 0);

    // Everything goes when the limit is tiny, but only after a build that added something.
    p.edit("shapes", "x * 5", "x * 7");
    p.build(&[("PADO_CACHE_LIMIT", "1000")], &[]);
    let left: u64 = p.objects().iter().map(|f| f.metadata().unwrap().len()).sum();
    assert!(left <= 1000, "{left} bytes are left");
}

#[test]
fn a_program_can_have_any_path() {
    // No code page of Windows has all of these characters, and the linker takes paths in one.
    let dir = temp_dir("paths").join("Ünï 한글 日本 😀");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.pa"), "fn main() { BlockingIo.new().println(\"hello\") }\n").unwrap();
    for split in ["0", "1"] {
        assert_eq!(build_and_run(&dir, split, &[]).0, "hello\n");
    }
}
