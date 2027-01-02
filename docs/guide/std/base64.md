# Base64

`use std.base64` encodes and decodes Base64 (RFC 4648) with the standard (`+`, `/`) and URL-safe (`-`, `_`) alphabets.

There is no streaming type: to process data in pieces, split encoding input on multiples of 3 bytes and decoding input on multiples of 4 non-whitespace symbols, then join the pieces.

```text
enum Alphabet  // the 64-symbol Base64 alphabet
    Standard  // RFC 4648 standard alphabet (`+` and `/`)
    UrlSafe  // RFC 4648 URL-safe alphabet (`-` and `_`)
enum Padding  // how trailing `=` padding is checked when decoding
    Required  // canonical `=` padding is required
    Optional  // canonical, partial, or no padding are all accepted
    Refused  // any `=` padding character is rejected
enum DecodeError  // what went wrong when decoding, and at which byte offset
    InvalidByte(usize, u8)  // byte outside the alphabet or misplaced `=` at `(offset, byte)`
    InvalidLength(usize)  // lone trailing symbol (`len % 4 == 1`) at `offset`
    InvalidTrailingBits(usize, u8)  // non-zero unused bits in the last symbol at `(offset, byte)`
    InvalidPadding(usize)  // missing or forbidden `=` padding at `offset`
DecodeError
    is Show
Encoding  // alphabet, encoding padding, decoding padding policy, and whitespace mode
    standard() -> Encoding  // standard alphabet with `=` padding required
    standard_no_padding() -> Encoding  // standard alphabet without `=` padding
    url_safe() -> Encoding  // URL-safe alphabet with `=` padding required
    url_safe_no_padding() -> Encoding  // URL-safe alphabet without `=` padding
    with_padding(self, mode: Padding) -> Encoding  // copy with the given decoding padding policy
    with_ignore_whitespace(self) -> Encoding  // copy that ignores ASCII whitespace (` `, `\t`, `\n`, `\r`, `\f`) when decoding
    encoded_len(self, byte_len: usize) -> usize  // exact encoded byte length
    encode(self, bytes: Slice[u8]) -> String  // encodes `bytes` into a new `String`
    encode_into(self, bytes: Slice[u8], inout out: String)  // appends encoded text to `out` without another allocation
    try_decode(self, input: Slice[u8]) -> Result[Bytes, DecodeError]  // decodes `input` into a new `Bytes`
    try_decode_into(self, input: Slice[u8], inout out: Bytes) -> Result[usize, DecodeError]  // appends decoded bytes to `out`, returning the count written
```

```pado
use std.base64.Encoding
use std.base64.Padding

@test
fn test_base64_guide() {
    let std = Encoding.standard()
    let encoded = std.encode("hello world".as_bytes())
    assert(encoded.as_str() == "aGVsbG8gd29ybGQ=")
    assert(std.encoded_len(11usize) == 16usize)

    var buf = String.from_str("Basic ")
    std.encode_into("user:pass".as_bytes(), &buf)
    assert(buf.as_str() == "Basic dXNlcjpwYXNz")

    let decoded = std.try_decode(encoded.as_bytes()).unwrap()
    assert(decoded.as_slice() == "hello world".as_bytes())

    let pem = Encoding.standard().with_padding(Padding.Optional).with_ignore_whitespace()
    let from_pem = pem.try_decode("aGVs\r\nbG8g\nd29y bGQ".as_bytes()).unwrap()
    assert(from_pem.as_slice() == "hello world".as_bytes())
}
```
