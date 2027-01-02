// The length of an array is part of its type, and each instance has its own.

fn yes_last(a: Array[i64, 8]) -> i64 { a[checked 7] }

fn yes_below(a: Array[i64, 8], i: usize) -> i64 { if i < 8 { a[checked i] } else { 0 } }

fn no_below(a: Array[i64, 8], i: usize) -> i64 { if i < 9 { a[checked i] } else { 0 } }

fn yes_of_two(a: Array[i64, 8], b: Array[i64, 7], i: usize) -> i64 { if i < 7 { a[checked i] + b[checked i] } else { 0 } }

fn no_of_two(a: Array[i64, 8], b: Array[i64, 7], i: usize) -> i64 { if i < 8 { b[checked i] } else { 0 } }

fn at[comptime N: usize](a: Array[i64, N], i: usize) -> i64 { if i < 5 { a[checked i] } else { 0 } }

fn main() {
    let io = BlockingIo.new()
    let a: Array[i64, 8] = Array.filled(3)
    let b: Array[i64, 7] = Array.filled(4)
    let c: Array[i64, 4] = Array.filled(1)
    let d: Array[i64, 5] = Array.filled(1)
    io.println(f"{yes_last(a)} {yes_below(a, 7)} {no_below(a, 7)} {yes_of_two(a, b, 6)} {no_of_two(a, b, 6)}")
    io.println(f"{at(a, 4)} {at(c, 3)} {at(d, 4)}")
}
