# Bytes by kind

Tables for bytes: replace each one, or find those of a kind.

| Task | Fastest way |
|---|---|
| replace bytes by a formula, such as to upper case | a plain `for` over `as_slice_mut()`; the compiler vectorizes it |
| replace bytes by a table | `map_bytes(TABLE)`, and `reverse_map_bytes` to turn the order around too |
| count or find bytes of a few kinds | two tables of 16 entries, as in `count_marks` |

- **Measured**, 600 KB of JSON: `map_bytes` **60x** a loop with `TABLE[b.to_usize()]`, but only **0.8x** the plain formula `if b >= 97 && b <= 122 { b - 32 } else { b }`. `count_marks` **8.6x** a loop with `==` and `||`, **16x** one with `match`.
- **Not** for texts of a few bytes.

```pado
// One entry for each byte, made by the compiler.
fn upper_table() -> Array[u8, 256] {
    var t: Array[u8, 256] = Array.filled(0u8)
    for i in 0..256 {
        let b = i.wrapping_to_u8()
        t[i] = if b >= 97 && b <= 122 { b - 32 } else { b }
    }
    t
}
comptime let UPPER: Array[u8, 256] = upper_table()

fn to_upper(inout text: Bytes) {
    text.as_slice_mut().map_bytes(UPPER)
}

// How many bytes are one of `, : [ ] { }`. A byte is in the class if the entries for its low and its high 4 bits share a bit.
fn count_marks(text: Slice[u8]) -> usize {
    // By the low 4 bits: 1 for `,`, 2 for `:`, 4 for the brackets.
    let low = Simd[u8, 16].from(0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 4, 1, 4, 0, 0)
    // By the high 4 bits: `,` is 0x2C, `:` 0x3A, `[ ]` 0x5B and 0x5D, `{ }` 0x7B and 0x7D.
    let high = Simd[u8, 16].from(0, 0, 1, 2, 0, 4, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0)
    let zero = Simd[u8, 16].splat(0)
    let n = text.len()
    var (count, i) = (0usize, 0usize)
    while i + 16 <= n {
        let v = Simd[u8, 16].load(text, i)
        let found = low.table_lookup_16_fast(v & Simd[u8, 16].splat(15)) & high.table_lookup_16_fast(v >> Simd[u8, 16].splat(4))
        count += (found != zero).to_bitmask().count_ones().to_usize()
        i += 16
    }
    while i < n {
        if is_mark(text[i]) { count += 1 }
        i += 1
    }
    count
}

fn is_mark(b: u8) -> bool {
    b == 44 || b == 58 || b == 91 || b == 93 || b == 123 || b == 125
}

@test
fn test_bytes() {
    var text = "{\"a\": [1, 2, {\"b\": 3}], \"c-d\": [4]}".to_string().into_bytes()
    assert(count_marks(text.as_slice()) == 14)
    to_upper(&text)
    assert(text.as_slice() == "{\"A\": [1, 2, {\"B\": 3}], \"C-D\": [4]}".as_bytes())
}
```

`table_lookup_16_fast` looks up 16 bytes with one instruction on x86. Give each class a bit; a byte belongs to it if both its entries have that bit. An index from 16 to 127 counts as its lowest 4 bits, and 128 or more gives 0.

<!-- also: lookup-table, pshufb, translate, uppercase, tokenizer, scan, ascii -->
