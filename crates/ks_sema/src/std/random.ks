// Random numbers: xoshiro256++ of David Blackman and Sebastiano Vigna, which starts from splitmix64, as in Rust's `SmallRng`.

/// A generator of random numbers. The same seed gives the same numbers, on each system. Not for passwords and keys: what comes next can be
/// computed from what came before. For these there is `io.fill_random`.
pub type Random {
    a: u64,
    b: u64,
    c: u64,
    d: u64,
}

fn __turned_left(x: u64, by: u64) -> u64 { (x << by) | (x >> (64u64 - by)) }

fn __seed_step(inout x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15u64)
    var z = x
    z = (z ^ (z >> 30u64)).wrapping_mul(0xBF58_476D_1CE4_E5B9u64)
    z = (z ^ (z >> 27u64)).wrapping_mul(0x94D0_49BB_1331_11EBu64)
    z ^ (z >> 31u64)
}

impl Random {
    /// With `io.random_seed()`, other numbers in each run.
    pub fn new(seed: u64) -> Random {
        var x = seed
        let a = __seed_step(&x)
        let b = __seed_step(&x)
        let c = __seed_step(&x)
        let d = __seed_step(&x)
        Random(a: a, b: b, c: c, d: d)
    }

    pub fn next_u64(inout self) -> u64 {
        let made = __turned_left(self.a.wrapping_add(self.d), 23u64).wrapping_add(self.a)
        let t = self.b << 17u64
        self.c = self.c ^ self.a
        self.d = self.d ^ self.b
        self.b = self.b ^ self.c
        self.a = self.a ^ self.d
        self.c = self.c ^ t
        self.d = __turned_left(self.d, 45u64)
        made
    }

    /// From 0 on, below 1.
    pub fn next_f64(inout self) -> f64 { (self.next_u64() >> 11u64).to_f64() * 1.1102230246251565e-16 }

    pub fn next_bool(inout self) -> bool { self.next_u64() >> 63u64 == 1u64 }

    /// From 0 on, below `n`, each with the same chance. After Daniel Lemire: a product instead of a division.
    pub fn next_below(inout self, n: u64) -> u64 requires n != 0 {
        var wide = self.next_u64().to_u128() * n.to_u128()
        if wide.wrapping_to_u64() < n {
            let least = 0u64.wrapping_sub(n) % n
            while wide.wrapping_to_u64() < least { wide = self.next_u64().to_u128() * n.to_u128() }
        }
        (wide >> 64u128).wrapping_to_u64()
    }

    /// An index in a list of this length.
    pub fn next_index(inout self, len: usize) -> usize requires len != 0 {
        let n = len.to_u64()
        if n == 0u64 { 0usize } else { self.next_below(n).to_usize() }
    }

    /// From `low` on, below `high`, or `low` if there is nothing between them.
    pub fn next_between(inout self, low: i64, high: i64) -> i64 {
        let n = high.wrapping_sub(low).wrapping_to_u64()
        if high <= low || n == 0u64 { low } else { low.wrapping_add(self.next_below(n).wrapping_to_i64()) }
    }

    /// Puts the elements in a random order, each order with the same chance.
    pub fn shuffle[T](inout self, all: SliceMut[T]) {
        var left = all.len()
        while left > 1usize {
            let at = self.next_index(left)
            left -= 1usize
            if at != left {
                let p = all.as_ptr()
                let last = __ptr_read[T](p, left)
                __ptr_copy_nonoverlapping[T](__ptr_offset[T](p, at), __ptr_offset[T](p, left), 1usize)
                __ptr_write[T](p, at, move last)
            }
        }
    }
}

impl Clone for Random {
    fn clone(self) -> Random { Random(a: self.a, b: self.b, c: self.c, d: self.d) }
}
