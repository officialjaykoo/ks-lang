// Each in a function of its own: an open bracket hides all errors up to the next item.
fn s0(x: i64) {
    par for(garin: 64) i in 0..n {}
}
fn s1(x: i64) {
    par for(grain 64) i in 0..n {}
}
fn s2(x: i64) {
    par for i in 0..n reduce(+: sum) {}
}
fn s3(x: i64) {
    par for i in 0..n reduce(+, 0) { i }
}
fn s4(x: i64) {
    par for i in 0..n reduce(foo) { i }
}
fn s5(x: i64) {
    par for i 0..n {}
}
fn s6(x: i64) {
    par while x {}
}
fn s7(x: i64) {
    vector for i in xs {}
}
fn s8(x: i64) {
    vector[4 for i in 0..n {}
}
fn s9(x: i64) {
    vector(x) for i in 0..n {}
}
fn s10(x: i64) {
    vector while x {}
}
fn s11(x: i64) {
    task_group {}
}
fn s12(x: i64) {
    task_group g { g.start(fn() => 1 }
}
fn s13(x: i64) {
    region { }
}
fn s14(x: i64) {
    region r x
}
fn s15(x: i64) {
    unsafe x
}
fn s16(x: i64) {
    @relaxed x
}
fn s17(x: i64) {
    comptime 1
}
fn s18(x: i64) {
    select { }
}
fn s19(x: i64) {
    timeout(5) {}
}
fn s20(x: i64) {
    let h = fn[move x, &](a: i64) -> i64 { a }
}
fn s21(x: i64) {
    let i = fn[x y] => 1
}
fn s22(x: i64) {
    let j = fn(a, b: ) => a
}
fn s23(x: i64) {
    let k: extern fn(i64) -> i64 = f
}
fn s24(x: i64) {
    let l: extern "D" fn(i64) -> i64 = f
}
fn s25(x: i64) {
    let m: fn(i64 = f
}
fn s26(x: i64) {
    let n: List[ = f
}
fn s27(x: i64) {
    let o: List[i64 = f
}
fn s28(x: i64) {
    let p: Box[fn() + Send] = f
}
fn s29(x: i64) {
    let q: (i64, = f
}
fn s30(x: i64) {
    let r: Array[i64, 1 + ] = f
}
fn s31(x: i64) {
    let s: extern fn() = 1
}
