fn hash(s: Str) -> u64 { var h = 0xcbf29ce484222325u64
    for b in s.as_bytes() { h = (h ^ b.to_u64()).wrapping_mul(0x100000001b3) }
    h }
fn words(s: Str) -> i64 { let bytes = s.as_bytes()
    var (count, inside) = (0, false)
    for i in 0..bytes.len() { let is_space = bytes[i] == 32
        if !is_space && !inside { count += 1 }
        inside = !is_space }
    count }
fn number(s: Str) -> i64 { let bytes = s.as_bytes()
    if bytes.is_empty() { return -1 }
    var n = 0
    for b in bytes { if b < 48 || b > 57 { return -1 }
        n = n * 10 + (b - 48).to_i64() }
    n }
fn name(n: i64) -> Str { if n == 1 { "one" } else if n == 2 { "two\n\"x\"" } else { "many é" } }
fn main() {
    let io = BlockingIo.new()
    let (a, b, b2) = (hash("abc"), hash(""), "")
    let (c, d, e) = ("  the quick  fox ", "0123", "1x")
    io.println(f"{a} {b} {words(c)} {number(d)} {number(e)} {number(b2)}")
    io.println(f"{name(1)} {name(2)} {name(3)}")
}
