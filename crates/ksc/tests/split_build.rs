//! Large programs are split into parts that become objects of their own. `KSC_SPLIT` does that to a
//! small one too.

use std::path::{Path, PathBuf};
use std::process::Command;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks_split_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ksc(split: &str, args: &[&str]) -> std::process::Output {
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).env("KSC_SPLIT", split).args(args).output().unwrap();
    assert!(out.status.success(), "KSC_SPLIT={split} {args:?}:\n{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    out
}

/// Builds the program and returns what it prints, and how many modules it had.
fn build_and_run(dir: &Path, split: &str, more: &[&str]) -> (String, usize) {
    let exe = dir.join(format!("main{split}.exe"));
    let main = dir.join("main.ks");
    let args = [&["build", "--time-report", main.to_str().unwrap(), "-o", exe.to_str().unwrap()], more].concat();
    let report = String::from_utf8(ksc(split, &args).stderr).unwrap();
    let modules = report.split("sums over ").nth(1).map_or(1, |r| r.split(' ').next().unwrap().parse().unwrap());
    let run = Command::new(&exe).args(["one", "two"]).output().unwrap();
    assert!(run.status.success(), "KSC_SPLIT={split}:\n{}", String::from_utf8_lossy(&run.stderr));
    (String::from_utf8(run.stdout).unwrap(), modules)
}

const SHAPES: &str = r#"
pub type Noisy { name: String, log: Arc[Mutex[List[String]]] }

impl Drop for Noisy {
    fn drop(inout self) {
        var g = self.log.get().lock()
        g.value_mut().push(self.name.copy())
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
    var ys = xs.copy()
    ys.sort_by(fn(a, b) => b < a)
    ys
}

@cold
pub fn rare(x: i64) -> i64 { x * 3 }
"#;

const WORK: &str = r#"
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
use shapes
use work

fn main() {
    let io = BlockingIo.new()
    io.println(f"{io.args().len()} arguments")
    let log = Arc.new(Mutex[List[String]].new(List[String].new()))
    let first = shapes.noisy("first", log)
    let counts = shapes.count_words("a b a c b a")
    var keys: List[(String, i64)] = List.new()
    for (k, v) in counts.iter() { keys.push((k.copy(), v)) }
    keys.sort_by_key(fn(p) => p.1)
    for p in keys.iter() { io.println(f"{p.0} {p.1}") }
    io.println(f"{work.total(5000)}")
    {
        let f = work.boxed(5, log)
        io.println(f"{f(8)}")
    }
    let dropped = {
        let names = log.get().lock()
        names.value().copy()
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
        std::fs::write(dir.join(format!("{name}.ks")), text).unwrap();
    }
    let (expected, modules) = build_and_run(&dir, "0", &[]);
    assert_eq!(modules, 1);
    assert!(expected.contains("3 arguments\n") && expected.contains("dropped captured\n") && expected.ends_with("first\n"), "{expected}");
    for split in ["1", "300", "3000"] {
        let (out, modules) = build_and_run(&dir, split, &["-g"]);
        assert!(modules > 1, "KSC_SPLIT={split}");
        assert_eq!(out, expected, "KSC_SPLIT={split}");
    }
    let main = dir.join("main.ks");
    for split in ["0", "300"] {
        let out = String::from_utf8(ksc(split, &["test", main.to_str().unwrap()]).stdout).unwrap();
        assert!(out.contains("2 passed; 0 failed"), "{out}");
    }
    let objects = std::fs::read_dir(&dir).unwrap().filter(|f| f.as_ref().unwrap().path().to_string_lossy().contains(".0."));
    assert_eq!(objects.count(), 0, "the objects of the parts are removed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A function that waits and those it waits for share a frame, so they are in one part.
#[cfg(windows)]
#[test]
fn a_split_program_waits() {
    for name in ["results", "frames", "channels"] {
        let dir = temp_dir(name);
        std::fs::copy(format!("{}/tests/waiting/{name}.ks", env!("CARGO_MANIFEST_DIR")), dir.join("main.ks")).unwrap();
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
        std::fs::write(dir.join(format!("{name}.ks")), text).unwrap();
    }
    let main = dir.join("main.ks");
    let exe = dir.join("main.exe");
    let ir = || {
        ksc("500", &["build", "--emit-llvm", main.to_str().unwrap(), "-o", exe.to_str().unwrap()]);
        std::fs::read_to_string(dir.join("main.ll")).unwrap()
    };
    assert!(ir() == ir());
    let _ = std::fs::remove_dir_all(&dir);
}
