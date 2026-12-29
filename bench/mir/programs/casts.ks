fn narrow(a: i64) -> i32 { a.wrapping_to_i8().to_i32() + a.wrapping_to_u8().to_i32() }
fn cut(a: f64) -> i64 { a.truncated_to_i64() }
fn fits(a: i64) -> Option[u8] { a.try_to_u8() }
fn letter(a: u8) -> char { a.to_char() }
fn code(c: char) -> u32 { c.to_u32() + 1 }
fn wide(a: u8) -> usize { a.to_usize() * 1000 }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{narrow(200)} {narrow(-1)} {cut(-2.9)} {cut(1e30)}")
    io.println(f"{fits(255).unwrap_or(1)} {fits(256).unwrap_or(1)} {letter(65)} {code('z')} {wide(255)}")
}
