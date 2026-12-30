use std::process::Command;

#[test]
fn ksc_test_traits_default_methods_assoc_types_bounds_and_operators() {
    let tmp = std::env::temp_dir().join("ks_stage1_traits_test");
    std::fs::create_dir_all(&tmp).unwrap();
    let ks_file = tmp.join("traits.ks");
    std::fs::write(
        &ks_file,
        r#"
trait Metric {
    fn value(self) -> i64
    fn doubled(self) -> i64 {
        self.value() * 2
    }
}

trait Iter {
    type Item
    fn next(inout self) -> Option[Item]
}

type Counter {
    cur: i64,
    limit: i64,
}

impl Iter for Counter {
    type Item = i64
    fn next(inout self) -> Option[i64] {
        if self.cur < self.limit {
            let v = self.cur
            self.cur += 1
            Some(v)
        } else {
            None
        }
    }
}

fn first_item[I: Iter](inout it: I) -> Option[I.Item] {
    it.next()
}

@derive(Copy)
type Meter { v: i64 }

impl Metric for Meter {
    fn value(self) -> i64 {
        self.v
    }
}

impl Metric for i64 {
    fn value(self) -> i64 {
        self
    }
    fn doubled(self) -> i64 {
        self * 2 + 1
    }
}

impl Add for Meter {
    fn add(self, rhs: Self) -> Self {
        Meter(v: self.v + rhs.v)
    }
}

impl Sub for Meter {
    fn sub(self, rhs: Self) -> Self {
        Meter(v: self.v - rhs.v)
    }
}

impl Mul for Meter {
    fn mul(self, rhs: Self) -> Self {
        Meter(v: self.v * rhs.v)
    }
}

impl Div for Meter {
    fn div(self, rhs: Self) -> Self {
        Meter(v: self.v / checked rhs.v)
    }
}

impl Rem for Meter {
    fn rem(self, rhs: Self) -> Self {
        Meter(v: self.v % checked rhs.v)
    }
}

impl Neg for Meter {
    fn neg(self) -> Self {
        Meter(v: -self.v)
    }
}

impl Eq for Meter {
    fn eq(self, rhs: Self) -> bool {
        self.v == rhs.v
    }
}

impl Ord for Meter {
    fn lt(self, rhs: Self) -> bool {
        self.v < rhs.v
    }
}

fn max_val[T: Ord + Copy](a: T, b: T) -> T {
    if a < b { b } else { a }
}

fn total_doubled[T: Metric](a: T, b: T) -> i64 {
    a.doubled() + b.doubled()
}

@test
fn test_trait_default_and_override() {
    let m = Meter(v: 7)
    assert(m.value() == 7)
    // Inherited default method
    assert(m.doubled() == 14)
    // Overridden default method on primitive i64
    let x: i64 = 5
    assert(x.doubled() == 11)
    assert(total_doubled(Meter(v: 3), Meter(v: 4)) == 14)
}

@test
fn test_associated_types_and_iter() {
    var c = Counter(cur: 10, limit: 12)
    let a = first_item(&c)
    let b = first_item(&c)
    let d = first_item(&c)
    assert(a.unwrap() == 10)
    assert(b.unwrap() == 11)
    assert(d.is_none())
}

@test
fn test_operator_traits_and_generic_ord() {
    let a = Meter(v: 10)
    let b = Meter(v: 3)
    assert((a + b) == Meter(v: 13))
    assert((a - b) == Meter(v: 7))
    assert((a * b) == Meter(v: 30))
    assert((a / b) == Meter(v: 3))
    assert((a % b) == Meter(v: 1))
    assert((-b) == Meter(v: -3))
    assert(a != b)
    assert(b < a)
    assert(b <= a)
    assert(a > b)
    assert(a >= b)
    assert(a >= Meter(v: 10))
    assert(max_val(a, b) == Meter(v: 10))
    // Primitives keep direct lowering and satisfy Ord bound
    assert(max_val(42, 99) == 99)
}
"#,
    )
    .unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_ksc"))
        .args(["test", ks_file.to_str().unwrap()])
        .output()
        .expect("run ksc test");
    assert!(
        out.status.success(),
        "ksc test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("test test_trait_default_and_override ... ok"));
    assert!(stdout.contains("test test_associated_types_and_iter ... ok"));
    assert!(stdout.contains("test test_operator_traits_and_generic_ord ... ok"));
    assert!(stdout.contains("3 passed; 0 failed"));
}

#[test]
fn sema_rejects_unsatisfied_trait_bound() {
    let src = r#"
type Plain { x: i64 }
fn max_val[T: Ord + Copy](a: T, b: T) -> T {
    if a < b { b } else { a }
}
fn main() {
    let _m = max_val(Plain(x: 1), Plain(x: 2))
}
"#;
    let err = ks_sema::check_module(&ks_syntax::parse(src).unwrap())
        .expect_err("should reject Plain not implementing Ord");
    assert!(
        err.message.contains("does not implement trait `Ord`"),
        "unexpected error: {}",
        err.message
    );
}

#[test]
fn sema_rejects_missing_required_method_and_assoc_type() {
    let missing_method = r#"
trait Show { fn show(self) -> Str }
type Foo { x: i64 }
impl Show for Foo {}
"#;
    let err1 = ks_sema::check_module(&ks_syntax::parse(missing_method).unwrap())
        .expect_err("should reject missing required method");
    assert!(
        err1.message.contains("missing required method `show`"),
        "unexpected error: {}",
        err1.message
    );

    let missing_assoc = r#"
trait Iter {
    type Item
    fn next(inout self) -> Option[Item]
}
type EmptyIter { n: i64 }
impl Iter for EmptyIter {
    fn next(inout self) -> Option[i64] { None }
}
"#;
    let err2 = ks_sema::check_module(&ks_syntax::parse(missing_assoc).unwrap())
        .expect_err("should reject missing associated type");
    assert!(
        err2.message.contains("missing associated type `Item`"),
        "unexpected error: {}",
        err2.message
    );
}

#[test]
fn sema_rejects_coherence_and_orphan_rule_violations() {
    let dup_impl = r#"
trait Tag { fn tag(self) -> i64 }
type Item { x: i64 }
impl Tag for Item { fn tag(self) -> i64 { 1 } }
impl Tag for Item { fn tag(self) -> i64 { 2 } }
"#;
    let err1 = ks_sema::check_module(&ks_syntax::parse(dup_impl).unwrap())
        .expect_err("should reject conflicting impls");
    assert!(
        err1.message.contains("conflicting implementations"),
        "unexpected error: {}",
        err1.message
    );

    let orphan = r#"
impl Add for i64 {
    fn add(self, rhs: Self) -> Self { self + rhs }
}
"#;
    let err2 = ks_sema::check_module(&ks_syntax::parse(orphan).unwrap())
        .expect_err("should reject orphan impl Add for i64");
    assert!(
        err2.message.contains("orphan rule violation"),
        "unexpected error: {}",
        err2.message
    );
}
