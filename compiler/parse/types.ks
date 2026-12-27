// Types and their arguments: `crates/ks_syntax/src/parser/types.rs`.

use base.names
use parse.lexer.TokenKind
use parse.parser.Parser
use parse.syntax_errors.ErrorKind
use parse.syntax_errors.ParseError
use parse.tree
use parse.tree.NodeKind

// Whether an argument in `[...]` whose second token this is goes on as an expression.
fn is_expr_op(kind: TokenKind) -> bool {
    match kind {
        TokenKind.Plus => true,
        TokenKind.Minus => true,
        TokenKind.Star => true,
        TokenKind.Slash => true,
        TokenKind.Percent => true,
        TokenKind.EqEq => true,
        TokenKind.BangEq => true,
        TokenKind.Lt => true,
        TokenKind.LtEq => true,
        TokenKind.Gt => true,
        TokenKind.GtEq => true,
        TokenKind.AndAnd => true,
        TokenKind.OrOr => true,
        TokenKind.Amp => true,
        TokenKind.Pipe => true,
        TokenKind.Caret => true,
        TokenKind.Shl => true,
        TokenKind.Shr => true,
        TokenKind.LParen => true,
        _ => false,
    }
}

// Whether an argument in `[...]` that starts with this is an expression.
fn starts_const_arg(kind: TokenKind) -> bool {
    match kind {
        TokenKind.IntLit => true,
        TokenKind.True => true,
        TokenKind.False => true,
        TokenKind.CharLit => true,
        TokenKind.StrLit => true,
        TokenKind.Minus => true,
        TokenKind.Bang => true,
        TokenKind.Comptime => true,
        _ => false,
    }
}

impl Parser {
    pub fn parse_type(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        match self.kind() {
            TokenKind.Ident => self.parse_named_type(),
            TokenKind.LParen => {
                self.bump()
                if self.eat(TokenKind.RParen) {
                    return Ok(self.finish(NodeKind.UnitType, start, 0, 0))
                }
                let from = self.waiting.len()
                self.parse_type_list()?
                let _ = self.expect(TokenKind.RParen)?
                let (at, count) = (self.extra_place(), self.waiting.len() - from)
                self.take_list(from)
                Ok(self.finish(NodeKind.TupleType, start, at, count.wrapping_to_u32()))
            }
            TokenKind.Fn => {
                self.bump()
                self.parse_fn_type(NodeKind.FnType, start)
            }
            TokenKind.Star => {
                self.bump()
                let inner = self.parse_type()?
                Ok(self.add(NodeKind.PtrType, start, self.last_of(inner), inner, 0))
            }
            TokenKind.Extern => {
                self.bump()
                if !self.at_c_abi() {
                    return Err(self.error_here(ErrorKind.CAbi))
                }
                self.bump()
                let _ = self.expect(TokenKind.Fn)?
                self.parse_fn_type(NodeKind.CFnType, start)
            }
            TokenKind.Amp => Err(self.error(ErrorKind.Reference, start, start + 1)),
            TokenKind.Let => Err(self.error_here(ErrorKind.PlaceType)),
            TokenKind.Inout => Err(self.error_here(ErrorKind.PlaceType)),
            _ => Err(self.error_here(ErrorKind.Type)),
        }
    }

    fn at_c_abi(self) -> bool {
        self.at(TokenKind.StrLit) &&
            self.tokens.str_text(self.tokens.strs[checked self.value().to_usize()], self.src.as_str()) == "C"
    }

    // The types up to a `)`, with a `,` between them, to `waiting`.
    fn parse_type_list(inout self) -> Result[(), ParseError] {
        while !self.at_end(TokenKind.RParen) {
            let ty = self.parse_type()?
            self.waiting.push(ty)
            if !self.eat(TokenKind.Comma) { break }
        }
        Ok(())
    }

    // `(A, B) -> R` of a function type.
    fn parse_fn_type(inout self, kind: NodeKind, start: usize) -> Result[u32, ParseError] {
        let _ = self.expect(TokenKind.LParen)?
        let from = self.waiting.len()
        self.parse_type_list()?
        let close = self.expect(TokenKind.RParen)?
        let result = if self.eat(TokenKind.Arrow) {
            self.parse_type()?
        } else {
            self.add(NodeKind.UnitType, close, close, 0, 0)
        }
        let (at, count) = (self.extra_place(), self.waiting.len() - from)
        self.tree.extra.push(0)
        self.tree.extra.push(result)
        self.take_list(from)
        Ok(self.add(kind, start, self.last_of(result), at, count.wrapping_to_u32()))
    }

    // `Name`, `module.Name`, each with arguments in `[...]` or without.
    fn parse_named_type(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        var (name, qualifier) = (self.value(), names.NO_NAME)
        self.bump()
        self.check_double_colon()?
        if self.eat(TokenKind.Dot) {
            qualifier = name
            name = self.expect_ident()?
        }
        if self.at(TokenKind.Lt) {
            match self.angle_generics(self.pos, false) {
                Some(e) => return Err(e)
                None => {}
            }
        }
        if !self.eat(TokenKind.LBracket) {
            return Ok(self.finish(NodeKind.NameType, start, name, qualifier))
        }
        let from = self.waiting.len()
        self.parse_type_args()?
        let (at, count) = (self.extra_place(), self.waiting.len() - from)
        if count == 0 {
            return Ok(self.finish(NodeKind.NameType, start, name, qualifier))
        }
        self.tree.extra.push(qualifier)
        self.tree.extra.push(count.wrapping_to_u32())
        self.take_list(from)
        Ok(self.finish(NodeKind.AppType, start, name, at))
    }

    // The arguments behind a `[`, to `waiting`, and the `]`.
    pub fn parse_type_args(inout self) -> Result[(), ParseError] {
        while !self.at_end(TokenKind.RBracket) {
            let arg = self.parse_type_arg()?
            self.waiting.push(arg)
            if !self.eat(TokenKind.Comma) { break }
        }
        let _ = self.expect(TokenKind.RBracket)?
        Ok(())
    }

    fn parse_type_arg(inout self) -> Result[u32, ParseError] {
        let kind = self.kind()
        let goes_on = is_expr_op(self.kind_at(self.pos + 1))
        if kind == TokenKind.IntLit && !goes_on {
            let value = self.tokens.ints[checked self.value().to_usize()].value
            self.bump()
            return Ok(self.finish(NodeKind.ConstInt, self.pos - 1, value.wrapping_to_u32(), (value >> 32).wrapping_to_u32()))
        }
        if kind == TokenKind.Ident && goes_on {
            if self.kind_at(self.pos + 1) == TokenKind.Lt && self.is_upper(self.pos) {
                match self.angle_generics(self.pos + 1, false) {
                    Some(e) => return Err(e)
                    None => {}
                }
            }
            return self.parse_expr()
        }
        if starts_const_arg(kind) {
            return self.parse_expr()
        }
        let ty = self.parse_type()?
        if self.at(TokenKind.Plus) { self.parse_marks(ty)? }
        Ok(ty)
    }

    // `+ Sendable + Sync` behind the function type `ty`. Behind another type there are none.
    fn parse_marks(inout self, ty: u32) -> Result[(), ParseError] {
        let id = (self.part.nodes + ty).to_usize()
        if self.tree.nodes[checked id].kind != NodeKind.FnType {
            return Ok(())
        }
        let marks = (self.part.extra + self.tree.nodes[checked id].a).to_usize()
        while self.eat(TokenKind.Plus) {
            let name = self.expect_ident()?
            let mark = if name == names.SENDABLE {
                tree.SENDABLE_MARK
            } else if name == names.SYNC {
                tree.SYNC_MARK
            } else {
                return Err(self.error(ErrorKind.Marker, self.pos - 1, self.pos - 1))
            }
            self.tree.extra[checked marks] = self.tree.extra[checked marks] | mark
            self.tree.nodes[checked id].last = self.token_place(self.pos - 1)
        }
        Ok(())
    }
}
