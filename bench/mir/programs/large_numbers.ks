fn product(a: u64, b: u64) -> u128 { a.to_u128() * b.to_u128() }
fn high(a: u128) -> u64 { (a >> 64u128).wrapping_to_u64() }
fn large() -> u128 { 340282366920938463463374607431768211455 - 1 }
fn low_enough(a: i128) -> bool { a < -170141183460469231731687303715884105727 }
fn mixed(a: u64) -> u64 {
    var h = a
    h = (h ^ (h >> 30u64)).wrapping_mul(0xbf58476d1ce4e5b9)
    h = (h ^ (h >> 27u64)).wrapping_mul(0x94d049bb133111eb)
    h ^ (h >> 31u64)
}
fn main() {
    let io = BlockingIo.new()
    let p = product(0xFFFF_FFFF_FFFF_FFFF, 0xFFFF_FFFF_FFFF_FFF1)
    io.println(f"{p} {high(p)} {large()}")
    io.println(f"{low_enough(5)} {mixed(1)} {mixed(2)}")
}
