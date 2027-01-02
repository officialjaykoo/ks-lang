// A loop whose steps take very different times: how much more threads help.
// Usage: scaling <n>
fn steps(n: u64) -> i64 {
    var x = n
    var count = 0
    while x > 1u64 {
        x = if x % 2u64 == 0u64 { x / 2u64 } else { x.wrapping_mul(3u64).wrapping_add(1u64) }
        count += 1
    }
    count
}

fn main() {
    let io = BlockingIo.new()
    let n = io.args()[checked 1].try_parse_i64().unwrap()
    let sum = par for i in 1..n reduce(+: 0) { steps(i.wrapping_to_u64()) }
    io.println(f"{sum}")
}
