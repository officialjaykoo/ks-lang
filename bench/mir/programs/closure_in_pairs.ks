type R { pub a: String, pub n: i64 }
fn f(of: List[R], n: List[String]) -> i64 {
    var t = 0
    for (i, x) in of.iter().enumerate() {
        if n.iter().any(fn(o) => x.a == o) { t += x.n + i.wrapping_to_i64() }
        let g = fn(k: i64) -> i64 {
            let h = fn(j: i64) -> i64 { j * x.n }
            h(k) + 1
        }
        t += g(3)
    }
    t
}
fn main() {
    let io = BlockingIo.new()
    var rs = List[R].new()
    var ns = List[String].new()
    for i in 0..5 { rs.push(R(a: f"{i}".to_string(), n: i * 10)) }
    ns.push("3".to_string())
    ns.push("1".to_string())
    io.println(f"{f(rs, ns)}")
}
