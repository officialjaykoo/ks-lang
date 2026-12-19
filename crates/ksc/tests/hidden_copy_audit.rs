use std::process::Command;

fn extract_ir_fn(ir: &str, fn_name: &str) -> String {
    let needle = format!("@{fn_name}(");
    let mut in_fn = false;
    let mut out = String::new();
    for line in ir.lines() {
        if !in_fn && line.starts_with("define ") && line.contains(&needle) {
            in_fn = true;
        }
        if in_fn {
            out.push_str(line);
            out.push('\n');
            if line == "}" {
                break;
            }
        }
    }
    assert!(
        !out.is_empty(),
        "expected `@{fn_name}` definition in emitted LLVM IR"
    );
    out
}

fn count_matches(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn assert_zero_alloc_or_copy(ir: &str, fn_name: &str, allow_exit_free: bool) {
    let body = extract_ir_fn(ir, fn_name);
    let mallocs = count_matches(&body, "@malloc(") + count_matches(&body, "@__ks_alloc(");
    let frees = count_matches(&body, "@free(") + count_matches(&body, "@__ks_dealloc(");
    let memcpys = count_matches(&body, "@llvm.memcpy.");
    let grows = count_matches(&body, "List__grow");
    let copies = count_matches(&body, "__copy__");

    assert_eq!(
        mallocs, 0,
        "`@{fn_name}` unexpectedly allocates (malloc={mallocs}):\n{body}"
    );
    assert_eq!(
        grows, 0,
        "`@{fn_name}` unexpectedly calls List__grow (grow={grows}):\n{body}"
    );
    assert_eq!(
        memcpys, 0,
        "`@{fn_name}` unexpectedly calls llvm.memcpy (memcpy={memcpys}):\n{body}"
    );
    assert_eq!(
        copies, 0,
        "`@{fn_name}` unexpectedly calls Copyable.copy (copy={copies}):\n{body}"
    );
    if !allow_exit_free {
        assert_eq!(
            frees, 0,
            "`@{fn_name}` unexpectedly frees (free={frees}):\n{body}"
        );
    }
}

fn assert_exactly_one_copy(ir: &str, fn_name: &str) {
    let body = extract_ir_fn(ir, fn_name);
    let mallocs = count_matches(&body, "@malloc(") + count_matches(&body, "@__ks_alloc(");
    let grows = count_matches(&body, "List__grow");
    assert_eq!(
        mallocs, 1,
        "`@{fn_name}` must allocate exactly once for required copy (got malloc={mallocs}):\n{body}"
    );
    assert_eq!(
        grows, 0,
        "`@{fn_name}` must not call List__grow inside copy (got grow={grows}):\n{body}"
    );
}

/// Stage 3.2 hidden-copy audit IR regression suite:
/// verifies every zero-copy pattern emits zero `malloc`/`free`/`memcpy`/`List__grow`/`copy`
/// inside its hot loop, and every required-copy pattern allocates exactly once.
#[test]
fn stage3_hidden_copy_audit_ir_regression() {
    let dir = std::env::temp_dir().join(format!("ks_s3_hidden_copy_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ks_file = dir.join("hidden_copy_audit.ks");
    let exe_file = dir.join(if cfg!(windows) {
        "hidden_copy_audit.exe"
    } else {
        "hidden_copy_audit"
    });

    std::fs::write(
        &ks_file,
        r#"
@derive(Copyable)
type Point {
    x: i64,
    y: i64,
    z: i64,
}

type Row {
    tag: i64,
    data: List[i64],
}

impl Row {
    fn score(self) -> i64 {
        self.tag + self.data.len().to_i64()
    }

    fn bump(inout self, d: i64) {
        self.tag += d;
    }
}

type Inner {
    data: List[i64],
}

type Outer {
    inner: Inner,
    extra: List[i64],
}

type Pair {
    a: List[i64],
    b: List[i64],
}

type OptHolder {
    opt: Option[List[i64]],
    res: Result[List[i64], usize],
}

// 1. Passing List as `let` arg in hot loop
fn read_list_elem(xs: List[i64], idx: usize) -> i64 {
    xs[idx]
}

fn pat_let_arg_list(xs: List[i64], depth: i64) -> i64 {
    let mut acc = 0;
    for i in 0usize..xs.len() {
        acc += read_list_elem(xs, i);
    }
    if depth > 1 {
        return acc + pat_let_arg_list(xs, depth - 1) + pat_let_arg_list(xs, depth - 2)
    }
    acc
}

// 2. Passing struct-with-List as `let` arg in hot loop
fn read_row_elem(r: Row, idx: usize) -> i64 {
    r.tag + r.data[idx]
}

fn pat_let_arg_struct(r: Row, depth: i64) -> i64 {
    let mut acc = 0;
    for i in 0usize..r.data.len() {
        acc += read_row_elem(r, i);
    }
    if depth > 1 {
        return acc + pat_let_arg_struct(r, depth - 1) + pat_let_arg_struct(r, depth - 2)
    }
    acc
}

// 3. Returning List and struct-with-List via move/sink in hot loop
fn pass_list(sink xs: List[i64]) -> List[i64] {
    xs
}

fn pass_row(sink r: Row) -> Row {
    r
}

fn pat_return_list_and_struct(sink xs_in: List[i64], sink r_in: Row, n: usize, depth: i64) -> i64 {
    let mut xs = move xs_in;
    let mut r = move r_in;
    let mut acc = 0;
    for i in 0usize..n {
        xs = pass_list(move xs);
        r = pass_row(move r);
        acc += xs[0usize] + r.data[0usize];
    }
    if depth > 1 {
        return acc + pat_return_list_and_struct(move xs, move r, n, depth - 1)
    }
    acc
}

// 4. Reading nested List and struct fields in hot loop
fn pat_field_read_list_struct(o: Outer, depth: i64) -> i64 {
    let mut acc = 0;
    for i in 0usize..o.inner.data.len() {
        acc += o.inner.data[i] + o.extra[i];
    }
    if depth > 1 {
        return acc + pat_field_read_list_struct(o, depth - 1) + pat_field_read_list_struct(o, depth - 2)
    }
    acc
}

// 5. for-in over List of Copy structs
fn pat_for_in_copy_struct(xs: List[Point], depth: i64) -> i64 {
    let mut acc = 0;
    for p in xs.iter() {
        acc += p.x + p.y + p.z;
    }
    if depth > 1 {
        return acc + pat_for_in_copy_struct(xs, depth - 1) + pat_for_in_copy_struct(xs, depth - 2)
    }
    acc
}

// 6. for-in over List of non-Copy structs (borrowed projection, works even without Copyable!)
fn pat_for_in_noncopy_struct(xs: List[Row], depth: i64) -> i64 {
    let mut acc = 0;
    for r in xs.iter() {
        acc += r.tag + r.data.len().to_i64();
    }
    if depth > 1 {
        return acc + pat_for_in_noncopy_struct(xs, depth - 1) + pat_for_in_noncopy_struct(xs, depth - 2)
    }
    acc
}

// 7. for-in iter_mut with in-place MutElem.with_mut and MutElem.with_ref on non-Copy structs
fn pat_for_in_iter_mut_with_mut(inout xs: List[Row], depth: i64) -> i64 {
    let mut acc = 0;
    for m in xs.iter_mut() {
        m.with_mut(fn(inout r) {
            r.tag += 1;
        });
        acc += m.with_ref(fn(r) -> i64 => r.tag + r.data.len().to_i64());
    }
    if depth > 1 {
        return acc + pat_for_in_iter_mut_with_mut(&xs, depth - 1) + pat_for_in_iter_mut_with_mut(&xs, depth - 2)
    }
    acc
}

// 8. for-in into_iter (consuming iteration)
fn pat_for_in_into_iter(sink xs: List[Row], depth: i64) -> i64 {
    let mut acc = 0;
    for r in xs.into_iter() {
        acc += r.tag + r.data.len().to_i64();
    }
    if depth > 1 {
        return acc + pat_for_in_into_iter(List[Row].new(), depth - 1)
    }
    acc
}

// 9. Method calls on list elements (let self & inout self)
fn pat_method_elem_let(xs: List[Row], depth: i64) -> i64 {
    let mut acc = 0;
    for i in 0usize..xs.len() {
        acc += xs[i].score();
    }
    if depth > 1 {
        return acc + pat_method_elem_let(xs, depth - 1) + pat_method_elem_let(xs, depth - 2)
    }
    acc
}

fn pat_method_elem_inout(inout xs: List[Row], depth: i64) -> i64 {
    for i in 0usize..xs.len() {
        xs[i].bump(1)
    }
    if depth > 1 {
        return pat_method_elem_inout(&xs, depth - 1) + pat_method_elem_inout(&xs, depth - 2)
    }
    xs[0usize].tag
}

// 10. match on Option/Result aggregates (param, owned local, struct field, list element)
fn pat_match_opt_param(opt: Option[List[i64]], n: usize, depth: i64) -> usize {
    let mut acc: usize = 0usize;
    for i in 0usize..n {
        acc += match opt {
            Some(v) => v.len(),
            None => 0usize,
        };
    }
    if depth > 1 {
        return acc + pat_match_opt_param(opt, n, depth - 1) + pat_match_opt_param(opt, n, depth - 2)
    }
    acc
}

fn pat_match_opt_local(sink xs: List[i64], n: usize, depth: i64) -> usize {
    let opt = Some(move xs);
    let mut acc: usize = 0usize;
    for i in 0usize..n {
        acc += match opt {
            Some(v) => v.len(),
            None => 0usize,
        };
    }
    if depth > 1 {
        return acc + pat_match_opt_local(List[i64].new(), n, depth - 1)
    }
    acc
}

fn pat_match_opt_and_res_fields(h: OptHolder, n: usize, depth: i64) -> usize {
    let mut acc: usize = 0usize;
    for i in 0usize..n {
        acc += match h.opt {
            Some(v) => v.len(),
            None => 0usize,
        };
        acc += match h.res {
            Ok(v) => v.len(),
            Err(e) => e,
        };
    }
    if depth > 1 {
        return acc + pat_match_opt_and_res_fields(h, n, depth - 1) + pat_match_opt_and_res_fields(h, n, depth - 2)
    }
    acc
}

fn pat_match_opt_list_elem(opts: List[Option[List[i64]]], depth: i64) -> usize {
    let mut acc: usize = 0usize;
    for i in 0usize..opts.len() {
        acc += match opts[i] {
            Some(v) => v.len(),
            None => 0usize,
        };
    }
    if depth > 1 {
        return acc + pat_match_opt_list_elem(opts, depth - 1) + pat_match_opt_list_elem(opts, depth - 2)
    }
    acc
}

// 11. Closure captures of List (let and inout)
fn apply_read(n: usize, f: fn(usize) -> i64) -> i64 {
    let mut acc = 0;
    for i in 0usize..n {
        acc += f(i);
    }
    acc
}

fn apply_mut(n: usize, f: fn(usize)) {
    for i in 0usize..n {
        f(i)
    }
}

fn pat_closure_capture_let(xs: List[i64], depth: i64) -> i64 {
    let acc = apply_read(xs.len(), fn(i: usize) -> i64 => xs[i]);
    if depth > 1 {
        return acc + pat_closure_capture_let(xs, depth - 1) + pat_closure_capture_let(xs, depth - 2)
    }
    acc
}

fn pat_closure_capture_inout(inout xs: List[i64], depth: i64) -> i64 {
    apply_mut(xs.len(), fn[&xs](i: usize) {
        xs[i] += 1;
    });
    if depth > 1 {
        return pat_closure_capture_inout(&xs, depth - 1) + pat_closure_capture_inout(&xs, depth - 2)
    }
    xs[0usize]
}

// 12. Struct literal built from moved Lists
fn pat_struct_lit_from_lists(sink a: List[i64], sink b: List[i64], depth: i64) -> i64 {
    let p = Pair(a: move a, b: move b);
    let acc = p.a[0usize] + p.b[0usize];
    if depth > 1 {
        return acc + pat_struct_lit_from_lists(List[i64].new(), List[i64].new(), depth - 1)
    }
    acc
}

// 13. Swapping Lists (List.swap, local swap, and disjoint struct-field swap)
fn pat_swap_list_elems(inout xs: List[List[i64]], n: usize, depth: i64) -> i64 {
    for i in 0usize..n {
        xs.swap(0usize, 1usize)
    }
    if depth > 1 {
        return pat_swap_list_elems(&xs, n, depth - 1) + pat_swap_list_elems(&xs, n, depth - 2)
    }
    xs[0usize][0usize]
}

fn pat_swap_list_locals(sink a_in: List[i64], sink b_in: List[i64], n: usize, depth: i64) -> i64 {
    let mut a = move a_in;
    let mut b = move b_in;
    for i in 0usize..n {
        let t = move a;
        a = move b;
        b = move t;
    }
    if depth > 1 {
        return pat_swap_list_locals(move a, move b, n, depth - 1)
    }
    a[0usize]
}

fn pat_swap_struct_fields(inout p: Pair, n: usize, depth: i64) -> i64 {
    for i in 0usize..n {
        swap(&p.a, &p.b)
    }
    if depth > 1 {
        return pat_swap_struct_fields(&p, n, depth - 1) + pat_swap_struct_fields(&p, n, depth - 2)
    }
    p.a[0usize]
}

// 14. Option/Result wrapping, unwrap, and `?`
fn wrap_some(sink xs: List[i64]) -> Option[List[i64]] {
    Some(move xs)
}

fn pat_option_wrap_unwrap(sink xs_in: List[i64], n: usize, depth: i64) -> i64 {
    let mut xs = move xs_in;
    let mut acc = 0;
    for i in 0usize..n {
        let opt = wrap_some(move xs);
        xs = opt.unwrap();
        acc += xs[0usize];
    }
    if depth > 1 {
        return acc + pat_option_wrap_unwrap(move xs, n, depth - 1)
    }
    acc
}

fn wrap_ok(sink xs: List[i64]) -> Result[List[i64], i64] {
    Ok(move xs)
}

fn step_try(sink xs: List[i64]) -> Result[List[i64], i64] {
    let v = wrap_ok(move xs)?;
    Ok(move v)
}

fn pat_result_wrap_try(sink xs_in: List[i64], n: usize, depth: i64) -> i64 {
    let mut xs = move xs_in;
    let mut acc = 0;
    for i in 0usize..n {
        xs = step_try(move xs).unwrap();
        acc += xs[0usize];
    }
    if depth > 1 {
        return acc + pat_result_wrap_try(move xs, n, depth - 1)
    }
    acc
}

// 15. Tuple destructuring of non-Copy Lists (no copy, no double-free)
fn make_pair(sink a: List[i64], sink b: List[i64]) -> (List[i64], List[i64]) {
    (move a, move b)
}

fn pat_tuple_destructure_lists(sink a_in: List[i64], sink b_in: List[i64], n: usize, depth: i64) -> i64 {
    let mut a = move a_in;
    let mut b = move b_in;
    let mut acc = 0;
    for i in 0usize..n {
        let (na, nb) = make_pair(move a, move b);
        a = move na;
        b = move nb;
        acc += a[0usize] + b[0usize];
    }
    if depth > 1 {
        return acc + pat_tuple_destructure_lists(move a, move b, n, depth - 1)
    }
    acc
}

// 16. String.into_bytes / String.try_from_utf8 round-trip (zero copy, zero leak)
fn pat_string_bytes_roundtrip(sink s_in: String, n: usize, depth: i64) -> usize {
    let mut s = move s_in;
    let mut acc: usize = 0usize;
    for i in 0usize..n {
        let b = s.into_bytes();
        s = String.try_from_utf8(move b).unwrap();
        acc += s.byte_len();
    }
    if depth > 1 {
        return acc + pat_string_bytes_roundtrip(move s, n, depth - 1)
    }
    acc
}

// 17. Required copies: must happen exactly once (1 malloc, 0 List__grow)
fn pat_required_explicit_copy(xs: List[i64], depth: i64) -> i64 {
    let c = xs.copy();
    let acc = c[0usize];
    if depth > 1 {
        return acc + pat_required_explicit_copy(xs, depth - 1) + pat_required_explicit_copy(xs, depth - 2)
    }
    acc
}

fn pat_required_field_owned_copy(p: Pair, depth: i64) -> i64 {
    let owned = p.a;
    let acc = owned[0usize];
    if depth > 1 {
        return acc + pat_required_field_owned_copy(p, depth - 1) + pat_required_field_owned_copy(p, depth - 2)
    }
    acc
}

fn main() {
    let depth = env.args().len().to_i64();

    let mut xs = List[i64].new();
    xs.push(1);
    xs.push(2);
    xs.push(3);
    assert(pat_let_arg_list(xs, depth) == 6);
    assert(pat_closure_capture_let(xs, depth) == 6);
    assert(pat_closure_capture_inout(&xs, depth) == 2);
    assert(pat_required_explicit_copy(xs, depth) == 2);

    let mut d0 = List[i64].new();
    d0.push(10);
    d0.push(20);
    let r0 = Row(tag: 1, data: move d0);
    assert(pat_let_arg_struct(r0, depth) == 32);

    let mut d1 = List[i64].new();
    d1.push(3);
    let mut d2 = List[i64].new();
    d2.push(4);
    assert(pat_return_list_and_struct(move d1, Row(tag: 1, data: move d2), 4usize, depth) == 28);

    let mut f1 = List[i64].new();
    f1.push(1);
    f1.push(2);
    let mut f2 = List[i64].new();
    f2.push(3);
    f2.push(4);
    let outer = Outer(inner: Inner(data: move f1), extra: move f2);
    assert(pat_field_read_list_struct(outer, depth) == 10);

    let mut pts = List[Point].new();
    pts.push(Point(x: 1, y: 2, z: 3));
    assert(pat_for_in_copy_struct(pts, depth) == 6);

    let mut rows = List[Row].new();
    let mut rd = List[i64].new();
    rd.push(1);
    rd.push(2);
    rows.push(Row(tag: 5, data: move rd));
    assert(pat_for_in_noncopy_struct(rows, depth) == 7);
    assert(pat_method_elem_let(rows, depth) == 7);
    assert(pat_method_elem_inout(&rows, depth) == 6);
    assert(pat_for_in_iter_mut_with_mut(&rows, depth) == 9);
    assert(pat_for_in_into_iter(move rows, depth) == 9);

    let mut mo = List[i64].new();
    mo.push(1);
    mo.push(2);
    let opt_p = Some(move mo);
    assert(pat_match_opt_param(opt_p, 5usize, depth) == 10usize);

    let mut ml = List[i64].new();
    ml.push(1);
    ml.push(2);
    assert(pat_match_opt_local(move ml, 5usize, depth) == 10usize);

    let mut h1 = List[i64].new();
    h1.push(1);
    h1.push(2);
    let mut h2 = List[i64].new();
    h2.push(3);
    let holder = OptHolder(opt: Some(move h1), res: Ok(move h2));
    assert(pat_match_opt_and_res_fields(holder, 4usize, depth) == 12usize);

    let mut opts = List[Option[List[i64]]].new();
    let mut o1 = List[i64].new();
    o1.push(1);
    o1.push(2);
    opts.push(Some(move o1));
    opts.push(None);
    assert(pat_match_opt_list_elem(opts, depth) == 2usize);

    let mut s1 = List[i64].new();
    s1.push(11);
    let mut s2 = List[i64].new();
    s2.push(22);
    assert(pat_struct_lit_from_lists(move s1, move s2, depth) == 33);

    let mut ll = List[List[i64]].new();
    let mut l0 = List[i64].new();
    l0.push(1);
    let mut l1 = List[i64].new();
    l1.push(2);
    ll.push(move l0);
    ll.push(move l1);
    assert(pat_swap_list_elems(&ll, 4usize, depth) == 1);

    let mut la = List[i64].new();
    la.push(1);
    let mut lb = List[i64].new();
    lb.push(2);
    assert(pat_swap_list_locals(move la, move lb, 4usize, depth) == 1);

    let mut pa = List[i64].new();
    pa.push(1);
    let mut pb = List[i64].new();
    pb.push(2);
    let mut pair = Pair(a: move pa, b: move pb);
    assert(pat_swap_struct_fields(&pair, 4usize, depth) == 1);
    assert(pat_required_field_owned_copy(pair, depth) == 1);

    let mut ow = List[i64].new();
    ow.push(7);
    assert(pat_option_wrap_unwrap(move ow, 5usize, depth) == 35);

    let mut rw = List[i64].new();
    rw.push(7);
    assert(pat_result_wrap_try(move rw, 5usize, depth) == 35);

    let mut ta = List[i64].new();
    ta.push(1);
    let mut tb = List[i64].new();
    tb.push(2);
    assert(pat_tuple_destructure_lists(move ta, move tb, 5usize, depth) == 15);

    let st = String.from_str("hello");
    assert(pat_string_bytes_roundtrip(move st, 5usize, depth) == 25usize)
}
"#,
    )
    .unwrap();

    let ksc = env!("CARGO_BIN_EXE_ksc");
    let build_out = Command::new(ksc)
        .args([
            "build",
            "--emit-llvm",
            ks_file.to_str().unwrap(),
            "-o",
            exe_file.to_str().unwrap(),
        ])
        .output()
        .expect("run ksc build --emit-llvm");
    assert!(
        build_out.status.success(),
        "hidden-copy audit build failed:\nstderr: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let ir = std::fs::read_to_string(exe_file.with_extension("ll")).expect("read ll");

    // Zero-copy non-owning kernels (zero malloc, zero free, zero memcpy, zero grow, zero copy)
    for name in [
        "pat_let_arg_list",
        "pat_let_arg_struct",
        "pat_field_read_list_struct",
        "pat_for_in_copy_struct",
        "pat_for_in_noncopy_struct",
        "pat_for_in_iter_mut_with_mut",
        "pat_method_elem_let",
        "pat_method_elem_inout",
        "pat_match_opt_param",
        "pat_match_opt_and_res_fields",
        "pat_match_opt_list_elem",
        "pat_closure_capture_let",
        "pat_closure_capture_inout",
        "pat_swap_list_elems",
        "pat_swap_struct_fields",
    ] {
        assert_zero_alloc_or_copy(&ir, name, false);
    }

    // Zero-copy sink-owning kernels (zero malloc, zero memcpy, zero grow, zero copy; exit drop free allowed)
    for name in [
        "pat_return_list_and_struct",
        "pat_for_in_into_iter",
        "pat_match_opt_local",
        "pat_struct_lit_from_lists",
        "pat_swap_list_locals",
        "pat_option_wrap_unwrap",
        "pat_result_wrap_try",
        "pat_tuple_destructure_lists",
        "pat_string_bytes_roundtrip",
    ] {
        assert_zero_alloc_or_copy(&ir, name, true);
    }

    // Required-copy kernels: exactly 1 allocation, 0 List__grow
    assert_exactly_one_copy(&ir, "pat_required_explicit_copy");
    assert_exactly_one_copy(&ir, "pat_required_field_owned_copy");

    // Execute the compiled binary to verify all runtime assertions and absence of double-free/UB
    let run_out = Command::new(&exe_file)
        .output()
        .expect("run hidden_copy_audit exe");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        run_out.status.success(),
        "hidden-copy audit runtime failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&run_out.stdout),
        String::from_utf8_lossy(&run_out.stderr)
    );
}

#[test]
fn stage3_borrowed_iteration_match_and_field_exclusivity_safety() {
    let dir = std::env::temp_dir().join(format!("ks_s3_borrow_safety_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let ksc = env!("CARGO_BIN_EXE_ksc");

    let cases: &[(&str, &str, &str)] = &[
        (
            "move_from_borrowed_for_iter",
            r#"
type Row { data: List[i64] }
fn sink_row(sink r: Row) {}
fn main() {
    let mut xs = List[Row].new();
    for r in xs.iter() {
        sink_row(move r)
    }
}
"#,
            "cannot move out of borrowed value `r`",
        ),
        (
            "move_from_borrowed_match_field",
            r#"
type Holder { opt: Option[List[i64]] }
fn sink_list(sink xs: List[i64]) {}
fn check(h: Holder) {
    match h.opt {
        Some(v) => sink_list(move v),
        None => {},
    }
}
fn main() {}
"#,
            "cannot move out of borrowed value `v`",
        ),
        (
            "move_from_borrowed_match_elem",
            r#"
fn sink_list(sink xs: List[i64]) {}
fn check(opts: List[Option[List[i64]]]) {
    match opts[0usize] {
        Some(v) => sink_list(move v),
        None => {},
    }
}
fn main() {}
"#,
            "cannot move out of borrowed value `v`",
        ),
        (
            "mutate_matched_local_while_borrowed",
            r#"
fn main() {
    let mut opt: Option[List[i64]] = Some(List[i64].new());
    match opt {
        Some(v) => {
            opt = None;
            let _ = v.len();
        }
        None => {}
    }
}
"#,
            "cannot mutate or move `opt` while it is borrowed",
        ),
        (
            "mutate_matched_field_while_borrowed",
            r#"
type Holder { opt: Option[List[i64]] }
fn main() {
    let mut h = Holder(opt: Some(List[i64].new()));
    match h.opt {
        Some(v) => {
            h.opt = None;
            let _ = v.len();
        }
        None => {}
    }
}
"#,
            "cannot mutate or move `h` while it is borrowed",
        ),
        (
            "mutate_list_while_match_borrow_live",
            r#"
fn main() {
    let mut opts = List[Option[List[i64]]].new();
    opts.push(Some(List[i64].new()));
    match opts[0usize] {
        Some(v) => {
            opts.clear();
            let _ = v.len();
        }
        None => {}
    }
}
"#,
            "cannot mutate or move `opts` while it is borrowed",
        ),
        (
            "mutate_list_while_for_iter_noncopy_live",
            r#"
type Row { data: List[i64] }
fn main() {
    let mut xs = List[Row].new();
    for r in xs.iter() {
        xs.push(Row(data: List[i64].new()));
        let _ = r.data.len();
    }
}
"#,
            "cannot mutate or move `xs` while it is borrowed",
        ),
        (
            "mutate_list_while_for_iter_copy_live",
            r#"
fn main() {
    let mut xs = List[i64].new();
    xs.push(1);
    for x in xs.iter() {
        xs.push(x)
    }
}
"#,
            "cannot mutate or move `xs` while it is borrowed",
        ),
        (
            "mutate_list_while_iter_mut_live",
            r#"
fn main() {
    let mut xs = List[i64].new();
    xs.push(1);
    for m in xs.iter_mut() {
        xs.clear();
        let _ = m.get();
    }
}
"#,
            "cannot mutate or move `xs` while it is borrowed",
        ),
        (
            "overlapping_nested_field_paths",
            r#"
type Inner { x: List[i64] }
type Outer { a: Inner }
fn f(inout a: Inner, inout x: List[i64]) {}
fn main() {
    let mut p = Outer(a: Inner(x: List[i64].new()));
    f(&p.a, &p.a.x)
}
"#,
            "exclusivity violation",
        ),
        (
            "same_field_inout_conflict",
            r#"
type Pair { a: List[i64], b: List[i64] }
fn main() {
    let mut p = Pair(a: List[i64].new(), b: List[i64].new());
    swap(&p.a, &p.a)
}
"#,
            "exclusivity violation",
        ),
        (
            "whole_and_field_inout_conflict",
            r#"
type Pair { a: List[i64], b: List[i64] }
fn f(inout p: Pair, inout a: List[i64]) {}
fn main() {
    let mut p = Pair(a: List[i64].new(), b: List[i64].new());
    f(&p, &p.a)
}
"#,
            "exclusivity violation",
        ),
        (
            "dynamic_index_inout_conflict",
            r#"
fn main() {
    let mut xs = List[i64].new();
    xs.push(1);
    xs.push(2);
    swap(&xs[0usize], &xs[1usize])
}
"#,
            "exclusivity violation",
        ),
    ];

    for (name, src, expected_err) in cases {
        let ks_file = dir.join(format!("{name}.ks"));
        let exe_file = dir.join(format!("{name}.exe"));
        std::fs::write(&ks_file, src).unwrap();
        let out = Command::new(ksc)
            .args([
                "build",
                ks_file.to_str().unwrap(),
                "-o",
                exe_file.to_str().unwrap(),
            ])
            .output()
            .expect("run ksc build");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success(),
            "case `{name}` should fail sema but compiled"
        );
        assert!(
            stderr.contains(expected_err),
            "case `{name}` expected `{expected_err}`, got:\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
