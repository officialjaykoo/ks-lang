//! The casing of names (E0065).

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn pado(args: &[&str], dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pado")).args(args).current_dir(dir).output().unwrap()
}

/// A new folder.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("pado_casing_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// What `pado check` says about names, one line each.
fn names(dir: &Path) -> Vec<String> {
    let out = pado(&["check", "--hints=off", "--error-format=json", "t.pa"], dir);
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    let part = |line: &str, key: &str| line.split_once(&format!("\"{key}\":\"")).unwrap().1.split('"').next().unwrap().to_string();
    let found: Vec<_> = text.lines().filter(|l| l.contains("\"code\":")).map(|l| (part(l, "code"), part(l, "message"))).collect();
    assert!(found.iter().all(|f| f.0 == "E0065"), "{text}");
    assert_eq!(out.status.success(), found.is_empty(), "{text}");
    found.into_iter().map(|f| f.1).collect()
}

fn fixed(name: &str, before: &str, args: &[&str]) -> String {
    let dir = folder(name);
    std::fs::write(dir.join("t.pa"), before).unwrap();
    pado(&[&["fix", "t.pa"], args].concat(), &dir);
    let text = std::fs::read_to_string(dir.join("t.pa")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    text
}

const WRONG: &str = r##"type point { X: i64, pub yPos: i64 }
enum Kind { red_one, HTTP }
trait doThing { type out_type
    fn DoIt(self) -> i64 }
impl doThing for point { type out_type = i64
    fn DoIt(self) -> i64 { self.X + self.yPos } }
comptime let maxLen: i64 = 4
fn AddAll[elem: Copy, comptime n: usize](Xs: Array[elem, n], F: fn(elem) -> i64) -> i64 {
    var Sum = 0
    for Item in Xs[..] { Sum += F(Item) }
    let (A, b) = (Sum, 1)
    A + b
}
fn main() {
    let io = BlockingIo.new()
    let P = point(X: 1, yPos: maxLen)
    let k = if P.X > 5 { Kind.red_one } else { Kind.HTTP }
    match k { Kind.red_one => {}, Kind.HTTP => io.println(f"{P.DoIt()} {AddAll([1, 2], fn(V) => V)}") }
    match P.X { otherName => io.println(f"{otherName}") }
}
"##;

#[test]
fn every_kind_of_name() {
    let dir = folder("kinds");
    std::fs::write(dir.join("t.pa"), WRONG).unwrap();
    let found = names(&dir);
    let wanted = [
        "type `point` must be in PascalCase: `Point`", "field `X` must be in snake_case: `x`", "field `yPos` must be in snake_case: `y_pos`",
        "variant `red_one` must be in PascalCase: `RedOne`", "trait `doThing` must be in PascalCase: `DoThing`", "type `out_type` must be in PascalCase: `OutType`",
        "method `DoIt` must be in snake_case: `do_it`", "constant `maxLen` must be in SCREAMING_SNAKE_CASE: `MAX_LEN`", "function `AddAll` must be in snake_case: `add_all`",
        "type parameter `elem` must be in PascalCase: `Elem`", "constant parameter `n` must be in SCREAMING_SNAKE_CASE: `N`", "parameter `Xs` must be in snake_case: `xs`",
        "parameter `F` must be in snake_case: `f`", "variable `Sum` must be in snake_case: `sum`", "variable `Item` must be in snake_case: `item`",
        "variable `A` must be in snake_case: `a`", "variable `P` must be in snake_case: `p`", "parameter `V` must be in snake_case: `v`",
        "variable `otherName` must be in snake_case: `other_name`",
    ];
    assert_eq!(found, wanted);
    // All of them can be renamed, and the program does the same.
    let out = pado(&["fix", "t.pa"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(names(&dir).is_empty());
    let text = std::fs::read_to_string(dir.join("t.pa")).unwrap();
    assert!(text.contains("fn add_all[Elem: Copy, comptime N: usize](xs: Array[Elem, N], f: fn(Elem) -> i64) -> i64 {"), "{text}");
    assert_eq!(String::from_utf8_lossy(&pado(&["run", "t.pa"], &dir).stdout), "5 4\n1\n");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn names_that_are_right_or_not_chosen() {
    let dir = folder("right");
    let text = r##"@c
type c_thing { Aa: i32 }
extern "C" fn GetTickCount(Unused: i32) -> u32
@export("pado_callBack")
fn callBack(x: i32) -> i32 { x }
type _Hidden { _x: i64, type_: i64 }
type X86_64 { r8: i64 }
enum Wire { HTTP, Http2, A1 }
type Table[Key: Copy, Value, K2] { key: Key, value: Value, more: K2 }
impl[Key: Copy, Value, K2] Table[Key, Value, K2] { fn both[Other](self, move o: Other) -> (Key, Other) { (self.key, move o) } }
comptime let _LIMIT_2: i64 = 3
comptime let N: usize = 2
fn __own(_: i64, _unused: i64, comptime n: i64) -> i64 { n }
fn main() { let __x_1 = __own(1, 2, 3) + _LIMIT_2 }
"##;
    std::fs::write(dir.join("t.pa"), text).unwrap();
    assert_eq!(names(&dir), Vec::<String>::new());
    // Only an error of its own shows that it is looked for in functions that nothing uses, and what a word of the language gets.
    std::fs::write(dir.join("t.pa"), "fn Type() {}\nfn a[key, Two_Words](k: key, l: Two_Words) { let I64 = 1 }\nfn main() {}\n").unwrap();
    let found = names(&dir);
    assert_eq!(found[0], "function `Type` must be in snake_case, and `type` is a word of the language: `type_`");
    assert_eq!(found[1..3], ["type parameter `key` must be in PascalCase: `Key`", "type parameter `Two_Words` must be in PascalCase: `TwoWords`"]);
    assert_eq!(found[3], "variable `I64` must be in snake_case, and `i64` is a word of the language: `i64_`");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renamed_only_where_it_is_safe() {
    // The new name is there already, in the function or in the program.
    for (i, text) in [
        "fn main() {\n    let Abc = 1\n    let abc = 2\n    let c = Abc + abc\n}\n",
        "fn Total() -> i64 { 1 }\nfn main() {\n    let total = Total()\n}\n",
        // A variable has the name of a field.
        "type P { Aa: i64 }\ncomptime let Aa: i64 = 3\nfn main() { let p = P(Aa: Aa) }\n",
        // Std has it.
        "type list { a: i64 }\nfn main() { let a = list(a: 1) }\n",
        // No program: another package can use it. And it is printed.
        "pub fn getIt() -> i64 { 1 }\n",
        "@derive(Show)\nenum Kind { red_one }\nfn main() { let k = Kind.red_one }\n",
    ].iter().enumerate() {
        let after = fixed(&format!("unsafe{i}"), text, &[]);
        assert_eq!(&after, text);
    }
    assert_eq!(fixed("library", "pub fn getIt() -> i64 { 1 }\n", &["--maybe-incorrect"]), "pub fn get_it() -> i64 { 1 }\n");
    // The same name in two functions is two names, and in an f-string it is one too.
    let two = "fn f() -> i64 {\n    let Ab = 1\n    Ab\n}\nfn main() {\n    let ab = f()\n    BlockingIo.new().println(f\"{ab}\")\n}\nfn g(Ab: i64) -> String { f\"Ab {Ab + 1}\".to_string() }\n";
    let after = fixed("two", two, &[]);
    assert_eq!(after, two.replace("let Ab = 1\n    Ab", "let ab = 1\n    ab").replace("g(Ab", "g(ab").replace("{Ab + 1}", "{ab + 1}"));
}

#[test]
fn renamed_in_all_modules() {
    let dir = folder("modules");
    std::fs::write(dir.join("t.pa"), "use shapes\nuse shapes.myArea\n\nfn main() {\n    let a = myArea(shapes.square(side: 3))\n    BlockingIo.new().println(f\"{a}\")\n}\n").unwrap();
    std::fs::write(dir.join("shapes.pa"), "pub type square { pub side: i64 }\n\npub fn myArea(s: square) -> i64 { s.side * s.side }\n").unwrap();
    assert_eq!(names(&dir).len(), 2);
    let json = String::from_utf8_lossy(&pado(&["check", "--error-format=json", "t.pa"], &dir).stderr).into_owned();
    assert!(json.contains("{\"file\":\"t.pa\",\"span\":{\"start\":22,\"end\":28,\"line_start\":2,\"col_start\":12,\"line_end\":2,\"col_end\":18},\"replacement\":\"my_area\""), "{json}");
    let out = pado(&["fix", "t.pa"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(std::fs::read_to_string(dir.join("t.pa")).unwrap().contains("use shapes.my_area\n\nfn main() {\n    let a = my_area(shapes.Square(side: 3))"));
    assert_eq!(String::from_utf8_lossy(&pado(&["run", "t.pa"], &dir).stdout), "9\n");
    // The name of a file is a name too.
    std::fs::write(dir.join("myShapes.pa"), "pub fn f() {}\n").unwrap();
    std::fs::write(dir.join("t.pa"), "use myShapes\nfn main() { myShapes.f() }\n").unwrap();
    assert_eq!(names(&dir), ["module `myShapes` must be in snake_case: `my_shapes`"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// No `use` line names the file that is given to `pado`: a name that no module could have is only a hint.
#[test]
fn the_name_of_the_first_file() {
    let dir = folder("first");
    let text = "fn main() { BlockingIo.new().println(\"1\") }\n@test\nfn a() {}\n";
    for (name, new) in [("my-app", "my_app"), ("myApp", "my_app"), ("2048", "_2048"), ("시작", "main"), ("loop", "loop_")] {
        let file = format!("{name}.pa");
        std::fs::write(dir.join(&file), text).unwrap();
        for command in ["check", "build", "run", "test"] {
            let out = pado(&[command, &file], &dir);
            let said = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success() && !said.contains("E0065"), "{command} {name}\n{said}");
            let hint = format!("hint: {file}:1:1: no module could have the name of this file, `{name}`\n    better: rename it to `{new}.pa`");
            assert_eq!(said.contains(&hint), command == "check", "{command} {name}\n{said}");
        }
        assert!(pado(&["check", "--hints=off", &file], &dir).stderr.is_empty());
    }
    // One that is right, and the name of a folder.
    for file in ["my_app.pa", "mod.pa"] {
        std::fs::write(dir.join(file), text).unwrap();
        let out = pado(&["check", file], &dir);
        assert!(out.status.success() && out.stderr.is_empty(), "{file}");
    }
    // `pado fix` leaves the file where it is.
    std::fs::write(dir.join("my-app.pa"), "fn main() {\n    let Ab = 1\n    BlockingIo.new().println(f\"{Ab}\")\n}\n").unwrap();
    assert!(pado(&["fix", "my-app.pa"], &dir).status.success());
    assert_eq!(String::from_utf8_lossy(&pado(&["run", "my-app.pa"], &dir).stdout), "1\n");
    // A `use` line that names it makes it a module like the others.
    std::fs::write(dir.join("t.pa"), "use other\npub fn f() {}\nfn main() { other.g() }\n").unwrap();
    std::fs::write(dir.join("other.pa"), "use t\npub fn g() { t.f() }\n").unwrap();
    assert_eq!(names(&dir), Vec::<String>::new());
    std::fs::write(dir.join("myT.pa"), "use other\npub fn f() {}\nfn main() { other.g() }\n").unwrap();
    std::fs::write(dir.join("other.pa"), "use myT\npub fn g() { myT.f() }\n").unwrap();
    let said = String::from_utf8_lossy(&pado(&["check", "myT.pa"], &dir).stderr).into_owned();
    assert!(said.contains("E0065") && said.contains("module `myT` must be in snake_case: `my_t`"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
