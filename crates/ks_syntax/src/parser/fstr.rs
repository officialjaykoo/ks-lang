use crate::ast::{Expr, FStrPart, FmtAlign, FmtSpec};
use crate::lexer::{lex, unescape_mapped, Span, TokenKind};

use super::{ParseError, Parser};

/// Where the text of an f-string, without its escapes, is in the source: byte `i` is at `start + at[i]`.
/// `at` also has the end. It is empty for the text of the file itself.
#[derive(Clone, Copy, Default)]
pub(crate) struct Places<'a> {
    start: usize,
    at: &'a [usize],
}

impl Places<'_> {
    fn of(self, i: usize) -> usize {
        self.start + self.at[i]
    }

    /// The byte at `place`, which is the start of a token.
    fn find(self, place: usize) -> usize {
        self.at.partition_point(|&at| self.start + at < place)
    }
}

/// The expression of `text`, if all of it is one placeholder of an f-string: `{expr}` or
/// `{expr:spec}`.
pub fn placeholder_expr(text: &str) -> Option<Expr> {
    let parts = parse_fstr_parts(text, Span::new(0, text.len() + 3), Places::default()).ok()?;
    match <[FStrPart; 1]>::try_from(parts) {
        Ok([FStrPart::Placeholder { expr, .. }]) => Some(expr),
        _ => None,
    }
}

/// `inner` is the text between the quotes; `span` is the whole literal. In an f-string, `inner` has lost
/// the escapes of the one around it, whose text is at the places `outer`.
pub(super) fn parse_fstr_parts(inner: &str, span: Span, outer: Places) -> Result<Vec<FStrPart>, ParseError> {
    let is_nested = !outer.at.is_empty();
    // The text starts behind `f"`.
    let first = if is_nested { outer.find(span.start) + 2 } else { span.start + 2 };
    let place = |i: usize| if is_nested { outer.of(first + i) } else { first + i };
    // A placeholder may have the char `'\''`.
    let (raw, at) = unescape_mapped(inner, place, true).map_err(|e| ParseError {
        code: "E0001",
        message: e.message,
        hint: None,
        span: e.span,
        fixes: Vec::new(),
    })?;
    let raw = raw.as_str();
    let nested_at: Vec<usize> = if is_nested { at.iter().map(|&i| place(i)).collect() } else { Vec::new() };
    let places = if is_nested { Places { start: 0, at: &nested_at } } else { Places { start: first, at: &at } };
    // Source position of the bytes `from..to` of `raw`.
    let src_span = |from: usize, to: usize| Span::new(places.of(from), places.of(to));
    let mut parts = Vec::new();
    let mut lit = String::new();
    let bytes = raw.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    lit.push('{');
                    i += 2;
                    continue;
                }
                if !lit.is_empty() {
                    parts.push(FStrPart::Literal(std::mem::take(&mut lit)));
                }
                let open = i;
                i += 1;
                let expr_start = i;
                let mut depth = 1usize;
                let mut in_str = false;
                let mut in_char = false;
                let mut colon_pos: Option<usize> = None;
                let mut paren_depth = 0usize;
                let mut bracket_depth = 0usize;
                while i < bytes.len() && depth > 0 {
                    let b = bytes[i];
                    if in_str {
                        if b == b'\\' && i + 1 < bytes.len() {
                            i += 2;
                            continue;
                        }
                        if b == b'"' {
                            in_str = false;
                        }
                        i += 1;
                        continue;
                    }
                    if in_char {
                        if b == b'\\' && i + 1 < bytes.len() {
                            i += 2;
                            continue;
                        }
                        if b == b'\'' {
                            in_char = false;
                        }
                        i += 1;
                        continue;
                    }
                    match b {
                        b'"' => in_str = true,
                        b'\'' => in_char = true,
                        b'(' => paren_depth += 1,
                        b')' => paren_depth = paren_depth.saturating_sub(1),
                        b'[' => bracket_depth += 1,
                        b']' => bracket_depth = bracket_depth.saturating_sub(1),
                        b'{' => depth += 1,
                        b'}' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        b':' if depth == 1 && paren_depth == 0 && bracket_depth == 0 && colon_pos.is_none() => {
                            colon_pos = Some(i);
                        }
                        _ => {}
                    }
                    i += 1;
                }
                if depth != 0 {
                    return Err(ParseError {
                        code: "E0027",
                        message: "unclosed `{` in f-string".into(),
                        hint: Some("close the placeholder with `}` or escape a literal brace as `{{`".into()),
                        span: src_span(open, open + 1),
                        fixes: Vec::new(),
                    });
                }
                let expr_end = colon_pos.unwrap_or(i);
                let expr_src = raw[expr_start..expr_end].trim();
                let span = src_span(open, i + 1);
                if expr_src.is_empty() {
                    return Err(ParseError {
                        code: "E0027",
                        message: "empty placeholder `{}` in f-string".into(),
                        hint: Some("put an expression inside `{...}`, e.g. `f\"{x}\"`".into()),
                        span,
                        fixes: Vec::new(),
                    });
                }
                let expr = {
                    let from = expr_end - raw[expr_start..expr_end].trim_start().len();
                    parse_embedded_expr(expr_src, from, places)?
                };
                let spec = if let Some(cp) = colon_pos {
                    parse_fmt_spec(&raw[(cp + 1)..i], span)?
                } else {
                    FmtSpec::default()
                };
                parts.push(FStrPart::Placeholder { expr, spec, span });
                i += 1; // consume closing `}`
            }
            b'}' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'}' {
                    lit.push('}');
                    i += 2;
                    continue;
                }
                return Err(ParseError {
                    code: "E0027",
                    message: "unmatched `}` in f-string".into(),
                    hint: Some("escape a literal closing brace as `}}`".into()),
                    span: src_span(i, i + 1),
                    fixes: Vec::new(),
                });
            }
            // One that was written as `\\` is two bytes long there.
            b'\\' if at[i + 1] - at[i] == 1 => i += 1,
            _ => {
                let ch = raw[i..].chars().next().unwrap();
                lit.push(ch);
                i += ch.len_utf8();
            }
        }
    }

    if !lit.is_empty() {
        parts.push(FStrPart::Literal(lit));
    }
    Ok(parts)
}

/// `src` starts at byte `from` of the text at `places`.
fn parse_embedded_expr(src: &str, from: usize, places: Places) -> Result<Expr, ParseError> {
    let at = |s: Span| Span::new(places.of(from + s.start), places.of(from + s.end));
    let mut tokens = lex(src).map_err(|e| ParseError {
        code: "E0027",
        message: format!("invalid expression in f-string placeholder: {}", e.message),
        hint: None,
        span: at(e.span),
        fixes: Vec::new(),
    })?;
    for t in &mut tokens {
        t.span = at(t.span);
    }
    let mut parser = Parser::for_expr(tokens, places);
    let expr = parser.parse_expr().map_err(|e| ParseError {
        code: "E0027",
        message: format!("invalid expression in f-string placeholder: {}", e.message),
        hint: e.hint,
        span: e.span,
        fixes: Vec::new(),
    })?;
    parser.skip_newlines();
    if !matches!(parser.peek().kind, TokenKind::Eof) {
        return Err(ParseError {
            code: "E0027",
            message: format!(
                "unexpected trailing token `{:?}` in f-string placeholder",
                parser.peek().kind
            ),
            hint: None,
            span: parser.peek().span,
            fixes: Vec::new(),
        });
    }
    Ok(expr)
}

/// Parses `[[fill]align][0][width][.precision][?|x|X|b]`.
fn parse_fmt_spec(raw: &str, span: Span) -> Result<FmtSpec, ParseError> {
    let mut spec = FmtSpec::default();
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0usize;

    // Optional [fill]align
    if i + 1 < chars.len() && matches!(chars[i + 1], '<' | '>' | '^') {
        spec.fill = chars[i];
        spec.align = match chars[i + 1] {
            '<' => FmtAlign::Left,
            '>' => FmtAlign::Right,
            '^' => FmtAlign::Center,
            _ => unreachable!(),
        };
        i += 2;
    } else if i < chars.len() && matches!(chars[i], '<' | '>' | '^') {
        spec.align = match chars[i] {
            '<' => FmtAlign::Left,
            '>' => FmtAlign::Right,
            '^' => FmtAlign::Center,
            _ => unreachable!(),
        };
        i += 1;
    }

    // Optional zero-pad flag `0` before width
    if i < chars.len() && chars[i] == '0' && i + 1 < chars.len() && chars[i + 1].is_ascii_digit() {
        spec.fill = '0';
        if spec.align == FmtAlign::Default {
            spec.align = FmtAlign::Right;
        }
        i += 1;
    }

    // Optional width digits
    let w_start = i;
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    if i > w_start {
        let s: String = chars[w_start..i].iter().collect();
        spec.width = Some(s.parse::<usize>().map_err(|_| ParseError {
            code: "E0027",
            message: format!("invalid width `{s}` in format specifier"),
            hint: None,
            span,
            fixes: Vec::new(),
        })?);
    }

    // Optional `.precision`
    if i < chars.len() && chars[i] == '.' {
        i += 1;
        let p_start = i;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
        if i == p_start {
            return Err(ParseError {
                code: "E0027",
                message: "expected precision digits after `.` in format specifier".into(),
                hint: Some("write e.g. `{x:.2}` for 2 decimal places".into()),
                span,
                fixes: Vec::new(),
            });
        }
        let s: String = chars[p_start..i].iter().collect();
        spec.precision = Some(s.parse::<usize>().map_err(|_| ParseError {
            code: "E0027",
            message: format!("invalid precision `{s}` in format specifier"),
            hint: None,
            span,
            fixes: Vec::new(),
        })?);
    }

    // Optional type specifier: `?`, `x`, `X`, `b`
    if i < chars.len() {
        match chars[i] {
            '?' => spec.debug = true,
            'x' => spec.lower_hex = true,
            'X' => spec.upper_hex = true,
            'b' => spec.binary = true,
            other => {
                return Err(ParseError {
                    code: "E0027",
                    message: format!("unknown format specifier `{other}`"),
                    hint: Some("supported specifiers are `?` (Debug), `x`/`X` (hex), `b` (binary), width/alignment (`<`/`>`/`^`), and `.precision`".into()),
                    span,
                    fixes: Vec::new(),
                });
            }
        }
        i += 1;
    }

    if i < chars.len() {
        return Err(ParseError {
            code: "E0027",
            message: format!("unexpected trailing characters in format specifier `:{raw}`"),
            hint: None,
            span,
            fixes: Vec::new(),
        });
    }

    Ok(spec)
}
