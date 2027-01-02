fn fib(n: u32) -> u64 { if n < 2 { n.to_u64() } else { fib(n - 1) + fib(n - 2) } }
fn ack(m: u64, n: u64) -> u64 {
    if m == 0 { return n + 1 }
    if n == 0 { return ack(m - 1, 1) }
    ack(m - 1, ack(m, n - 1))
}
fn is_even(n: u32) -> bool { if n == 0 { true } else { is_odd(n - 1) } }
fn is_odd(n: u32) -> bool { if n == 0 { false } else { is_even(n - 1) } }
fn gcd(a: u64, b: u64) -> u64 { if b == 0 { a } else { gcd(b, a % b) } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{fib(20)} {ack(2, 3)} {is_even(10)} {is_odd(10)} {gcd(84, 36)}")
}
