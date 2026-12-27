// Blocks and statements, and how the parser goes on after an error in one: `crates/ks_syntax/src/parser/exprs.rs` and
// `mod.rs`.

use errors.ErrorKind
use errors.ParseError
use lexer.TokenKind
use names
use parser.Parser
use tree
use tree.NONE
use tree.NodeKind

// The statement that a token between two expressions makes of them.
fn assign_kind(kind: TokenKind) -> Option[NodeKind] {
    match kind {
        TokenKind.Eq => Some(NodeKind.Assign),
        TokenKind.PlusEq => Some(NodeKind.AddAssign),
        TokenKind.MinusEq => Some(NodeKind.SubAssign),
        TokenKind.StarEq => Some(NodeKind.MulAssign),
        TokenKind.SlashEq => Some(NodeKind.DivAssign),
        TokenKind.PercentEq => Some(NodeKind.RemAssign),
        TokenKind.AmpEq => Some(NodeKind.BitAndAssign),
        TokenKind.PipeEq => Some(NodeKind.BitOrAssign),
        TokenKind.CaretEq => Some(NodeKind.BitXorAssign),
        TokenKind.ShlEq => Some(NodeKind.ShlAssign),
        TokenKind.ShrEq => Some(NodeKind.ShrAssign),
        _ => None,
    }
}

impl Parser {
    // The block of a construct: a function, `if`, `for`, `unsafe` and so on.
    pub fn parse_block(inout self) -> Result[u32, ParseError] {
        self.open_brace()?
        self.parse_block_rest()
    }

    // A block behind its `{`.
    pub fn parse_block_rest(inout self) -> Result[u32, ParseError] {
        let start = self.pos - 1
        let from = self.waiting.len()
        var kind = NodeKind.Block
        self.skip_newlines()
        while !self.at_end(TokenKind.RBrace) {
            if !self.is_inner && self.declares(self.pos) {
                self.unwinding = true
                return Err(self.error_here(ErrorKind.BlockEnd))
            }
            let (at, count) = (self.pos, self.waiting.len())
            match self.parse_stmt() {
                Ok(stmt) => {
                    match self.expect_line_end(ErrorKind.LineEndOfStmt) {
                        Ok(_) => {}
                        Err(e) => self.recover_stmt(at, e)?
                    }
                    self.waiting.push(stmt)
                    self.skip_newlines()
                    if self.at(TokenKind.RBrace) {
                        if !tree.is_statement(self.kind_of(stmt)) { kind = NodeKind.ValueBlock }
                        break
                    }
                }
                Err(e) => {
                    self.waiting.truncate(count)
                    self.recover_stmt(at, e)?
                    self.skip_newlines()
                }
            }
        }
        let _ = self.expect(TokenKind.RBrace)?
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.take_list(from)
        Ok(self.finish(kind, start, at, count))
    }

    pub fn parse_stmt(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        match self.kind() {
            TokenKind.Let => self.parse_binding(false),
            TokenKind.Var => self.parse_binding(true),
            TokenKind.For => self.parse_for(),
            TokenKind.While => {
                self.bump()
                if self.at(TokenKind.Let) {
                    return Err(self.error(ErrorKind.WhileLet, start, self.pos))
                }
                let condition = self.parse_expr()?
                let body = self.parse_block()?
                Ok(self.finish(NodeKind.While, start, condition, body))
            }
            TokenKind.Loop => {
                self.bump()
                let body = self.parse_block()?
                Ok(self.finish(NodeKind.Loop, start, body, 0))
            }
            TokenKind.Defer => self.parse_defer(NodeKind.Defer),
            TokenKind.ErrDefer => self.parse_defer(NodeKind.ErrDefer),
            TokenKind.Ident => {
                if self.value() == names.CONST && self.kind_at(start + 1) == TokenKind.Ident {
                    return Err(self.error_here(ErrorKind.ConstStmt))
                }
                self.parse_expr_stmt()
            }
            _ => self.parse_expr_stmt(),
        }
    }

    // An expression alone, or an assignment to it.
    fn parse_expr_stmt(inout self) -> Result[u32, ParseError] {
        let place = self.parse_expr()?
        match assign_kind(self.kind()) {
            Some(kind) => {
                self.bump()
                let mark = if kind == NodeKind.DivAssign || kind == NodeKind.RemAssign { self.eat_checked() } else { None }
                let inner = self.parse_expr()?
                let value = self.marked(mark, inner)
                Ok(self.add(kind, self.first_of(place), self.last_of(value), place, value))
            }
            None => Ok(place),
        }
    }

    // The names up to a `)`, to `waiting`, and the `)`.
    fn parse_name_list(inout self) -> Result[(), ParseError] {
        while !self.at_end(TokenKind.RParen) {
            let name = self.expect_ident()?
            self.waiting.push(name)
            if !self.eat(TokenKind.Comma) { break }
        }
        let _ = self.expect(TokenKind.RParen)?
        Ok(())
    }

    // `let x = a`, `var x: T = a`, `let (x, y) = a`
    fn parse_binding(inout self, is_var: bool) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let from = self.waiting.len()
        let is_tuple = self.eat(TokenKind.LParen)
        var name = names.NO_NAME
        if is_tuple {
            self.parse_name_list()?
        } else {
            name = self.expect_ident()?
            if name == names.MUT && !is_var && !self.at(TokenKind.Colon) && !self.at(TokenKind.Eq) {
                return Err(self.error(ErrorKind.LetMut, start, self.pos - 1))
            }
        }
        let ty = if self.eat(TokenKind.Colon) { self.parse_type()? } else { NONE }
        let _ = self.expect(TokenKind.Eq)?
        let value = self.parse_expr()?
        let last = self.last_of(value)
        let at = self.extra_place()
        if is_tuple {
            let count = self.count_from(from)
            self.tree.extra.push(ty)
            self.tree.extra.push(count)
            self.take_list(from)
            return Ok(self.add(if is_var { NodeKind.TupleVar } else { NodeKind.TupleLet }, start, last, value, at))
        }
        if ty == NONE {
            return Ok(self.add(if is_var { NodeKind.Var } else { NodeKind.Let }, start, last, name, value))
        }
        self.tree.extra.push(ty)
        self.tree.extra.push(value)
        Ok(self.add(if is_var { NodeKind.TypedVar } else { NodeKind.TypedLet }, start, last, name, at))
    }

    // `for i in a..b { .. }`, `for x in xs { .. }`, `for (i, x) in xs { .. }`
    fn parse_for(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let from = self.waiting.len()
        let is_tuple = self.eat(TokenKind.LParen)
        if is_tuple {
            self.parse_name_list()?
        } else {
            let name = self.expect_ident()?
            self.waiting.push(name)
        }
        let _ = self.expect(TokenKind.In)?
        let first = self.parse_expr()?
        if !is_tuple && self.eat(TokenKind.DotDot) {
            let end = self.parse_expr()?
            let body = self.parse_block()?
            let at = self.extra_place()
            self.take_list(from)
            self.tree.extra.push(first)
            self.tree.extra.push(end)
            return Ok(self.finish(NodeKind.ForRange, start, body, at))
        }
        let body = self.parse_block()?
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.tree.extra.push(first)
        self.tree.extra.push(if is_tuple { 1 } else { 0 })
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.finish(NodeKind.ForEach, start, body, at))
    }

    fn parse_defer(inout self, kind: NodeKind) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        if self.at(TokenKind.LBrace) {
            let block = self.parse_block()?
            return Ok(self.finish(kind, start, block, 0))
        }
        let stmt = self.parse_stmt()?
        let (first, last, at) = (self.first_of(stmt), self.last_of(stmt), self.extra_place())
        self.tree.extra.push(stmt)
        let block = self.add(NodeKind.Block, first, last, at, 1)
        Ok(self.add(kind, start, last, block, 0))
    }

    // The condition of a `requires` in front of the body of a function, which can be on a line of its own, or `NONE`.
    pub fn parse_requires(inout self) -> Result[u32, ParseError] {
        var next = self.pos
        while self.kind_at(next) == TokenKind.Nl { next += 1 }
        if self.value_at(next) != names.REQUIRES || self.kind_at(next) != TokenKind.Ident { return Ok(NONE) }
        self.pos = next + 1
        self.parse_expr()
    }

    // If a function, type, impl or the like starts at token `i`, which no statement does.
    pub fn declares(self, i: usize) -> bool {
        match self.kind_at(i) {
            TokenKind.Fn => self.kind_at(i + 1) == TokenKind.Ident,
            TokenKind.Unsafe => self.kind_at(i + 1) == TokenKind.Fn || self.kind_at(i + 1) == TokenKind.Impl,
            TokenKind.Pub => true,
            TokenKind.Type => true,
            TokenKind.Enum => true,
            TokenKind.Impl => true,
            TokenKind.Trait => true,
            TokenKind.Use => true,
            TokenKind.At => self.declares_behind_attribute(i),
            _ => false,
        }
    }

    // Loops have attributes too.
    @cold
    fn declares_behind_attribute(self, i: usize) -> bool {
        var next = i + 2
        if self.kind_at(next) == TokenKind.LParen {
            while self.kind_at(next) != TokenKind.RParen && self.kind_at(next) != TokenKind.Eof { next += 1 }
            next += 1
        }
        while self.kind_at(next) == TokenKind.Nl { next += 1 }
        self.declares(next)
    }

    // If an item starts at token `i`, at the start of a line. Those in a block are indented.
    pub fn is_item(self, i: usize) -> bool {
        if !self.declares(i) && self.kind_at(i) != TokenKind.Extern && self.kind_at(i) != TokenKind.Comptime { return false }
        let start = self.tokens.list[checked i].start.to_usize()
        start == 0 || self.src.as_bytes()[checked start - 1] == 10u8
    }

    // What was parsed before this ends at the end of its line, or before a `}`. If not, the error is `kind`.
    pub fn expect_line_end(self, kind: ErrorKind) -> Result[(), ParseError] {
        if self.at(TokenKind.Nl) || self.at_end(TokenKind.RBrace) { return Ok(()) }
        // Between `(` and `)`, a new line is no token.
        if self.kind_at(self.pos - 1) == TokenKind.Nl || self.has_line_between(self.pos - 1, self.pos) { return Ok(()) }
        Err(self.error_here(kind))
    }

    @cold
    pub fn record(inout self, e: ParseError) {
        // After another error, brackets that do not match say nothing new.
        let start = if e.kind == ErrorKind.Ready {
            self.ready[checked e.last.to_usize()].span.start
        } else {
            self.tokens.list[checked e.first.to_usize()].start
        }
        // Places in an f-string in an f-string do not count the escapes around it, so one may be inside of a character.
        let bytes = self.src.as_bytes()
        let at = start.to_usize()
        let is_place = at == bytes.len() || (at < bytes.len() && bytes[at] & 0xC0 != 0x80)
        let rest = if is_place { self.src.as_str()[checked at..] } else { "?" }
        let is_bracket = self.unwinding || rest.is_empty() || rest.starts_with(")") || rest.starts_with("]") ||
            rest.starts_with("}") || rest.starts_with("=>") || rest.starts_with("else") || e.is_bracket()
        if !is_bracket || self.errors.len() == self.item_errors { self.errors.push(move e) }
        self.unwinding = false
    }

    // After the error `e` in the statement at token `at`, goes to the end of its line, or of the block.
    @cold
    fn recover_stmt(inout self, at: usize, e: ParseError) -> Result[(), ParseError] {
        if self.unwinding || self.is_inner { return Err(e) }
        self.record(e)
        let error = self.pos
        self.pos = at
        var depth = 0usize
        loop {
            match self.kind() {
                TokenKind.Eof => return Ok(())
                TokenKind.Nl => { if depth == 0 && self.pos >= error { return Ok(()) } }
                TokenKind.LBrace => { depth += 1 }
                TokenKind.RBrace => {
                    if depth == 0 { return Ok(()) }
                    depth -= 1
                }
                _ => { if self.pos > at && self.is_item(self.pos) { return Ok(()) } }
            }
            self.pos += 1
        }
    }
}
