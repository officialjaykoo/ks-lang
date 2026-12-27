// The loops that are expressions, `par for` and `vector for`: `crates/ks_syntax/src/parser/exprs.rs`.

use base.names
use parse.lexer.TokenKind
use parse.parser.Parser
use parse.syntax_errors.ErrorKind
use parse.syntax_errors.ParseError
use parse.tree.NodeKind
use parse.tree.NONE

impl Parser {
    // `vector for(width: 4) i in a..b { .. }`
    pub fn parse_vector_for(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        self.bump()
        var width = NONE
        if self.eat(TokenKind.LParen) {
            if self.at(TokenKind.IntLit) {
                return Err(self.error_here(ErrorKind.WidthWithoutName))
            }
            if self.expect_ident()? != names.WIDTH_OPTION {
                return Err(self.error(ErrorKind.VectorOption, self.pos - 1, self.pos - 1))
            }
            let _ = self.expect(TokenKind.Colon)?
            if !self.at(TokenKind.IntLit) {
                return Err(self.error_here(ErrorKind.WidthValue))
            }
            width = self.token_place(self.pos)
            self.bump()
            let _ = self.expect(TokenKind.RParen)?
        }
        let name = self.expect_ident()?
        let _ = self.expect(TokenKind.In)?
        let first = self.parse_expr()?
        let _ = self.expect(TokenKind.DotDot)?
        let end = self.parse_expr()?
        let body = self.parse_block()?
        let at = self.extra_place()
        self.tree.extra.push(name)
        self.tree.extra.push(first)
        self.tree.extra.push(end)
        self.tree.extra.push(width)
        Ok(self.finish(NodeKind.VectorFor, start, body, at))
    }

    // `par for(grain: 64) i in a..b reduce(+: 0) { .. }`, or over a slice, or with `(i, x)`.
    pub fn parse_par_for(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let _ = self.expect(TokenKind.For)?
        var (index_name, name, grain) = (names.NO_NAME, names.NO_NAME, NONE)
        if self.eat(TokenKind.LParen) {
            let word = self.expect_ident()?
            if self.eat(TokenKind.Colon) {
                if word != names.GRAIN {
                    return Err(self.error(ErrorKind.ParOption, self.pos - 2, self.pos - 2))
                }
                grain = self.parse_expr()?
                let _ = self.expect(TokenKind.RParen)?
            } else {
                index_name = word
                name = self.parse_second_name()?
            }
        }
        if index_name == names.NO_NAME {
            if self.eat(TokenKind.LParen) {
                index_name = self.expect_ident()?
                name = self.parse_second_name()?
            } else {
                name = self.expect_ident()?
            }
        }
        let _ = self.expect(TokenKind.In)?
        let first = self.parse_expr()?
        let end = if self.eat(TokenKind.DotDot) { self.parse_expr()? } else { NONE }
        let reduce = if self.value() == names.REDUCE && self.at(TokenKind.Ident) { self.parse_reduce()? } else { NONE }
        let body = self.parse_block()?
        let at = self.extra_place()
        self.tree.extra.push(index_name)
        self.tree.extra.push(name)
        self.tree.extra.push(first)
        self.tree.extra.push(end)
        self.tree.extra.push(grain)
        self.tree.extra.push(reduce)
        Ok(self.finish(NodeKind.ParFor, start, body, at))
    }

    // `, x)` of `(i, x)`.
    fn parse_second_name(inout self) -> Result[u32, ParseError] {
        let _ = self.expect(TokenKind.Comma)?
        let name = self.expect_ident()?
        let _ = self.expect(TokenKind.RParen)?
        Ok(name)
    }

    // `reduce(+: 0)`
    fn parse_reduce(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let _ = self.expect(TokenKind.LParen)?
        let is_name = self.at(TokenKind.Ident)
        let op = if self.eat(TokenKind.Plus) {
            0u32
        } else if self.eat(TokenKind.Star) {
            1u32
        } else if is_name && self.value() == names.MIN {
            self.bump()
            2u32
        } else if is_name && self.value() == names.MAX {
            self.bump()
            3u32
        } else {
            4 + self.parse_expr()?
        }
        let _ = self.expect(TokenKind.Colon)?
        let value = self.parse_expr()?
        let _ = self.expect(TokenKind.RParen)?
        Ok(self.finish(NodeKind.Reduce, start, value, op))
    }
}
