//! `use std.x`: which names of std a file has, and what the compiler says about the others.

use std::path::PathBuf;
use std::process::{Command, Output};

fn pado(args: &[&str], path: &PathBuf) -> Output {
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(args).arg(path).env("NO_COLOR", "1").output();
    out.expect("run pado")
}

fn program(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_std_modules_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    dir.join(files[0].0)
}

/// The errors of a program that does not compile.
fn errors(name: &str, text: &str) -> String {
    let main = program(name, &[("main.pa", text)]);
    let out = pado(&["check"], &main);
    assert!(!out.status.success(), "{name} compiles");
    String::from_utf8(out.stderr).unwrap()
}

fn compiles(name: &str, files: &[(&str, &str)]) {
    let out = pado(&["test"], &program(name, files));
    assert!(out.status.success(), "{name}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_missing_use_is_named_and_pado_fix_adds_it() {
    let text = "fn wait(io: Io, time: Duration) { let _ = io.sleep(time) }\n\
                fn main() {\n    let io = BlockingIo.new()\n    let to = SocketAddr.v4(127u8, 0u8, 0u8, 1u8, 80u16)\n    \
                wait(io, Duration.from_nanos(1u64))\n    let xs = Deque[i64].new()\n    let h = thread_spawn(fn() -> i64 { 1 })\n    \
                assert(to.port() == 80u16)\n}\n";
    let found = errors("missing", text);
    for line in ["`Duration` is in the module `std.time`", "add the line `use std.time.Duration`", "add the line `use std.net.SocketAddr`", "add the line `use std.collections.Deque`"] {
        assert!(found.contains(line), "no {line} in:\n{found}");
    }
    let main = program("missing", &[("main.pa", text)]);
    let out = pado(&["fix"], &main);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let fixed = std::fs::read_to_string(&main).unwrap();
    let added = "use std.collections.Deque\nuse std.net.SocketAddr\nuse std.thread.thread_spawn\nuse std.time.Duration\n";
    assert_eq!(fixed, format!("{added}{text}"));
}

/// As for the modules of a program: `use` of a module gives `module.Name`, and of a name that name.
#[test]
fn a_use_gives_the_module_or_the_name_and_nothing_else() {
    let text = "use std.collections\nuse std.sync\nuse std.sync.Mutex\nuse std.thread\nuse std.time\n\
                type Held { d: time.Duration, m: sync.Mutex[i64] }\n\
                fn take(d: time.Duration) -> u64 { d.as_millis() }\n\
                fn apply(f: fn(u64) -> time.Duration) -> u64 { f(2u64).as_millis() }\n\
                fn millis(n: u64) -> time.Duration { time.Duration.from_millis(n) }\n\
                @test\nfn t() {\n    var xs = collections.Deque[i64].new()\n    xs.push_back(4)\n    \
                let h = Held(d: millis(3u64), m: Mutex[i64].new(1))\n    assert(take(h.d) == 3u64 && apply(millis) == 2u64)\n    \
                let n = sync.AtomicI64.new(0)\n    \
                thread.thread_scope(fn(s: thread.ThreadScope) { s.spawn(fn() { n.store(xs[checked 0usize], sync.Ordering.SeqCst) }) })\n    \
                let (tx, rx) = sync.channel[i64](1usize)\n    let _ = tx.send(n.load(sync.Ordering.SeqCst))\n    \
                match rx.try_recv() {\n        Ok(x) => assert(x == 4)\n        Err(sync.TryRecvError.Empty) => assert(false)\n        Err(_) => assert(false)\n    }\n    \
                assert(thread.thread_spawn(fn() -> i64 { 5 }).join() == 5)\n}\n";
    compiles("both", &[("main.pa", text)]);
    let found = errors("only_module", "use std.time\nfn main() { let d = Duration.from_millis(5u64) }\n");
    assert!(found.contains("add the line `use std.time.Duration` at the top of the file, or write `time.Duration`"), "{found}");
    let found = errors("wrong_module", "use std.time\nfn main() {\n    let a = time.Mutex[i64].new(1)\n    let b = time.List[i64].new()\n    let c = time.now()\n}\n");
    for hint in ["it is `std.sync.Mutex`", "`List` is always there", "`std.time` has `DateTime`, `Duration`, `Instant`"] {
        assert!(found.contains(hint), "no {hint} in:\n{found}");
    }
}

/// The same syntax for a module of the program.
#[test]
fn a_module_of_the_program_works_the_same() {
    let shapes = "pub type P[T] { pub v: T }\nimpl[T] P[T] { pub fn new(move v: T) -> P[T] { P[T](v: v) } }\n\
                  pub fn twice(x: i64) -> i64 { x * 2 }\npub fn same[T](move x: T) -> T { x }\n";
    let main = "use shapes\nfn apply(f: fn(i64) -> i64) -> i64 { f(3) }\n\
                @test\nfn t() {\n    let p = shapes.P[i64].new(3)\n    let q = shapes.P[i64](v: 4)\n    \
                assert(p.v + q.v == 7 && apply(shapes.twice) == 6 && shapes.same[i64](5) == 5)\n    \
                let shapes = shapes.P[i64].new(8)\n    assert(shapes.v == 8)\n}\n";
    compiles("own_module", &[("main.pa", main), ("shapes.pa", shapes)]);
}

/// A `use` line is for one file, as for the modules of a program.
#[test]
fn each_file_has_its_own_use_lines() {
    let main = "use std.time.Duration\nuse other\nfn main() { assert(other.long().as_millis() == Duration.from_millis(5u64).as_millis()) }\n";
    let other = "pub fn long() -> Duration { Duration.from_millis(5u64) }\n";
    let path = program("files", &[("main.pa", main), ("other.pa", other)]);
    let out = pado(&["check"], &path);
    let found = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success() && found.contains("other.pa") && found.contains("use std.time.Duration"), "{found}");
    // Values and their methods need no name.
    let main = "use other\n@test\nfn t() { assert(other.long().as_millis() == 5u64) }\n";
    compiles("files", &[("main.pa", main), ("other.pa", &format!("use std.time.Duration\n{other}"))]);
}

/// What the program declares comes before what it imports, from std and from its own modules. A local
/// comes before a module.
#[test]
fn names_of_the_program_come_first() {
    let text = "type Duration { days: i64 }\nfn matmul_add(a: i64) -> i64 { a + 1 }\n\
                @test\nfn t() {\n    let d = Duration(days: 3)\n    assert(matmul_add(d.days) == 4)\n}\n";
    compiles("own", &[("main.pa", text)]);
    let other = "pub type Duration { pub days: i64 }\npub fn matmul_add(a: i64) -> i64 { a + 2 }\n";
    for line in ["use std.time.Duration", "use other.matmul_add"] {
        let out = pado(&["check"], &program("own_and_use", &[("main.pa", &format!("{line}\n{text}")), ("other.pa", other)]));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && stderr.contains("E0007") && stderr.contains(line), "{line}: {stderr}");
    }
    let module = "use time\n@test\nfn t() { assert(time.Duration(days: 3).days == 3) }\n";
    compiles("module_name", &[("main.pa", module), ("time.pa", other)]);
    let local = "use std.io\nuse std.time\nfn say(io: Io, time: time.Duration) {\n    \
                 let f = fn() -> u64 { time.as_millis() }\n    if f() != time.as_millis() { io.println(\"no\") }\n}\n\
                 @test\nfn t() { say(io.EventedIo.new(), time.Duration.from_millis(3u64)) }\n";
    let out = pado(&["check"], &program("local", &[("main.pa", &local.replace("@test\nfn t()", "fn main()"))]));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn wrong_use_lines_of_std_say_what_to_write() {
    for (name, line, message, hint) in [
        ("unknown", "use std.json2", "std has no module `json2`", "`std.net`"),
        ("bare", "use std", "`use std` names no module", "`std.time`"),
        ("core", "use std.core", "always there", "remove this line"),
        ("in_core", "use std.collections.Map", "`Map` is always there", "remove this line"),
        ("item", "use std.time.Moment", "no item `Moment` in module `std.time`", "`Instant`"),
        ("private", "use std.net.__net_close", "no item `__net_close`", "`TcpStream`"),
        ("other_module", "use std.thread.Mutex", "no item `Mutex` in module `std.thread`", "write `use std.sync.Mutex`"),
        ("no_module", "use std.Arc", "std has no module `Arc`", "write `use std.sync.Arc`"),
        ("too_deep", "use std.sync.atomic.AtomicI64", "no item `atomic.AtomicI64`", "write `use std.sync.AtomicI64`"),
    ] {
        let found = errors(name, &format!("{line}\nfn main() {{ }}\n"));
        assert!(found.contains(message) && found.contains(hint), "{line}:\n{found}");
    }
}

/// What the compiler loads for itself stays out of sight, also with the module in use.
#[test]
fn internals_are_no_names_of_a_program() {
    for call in ["__net_close(3usize)", "net.__net_close(3usize)"] {
        let found = errors("internal", &format!("use std.net\nfn main() {{\n    let _ = {call}\n}}\n"));
        assert!(found.contains("__net_close") && !found.contains("add the line"), "{found}");
    }
}

#[test]
fn paths_and_arguments_are_utf8() {
    let main = "use other.two\nfn main() {\n    let io = BlockingIo.new()\n    let args = io.args()\n    let path = args[checked 1].as_str()\n    \
                let ok = io.write_file(path, \"안녕\").is_ok()\n    let back = io.read_file(path).unwrap()\n    \
                io.println(f\"{ok} {back} {two()} {args.len()}\")\n}\n";
    let made = program("이름", &[("start.pa", main), ("other.pa", "pub fn two() -> i64 { 2 }\n")]);
    let exe = made.with_file_name("결과.exe");
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg("build").arg(&made).arg("-o").arg(&exe).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // This name is in no code page of Windows.
    let file = made.with_file_name("나é🦀.txt");
    let out = Command::new(&exe).arg(&file).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "true 안녕 2 2\n");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "안녕");
}
