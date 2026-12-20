use crate::ast::{Expr, FStrPart, FmtAlign, FmtSpec};
use crate::lexer::{lex, Span, TokenKind};

use super::{ParseError, Parser};

pub(super) fn parse_fstr_parts(raw: &str, span: Span) -> Result<Vec<FStrPart>, ParseError> {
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
                        span,
                        fixes: Vec::new(),
                    });
                }
                let expr_end = colon_pos.unwrap_or(i);
                let expr_src = raw[expr_start..expr_end].trim();
                if expr_src.is_empty() {
                    return Err(ParseError {
                        code: "E0027",
                        message: "empty placeholder `{}` in f-string".into(),
                        hint: Some("put an expression inside `{...}`, e.g. `f\"{x}\"`".into()),
                        span,
                        fixes: Vec::new(),
                    });
                }
                let expr = parse_embedded_expr(expr_src, span)?;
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
                    span,
                    fixes: Vec::new(),
                });
            }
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

fn parse_embedded_expr(src: &str, outer_span: Span) -> Result<Expr, ParseError> {
    let tokens = lex(src).map_err(|e| ParseError {
        code: "E0027",
        message: format!("invalid expression in f-string placeholder: {}", e.message),
        hint: None,
        span: outer_span,
        fixes: Vec::new(),
    })?;
    let mut parser = Parser { tokens, pos: 0 };
    let expr = parser.parse_expr().map_err(|e| ParseError {
        code: "E0027",
        message: format!("invalid expression in f-string placeholder: {}", e.message),
        hint: e.hint,
        span: outer_span,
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
            span: outer_span,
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
