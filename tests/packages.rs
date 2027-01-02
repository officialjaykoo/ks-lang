//! Several packages in one program, with folders as dependencies. Only the compiler in Pado has them, so with the one in Rust these tests do
//! nothing.

use std::path::{Path, PathBuf};
use std::process::Command;

fn pado(folder: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(args).current_dir(folder).env("NO_COLOR", "1").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text.replace("\r\n", "\n"))
}

/// An empty folder.
fn folder(name: &str) -> PathBuf {
    let made = std::env::temp_dir().join(format!("pado_packages_{name}"));
    let _ = std::fs::remove_dir_all(&made);
    std::fs::create_dir_all(&made).unwrap();
    made
}

fn write(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The `pado.toml` of a package that needs others, each in a folder with its name next to it.
fn package(folder: &Path, name: &str, needs: &[&str]) {
    let mut text = format!("[package]\nname = \"{name}\"\n\n[dependencies]\n");
    for other in needs {
        text += &format!("{other} = \"../{other}\"\n");
    }
    write(folder, &format!("{name}/pado.toml"), &text);
}

fn right(folder: &Path, args: &[&str]) -> String {
    let (is_right, text) = pado(folder, args);
    assert!(is_right, "pado {args:?}: {text}");
    text
}

fn wrong(folder: &Path, args: &[&str], why: &[&str]) {
    let (is_right, text) = pado(folder, args);
    assert!(!is_right, "pado {args:?}: {text}");
    for part in why {
        assert!(text.contains(part), "{part}: {text}");
    }
}

const PRINT: &str = "    let io = BlockingIo.new()\n";

#[test]
fn modules_of_a_package() {
    let tmp = folder("modules");
    package(&tmp, "json", &[]);
    write(&tmp, "json/src/lib.pa", "use value\n\npub fn parse(x: i64) -> value.Json { value.Json(x: x) }\n");
    // `lib` is the same module as the package itself, and the file has a test that is not the program's.
    write(&tmp, "json/src/value.pa", "use lib\n\npub type Json { pub x: i64 }\n\nimpl Json { pub fn again(self) -> Json { lib.parse(self.x + 1) } }\n\n@test\nfn own() { assert(false) }\n");
    write(&tmp, "json/src/deep/mod.pa", "pub fn one() -> i64 { 1 }\n");
    package(&tmp, "app", &["json"]);
    // The program has a module `value` too.
    write(&tmp, "app/src/value.pa", "pub fn two() -> i64 { 2 }\n");
    let main = format!("use json\nuse json.parse\nuse json.value.Json\nuse json.deep\nuse value\n\nfn main() {{\n{PRINT}    let a: Json = parse(3)\n    let b = json.parse(a.again().x)\n    io.println(f\"{{b.x}} {{deep.one()}} {{value.two()}}\")\n}}\n\n@test\nfn is_right() {{ assert(json.parse(1).again().x == 2) }}\n");
    write(&tmp, "app/src/main.pa", &main);
    let app = tmp.join("app");
    assert_eq!(right(&app, &["run"]), "4 1 2\n");
    // Also with the file, from another folder.
    assert_eq!(right(&tmp, &["run", "app/src/main.pa"]), "4 1 2\n");
    assert!(right(&app, &["test"]).contains(" 1 passed"));
    right(&app, &["check"]);
    wrong(&tmp.join("json"), &["test"], &["value.own"]);

    // Types in errors have the package in front of them.
    write(&app, "src/main.pa", "use json\n\nfn main() { let x: i64 = json.parse(1) }\n");
    wrong(&app, &["check"], &["json.value.Json"]);
    write(&app, "src/main.pa", "use json.nope.x\n\nfn main() {}\n");
    wrong(&app, &["check"], &["E0020", "cannot find module `json.nope.x`"]);
    std::fs::remove_file(tmp.join("json/src/lib.pa")).unwrap();
    write(&app, "src/main.pa", "use json\n\nfn main() {}\n");
    wrong(&app, &["check"], &["E0020", "the package has no `../json/src/lib.pa`"]);
}

#[test]
fn a_dependency_of_a_dependency() {
    let tmp = folder("inner");
    package(&tmp, "base", &[]);
    write(&tmp, "base/src/lib.pa", "pub type Point { pub x: i64 }\n\nimpl Point { pub fn double(self) -> i64 { self.x * 2 } }\n\npub trait Area { fn area(self) -> i64 }\n\nimpl Area for Point { fn area(self) -> i64 { self.x * 100 } }\n");
    package(&tmp, "shapes", &["base"]);
    write(&tmp, "shapes/src/lib.pa", "use base\nuse base.Area\n\npub fn make() -> base.Point { base.Point(x: 4) }\n\npub fn area(p: base.Point) -> i64 { p.area() }\n");
    package(&tmp, "app", &["shapes"]);
    let app = tmp.join("app");
    // The type is not named, but its own methods are there.
    write(&app, "src/main.pa", &format!("use shapes\n\nfn main() {{\n{PRINT}    let p = shapes.make()\n    io.println(f\"{{p.double()}} {{shapes.area(p)}}\")\n}}\n"));
    assert_eq!(right(&app, &["run"]), "8 400\n");
    // The package itself has no name here, and a method of its traits is not seen.
    write(&app, "src/main.pa", "use base\n\nfn main() {}\n");
    wrong(&app, &["check"], &["E0020", "cannot find module `base`"]);
    write(&app, "src/main.pa", "use shapes\n\nfn main() { let _ = shapes.make().area() }\n");
    wrong(&app, &["check"], &["E0004", "unknown method `.area()`"]);

    // It is the same package if the program names it too, whatever the way to its folder is, and also under another name.
    write(&app, "pado.toml", "[package]\nname = \"app\"\n[dependencies]\nshapes = \"../shapes\"\nground = \"./../app/../base/\"\n");
    write(&app, "src/main.pa", &format!("use shapes\nuse ground\n\nfn main() {{\n{PRINT}    let p: ground.Point = shapes.make()\n    io.println(f\"{{p.area()}}\")\n}}\n"));
    assert_eq!(right(&app, &["run"]), "400\n");
}

#[test]
fn what_is_wrong_with_dependencies() {
    let tmp = folder("wrong");
    let app = tmp.join("app");
    package(&tmp, "app", &["json"]);
    write(&app, "src/main.pa", "fn main() {}\n");
    wrong(&app, &["check"], &["pado.toml:5: the folder `../json` of `json` has no `pado.toml`"]);
    package(&tmp, "json", &[]);
    write(&tmp, "json/src/lib.pa", "pub fn one() -> i64 { 1 }\n");
    right(&app, &["check"]);

    // A name that is both.
    write(&app, "src/json.pa", "");
    wrong(&app, &["build"], &["pado.toml:5: `json` is a dependency, and also `src/json.pa`"]);
    std::fs::remove_file(app.join("src/json.pa")).unwrap();
    write(&app, "src/json/a.pa", "");
    wrong(&app, &["build"], &["`json` is a dependency, and also `src/json`"]);
    std::fs::remove_dir_all(app.join("src/json")).unwrap();

    // Circles.
    package(&tmp, "json", &["text"]);
    package(&tmp, "text", &["json"]);
    write(&tmp, "text/src/lib.pa", "");
    wrong(&app, &["check"], &["packages need each other in a circle: `json` -> `text` -> `json`"]);
    package(&tmp, "json", &["app"]);
    wrong(&app, &["check"], &["`app` -> `json` -> `app`"]);

    write(&app, "pado.toml", "[package]\nname = \"app\"\n[dependencies]\njson = \"github.com/a/json\"\n");
    wrong(&app, &["check"], &["pado.toml:4: ", "`github.com/a/json` needs a version"]);
    write(&app, "pado.toml", "[package]\nname = \"app\"\n[dependencies]\nstd = \"../json\"\n");
    wrong(&app, &["check"], &["pado.toml:4: `std` cannot be the name of a package"]);
}

#[test]
fn a_folder_that_is_internal() {
    let tmp = folder("internal");
    package(&tmp, "json", &[]);
    write(&tmp, "json/src/lib.pa", "use internal.deep.scan\n\npub fn one() -> scan.One { scan.one() }\n");
    write(&tmp, "json/src/internal/deep/scan.pa", "pub type One { pub x: i64 }\n\npub fn one() -> One { One(x: 1) }\n");
    write(&tmp, "json/src/internal/mod.pa", "pub fn two() -> i64 { 2 }\n");
    package(&tmp, "app", &["json"]);
    let app = tmp.join("app");
    // Its own folder with this name is no matter, and neither is a value of such a type.
    write(&app, "src/internal/own.pa", "pub fn three() -> i64 { 3 }\n");
    write(&app, "src/main.pa", &format!("use json\nuse internal.own\n\nfn main() {{\n{PRINT}    io.println(f\"{{json.one().x}} {{own.three()}}\")\n}}\n"));
    assert_eq!(right(&app, &["run"]), "1 3\n");
    for line in ["json.internal.deep.scan", "json.internal.deep.scan.one", "json.internal", "json.internal.two"] {
        write(&app, "src/main.pa", &format!("use {line}\n\nfn main() {{}}\n"));
        wrong(&app, &["check"], &["E0021", "is in a folder `internal`: only the package `json` can use it"]);
    }
}

#[test]
fn methods_of_packages_that_do_not_know_each_other() {
    let tmp = folder("methods");
    for (name, number) in [("one", 1), ("two", 2)] {
        package(&tmp, name, &[]);
        write(&tmp, &format!("{name}/src/lib.pa"), &format!("pub trait Tell {{ fn tell(self) -> i64 }}\n\nimpl Tell for i64 {{ fn tell(self) -> i64 {{ self * 10 + {number} }} }}\n\nimpl String {{ pub fn shout(self) -> i64 {{ {number} }} }}\n\npub fn all(x: i64) -> i64 {{ x.tell() * 10 + \"a\".to_string().shout() }}\n\npub fn told[T: Tell](x: T) -> i64 {{ x.tell() }}\n"));
    }
    package(&tmp, "app", &["one", "two"]);
    let app = tmp.join("app");
    // Each sees its own, also those of a foreign type, and the program its own first.
    let text = format!("use one\nuse two\n\nimpl String {{ pub fn shout(self) -> i64 {{ 3 }} }}\n\nfn main() {{\n{PRINT}    let own = \"a\".to_string().shout()\n    io.println(f\"{{one.all(5)}} {{two.all(5)}} {{one.told(6)}} {{two.told(6)}} {{own}}\")\n}}\n");
    write(&app, "src/main.pa", &text);
    assert_eq!(right(&app, &["run"]), "511 522 61 62 3\n");

    // Both are needed, so only a call here is ambiguous.
    write(&app, "src/main.pa", "use one\nuse two\n\nfn main() { let _ = 5i64.tell() }\n");
    wrong(&app, &["check"], &["E0006", "ambiguous trait method `tell`"]);
    write(&app, "src/main.pa", "use one\nuse two\n\ntrait Mine { fn tell(self) -> i64 }\nimpl Mine for i64 { fn tell(self) -> i64 { 7 } }\n\nfn main() { assert(5i64.tell() == 7) }\n");
    right(&app, &["run"]);
    // A method that another package gave to a type of std.
    write(&app, "src/main.pa", "use one\n\nfn main() { let _ = \"a\".to_string().shout() }\n");
    wrong(&app, &["check"], &["E0004", "unknown method `.shout()`"]);
    // Two of the same package are as they were.
    write(&app, "src/main.pa", "use other\n\nimpl String { pub fn shout(self) -> i64 { 3 } }\n\nfn main() {}\n");
    write(&app, "src/other.pa", "impl String { pub fn shout(self) -> i64 { 4 } }\n");
    wrong(&app, &["check"], &["E0007", "duplicate method `shout`"]);
}

#[test]
fn a_foreign_type_and_its_new_methods() {
    let tmp = folder("types");
    package(&tmp, "shapes", &[]);
    write(&tmp, "shapes/src/lib.pa", "pub type Box2 { pub x: i64 }\n\nimpl Box2 {\n    pub fn area(self) -> i64 { 1 }\n    pub fn width(self) -> i64 { 2 }\n    pub fn height(self) -> i64 { 3 }\n    fn hidden(self) -> i64 { 4 }\n}\n");
    package(&tmp, "app", &["shapes"]);
    let app = tmp.join("app");
    // What the program itself says comes before what the package has, or gets later: a method and a trait.
    write(&app, "src/main.pa", &format!("use shapes.Box2\n\nimpl Box2 {{ pub fn area(self) -> i64 {{ 10 }} }}\n\ntrait Wide {{ fn width(self) -> i64 }}\n\nimpl Wide for Box2 {{ fn width(self) -> i64 {{ 20 }} }}\n\nfn main() {{\n{PRINT}    let b = Box2(x: 1)\n    io.println(f\"{{b.area()}} {{b.width()}} {{b.height()}}\")\n}}\n"));
    assert_eq!(right(&app, &["run"]), "10 20 3\n");
    write(&app, "src/main.pa", "use shapes.Box2\n\nfn main() { let _ = Box2(x: 1).hidden() }\n");
    wrong(&app, &["check"], &["E0021", "method `hidden` on `Box2` in module `shapes` is private"]);
}

#[test]
fn associated_types_of_two_packages() {
    let tmp = folder("assoc");
    package(&tmp, "base", &[]);
    write(&tmp, "base/src/lib.pa", "pub trait Maker {\n    type Out\n    fn make(self) -> Self.Out\n}\n\npub fn made[T: Maker](x: T) -> T.Out { x.make() }\n");
    package(&tmp, "app", &["base"]);
    let app = tmp.join("app");
    // The program's own trait has an `Out` for the type too.
    write(&app, "src/main.pa", &format!("use base\nuse base.Maker\n\ntype P {{ x: i64 }}\n\nimpl Maker for P {{\n    type Out = i64\n    fn make(self) -> i64 {{ self.x }}\n}}\n\ntrait Other {{ type Out }}\n\nimpl Other for P {{ type Out = bool }}\n\nfn main() {{\n{PRINT}    let y: i64 = base.made(P(x: 5))\n    io.println(f\"{{y}}\")\n}}\n"));
    assert_eq!(right(&app, &["run"]), "5\n");
}

#[test]
fn the_orphan_rule() {
    let tmp = folder("orphan");
    package(&tmp, "one", &[]);
    write(&tmp, "one/src/lib.pa", "pub trait Tell { fn tell(self) -> i64 }\n\npub type P { pub x: i64 }\n");
    package(&tmp, "app", &["one"]);
    let app = tmp.join("app");
    for text in ["impl Tell for f64 { fn tell(self) -> i64 { 1 } }", "impl Tell for P { fn tell(self) -> i64 { 1 } }", "impl Clone for P { fn clone(self) -> P { P(x: 1) } }"] {
        write(&app, "src/main.pa", &format!("use one.Tell\nuse one.P\n\n{text}\n\nfn main() {{}}\n"));
        wrong(&app, &["check"], &["E0018"]);
    }
    write(&app, "src/main.pa", "use one.Tell\nuse one.P\n\ntype Q { x: i64 }\n\nimpl Tell for Q { fn tell(self) -> i64 { self.x } }\n\ntrait Own { fn own(self) -> i64 }\n\nimpl Own for P { fn own(self) -> i64 { self.x } }\n\nfn main() { assert(Q(x: 1).tell() + P(x: 2).own() == 3) }\n");
    right(&app, &["run"]);
}

#[test]
fn functions_of_c() {
    let tmp = folder("c");
    package(&tmp, "one", &[]);
    write(&tmp, "one/src/lib.pa", "@c\npub type Handle { x: i32 }\n\nextern \"C\" fn labs(x: i64) -> i64\nextern \"C\" fn getenv(name: *Handle) -> *Handle\nextern \"C\" fn pado_small(x: i8) -> i32\n\n// SAFETY: it only looks at the number.\npub fn size(x: i64) -> i64 { unsafe { labs(x) } }\n\n@export(\"pado_same\")\npub fn a() -> i32 { 1 }\n");
    package(&tmp, "app", &["one"]);
    let app = tmp.join("app");
    write(&app, "src/main.pa", &format!("use one\n\nextern \"C\" fn getenv(name: *u8) -> *u8\nextern \"C\" fn labs(x: i64) -> i64\n\nfn main() {{\n{PRINT}    // SAFETY: the text ends with a 0.\n    let is_there = unsafe {{ !getenv(\"PATH\\0\".as_ptr()).is_null() }}\n    io.println(f\"{{one.size(-3)}} {{is_there}}\")\n}}\n"));
    assert_eq!(right(&app, &["run"]), "3 true\n");
    // Not the same for C.
    write(&app, "src/main.pa", "use one\n\nextern \"C\" fn labs(x: i32) -> i64\n\nfn main() {}\n");
    wrong(&app, &["check"], &["E0038", "labs"]);
    write(&app, "src/main.pa", "use one\n\nextern \"C\" fn pado_small(x: u8) -> i32\n\nfn main() {}\n");
    wrong(&app, &["check"], &["E0038", "pado_small"]);
    // In one package they have to be equal, also if another one comes first.
    write(&app, "src/main.pa", "use one\nuse other\n\nextern \"C\" fn getenv(name: *u8) -> *u8\n\nfn main() {}\n");
    write(&app, "src/other.pa", "extern \"C\" fn getenv(name: *i8) -> *i8\n");
    wrong(&app, &["check"], &["E0038", "getenv"]);

    write(&app, "src/main.pa", "use one\n\n@export(\"pado_same\")\npub fn b() -> i32 { 2 }\n\nfn main() {}\n");
    wrong(&app, &["check"], &["E0007", "duplicate `@export(\"pado_same\")`: `b` in module `main` has it too"]);
}

#[test]
fn fix_leaves_other_packages_alone() {
    let tmp = folder("fix");
    package(&tmp, "json", &[]);
    let text = "pub fn f() -> i64\n{\n    1\n}\n";
    write(&tmp, "json/src/lib.pa", text);
    package(&tmp, "app", &["json"]);
    let app = tmp.join("app");
    write(&app, "src/main.pa", "use json\n\nfn main()\n{\n}\n");
    wrong(&app, &["fix"], &["../json/src/lib.pa"]);
    assert_eq!(std::fs::read_to_string(tmp.join("json/src/lib.pa")).unwrap(), text);
    assert!(std::fs::read_to_string(app.join("src/main.pa")).unwrap().contains("fn main() {"));
}

#[test]
fn c_sources_in_package_and_dependency() {
    let tmp = folder("c_sources");
    write(&tmp, "clib/pado.toml", "[package]\nname = \"clib\"\n\n[c]\nsources = [\"c/math.c\"]\ninclude = [\"c\"]\ndefines = [\"SCALE=3\"]\nflags = [\"-std=c11\", \"-Wall\"]\n");
    write(&tmp, "clib/c/math.h", "#define BONUS 5\nstruct Pair { int a; long long b; };\n");
    write(&tmp, "clib/c/math.c", "#include \"math.h\"\nint add_scaled(int x, int y) { return (x + y) * SCALE + BONUS; }\nlong long sum_pair(struct Pair p) { return p.a + p.b; }\n");
    write(&tmp, "clib/src/lib.pa", "@c\npub type Pair {\n    pub a: i32,\n    pub b: i64,\n}\nextern \"C\" fn add_scaled(x: i32, y: i32) -> i32\nextern \"C\" fn sum_pair(p: Pair) -> i64\npub fn compute(x: i32, y: i32) -> i64 {\n    let s = unsafe { add_scaled(x, y) }\n    unsafe { sum_pair(Pair(a: s, b: 100)) }\n}\n");
    package(&tmp, "app", &["clib"]);
    write(&tmp, "app/src/main.pa", &format!("use clib\n\nfn main() {{\n{PRINT}    io.println(f\"{{clib.compute(2, 4)}}\")\n}}\n"));
    let app = tmp.join("app");
    // (2 + 4) * 3 + 5 = 23; 23 + 100 = 123
    assert_eq!(right(&app, &["run"]), "123\n");
    // Change header -> cache must invalidate and recompile.
    write(&tmp, "clib/c/math.h", "#define BONUS 10\nstruct Pair { int a; long long b; };\n");
    assert_eq!(right(&app, &["run"]), "128\n");
    // Small C function is linked into the Pado LLVM module and inlined.
    let exe = tmp.join("app_inlined.exe");
    right(&app, &["build", "--emit-llvm", "-o", exe.to_str().unwrap()]);
    let ll = std::fs::read_to_string(tmp.join("app_inlined.ll")).unwrap();
    assert!(!ll.contains("call i32 @add_scaled("), "expected add_scaled to be inlined into Pado caller");
}

#[test]
fn c_section_rejects_bad_paths_and_flags() {
    let tmp = folder("c_reject");
    let app = tmp.join("app");
    write(&app, "src/main.pa", "fn main() {}\n");

    write(&app, "pado.toml", "[package]\nname = \"app\"\n\n[c]\nsources = [\"../escape.c\"]\n");
    wrong(&app, &["check"], &["must stay inside the package"]);

    write(&app, "pado.toml", "[package]\nname = \"app\"\n\n[c]\ninclude = [\"/etc\"]\n");
    wrong(&app, &["check"], &["must stay inside the package"]);

    for bad in ["-fplugin=bad.so", "-Xclang", "-Wl,--foo", "@resp.txt", "-o", "-include"] {
        write(&app, "pado.toml", &format!("[package]\nname = \"app\"\n\n[c]\nflags = [\"{bad}\"]\n"));
        wrong(&app, &["check"], &["is not allowed in `[c].flags`"]);
    }
}

#[test]
fn c_abi_mismatch_is_compile_error() {
    let tmp = folder("c_abi");
    let app = tmp.join("app");
    write(&app, "pado.toml", "[package]\nname = \"app\"\n\n[c]\nsources = [\"c/api.c\"]\n");
    write(&app, "c/api.c", "struct Pair { int a; long long b; };\nint add_two(int a, int b) { return a + b; }\nlong long take_pair(struct Pair p) { return p.a + p.b; }\n");

    // Wrong parameter width: i64 vs i32
    write(&app, "src/main.pa", "extern \"C\" fn add_two(a: i64, b: i32) -> i32\nfn main() { let _ = unsafe { add_two(1, 2) } }\n");
    wrong(&app, &["build"], &["C ABI mismatch", "add_two", "Pado declaration", "C definition"]);

    // Wrong argument count
    write(&app, "src/main.pa", "extern \"C\" fn add_two(a: i32) -> i32\nfn main() { let _ = unsafe { add_two(1) } }\n");
    wrong(&app, &["build"], &["C ABI mismatch", "argument count mismatch"]);

    // Wrong struct layout (a is i64 instead of i32)
    write(&app, "src/main.pa", "@c\ntype Pair { a: i64, b: i64 }\nextern \"C\" fn take_pair(p: Pair) -> i64\nfn main() { let _ = unsafe { take_pair(Pair(a: 1, b: 2)) } }\n");
    wrong(&app, &["build"], &["C ABI mismatch", "take_pair"]);
}

#[test]
fn pado_bind_generates_and_runs_bindings() {
    let tmp = folder("bind");
    let app = tmp.join("app");
    write(&app, "pado.toml", "[package]\nname = \"app\"\n\n[c]\nsources = [\"c/demo.c\"]\ninclude = [\"c\"]\n");
    write(&app, "c/extra.h", r#"
#define EXTRA_NUM 99
typedef struct demo_lower demo_lower;
"#);
    write(&app, "c/demo.h", r#"
#include <stdint.h>
#include <stdarg.h>
#include "extra.h"

#define DEMO_MAGIC 42
#define DEMO_COMBO (DEMO_MAGIC | (1 << 8))
#define DEMO_MASK 0xFFFFFFFFu
#define DEMO_PI 1.5
#define DEMO_TAG "hel" "lo"
#define ADD_ONE(x) ((x) + 1)
#define BAD_PTR ((void*)-1)
#define NOT_A_VAL struct DemoPoint

/// Opaque handle.
typedef struct DemoCtx DemoCtx;

/// A point in 2D.
struct DemoPoint {
    int32_t x;
    long y;
};

struct WithAnon {
    int32_t tag;
    struct { int32_t a; int32_t b; } inner;
};

struct type { int32_t v; int32_t mod; };
int32_t fn(int32_t mod);
static inline int32_t helper_inline(int32_t x) { return x + 1; }

struct __attribute__((packed)) DemoPacked {
    uint8_t tag;
    int32_t val;
};

struct __attribute__((aligned(32))) DemoAligned {
    int64_t x;
};

struct DemoFlex {
    int32_t len;
    char data[];
};

union DemoVal {
    int32_t i;
    double f;
};

struct DemoBits {
    unsigned a : 3;
    unsigned b : 5;
};

void demo_use_bits(struct DemoBits *b);

enum DemoCode {
    DEMO_NEG = -1,
    DEMO_OK = 0,
    DEMO_ERR = 1,
    cJSON_True = 2,
    ZSTD_lazy = 5,
    PIXELFORMAT_4x4_RGBA = 17,
};

extern int32_t demo_global;

/// Creates a point sum.
int64_t demo_sum(struct DemoPoint p);
/// Nullable pointer return.
const char *demo_maybe(int32_t flag);
/// Nonnull pointer return.
__attribute__((returns_nonnull)) const char *demo_always(void);
/// Uses va_list (untranslatable).
int32_t demo_vfmt(const char *fmt, va_list ap);
"#);
    write(&app, "c/demo.c", r#"
#include "demo.h"
int32_t demo_global = 7;
int32_t fn(int32_t mod) { return mod * 2; }
void demo_use_bits(struct DemoBits *b) { (void)b; }
int64_t demo_sum(struct DemoPoint p) { return (int64_t)p.x + (int64_t)p.y; }
const char *demo_maybe(int32_t flag) { return flag ? "yes" : 0; }
const char *demo_always(void) { return "ok"; }
int32_t demo_vfmt(const char *fmt, va_list ap) { (void)fmt; (void)ap; return 0; }
"#);

    let (ok, stderr) = pado(&app, &["bind", "c/demo.h", "-o", "src/demo.pa", "-I", "c", "-DEXTRA=1"]);
    assert!(ok, "pado bind failed: {stderr}");
    // Untranslatable / demoted items must be reported on stderr.
    assert!(stderr.contains("ADD_ONE"), "expected ADD_ONE in stderr: {stderr}");
    assert!(stderr.contains("NOT_A_VAL"), "expected NOT_A_VAL in stderr: {stderr}");
    assert!(stderr.contains("DemoBits"), "expected DemoBits in stderr: {stderr}");
    assert!(stderr.contains("DemoPacked"), "expected DemoPacked in stderr: {stderr}");
    assert!(stderr.contains("DemoFlex"), "expected DemoFlex in stderr: {stderr}");
    assert!(stderr.contains("demo_vfmt"), "expected demo_vfmt in stderr: {stderr}");
    assert!(stderr.contains("helper_inline"), "expected static inline helper_inline in stderr: {stderr}");

    let out = std::fs::read_to_string(app.join("src/demo.pa")).unwrap();
    assert!(out.contains("use std.ffi.CLong"), "expected CLong import:\n{out}");
    assert!(out.contains("@c\npub comptime let DEMO_MAGIC: i32 = 42"), "missing DEMO_MAGIC:\n{out}");
    assert!(out.contains("@c\npub comptime let DEMO_COMBO: i32 = 298"), "missing DEMO_COMBO:\n{out}");
    assert!(out.contains("@c\npub comptime let DEMO_MASK: u32 = 4294967295"), "missing DEMO_MASK:\n{out}");
    assert!(out.contains("@c\npub comptime let DEMO_PI: f64 = 1.5"), "missing DEMO_PI:\n{out}");
    assert!(out.contains("@c\npub comptime let DEMO_TAG: Str = \"hello\""), "missing DEMO_TAG:\n{out}");
    assert!(out.contains("@c\npub comptime let EXTRA_NUM: i32 = 99"), "missing local header EXTRA_NUM:\n{out}");
    assert!(out.contains("@c\npub comptime let cJSON_True:"), "missing mixed-case cJSON_True:\n{out}");
    assert!(out.contains("@c\npub comptime let ZSTD_lazy:"), "missing mixed-case ZSTD_lazy:\n{out}");
    assert!(out.contains("@c\npub comptime let PIXELFORMAT_4x4_RGBA:"), "missing PIXELFORMAT_4x4_RGBA:\n{out}");
    assert!(out.contains("pub fn bad_ptr() -> Option[*u8]"), "missing pointer-cast macro bad_ptr:\n{out}");
    assert!(out.contains("pub type WithAnon__anon_1"), "missing generated anon struct:\n{out}");
    assert!(out.contains("pub type WithAnon"), "missing WithAnon:\n{out}");
    assert!(out.contains("pub type type_"), "missing renamed keyword struct type_:\n{out}");
    assert!(out.contains("pub mod_: i32"), "missing escaped `mod` field:\n{out}");
    assert!(out.contains("@align(32)\npub type DemoAligned"), "missing aligned struct DemoAligned:\n{out}");
    assert!(out.contains("@name(\"fn\")\npub extern \"C\" fn fn_(mod_: i32) -> i32"), "missing @name(\"fn\") fn_:\n{out}");
    assert!(out.contains("pub extern \"C\" fn demo_use_bits(b: *DemoBits)"), "expected typed *DemoBits:\n{out}");
    assert!(out.contains("pub comptime let DEMO_NEG: i32 = -1"), "missing negative enum DEMO_NEG:\n{out}");
    assert!(out.contains("pub comptime let DEMO_OK: "), "missing DEMO_OK:\n{out}");
    assert!(out.contains("pub type DemoCtx"), "missing opaque DemoCtx:\n{out}");
    assert!(out.contains("pub type DemoPoint"), "missing DemoPoint:\n{out}");
    assert!(out.contains("@union\npub type DemoVal"), "missing DemoVal:\n{out}");
    assert!(out.contains("pub extern \"C\" fn demo_maybe(flag: i32) -> Option[*u8]"), "expected Option[*u8] return:\n{out}");
    assert!(out.contains("pub extern \"C\" fn demo_always() -> *u8"), "expected nonnull *u8 return:\n{out}");
    assert!(out.contains("pub extern \"C\" let demo_global: i32"), "missing demo_global:\n{out}");
    // System header declarations (like printf) must NOT be emitted.
    assert!(!out.contains("printf"), "system header leaked into bindings:\n{out}");
    // Untranslatable items must also be listed in comments.
    assert!(out.contains("// Untranslated items"), "missing untranslated comment:\n{out}");

    // Now build and run a Pado program using the generated bindings, including `Ptr[demo_lower].null()` and `@name("fn")`!
    write(&app, "src/main.pa", &format!(r#"
use demo
use demo.demo_lower
use std.ffi.CLong
use std.ffi.cstr_to_string

fn main() {{
{PRINT}    let p = demo.DemoPoint(x: 10, y: CLong.from_i64(32))
    let s = unsafe {{ demo.demo_sum(p) }}
    let g = unsafe {{ demo.demo_global }}
    let n = unsafe {{ demo.demo_maybe(0) }}
    let y = unsafe {{ demo.demo_maybe(1) }}
    let a = unsafe {{ cstr_to_string(demo.demo_always()) }}
    let ys = match y {{ Some(ptr) => unsafe {{ cstr_to_string(ptr) }}, None => "none".to_string() }}
    let lp: *demo_lower = unsafe {{ Ptr[demo_lower].null() }}
    assert(lp.is_null())
    assert(demo.bad_ptr().is_some())
    let kw_res = unsafe {{ demo.fn_(21) }}
    assert(kw_res == 42)
    assert(demo.cJSON_True == 2 && demo.ZSTD_lazy == 5 && demo.PIXELFORMAT_4x4_RGBA == 17)
    io.println(f"{{demo.DEMO_MAGIC}} {{demo.DEMO_COMBO}} {{demo.DEMO_TAG}} {{demo.DEMO_OK}} {{s}} {{g}} {{n.is_none()}} {{ys}} {{a}}")
}}
"#));
    assert_eq!(right(&app, &["run"]), "42 298 hello 0 42 7 true yes ok\n");
}
