// What depends on the system and the CPU that a program is made for. Nothing else in `code` asks for it. Now this is Windows on x86-64.

pub comptime let TRIPLE: Str = "x86_64-w64-windows-gnu"
pub comptime let DATA_LAYOUT: Str = "e-m:w-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128"

// The other CPUs that `--target-cpu` knows.
pub comptime let CPUS: Array[Str, 4] = ["x86-64", "x86-64-v2", "x86-64-v3", "x86-64-v4"]

// The bytes of a cache line.
pub comptime let CACHE_LINE: u32 = 64
// The largest vector that a copy of an `enum` uses.
pub comptime let MOST_COPIED: u32 = 64
// A result of more bytes, or of more numbers, goes to memory that the caller has.
pub comptime let MOST_RETURNED: u32 = 16
pub comptime let MOST_RETURNED_NUMBERS: u32 = 4

// What the program says to the system: its texts for the system are UTF-8, whatever Windows has set. Without it a path or an argument that is not
// ASCII is another one for `fopen`, `getenv` and `main`. It is a table of resources with one entry, a manifest, in the format of PE files. The
// linker puts it next to those of other objects.
pub comptime let MANIFEST: Str = "module asm \".section .rsrc,\\22dr\\22\"
module asm \".p2align 3\"
module asm \".long 0, 0, 0, 0x10000, 24, 0x80000018\"
module asm \".long 0, 0, 0, 0x10000, 1, 0x80000030\"
module asm \".long 0, 0, 0, 0x10000, 1033, 72\"
module asm \".rva .Lks_manifest\"
module asm \".long .Lks_manifest_end - .Lks_manifest, 0, 0\"
module asm \".Lks_manifest:\"
module asm \".ascii \\22<assembly xmlns='urn:schemas-microsoft-com:asm.v1' manifestVersion='1.0'><application xmlns='urn:schemas-microsoft-com:asm.v3'><windowsSettings><activeCodePage xmlns='http://schemas.microsoft.com/SMI/2019/WindowsSettings'>UTF-8</activeCodePage></windowsSettings></application></assembly>\\22\"
module asm \".Lks_manifest_end:\"
module asm \".p2align 3\"
"

// Whether the features of a CPU have one of them.
pub fn has(features: Str, name: Str) -> bool {
    var from = 0usize
    let all = features.as_bytes()
    let wanted = name.as_bytes()
    for i in 0..all.len() + 1 {
        if i < all.len() && all[checked i] != ','.to_u32().wrapping_to_u8() { continue }
        if i - from == wanted.len() + 1 && all[checked from] == '+'.to_u32().wrapping_to_u8() && all[checked from + 1..i] == wanted { return true }
        from = i + 1
    }
    false
}
