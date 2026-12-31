use std.matmul.matmul_add
// Dense f64 matrix multiply with std's `matmul_add` (packing and an AVX2/FMA microkernel), one
// thread. Same input and output as matmul.ks; judged against the same Rust-safe, with the `gemm`
// crate as Rust-best.

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    let raw_n = if args.len() > 1usize { args[1usize].try_parse_usize().unwrap_or(256usize) } else { 256usize }
    let n = raw_n / 64usize * 64usize
    assert(n > 0usize)

    var a = List[f64].with_capacity(n * n)
    var b = List[f64].with_capacity(n * n)
    var c = List[f64].with_capacity(n * n)
    for i in 0..n {
        for j in 0..n {
            a.push(((i * 131usize + j * 7usize) % 100usize).to_f64() * 0.01)
            b.push(((i * 17usize + j * 31usize) % 100usize).to_f64() * 0.01)
            c.push(0.0)
        }
    }

    var work = List[f64].new()
    matmul_add(n, n, n, a.as_slice(), n, b.as_slice(), n, c.as_slice_mut(), n, &work)

    var total = 0.0
    var trace = 0.0
    for i in 0..n {
        trace += c[i * n + i]
        let row = i * n
        for j in 0..n {
            total += c[row + j]
        }
    }
    io.println(f"{total:.6} {trace:.6}".to_string().as_str())
}
