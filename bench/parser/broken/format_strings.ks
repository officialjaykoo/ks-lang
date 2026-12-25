// Each in a function of its own: an open bracket hides all errors up to the next item.
fn s0(x: i64) {
    let a = f"open {x"
}
fn s1(x: i64) {
    let b = f"empty {} here"
}
fn s2(x: i64) {
    let c = f"close } here"
}
fn s3(x: i64) {
    let d = f"bad {x +} here"
}
fn s4(x: i64) {
    let e = f"bad {)} here"
}
fn s5(x: i64) {
    let g = f"more {x y} here"
}
fn s6(x: i64) {
    let h = f"{x:99999999999999999999999}"
}
fn s7(x: i64) {
    let i = f"{y:.}"
}
fn s8(x: i64) {
    let j = f"{y:.99999999999999999999999}"
}
fn s9(x: i64) {
    let k = f"{x:5q}"
}
fn s10(x: i64) {
    let l = f"{x:?x}"
}
fn s11(x: i64) {
    let m = f"{x:*^12} {y:>+08.3} {x:#x} {{fine}} {x:08b}"
}
fn s12(x: i64) {
    let n = f"{f"{x}"} {x: }"
}
fn s13(x: i64) {
    let o = f"\q {x}"
}
fn s14(x: i64) {
    let p = f"{"quote"} {'c'} {'}'}"
}
