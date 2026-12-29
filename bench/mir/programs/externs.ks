extern "C" fn labs(x: i32) -> i32
extern "C" fn toupper(c: i32) -> i32
fn upper(b: u8) -> u8 { unsafe { toupper(b.to_i32()) }.wrapping_to_u8() }
fn far(a: i32, b: i32) -> i32 { unsafe { labs(a - b) } }
@cold
fn rare(n: i64) -> i64 { n * 3 }
fn usual(n: i64) -> i64 { if n > 1000 { cold_path()
        rare(n) } else { n + 1 } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{upper(97)} {far(3, 10)} {usual(5)} {usual(5000)}")
}
