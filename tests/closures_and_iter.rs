use std::process::Command;

#[path = "support/check.rs"]
mod support;

#[test]
fn pado_test_closures_and_boxed_fn() {
    let tmp = std::env::temp_dir().join("pado_stage2_closures_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("closures.pa");
    std::fs::write(
        &pado_file,
        r#"
fn apply(f: fn(i64) -> i64, x: i64) -> i64 {
    f(x)
}

fn apply_twice(f: fn(i64) -> i64, x: i64) -> i64 {
    f(f(x))
}

fn triple(x: i64) -> i64 {
    x * 3
}

fn make_adder(k: i64) -> Box[fn(i64) -> i64] {
    let boxed_k = Box.new(k)
    Box.new(fn[move boxed_k](x: i64) -> i64 => x + boxed_k.value())
}

type CallbackHolder {
    cb: Box[fn(i64) -> i64],
}

@test
fn test_non_escaping_closures_and_captures() {
    // Simple non-capturing closure + top-level function item
    assert(apply(fn(x) => x + 10, 5) == 15)
    assert(apply_twice(fn(x) => x * 2, 3) == 12)
    assert(apply(triple, 7) == 21)

    // Default read-only `let` capture (primitive + heap container)
    let factor = 4
    assert(apply(fn(x) => x * factor, 6) == 24)

    var xs = List[i64].new()
    xs.push(10)
    xs.push(20)
    xs.push(30)
    assert(apply(fn(i) => xs[checked i.wrapping_to_usize()], 1) == 20)
    assert(xs.len() == 3usize)

    // Mutable `&` (`inout`) capture
    var total = 0
    let acc = fn[&total](x: i64) {
        total += x
    }
    acc(10)
    acc(25)
    assert(total == 35)

    // Owned `move` capture (heap value dropped when closure drops)
    let b = Box.new(100)
    let add_b = fn[move b](x: i64) => x + b.value()
    assert(add_b(7) == 107)
}

@test
fn test_escaping_boxed_fn() {
    let add5 = make_adder(5)
    assert(add5(10) == 15)
    assert(add5(20) == 25)

    // Store in struct and List
    let holder = CallbackHolder(cb: make_adder(100))
    assert(holder.cb(23) == 123)

    var fns = List[Box[fn(i64) -> i64]].new()
    fns.push(make_adder(1))
    fns.push(make_adder(10))
    assert(fns.len() == 2usize)
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .args(["test", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado test");
    assert!(
        out.status.success(),
        "pado test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn pado_test_iterators_adapters_consumers_and_containers() {
    let tmp = std::env::temp_dir().join("pado_stage2_iter_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("iterators.pa");
    std::fs::write(
        &pado_file,
        r#"
@test
fn test_for_in_adapters_and_consumers() {
    var xs = List[i64].new()
    for i in 1..6 {
        xs.push(i)
    }

    // for x in xs.iter()
    var s = 0
    for x in xs.iter() {
        s += x
    }
    assert(s == 15)

    // map + filter + sum
    let mf = xs.iter().map(fn(x) => x * 2).filter(fn(x) => x > 4).sum()
    assert(mf == 24) // 6 + 8 + 10

    // fold, count, any, all, find
    assert(xs.iter().fold(1, fn(acc, x) => acc * x) == 120)
    assert(xs.iter().filter(fn(x) => x % 2 == 1).count() == 3usize)
    assert(xs.iter().any(fn(x) => x == 4))
    assert(!xs.iter().any(fn(x) => x == 99))
    assert(xs.iter().all(fn(x) => x > 0))
    assert(xs.iter().find(fn(x) => x > 3).unwrap() == 4)
    assert(xs.iter().find(fn(x) => x > 99).is_none())

    // enumerate, take, skip, rev
    var weighted = 0
    for (idx, val) in xs.iter().enumerate() {
        weighted += idx.wrapping_to_i64() * val
    }
    assert(weighted == 40) // 0*1 + 1*2 + 2*3 + 3*4 + 4*5

    let sub: List[i64] = xs.iter().skip(1usize).take(3usize).collect()
    assert(sub.len() == 3usize)
    assert(sub[0usize] == 2 && sub[2usize] == 4)

    let rev_xs = xs.iter().rev().collect[List[i64]]()
    assert(rev_xs.len() >= 5)
    assert(rev_xs[0usize] == 5 && rev_xs[4usize] == 1)

    // zip + chain
    var ys = List[i64].new()
    ys.push(10)
    ys.push(20)
    let dot = xs.iter().zip(ys.iter()).map(fn(p) => p.0 * p.1).sum()
    assert(dot == 50) // 1*10 + 2*20

    let chained = xs.iter().chain(ys.iter()).sum()
    assert(chained == 45)
}

@test
fn test_list_iter_mut_into_iter_sort_retain_binary_search() {
    var xs = List[i64].new()
    xs.push(30)
    xs.push(10)
    xs.push(50)
    xs.push(20)
    xs.push(40)

    // iter_mut in-place mutation
    for e in xs.iter_mut() {
        e.set(e.get() + 1)
    }
    assert(xs[0usize] == 31 && xs[1usize] == 11)

    // sort & binary_search
    xs.sort()
    assert(xs[0usize] == 11 && xs[4usize] == 51)
    assert(xs.binary_search(31).unwrap() == 2usize)
    assert(xs.binary_search(25).err().unwrap() == 2usize)

    // sort_by (descending)
    xs.sort_by(fn(a, b) => a > b)
    assert(xs[0usize] == 51 && xs[4usize] == 11)

    // retain (with heap Strings to verify Drop on removed items)
    var names = List[String].new()
    names.push(String.from_str("aa"))
    names.push(String.from_str("bbb"))
    names.push(String.from_str("c"))
    names.push(String.from_str("dddd"))
    names.retain(fn(s) => s.byte_len() >= 2usize)
    assert(names.len() == 3usize)

    // into_iter (partial consumption drops remaining elements cleanly)
    var it = names.into_iter()
    assert(it.next().unwrap().as_str() == "aa")
}

@test
fn test_string_bytes_map_set_iterators_and_collect() {
    // Str / String: chars, lines, split, collect into String
    let u: Str = "Aé한🦀"
    let collected: String = u.chars().collect()
    assert(collected.as_str() == "Aé한🦀")
    assert(u.chars().count() == 4usize)

    let text: Str = "one\ntwo\r\nthree"
    var line_count: usize = 0usize
    for line in text.lines() {
        if line_count == 0usize { assert(line == "one") }
        if line_count == 1usize { assert(line == "two") }
        if line_count == 2usize { assert(line == "three") }
        line_count += 1usize
    }
    assert(line_count == 3usize)

    let csv: Str = "a,bb,ccc"
    let parts_len = csv.split(",").map(fn(p) => p.byte_len()).sum()
    assert(parts_len == 6usize)

    // Map: iter, iter_mut, keys, values, into_iter, collect[Map]
    var m = Map[i64, i64].new()
    let _ = m.insert(1, 10)
    let _ = m.insert(2, 20)
    let _ = m.insert(3, 30)
    assert(m.keys().sum() == 6)
    assert(m.values().sum() == 60)
    for (k, v) in m.iter_mut() {
        v.set(v.get() + k)
    }
    assert(m.values().sum() == 66)

    let m2: Map[i64, i64] = m.into_iter().collect()
    assert(m2.len() == 3usize)
    assert(m2.get(2).unwrap() == 22)

    // Set: iter, into_iter, union, intersection, difference, collect[Set]
    var a = Set[i64].new()
    let _ = a.insert(1)
    let _ = a.insert(2)
    let _ = a.insert(3)

    var b = Set[i64].new()
    let _ = b.insert(2)
    let _ = b.insert(3)
    let _ = b.insert(4)

    let u_set: Set[i64] = a.union(b).collect()
    assert(u_set.len() == 4usize && u_set.contains(1) && u_set.contains(4))

    let i_set: Set[i64] = a.intersection(b).collect()
    assert(i_set.len() == 2usize && i_set.contains(2) && i_set.contains(3))

    let d_set: Set[i64] = a.difference(b).collect()
    assert(d_set.len() == 1usize && d_set.contains(1))
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .args(["test", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado test");
    assert!(
        out.status.success(),
        "pado test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn sema_rejects_escaping_closures_and_borrowing_iterators() {
    // 1. Box[fn] capturing outer variable by borrow (without `move`)
    let box_borrow = r#"
fn bad() -> Box[fn(i64) -> i64] {
    let k = 10
    Box.new(fn(x: i64) -> i64 => x + k)
}
"#;
    let e1 = support::check(box_borrow).unwrap_err();
    assert_eq!(e1.code, "E0026", "unexpected: {:?}", e1);

    // 2. Box[fn] capturing outer variable by `&`
    let box_inout = r#"
fn bad() -> Box[fn(i64) -> i64] {
    var k = 10
    Box.new(fn[&k](x: i64) -> i64 => x + k)
}
"#;
    let e2 = support::check(box_inout).unwrap_err();
    assert_eq!(e2.code, "E0026", "unexpected: {:?}", e2);

    // 3. Returning a borrowing iterator (`SliceIter[i64]`)
    let ret_iter = r#"
fn bad(xs: List[i64]) -> SliceIter[i64] {
    xs.iter()
}
"#;
    let e3 = support::check(ret_iter).unwrap_err();
    assert_eq!(e3.code, "E0024", "unexpected: {:?}", e3);

    // 4. Storing a borrowing iterator or MutElem in a user struct
    let store_iter = r#"
type BadHolder { it: SliceIter[i64] }
fn main() { let _ = BadHolder(it: List[i64].new().iter()) }
"#;
    let e4 = support::check(store_iter).unwrap_err();
    assert_eq!(e4.code, "E0024", "unexpected: {:?}", e4);

    // 5. Capturing immutable `let` by `&`
    let immut_cap = r#"
fn main() {
    let x = 1
    let f = fn[&x]() { x += 1 }
    f()
}
"#;
    let e5 = support::check(immut_cap).unwrap_err();
    assert_eq!(e5.code, "E0008", "unexpected: {:?}", e5);

    // 6. Use after `move` capture into closure
    let use_after_move_cap = r#"
fn main() {
    let b = Box.new(5)
    let f = fn[move b]() => b.value()
    let _ = f()
    let _ = b.value()
}
"#;
    let e6 = support::check(use_after_move_cap).unwrap_err();
    assert_eq!(e6.code, "E0011", "unexpected: {:?}", e6);
}

#[test]
fn llvm_ir_iter_and_map_filter_sum_inline_to_plain_loops() {
    let tmp = std::env::temp_dir().join("pado_stage2_ir_check");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("ir_check.pa");
    let exe_file = tmp.join(if cfg!(windows) { "ir_check.exe" } else { "ir_check" });
    std::fs::write(
        &pado_file,
        r#"
fn sum_index(xs: List[i64]) -> i64 {
    var s: i64 = 0
    for i in 0usize..xs.len() {
        s += xs[i]
    }
    s
}

fn sum_iter(xs: List[i64]) -> i64 {
    var s: i64 = 0
    for x in xs.iter() {
        s += x
    }
    s
}

fn sum_map_filter(xs: List[i64]) -> i64 {
    xs.iter().map(fn(x) => x * 2).filter(fn(x) => x > 10).sum()
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(1000) } else { 1000 }
    var xs = List[i64].with_capacity(n.wrapping_to_usize())
    for i in 0..n {
        xs.push(i)
    }
    io.println(f"{sum_index(xs)}".to_string().as_str())
    io.println(f"{sum_iter(xs)}".to_string().as_str())
    io.println(f"{sum_map_filter(xs)}".to_string().as_str())
}
"#,
    )
    .unwrap();

    let pado = env!("CARGO_BIN_EXE_pado");
    let out = Command::new(pado)
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
            "--emit-llvm",
        ])
        .output()
        .expect("run pado build --emit-llvm");
    assert!(
        out.status.success(),
        "pado build --emit-llvm failed:\nstderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ll_path = exe_file.with_extension("ll");
    let ir = std::fs::read_to_string(&ll_path).expect("read .ll");

    // Verify all iterator/adapter/closure calls were completely inlined away in optimized IR:
    assert!(
        !ir.contains("call fastcc i64 @__iter_sum_i64")
            && !ir.contains("call i64 @__iter_sum_i64")
            && !ir.contains("call fastcc void @__closure_")
            && !ir.contains("call i64 @__closure_")
            && !ir.contains("call i1 @__closure_"),
        "expected all iterator and closure calls to be inlined in O3 IR"
    );
    // Verify the compiled binary produces exact matching sums.
    let run = Command::new(&exe_file)
        .arg("100")
        .output()
        .expect("run ir_check");
    assert!(run.status.success());
    let stdout = String::from_utf8_lossy(&run.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines, vec!["4950", "4950", "9870"]);
}

#[test]
fn small_and_large_results() {
    let src = r#"
type SmallId {
    ptr: usize,
}

type Pair {
    a: i64,
    b: i64,
}

type Big {
    a: i64,
    b: i64,
    c: i64,
}

fn make_small_id(x: usize) -> SmallId {
    SmallId(ptr: x + 1usize)
}

fn make_pair(a: i64, b: i64) -> Pair {
    Pair(a: a + 1, b: b + 2)
}

fn maybe_val(flag: bool, x: i64) -> Option[i64] {
    if flag {
        Some(x * 2)
    } else {
        None
    }
}

fn make_big(x: i64) -> Big {
    Big(a: x, b: x + 1, c: x + 2)
}

fn sum_iter(xs: List[i64]) -> i64 {
    var s: i64 = 0
    for x in xs.iter() {
        s += x
    }
    s
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let n = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(100) } else { 100 }
    let sid = make_small_id(n.wrapping_to_usize())
    let p = make_pair(n, n + 10)
    let o1 = maybe_val(n > 0, n).unwrap_or(-1)
    let o2 = maybe_val(n < 0, n).unwrap_or(-1)
    let b = make_big(n)
    var xs = List[i64].with_capacity(n.wrapping_to_usize())
    for i in 0..n {
        xs.push(i)
    }
    let total = sum_iter(xs)
    io.println(f"{sid.ptr} {p.a} {p.b} {o1} {o2} {b.a + b.b + b.c} {total}".to_string().as_str())
}
"#;
    // The program returns exact values for all register and sret returns.
    let tmp = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("pado_reg_ret_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("reg_ret.pa");
    let exe_file = tmp.join(if cfg!(windows) {
        "reg_ret.exe"
    } else {
        "reg_ret"
    });
    let _ = std::fs::remove_file(&exe_file);
    std::fs::write(&pado_file, src).unwrap();

    let build = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args([
            "build",
            pado_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run pado build for reg_ret");
    assert!(
        build.status.success(),
        "pado build failed:\n{}",
        String::from_utf8_lossy(&build.stderr)
    );

    let run = Command::new(&exe_file)
        .arg("100")
        .output()
        .expect("run reg_ret binary");
    assert!(
        run.status.success(),
        "reg_ret binary failed:\n{}",
        String::from_utf8_lossy(&run.stderr)
    );
    // sid.ptr=101, p.a=101, p.b=112, o1=200, o2=-1, b.a+b.b+b.c=303, total=4950
    assert_eq!(
        String::from_utf8_lossy(&run.stdout).trim(),
        "101 101 112 200 -1 303 4950"
    );
}

#[test]
fn borrowed_fn_param_into_adapter_rejects_owning_callable_with_e0011() {
    let boxed_into_map = r#"
fn apply(xs: Slice[i64], f: fn(i64) -> i64) -> i64 {
    var sum = 0
    for x in xs.iter().map(f) { sum += x }
    sum
}
fn main() {
    let owned = "hi".to_string()
    let b: Box[fn(i64) -> i64] = Box.new(fn[move owned](x: i64) -> i64 => x + owned.byte_len().wrapping_to_i64())
    let a = [1, 2, 3]
    let _ = apply(a[..], b)
}
"#;
    let e1 = support::check(boxed_into_map).unwrap_err();
    assert_eq!(e1.code, "E0011", "unexpected: {:?}", e1);

    let owning_closure_into_map = r#"
fn apply(xs: Slice[i64], f: fn(i64) -> i64) -> i64 {
    var sum = 0
    for x in xs.iter().map(f) { sum += x }
    sum
}
fn main() {
    let owned = "hi".to_string()
    let f = fn[move owned](x: i64) -> i64 => x + owned.byte_len().wrapping_to_i64()
    let a = [1, 2, 3]
    let _ = apply(a[..], f)
}
"#;
    let e2 = support::check(owning_closure_into_map).unwrap_err();
    assert_eq!(e2.code, "E0011", "unexpected: {:?}", e2);

    let boxed_into_move_param = r#"
fn take(move g: fn(i64) -> i64) -> i64 { g(1) }
fn pass(f: fn(i64) -> i64) -> i64 { take(f) }
fn main() {
    let owned = "hi".to_string()
    let b: Box[fn(i64) -> i64] = Box.new(fn[move owned](x: i64) -> i64 => x + owned.byte_len().wrapping_to_i64())
    let _ = pass(b)
}
"#;
    let e3 = support::check(boxed_into_move_param).unwrap_err();
    assert_eq!(e3.code, "E0011", "unexpected: {:?}", e3);

    // Passing a borrowed Box[fn] on to a function that also only borrows it remains valid.
    let borrow_forwarding = r#"
fn use_it(g: fn(i64) -> i64) -> i64 { g(1) }
fn pass(f: fn(i64) -> i64) -> i64 { use_it(f) }
fn main() {
    let owned = "hi".to_string()
    let b: Box[fn(i64) -> i64] = Box.new(fn[move owned](x: i64) -> i64 => x + owned.byte_len().wrapping_to_i64())
    assert(pass(b) == 3)
}
"#;
    support::check(borrow_forwarding).unwrap();
}

fn run_case(name: &str, src: &str) -> String {
    let dir = std::env::temp_dir().join(format!("pado_closures_{}_{}", name, std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.pa");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["run", file.to_str().unwrap()])
        .output()
        .expect("run pado");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{name} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn borrowing_fn_param_reuses_owning_closure_and_boxed_fn() {
    let ok_src = r#"
fn run(f: fn(i64) -> i64) -> i64 { f(1) }
fn main() {
    let o = "abc".to_string()
    let c = fn[move o](x: i64) -> i64 => x + o.byte_len().wrapping_to_i64()
    var sum = run(c) + run(c)
    for _ in 0..3 { sum += run(c) }
    let o2 = "xy".to_string()
    let b: Box[fn(i64) -> i64] = Box.new(fn[move o2](x: i64) -> i64 => x + o2.byte_len().wrapping_to_i64())
    sum += run(b) + run(b)
    BlockingIo.new().println(f"{sum}")
}
"#;
    assert_eq!(run_case("borrow_owning_fn_ok", ok_src), "26");

    // Nearest wrong: a `move` parameter still consumes the owning closure.
    let wrong_move = r#"
fn take(move f: fn(i64) -> i64) -> i64 { f(1) }
fn main() {
    let o = "abc".to_string()
    let c = fn[move o](x: i64) -> i64 => x + o.byte_len().wrapping_to_i64()
    let _ = take(move c) + take(move c)
}
"#;
    let err = support::check(wrong_move).unwrap_err();
    assert_eq!(err.code, "E0011", "unexpected: {:?}", err);
}

#[test]
fn closure_borrows_only_used_field_paths() {
    let ok_src = r#"
type Grid { k: i64, xs: List[i64] }
fn main() {
    var g = Grid(k: 2, xs: List.new())
    let f = fn(x: i64) -> i64 => x * g.k
    for i in 0..3 { g.xs.push(f(i)) }
    // Closure calling another closure that mutates a disjoint field.
    let push_one = fn[&g](v: i64) => { g.xs.push(v) }
    let both = fn(x: i64) => { push_one(x * g.k) }
    both(5)
    BlockingIo.new().println(f"{g.xs[checked 0]} {g.xs[checked 1]} {g.xs[checked 2]} {g.xs[checked 3]}")
}
"#;
    assert_eq!(run_case("closure_field_borrow_ok", ok_src), "0 2 4 10");

    // Nearest wrong 1: mutating the borrowed field `g.k` while `f` is live is E0041.
    let wrong_same_field = r#"
type Grid { k: i64, xs: List[i64] }
fn main() {
    var g = Grid(k: 2, xs: List.new())
    let f = fn(x: i64) -> i64 => x * g.k
    g.k = 3
    let _ = f(1)
}
"#;
    let e1 = support::check(wrong_same_field).unwrap_err();
    assert_eq!(e1.code, "E0041", "unexpected: {:?}", e1);

    // Nearest wrong 2: calling a method on `g` borrows all of `g`, so mutating `g.xs` is E0041.
    let wrong_method = r#"
type Grid { k: i64, xs: List[i64] }
impl Grid { fn factor(self) -> i64 { self.k } }
fn main() {
    var g = Grid(k: 2, xs: List.new())
    let f = fn(x: i64) -> i64 => x * g.factor()
    for i in 0..3 { g.xs.push(f(i)) }
}
"#;
    let e2 = support::check(wrong_method).unwrap_err();
    assert_eq!(e2.code, "E0041", "unexpected: {:?}", e2);
}

#[test]
fn call_field_on_part_of_temporary_with_drop() {
    let ok_src = r#"
type Inner { cb: Box[fn(i64) -> i64] }
type Outer { inner: Inner, label: String }
fn make(k: i64) -> Outer {
    Outer(inner: Inner(cb: Box.new(fn[move k](x: i64) -> i64 => x + k)), label: "drop me".to_string())
}
fn main() {
    let v = make(3).inner.cb(4)
    BlockingIo.new().println(f"{v}")
}
"#;
    assert_eq!(run_case("temp_part_call_field_ok", ok_src), "7");

    // Nearest wrong: mutating a part of a temporary is still rejected.
    let wrong_mut = r#"
type Outer { xs: List[i64], label: String }
fn make() -> Outer { Outer(xs: List.new(), label: "drop me".to_string()) }
fn main() {
    make().xs.push(1)
}
"#;
    assert!(support::check(wrong_mut).is_err());
}

#[test]
fn unit_closure_drops_ignorable_call_result() {
    let ok_src = r#"
fn each(xs: Slice[i64], f: fn(i64)) {
    for x in xs { f(x) }
}
fn main() {
    var s = Set[i64].new()
    let a = [1, 2, 2, 3]
    each(a[..], fn[&s](x) => s.insert(x))
    BlockingIo.new().println(f"{s.len()}")
}
"#;
    assert_eq!(run_case("unit_closure_drop_ok", ok_src), "3");

    // Nearest wrong 1: pure expression in a `-> ()` closure is E0049.
    let wrong_pure = r#"
fn each(xs: Slice[i64], f: fn(i64)) { for x in xs { f(x) } }
fn main() {
    let a = [1, 2]
    each(a[..], fn(x) => x + 1)
}
"#;
    let e1 = support::check(wrong_pure).unwrap_err();
    assert_eq!(e1.code, "E0049", "unexpected: {:?}", e1);

    // Nearest wrong 2: `Result`-returning call in a `-> ()` closure is E0049.
    let wrong_result = r#"
fn each(xs: Slice[i64], f: fn(i64)) { for x in xs { f(x) } }
fn check_val(inout n: i64, x: i64) -> Result[i64, Str] {
    n += x
    Ok(n)
}
fn main() {
    var n = 0
    let a = [1, 2]
    each(a[..], fn[&n](x) => check_val(&n, x))
}
"#;
    let e2 = support::check(wrong_result).unwrap_err();
    assert_eq!(e2.code, "E0049", "unexpected: {:?}", e2);
}

#[test]
fn iter_mut_enumerate_assign_reports_e0008_and_set_works() {
    let wrong = r#"
fn f(inout a: List[i64], b: List[i64]) {
    for (i, x) in a.iter_mut().enumerate() { x = b[checked i] }
}
fn main() {}
"#;
    let err = support::check(wrong).unwrap_err();
    assert_eq!(err.code, "E0008", "unexpected: {:?}", err);

    let ok = r#"
fn f(inout a: List[i64], b: List[i64]) {
    if a.len() != b.len() { return }
    for (i, x) in a.iter_mut().enumerate() { x.set(b[checked i]) }
}
fn main() {
    var a = List[i64].new()
    a.push(1)
    a.push(2)
    a.push(3)
    var b = List[i64].new()
    b.push(10)
    b.push(20)
    b.push(30)
    f(&a, b)
    BlockingIo.new().println(f"{a[checked 0]} {a[checked 1]} {a[checked 2]}")
}
"#;
    assert_eq!(run_case("iter_mut_enumerate_ok", ok), "10 20 30");
}
