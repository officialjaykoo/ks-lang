use std::process::Command;

fn run_pado(name: &str, src: &str) -> String {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_reg_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args(["run", "--count-allocs", src_path.to_str().unwrap()])
        .output()
        .expect("run pado run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn expect_err(name: &str, src: &str, expected_code: &str) {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_reg_err_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    std::fs::write(&src_path, src).unwrap();

    let out = Command::new(pado)
        .args([
            "build",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build");
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success(),
        "{name}: expected compile error `{expected_code}`, but build succeeded"
    );
    assert!(
        stderr.contains(expected_code),
        "{name}: expected error code `{expected_code}`, got:\n{stderr}"
    );
}

fn emit_ir(name: &str, src: &str) -> String {
    let pado = env!("CARGO_BIN_EXE_pado");
    let dir = std::env::temp_dir().join(format!("pado_s2_reg_ir_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src_path = dir.join("main.pa");
    std::fs::write(&src_path, src).unwrap();

    let exe_path = dir.join(if cfg!(windows) { "main.exe" } else { "main" });
    let out = Command::new(pado)
        .args([
            "build",
            "--emit-llvm",
            src_path.to_str().unwrap(),
            "-o",
            exe_path.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build --emit-llvm");
    let ir_path = exe_path.with_extension("ll");
    let ir = if ir_path.exists() {
        std::fs::read_to_string(&ir_path).unwrap()
    } else {
        String::from_utf8(out.stdout.clone()).unwrap()
    };
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} emit-ir failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    ir
}

#[test]
fn region_bump_alloc_bulk_free_alignment_and_alloc_counts() {
    let out = run_pado(
        "region_bump",
        r#"
@align(32)
type AlignedVec {
    lanes: Array[f64, 4],
}

fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    let total = region r {
        var sum = 0i64
        for i in 0..1000 {
            var b = r.alloc(i * 2)
            b.with_mut(fn(inout x) { x = x + 1 })
            sum = sum + b.with_ref(fn(x) { x })
        }
        var sl = r.alloc_slice(512usize, 3i64)
        assert(sl.len() >= 512)
        sl[0] = 10
        sl[511] = 20
        var ssum = 0i64
        for i in 0usize..sl.len() {
            ssum = ssum + sl[i]
        }

        // Over-aligned allocation in region.
        var av = r.alloc(AlignedVec(lanes: [1.0, 2.0, 3.0, 4.0]))
        let addr = av.as_ptr().addr()
        assert(addr % 32usize == 0usize)
        let lane_sum = av.with_ref(fn(v) { v.lanes[0] + v.lanes[3] })
        assert(lane_sum == 5.0)

        // 1000 boxes + 512-elem slice + AlignedVec fit in O(log N) geometric chunks
        // (far fewer allocations than the 1513 individual objects; +1..2 for old_chunks List).
        assert(r.chunk_count() >= 1usize && r.chunk_count() <= 8usize)
        assert(alloc_count() - a0 <= r.chunk_count() + 2usize)

        sum + ssum
    }

    // Exiting the region bulk-freed every chunk allocated inside the region.
    assert(dealloc_count() - d0 == alloc_count() - a0)

    // Test multi-chunk growth (> 64 KB).
    let a1 = alloc_count()
    let d1 = dealloc_count()
    let big_sum = region r2 {
        let s1 = r2.alloc_slice(10000usize, 1i64) // 80 KB -> grows
        let s2 = r2.alloc_slice(10000usize, 2i64) // 80 KB -> grows again
        assert(r2.chunk_count() >= 2usize)
        s1[checked 0] + s2[checked 9999]
    }
    assert(big_sum == 3)
    assert(dealloc_count() - d1 == alloc_count() - a1)

    BlockingIo.new().println(f"{total}".to_string().as_str())
}
"#,
    );
    // sum(2*i + 1, i=0..999) = 1000^2 = 1_000_000
    // ssum = 10 + 20 + 510 * 3 = 1560
    assert_eq!(out.trim(), "1001560");
}

#[test]
fn region_escape_and_drop_rejections_e0035() {
    // 1. Returning RegionBox from region block tail.
    expect_err(
        "escape_box_tail",
        r#"
fn main() {
    let escaped = region r {
        r.alloc(42)
    }
    BlockingIo.new().println(f"{escaped.value()}".to_string().as_str())
}
"#,
        "E0035",
    );

    // 2. Returning SliceMut (or subslice) from region block tail.
    expect_err(
        "escape_slice_tail",
        r#"
fn main() {
    let escaped = region r {
        let s = r.alloc_slice(8usize, 1i64)
        s[1..4]
    }
    BlockingIo.new().println(f"{escaped.len()}".to_string().as_str())
}
"#,
        "E0035",
    );

    // 3. Assigning a region slice to an outer `var`.
    expect_err(
        "escape_outer_assign",
        r#"
fn main() {
    let base = [1i64, 2, 3]
    var outer = base[0..2]
    region r {
        let s = r.alloc_slice(4usize, 9i64)
        outer = s.as_slice()
    }
    BlockingIo.new().println(f"{outer[0]}".to_string().as_str())
}
"#,
        "E0035",
    );

    // 4. Assigning a raw pointer from a region to an outer `var`.
    expect_err(
        "escape_raw_ptr",
        r#"
fn main() {
    var x = 0i64
    var p = ptr_of(&x)
    region r {
        let b = r.alloc(42i64)
        p = b.as_ptr()
    }
    BlockingIo.new().println(f"{p.addr()}".to_string().as_str())
}
"#,
        "E0035",
    );

    // 5. Capturing a region slice in a thread_scope declared outside the region.
    expect_err(
        "escape_outer_scope",
        r#"
use std.thread.thread_scope
fn main() {
    thread_scope(fn(scope) {
        region r {
            let s = r.alloc_slice(16usize, 7i64)
            let ro = s.as_slice()
            scope.spawn(fn() {
                assert(ro[0] == 7)
            })
        }
    })
}
"#,
        "E0035",
    );

    // 6. Allocating a type with Drop (`String`) in a region is rejected with E0035.
    expect_err(
        "drop_in_region",
        r#"
fn main() {
    region r {
        let _ = r.alloc(String.from_str("hello"))
    }
}
"#,
        "E0035",
    );
}

#[test]
fn region_parallel_interaction_and_sendable_rules() {
    // Reading a region Slice[i64] inside nested `par for` and `thread_scope` succeeds!
    let out = run_pado(
        "region_par_ok",
        r#"
use std.sync.AtomicI64
use std.sync.Ordering
use std.thread.thread_scope
fn main() {
    let res = region r {
        var sl = r.alloc_slice(200usize, 0i64)
        assert(sl.len() >= 200)
        for i in 0usize..200usize {
            sl[i] = i.wrapping_to_i64() + 1
        }
        let ro = sl.as_slice()

        let par_sum = par for i in 0usize..ro.len() reduce(+: 0i64) {
            ro[i]
        }

        let scope_acc = AtomicI64.new(0)
        thread_scope(fn(scope) {
            scope.spawn(fn() {
                var s = 0i64
                for i in 0usize..100usize {
                    s = s + ro[checked i]
                }
                let _ = scope_acc.fetch_add(s, Ordering.Relaxed)
            })
            scope.spawn(fn() {
                var s = 0i64
                for i in 100usize..200usize {
                    s = s + ro[checked i]
                }
                let _ = scope_acc.fetch_add(s, Ordering.Relaxed)
            })
        })

        assert(par_sum == scope_acc.load(Ordering.SeqCst))
        par_sum
    }
    BlockingIo.new().println(f"{res}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "20100");

    // Sharing `Region` or `RegionBox` across `thread_scope` is rejected with E0033.
    expect_err(
        "region_not_sync_scope",
        r#"
use std.thread.thread_scope
fn main() {
    region r {
        let b = r.alloc(10i64)
        thread_scope(fn(scope) {
            scope.spawn(fn() {
                let _ = b.value()
            })
        })
    }
}
"#,
        "E0033",
    );

    // Sending `RegionBox` to `thread_spawn` is rejected (E0026/E0033).
    expect_err(
        "region_box_not_sendable",
        r#"
use std.thread.thread_spawn
fn main() {
    region r {
        let b = r.alloc(10i64)
        let h = thread_spawn(fn[move b]() -> i64 {
            b.value()
        })
        let _ = h.join()
    }
}
"#,
        "E00",
    );
}

#[test]
fn pool_reuse_stale_handles_drops_and_alloc_counts() {
    let out = run_pado(
        "pool_full",
        r#"
use std.mem.Handle
use std.mem.Pool
type DropCounter {
    id: i64,
    counter: *i64,
}

impl Drop for DropCounter {
    fn drop(inout self) {
        unsafe {
            let old = self.counter.read()
            self.counter.write(old + 1)
        }
    }
}

fn main() {
    // 1. Slot reuse, stale-handle detection, with_ref/with_mut, and alloc counts.
    var p = Pool[i64].with_capacity(64usize)
    var handles = List[Handle[i64]].with_capacity(64usize)
    var new_handles = List[Handle[i64]].with_capacity(32usize)
    let allocs_after_init = alloc_count()

    for i in 0..64 {
        handles.push(p.insert(i * 10))
    }
    assert(p.len() == 64usize)
    assert(p.capacity() == 64usize)
    // Zero extra allocations while filling pre-allocated 64 slots.
    assert(alloc_count() == allocs_after_init)

    // Mutate in place via `with_mut` and read via `with_ref`.
    let h5 = handles[checked 5]
    let updated = p.with_mut(h5, fn(inout x) -> i64 {
        x = x + 7
        x
    })
    assert(updated.unwrap() == 57)
    assert(p.with_ref(h5, fn(x) -> i64 { x * 2 }).unwrap() == 114)

    // Remove 32 handles.
    assert(handles.len() >= 32)
    for i in 0usize..32usize {
        let rm = p.remove(handles[i])
        assert(rm.is_some())
        assert(!p.is_alive(handles[i]))
        assert(p.get(handles[i]).is_none())
        assert(p.remove(handles[i]).is_none())
        assert(p.with_ref(handles[i], fn(x) { x }).is_none())
        assert(p.with_mut(handles[i], fn(inout x) {
            x = 0
            x
        }).is_none())
    }
    assert(p.len() == 32usize)

    // Re-insert 32 items: must reuse freed slots with ZERO new allocations!
    for i in 0..32 {
        new_handles.push(p.insert(1000 + i))
    }
    assert(p.len() == 64usize)
    assert(p.capacity() == 64usize)
    assert(alloc_count() == allocs_after_init)

    // Old handles pointing to reused slots must STILL be detected as stale!
    assert(new_handles.len() >= 32)
    for i in 0usize..32usize {
        assert(!p.is_alive(handles[i]))
        assert(p.get(handles[i]).is_none())
        assert(p.is_alive(new_handles[i]))
        assert(p.get(new_handles[i]).unwrap() == 1000 + i.wrapping_to_i64())
    }

    // 2. Drop tracking: removed items drop once immediately, remaining items drop once on Pool drop.
    var drops = 0i64
    let dp = ptr_of(&drops)
    {
        var dp_pool = Pool[DropCounter].new()
        let a = dp_pool.insert(DropCounter(id: 1, counter: dp))
        let b = dp_pool.insert(DropCounter(id: 2, counter: dp))
        let c = dp_pool.insert(DropCounter(id: 3, counter: dp))
        // Remove `b` in an inner scope so the returned Option[DropCounter] drops immediately.
        {
            let _ = dp_pool.remove(b)
        }
        assert(drops == 1)
        assert(dp_pool.is_alive(a))
        assert(!dp_pool.is_alive(b))
        assert(dp_pool.is_alive(c))
    }
    // `a` and `c` dropped on pool exit; total = 3 (no double drops).
    assert(drops == 3)

    BlockingIo.new().println("ok")
}
"#,
    );
    assert_eq!(out.trim(), "ok");
}

#[test]
fn region_and_pool_ir_noalias_check() {
    let ir = emit_ir(
        "noalias_check",
        r#"
use std.mem.Handle
use std.mem.Pool
use std.mem.RegionBox
type Pair {
    a: i64,
    b: i64,
}

fn update_pool_slot(inout p: Pool[Pair], h: Handle[Pair], delta: i64, depth: i64) -> i64 {
    let r = p.with_mut(h, fn(inout x) -> i64 {
        x.a = x.a + delta
        x.b = x.b + 1
        x.a + x.b
    })
    let cur = r.unwrap()
    if depth > 1 {
        return cur + update_pool_slot(&p, h, delta + 1, depth - 1) + update_pool_slot(&p, h, delta + 2, depth - 2)
    }
    cur
}

fn read_rbox_param(b: RegionBox[Pair], depth: i64) -> i64 {
    let v = b.with_ref(fn(x) -> i64 {
        x.a + x.b
    })
    if depth > 1 {
        return v + read_rbox_param(b, depth - 1) + read_rbox_param(b, depth - 2)
    }
    v
}

fn main() {
    var p = Pool[Pair].new()
    let h1 = p.insert(Pair(a: 1, b: 2))
    let depth = BlockingIo.new().args().len().wrapping_to_i64() + 2
    let s1 = update_pool_slot(&p, h1, 5, depth)

    let s2 = region r {
        var b = r.alloc(Pair(a: 3, b: 4))
        let _ = b.with_mut(fn(inout x) -> i64 {
            x.a = x.a + 10
            x.a
        })
        read_rbox_param(b, depth)
    }
    BlockingIo.new().println(f"{s1 + s2}".to_string().as_str())
}
"#,
    );

    // 1. Exclusive `inout p: Pool[Pair]` parameter on `update_pool_slot` MUST carry `noalias`.
    let defs: Vec<&str> = ir.lines().filter(|l| l.starts_with("define ")).collect();
    let update_pool_def = defs.iter().copied().find(|l| l.contains("update_pool_slot"));
    assert!(
        update_pool_def.is_some_and(|l| l.contains("noalias")),
        "expected `noalias` on exclusive `inout Pool[Pair]` parameter, got: {:?}\nall defs:\n{}",
        update_pool_def,
        defs.join("\n")
    );

    // 2. Shared `RegionBox[Pair]` parameter on `read_rbox_param` MUST NOT carry `noalias`.
    let read_rbox_def = defs.iter().copied().find(|l| l.contains("read_rbox_param"));
    assert!(
        read_rbox_def.is_some(),
        "expected `read_rbox_param` in IR defs:\n{}",
        defs.join("\n")
    );
    assert!(
        !read_rbox_def.unwrap().contains("noalias"),
        "RegionBox parameter must not carry `noalias`: {}",
        read_rbox_def.unwrap()
    );

    // 3. `Pool__grow__Pair` (exclusive `inout self`) MUST carry `noalias`.
    let pool_grow_def = defs.iter().copied().find(|l| l.contains("Pool__grow__Pair"));
    assert!(
        pool_grow_def.is_some_and(|l| l.contains("noalias")),
        "expected `noalias` on exclusive Pool.grow self param, got: {:?}",
        pool_grow_def
    );

    // 4. Normal release build (without `--count-allocs`) MUST NOT emit atomic counters or `atomicrmw`.
    assert!(
        !ir.contains("__pado_alloc_calls") && !ir.contains("__pado_dealloc_calls"),
        "normal release IR should not emit alloc counter globals"
    );
    assert!(
        !ir.contains("atomicrmw"),
        "normal release IR should not contain `atomicrmw` in __alloc/__dealloc"
    );
}

#[test]
fn region_small_initial_chunk_and_geometric_growth() {
    let out = run_pado(
        "region_geom_growth",
        r#"
fn main() {
    let a0 = alloc_count()
    let d0 = dealloc_count()

    let check = region r {
        // 64 x i64 = 512 B -> fits exactly in the initial 512 B chunk (1 alloc).
        let s1 = r.alloc_slice(64usize, 1i64)
        assert(r.chunk_count() == 1usize)
        assert(r.bytes_used() == 512usize)
        assert(alloc_count() - a0 == 1usize)

        // Next 8 B triggers 2nd chunk (doubled to 1024 B) + initial old_chunks List (cap 4).
        let b1 = r.alloc(42i64)
        assert(r.chunk_count() == 2usize)
        assert(alloc_count() - a0 == 3usize)

        // Fill remaining 1016 B of chunk 2 (127 x i64) -> still 2 chunks.
        let s2 = r.alloc_slice(127usize, 2i64)
        assert(r.chunk_count() == 2usize)

        // Next 8 B triggers 3rd chunk (doubled to 2048 B); old_chunks already has cap 4.
        let b2 = r.alloc(99i64)
        assert(r.chunk_count() == 3usize)
        assert(alloc_count() - a0 == 4usize)

        s1[checked 0usize] + b1.value() + s2[checked 126usize] + b2.value()
    }

    // All 3 chunks + old_chunks List bulk-freed on exit.
    assert(dealloc_count() - d0 == alloc_count() - a0)
    BlockingIo.new().println(f"{check}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "144");
}

#[test]
fn region_alloc_id_recursive_tree_and_drop_rejection() {
    let out = run_pado(
        "region_alloc_id_tree",
        r#"
use std.mem.Region
use std.mem.RegionId
@derive(Clone)
type Node {
    left: RegionId[Node],
    right: RegionId[Node],
    val: i64,
}

fn make_tree(inout r: Region, depth: i64) -> RegionId[Node] {
    if depth == 0 {
        return r.alloc_id(Node(
            left: RegionId[Node].invalid(),
            right: RegionId[Node].invalid(),
            val: 1,
        ))
    }
    let l = make_tree(&r, depth - 1)
    let r_node = make_tree(&r, depth - 1)
    r.alloc_id(Node(left: l, right: r_node, val: 1))
}

fn check_tree(r: Region, id: RegionId[Node]) -> i64 {
    let n = r.get(id)
    if !n.left.is_valid() {
        return n.val
    }
    n.val + check_tree(r, n.left) + check_tree(r, n.right)
}

fn main() {
    // Depth 8 -> 511 nodes x 16 B = 8176 B (spans multiple doubling chunks starting at 512 B).
    let total = region r {
        let root = make_tree(&r, 8)
        assert(r.chunk_count() >= 4usize)
        var n = r.get(root)
        n.val = 10
        r.set(root, move n)
        check_tree(r, root)
    }
    BlockingIo.new().println(f"{total}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "520");

    // `Region.alloc_id` must reject Drop types (`String`) with E0035.
    expect_err(
        "alloc_id_drop_rejected",
        r#"
fn main() {
    region r {
        let _ = r.alloc_id(String.from_str("nope"))
    }
}
"#,
        "E0035",
    );

    // Returning `RegionId[T]` from a `region` block must be rejected with E0035.
    expect_err(
        "escape_region_id_tail",
        r#"
fn main() {
    let escaped = region r {
        r.alloc_id(42i64)
    }
    assert(escaped.is_valid())
}
"#,
        "E0035",
    );
}

#[test]
fn region_id_self_referential_struct_cycle_guard() {
    let out = run_pado(
        "region_id_self_ref",
        r#"
use std.mem.Region
use std.mem.RegionId
@derive(Clone)
type ChainNode {
    next: RegionId[ChainNode],
    val: i64,
}

fn sum_chain(r: Region, head: RegionId[ChainNode]) -> i64 {
    var acc = 0i64
    var cur = head
    while cur.is_valid() {
        let node = r.get(cur)
        acc = acc + node.val
        cur = node.next
    }
    acc
}

fn main() {
    let total = region r {
        var head = RegionId[ChainNode].invalid()
        for i in 1..6 {
            head = r.alloc_id(ChainNode(next: head, val: i))
        }
        sum_chain(r, head)
    }
    BlockingIo.new().println(f"{total}".to_string().as_str())
}
"#,
    );
    assert_eq!(out.trim(), "15");
}

/// What points into a region has no loan that a move would end, so a region that moved away would leave freed memory behind.
#[test]
fn a_region_cannot_be_moved_away() {
    for (name, body) in [
        ("to_a_function", "eat(move r)"),
        ("to_a_variable", "{ let k = move r }"),
        ("to_a_closure", "{ let f = fn[move r]() { let _ = r.chunk_count() }\n f() }"),
    ] {
        let src = format!(
            "use std.mem.Region\nfn eat(move r: Region) {{}}\nfn main() {{ region r {{ let id = r.alloc_id(5)\n {body}\n region q {{ let _ = q.get(id) }} }} }}\n"
        );
        expect_err(&format!("region_moved_{name}"), &src, "region `r` cannot be moved");
    }
    let out = run_pado("region_lent", "use std.mem.Region\nfn fill(inout r: Region) -> i64 { let id = r.alloc_id(5)\n r.get(id) }\nfn main() { region r { BlockingIo.new().println(f\"{fill(&r)}\".to_string().as_str()) } }\n");
    assert_eq!(out.trim(), "5");
}
