// Loops where two indices meet: some get a compare that says how many rounds there are at most, and none may stop the program.
fn turn(inout a: Array[u8, 16], k: usize) requires k < 16usize {
    var lo = 0usize
    var hi = k
    while lo < hi {
        let t = a[lo]
        a[lo] = a[hi]
        a[hi] = t
        lo += 1
        hi -= 1
    }
}

fn odd(inout a: Array[u8, 7], k: usize) requires k < 7usize {
    var lo = 0usize
    var hi = k
    while lo < hi {
        let t = a[checked lo]
        a[checked lo] = a[checked hi]
        a[checked hi] = t
        lo += 1
        hi -= 1
    }
}

// It may go out before it looks at `hi`, which starts outside of the array.
fn goes_out(a: Array[u8, 4], k: usize) -> usize {
    var lo = 0usize
    var hi = k
    while lo < hi {
        if lo == 3 { return lo }
        if hi < 4 && a[hi] == 9 { return hi }
        lo += 1
        hi -= 1
    }
    lo
}

// Not one step in each round.
fn uneven(a: Array[u8, 8], k: usize) -> usize requires k < 8usize {
    var lo = 0usize
    var hi = k
    var all = 0usize
    while lo < hi {
        all += a[hi].to_usize()
        if all % 2 == 0 { hi -= 1 }
        lo += 1
    }
    all + lo
}

fn from_one(a: Array[u8, 8], k: usize) -> usize requires k < 8usize {
    var lo = 1usize
    var hi = k
    var all = 0usize
    while lo < hi {
        all += a[hi].to_usize() * lo
        lo += 1
        hi -= 1
    }
    all + lo
}

fn main() {
    let io = BlockingIo.new()
    var a: Array[u8, 16] = Array.filled(0u8)
    for i in 0..16 { a[i] = i.wrapping_to_u8() }
    for k in 0..16usize {
        turn(&a, k)
        for x in a[..] { io.print(f"{x} ") }
        io.println("")
    }
    var b: Array[u8, 7] = [1u8, 2, 3, 4, 5, 6, 7]
    for k in 0..7usize {
        odd(&b, k)
        for x in b[..] { io.print(f"{x} ") }
        io.println("")
    }
    let c = [1u8, 2, 3, 4]
    let d = [1u8, 2, 3, 4, 5, 6, 7, 8]
    for k in 0..9usize { io.println(f"{goes_out(c, k * 3)}") }
    for k in 0..8usize { io.println(f"{uneven(d, k)} {from_one(d, k)}") }
}
