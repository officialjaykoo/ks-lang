// A loop over a list that is too short does all that comes before the element that is not there, and stops at that. The largest index of
// `wide` is too large for a `usize`.
fn fill(inout xs: List[i64], n: usize, m: usize, io: Io) {
    for i in 0..n {
        for j in 0..m {
            xs[checked i * m + j] = (i + j).wrapping_to_i64()
            if j == 0 { io.println(f"row {i}") }
        }
    }
}

fn wide(xs: List[i64], n: usize, m: usize) -> i64 {
    var all = 0
    for i in 0..n {
        for j in 0..m {
            if i * m + j >= xs.len() { return all }
            all += xs[checked i * m + j]
        }
    }
    all
}

fn main() {
    let io = BlockingIo.new()
    var xs = List[i64].filled(11, 1)
    io.println(f"{wide(xs, 1 << 40, 1 << 40)} {wide(xs, 3, 4)}")
    fill(&xs, 2, 5, io)
    fill(&xs, 3, 4, io)
}
