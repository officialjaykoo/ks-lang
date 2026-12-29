fn signed(a: i64, b: i64) -> i64 { (a / checked b) * 100 + a % checked b - -a }
fn bits(a: u32, b: u32) -> u32 { ((a & b) | (a ^ 0xF0)) << 3u32 >> 1u32 }
fn small(a: u8, b: i8) -> i32 { a.wrapping_mul(b.wrapping_to_u8()).to_i32() - b.to_i32() }
fn flipped(a: u16) -> u16 { !a }
fn less(a: i32, b: i32) -> bool { a < b && !(a == b) || a > 100 }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{signed(17, 5)} {signed(-17, 5)} {signed(17, -5)}")
    io.println(f"{bits(0xABCD, 0x1234)} {bits(7, 9)}")
    io.println(f"{small(200, -3)} {small(3, 7)} {flipped(5)}")
    io.println(f"{less(1, 2)} {less(2, 2)} {less(200, 1)}")
}
