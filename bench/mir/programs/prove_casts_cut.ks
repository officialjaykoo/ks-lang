// Casts that cut bits: the number is only the same if it fits, and else smaller.

fn yes_cut(xs: List[i64], i: usize) -> i64 { if i < xs.len() { xs[checked i.wrapping_to_u8().to_usize()] } else { 0 } }

fn no_uncut(xs: List[i64], i: usize) -> i64 { if i.wrapping_to_u8().to_usize() < xs.len() { xs[checked i] } else { 0 } }

fn hard_fits(xs: List[i64], i: usize) -> i64 {
    let small = i.wrapping_to_u32()
    if i <= 4294967295 && small.to_usize() < xs.len() { xs[checked i] } else { 0 }
}

fn no_fits(xs: List[i64], i: usize) -> i64 {
    let small = i.wrapping_to_u32()
    if i <= 4294967296 && small.to_usize() < xs.len() { xs[checked i] } else { 0 }
}

fn yes_byte(b: u8, all: Array[i64, 256]) -> i64 { all[checked b.to_usize()] }

fn no_byte(b: u8, all: Array[i64, 255]) -> i64 { all[checked b.to_usize()] }

fn no_two_bytes(b: u16, all: Array[i64, 256]) -> i64 { all[checked b.to_usize()] }

fn yes_two_bytes_cut(b: u16, all: Array[i64, 256]) -> i64 { all[checked b.wrapping_to_u8().to_usize()] }

fn main() {
    let io = BlockingIo.new()
    let xs = List[i64].filled(6, 3)
    let all: Array[i64, 256] = Array.filled(2)
    let less: Array[i64, 255] = Array.filled(1)
    io.println(f"{yes_cut(xs, 5)} {no_uncut(xs, 5)} {hard_fits(xs, 5)} {no_fits(xs, 5)} {yes_byte(255, all)} {no_byte(254, less)} {no_two_bytes(255, all)} {yes_two_bytes_cut(65535, all)}")
}
