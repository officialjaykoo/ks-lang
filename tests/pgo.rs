//! `--pgo=train` and `--pgo=use`: the same results as without, the measured counts, programs in
//! parts, kept objects, and profiles that are missing, old or broken.

use std::path::PathBuf;
use std::process::{Command, Output};

const TOOLS: &str = r#"
pub fn small(x: i64) -> i64 { x * 3 % 1009 }

pub fn sorted(xs: List[i64]) -> List[i64] {
    var ys = xs.clone()
    ys.sort_by(fn(a, b) => b < a)
    ys
}

pub fn rarely(x: i64) -> i64 {
    if x % 100 == 0 { small(x) + 1 } else { small(x) }
}
"#;

const MAIN: &str = r#"
use tools

fn grow(n: usize) -> List[i64] {
    var xs = List[i64].new()
    for i in 0..n { xs.push(tools.rarely(i.wrapping_to_i64())) }
    xs
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1 { args[1].try_parse_usize().unwrap_or(10) } else { 10 }
    let ys = tools.sorted(grow(n))
    let sum = par for y in ys reduce(+: 0) { tools.small(y) }
    var counts = Map[i64, i64].new()
    for y in ys.iter() { counts.update(y % 7, 0, fn(c) => c + 1) }
    io.println(f"{sum} {counts.len()} {ys[checked 0]}")
}
"#;

struct Program {
    dir: PathBuf,
    split: &'static str,
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

impl Program {
    fn new(name: &str, split: &'static str) -> Self {
        let dir = std::env::temp_dir().join(format!("pado_pgo_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("tools.pa"), TOOLS).unwrap();
        std::fs::write(dir.join("main.pa"), MAIN).unwrap();
        Self { dir, split }
    }

    fn pado(&self, vars: &[(&str, &str)], more: &[&str]) -> Output {
        let mut pado = Command::new(env!("CARGO_BIN_EXE_pado"));
        pado.env("PADO_CACHE", self.dir.join("kept")).env("PADO_SPLIT", self.split).env_remove("PADO_CHECK_CACHE").env_remove("LLVM_PROFILE_FILE");
        pado.arg("build").arg(self.dir.join("main.pa")).arg("-o").arg(self.exe()).args(more).envs(vars.iter().copied()).output().unwrap()
    }

    fn exe(&self) -> PathBuf {
        self.dir.join("main.exe")
    }

    fn build(&self, more: &[&str]) -> String {
        let out = self.pado(&[], more);
        assert!(out.status.success(), "{more:?}: {}", text(&out.stderr));
        text(&out.stderr)
    }

    /// Builds the program that counts. False if this machine has no profile runtime, so that there is
    /// nothing to test.
    fn train(&self) -> bool {
        let out = self.pado(&[], &["--pgo=train"]);
        let said = text(&out.stderr);
        if said.contains("needs the profile runtime") {
            eprintln!("NOT TESTED: {said}");
            return false;
        }
        assert!(out.status.success() && said.is_empty(), "{said}");
        true
    }

    fn run(&self, n: &str) -> String {
        let out = Command::new(self.exe()).arg(n).env_remove("LLVM_PROFILE_FILE").output().unwrap();
        assert!(out.status.success(), "{}", text(&out.stderr));
        assert!(out.stderr.is_empty(), "{}", text(&out.stderr));
        text(&out.stdout)
    }

    fn profiles(&self) -> Vec<PathBuf> {
        let files = std::fs::read_dir(self.dir.join("main.exe.pgo")).unwrap().map(|f| f.unwrap().path());
        files.filter(|p| p.extension().is_some_and(|e| e == "profraw")).collect()
    }

    /// New and kept modules of a build with `--time-report`.
    fn made_and_reused(&self, more: &[&str]) -> (usize, usize) {
        let report = self.build(&[&["--time-report"], more].concat());
        assert!(!report.contains("warning"), "{report}");
        let number = |before: &str| report.split(before).nth(1).map(|r| r.split(' ').next().unwrap().parse().unwrap());
        let reused = number("The objects of ").unwrap_or(0);
        (number("sums over ").unwrap_or(1) - reused, reused)
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_program_with_a_profile_does_the_same() {
    for (name, split) in [("one", "0"), ("parts", "300")] {
        let p = Program::new(name, split);
        p.build(&["--emit-llvm"]);
        let plain = std::fs::read_to_string(p.dir.join("main.ll")).unwrap();
        assert!(!plain.contains("__llvm_prof") && !plain.contains("function_entry_count"));
        let expected = p.run("5000");
        if !p.train() {
            return;
        }
        assert_eq!(p.run("5000"), expected, "{name}: the program that counts");
        // Several runs add up, also at the same time.
        std::thread::scope(|s| (0..3).for_each(|_| drop(s.spawn(|| p.run("700")))));
        assert!((1..=4).contains(&p.profiles().len()), "{:?}", p.profiles());

        // No warning: all functions of the two builds have the same name and control flow.
        assert_eq!(p.build(&["--pgo=use", "--emit-llvm"]), "", "{name}");
        let ll = std::fs::read_to_string(p.dir.join("main.ll")).unwrap();
        assert!(ll.contains("function_entry_count") && !ll.contains("__llvm_prf"), "{name}");
        assert_eq!(p.run("5000"), expected, "{name}: with the profile");
        assert_eq!(p.run("0x"), p.run("10"), "{name}");
    }
}

/// An object is only used again with the same counts, and never one of another kind of build.
#[test]
fn the_profile_is_in_the_key_of_a_part() {
    let p = Program::new("key", "300");
    let (all, _) = p.made_and_reused(&[]);
    assert!(all > 1);
    if !p.train() {
        return;
    }
    p.run("300");
    assert_eq!(p.made_and_reused(&["--pgo=use"]), (all, 0));
    assert_eq!(p.made_and_reused(&["--pgo=use"]), (0, all));
    assert_eq!(p.made_and_reused(&[]), (0, all));
    p.build(&["--pgo=train"]);
    p.run("4000");
    assert_eq!(p.made_and_reused(&["--pgo=use"]), (all, 0), "other counts");
    let checked = p.pado(&[("PADO_CHECK_CACHE", "1")], &["--pgo=use"]);
    assert!(checked.status.success() && checked.stderr.is_empty(), "{}", text(&checked.stderr));
}

#[test]
fn an_old_profile_gives_a_warning_and_the_right_program() {
    for (name, split) in [("old", "0"), ("old_parts", "300")] {
        let p = Program::new(name, split);
        if !p.train() {
            return;
        }
        p.run("900");
        let edited = TOOLS.replace("x % 100 == 0 { small(x) + 1 }", "x % 100 == 0 { if x > 50 { small(x) + 2 } else { 7 } }");
        assert_ne!(edited, TOOLS);
        std::fs::write(p.dir.join("tools.pa"), edited).unwrap();
        let said = p.build(&["--pgo=use"]);
        assert!(said.starts_with("warning: ") && said.contains("changed after `--pgo=train`") && said.lines().count() == 1, "{said}");
        let with = p.run("900");
        p.build(&[]);
        assert_eq!(with, p.run("900"));

        // A new program that counts starts from nothing.
        assert!(p.train());
        assert!(p.profiles().is_empty());
        p.run("900");
        assert_eq!(p.build(&["--pgo=use"]), "");
        // Other options also change the functions.
        assert!(p.build(&["--pgo=use", "--check-overflow"]).contains("build options changed"));
    }
}

#[test]
fn a_missing_or_broken_profile_is_explained() {
    let p = Program::new("missing", "0");
    let refused = |vars: &[(&str, &str)], more: &[&str], parts: &[&str]| {
        let out = p.pado(vars, more);
        let said = text(&out.stderr);
        assert!(!out.status.success(), "{more:?}");
        parts.iter().for_each(|part| assert!(said.contains(part), "{part}: {said}"));
    };
    refused(&[], &["--pgo=use"], &["no profile in", "--pgo=train"]);
    refused(&[], &["--pgo"], &["--pgo=train", "--pgo=use"]);
    // Clang takes this as if it were installed there.
    let nowhere = p.dir.join("nowhere").to_string_lossy().replace('\\', "/");
    let edit = format!("# +-resource-dir={nowhere}");
    refused(&[("CCC_OVERRIDE_OPTIONS", &edit)], &["--pgo=train"], &["needs the profile runtime", "mingw-w64-x86_64-compiler-rt"]);
    let normal = p.pado(&[("CCC_OVERRIDE_OPTIONS", &edit)], &[]);
    assert!(normal.status.success(), "a normal build does not need it: {}", text(&normal.stderr));

    if !p.train() {
        return;
    }
    let folder = p.dir.join("main.exe.pgo");
    std::fs::write(folder.join("broken.profraw"), "not a profile").unwrap();
    refused(&[], &["--pgo=use"], &["cannot use the profile", "broken.profraw"]);
    p.run("500");
    let said = p.build(&["--pgo=use"]);
    assert!(said.contains("warning: a part of the profile cannot be read") && said.contains("broken.profraw"), "{said}");
    assert_eq!(p.run("20").split(' ').count(), 3);
}
