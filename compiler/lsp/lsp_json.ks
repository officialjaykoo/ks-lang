// Minimal JSON parser and serializer for `ksc lsp` (JSON-RPC 2.0 / LSP 3.17).
// Never panics on invalid JSON; handles `\uXXXX` escapes and UTF-16 surrogate pairs.

use driver.show

@derive(Clone)
pub enum JVal {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Arr(List[JVal]),
    Obj(List[(String, JVal)]),
}

impl JVal {
    pub fn obj() -> JVal { JVal.Obj(List.new()) }
    pub fn arr() -> JVal { JVal.Arr(List.new()) }

    pub fn get(self, key: Str) -> Option[JVal] {
        match self {
            JVal.Obj(pairs) => {
                for p in pairs {
                    if p.0.as_str() == key { return Some(p.1.clone()) }
                }
                None
            }
            _ => None,
        }
    }

    pub fn as_str(self) -> Option[String] {
        match self {
            JVal.Str(s) => Some(s.clone()),
            _ => None,
        }
    }

    pub fn as_i64(self) -> Option[i64] {
        match self {
            JVal.Int(n) => Some(n),
            _ => None,
        }
    }

    pub fn as_bool(self) -> Option[bool] {
        match self {
            JVal.Bool(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_arr(self) -> Option[List[JVal]] {
        match self {
            JVal.Arr(xs) => Some(xs.clone()),
            _ => None,
        }
    }

    pub fn get_str(self, key: Str) -> Option[String] {
        self.get(key)?.as_str()
    }

    pub fn get_i64(self, key: Str) -> Option[i64] {
        self.get(key)?.as_i64()
    }

    pub fn get_bool(self, key: Str) -> Option[bool] {
        self.get(key)?.as_bool()
    }

    pub fn to_json(self) -> String {
        var out = String.new()
        write_val(self, &out)
        out
    }
}

pub fn obj_set(inout pairs: List[(String, JVal)], key: Str, move val: JVal) {
    pairs.push((key.to_string(), move val))
}

fn write_val(v: JVal, inout out: String) {
    match v {
        JVal.Null => out.push_str("null"),
        JVal.Bool(b) => out.push_str(if b { "true" } else { "false" }),
        JVal.Int(n) => out.write_format(f"{n}"),
        JVal.Float(x) => out.write_format(f"{x}"),
        JVal.Str(s) => show.quote(s.as_str(), &out),
        JVal.Arr(xs) => {
            out.push('[')
            for i in 0..xs.len() {
                if i > 0 { out.push(',') }
                write_val(xs[checked i], &out)
            }
            out.push(']')
        }
        JVal.Obj(pairs) => {
            out.push('{')
            for i in 0..pairs.len() {
                if i > 0 { out.push(',') }
                show.quote(pairs[checked i].0.as_str(), &out)
                out.push(':')
                write_val(pairs[checked i].1, &out)
            }
            out.push('}')
        }
    }
}

type Parser {
    src: String,
    at: usize,
}

impl Parser {
    fn skip_ws(inout self) {
        let bytes = self.src.as_bytes()
        while self.at < bytes.len() {
            let b = bytes[checked self.at]
            if b == 32u8 || b == 9u8 || b == 10u8 || b == 13u8 { self.at += 1 } else { break }
        }
    }

    fn peek(self) -> u8 {
        let bytes = self.src.as_bytes()
        if self.at < bytes.len() { bytes[checked self.at] } else { 0u8 }
    }

    fn parse_val(inout self, depth: usize) -> Result[JVal, String] {
        if depth > 128 { return Err("JSON nesting too deep".to_string()) }
        self.skip_ws()
        let b = self.peek()
        if b == 123u8 { return self.parse_obj(depth + 1) }
        if b == 91u8 { return self.parse_arr(depth + 1) }
        if b == 34u8 { return Ok(JVal.Str(self.parse_str()?)) }
        if b == 116u8 { return self.parse_lit("true", JVal.Bool(true)) }
        if b == 102u8 { return self.parse_lit("false", JVal.Bool(false)) }
        if b == 110u8 { return self.parse_lit("null", JVal.Null) }
        if b == 45u8 || (b >= 48u8 && b <= 57u8) { return self.parse_num() }
        Err("unexpected character in JSON".to_string())
    }

    fn parse_lit(inout self, lit: Str, move val: JVal) -> Result[JVal, String] {
        let rest = self.src.as_str()[checked self.at..]
        if !rest.starts_with(lit) { return Err("invalid JSON literal".to_string()) }
        self.at += lit.byte_len()
        Ok(val)
    }

    fn parse_hex4(inout self) -> Result[u32, String] {
        let bytes = self.src.as_bytes()
        if self.at + 4 > bytes.len() { return Err("truncated \\u escape".to_string()) }
        var v = 0u32
        for _ in 0..4usize {
            let b = bytes[checked self.at]
            self.at += 1
            let d = if b >= 48u8 && b <= 57u8 {
                (b - 48u8).to_u32()
            } else if b >= 65u8 && b <= 70u8 {
                (b - 55u8).to_u32()
            } else if b >= 97u8 && b <= 102u8 {
                (b - 87u8).to_u32()
            } else {
                return Err("invalid hex in \\u escape".to_string())
            }
            v = (v << 4) | d
        }
        Ok(v)
    }

    fn parse_str(inout self) -> Result[String, String] {
        if self.peek() != 34u8 { return Err("expected `\"`".to_string()) }
        self.at += 1
        var out = String.new()
        while self.at < self.src.byte_len() {
            let b = self.src.as_bytes()[checked self.at]
            if b == 34u8 {
                self.at += 1
                return Ok(out)
            }
            if b == 92u8 {
                self.at += 1
                if self.at >= self.src.byte_len() { return Err("unterminated escape".to_string()) }
                let esc = self.src.as_bytes()[checked self.at]
                self.at += 1
                if esc == 34u8 { out.push('"') } else if esc == 92u8 { out.push('\\') } else if esc == 47u8 { out.push('/') } else if esc == 98u8 { out.push(8u8.to_char()) } else if esc == 102u8 { out.push(12u8.to_char()) } else if esc == 110u8 { out.push('\n') } else if esc == 114u8 { out.push('\r') } else if esc == 116u8 { out.push('\t') } else if esc == 117u8 {
                    let u1 = self.parse_hex4()?
                    var cp = u1
                    if u1 >= 0xD800u32 && u1 <= 0xDBFFu32 {
                        let b2 = self.src.as_bytes()
                        if self.at + 2 <= b2.len() && b2[checked self.at] == 92u8 && b2[checked self.at + 1] == 117u8 {
                            self.at += 2
                            let u2 = self.parse_hex4()?
                            if u2 >= 0xDC00u32 && u2 <= 0xDFFFu32 {
                                cp = 0x10000u32 + ((u1 - 0xD800u32) << 10) + (u2 - 0xDC00u32)
                            }
                        }
                    }
                    match cp.try_to_char() {
                        Some(c) => out.push(c),
                        None => out.push('?'),
                    }
                } else {
                    return Err("unknown JSON escape".to_string())
                }
            } else {
                let start = self.at
                while self.at < self.src.byte_len() && self.src.as_bytes()[checked self.at] != 34u8 && self.src.as_bytes()[checked self.at] != 92u8 {
                    self.at += 1
                }
                out.push_str(self.src.as_str()[checked start..self.at])
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_num(inout self) -> Result[JVal, String] {
        let bytes = self.src.as_bytes()
        let start = self.at
        if self.peek() == 45u8 { self.at += 1 }
        while self.at < bytes.len() && bytes[checked self.at] >= 48u8 && bytes[checked self.at] <= 57u8 { self.at += 1 }
        var is_float = false
        if self.peek() == 46u8 {
            is_float = true
            self.at += 1
            while self.at < bytes.len() && bytes[checked self.at] >= 48u8 && bytes[checked self.at] <= 57u8 { self.at += 1 }
        }
        if self.peek() == 101u8 || self.peek() == 69u8 {
            is_float = true
            self.at += 1
            if self.peek() == 43u8 || self.peek() == 45u8 { self.at += 1 }
            while self.at < bytes.len() && bytes[checked self.at] >= 48u8 && bytes[checked self.at] <= 57u8 { self.at += 1 }
        }
        let raw = self.src.as_str()[checked start..self.at]
        if is_float {
            match raw.try_parse_f64() {
                Some(x) => Ok(JVal.Float(x)),
                None => Err("invalid JSON float".to_string()),
            }
        } else {
            match raw.try_parse_i64() {
                Some(n) => Ok(JVal.Int(n)),
                None => Err("invalid JSON integer".to_string()),
            }
        }
    }

    fn parse_arr(inout self, depth: usize) -> Result[JVal, String] {
        self.at += 1
        var xs = List[JVal].new()
        self.skip_ws()
        if self.peek() == 93u8 {
            self.at += 1
            return Ok(JVal.Arr(xs))
        }
        loop {
            xs.push(self.parse_val(depth)?)
            self.skip_ws()
            let b = self.peek()
            if b == 93u8 {
                self.at += 1
                return Ok(JVal.Arr(xs))
            }
            if b != 44u8 { return Err("expected `,` or `]` in JSON array".to_string()) }
            self.at += 1
        }
    }

    fn parse_obj(inout self, depth: usize) -> Result[JVal, String] {
        self.at += 1
        var pairs = List[(String, JVal)].new()
        self.skip_ws()
        if self.peek() == 125u8 {
            self.at += 1
            return Ok(JVal.Obj(pairs))
        }
        loop {
            self.skip_ws()
            let key = self.parse_str()?
            self.skip_ws()
            if self.peek() != 58u8 { return Err("expected `:` in JSON object".to_string()) }
            self.at += 1
            let val = self.parse_val(depth)?
            pairs.push((move key, move val))
            self.skip_ws()
            let b = self.peek()
            if b == 125u8 {
                self.at += 1
                return Ok(JVal.Obj(pairs))
            }
            if b != 44u8 { return Err("expected `,` or `}` in JSON object".to_string()) }
            self.at += 1
        }
    }
}

pub fn parse(src: Str) -> Result[JVal, String] {
    var p = Parser(src: src.to_string(), at: 0)
    let val = p.parse_val(0)?
    p.skip_ws()
    if p.at != p.src.byte_len() { return Err("trailing characters in JSON".to_string()) }
    Ok(val)
}
