//! User code reaches std types only through their public functions and methods.

use std::process::Command;

fn check(src: &str) -> Result<(), (&'static str, String)> {
    let ast = ks_syntax::parse(src).map_err(|e| (e.code, e.message))?;
    ks_sema::check_module(&ast).map(|_| ()).map_err(|e| (e.code, e.message))
}

#[test]
fn std_internals_are_private() {
    let cases = [
        // Building a std value from parts.
        ("E0021", "let x = List[i64](ptr: Ptr[i64].from_addr(8usize), len: 5usize, cap: 5usize)"),
        ("E0021", "let x: List[i64] = List(ptr: Ptr[i64].null(), len: 5usize, cap: 5usize)"),
        ("E0021", "let g = MutexGuard[i64](lock: Ptr[u32].null(), data: Ptr[i64].null())"),
        ("E0021", "let h = Handle[i64](idx: 3u32, gen: 1u32)"),
        ("E0021", "let r = RegionId[i64](addr: 8usize)"),
        // Reading and writing fields.
        ("E0021", "let x = List[i64].new()\nlet p = x.ptr"),
        ("E0021", "let x = List[i64].new()\nlet n = f\"{x.len}\".to_string()"),
        ("E0021", "let x = List[i64].new()\nlet f = fn() -> usize { x.len }\nlet n = f()"),
        ("E0021", "var x = List[i64].new()\nx.len = 9usize"),
        ("E0021", "var x = List[i64].new()\nbump(&x.len)"),
        ("E0021", "var x = List[i64].new()\nx.evil()"),
        ("E0021", "let s = String.new()\nlet b = s.buf.len()"),
        ("E0021", "let m = Mutex[i64].new(1)\nlet g = m.lock()\nlet d = g.data"),
        ("E0021", "var p = Pool[i64].new()\nlet h = p.insert(1)\nlet i = h.idx"),
        ("E0021", "let w = W(xs: List[i64].new())\nlet n = w.xs.len"),
        // Private methods, functions and types.
        ("E0021", "var x = List[i64].new()\nx.grow()"),
        ("E0021", "region r { let p = r.bump_alloc(8usize, 8usize) }"),
        ("E0021", "let r = Region.__new()"),
        ("E0021", "var p = Pool[i64].new()\nlet h = p.insert(1)\nlet a = p.__slot_addr(h)"),
        ("E0021", "var r = Rc[i64].new(1)\nr.__make_unique()"),
        ("E0004", "__sort_swap[i64](8usize, 0usize, 1usize)"),
        ("E0004", "__soa_reverse_col[i64](8usize, 4usize)"),
        ("E0005", "let x: Option[PoolMeta] = None"),
        // Methods of private traits.
        ("E0004", "let n = 7.bits()"),
        ("E0004", "let n = 7u8.bits()"),
        ("E0004", "let t = \"a\".text()"),
        ("E0004", "let t = String.new().text()"),
    ];
    for (code, body) in cases {
        let src = format!(
            "use std.mem.Handle\nuse std.mem.Pool\nuse std.mem.Region\nuse std.mem.RegionId\nuse std.rc.Rc\nuse std.sync.Mutex\nuse std.sync.MutexGuard\ntype W {{ xs: List[i64] }}\nfn bump(inout n: usize) {{ n += 1usize }}\nfn main() {{\n{body}\n}}\n\
             impl[T] List[T] {{ fn evil(inout self) {{ self.len = 9usize }} }}\n"
        );
        match check(&src) {
            Ok(()) => panic!("accepted:\n{src}"),
            Err((got, msg)) => assert_eq!(got, code, "{msg}\n{src}"),
        }
    }
}

const PROGRAM: &str = r#"
// Names of private std items stay free for user code.
type RegionChunk { ptr: i64 }
impl[T] List[T] {
    fn grow(self) -> usize { self.len() + 100usize }
}
fn __sort_swap(x: i64) -> i64 { x + 1 }

// So do the methods of private traits, which std calls also for a program.
trait Bits { fn bits(self) -> i64 }
impl Bits for i64 { fn bits(self) -> i64 { self + 1 } }

fn main() {
    assert(7.bits() == 8)
    var by_key = Map[TrustedKey[i64], i64].new()
    let _ = by_key.insert(TrustedKey[i64].new(7), 3)
    assert(by_key.get(TrustedKey[i64].new(7)).unwrap() == 3)
    var parts = List[String].new()
    parts.push("a".to_string())
    parts.push("b".to_string())
    assert(parts.joined("-").as_str() == "a-b")

    var xs = List[i64].new()
    for i in 0..100 { xs.push(100 - i) }
    xs.sort()
    assert(xs.grow() == 200usize && xs[checked 0usize] == 1)
    let c = RegionChunk(ptr: 3)
    assert(c.ptr == 3 && __sort_swap(1) == 2)

    var s = Set[String].new()
    let _ = s.insert("ab".to_string())
    let _ = s.insert("cde".to_string())
    var n = 0usize
    for x in s.into_iter() { n += x.byte_len() }
    assert(n == 5usize)
    var sum = 0usize
    for b in "abc".to_string().into_iter() { sum += b.to_usize() }
    assert(sum == 294usize)

    let allocs = alloc_count()
    let frees = dealloc_count()
    {
        var t = Set[String].new()
        let _ = t.insert("one string that is on the heap".to_string())
        let _ = t.insert("another string that is on the heap".to_string())
        var it = t.into_iter()
        let first = it.next()
        assert(first.is_some())
        let bytes = "text".to_string().into_iter()
    }
    assert(alloc_count() - allocs == dealloc_count() - frees)
    BlockingIo.new().println("ok")
}
"#;

#[test]
fn private_names_stay_free_and_into_iter_works() {
    let dir = std::env::temp_dir().join(format!("ks_std_privacy_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("p.ks");
    let exe = dir.join("p.exe");
    std::fs::write(&src, PROGRAM).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["build".as_ref(), src.as_os_str(), "-o".as_ref(), exe.as_os_str()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run = Command::new(&exe).output().unwrap();
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "ok");
    let _ = std::fs::remove_dir_all(&dir);
}
