//! `use std.x`: which names of std a file has, and what the compiler says about the others.

use std::path::PathBuf;
use std::process::{Command, Output};

fn ksc(args: &[&str], path: &PathBuf) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).args(args).arg(path).env("NO_COLOR", "1").output();
    out.expect("run ksc")
}

fn program(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ks_std_modules_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir.join(files[0].0)
}

/// The errors of a program that does not compile.
fn errors(name: &str, text: &str) -> String {
    let main = program(name, &[("main.ks", text)]);
    let out = ksc(&["check"], &main);
    assert!(!out.status.success(), "{name} compiles");
    String::from_utf8(out.stderr).unwrap()
}

#[test]
fn a_missing_use_is_named_and_ksc_fix_adds_it() {
    let text = "fn wait(io: Io, time: Duration) { io.sleep(time) }\n\
                fn main() {\n    let io = BlockingIo.new()\n    let to = SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 80u16)\n    \
                wait(io, Duration.from_nanos(1u64))\n    assert(to.port() == 80u16)\n}\n";
    let found = errors("missing", text);
    for line in ["`Duration` is in the module `std.time`", "add the line `use std.time`", "`SocketAddr` is in the module `std.net`", "add the line `use std.net`"] {
        assert!(found.contains(line), "no {line} in:\n{found}");
    }
    let main = program("missing", &[("main.ks", text)]);
    let out = ksc(&["fix"], &main);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let fixed = std::fs::read_to_string(&main).unwrap();
    assert!(fixed.ends_with(text));
    let mut added: Vec<&str> = fixed.strip_suffix(text).unwrap().lines().collect();
    added.sort();
    assert_eq!(added, ["use std.net", "use std.time"]);
}

/// A `use` line is for one file, as for the modules of a program.
#[test]
fn each_file_has_its_own_use_lines() {
    let main = "use std.time\nuse other\nfn main() { assert(other.long().as_millis() == Duration.from_millis(5u64).as_millis()) }\n";
    let other = "pub fn long() -> Duration { Duration.from_millis(5u64) }\n";
    let path = program("files", &[("main.ks", main), ("other.ks", other)]);
    let out = ksc(&["check"], &path);
    let found = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success() && found.contains("other.ks") && found.contains("use std.time"), "{found}");
    let path = program("files", &[("main.ks", main), ("other.ks", &format!("use std.time\n{other}"))]);
    let out = ksc(&["check"], &path);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // Values and their methods need no name.
    let main = "use other\nfn main() { assert(other.long().as_millis() == 5u64) }\n";
    let path = program("files", &[("main.ks", main), ("other.ks", &format!("use std.time\n{other}"))]);
    let out = ksc(&["check"], &path);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_program_may_have_the_names_of_modules_it_does_not_use() {
    let text = "type Duration { days: i64 }\nfn matmul_add(a: i64) -> i64 { a + 1 }\n\
                fn main() {\n    let d = Duration(days: 3)\n    assert(matmul_add(d.days) == 4)\n}\n";
    let main = program("own", &[("main.ks", text)]);
    let out = ksc(&["check"], &main);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn wrong_use_lines_of_std_say_what_to_write() {
    for (name, line, message, hint) in [
        ("unknown", "use std.json2", "std has no module `json2`", "`std.net`"),
        ("bare", "use std", "`use std` names no module", "`std.time`"),
        ("core", "use std.core", "always there", "remove this line"),
        ("item", "use std.time.Duration", "brings in all names", "write `use std.time`"),
    ] {
        let found = errors(name, &format!("{line}\nfn main() {{ }}\n"));
        assert!(found.contains(message) && found.contains(hint), "{line}:\n{found}");
    }
}

/// What the compiler loads for itself stays out of sight, also with the module in use.
#[test]
fn internals_are_no_names_of_a_program() {
    let found = errors("internal", "use std.net\nfn main() {\n    let _ = __net_close(3usize)\n}\n");
    assert!(found.contains("__net_close") && !found.contains("add the line"), "{found}");
}
