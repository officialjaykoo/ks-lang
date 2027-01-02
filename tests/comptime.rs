use std::process::Command;

#[test]
fn pado_test_comptime_eval_constants_and_specialization() {
    let tmp = std::env::temp_dir().join("pado_stage2_comptime_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("constants.pa");
    std::fs::write(
        &pado_file,
        r#"
fn fib(n: i64) -> i64 {
    if n <= 1 {
        return n
    }
    fib(n - 1) + fib(n - 2)
}

fn make_squares() -> Array[i64, 6] {
    var out: Array[i64, 6] = Array.filled(0)
    for i in 0..6 {
        let k = i.wrapping_to_i64()
        out[i] = k * k
    }
    out
}

comptime let N: usize = 6usize
comptime let FIB10: i64 = fib(10)
comptime let SQUARES: Array[i64, N] = make_squares()

comptime {
    assert(N == 6usize)
    assert(FIB10 == 55)
    assert(SQUARES[5usize] == 25)
}

// Comptime generic parameter feeding monomorphization & Array[T, M]
type FixedVec[T, comptime M: usize] {
    data: Array[T, M],
}

impl[T, comptime M: usize] FixedVec[T, M] {
    pub fn len(self) -> usize {
        M
    }
}

fn sum_array[comptime K: usize](a: Array[i64, K]) -> i64 {
    var total = 0
    for i in 0..K {
        total += a[i]
    }
    total
}

// Comptime function parameters specializing one copy per value + dead-branch folding
fn scale_or_offset(comptime use_mul: bool, comptime k: i64, x: i64) -> i64 {
    if k == 0 {
        compile_error("k must be non-zero")
    }
    if use_mul {
        x * k
    } else {
        x + k
    }
}

@test
fn test_comptime_blocks_and_constants() {
    assert(FIB10 == 55)
    assert(SQUARES[0usize] == 0)
    assert(SQUARES[3usize] == 9)
    assert(SQUARES[5usize] == 25)

    let v = comptime {
        var acc = 0
        for i in 1..11 {
            acc += i
        }
        acc
    }
    assert(v == 55)

    // Expression-based array length using comptime constant
    var doubled: Array[i64, N + 2usize] = Array.filled(7)
    assert(doubled[7usize] == 7)
}

@test
fn test_comptime_generics_and_params() {
    let fv = FixedVec[i64, 4](data: [10, 20, 30, 40])
    assert(fv.len() == 4usize)
    assert(fv.data[2usize] == 30)

    // Comptime generic `K` inferred automatically from `Array[i64, 4]` and `Array[i64, 6]`
    let a4: Array[i64, 4] = [1, 2, 3, 4]
    assert(sum_array(a4) == 10)
    assert(sum_array(SQUARES) == 55)

    // Comptime parameter specialization
    assert(scale_or_offset(true, 3 + 2, 10) == 50)
    assert(scale_or_offset(false, 7, 10) == 17)
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["test", pado_file.to_str().unwrap()])
        .output()
        .expect("run pado test");
    assert!(
        out.status.success(),
        "pado test failed:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}

#[test]
fn pado_comptime_specializes_llvm_ir_per_value() {
    let tmp = std::env::temp_dir().join("pado_stage2_comptime_ir_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let pado_file = tmp.join("spec.pa");
    let exe_file = tmp.join("spec.exe");
    std::fs::write(
        &pado_file,
        r#"
fn mode_op(comptime fast: bool, x: i64) -> i64 {
    if fast { x * 2 } else { x + 1 }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let x1 = if args.len() > 1usize { args[1usize].try_parse_i64().unwrap_or(5) } else { 5 }
    let x2 = if args.len() > 2usize { args[2usize].try_parse_i64().unwrap_or(5) } else { 5 }
    let a = mode_op(true, x1)
    let b = mode_op(false, x2)
    io.println(f"{a + b}".to_string().as_str())
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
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
        "pado build failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let ir_path = exe_file.with_extension("ll");
    let ir = std::fs::read_to_string(&ir_path).expect("read .ll");
    // Specialized copies for `true` and `false` have only the runtime `i64` parameter (no `i1` param).
    assert!(
        ir.contains("@mode_op__true") || !ir.contains("mode_op(i1"),
        "expected comptime param `fast` to be specialized away from runtime IR:\n{ir}"
    );
}

#[test]
fn pado_rejects_invalid_comptime_code_and_limits() {
    let tmp = std::env::temp_dir().join("pado_stage2_comptime_reject_test");
    std::fs::create_dir_all(&tmp).unwrap();

    let cases: &[(&str, &str, &str)] = &[
        (
            "failed_assert.pa",
            r#"
comptime {
    assert(1 + 1 == 3)
}
fn main() {}
"#,
            "E0029",
        ),
        (
            "compile_error_branch.pa",
            r#"
fn checked(comptime n: i64, x: i64) -> i64 {
    if n <= 0 {
        compile_error("n must be positive")
    }
    x * n
}
fn main() {
    let _y = checked(0, 10)
}
"#,
            "E0029",
        ),
        (
            "runtime_var_in_comptime.pa",
            r#"
fn main() {
    let x = 10
    let _y = comptime { x + 1 }
}
"#,
            "E0029",
        ),
        (
            "runtime_var_for_comptime_param.pa",
            r#"
fn scale(comptime k: i64, x: i64) -> i64 { x * k }
fn main() {
    let r = 5
    let _y = scale(r, 10)
}
"#,
            "E0029",
        ),
        (
            "io_forbidden_in_comptime.pa",
            r#"
fn main() {
    let _x = comptime {
        BlockingIo.new().println("42")
        1
    }
}
"#,
            "E0042",
        ),
        (
            "heap_forbidden_in_comptime.pa",
            r#"
fn main() {
    let _x = comptime {
        let _s = String.from_str("heap")
        1
    }
}
"#,
            "E0029",
        ),
        (
            "div_by_zero_in_comptime.pa",
            r#"
comptime let BAD: i64 = 10 / 0
fn main() {}
"#,
            "E0029",
        ),
        (
            "step_limit_exceeded.pa",
            r#"
fn spin() -> i64 {
    var i = 0
    while true {
        i += 1
    }
    i
}
comptime let X: i64 = spin()
fn main() {}
"#,
            "E0030",
        ),
        (
            "recursion_limit_exceeded.pa",
            r#"
fn inf(n: i64) -> i64 {
    inf(n + 1)
}
comptime let X: i64 = inf(0)
fn main() {}
"#,
            "E0030",
        ),
    ];

    for (fname, src, expected_code) in cases {
        let p = tmp.join(fname);
        std::fs::write(&p, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado"))
            .args(["build", p.to_str().unwrap()])
            .output()
            .expect("run pado build");
        assert!(
            !out.status.success(),
            "expected `{fname}` to fail with {expected_code}, but it succeeded"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(expected_code),
            "expected `{fname}` error to contain `{expected_code}`, got:\n{stderr}"
        );
    }
}

/// The length of a constant, and errors that name the operation without its types and stand where
/// the program asks for the value.
#[test]
fn length_of_a_constant_and_places_of_errors() {
    let tmp = std::env::temp_dir().join(format!("pado-comptime-places-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let build = |name: &str, src: &str| {
        let p = tmp.join(name);
        std::fs::write(&p, src).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).args(["build", p.to_str().unwrap()]).output().expect("run pado build");
        (out.status.success(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let (is_ok, text) = build("length.pa", "comptime let NAMES = [\"a\", \"b\"]\ncomptime let COUNT = NAMES.len()\nfn main() {\n    let n = NAMES.len()\n    assert(n == COUNT && !NAMES.is_empty())\n}\n");
    assert!(is_ok, "{text}");

    std::fs::write(tmp.join("other.pa"), "// Some lines, so that the place is another one.\n//\n//\n//\npub fn third(i: usize) -> i64 {\n    let a = [1, 2]\n    a[checked i]\n}\n").unwrap();
    let (is_ok, text) = build("places.pa", "use other.third\ncomptime let X = third(2)\nfn main() {}\n");
    assert!(!is_ok && text.contains("E0029") && text.contains("places.pa:2:18"), "{text}");

    let (is_ok, text) = build("operation.pa", "comptime let SAME = \"a\" == \"b\"\nfn main() {}\n");
    assert!(!is_ok && text.contains("`StrLen` is not allowed"), "{text}");
}

/// A constant had to stand before the one that uses it, also in another module: there the order of the `use` lines decided.
#[test]
fn constants_need_no_order() {
    let tmp = std::env::temp_dir().join(format!("pado_constant_order_{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let write = |name: &str, src: &str| std::fs::write(tmp.join(name), src).unwrap();
    let pado = |what: &str, name: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_pado")).arg(what).arg(tmp.join(name)).output().expect("run pado");
        (out.status.code(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let errors = |text: &str| text.matches("Error").count();

    write("alpha.pa", "use beta\nuse zeta.Z\npub comptime let A: i64 = beta.B + Z.wrapping_to_i64()\n");
    write("beta.pa", "use zeta\npub comptime let B: i64 = twice(zeta.Z / 2) + 1\nfn twice(n: usize) -> i64 { n.wrapping_to_i64() * 2 }\npub fn half() -> i64 { twice(HALF / 2) }\ncomptime let HALF: usize = zeta.Z / 2\n");
    write("zeta.pa", "pub comptime let Z: usize = 4\n");
    let uses = ["use zeta\n", "use alpha.A\n", "use beta.half\n"];
    for (i, order) in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]].into_iter().enumerate() {
        let name = format!("order_{i}.pa");
        write(&name, &format!("{}{}{}comptime let TOP: Array[i64, zeta.Z] = Array.filled(A)\nfn main() {{ assert(TOP[checked 3] == 9 && half() == 2) }}\n", uses[order[0]], uses[order[1]], uses[order[2]]));
        let (code, text) = pado("run", &name);
        assert!(code == Some(0), "{order:?}\n{text}");
    }

    // In one file: through a table, its length, an index, a method and generic functions.
    write("one_file.pa", "fn main() { assert(A == 6 && id[i64](U) == 2) }
fn id[T: Copy](x: T) -> T {
    let y: Array[T, N] = Array.filled(x)
    y[checked M - 5]
}
comptime { assert(A == 6) }
comptime let U: i64 = id(T[K])
comptime let T: Array[i64, N] = [1, 2, 3]
comptime let K: usize = 1
comptime let N: usize = LAST.wrapping_to_usize()
comptime let LAST: i64 = 3
comptime let A: i64 = P(x: 1).size()
type P { x: i64 }
impl P { fn size(self) -> i64 { self.x + M.wrapping_to_i64() } }
comptime let M: usize = 5
");
    let (code, text) = pado("run", "one_file.pa");
    assert!(code == Some(0), "{text}");

    // One that is wrong has its own error, once, and those that need it have none.
    write("wrong.pa", "comptime let A: i64 = id(B)\ncomptime let C: i64 = B\nfn id[T](x: T) -> T { x }\ncomptime let B: i64 = 1 / 0\nfn main() { assert(A == C) }\n");
    let (code, text) = pado("check", "wrong.pa");
    assert!(code == Some(1) && errors(&text) == 1 && text.contains("division by zero") && text.contains("wrong.pa:4:23"), "{text}");

    // A circle: of one, of several, over modules, and through functions.
    write("one.pa", "use two\npub comptime let A: i64 = two.B\n");
    write("two.pa", "use one.A\npub comptime let B: i64 = A\n");
    for (name, src, message, place) in [
        ("itself.pa", "comptime let S: i64 = S + S\nfn main() {}\n", "constant `S` needs its own value", "itself.pa:1:1"),
        ("three.pa", "comptime let A: i64 = B + C\ncomptime let B: i64 = C\ncomptime let C: i64 = A\nfn main() { assert(A == B) }\n", "`A` needs its own value: `A` -> `B` -> `C` -> `A`", "three.pa:1:1"),
        ("modules.pa", "use one.A\nfn main() { assert(A == 1) }\n", "`A` needs its own value: `A` -> `B` -> `A`", "one.pa:2:5"),
        ("in_fn.pa", "comptime let G: i64 = g(1)\nfn g(x: i64) -> i64 { if x == 0 { G } else { 1 } }\nfn main() {}\n", "constant `G` needs its own value", "in_fn.pa:1:1"),
        ("behind_fn.pa", "comptime let G: i64 = g(1)\nfn g(x: i64) -> i64 { if x == 0 { H } else { 1 } }\ncomptime let H: i64 = g(1)\nfn main() {}\n", "constant `H` needs its own value", "behind_fn.pa:3:1"),
    ] {
        write(name, src);
        let (code, text) = pado("check", name);
        assert!(code == Some(1) && errors(&text) == 1 && text.contains("E0029") && text.contains(message) && text.contains(place), "{name}\n{text}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn comptime_impl_generic_trait_method() {
    let tmp = std::env::temp_dir().join(format!("pado_comptime_trait_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    let src = tmp.join("main.pa");
    std::fs::write(
        &src,
        r#"
trait Put {
    fn put[T](inout self, value: T) -> i64
}
type Boxed[comptime FLAG: bool] {
    base: i64,
}
impl[comptime FLAG: bool] Boxed[FLAG] {
    fn step(self) -> i64 { if FLAG { self.base + 10 } else { self.base } }
}
impl[comptime FLAG: bool] Put for Boxed[FLAG] {
    fn put[T](inout self, _value: T) -> i64 {
        self.step() + (if FLAG { 1 } else { 0 })
    }
}
fn run[P: Put](inout p: P) -> i64 { p.put[i32](7i32) }
fn main() {
    var a = Boxed[true](base: 5)
    var b = Boxed[false](base: 5)
    assert(run(&a) == 16 && run(&b) == 5)
}
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado"))
        .args(["run", src.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&tmp);
}
