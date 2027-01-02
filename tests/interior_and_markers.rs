//! `UnsafeCell`, `Sendable`, `Sync` and `unsafe impl`: user-written locks and cells.

use std::process::Command;

#[path = "support/check.rs"]
mod support;

fn check(src: &str) -> Result<(), (String, String)> {
    support::check(src).map_err(|e| (e.code, e.message))
}

fn rejects(src: &str, code: &str, text: &str) {
    match check(src) {
        Ok(_) => panic!("accepted:\n{src}"),
        Err(e) => assert!(e.0 == code && e.1.contains(text), "{e:?}, expected {code} {text}\n{src}"),
    }
}

fn accepts(src: &str) {
    if let Err(e) = check(src) {
        panic!("{e:?}\n{src}");
    }
}

const CELL: &str = r#"
use std.cell.UnsafeCell
type Cell { v: UnsafeCell[i64] }
impl Cell {
    fn new(x: i64) -> Cell { Cell(v: UnsafeCell[i64].new(x)) }
    fn get(self) -> i64 { unsafe { self.v.get().read() } }
    fn set(self, x: i64) { unsafe { self.v.get().write(x) } }
}
"#;

const NEED: &str = r#"
use std.mem.Pool
use std.mem.RegionId
use std.rc.Rc
use std.sync.Arc
use std.sync.AtomicBool
use std.sync.Condvar
use std.sync.Mutex
use std.sync.RwLock
fn send[T: Sendable](move x: T) {}
fn share[T: Sync](x: T) {}
"#;

#[test]
fn user_written_lock_and_cell_work() {
    let dir = std::env::temp_dir().join(format!("pado_interior_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("lock.pa");
    let exe = dir.join("lock.exe");
    std::fs::write(&src, LOCK).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["build".as_ref(), src.as_os_str(), "-o".as_ref(), exe.as_os_str()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "ok");
    let _ = std::fs::remove_dir_all(&dir);
}

const LOCK: &str = r#"
use std.cell.UnsafeCell
use std.sync.AtomicBool
use std.sync.Ordering
use std.thread.ThreadScope
use std.thread.thread_scope
type SpinLock[T] {
    held: AtomicBool,
    data: UnsafeCell[T],
}

unsafe impl[T: Sendable] Sync for SpinLock[T] {}

impl[T] SpinLock[T] {
    pub fn new(move val: T) -> SpinLock[T] {
        SpinLock[T](held: AtomicBool.new(false), data: UnsafeCell[T].new(move val))
    }

    pub fn update(self, f: fn(T) -> T) {
        while self.held.swap(true, Ordering.Acquire) {}
        unsafe {
            let p = self.data.get()
            p.write(f(p.read()))
        }
        self.held.store(false, Ordering.Release)
    }

    pub fn into_inner(move self) -> T {
        self.data.into_inner()
    }
}

type Cell {
    v: UnsafeCell[i64],
}

impl Cell {
    fn get(self) -> i64 { unsafe { self.v.get().read() } }
    fn set(self, x: i64) { unsafe { self.v.get().write(x) } }
}

fn bump_twice(c: Cell) -> i64 {
    let before = c.get()
    c.set(before + 1)
    let mid = c.get()
    c.set(mid + 1)
    before * 100 + c.get()
}

fn need[T: Sendable](move x: T) -> T { x }
fn need_both[T: Sendable + Sync](x: T) -> i64 { 1 }

fn main() {
    let c = Cell(v: UnsafeCell[i64].new(5))
    assert(bump_twice(c) == 507)
    assert(c.get() == 7)
    let c2 = need[Cell](move c)
    assert(c2.get() == 7)
    c2.set(9)
    assert(c2.v.into_inner() == 9)
    let l = SpinLock[i64].new(0)
    assert(need_both(l) == 1)
    thread_scope(fn(s: ThreadScope) {
        for _ in 0..4 {
            s.spawn(fn() {
                for _ in 0..20000 {
                    l.update(fn(x) => x + 1)
                }
            })
        }
    })
    l.update(fn(x) {
        assert(x == 80000)
        x
    })
    BlockingIo.new().println("ok")
}
"#;

#[test]
fn a_type_with_a_raw_pointer_needs_an_unsafe_impl() {
    let shared = |extra: &str| {
        format!(
            r#"
use std.thread.thread_spawn
type Shared[T] {{ ptr: *T }}
{extra}
impl[T] Shared[T] {{ fn is_null(self) -> bool {{ self.ptr.is_null() }} }}
fn main() {{
    let s = Shared[i64](ptr: Ptr[i64].null())
    let h = thread_spawn(fn[move s]() -> bool {{ s.is_null() }})
    assert(h.join())
}}
"#
        )
    };
    rejects(&shared(""), "E0033", "not `Sendable`");
    rejects(&shared("unsafe impl[T: Sync] Sync for Shared[T] {}"), "E0033", "not `Sendable`");
    accepts(&shared("unsafe impl[T: Sendable] Sendable for Shared[T] {}"));
}

#[test]
fn markers_follow_from_the_fields() {
    // (type of the value, value, Sendable, Sync)
    let types = [
        ("Cell.new(1)", true, false),
        ("(1, Cell.new(1))", true, false),
        ("Some(Cell.new(1))", true, false),
        ("Box.new(Cell.new(1))", true, false),
        ("Mutex.new(Cell.new(1))", true, true),
        ("RwLock.new(Cell.new(1))", true, false),
        ("RwLock.new(1)", true, true),
        ("Arc.new(1)", true, true),
        ("Arc.new(Cell.new(1))", false, false),
        ("Arc.new(Mutex.new(Cell.new(1)))", true, true),
        ("Rc.new(1)", false, false),
        ("Box.new(Rc.new(1))", false, false),
        ("AtomicBool.new(true)", true, true),
        ("Condvar.new()", true, true),
        ("List[String].new()", true, true),
        ("Map[String, i64].new()", true, true),
        ("Map[i64, i64].new().into_iter()", true, true),
        ("List[i64].new().into_iter()", true, true),
        ("List[Rc[i64]].new().into_iter()", false, false),
        ("Pool[String].new()", true, true),
        ("String.new()", true, true),
        ("Ptr[u8].null()", false, false),
        ("RegionId[i64].invalid()", false, false),
    ];
    for (value, sendable, sync) in types {
        for (call, trait_name, ok) in [("send(move x)", "Sendable", sendable), ("share(x)", "Sync", sync)] {
            let src = format!("{CELL}{NEED}fn main() {{\n    let x = {value}\n    {call}\n}}");
            if ok {
                accepts(&src);
            } else {
                rejects(&src, "E0033", &format!("not `{trait_name}`"));
            }
        }
    }
}

#[test]
fn a_cell_cannot_be_shared_copied_or_read_without_unsafe() {
    let main = |body: &str| format!("{CELL}use std.thread.ThreadScope\nuse std.thread.thread_scope\nfn main() {{\n    var c = Cell.new(1)\n{body}\n}}");
    rejects(
        &main("    thread_scope(fn(s: ThreadScope) {\n        s.spawn(fn() { c.set(2) })\n    })"),
        "E0033",
        "not `Sync`",
    );
    rejects(&main("    let d = c\n    d.set(2)\n    assert(c.get() == 1)"), "E0011", "moved");
    rejects(&main("    let x = c.v.value"), "E0031", "field `value` of `UnsafeCell`");
    rejects(&main("    c.v.value = 3"), "E0031", "field `value` of `UnsafeCell`");
    rejects(&main("    let x = c.v.get().read()"), "E0031", "`.read()`");
    accepts(&main("    let d = c\n    d.set(2)"));
}

/// The bounds of an `unsafe impl` hold for the arguments, also in types that contain themselves.
#[test]
fn bounds_of_unsafe_impls_are_checked() {
    let node = |field: &str| {
        format!("use std.sync.Arc\nuse std.sync.Mutex\ntype Node {{ next: Option[Arc[Mutex[Node]]]{field} }}\nfn main() {{ let n = Node(next: None) }}")
    };
    accepts(&node(""));
    rejects(&node(", p: *u8"), "E0033", "not `Sendable`");
    let lock = "use std.cell.UnsafeCell\ntype L[T] { v: UnsafeCell[T] }\nunsafe impl[T: Sendable] Sync for L[T] {}\n";
    let main = |v: &str| format!("{lock}{NEED}fn main() {{\n    let l = L(v: UnsafeCell.new({v}))\n    share(l)\n}}");
    accepts(&main("1"));
    rejects(&main("Rc.new(1)"), "E0033", "not `Sync`");
}

#[test]
fn unsafe_impl_is_only_for_whole_types_and_marker_traits() {
    let t = "use std.rc.Rc\ntype P[T] { p: *T }\ntype Q[A, B] { a: *A, b: *B }\ntype R { p: *u8 }\nfn main() {}\n";
    let bad = [
        ("impl Sendable for R {}", "E0031", "cannot check `impl Sendable for R`"),
        ("unsafe impl Show for R {\n    fn to_string(self) -> String { String.new() }\n}", "E0016", "only for `Sendable` and `Sync`"),
        ("unsafe impl R {}", "E0016", "only for `Sendable` and `Sync`"),
        ("unsafe impl Sendable for P[i64] {}", "E0016", "type parameters of `P`"),
        ("unsafe impl Sendable for P {}", "E0016", "type parameters of `P`"),
        ("unsafe impl[A, B: Sendable] Sendable for Q[B, A] {}", "E0016", "type parameters of `Q`"),
        ("unsafe impl[T] Sync for Rc[T] {}", "E0018", "orphan rule"),
        ("unsafe impl Sync for R {}\nunsafe impl Sync for R {}", "E0017", "conflicting"),
        ("unsafe impl Sync for R {\n    fn f(self) {}\n}", "E0016", "not a member of trait"),
    ];
    for (item, code, text) in bad {
        rejects(&format!("{t}{item}\n"), code, text);
    }
    accepts(&format!("{t}unsafe impl[A: Sendable, B: Sendable] Sendable for Q[A, B] {{}}\nunsafe impl Sync for R {{}}\n"));
}

/// Only a type with an `UnsafeCell` inside loses `noalias`, and one that points at such a type.
#[test]
fn interior_mutability_follows_from_the_fields() {
    let is_noalias = |field: &str, value: &str| {
        let src = format!(
            r#"
use std.cell.UnsafeCell
use std.sync.Arc
use std.sync.AtomicI64
type Inner {{ x: {field}, y: i64 }}
type V {{ a: i64, b: Array[i64, 8], i: Inner }}
@cold fn bump(n: i64, d: V) -> i64 {{
    var sum = 0
    for i in 0usize..8usize {{ if d.b[i] > n {{ sum += d.b[i] * d.a }} }}
    sum + d.i.y
}}
fn main() {{
    let io = BlockingIo.new()
    let k = io.args().len().wrapping_to_i64()
    let d = V(a: 1, b: [k, 1, 2, 3, 4, 5, 6, k], i: Inner(x: {value}, y: 2))
    io.println(f"{{bump(d.a, d)}}")
}}
"#
        );
        let dir = std::env::temp_dir().join(format!("pado_interior_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("t.pa"), &src).unwrap();
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "--emit-llvm"]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let ir = std::fs::read_to_string(dir.join("t.ll")).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        ir.lines().find(|l| l.starts_with("define ") && l.contains("@bump(")).expect("bump is compiled").contains("noalias")
    };
    assert!(is_noalias("i64", "1"));
    assert!(!is_noalias("UnsafeCell[i64]", "UnsafeCell[i64].new(1)"));
    assert!(!is_noalias("AtomicI64", "AtomicI64.new(1)"));
    assert!(!is_noalias("Arc[AtomicI64]", "Arc.new(AtomicI64.new(1))"));
}

/// Whether a type that contains itself through a lock is `Sendable` is known when all of it is there.
#[test]
fn types_that_contain_themselves_through_a_lock() {
    let t = "use std.rc.Rc\nuse std.sync.Mutex\n";
    accepts(&format!("{t}type N[T] {{ a: List[Mutex[N[T]]], v: T }}\nfn main() {{ let n = N[i64](a: List.new(), v: 1) }}\n"));
    rejects(&format!("{t}type N[T] {{ a: List[Mutex[N[T]]], v: T }}\nfn main() {{ let n = N[Rc[i64]](a: List.new(), v: Rc.new(1)) }}\n"), "E0033", "`N[Rc[i64]]` is not `Sendable`");
    rejects(&format!("{t}type N {{ a: List[Mutex[P]] }}\ntype P {{ n: List[N], r: Rc[i64] }}\nfn main() {{}}\n"), "E0033", "`P` is not `Sendable`");
}

#[test]
fn built_in_type_names_cannot_be_declared() {
    let names = ["Slice", "SliceMut", "Array", "Simd", "Mask", "Ptr", "Str", "i64", "bool", "char"];
    for name in names {
        for item in [
            format!("type {name} {{ a: i64 }}"),
            format!("type {name}[T] {{ a: T }}"),
            format!("enum {name} {{ A, B }}"),
            format!("trait {name} {{}}"),
            format!("fn {name}() {{}}"),
            format!("comptime let {name} = 3"),
            format!("type P[{name}] {{ a: {name} }}"),
            format!("fn f[{name}](x: {name}) {{}}"),
            format!("trait T {{\n    type {name}\n}}"),
        ] {
            rejects(&format!("{item}\nfn main() {{}}"), "E0007", &format!("built-in type `{name}`"));
        }
    }
    // Names of std types that are not built in stay free.
    accepts("type List { a: i64 }\ntype UnsafeCell { a: i64 }\ntrait Sendable {}\nimpl Sendable for List {}\nfn main() {}");
}
