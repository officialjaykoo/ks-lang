// Expressions and closures. The loops among them are in `loops.ks`, blocks in `stmts.ks`.

use base.names
use parse.lexer
use parse.lexer.TokenKind
use parse.parser.Parser
use parse.syntax_errors
use parse.syntax_errors.ErrorKind
use parse.syntax_errors.ParseError
use parse.tree.NodeKind
use parse.tree.NONE

// How strong a binary operator binds, and 0 for another token.
fn precedence(kind: TokenKind) -> u8 {
    match kind {
        TokenKind.OrOr => 1,
        TokenKind.AndAnd => 2,
        TokenKind.EqEq => 3,
        TokenKind.BangEq => 3,
        TokenKind.Lt => 3,
        TokenKind.LtEq => 3,
        TokenKind.Gt => 3,
        TokenKind.GtEq => 3,
        TokenKind.Pipe => 4,
        TokenKind.Caret => 5,
        TokenKind.Amp => 6,
        TokenKind.Shl => 7,
        TokenKind.Shr => 7,
        TokenKind.Plus => 8,
        TokenKind.Minus => 8,
        TokenKind.Star => 9,
        TokenKind.Slash => 9,
        TokenKind.Percent => 9,
        _ => 0,
    }
}

// The node of a token that has a `precedence`.
fn binary_kind(kind: TokenKind) -> NodeKind {
    match kind {
        TokenKind.OrOr => NodeKind.Or,
        TokenKind.AndAnd => NodeKind.And,
        TokenKind.EqEq => NodeKind.EqualTo,
        TokenKind.BangEq => NodeKind.NotEqual,
        TokenKind.Lt => NodeKind.Less,
        TokenKind.LtEq => NodeKind.LessEq,
        TokenKind.Gt => NodeKind.Greater,
        TokenKind.GtEq => NodeKind.GreaterEq,
        TokenKind.Pipe => NodeKind.BitOr,
        TokenKind.Caret => NodeKind.BitXor,
        TokenKind.Amp => NodeKind.BitAnd,
        TokenKind.Shl => NodeKind.Shl,
        TokenKind.Shr => NodeKind.Shr,
        TokenKind.Plus => NodeKind.Add,
        TokenKind.Minus => NodeKind.Sub,
        TokenKind.Star => NodeKind.Mul,
        TokenKind.Slash => NodeKind.Div,
        _ => NodeKind.Rem,
    }
}

// Whether `checked` in front of this is a name, because nothing comes that it could mark.
fn ends_checked(kind: TokenKind) -> bool {
    match kind {
        TokenKind.RBracket => true,
        TokenKind.RParen => true,
        TokenKind.RBrace => true,
        TokenKind.LBrace => true,
        TokenKind.Comma => true,
        TokenKind.Nl => true,
        TokenKind.Eof => true,
        TokenKind.Dot => true,
        TokenKind.DotDot => true,
        TokenKind.LBracket => true,
        _ => precedence(kind) > 0,
    }
}

// Whether a `(` behind this calls its value.
fn is_callable(kind: NodeKind) -> bool {
    match kind {
        NodeKind.Index => true,
        NodeKind.Call => true,
        NodeKind.MethodCall => true,
        NodeKind.CallValue => true,
        _ => false,
    }
}

impl Parser {
    pub fn parse_expr(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        match self.kind() {
            TokenKind.If => self.parse_if(),
            TokenKind.Match => self.parse_match(),
            TokenKind.Fn => self.parse_closure(),
            TokenKind.Move => {
                self.bump()
                let inner = self.parse_expr()?
                Ok(self.add(NodeKind.Move, start, self.last_of(inner), inner, 0))
            }
            TokenKind.LBrace => {
                self.bump()
                self.parse_block_rest()
            }
            TokenKind.Comptime => self.parse_marked_block(NodeKind.Comptime),
            TokenKind.CancelShield => self.parse_marked_block(NodeKind.CancelShield),
            TokenKind.TaskGroup => self.parse_named_block(NodeKind.TaskGroup),
            TokenKind.Par => self.parse_par_for(),
            TokenKind.Ident => {
                if self.value() == names.VECTOR && self.kind_at(start + 1) == TokenKind.For {
                    self.parse_vector_for()
                } else if self.value() == names.REGION_WORD && self.is_region() {
                    self.parse_named_block(NodeKind.Region)
                } else {
                    self.parse_binary(1)
                }
            }
            TokenKind.Return => {
                self.bump()
                if self.at(TokenKind.Nl) || self.at(TokenKind.Comma) || self.at_end(TokenKind.RBrace) {
                    return Ok(self.add(NodeKind.Return, start, start, NONE, 0))
                }
                let value = self.parse_expr()?
                Ok(self.add(NodeKind.Return, start, self.last_of(value), value, 0))
            }
            TokenKind.Break => Ok(self.leaf(NodeKind.Break, 0)),
            TokenKind.Continue => Ok(self.leaf(NodeKind.Continue, 0)),
            _ => self.parse_binary(1),
        }
    }

    // A node for the next token alone.
    fn leaf(inout self, kind: NodeKind, a: u32) -> u32 {
        let at = self.pos
        self.bump()
        self.add(kind, at, at, a, 0)
    }

    // A block behind one word.
    fn parse_marked_block(inout self, kind: NodeKind) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let block = self.parse_block()?
        Ok(self.finish(kind, start, block, 0))
    }

    // Whether `region` here starts a block, and is not a name. Another name never follows one, but for the `reduce(` of a `par for`.
    fn is_region(self) -> bool {
        var next = self.pos + 1
        while self.kind_at(next) == TokenKind.Nl { next += 1 }
        if self.kind_at(next) != TokenKind.Ident { return false }
        self.kind_at(next + 1) == TokenKind.LBrace || (next == self.pos + 1 && self.kind_at(next + 1) != TokenKind.LParen)
    }

    fn parse_named_block(inout self, kind: NodeKind) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        // `region` can end a line, as it can be a name.
        while self.at(TokenKind.Nl) { self.bump() }
        let name = self.expect_ident()?
        let block = self.parse_block()?
        Ok(self.finish(kind, start, name, block))
    }

    fn parse_if(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        if self.at(TokenKind.Let) {
            return Err(self.error(ErrorKind.IfLet, start, self.pos))
        }
        let condition = self.parse_expr()?
        let block = self.parse_block()?
        var otherwise = NONE
        if self.eat(TokenKind.Else) {
            otherwise = if self.at(TokenKind.If) { self.parse_if()? } else { self.parse_block()? }
        } else {
            self.if_end = self.pos - 1
        }
        let at = self.extra_place()
        self.tree.extra.push(block)
        self.tree.extra.push(otherwise)
        Ok(self.finish(NodeKind.If, start, condition, at))
    }

    fn parse_match(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let value = self.parse_expr()?
        self.open_brace()?
        self.skip_newlines()
        let from = self.waiting.len()
        while !self.at_end(TokenKind.RBrace) {
            let pattern = self.parse_pattern()?
            let _ = self.expect(TokenKind.FatArrow)?
            let body = self.parse_expr()?
            let arm = self.add(NodeKind.Arm, self.first_of(pattern), self.last_of(body), pattern, body)
            self.waiting.push(arm)
            if !self.eat(TokenKind.Comma) { self.expect_line_end(ErrorKind.LineEndOfArm)? }
            self.skip_newlines()
        }
        let _ = self.expect(TokenKind.RBrace)?
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.finish(NodeKind.Match, start, value, at))
    }

    // `fn[&a, move b](x: T, inout y) -> R => value`, or with a block.
    fn parse_closure(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let from = self.waiting.len()
        if self.eat(TokenKind.LBracket) {
            while !self.at_end(TokenKind.RBracket) {
                let first = self.pos
                let kind = if self.eat(TokenKind.Amp) {
                    NodeKind.InoutCapture
                } else if self.eat(TokenKind.Move) {
                    NodeKind.MoveCapture
                } else {
                    return Err(self.error_here(ErrorKind.Capture))
                }
                let name = self.expect_ident_or_self()?
                let capture = self.finish(kind, first, name, 0)
                self.waiting.push(capture)
                if !self.eat(TokenKind.Comma) { break }
            }
            let _ = self.expect(TokenKind.RBracket)?
        }
        let captures = self.count_from(from)
        let _ = self.expect(TokenKind.LParen)?
        while !self.at_end(TokenKind.RParen) {
            let kind = if self.eat(TokenKind.Inout) { NodeKind.InoutClosureParam } else { NodeKind.ClosureParam }
            let first = self.pos
            let name = self.expect_ident()?
            let param = if self.eat(TokenKind.Colon) {
                let ty = self.parse_type()?
                self.add(kind, first, self.last_of(ty), name, ty)
            } else {
                self.add(kind, first, first, name, NONE)
            }
            self.waiting.push(param)
            if !self.eat(TokenKind.Comma) { break }
        }
        let _ = self.expect(TokenKind.RParen)?
        let params = self.count_from(from) - captures
        let result = if self.eat(TokenKind.Arrow) { self.parse_type()? } else { NONE }
        let body = if self.eat(TokenKind.FatArrow) { self.parse_expr()? } else { self.parse_block()? }
        let at = self.extra_place()
        self.tree.extra.push(result)
        self.tree.extra.push(captures)
        self.tree.extra.push(params)
        self.take_list(from)
        Ok(self.add(NodeKind.Closure, start, self.last_of(body), body, at))
    }

    // `checked` in front of an index, an argument or a divisor, which keeps the check at run time. Anywhere else, and
    // where nothing that it could mark comes next, it is a name. Gives its token.
    pub fn eat_checked(inout self) -> Option[usize] {
        let at = self.pos
        if self.value() != names.CHECKED || !self.at(TokenKind.Ident) { return None }
        let next = self.kind_at(at + 1)
        // `checked ..end` marks the end of a range from the start.
        let is_open_range = next == TokenKind.DotDot && self.kind_at(at + 2) != TokenKind.RBracket
        if ends_checked(next) && !is_open_range { return None }
        self.bump()
        Some(at)
    }

    // `value`, with the `checked` that came in front of it, if any.
    pub fn marked(inout self, mark: Option[usize], value: u32) -> u32 {
        match mark {
            Some(at) => self.add(NodeKind.Checked, at, self.last_of(value), value, 0),
            None => value,
        }
    }

    // Operators that bind at least as strong as `least`, which is not 0.
    fn parse_binary(inout self, least: u8) -> Result[u32, ParseError] {
        var left = self.parse_operand()?
        loop {
            let op = self.kind()
            let level = precedence(op)
            if level < least { return Ok(left) }
            self.bump()
            let mark = if op == TokenKind.Slash || op == TokenKind.Percent { self.eat_checked() } else { None }
            let value = self.parse_binary(level + 1)?
            let right = self.marked(mark, value)
            left = self.add(binary_kind(op), self.first_of(left), self.last_of(right), left, right)
        }
    }

    fn parse_operand(inout self) -> Result[u32, ParseError] {
        match self.kind() {
            TokenKind.Minus => self.parse_unary(NodeKind.Neg),
            TokenKind.Bang => self.parse_unary(NodeKind.Not),
            _ => {
                let value = self.parse_primary()?
                self.parse_postfix(value)
            }
        }
    }

    fn parse_unary(inout self, kind: NodeKind) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let value = self.parse_operand()?
        Ok(self.add(kind, start, self.last_of(value), value, 0))
    }

    fn parse_primary(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        match self.kind() {
            TokenKind.Ident => self.parse_name(),
            TokenKind.IntLit => Ok(self.leaf(NodeKind.Int, 0)),
            TokenKind.FloatLit => Ok(self.leaf(NodeKind.Float, 0)),
            TokenKind.StrLit => Ok(self.leaf(NodeKind.Str, 0)),
            TokenKind.CharLit => Ok(self.leaf(NodeKind.Char, 0)),
            TokenKind.True => Ok(self.leaf(NodeKind.Bool, 1)),
            TokenKind.False => Ok(self.leaf(NodeKind.Bool, 0)),
            TokenKind.FStrLit => self.parse_fstr(),
            TokenKind.Unsafe => self.parse_marked_block(NodeKind.Unsafe),
            TokenKind.At => self.parse_block_attribute(),
            TokenKind.LParen => {
                self.bump()
                if self.eat(TokenKind.RParen) {
                    return Ok(self.finish(NodeKind.Unit, start, 0, 0))
                }
                let first = self.parse_expr()?
                if !self.eat(TokenKind.Comma) {
                    let _ = self.expect(TokenKind.RParen)?
                    return Ok(first)
                }
                let from = self.waiting.len()
                self.waiting.push(first)
                self.parse_elements(NodeKind.Tuple, TokenKind.RParen, start, from)
            }
            TokenKind.LBracket => {
                self.bump()
                self.parse_elements(NodeKind.Array, TokenKind.RBracket, start, self.waiting.len())
            }
            TokenKind.Pipe => Err(self.error_here(ErrorKind.PipeClosure)),
            TokenKind.OrOr => Err(self.error_here(ErrorKind.PipeClosure)),
            TokenKind.Else => Err(self.lone_else()),
            _ => Err(self.error_here(ErrorKind.Expr)),
        }
    }

    // The expressions up to `close`, with a `,` between them. Those from `from` on in `waiting` belong to them.
    fn parse_elements(inout self, kind: NodeKind, close: TokenKind, start: usize, from: usize) -> Result[u32, ParseError] {
        while !self.at_end(close) {
            let value = self.parse_expr()?
            self.waiting.push(value)
            if !self.eat(TokenKind.Comma) { break }
        }
        let _ = self.expect(close)?
        let (at, count) = (self.extra_place(), self.count_from(from))
        self.take_list(from)
        Ok(self.finish(kind, start, at, count))
    }

    @cold
    fn lone_else(self) -> ParseError {
        var before = self.pos
        while before > 0 && (before == self.pos || self.kind_at(before) == TokenKind.Nl) { before -= 1 }
        self.error_here(if before == self.if_end && !self.is_inner { ErrorKind.ElseBehindIf } else { ErrorKind.LoneElse })
    }

    // `@fast_math { .. }`
    fn parse_block_attribute(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        self.bump()
        let name = self.expect_ident()?
        if name != names.FAST_MATH {
            return Err(self.error(if name == names.RELAXED { ErrorKind.RelaxedName } else { ErrorKind.BlockAttribute }, start, self.pos - 1))
        }
        let block = self.parse_block()?
        Ok(self.finish(NodeKind.Relaxed, start, block, 0))
    }

    // What starts with a name: `x`, `f(a)`, `f[T](a)`, `Point(x: 1)`, `List[i64]`.
    fn parse_name(inout self) -> Result[u32, ParseError] {
        let start = self.pos
        let name = self.value()
        // `self` and `Self` are values and types that are there; nothing can have the other words as its name.
        if names.is_reserved(name) && name > names.SELF_TYPE {
            return Err(self.error_here(ErrorKind.Name))
        }
        self.bump()
        match self.kind() {
            TokenKind.LParen => {
                self.bump()
                self.parse_call(start, name, self.waiting.len())
            }
            TokenKind.LBracket => self.parse_name_with_brackets(start, name),
            TokenKind.LBrace => {
                if self.is_upper(start) { self.check_braced_struct(start)? }
                Ok(self.add(NodeKind.Name, start, start, name, 0))
            }
            TokenKind.Lt => {
                if self.is_upper(start) {
                    match self.angle_generics(self.pos, true) {
                        Some(e) => return Err(e)
                        None => {}
                    }
                }
                Ok(self.add(NodeKind.Name, start, start, name, 0))
            }
            _ => Ok(self.add(NodeKind.Name, start, start, name, 0)),
        }
    }

    // A name in front of a `[`, which starts type arguments or an index.
    fn parse_name_with_brackets(inout self, start: usize, name: u32) -> Result[u32, ParseError] {
        let from = self.waiting.len()
        let is_upper = self.is_upper(start)
        // `xs[i]` is an index if no `(` comes behind it, whatever is in it. `checked` marks one too.
        if is_upper || (self.behind_brackets() == TokenKind.LParen && !self.has_checked_index()) {
            let saved = self.here()
            self.bump()
            match self.parse_type_args() {
                Ok(_) => {
                    if !self.at(TokenKind.LParen) && (!is_upper || self.is_table_index(start, from)) { self.go_back(saved) }
                }
                Err(e) => {
                    if is_upper && syntax_errors.is_rust(e.kind) { return Err(e) }
                    self.go_back(saved)
                }
            }
        }
        let end = self.pos - 1
        if is_upper && self.at(TokenKind.LBrace) { self.check_braced_struct(start)? }
        if self.eat(TokenKind.LParen) { return self.parse_call(start, name, from) }
        let count = self.count_from(from)
        if count == 0 { return Ok(self.add(NodeKind.Name, start, start, name, 0)) }
        let at = self.extra_place()
        self.tree.extra.push(names.NO_NAME)
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.add(NodeKind.TypeName, start, end, name, at))
    }

    // Whether `checked` stands in front of an index behind the `[` that is next.
    fn has_checked_index(self) -> bool {
        let at = self.pos + 1
        self.kind_at(at) == TokenKind.Ident && self.value_at(at) == names.CHECKED && !ends_checked(self.kind_at(at + 1))
    }

    // What comes behind the `]` of the `[` that is next.
    fn behind_brackets(self) -> TokenKind {
        var depth = 0usize
        var i = self.pos
        loop {
            match self.kind_at(i) {
                TokenKind.LBracket => { depth += 1 }
                TokenKind.RBracket => {
                    depth -= 1
                    if depth == 0 { return self.kind_at(i + 1) }
                }
                TokenKind.Eof => return TokenKind.Eof
                _ => {}
            }
            i += 1
        }
    }

    // After `NAME[args]`, whether this is an element of a constant table and not a type with arguments. Types other
    // than the primitives start with a capital letter. The name is token `name`, the arguments are from `from` on in
    // `waiting`.
    fn is_table_index(self, name: usize, from: usize) -> bool {
        if self.waiting.len() != from + 1 { return false }
        let arg = self.waiting[checked from]
        let first = self.first_of(arg)
        // The token of the name of a type.
        let at = match self.kind_of(arg) {
            NodeKind.NameType => self.name_of_type(first),
            NodeKind.AppType => self.name_of_type(first),
            NodeKind.UnitType => return false
            NodeKind.TupleType => return false
            NodeKind.PtrType => return false
            NodeKind.FnType => return false
            NodeKind.CFnType => return false
            _ => {
                // A number or another value: the name of a constant has no small letters.
                if !self.at(TokenKind.Dot) { return true }
                let bytes = self.names.name(self.value_at(name)).as_bytes()
                return bytes.len() > 1 && !bytes.iter().any(fn(b) => lexer.is_lower(b))
            }
        }
        // PascalCase type names (`Ptr`, `List`, `Option`) take type arguments even when the argument is a lowercase C type (`Ptr[sqlite3].null()`).
        // Only ALL-UPPERCASE constant table names (`TABLE[i]`, `A[i]`) are indexed by lowercase variables.
        let name_bytes = self.names.name(self.value_at(name)).as_bytes()
        if name_bytes.iter().any(fn(c) => lexer.is_lower(c)) { return false }
        let b = self.names.name(self.value_at(at)).as_bytes()[checked 0]
        (lexer.is_lower(b) || b == 95u8) && !names.is_primitive(self.value_at(at))
    }

    // The token of the name of a type that starts at token `first`: behind its module, if it has one.
    fn name_of_type(self, first: usize) -> usize {
        if self.kind_at(first + 1) == TokenKind.Dot { first + 2 } else { first }
    }

    // The rest of a call or of a struct behind its `(`. Its type arguments are from `from` on in `waiting`.
    fn parse_call(inout self, start: usize, name: u32, from: usize) -> Result[u32, ParseError] {
        let type_args = self.count_from(from)
        var kind = NodeKind.Call
        if self.at(TokenKind.Ident) && self.kind_at(self.pos + 1) == TokenKind.Colon {
            kind = NodeKind.StructLit
            while !self.at_end(TokenKind.RParen) {
                let first = self.pos
                let field = self.expect_ident()?
                let _ = self.expect(TokenKind.Colon)?
                let value = self.parse_expr()?
                let init = self.add(NodeKind.FieldInit, first, self.last_of(value), field, value)
                self.waiting.push(init)
                if !self.eat(TokenKind.Comma) { break }
            }
            let _ = self.expect(TokenKind.RParen)?
        } else {
            self.parse_args(false)?
        }
        let (at, count) = (self.extra_place(), self.count_from(from) - type_args)
        self.tree.extra.push(type_args)
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.finish(kind, start, name, at))
    }

    // The arguments behind a `(`, to `waiting`, and the `)`.
    fn parse_args(inout self, can_have_names: bool) -> Result[(), ParseError] {
        while !self.at_end(TokenKind.RParen) {
            let arg = self.parse_arg(can_have_names)?
            self.waiting.push(arg)
            if !self.eat(TokenKind.Comma) { break }
        }
        let _ = self.expect(TokenKind.RParen)?
        Ok(())
    }

    fn parse_arg(inout self, can_have_names: bool) -> Result[u32, ParseError] {
        let start = self.pos
        var name = names.NO_NAME
        if can_have_names && self.at(TokenKind.Ident) && self.kind_at(start + 1) == TokenKind.Colon {
            name = self.expect_ident()?
            self.bump()
        }
        match self.kind() {
            TokenKind.Amp => {
                self.bump()
                if self.value() == names.MUT && self.at(TokenKind.Ident) { self.check_and_mut()? }
                let value = self.parse_expr()?
                return Ok(self.add(NodeKind.InoutArg, start, self.last_of(value), value, name))
            }
            TokenKind.Move => {
                self.bump()
                let value = self.parse_expr()?
                return Ok(self.add(NodeKind.MoveArg, start, self.last_of(value), value, name))
            }
            _ => {}
        }
        let mark = if self.value() == names.CHECKED && !self.calls_checked() { self.eat_checked() } else { None }
        let inner = self.parse_expr()?
        let value = self.marked(mark, inner)
        if name == names.NO_NAME && self.first_of(value) == start { return Ok(value) }
        Ok(self.add(NodeKind.NamedArg, start, self.last_of(value), value, name))
    }

    // `f(checked(x))` calls a function with that name.
    @cold
    fn calls_checked(self) -> bool {
        let i = self.pos
        self.kind_at(i + 1) == TokenKind.LParen && self.tokens.list[checked i].start + 7 == self.tokens.list[checked i + 1].start
    }

    // The error for `f(&mut x)` of Rust, behind the `&`.
    @cold
    fn check_and_mut(self) -> Result[(), ParseError] {
        let next = self.kind_at(self.pos + 1)
        if next == TokenKind.Ident || next == TokenKind.LParen || next == TokenKind.Star {
            return Err(self.error(ErrorKind.AndMut, self.pos - 1, self.pos))
        }
        Ok(())
    }

    // What comes behind `value`: `.x`, `[i]`, `(a)` and `?`.
    fn parse_postfix(inout self, start: u32) -> Result[u32, ParseError] {
        var value = start
        loop {
            match self.kind() {
                TokenKind.Dot => { value = self.parse_member(value)? }
                TokenKind.LBracket => { value = self.parse_index(value)? }
                TokenKind.LParen => {
                    if !is_callable(self.kind_of(value)) { return Ok(value) }
                    self.bump()
                    let from = self.waiting.len()
                    self.parse_args(false)?
                    let (at, count) = (self.extra_place(), self.count_from(from))
                    self.tree.extra.push(count)
                    self.take_list(from)
                    value = self.finish(NodeKind.CallValue, self.first_of(value), value, at)
                }
                TokenKind.Question => {
                    self.bump()
                    value = self.finish(NodeKind.Try, self.first_of(value), value, 0)
                }
                TokenKind.Colon => {
                    self.check_double_colon()?
                    return Ok(value)
                }
                TokenKind.Bang => {
                    let next = self.kind_at(self.pos + 1)
                    if (next == TokenKind.LParen || next == TokenKind.LBracket) && self.kind_of(value) == NodeKind.Name {
                        return Err(self.error(ErrorKind.Macro, self.first_of(value), self.pos))
                    }
                    return Ok(value)
                }
                _ => return Ok(value)
            }
        }
    }

    // `[i]`, `[a..b]`, `[a..]`, `[..b]` or `[..]` behind `base`.
    fn parse_index(inout self, base: u32) -> Result[u32, ParseError] {
        let start = self.first_of(base)
        self.bump()
        let mark = self.eat_checked()
        var first = NONE
        if !self.at(TokenKind.DotDot) {
            let value = self.parse_expr()?
            first = self.marked(mark, value)
        }
        if !self.eat(TokenKind.DotDot) {
            let _ = self.expect(TokenKind.RBracket)?
            return Ok(self.finish(NodeKind.Index, start, base, first))
        }
        var last = NONE
        if !self.at(TokenKind.RBracket) {
            last = self.parse_expr()?
            // One mark is enough for both.
            if first == NONE { last = self.marked(mark, last) }
        }
        let _ = self.expect(TokenKind.RBracket)?
        let at = self.extra_place()
        self.tree.extra.push(first)
        self.tree.extra.push(last)
        Ok(self.finish(NodeKind.Slice, start, base, at))
    }

    // `.x`, `.0`, `.f(a)`, `.f[T](a)` behind `base`, or the type `math.Vec2[i64]`, whose module is `base`.
    fn parse_member(inout self, base: u32) -> Result[u32, ParseError] {
        let start = self.first_of(base)
        self.bump()
        if self.at(TokenKind.IntLit) && self.tokens.ints[checked self.value().to_usize()].suffix == names.NO_NAME {
            self.bump()
            return Ok(self.finish(NodeKind.TupleField, start, base, 0))
        }
        let name_at = self.pos
        let name = self.expect_name()?
        let from = self.waiting.len()
        if self.at(TokenKind.LBracket) {
            let behind = self.behind_brackets()
            let can_be_type = behind == TokenKind.Dot && self.kind_of(base) == NodeKind.Name && self.is_upper(name_at)
            if can_be_type || (behind == TokenKind.LParen && !self.has_checked_index()) {
                let saved = self.here()
                self.bump()
                let is_right = self.parse_type_args().is_ok()
                if is_right && can_be_type && !self.is_table_index(name_at, from) {
                    let (at, count) = (self.extra_place(), self.count_from(from))
                    self.tree.extra.push(self.tree.nodes[checked (self.part.nodes + base).to_usize()].a)
                    self.tree.extra.push(count)
                    self.take_list(from)
                    return Ok(self.finish(NodeKind.TypeName, start, name, at))
                }
                if !is_right || can_be_type { self.go_back(saved) }
            }
        }
        if !self.eat(TokenKind.LParen) {
            return Ok(self.add(NodeKind.Field, start, name_at, base, name))
        }
        let type_args = self.count_from(from)
        self.parse_args(true)?
        let (at, count) = (self.extra_place(), self.count_from(from) - type_args)
        self.tree.extra.push(name)
        self.tree.extra.push(type_args)
        self.tree.extra.push(count)
        self.take_list(from)
        Ok(self.finish(NodeKind.MethodCall, start, base, at))
    }

    // The error for `Point { x: 1 }` of Rust, whose name is token `name`, in front of its `{`.
    fn check_braced_struct(inout self, name: usize) -> Result[(), ParseError] {
        var look = self.pos + 1
        while self.kind_at(look) == TokenKind.Nl { look += 1 }
        if self.kind_at(look) != TokenKind.Ident || self.kind_at(look + 1) != TokenKind.Colon {
            return Ok(())
        }
        let open = self.pos
        self.bump()
        self.skip_newlines()
        // Only a struct without errors gets a fix.
        while !self.at_end(TokenKind.RBrace) {
            if self.expect_ident().is_err() || self.expect(TokenKind.Colon).is_err() || self.parse_expr().is_err() {
                return Err(self.error(ErrorKind.BracedStructStart, name, open))
            }
            let goes_on = self.eat(TokenKind.Comma)
            self.skip_newlines()
            if !goes_on { break }
        }
        if !self.eat(TokenKind.RBrace) {
            return Err(self.error(ErrorKind.BracedStructStart, name, open))
        }
        Err(self.error(ErrorKind.BracedStruct, name, self.pos - 1))
    }
}
