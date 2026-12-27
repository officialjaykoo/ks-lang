// Patterns: `crates/ks_syntax/src/parser/patterns.rs`.

use base.names
use parse.lexer.TokenKind
use parse.parser.Parser
use parse.syntax_errors.ErrorKind
use parse.syntax_errors.ParseError
use parse.tree.NodeKind
use parse.tree.NONE

comptime let MAX_I64: u128 = 9223372036854775807u128

impl Parser {
    pub fn parse_pattern(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        match self.kind() {
            TokenKind.Ident => self.parse_name_pattern(),
            TokenKind.IntLit => self.parse_int_pattern(start, false),
            TokenKind.Minus => {
                self.bump()
                if !self.at(TokenKind.IntLit) {
                    let e = self.error_here(ErrorKind.NoIntAfterMinus)
                    self.bump()
                    return Err(e)
                }
                self.parse_int_pattern(start, true)
            }
            TokenKind.True => {
                self.bump()
                Ok(self.finish(NodeKind.BoolPattern, start, 1, 0))
            }
            TokenKind.False => {
                self.bump()
                Ok(self.finish(NodeKind.BoolPattern, start, 0, 0))
            }
            TokenKind.CharLit => {
                let value = self.tokens.chars[checked self.value().to_usize()].value
                self.bump()
                Ok(self.finish(NodeKind.CharPattern, start, value.to_u32(), 0))
            }
            TokenKind.LParen => {
                self.bump()
                let from = self.waiting.len()
                while !self.at_end(TokenKind.RParen) {
                    let pattern = self.parse_pattern()?
                    self.waiting.push(pattern)
                    if !self.eat(TokenKind.Comma) { break }
                }
                let _ = self.expect(TokenKind.RParen)?
                let (at, count) = (self.extra_place(), self.waiting.len() - from)
                self.take_list(from)
                Ok(self.finish(NodeKind.TuplePattern, start, at, count.wrapping_to_u32()))
            }
            _ => Err(self.error_here(ErrorKind.Pattern)),
        }
    }

    // The integer that comes next, of a pattern that starts at token `start`.
    fn parse_int_pattern(inout self, start: usize, is_negative: bool) -> Result[u32, ParseError] {
        let value = self.tokens.ints[checked self.value().to_usize()].value
        self.bump()
        if value > (if is_negative { MAX_I64 + 1 } else { MAX_I64 }) {
            return Err(self.error(if is_negative { ErrorKind.NegativeTooLarge } else { ErrorKind.IntTooLarge }, start, self.pos - 1))
        }
        let bits = if is_negative { 0u64.wrapping_sub(value.wrapping_to_u64()) } else { value.wrapping_to_u64() }
        Ok(self.finish(NodeKind.IntPattern, start, bits.wrapping_to_u32(), (bits >> 32).wrapping_to_u32()))
    }

    // `_`, `x`, `None`, `Some(x)`, `Shape.Circle(r)`, `module.Shape.Circle(r)` or, of a struct, `Point(x: a, ..)`.
    fn parse_name_pattern(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        var name = self.value()
        // `Self.Circle(r)`
        if names.is_reserved(name) && !(name == names.SELF_TYPE && self.kind_at(start + 1) == TokenKind.Dot) {
            return Err(self.error_here(ErrorKind.Name))
        }
        self.bump()
        if name == names.UNDERSCORE {
            return Ok(self.finish(NodeKind.AnyPattern, start, 0, 0))
        }
        self.check_double_colon()?
        var (module, owner) = (names.NO_NAME, names.NO_NAME)
        if self.eat(TokenKind.Dot) {
            owner = name
            name = self.expect_ident()?
            if self.eat(TokenKind.Dot) {
                module = owner
                owner = name
                name = self.expect_ident()?
            }
        } else if !self.at(TokenKind.LParen) && !self.is_upper(start) {
            return Ok(self.finish(NodeKind.NamePattern, start, name, 0))
        }
        let from = self.waiting.len()
        var rest = NONE
        if self.eat(TokenKind.LParen) {
            while !self.at_end(TokenKind.RParen) {
                if self.at(TokenKind.DotDot) {
                    rest = self.token_place(self.pos)
                    self.bump()
                    break
                }
                var field = names.NO_NAME
                if self.at(TokenKind.Ident) && self.kind_at(self.pos + 1) == TokenKind.Colon {
                    field = self.expect_ident()?
                    self.bump()
                }
                let pattern = self.parse_pattern()?
                self.waiting.push(field)
                self.waiting.push(pattern)
                if !self.eat(TokenKind.Comma) { break }
            }
            let _ = self.expect(TokenKind.RParen)?
        }
        let (at, count) = (self.extra_place(), (self.waiting.len() - from) / 2)
        self.tree.extra.push(module)
        self.tree.extra.push(owner)
        self.tree.extra.push(rest)
        self.tree.extra.push(count.wrapping_to_u32())
        self.take_list(from)
        Ok(self.finish(NodeKind.VariantPattern, start, name, at))
    }
}
