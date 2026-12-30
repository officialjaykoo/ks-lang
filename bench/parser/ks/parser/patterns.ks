// Patterns: `crates/ks_syntax/src/parser/patterns.rs`.

use ast.FieldPattern
use ast.Pattern
use ast.PatternKind
use lexer.Span
use lexer.TokenKind
use parser.Code
use parser.ParseError
use parser.Parser
use parser.types

comptime let MAX_I64: u128 = 9223372036854775807u128

fn out_of_range(sign: Str, v: u128, span: Span) -> ParseError {
    ParseError.plain(Code.E0002, f"integer literal `{sign}{v}` is out of range for `i64` pattern".to_string(), span)
}

impl Parser {
    pub fn parse_pattern(inout self) -> Result[Pattern, ParseError] {
        let tok = self.peek().clone()
        match move tok.kind {
            TokenKind.True => {
                let _ = self.bump()
                Ok(Pattern(kind: PatternKind.BoolLit(true), span: tok.span))
            }
            TokenKind.False => {
                let _ = self.bump()
                Ok(Pattern(kind: PatternKind.BoolLit(false), span: tok.span))
            }
            TokenKind.CharLit(c) => {
                let _ = self.bump()
                Ok(Pattern(kind: PatternKind.CharLit(c), span: tok.span))
            }
            TokenKind.IntLit(v, _) => {
                let _ = self.bump()
                if v > MAX_I64 {
                    return Err(out_of_range("", v, tok.span))
                }
                Ok(Pattern(kind: PatternKind.IntLit(v.wrapping_to_i64()), span: tok.span))
            }
            TokenKind.Minus => {
                let _ = self.bump()
                let next = self.bump()
                match next.kind {
                    TokenKind.IntLit(v, _) => {
                        let span = tok.span.merge(next.span)
                        if v > MAX_I64 + 1u128 {
                            return Err(out_of_range("-", v, span))
                        }
                        Ok(Pattern(kind: PatternKind.IntLit(0.wrapping_sub(v.wrapping_to_i64())), span: span))
                    }
                    _ => Err(ParseError.plain(Code.E0002, "expected integer literal after `-` in pattern".to_string(), next.span))
                }
            }
            TokenKind.LParen => {
                let _ = self.bump()
                var pats = List[Pattern].new()
                while !self.at_end(TokenKind.RParen) {
                    pats.push(self.parse_pattern()?)
                    if !self.eat(TokenKind.Comma) {
                        break
                    }
                }
                let end = self.expect(TokenKind.RParen, "`)`")?
                Ok(Pattern(kind: PatternKind.Tuple(pats), span: tok.span.merge(end)))
            }
            TokenKind.Ident(name) => {
                // `Self.Circle(r)`
                let is_path = name.as_str() == "Self" && self.peek_at(1).kind == TokenKind.Dot
                if self.peek().kind.reserved_word().is_some() && !is_path {
                    return Err(self.no_name())
                }
                let _ = self.bump()
                if name.as_str() == "_" {
                    return Ok(Pattern(kind: PatternKind.Wildcard, span: tok.span))
                }
                self.check_rust_double_colon()?
                var end = tok.span
                // Support `mod.Shape.Circle(r)`, `Shape.Circle(r)`, or `Some(x)` / `None`
                let (mod_name, enum_name, variant) = if self.eat(TokenKind.Dot) {
                    let (second, s2) = self.expect_ident()?
                    end = s2
                    if self.eat(TokenKind.Dot) {
                        let (third, s3) = self.expect_ident()?
                        end = s3
                        (Some(name), Some(second), third)
                    } else {
                        (None, Some(name), second)
                    }
                } else {
                    if !types.starts_upper(name.as_str()) && !self.at(TokenKind.LParen) {
                        return Ok(Pattern(kind: PatternKind.Ident(name), span: tok.span))
                    }
                    (None, None, name)
                }
                var fields = List[FieldPattern].new()
                var rest: Option[Span] = None
                if self.eat(TokenKind.LParen) {
                    while !self.at_end(TokenKind.RParen) {
                        if self.at(TokenKind.DotDot) {
                            rest = Some(self.bump_span())
                            break
                        }
                        var field: Option[String] = None
                        if self.peek().kind.is_ident() && self.peek_at(1).kind == TokenKind.Colon {
                            let (field_name, _) = self.expect_ident()?
                            let _ = self.bump()
                            field = Some(field_name)
                        }
                        let pattern = self.parse_pattern()?
                        fields.push(FieldPattern(field: field, pattern: pattern))
                        if !self.eat(TokenKind.Comma) {
                            break
                        }
                    }
                    end = self.expect(TokenKind.RParen, "`)`")?
                }
                Ok(Pattern(
                    kind: PatternKind.Variant(mod_name: mod_name, enum_name: enum_name, variant: variant, fields: fields, rest: rest),
                    span: tok.span.merge(end),
                ))
            }
            _ => Err(ParseError.plain(Code.E0002, f"expected pattern, found `{self.peek().kind:?}`".to_string(), tok.span))
        }
    }
}
