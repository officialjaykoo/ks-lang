//! `Table[I, T]` and `@derive(Id)`: the same as a `List`, but only its own type of id is an index.

use std::process::Command;

#[path = "support/check.rs"]
mod support;
use support::{check, check_with_proofs};

const HEAD: &str = "use std.collections.Id
use std.collections.Table
@derive(Copy, Eq, Debug, Id)
type RowId { n: u32 }
@derive(Copy, Eq, Id)
type NodeId { n: usize }
";

/// Builds and runs a program: whether it ended well, and all that it wrote.
fn run(tag: &str, src: &str) -> (bool, String) {
    let path = std::env::temp_dir().join(format!("ks_tables_{tag}_{}.ks", std::process::id()));
    std::fs::write(&path, format!("{HEAD}{src}")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc")).arg("run").arg(&path).output().unwrap();
    let _ = std::fs::remove_file(&path);
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text.replace("\r\n", "\n"))
}

fn is_wrong(src: &str, code: &str, message: &str) {
    let e = check_with_proofs(&format!("{HEAD}{src}")).expect_err(src);
    assert!(e.code == code && e.message.contains(message), "{src}\n{e:?}");
}

#[test]
fn elements_are_read_written_and_lent_by_id() {
    let (ok, text) = run("all", r##"
@derive(Copy, Eq, Id)
type Byte { n: u8 }
@derive(Clone, Debug)
type Row { name: String, owner: RowId }
comptime let NO_ROW: RowId = RowId(n: 0xFFFF_FFFF)
@soa
@derive(Copy)
type P { x: f32, y: f32 }
type Tree { rows: Table[RowId, Row], names: Table[NodeId, String] }
impl Tree {
    fn owner(self, id: RowId) -> RowId { self.rows[checked id].owner }
    fn row(self, id: RowId) -> let Row { self.rows[checked id] }
}
extern "C" fn putchar(c: i32) -> i32
type Loud { n: i32 }
impl Drop for Loud { fn drop(inout self) { unsafe { let _ = putchar(self.n) } } }
fn grow(inout s: String) { s.push('!') }
fn sum[I: Id + Copy](t: Table[I, i64], from: I, to: I) -> i64 {
    var n = t[checked from..to].iter().sum()
    for id in t.ids() { n += t[checked id] * id.index().wrapping_to_i64() }
    n
}
fn main() {
    let io = BlockingIo.new()
    var tree = Tree(rows: Table.new(), names: Table.with_capacity(4))
    let a = tree.rows.push(Row(name: "a".to_string(), owner: NO_ROW))
    let b = tree.rows.push(Row(name: "b".to_string(), owner: a))
    tree.rows[checked a].owner = b
    tree.rows[checked b] = Row(name: "c".to_string(), owner: a)
    grow(&tree.rows[checked b].name)
    tree.rows[checked b].name.push('?')
    let n = tree.names.push("x".to_string())
    io.println(f"{tree.owner(a).n} {tree.row(b).name} {tree.names[checked n]} {tree.rows.len()}")
    for id in tree.rows.ids() { if tree.owner(id) != NO_ROW { tree.rows[checked id].name.push('.') } }
    io.println(f"{tree.rows:?}".to_string().as_str())
    var t: Table[RowId, i64] = Table.new()
    for i in 0..5 { let _ = t.push(i * 10) }
    io.println(f"{sum(t, RowId(n: 1), RowId(n: 3))} {t[checked RowId(n: 1)..].len()} {t[checked ..RowId(n: 2)].len()} {t.get(RowId(n: 4)).unwrap()} {t.get(NONE_THERE).is_none()}")
    let c = t.clone()
    t.truncate(1)
    io.println(f"{c.len()} {t.len()} {c.as_slice()[checked 4]} {t.is_empty()}")
    var ps: Table[RowId, P] = Table.new()
    let p = ps.push(P(x: 1.0, y: 2.0))
    ps[checked p].y += 3.0
    io.println(f"{ps[checked p].y}")
    var small: Table[Byte, u8] = Table.new()
    for _ in 0..255 { let _ = small.push(1) }
    io.println(f"{small.len()}")
    let made: Table[Byte, u8] = Table.from_list(List[u8].filled(255, 7))
    io.println(f"{made.len()} {made[checked Byte(n: 254)]}")
    var loud: Table[RowId, Loud] = Table.new()
    let first = loud.push(Loud(n: 65))
    let _ = loud.push(Loud(n: 66))
    loud[checked first] = Loud(n: 67)
}
comptime let NONE_THERE: RowId = RowId(n: 9)
"##);
    let expected = "1 c!? x 2\n[Row { name: \"a.\", owner: RowId { n: 1 } }, Row { name: \"c!?.\", owner: RowId { n: 0 } }]\n330 4 2 40 true\n5 1 40 false\n5\n255\n255 7\nACB";
    assert!(ok && text == expected, "{text}");
}

#[test]
fn a_stop_names_the_line_of_the_caller() {
    let (ok, text) = run("stop", "fn main() {\n    let io = BlockingIo.new()\n    var t: Table[RowId, i64] = Table.new()\n    let _ = t.push(1)\n    io.println(f\"{t[checked RowId(n: 7)]}\")\n}\n");
    assert!(!ok && text.contains(".ks:11:") && text.contains("index 7 is out of bounds: the length is 1"), "{text}");
    let (ok, text) = run("full", "@derive(Id) type Byte { n: u8 }\nfn main() {\n    var t: Table[Byte, u8] = Table.new()\n    for _ in 0..256 { let _ = t.push(1) }\n}\n");
    assert!(!ok && text.contains("a `Table` has no id left"), "{text}");
    let (ok, text) = run("full_list", "@derive(Id) type Byte { n: u8 }\nfn main() {\n    let t: Table[Byte, u8] = Table.from_list(List[u8].filled(256, 1))\n    assert(t.len() == 256)\n}\n");
    assert!(!ok && text.contains("a `Table` has no id left"), "{text}");
}

#[test]
fn only_its_own_id_is_an_index() {
    is_wrong("fn f(t: Table[RowId, i64], i: NodeId) -> i64 { t[checked i] }", "E0006", "index type mismatch: expected `RowId`, found `NodeId`");
    is_wrong("fn f(t: Table[RowId, i64], i: usize) -> i64 { t[checked i] }", "E0006", "index type mismatch: expected `RowId`, found `usize`");
    is_wrong("fn f(t: Table[RowId, i64]) -> i64 { t[0] }", "E0006", "index type mismatch: expected `RowId`, found `i64`");
    is_wrong("fn f(inout t: Table[RowId, i64], i: NodeId) { t[checked i] = 1 }", "E0006", "index type mismatch: expected `RowId`, found `NodeId`");
    is_wrong("fn f(t: Table[RowId, i64], i: NodeId) -> usize { t[checked i..].len() }", "E0006", "slice start type mismatch: expected `RowId`, found `NodeId`");
    is_wrong("fn f(t: Table[RowId, i64], i: NodeId) -> usize { t[checked ..i].len() }", "E0006", "slice end type mismatch: expected `RowId`, found `NodeId`");
    is_wrong("fn f(t: List[i64], i: RowId) -> i64 { t[checked i] }", "E0006", "array index must be `usize`, found `RowId`");
    is_wrong("fn f[I: Id, J: Id](t: Table[I, i64], j: J) -> i64 { t[checked j] }", "E0006", "index type mismatch: expected `I`, found `J`");
    is_wrong("type D { n: u32 }\nfn f(t: Table[D, i64]) {}", "E0015", "type `D` does not implement trait `Id`");
    is_wrong("fn f(t: Table[RowId, String], i: RowId) -> String { t[checked i] }", "E0011", "cannot move an element out by index");
    is_wrong("fn f(t: Table[RowId, i64], i: RowId) { t[checked i] = 1 }", "E0008", "cannot mutate immutable binding `t`");
}

#[test]
fn its_accesses_have_the_proofs_of_a_list() {
    is_wrong("fn f(t: Table[RowId, i64], i: RowId) -> i64 { t[i] }", "E0046", "cannot prove `i.n < t.len()`");
    is_wrong("fn f(t: Table[RowId, i64]) -> i64 {\n    var s = 0\n    for id in t.ids() { s += t[id] }\n    s\n}", "E0046", "cannot prove `id.n < t.len()`");
    let right = "fn f(t: Table[NodeId, i64], i: NodeId) -> i64 { if i.n < t.len() { t[i] } else { 0 } }
fn g(t: Table[NodeId, i64]) -> i64 {
    var s = 0
    for n in 0..t.len() { s += t[NodeId(n: n)] }
    s
}
fn h(t: Table[NodeId, i64]) -> i64 { if t.is_empty() { 0 } else { t[NodeId(n: 0)] } }";
    check_with_proofs(&format!("{HEAD}{right}")).unwrap();
}

#[test]
fn an_id_is_a_type_with_one_unsigned_number() {
    for of in ["type A { n: i32 }", "type A { n: u32, m: u32 }", "enum A { X, Y }", "type A { n: String }", "type A { n: u128 }", "type A {}"] {
        is_wrong(&format!("@derive(Id) {of}"), "E0028", "`A` cannot be an `Id`");
    }
    is_wrong("type D { n: u32 }\nimpl Id for D { fn index(self) -> usize { 0 } }", "E0016", "`Id` cannot be implemented");
    // The names stay free.
    check("type Id { n: i64 }\ntype Table { rows: List[i64] }\nfn f(t: Table, i: Id) -> i64 { t.rows[checked 0] + i.n }").unwrap();
}
