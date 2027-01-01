// File URI <-> filesystem path conversion and canonical path keys for `ksc lsp`.
// Handles `%3A`, spaces, UTF-8 (Korean, etc.), and Windows drive-letter case.

fn hex_val(b: u8) -> i32 {
    if b >= 48u8 && b <= 57u8 { (b - 48u8).to_i32() } else if b >= 65u8 && b <= 70u8 { (b - 55u8).to_i32() } else if b >= 97u8 && b <= 102u8 { (b - 87u8).to_i32() } else { -1 }
}

fn hex_char(n: u8) -> char {
    if n < 10u8 { (48u8 + n).to_char() } else { (65u8 + n - 10u8).to_char() }
}

pub fn percent_decode(s: Str) -> String {
    let bytes = s.as_bytes()
    var out = List[u8].with_capacity(bytes.len())
    var i = 0usize
    while i < bytes.len() {
        if bytes[checked i] == 37u8 && i + 2 < bytes.len() {
            let hi = hex_val(bytes[checked i + 1])
            let lo = hex_val(bytes[checked i + 2])
            if hi >= 0 && lo >= 0 {
                out.push(((hi << 4) | lo).wrapping_to_u8())
                i += 3
                continue
            }
        }
        out.push(bytes[checked i])
        i += 1
    }
    String.try_from_utf8(Bytes.from_slice(out[..])).unwrap_or(s.to_string())
}

// Convert a `file://` URI to a normalized filesystem path (forward slashes).
pub fn uri_to_path(uri: Str) -> String {
    var rest = uri
    if rest.starts_with("file:///") {
        rest = rest[checked 7..]
    } else if rest.starts_with("file://localhost/") {
        rest = rest[checked 16..]
    } else if rest.starts_with("file://") {
        rest = rest[checked 7..]
    }
    let decoded = percent_decode(rest)
    let norm = decoded.replaced("\\", "/")
    // On Windows, `/C:/foo` or `/c:/foo` -> `C:/foo`.
    let b = norm.as_bytes()
    if b.len() >= 3 && b[checked 0] == 47u8 && ((b[checked 1] >= 65u8 && b[checked 1] <= 90u8) || (b[checked 1] >= 97u8 && b[checked 1] <= 122u8)) && b[checked 2] == 58u8 {
        return norm.as_str()[checked 1..].to_string()
    }
    norm
}

// Convert a filesystem path to a `file://` URI with proper percent-encoding.
pub fn path_to_uri(path: Str) -> String {
    let norm = path.replaced("\\", "/")
    var out = String.with_capacity(norm.byte_len() + 16)
    out.push_str("file://")
    let b = norm.as_bytes()
    if !norm.starts_with("/") { out.push('/') }
    for i in 0..b.len() {
        let byte = b[checked i]
        let is_drive_colon = byte == 58u8 && i == 1 && ((b[checked 0] >= 65u8 && b[checked 0] <= 90u8) || (b[checked 0] >= 97u8 && b[checked 0] <= 122u8))
        let safe = (byte >= 65u8 && byte <= 90u8) || (byte >= 97u8 && byte <= 122u8) ||
            (byte >= 48u8 && byte <= 57u8) || byte == 45u8 || byte == 46u8 ||
            byte == 95u8 || byte == 126u8 || byte == 47u8 || is_drive_colon
        if safe {
            out.push(byte.to_char())
        } else {
            out.push('%')
            out.push(hex_char(byte >> 4))
            out.push(hex_char(byte & 15u8))
        }
    }
    out
}

// Canonical comparison key: forward slashes, collapsed `.` and `..`, lowercased Windows drive letter.
pub fn canonical_key(path: Str) -> String {
    let norm = path.replaced("\\", "/")
    let has_lead_slash = norm.starts_with("/")
    var parts = List[String].new()
    for seg in norm.split("/") {
        if seg.is_empty() || seg == "." { continue }
        if seg == ".." {
            if !parts.is_empty() && parts[checked parts.len() - 1].as_str() != ".." {
                let _ = parts.pop()
            } else if !has_lead_slash {
                parts.push("..".to_string())
            }
        } else {
            parts.push(seg.to_string())
        }
    }
    var out = String.new()
    if has_lead_slash { out.push('/') }
    for i in 0..parts.len() {
        if i > 0 { out.push('/') }
        if i == 0 && !has_lead_slash {
            let pb = parts[checked 0].as_bytes()
            if pb.len() == 2 && pb[checked 1] == 58u8 && pb[checked 0] >= 65u8 && pb[checked 0] <= 90u8 {
                out.push((pb[checked 0] + 32u8).to_char())
                out.push(':')
                continue
            }
        }
        out.push_str(parts[checked i].as_str())
    }
    out
}
