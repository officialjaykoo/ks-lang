@derive(Copy, Eq)
enum State { Start, Word, Space, Digit, End }
fn count(s: Str) -> (i64, i64, i64) {
    let bytes = s.as_bytes()
    var (i, words, digits, spaces) = (0usize, 0, 0, 0)
    var state = State.Start
    loop {
        match state {
            State.Start => { state = if i >= bytes.len() { State.End } else if bytes[i] == 32 { State.Space } else if bytes[i] >= 48 && bytes[i] <= 57 { State.Digit } else { State.Word } }
            State.Word => {
                words += 1
                while i < bytes.len() && bytes[i] != 32 { i += 1 }
                state = State.Start
            }
            State.Space => {
                spaces += 1
                i += 1
                state = State.Start
            }
            State.Digit => {
                digits += 1
                i += 1
                state = State.Start
            }
            State.End => break,
        }
    }
    (words, digits, spaces)
}
fn numbers(n: i64) -> i64 {
    var (state, steps, x) = (0, 0, n)
    while steps < 1000 {
        steps += 1
        match state {
            0 => { state = if x % 2 == 0 { 1 } else { 2 } }
            1 => { x /= 2
                state = 3 }
            2 => { x = 3 * x + 1
                state = 0 }
            _ => { if x == 1 { return steps }
                state = 0 }
        }
    }
    - 1
}
fn main() {
    let io = BlockingIo.new()
    let r = count("one 22 three  4x")
    io.println(f"{r.0} {r.1} {r.2} {numbers(7)} {numbers(1)} {numbers(64)}")
}
