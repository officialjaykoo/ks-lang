// UTF-16 and UTF-8 LSP position conversions for `ksc lsp`.
// Handles multi-byte UTF-8 (Korean, etc.) and non-BMP scalars (emoji = 2 UTF-16 code units).

use base.errors.Span
use lsp.lsp_json
use lsp.lsp_json.JVal

@derive(Copy, Eq, Show)
pub enum PosEncoding {
    Utf16,
    Utf8,
}

// Convert a byte offset in `src` to 0-based `(line, character)` in `enc`.
pub fn offset_to_pos(src: Str, byte_offset: u32, enc: PosEncoding) -> (u32, u32) {
    let limit = byte_offset.to_usize().min(src.byte_len())
    var line = 0u32
    var col = 0u32
    let prefix = src[checked ..limit]
    for c in prefix.chars() {
        if c == '\n' {
            line += 1
            col = 0
        } else if c != '\r' {
            match enc {
                PosEncoding.Utf16 => {
                    col += if c.to_u32() >= 0x10000u32 { 2u32 } else { 1u32 }
                }
                PosEncoding.Utf8 => {
                    let n = c.to_u32()
                    col += if n < 0x80u32 { 1u32 } else if n < 0x800u32 { 2u32 } else if n < 0x10000u32 { 3u32 } else { 4u32 }
                }
            }
        }
    }
    (line, col)
}

// Convert 0-based `(line, character)` in `enc` to a valid UTF-8 byte offset in `src`.
pub fn pos_to_offset(src: Str, target_line: u32, target_col: u32, enc: PosEncoding) -> u32 {
    var line = 0u32
    var col = 0u32
    var byte_at = 0usize
    for c in src.chars() {
        if line == target_line && col >= target_col {
            return byte_at.wrapping_to_u32()
        }
        let n = c.to_u32()
        let clen = if n < 0x80u32 { 1usize } else if n < 0x800u32 { 2usize } else if n < 0x10000u32 { 3usize } else { 4usize }
        if c == '\n' {
            if line == target_line {
                return byte_at.wrapping_to_u32()
            }
            line += 1
            col = 0
        } else if c == '\r' {
            if line == target_line && col >= target_col {
                return byte_at.wrapping_to_u32()
            }
        } else {
            match enc {
                PosEncoding.Utf16 => {
                    col += if n >= 0x10000u32 { 2u32 } else { 1u32 }
                }
                PosEncoding.Utf8 => {
                    col += clen.wrapping_to_u32()
                }
            }
        }
        byte_at += clen
    }
    src.byte_len().wrapping_to_u32()
}

pub fn pos_json(line: u32, col: u32) -> JVal {
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "line", JVal.Int(line.to_i64()))
    lsp_json.obj_set(&pairs, "character", JVal.Int(col.to_i64()))
    JVal.Obj(pairs)
}

pub fn range_json(src: Str, span: Span, enc: PosEncoding) -> JVal {
    let (sl, sc) = offset_to_pos(src, span.start, enc)
    let (el, ec) = offset_to_pos(src, span.end, enc)
    var pairs = List[(String, JVal)].new()
    lsp_json.obj_set(&pairs, "start", pos_json(sl, sc))
    lsp_json.obj_set(&pairs, "end", pos_json(el, ec))
    JVal.Obj(pairs)
}
