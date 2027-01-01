// Platform-dependent C types for Linux ARM64 (LP64: `long` is 64 bits, `char` is unsigned).

/// C `long` (32-bit signed integer on Windows, 64-bit on Linux).
@c
@derive(Copy, Eq)
pub type CLong {
    pub value: i64,
}

impl CLong {
    pub fn from_i32(x: i32) -> CLong { CLong(value: x.to_i64()) }
    pub fn from_i64(x: i64) -> CLong { CLong(value: x) }
    pub fn to_i32(self) -> i32 { self.value.wrapping_to_i32() }
    pub fn to_i64(self) -> i64 { self.value }
}

/// C `unsigned long` (32-bit unsigned integer on Windows, 64-bit on Linux).
@c
@derive(Copy, Eq)
pub type CULong {
    pub value: u64,
}

impl CULong {
    pub fn from_u32(x: u32) -> CULong { CULong(value: x.to_u64()) }
    pub fn from_u64(x: u64) -> CULong { CULong(value: x) }
    pub fn to_u32(self) -> u32 { self.value.wrapping_to_u32() }
    pub fn to_u64(self) -> u64 { self.value }
}

/// C `char` (signed on x86-64 Windows/Linux, unsigned on ARM64 Linux).
@c
@derive(Copy, Eq)
pub type CChar {
    pub value: u8,
}

impl CChar {
    pub fn from_i8(x: i8) -> CChar { CChar(value: x.wrapping_to_u8()) }
    pub fn from_u8(x: u8) -> CChar { CChar(value: x) }
    pub fn to_i8(self) -> i8 { self.value.wrapping_to_i8() }
    pub fn to_u8(self) -> u8 { self.value }
}
