@derive(Copy)
enum Way { Left, Right(i64) }
fn go(w: Way, n: i64) -> i64 { match w { Way.Left => n, Way.Right(0) => { assert(n > 5)
            1 }, Way.Right(k) => n / checked k } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{go(Way.Left, 1)} {go(Way.Right(2), 9)} {go(Way.Right(0), 6)}")
    io.println(f"{go(Way.Right(0), 5)}")
}
