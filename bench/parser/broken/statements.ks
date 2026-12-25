// Each in a function of its own: an open bracket hides all errors up to the next item.
fn s0(x: i64) {
    let = 1
}
fn s1(x: i64) {
    let x
}
fn s2(x: i64) {
    let x: = 1
}
fn s3(x: i64) {
    let (a, = f()
}
fn s4(x: i64) {
    let (a b) = f()
}
fn s5(x: i64) {
    var y = 1 +
}
fn s6(x: i64) {
    x = = 2
}
fn s7(x: i64) {
    if x { 1
    }
}
fn s8(x: i64) {
    if { 1 }
}
fn s9(x: i64) {
    while { }
}
fn s10(x: i64) {
    while x 1
}
fn s11(x: i64) {
    for in xs {}
}
fn s12(x: i64) {
    for x xs {}
}
fn s13(x: i64) {
    for (a, b in xs {}
}
fn s14(x: i64) {
    for x in {}
}
fn s15(x: i64) {
    match x { 1 => , 2 => 3 4 => 5 }
}
fn s16(x: i64) {
    match x {
        A.B( => 1,
        A.B(..x) => 1,
        A.B(.., x) => 1,
        -x => 1,
        -1 => 2,
        (a, b => 3,
        [a] => 4,
        a.b.c.d => 5,
    }
}
fn s17(x: i64) {
    defer x
}
fn s18(x: i64) {
    errdefer {
        return 1
    }
}
fn s19(x: i64) {
    else { 1 }
}
fn s20(x: i64) {
    x y z
}
fn s21(x: i64) {
    f(1, 2
}
fn s22(x: i64) {
    g(3)
}
fn s23(x: i64) {
    xs[1
}
fn s24(x: i64) {
    xs[1..2..3]
}
fn s25(x: i64) {
    xs[checked ..]
}
fn s26(x: i64) {
    x.
}
fn s27(x: i64) {
    x.1.2.3
}
fn s28(x: i64) {
    x.+
}
fn s29(x: i64) {
    (1, 2
}
fn s30(x: i64) {
    [1, 2
}
fn s31(x: i64) {
    a < b < c
}
fn s32(x: i64) {
    a == b == c
}
fn s33(x: i64) {
    !!
}
fn s34(x: i64) {
    - - 1
}
fn s35(x: i64) {
    move 1
}
fn s36(x: i64) {
    checked 1
}
fn s37(x: i64) {
    f(a: 1, b)
}
fn s38(x: i64) {
    f(&)
}
fn s39(x: i64) {
    return return
}
fn s40(x: i64) {
    break x
}
fn s41(x: i64) {
    let z = x > -1 && !y || a ..
}
fn s42(x: i64) {
    x = match y { -x => 1 }
}
fn s43(x: i64) {
    x = match y { a.b.c => 1, "s" => 2, 1.5 => 3 }
}
fn s44(x: i64) {
    fn inner() { }
}
fn r0(x: i64) { f(&mut x) }
fn r1(x: i64) { let g = |a| a + 1 }
fn r2(x: i64) { vector for(width: x) i in 0..1 {} }
