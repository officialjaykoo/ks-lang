// Math for single numbers, and arithmetic that gives `None` instead of a number that wrapped.

// `if` in the form that LLVM makes one instruction of, also for many numbers at once.
impl i8 {
    /// The smaller one.
    pub fn min(self, other: i8) -> i8 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: i8) -> i8 { if other > self { other } else { self } }
    /// Without its sign. The smallest number has no positive one and stays as it is.
    pub fn abs(self) -> i8 { if self < 0i8 { -self } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> i8 {
        var (made, base, left) = (1i8, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: i8) -> Option[i8] { (self.to_i64() + rhs.to_i64()).try_to_i8() }
    /// The same for `-`.
    pub fn try_sub(self, rhs: i8) -> Option[i8] { (self.to_i64() - rhs.to_i64()).try_to_i8() }
    /// The same for `*`.
    pub fn try_mul(self, rhs: i8) -> Option[i8] { (self.to_i64() * rhs.to_i64()).try_to_i8() }
}

impl i16 {
    /// The smaller one.
    pub fn min(self, other: i16) -> i16 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: i16) -> i16 { if other > self { other } else { self } }
    /// Without its sign. The smallest number has no positive one and stays as it is.
    pub fn abs(self) -> i16 { if self < 0i16 { -self } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> i16 {
        var (made, base, left) = (1i16, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: i16) -> Option[i16] { (self.to_i64() + rhs.to_i64()).try_to_i16() }
    /// The same for `-`.
    pub fn try_sub(self, rhs: i16) -> Option[i16] { (self.to_i64() - rhs.to_i64()).try_to_i16() }
    /// The same for `*`.
    pub fn try_mul(self, rhs: i16) -> Option[i16] { (self.to_i64() * rhs.to_i64()).try_to_i16() }
}

impl i32 {
    /// The smaller one.
    pub fn min(self, other: i32) -> i32 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: i32) -> i32 { if other > self { other } else { self } }
    /// Without its sign. The smallest number has no positive one and stays as it is.
    pub fn abs(self) -> i32 { if self < 0i32 { -self } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> i32 {
        var (made, base, left) = (1i32, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: i32) -> Option[i32] { (self.to_i64() + rhs.to_i64()).try_to_i32() }
    /// The same for `-`.
    pub fn try_sub(self, rhs: i32) -> Option[i32] { (self.to_i64() - rhs.to_i64()).try_to_i32() }
    /// The same for `*`.
    pub fn try_mul(self, rhs: i32) -> Option[i32] { (self.to_i64() * rhs.to_i64()).try_to_i32() }
}

impl i64 {
    /// The smaller one.
    pub fn min(self, other: i64) -> i64 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: i64) -> i64 { if other > self { other } else { self } }
    /// Without its sign. The smallest number has no positive one and stays as it is.
    pub fn abs(self) -> i64 { if self < 0i64 { -self } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> i64 {
        var (made, base, left) = (1i64, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: i64) -> Option[i64] {
        let sum = self + rhs
        // Both have the sign that the sum does not have.
        if (self ^ sum) & (rhs ^ sum) < 0i64 { None } else { Some(sum) }
    }
    /// The same for `-`.
    pub fn try_sub(self, rhs: i64) -> Option[i64] {
        let made = self - rhs
        if (self ^ rhs) & (self ^ made) < 0i64 { None } else { Some(made) }
    }
    /// The same for `*`.
    pub fn try_mul(self, rhs: i64) -> Option[i64] { (self.to_i128() * rhs.to_i128()).try_to_i64() }
}

impl isize {
    /// The smaller one.
    pub fn min(self, other: isize) -> isize { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: isize) -> isize { if other > self { other } else { self } }
    /// Without its sign. The smallest number has no positive one and stays as it is.
    pub fn abs(self) -> isize { if self < 0isize { -self } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> isize {
        var (made, base, left) = (1isize, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: isize) -> Option[isize] {
        let sum = self + rhs
        // Both have the sign that the sum does not have.
        if (self ^ sum) & (rhs ^ sum) < 0isize { None } else { Some(sum) }
    }
    /// The same for `-`.
    pub fn try_sub(self, rhs: isize) -> Option[isize] {
        let made = self - rhs
        if (self ^ rhs) & (self ^ made) < 0isize { None } else { Some(made) }
    }
    /// The same for `*`.
    pub fn try_mul(self, rhs: isize) -> Option[isize] { (self.to_i128() * rhs.to_i128()).try_to_isize() }
}

impl u8 {
    /// The smaller one.
    pub fn min(self, other: u8) -> u8 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: u8) -> u8 { if other > self { other } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> u8 {
        var (made, base, left) = (1u8, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: u8) -> Option[u8] { (self.to_u64() + rhs.to_u64()).try_to_u8() }
    /// The same for `-`.
    pub fn try_sub(self, rhs: u8) -> Option[u8] { if self < rhs { None } else { Some(self - rhs) } }
    /// The same for `*`.
    pub fn try_mul(self, rhs: u8) -> Option[u8] { (self.to_u64() * rhs.to_u64()).try_to_u8() }
}

impl u16 {
    /// The smaller one.
    pub fn min(self, other: u16) -> u16 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: u16) -> u16 { if other > self { other } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> u16 {
        var (made, base, left) = (1u16, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: u16) -> Option[u16] { (self.to_u64() + rhs.to_u64()).try_to_u16() }
    /// The same for `-`.
    pub fn try_sub(self, rhs: u16) -> Option[u16] { if self < rhs { None } else { Some(self - rhs) } }
    /// The same for `*`.
    pub fn try_mul(self, rhs: u16) -> Option[u16] { (self.to_u64() * rhs.to_u64()).try_to_u16() }
}

impl u32 {
    /// The smaller one.
    pub fn min(self, other: u32) -> u32 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: u32) -> u32 { if other > self { other } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> u32 {
        var (made, base, left) = (1u32, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: u32) -> Option[u32] { (self.to_u64() + rhs.to_u64()).try_to_u32() }
    /// The same for `-`.
    pub fn try_sub(self, rhs: u32) -> Option[u32] { if self < rhs { None } else { Some(self - rhs) } }
    /// The same for `*`.
    pub fn try_mul(self, rhs: u32) -> Option[u32] { (self.to_u64() * rhs.to_u64()).try_to_u32() }
}

impl u64 {
    /// The smaller one.
    pub fn min(self, other: u64) -> u64 { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: u64) -> u64 { if other > self { other } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> u64 {
        var (made, base, left) = (1u64, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: u64) -> Option[u64] {
        let sum = self + rhs
        if sum < self { None } else { Some(sum) }
    }
    /// The same for `-`.
    pub fn try_sub(self, rhs: u64) -> Option[u64] { if self < rhs { None } else { Some(self - rhs) } }
    /// The same for `*`.
    pub fn try_mul(self, rhs: u64) -> Option[u64] { (self.to_u128() * rhs.to_u128()).try_to_u64() }
}

impl usize {
    /// The smaller one.
    pub fn min(self, other: usize) -> usize { if other < self { other } else { self } }
    /// The larger one.
    pub fn max(self, other: usize) -> usize { if other > self { other } else { self } }
    /// `self` times itself, `exp` times in all; 1 for 0. It wraps as `*` does.
    pub fn pow(self, exp: u32) -> usize {
        var (made, base, left) = (1usize, self, exp)
        while left != 0u32 {
            if left & 1u32 != 0u32 { made = made * base }
            base = base * base
            left = left >> 1u32
        }
        made
    }
    /// `self + rhs`, or `None` if that does not fit.
    pub fn try_add(self, rhs: usize) -> Option[usize] {
        let sum = self + rhs
        if sum < self { None } else { Some(sum) }
    }
    /// The same for `-`.
    pub fn try_sub(self, rhs: usize) -> Option[usize] { if self < rhs { None } else { Some(self - rhs) } }
    /// The same for `*`.
    pub fn try_mul(self, rhs: usize) -> Option[usize] { (self.to_u128() * rhs.to_u128()).try_to_usize() }
}

// LLVM makes an instruction or two of the first four. The others come from the C library of the system: `Platform.imported`
// in `compiler/code/target.ks`.
extern "C" fn fmin(x: f64, y: f64) -> f64
extern "C" fn fmax(x: f64, y: f64) -> f64
extern "C" fn fminf(x: f32, y: f32) -> f32
extern "C" fn fmaxf(x: f32, y: f32) -> f32
extern "C" fn sin(x: f64) -> f64
extern "C" fn cos(x: f64) -> f64
extern "C" fn exp(x: f64) -> f64
extern "C" fn log(x: f64) -> f64
extern "C" fn pow(x: f64, y: f64) -> f64
extern "C" fn sinf(x: f32) -> f32
extern "C" fn cosf(x: f32) -> f32
extern "C" fn expf(x: f32) -> f32
extern "C" fn logf(x: f32) -> f32
extern "C" fn powf(x: f32, y: f32) -> f32

impl f64 {
    /// The smaller one. A number wins over a NaN.
    pub fn min(self, other: f64) -> f64 { unsafe { fmin(self, other) } }
    /// The larger one. A number wins over a NaN.
    pub fn max(self, other: f64) -> f64 { unsafe { fmax(self, other) } }
    /// Without its sign.
    pub fn abs(self) -> f64 { Simd[f64, 2].splat(self).abs().get(0) }
    /// The next whole number that is not above it.
    pub fn floor(self) -> f64 { Simd[f64, 2].splat(self).floor().get(0) }
    /// The next whole number that is not below it.
    pub fn ceil(self) -> f64 { Simd[f64, 2].splat(self).ceil().get(0) }
    /// The nearest whole number; a half goes away from zero.
    pub fn round(self) -> f64 { Simd[f64, 2].splat(self).round().get(0) }
    /// The sine of an angle in radians.
    pub fn sin(self) -> f64 { unsafe { sin(self) } }
    /// The cosine of an angle in radians.
    pub fn cos(self) -> f64 { unsafe { cos(self) } }
    /// The number e to the power of it.
    pub fn exp(self) -> f64 { unsafe { exp(self) } }
    /// Its natural logarithm: minus infinity for 0, NaN below.
    pub fn log(self) -> f64 { unsafe { log(self) } }
    /// `self` to the power of `exp`.
    pub fn pow(self, exp: f64) -> f64 {
        // LLVM leaves a call here, also if it knows the 2.
        if exp == 2.0 { return self * self }
        unsafe { pow(self, exp) }
    }
}

impl f32 {
    /// The smaller one. A number wins over a NaN.
    pub fn min(self, other: f32) -> f32 { unsafe { fminf(self, other) } }
    /// The larger one. A number wins over a NaN.
    pub fn max(self, other: f32) -> f32 { unsafe { fmaxf(self, other) } }
    /// Without its sign.
    pub fn abs(self) -> f32 { Simd[f32, 4].splat(self).abs().get(0) }
    /// The next whole number that is not above it.
    pub fn floor(self) -> f32 { Simd[f32, 4].splat(self).floor().get(0) }
    /// The next whole number that is not below it.
    pub fn ceil(self) -> f32 { Simd[f32, 4].splat(self).ceil().get(0) }
    /// The nearest whole number; a half goes away from zero.
    pub fn round(self) -> f32 { Simd[f32, 4].splat(self).round().get(0) }
    /// The sine of an angle in radians.
    pub fn sin(self) -> f32 { unsafe { sinf(self) } }
    /// The cosine of an angle in radians.
    pub fn cos(self) -> f32 { unsafe { cosf(self) } }
    /// The number e to the power of it.
    pub fn exp(self) -> f32 { unsafe { expf(self) } }
    /// Its natural logarithm: minus infinity for 0, NaN below.
    pub fn log(self) -> f32 { unsafe { logf(self) } }
    /// `self` to the power of `exp`.
    pub fn pow(self, exp: f32) -> f32 {
        // LLVM leaves a call here, also if it knows the 2.
        if exp == 2.0f32 { return self * self }
        unsafe { powf(self, exp) }
    }
}
