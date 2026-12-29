// Instances share their code, but a number of another type has another range, and wraps elsewhere.

trait Small {
    fn number(self) -> usize
}

impl Small for u8 { fn number(self) -> usize { self.to_usize() } }

impl Small for u16 { fn number(self) -> usize { self.to_usize() } }

impl Small for u32 { fn number(self) -> usize { self.to_usize() } }

type Of[T] {
    at: T,
}

// Proven for `u8`, and not for the others.
fn in_table(x: u8, all: Array[i64, 256]) -> i64 { all[checked x.to_usize()] }

fn no_table_u16(x: u16, all: Array[i64, 256]) -> i64 { all[checked x.to_usize()] }

fn no_table_u32(x: u32, all: Array[i64, 256]) -> i64 { all[checked x.to_usize()] }

fn get[T: Copy, comptime N: usize](xs: Array[T, N], i: usize) -> T { xs[checked i & 15] }

fn last[T: Copy](xs: List[T], other: T) -> T { if xs.len() > 1 { xs[checked xs.len() - 2] } else { other } }

fn half[T: Copy, comptime N: usize](xs: Array[T, N], i: usize) -> T { xs[checked N / 2 + (i & 1)] }

fn main() {
    let io = BlockingIo.new()
    let all: Array[i64, 256] = Array.filled(2)
    let a: Array[u8, 16] = Array.filled(1)
    let b: Array[u32, 15] = Array.filled(1)
    let c: Array[u8, 2] = Array.filled(1)
    let d: Array[u8, 3] = Array.filled(1)
    io.println(f"{in_table(255, all)} {no_table_u16(255, all)} {no_table_u32(255, all)} {get(a, 15)} {get(b, 14)} {half(c, 0)} {half(d, 1)}")
    io.println(f"{last(List[u8].filled(3, 1), 0)} {last(List[i64].filled(3, 1), 0)} {Of(at: 3u8).at.number()} {Of(at: 3u16).at.number()} {Of(at: 3u32).at.number()}")
}
