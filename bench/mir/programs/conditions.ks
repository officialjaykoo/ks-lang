fn is_space(c: char) -> bool { c == ' ' || c == '\n' || c == '\t' || c == '\r' }
fn note(inout n: i64, answer: bool) -> bool { n = n * 10 + 1
    answer }
fn counted(a: bool, b: bool, c: bool) -> i64 { var n = 0
    let r = note(&n, a) && note(&n, b) || note(&n, c)
    if r { n } else { -n } }
fn kept(n: i64, xs: Slice[i64]) -> i64 { var i = 0usize
    while i < xs.len() && xs[i] != n { i += 1 }
    if i < xs.len() && xs[i] == n { i.wrapping_to_i64() } else { -1 } }
fn between(b: u8) -> bool { b >= 48 && b <= 57 || b == 95 }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{is_space(' ')} {is_space('x')} {counted(true, true, true)} {counted(true, false, false)} {counted(false, true, true)}")
    let a = [5, 6, 7]
    io.println(f"{kept(7, a[..])} {kept(8, a[..])} {between(50)} {between(95)} {between(65)}")
}
