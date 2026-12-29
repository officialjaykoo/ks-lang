// Each `W` says its number when it ends, so one that ends twice or never shows.
extern "C" fn putchar(c: i32) -> i32
fn put(c: i32) { unsafe { let _ = putchar(c) } }
fn show(n: i64) {
    if n >= 10 { show(n / 10) }
    put((48 + n % 10).wrapping_to_i32())
}
fn say(s: Str) {
    for i in 0usize..s.byte_len() { put(s.as_bytes()[checked i].to_i32()) }
    put(32)
}
type W { n: i64 }
impl Drop for W {
    fn drop(inout self) {
        put(45)
        show(self.n)
        put(32)
    }
}
impl W {
    fn get(self) -> i64 { self.n }
    fn end(move self) -> i64 { self.n }
}
type Two { a: W, b: W }
fn w(n: i64) -> W { W(n: n) }
fn two(n: i64) -> Two { Two(a: w(n), b: w(n + 1)) }
fn look(x: W) -> i64 { x.n }
fn eat(move x: W) -> i64 { x.n }
fn both(move x: W, move y: W) -> i64 { x.n * 100 + y.n }
fn give(n: i64) -> Option[i64] { if n > 0 { Some(n) } else { None } }
fn make(n: i64) -> Result[W, W] { if n > 0 { Ok(w(n)) } else { Err(w(100 - n)) } }
fn line() { put(10) }

fn go(n: i64) -> i64 {
    let x0 = w(100)
    let x1 = w(101)
    let x2 = w(102)
    let x3 = w(103)
    let x4 = w(104)
    let x5 = w(105)
    let x6 = w(106)
    let x7 = w(107)
    let x8 = w(108)
    let x9 = w(109)
    let x10 = w(110)
    let x11 = w(111)
    let x12 = w(112)
    let x13 = w(113)
    let x14 = w(114)
    let x15 = w(115)
    let x16 = w(116)
    let x17 = w(117)
    let x18 = w(118)
    let x19 = w(119)
    let x20 = w(120)
    let x21 = w(121)
    let x22 = w(122)
    let x23 = w(123)
    let x24 = w(124)
    let x25 = w(125)
    let x26 = w(126)
    let x27 = w(127)
    let x28 = w(128)
    let x29 = w(129)
    let x30 = w(130)
    let x31 = w(131)
    let x32 = w(132)
    let x33 = w(133)
    let x34 = w(134)
    let x35 = w(135)
    let x36 = w(136)
    let x37 = w(137)
    let x38 = w(138)
    let x39 = w(139)
    let x40 = w(140)
    let x41 = w(141)
    let x42 = w(142)
    let x43 = w(143)
    let x44 = w(144)
    let x45 = w(145)
    let x46 = w(146)
    let x47 = w(147)
    let x48 = w(148)
    let x49 = w(149)
    let x50 = w(150)
    let x51 = w(151)
    let x52 = w(152)
    let x53 = w(153)
    let x54 = w(154)
    let x55 = w(155)
    let x56 = w(156)
    let x57 = w(157)
    let x58 = w(158)
    let x59 = w(159)
    let x60 = w(160)
    let x61 = w(161)
    let x62 = w(162)
    let x63 = w(163)
    let x64 = w(164)
    let x65 = w(165)
    let x66 = w(166)
    let x67 = w(167)
    let x68 = w(168)
    let x69 = w(169)
    if n == 1 { let _ = eat(move x0)
        let _ = eat(move x69) }
    if n == 2 { let _ = both(move x33, move x65)
        return 1 }
    say("end")
    2
}
fn main() {
    show(go(0))
    line()
    show(go(1))
    line()
    show(go(2))
    line()
}
