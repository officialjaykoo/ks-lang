// Each in a function of its own: an open bracket hides all errors up to the next item.
fn s0(x: i64) {
    let a = 'ab'
}
fn s1(x: i64) {
    let d = '\q'
}
fn s2(x: i64) {
    let e = "\q"
}
fn s3(x: i64) {
    let g = 0x
}
fn s4(x: i64) {
    let h = 0b12u8
}
fn s5(x: i64) {
    let i = 340282366920938463463374607431768211456
}
fn s6(x: i64) {
    let j = 1e5x
}
fn s7(x: i64) {
    let k = 1.5f16
}
fn s8(x: i64) {
    let l = 5 $ 6
}
fn s9(x: i64) {
    let m = 7 # 8
}
fn s10(x: i64) {
    let n = `n`
}
fn s11(x: i64) {
    let o = é
}
fn s12(x: i64) {
    let p = 1;
}
fn s13(x: i64) {
    let q = 2; let r = 3
}
