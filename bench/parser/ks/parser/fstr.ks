// The parts of an f-string: `crates/ks_syntax/src/parser/fstr.rs`.

use ast.Expr
use ast.FStrPart
use ast.FmtAlign
use ast.FmtSpec
use lexer
use lexer.Span
use lexer.TokenKind
use parser.Code
use parser.ParseError
use parser.Parser

// The expression of `text`, if all of it is one placeholder of an f-string: `{expr}` or
// `{expr:spec}`.
pub fn placeholder_expr(text: Str) -> Option[Expr] {
    var parts = parse_fstr_parts(text, Span.new(0, text.byte_len() + 3)).ok()?
    if parts.len() != 1 {
        return None
    }
    let part = parts.pop()?
    match part {
        FStrPart.Placeholder(expr, _, _) => Some(expr),
        _ => None,
    }
}

// `inner` is the text between the quotes, as written in the source; `span` is the whole literal.
pub fn parse_fstr_parts(inner: Str, span: Span) -> Result[List[FStrPart], ParseError] {
    // A placeholder may have the char `'\''`.
    let (text, at) = match lexer.unescape_mapped(inner, span.start + 2, true) {
        Ok(mapped) => mapped,
        Err(e) => return Err(ParseError.plain(Code.E0001, e.message.copy(), e.span))
    }
    let raw = text.as_str()
    // Source position of the bytes `from..to` of `raw`; the literal starts with `f"`.
    let src_span = fn(from: usize, to: usize) => Span.new(span.start + 2 + at[checked from], span.start + 2 + at[checked to])
    var parts = List[FStrPart].new()
    var lit = String.new()
    let bytes = raw.as_bytes()
    var i = 0usize

    while i < bytes.len() {
        let b = bytes[i]
        if b == 123u8 {
            if lexer.byte_at(bytes, i + 1) == 123u8 {
                lit.push('{')
                i += 2
                continue
            }
            if !lit.is_empty() {
                parts.push(FStrPart.Literal(lit))
                lit = String.new()
            }
            let open = i
            i += 1
            let expr_start = i
            let (close, colon_pos) = find_close(bytes, i)
            i = close
            if i >= bytes.len() {
                return Err(ParseError.with_hint(
                    Code.E0027,
                    "unclosed `{` in f-string".to_string(),
                    "close the placeholder with `}` or escape a literal brace as `{{`",
                    src_span(open, open + 1),
                ))
            }
            let expr_end = colon_pos.unwrap_or(i)
            let untrimmed = raw[checked expr_start..expr_end]
            let expr_src = untrimmed.trim()
            let place = src_span(open, i + 1)
            if expr_src.is_empty() {
                return Err(ParseError.with_hint(
                    Code.E0027,
                    "empty placeholder `{}` in f-string".to_string(),
                    "put an expression inside `{...}`, e.g. `f\"{x}\"`",
                    place,
                ))
            }
            let from = expr_end - untrimmed.trim_start().byte_len()
            let expr = parse_embedded_expr(expr_src, fn(s) => src_span(from + s.start, from + s.end))?
            let spec = match colon_pos {
                Some(cp) => parse_fmt_spec(raw[checked cp + 1..i], place)?,
                None => FmtSpec.plain(),
            }
            parts.push(FStrPart.Placeholder(expr: expr, spec: spec, span: place))
            i += 1 // consume closing `}`
        } else if b == 125u8 {
            if lexer.byte_at(bytes, i + 1) != 125u8 {
                return Err(ParseError.with_hint(
                    Code.E0027,
                    "unmatched `}` in f-string".to_string(),
                    "escape a literal closing brace as `}}`",
                    src_span(i, i + 1),
                ))
            }
            lit.push('}')
            i += 2
        } else if b == 92u8 && at[checked i + 1] - at[checked i] == 1 {
            // One that was written as `\\` is two bytes long there.
            i += 1
        } else {
            let ch = raw[checked i..].chars().next().unwrap()
            lit.push(ch)
            i += lexer.len_utf8(ch)
        }
    }

    if !lit.is_empty() {
        parts.push(FStrPart.Literal(lit))
    }
    Ok(parts)
}

// The `}` of the placeholder whose text starts at `from`, or the end of `bytes`, and the `:` in front of the
// format, if any.
fn find_close(bytes: Slice[u8], from: usize) -> (usize, Option[usize]) {
    var i = from
    var depth = 1usize
    var in_str = false
    var in_char = false
    var colon_pos: Option[usize] = None
    var paren_depth = 0usize
    var bracket_depth = 0usize
    while i < bytes.len() {
        let b = bytes[i]
        if in_str || in_char {
            if b == 92u8 && bytes.len() - i > 1 {
                i += 2
                continue
            }
            if in_str && b == 34u8 { in_str = false }
            if in_char && b == 39u8 { in_char = false }
            i += 1
            continue
        }
        match b {
            34u8 => { in_str = true }
            39u8 => { in_char = true }
            40u8 => { paren_depth += 1 }
            41u8 => if paren_depth > 0 { paren_depth -= 1 }
            91u8 => { bracket_depth += 1 }
            93u8 => if bracket_depth > 0 { bracket_depth -= 1 }
            123u8 => { depth += 1 }
            125u8 => {
                depth -= 1
                if depth == 0 {
                    return (i, colon_pos)
                }
            }
            58u8 => {
                if depth == 1 && paren_depth == 0 && bracket_depth == 0 && colon_pos.is_none() {
                    colon_pos = Some(i)
                }
            }
            _ => {}
        }
        i += 1
    }
    (bytes.len(), colon_pos)
}

// `place` gives the source position of a part of `src`.
fn parse_embedded_expr(src: Str, place: fn(Span) -> Span) -> Result[Expr, ParseError] {
    var tokens = match lexer.lex(src) {
        Ok(tokens) => tokens,
        Err(e) => return Err(ParseError.plain(Code.E0027, f"invalid expression in f-string placeholder: {e.message}".to_string(), place(e.span)))
    }
    for i in 0..tokens.len() {
        tokens[i].span = place(tokens[i].span)
    }
    var parser = Parser.for_expr(move tokens)
    let expr = match parser.parse_expr() {
        Ok(expr) => expr,
        Err(e) => {
            let message = f"invalid expression in f-string placeholder: {e.message}".to_string()
            return Err(ParseError(code: Code.E0027, message: message, hint: e.hint, span: e.span, fixes: List.new()))
        }
    }
    parser.skip_newlines()
    if !parser.at(TokenKind.Eof) {
        return Err(ParseError.plain(
            Code.E0027,
            f"unexpected trailing token `{parser.peek().kind:?}` in f-string placeholder".to_string(),
            parser.peek().span,
        ))
    }
    Ok(expr)
}

fn align_of(c: char) -> Option[FmtAlign] {
    match c {
        '<' => Some(FmtAlign.Left),
        '>' => Some(FmtAlign.Right),
        '^' => Some(FmtAlign.Center),
        _ => None,
    }
}

fn is_digit(c: char) -> bool { c >= '0' && c <= '9' }

// Parses `[[fill]align][0][width][.precision][?|x|X|b]`.
fn parse_fmt_spec(raw: Str, span: Span) -> Result[FmtSpec, ParseError] {
    var spec = FmtSpec.plain()
    let chars: List[char] = raw.chars().collect()
    // The character at an index, or one that means nothing here.
    let char_at = fn(i: usize) => if i < chars.len() { chars[i] } else { '\0' }
    var i = 0usize

    // Optional [fill]align
    match align_of(char_at(1)) {
        Some(align) => {
            spec.fill = char_at(0)
            spec.align = align
            i += 2
        }
        None => match align_of(char_at(0)) {
            Some(align) => {
                spec.align = align
                i += 1
            }
            None => {}
        }
    }

    // Optional zero-pad flag `0` before width
    if char_at(i) == '0' && is_digit(char_at(i + 1)) {
        spec.fill = '0'
        if spec.align == FmtAlign.Default {
            spec.align = FmtAlign.Right
        }
        i += 1
    }

    // Optional width digits
    let w_start = i
    while is_digit(char_at(i)) {
        i += 1
    }
    if i > w_start {
        let s: String = chars[checked w_start..i].iter().map(fn(c) => c).collect()
        spec.width = s.try_parse_usize()
        if spec.width.is_none() {
            return Err(ParseError.plain(Code.E0027, f"invalid width `{s}` in format specifier".to_string(), span))
        }
    }

    // Optional `.precision`
    if char_at(i) == '.' {
        i += 1
        let p_start = i
        while is_digit(char_at(i)) {
            i += 1
        }
        if i == p_start {
            return Err(ParseError.with_hint(
                Code.E0027,
                "expected precision digits after `.` in format specifier".to_string(),
                "write e.g. `{x:.2}` for 2 decimal places",
                span,
            ))
        }
        let s: String = chars[checked p_start..i].iter().map(fn(c) => c).collect()
        spec.precision = s.try_parse_usize()
        if spec.precision.is_none() {
            return Err(ParseError.plain(Code.E0027, f"invalid precision `{s}` in format specifier".to_string(), span))
        }
    }

    // Optional type specifier: `?`, `x`, `X`, `b`
    if i < chars.len() {
        match chars[i] {
            '?' => { spec.debug = true }
            'x' => { spec.lower_hex = true }
            'X' => { spec.upper_hex = true }
            'b' => { spec.binary = true }
            other => return Err(ParseError.with_hint(
                Code.E0027,
                f"unknown format specifier `{other}`".to_string(),
                "supported specifiers are `?` (Debug), `x`/`X` (hex), `b` (binary), width/alignment (`<`/`>`/`^`), and `.precision`",
                span,
            ))
        }
        i += 1
    }

    if i < chars.len() {
        return Err(ParseError.plain(Code.E0027, f"unexpected trailing characters in format specifier `:{raw}`".to_string(), span))
    }

    Ok(spec)
}
