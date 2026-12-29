// A `match` on a state in a loop: where the next state is known, the program goes there at once.

@derive(Copy, Eq)
enum State { Start, Word, Space, Done }

fn words(text: Str) -> usize {
    let bytes = text.as_bytes()
    var (state, i, count) = (State.Start, 0usize, 0usize)
    loop {
        match state {
            State.Start => { state = if i < bytes.len() && bytes[checked i] == 32 { State.Space } else { State.Word } }
            State.Word => {
                count += 1
                while i < bytes.len() && bytes[i] != 32 { i += 1 }
                state = State.Space
            }
            State.Space => {
                while i < bytes.len() && bytes[i] == 32 { i += 1 }
                if i == bytes.len() { state = State.Done } else { state = State.Word }
            }
            State.Done => return count,
        }
    }
}

// Negative numbers, a wildcard, and a state that is another one by the time that it is looked at.
fn numbers(n: i64) -> i64 {
    var (state, sum, left) = (-1i32, 0i64, n)
    while left > 0 {
        left -= 1
        match state {
            -1 => {
                sum += 1
                state = 300
            }
            300 => {
                sum += 10
                state = -7
                if left % 3 == 0 { state = 5 }
            }
            5 => {
                sum += 100
                state = -1
            }
            _ => {
                sum += 1000
                state = -1
            }
        }
    }
    sum
}

fn letters(n: usize) -> u64 {
    var (state, sum) = ('a', 0u64)
    for i in 0..n {
        match state {
            'a' => { state = 'é' }
            'é' => {
                sum += i.to_u64()
                state = 'z'
            }
            _ => { state = 'a' }
        }
    }
    sum
}

fn wide(n: usize) -> u64 {
    var (state, sum) = (0u8, 0u64)
    var i = 0usize
    loop {
        match state {
            0 => {
                i += 1
                state = 255
            }
            255 => {
                sum += 2
                state = if i > n { 7 } else { 0 }
            }
            7 => return sum,
            _ => return 0,
        }
    }
}

fn main() {
    let io = BlockingIo.new()
    io.println(f"{words(\"  one two   three \")} {words(\"\")} {words(\"a\")}")
    io.println(f"{numbers(17)} {letters(20)} {wide(9)}")
}
