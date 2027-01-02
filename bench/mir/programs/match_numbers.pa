fn small(n: i64) -> i64 { match n { 0 => 10, 1 => 20, -1 => 30, 7 => 40, _ => n * 2 } }
fn byte(b: u8) -> i64 { match b { 255 => 1, 128 => 2, 0 => 3, _ => 0 } }
fn signed(b: i8) -> i64 { match b { -128 => 1, 127 => 2, -1 => 3, _ => 0 } }
fn wide(n: u128) -> i64 { match n { 5 => 1, 9223372036854775807 => 2, _ => 0 } }
fn low(n: i128) -> i64 { match n { -5 => 1, -9223372036854775807 => 2, 5 => 3, _ => 0 } }
fn letter(c: char) -> i64 { match c { 'a' => 1, 'é' => 2, '\n' => 3, _ => 4 } }
fn truth(b: bool) -> i64 { match b { true => 5, false => 6 } }
fn other(b: bool) -> i64 { match b { false => 7, _ => 8 } }
fn twice(n: i64) -> i64 { match n { 1 => 1, 2 => 2, k => match k % 3 { 0 => k, 1 => -k, _ => 0 } } }
fn only(n: i64) -> i64 { match n { k => k + 1 } }
fn main() {
    let io = BlockingIo.new()
    io.println(f"{small(0)} {small(1)} {small(-1)} {small(7)} {small(8)}")
    io.println(f"{byte(255)} {byte(128)} {byte(0)} {byte(127)} {signed(-128)} {signed(127)} {signed(-1)} {signed(0)}")
    io.println(f"{wide(5)} {wide(9223372036854775807)} {wide(18446744073709551621)} {low(-5)} {low(-9223372036854775807)} {low(5)} {low(18446744073709551611)}")
    io.println(f"{letter('a')} {letter('é')} {letter('\n')} {letter('z')} {truth(true)} {truth(false)} {other(true)} {other(false)}")
    io.println(f"{twice(1)} {twice(2)} {twice(3)} {twice(4)} {twice(5)} {only(4)}")
}
