// Blocks, statements and expressions: `crates/ks_syntax/src/parser/exprs.rs`.

use ast.ArgMark
use ast.AssignOp
use ast.BinOp
use ast.Block
use ast.CallArg
use ast.Expr
use ast.ExprKind
use ast.FieldInit
use ast.MatchArm
use ast.ParIter
use ast.ParReduce
use ast.ParReduceOp
use ast.Stmt
use ast.StmtKind
use ast.TypeArg
use ast.TypeExpr
use ast.UnaryOp
use diag
use diag.Applicability
use diag.Fix
use diag.TextEdit
use lexer.Span
use lexer.TokenKind
use parser.Code
use parser.ParseError
use parser.Parser
use parser.fstr
use parser.types

// An error with a hint and one fix that can be applied without a look at it.
pub fn fixable(code: Code, message: Str, hint: Str, span: Span, fix: Str, at: Span, replacement: Str) -> ParseError {
    ParseError(
        code: code,
        message: message.to_string(),
        hint: Some(hint.to_string()),
        span: span,
        fixes: diag.one_fix(Fix.single(fix, Applicability.MachineApplicable, at, replacement)),
    )
}

// The name, if `expr` is only one.
fn ident_name(expr: Expr) -> Option[String] {
    match expr.kind {
        ExprKind.Ident(name) => Some(name.copy()),
        _ => None,
    }
}

fn assign_op(kind: TokenKind) -> Option[AssignOp] {
    match kind {
        TokenKind.Eq => Some(AssignOp.Assign),
        TokenKind.PlusEq => Some(AssignOp.AddAssign),
        TokenKind.MinusEq => Some(AssignOp.SubAssign),
        TokenKind.StarEq => Some(AssignOp.MulAssign),
        TokenKind.SlashEq => Some(AssignOp.DivAssign),
        TokenKind.PercentEq => Some(AssignOp.RemAssign),
        TokenKind.AmpEq => Some(AssignOp.BitAndAssign),
        TokenKind.PipeEq => Some(AssignOp.BitOrAssign),
        TokenKind.CaretEq => Some(AssignOp.BitXorAssign),
        TokenKind.ShlEq => Some(AssignOp.ShlAssign),
        TokenKind.ShrEq => Some(AssignOp.ShrAssign),
        _ => None,
    }
}

fn binop_prec(kind: TokenKind) -> Option[(u8, BinOp)] {
    match kind {
        TokenKind.OrOr => Some((1u8, BinOp.Or)),
        TokenKind.AndAnd => Some((2u8, BinOp.And)),
        TokenKind.EqEq => Some((3u8, BinOp.Eq)),
        TokenKind.BangEq => Some((3u8, BinOp.Ne)),
        TokenKind.Lt => Some((3u8, BinOp.Lt)),
        TokenKind.LtEq => Some((3u8, BinOp.Le)),
        TokenKind.Gt => Some((3u8, BinOp.Gt)),
        TokenKind.GtEq => Some((3u8, BinOp.Ge)),
        TokenKind.Pipe => Some((4u8, BinOp.BitOr)),
        TokenKind.Caret => Some((5u8, BinOp.BitXor)),
        TokenKind.Amp => Some((6u8, BinOp.BitAnd)),
        TokenKind.Shl => Some((7u8, BinOp.Shl)),
        TokenKind.Shr => Some((7u8, BinOp.Shr)),
        TokenKind.Plus => Some((8u8, BinOp.Add)),
        TokenKind.Minus => Some((8u8, BinOp.Sub)),
        TokenKind.Star => Some((9u8, BinOp.Mul)),
        TokenKind.Slash => Some((9u8, BinOp.Div)),
        TokenKind.Percent => Some((9u8, BinOp.Rem)),
        _ => None,
    }
}

// Whether nothing that `checked` could mark comes with this token.
fn ends_checked(next: TokenKind) -> bool {
    match next {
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
        _ => binop_prec(next).is_some(),
    }
}

// `index`, with the `checked` that came in front of it, if any.
fn marked(checked_span: Option[Span], move index: Expr) -> Expr {
    match checked_span {
        Some(span) => {
            let full = span.merge(index.span)
            Expr(kind: ExprKind.Checked(Box.new(move index)), span: full)
        }
        None => index,
    }
}

// Whether a `(` behind this calls it.
fn is_callable(kind: ExprKind) -> bool {
    match kind {
        ExprKind.Index(_, _) => true,
        ExprKind.Call(_, _, _) => true,
        ExprKind.MethodCall(_, _, _, _) => true,
        ExprKind.CallValue(_, _) => true,
        _ => false,
    }
}

impl Parser {
    // The block of a construct: a function, `if`, `for`, `unsafe` and so on.
    pub fn parse_block(inout self) -> Result[Block, ParseError] {
        let start = self.open_brace()?
        self.parse_block_rest(start)
    }

    // A block after its `{`.
    fn parse_block_rest(inout self, start: Span) -> Result[Block, ParseError] {
        self.skip_newlines()
        var stmts = List[Stmt].new()
        var tail: Option[Box[Expr]] = None

        while !self.at_end(TokenKind.RBrace) {
            self.check_block_end()?
            let at = self.pos
            let stmt = match self.parse_stmt() {
                Ok(stmt) => stmt,
                Err(e) => {
                    self.recover_stmt(at, move e)?
                    self.skip_newlines()
                    continue
                }
            }
            match self.expect_line_end("a statement", "") {
                Ok(_) => {}
                Err(e) => self.recover_stmt(at, move e)?
            }
            self.skip_newlines()

            if self.at(TokenKind.RBrace) {
                let span = stmt.span
                match move stmt.kind {
                    StmtKind.Expr(e) => { tail = Some(Box.new(move e)) }
                    kind => stmts.push(Stmt(kind: kind, span: span))
                }
                break
            }
            stmts.push(move stmt)
        }

        let end = self.expect(TokenKind.RBrace, "`}`")?
        Ok(Block(stmts: stmts, tail: tail, span: start.merge(end)))
    }

    // `a, b)` after the `(` of a binding.
    fn parse_names(inout self) -> Result[List[String], ParseError] {
        var names = List[String].new()
        while !self.at_end(TokenKind.RParen) {
            let (name, _) = self.expect_ident()?
            names.push(move name)
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        let _ = self.expect(TokenKind.RParen, "`)`")?
        Ok(names)
    }

    // `: T`, if it is there.
    fn parse_opt_type(inout self) -> Result[Option[TypeExpr], ParseError] {
        if self.eat(TokenKind.Colon) { Ok(Some(self.parse_type_expr()?)) } else { Ok(None) }
    }

    pub fn parse_stmt(inout self) -> Result[Stmt, ParseError] {
        let start = self.peek().span
        if self.peek().kind.is_word("const") && self.peek_at(1).kind.is_ident() {
            return Err(ParseError.with_hint(
                Code.E0039,
                "KS-Lang has no `const` in a function".to_string(),
                "write `let`, or put `comptime let NAME: T = ...` outside the function",
                start,
            ))
        }
        match self.peek().kind {
            TokenKind.Let => self.parse_binding(start),
            TokenKind.Var => self.parse_binding(start),
            TokenKind.For => self.parse_for(start),
            TokenKind.While => {
                let _ = self.bump()
                self.no_let_condition(
                    start,
                    "while",
                    "use `loop` with `match`: `loop { match value { Some(x) => { ... }, _ => break } }`",
                )?
                let cond = self.parse_expr()?
                let body = self.parse_block()?
                let span = start.merge(body.span)
                Ok(Stmt(kind: StmtKind.While(cond: cond, body: body), span: span))
            }
            TokenKind.Loop => {
                let _ = self.bump()
                let body = self.parse_block()?
                let span = start.merge(body.span)
                Ok(Stmt(kind: StmtKind.Loop(body: body), span: span))
            }
            TokenKind.Defer => self.parse_defer(start),
            TokenKind.ErrDefer => self.parse_defer(start),
            _ => {
                let expr = self.parse_expr()?
                match assign_op(self.peek().kind) {
                    Some(op) => {
                        let _ = self.bump()
                        let mark = if op == AssignOp.DivAssign || op == AssignOp.RemAssign { self.eat_checked() } else { None }
                        let value = marked(mark, self.parse_expr()?)
                        let span = expr.span.merge(value.span)
                        Ok(Stmt(kind: StmtKind.Assign(target: expr, op: op, value: value), span: span))
                    }
                    None => {
                        let span = expr.span
                        Ok(Stmt(kind: StmtKind.Expr(expr), span: span))
                    }
                }
            }
        }
    }

    // `let` or `var`, which comes next.
    fn parse_binding(inout self, start: Span) -> Result[Stmt, ParseError] {
        let first = self.bump()
        let mutable = first.kind == TokenKind.Var
        if self.eat(TokenKind.LParen) {
            let names = self.parse_names()?
            let ty = self.parse_opt_type()?
            let _ = self.expect(TokenKind.Eq, "`=`")?
            let value = self.parse_expr()?
            let span = start.merge(value.span)
            return Ok(Stmt(kind: StmtKind.TupleBinding(mutable: mutable, names: names, ty: ty, value: value), span: span))
        }
        let (name, name_span) = self.expect_ident()?
        if !mutable && name.as_str() == "mut" && !self.at(TokenKind.Colon) && !self.at(TokenKind.Eq) {
            let kw_span = start.merge(name_span)
            return Err(fixable(
                Code.E0039,
                "Rust `let mut` is written `var` in KS-Lang",
                "replace `let mut` with `var`",
                kw_span,
                "replace `let mut` with `var`",
                kw_span,
                "var",
            ))
        }
        let ty = self.parse_opt_type()?
        let _ = self.expect(TokenKind.Eq, "`=`")?
        let value = self.parse_expr()?
        let span = start.merge(value.span)
        Ok(Stmt(kind: StmtKind.Binding(mutable: mutable, name: name, ty: ty, value: value), span: span))
    }

    fn parse_for(inout self, start: Span) -> Result[Stmt, ParseError] {
        let _ = self.bump()
        var bindings = List[String].new()
        let is_tuple = self.eat(TokenKind.LParen)
        if is_tuple {
            bindings = self.parse_names()?
        } else {
            let (name, _) = self.expect_ident()?
            bindings.push(move name)
        }
        let _ = self.expect(TokenKind.In, "`in`")?
        let first_expr = self.parse_expr()?
        if !is_tuple && self.eat(TokenKind.DotDot) {
            let end_expr = self.parse_expr()?
            let body = self.parse_block()?
            let span = start.merge(body.span)
            let variable = bindings.pop().unwrap()
            Ok(Stmt(kind: StmtKind.For(variable: variable, start: first_expr, end: end_expr, body: body), span: span))
        } else {
            let body = self.parse_block()?
            let span = start.merge(body.span)
            Ok(Stmt(kind: StmtKind.ForIter(bindings: bindings, is_tuple: is_tuple, iter: first_expr, body: body), span: span))
        }
    }

    fn parse_defer(inout self, start: Span) -> Result[Stmt, ParseError] {
        let first = self.bump()
        let is_err = first.kind == TokenKind.ErrDefer
        let body = if self.at(TokenKind.LBrace) {
            self.parse_block()?
        } else {
            let inner = self.parse_stmt()?
            let span = inner.span
            var stmts = List[Stmt].with_capacity(1)
            stmts.push(move inner)
            Block(stmts: stmts, tail: None, span: span)
        }
        let span = start.merge(body.span)
        Ok(Stmt(kind: if is_err { StmtKind.ErrDefer(body) } else { StmtKind.Defer(body) }, span: span))
    }

    pub fn parse_expr(inout self) -> Result[Expr, ParseError] {
        let start = self.peek().span
        match self.peek().kind {
            TokenKind.If => self.parse_if(),
            TokenKind.Match => self.parse_match(),
            TokenKind.Fn => self.parse_closure(),
            TokenKind.Move => {
                let _ = self.bump()
                let inner = self.parse_expr()?
                let span = start.merge(inner.span)
                Ok(Expr(kind: ExprKind.Move(Box.new(move inner)), span: span))
            }
            TokenKind.LBrace => {
                let _ = self.bump()
                let b = self.parse_block_rest(start)?
                let span = b.span
                Ok(Expr(kind: ExprKind.Block(b), span: span))
            }
            TokenKind.Comptime => {
                let _ = self.bump()
                let b = self.parse_block()?
                let span = start.merge(b.span)
                Ok(Expr(kind: ExprKind.Comptime(b), span: span))
            }
            TokenKind.Par => self.parse_par_for(),
            TokenKind.TaskGroup => {
                let _ = self.bump()
                let (name, _) = self.expect_ident()?
                let body = self.parse_block()?
                let span = start.merge(body.span)
                Ok(Expr(kind: ExprKind.TaskGroup(name: name, body: body), span: span))
            }
            TokenKind.CancelShield => {
                let _ = self.bump()
                let b = self.parse_block()?
                let span = start.merge(b.span)
                Ok(Expr(kind: ExprKind.CancelShield(b), span: span))
            }
            TokenKind.Region => {
                let _ = self.bump()
                let (name, _) = self.expect_ident()?
                let body = self.parse_block()?
                let span = start.merge(body.span)
                Ok(Expr(kind: ExprKind.Region(name: name, body: body), span: span))
            }
            TokenKind.Return => {
                let _ = self.bump()
                if self.at(TokenKind.Nl) || self.at(TokenKind.RBrace) || self.at(TokenKind.Comma) || self.at(TokenKind.Eof) {
                    return Ok(Expr(kind: ExprKind.Return(None), span: start))
                }
                let val = self.parse_expr()?
                let span = start.merge(val.span)
                Ok(Expr(kind: ExprKind.Return(Some(Box.new(move val))), span: span))
            }
            TokenKind.Break => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.Break, span: start))
            }
            TokenKind.Continue => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.Continue, span: start))
            }
            TokenKind.Ident(name) => {
                if name.as_str() == "vector" && self.pos + 1 < self.tokens.len() && self.peek_at(1).kind == TokenKind.For {
                    self.parse_vector_for()
                } else {
                    self.parse_binary(1u8)
                }
            }
            _ => self.parse_binary(1u8),
        }
    }

    fn parse_vector_for(inout self) -> Result[Expr, ParseError] {
        let start = self.bump_span() // `vector`
        let _ = self.expect(TokenKind.For, "`for`")?
        var width: Option[usize] = None
        if self.eat(TokenKind.LParen) {
            match self.peek().kind {
                TokenKind.IntLit(n, _) => {
                    let span = self.peek().span
                    return Err(fixable(
                        Code.E0002,
                        "the width of `vector for` is given by name",
                        f"write `vector for(width: {n})`; valid widths are 2, 4, 8, or 16".to_string().as_str(),
                        span,
                        "add `width: `",
                        Span.new(span.start, span.start),
                        "width: ",
                    ))
                }
                _ => {}
            }
            let (opt_name, opt_span) = self.expect_ident()?
            if opt_name.as_str() != "width" {
                return Err(ParseError.with_hint(
                    Code.E0002,
                    f"unknown `vector for` option `{opt_name}`; expected `width`".to_string(),
                    "use `vector for(width: 4) i in 0..n { ... }`",
                    opt_span,
                ))
            }
            let _ = self.expect(TokenKind.Colon, "`:`")?
            match self.peek().kind {
                TokenKind.IntLit(v, _) => { width = Some(v.try_to_usize().unwrap_or(0)) }
                _ => return Err(ParseError.with_hint(
                    Code.E0002,
                    "expected integer lane width in `vector for(width: N)`".to_string(),
                    "valid widths are 2, 4, 8, or 16",
                    self.peek().span,
                ))
            }
            let _ = self.bump()
            let _ = self.expect(TokenKind.RParen, "`)`")?
        }
        let (variable, _) = self.expect_ident()?
        let _ = self.expect(TokenKind.In, "`in`")?
        let range_start = self.parse_expr()?
        let _ = self.expect(TokenKind.DotDot, "`..`")?
        let range_end = self.parse_expr()?
        let body = self.parse_block()?
        let span = start.merge(body.span)
        Ok(Expr(
            kind: ExprKind.VectorFor(
                variable: variable,
                start: Box.new(move range_start),
                end: Box.new(move range_end),
                width: width,
                body: body,
            ),
            span: span,
        ))
    }

    fn parse_par_for(inout self) -> Result[Expr, ParseError] {
        let start = self.expect(TokenKind.Par, "`par`")?
        let _ = self.expect(TokenKind.For, "`for`")?
        var grain: Option[Box[Expr]] = None
        var idx_var: Option[String] = None
        var variable = String.new()
        if self.eat(TokenKind.LParen) {
            let (k, kspan) = self.expect_ident()?
            if self.eat(TokenKind.Colon) {
                if k.as_str() != "grain" {
                    return Err(ParseError.with_hint(
                        Code.E0002,
                        f"expected `grain` option in `par for(...)`, found `{k}`".to_string(),
                        "write `par for(grain: 64) i in 0..n { ... }`",
                        kspan,
                    ))
                }
                grain = Some(Box.new(self.parse_expr()?))
                let _ = self.expect(TokenKind.RParen, "`)`")?
            } else {
                let _ = self.expect(TokenKind.Comma, "`,`")?
                let (v, _) = self.expect_ident()?
                let _ = self.expect(TokenKind.RParen, "`)`")?
                idx_var = Some(k)
                variable = v
            }
        }
        if idx_var.is_none() {
            if self.eat(TokenKind.LParen) {
                let (iv, _) = self.expect_ident()?
                let _ = self.expect(TokenKind.Comma, "`,`")?
                let (v, _) = self.expect_ident()?
                let _ = self.expect(TokenKind.RParen, "`)`")?
                idx_var = Some(iv)
                variable = v
            } else {
                let (v, _) = self.expect_ident()?
                variable = v
            }
        }
        let _ = self.expect(TokenKind.In, "`in`")?
        let first_expr = self.parse_expr()?
        let iter = if self.eat(TokenKind.DotDot) {
            let end_expr = self.parse_expr()?
            ParIter.Range(start: Box.new(move first_expr), end: Box.new(move end_expr))
        } else {
            ParIter.Slice(Box.new(move first_expr))
        }
        var reduce: Option[ParReduce] = None
        if self.peek().kind.is_word("reduce") {
            let r_start = self.bump_span()
            let _ = self.expect(TokenKind.LParen, "`(`")?
            let op = if self.eat(TokenKind.Plus) {
                ParReduceOp.Add
            } else if self.eat(TokenKind.Star) {
                ParReduceOp.Mul
            } else if self.peek().kind.is_word("min") {
                let _ = self.bump()
                ParReduceOp.Min
            } else if self.peek().kind.is_word("max") {
                let _ = self.bump()
                ParReduceOp.Max
            } else {
                ParReduceOp.Custom(Box.new(self.parse_expr()?))
            }
            let _ = self.expect(TokenKind.Colon, "`:`")?
            let init = self.parse_expr()?
            let r_end = self.expect(TokenKind.RParen, "`)`")?
            reduce = Some(ParReduce(op: op, init: Box.new(move init), span: r_start.merge(r_end)))
        }
        let body = self.parse_block()?
        let span = start.merge(body.span)
        Ok(Expr(
            kind: ExprKind.ParFor(idx_var: idx_var, variable: variable, iter: iter, grain: grain, reduce: reduce, body: body),
            span: span,
        ))
    }

    // `if let` and `while let` of Rust; the peeked token is after `if` or `while`.
    fn no_let_condition(self, start: Span, word: Str, hint: Str) -> Result[(), ParseError] {
        if !self.at(TokenKind.Let) {
            return Ok(())
        }
        Err(ParseError.with_hint(Code.E0039, f"KS-Lang has no `{word} let`".to_string(), hint, start.merge(self.peek().span)))
    }

    fn parse_if(inout self) -> Result[Expr, ParseError] {
        let start = self.expect(TokenKind.If, "`if`")?
        self.no_let_condition(start, "if", "use `match`: `match value { Some(x) => { ... }, _ => { ... } }`")?
        let cond = self.parse_expr()?
        let then_block = self.parse_block()?
        var end = then_block.span
        var else_branch: Option[Box[Expr]] = None
        if self.eat(TokenKind.Else) {
            let e = if self.at(TokenKind.If) {
                self.parse_if()?
            } else {
                let b = self.parse_block()?
                let span = b.span
                Expr(kind: ExprKind.Block(b), span: span)
            }
            end = e.span
            else_branch = Some(Box.new(move e))
        } else {
            self.if_end = end.end
        }
        Ok(Expr(
            kind: ExprKind.If(cond: Box.new(move cond), then_block: then_block, else_branch: else_branch),
            span: start.merge(end),
        ))
    }

    fn parse_match(inout self) -> Result[Expr, ParseError] {
        let start = self.expect(TokenKind.Match, "`match`")?
        let scrutinee = self.parse_expr()?
        let _ = self.open_brace()?
        self.skip_newlines()
        var arms = List[MatchArm].new()
        while !self.at_end(TokenKind.RBrace) {
            let pattern = self.parse_pattern()?
            let _ = self.expect(TokenKind.FatArrow, "`=>`")?
            let body = self.parse_expr()?
            let span = pattern.span.merge(body.span)
            arms.push(MatchArm(pattern: pattern, body: body, span: span))
            if !self.eat(TokenKind.Comma) {
                self.expect_line_end("a match arm", " or a `,`")?
            }
            self.skip_newlines()
        }
        let end = self.expect(TokenKind.RBrace, "`}`")?
        Ok(Expr(kind: ExprKind.Match(scrutinee: Box.new(move scrutinee), arms: arms), span: start.merge(end)))
    }

    // `checked` in front of an index, an argument or a divisor, which keeps the check at run time. Anywhere
    // else, and where nothing that it could mark comes next, it is a name.
    fn eat_checked(inout self) -> Option[Span] {
        if !self.peek().kind.is_word("checked") {
            return None
        }
        let is_name = ends_checked(self.peek_at(1).kind)
        // `checked ..end` marks the end of a range from the start.
        let open_range = self.peek_at(1).kind == TokenKind.DotDot && self.peek_at(2).kind != TokenKind.RBracket
        if !is_name || open_range { Some(self.bump_span()) } else { None }
    }

    fn parse_binary(inout self, min_prec: u8) -> Result[Expr, ParseError] {
        var lhs = self.parse_unary()?
        loop {
            let (prec, op) = match binop_prec(self.peek().kind) {
                Some(found) => found,
                None => break
            }
            if prec < min_prec {
                break
            }
            let _ = self.bump()
            let mark = if op == BinOp.Div || op == BinOp.Rem { self.eat_checked() } else { None }
            let rhs = marked(mark, self.parse_binary(prec + 1u8)?)
            let span = lhs.span.merge(rhs.span)
            lhs = Expr(kind: ExprKind.Binary(op: op, lhs: Box.new(move lhs), rhs: Box.new(move rhs)), span: span)
        }
        Ok(lhs)
    }

    fn parse_unary(inout self) -> Result[Expr, ParseError] {
        let start = self.peek().span
        let op = match self.peek().kind {
            TokenKind.Minus => UnaryOp.Neg,
            TokenKind.Bang => UnaryOp.Not,
            _ => return self.parse_postfix()
        }
        let _ = self.bump()
        let expr = self.parse_unary()?
        let span = start.merge(expr.span)
        Ok(Expr(kind: ExprKind.Unary(op: op, expr: Box.new(move expr)), span: span))
    }

    fn parse_call_args(inout self, allow_named: bool) -> Result[(List[CallArg], Span), ParseError] {
        var args = List[CallArg].new()
        while !self.at_end(TokenKind.RParen) {
            let a_start = self.peek().span
            var arg_name: Option[String] = None
            if allow_named && self.peek().kind.is_ident() && self.peek_at(1).kind == TokenKind.Colon {
                let (n, _) = self.expect_ident()?
                let _ = self.expect(TokenKind.Colon, "`:`")?
                arg_name = Some(n)
            }
            let value_at = self.peek().span.start
            let mark = if self.eat(TokenKind.Amp) {
                self.no_amp_mut()?
                ArgMark.Inout
            } else if self.eat(TokenKind.Move) {
                ArgMark.Move
            } else {
                ArgMark.None
            }
            // `f(checked(x))` calls a function with that name.
            let is_call = self.peek_at(1).kind == TokenKind.LParen && self.peek().span.end == self.peek_at(1).span.start
            let check = if mark == ArgMark.None && !is_call { self.eat_checked() } else { None }
            let a_expr = marked(check, self.parse_expr()?)
            let a_span = a_start.merge(a_expr.span)
            args.push(CallArg(name: arg_name, value_at: value_at, mark: mark, expr: a_expr, span: a_span))
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        let end = self.expect(TokenKind.RParen, "`)`")?
        Ok((args, end))
    }

    // `&mut x` of Rust; the peeked token is after the `&`.
    fn no_amp_mut(self) -> Result[(), ParseError] {
        let is_mut = self.peek().kind.is_word("mut") &&
            (self.peek_at(1).kind.is_ident() || self.peek_at(1).kind == TokenKind.LParen || self.peek_at(1).kind == TokenKind.Star)
        if !is_mut {
            return Ok(())
        }
        let mut_span = self.peek().span
        Err(fixable(
            Code.E0039,
            "Rust `&mut` call-site marker is written `&` in KS-Lang",
            "replace `&mut x` with `&x` for `inout` arguments",
            self.tokens[checked self.pos - 1].span.merge(mut_span),
            "replace `&mut ` with `&`",
            Span.new(mut_span.start, self.peek_at(1).span.start),
            "",
        ))
    }

    fn parse_postfix(inout self) -> Result[Expr, ParseError] {
        var expr = self.parse_primary()?
        loop {
            if self.eat(TokenKind.Dot) {
                expr = self.parse_member(move expr)?
            } else if self.eat(TokenKind.LBracket) {
                expr = self.parse_index(move expr)?
            } else if is_callable(expr.kind) && self.eat(TokenKind.LParen) {
                let (args, end) = self.parse_call_args(false)?
                let span = expr.span.merge(end)
                expr = Expr(kind: ExprKind.CallValue(callee: Box.new(move expr), args: args), span: span)
            } else if self.eat(TokenKind.Question) {
                let span = expr.span.merge(self.tokens[checked self.pos - 1].span)
                expr = Expr(kind: ExprKind.Try(Box.new(move expr)), span: span)
            } else {
                self.check_rust_double_colon()?
                self.no_macro(expr)?
                break
            }
        }
        Ok(expr)
    }

    // A field, a method call or a tuple index, after the `.`.
    fn parse_member(inout self, move base: Expr) -> Result[Expr, ParseError] {
        var index: Option[usize] = None
        match self.peek().kind {
            TokenKind.IntLit(idx, suffix) => if suffix.name.is_none() { index = Some(idx.wrapping_to_usize()) }
            _ => {}
        }
        if index.is_some() {
            let span = base.span.merge(self.bump_span())
            return Ok(Expr(kind: ExprKind.TupleIndex(base: Box.new(move base), index: index.unwrap()), span: span))
        }
        let (field, f_span) = self.expect_name()?
        var m_type_args = List[TypeArg].new()
        if self.at(TokenKind.LBracket) {
            let saved = self.here()
            let _ = self.bump()
            match self.parse_type_arg_list() {
                Ok((targs, end)) => {
                    if self.at(TokenKind.LParen) {
                        m_type_args = targs
                    } else {
                        // `math.Vec2[i64].new()`
                        let is_type = self.at(TokenKind.Dot) &&
                            types.starts_upper(field.as_str()) &&
                            !self.is_table_index(field.as_str(), targs)
                        // Not a `return` in an arm of a `match`: `field` would count as moved after it.
                        let module: Option[String] = if is_type { ident_name(base) } else { None }
                        if module.is_some() {
                            let kind = ExprKind.TypeApp(qualifier: module, name: field, type_args: targs)
                            return Ok(Expr(kind: kind, span: base.span.merge(end)))
                        }
                        self.go_back(saved)
                    }
                }
                Err(_) => self.go_back(saved)
            }
        }
        if self.eat(TokenKind.LParen) {
            let (args, end) = self.parse_call_args(true)?
            let span = base.span.merge(end)
            Ok(Expr(
                kind: ExprKind.MethodCall(base: Box.new(move base), method: field, type_args: m_type_args, args: args),
                span: span,
            ))
        } else {
            let span = base.span.merge(f_span)
            Ok(Expr(kind: ExprKind.Field(base: Box.new(move base), field: field), span: span))
        }
    }

    // An index or a slice, after the `[`.
    fn parse_index(inout self, move indexed: Expr) -> Result[Expr, ParseError] {
        let mark = self.eat_checked()
        let start = indexed.span
        let base = Box.new(move indexed)
        var first: Option[Box[Expr]] = None
        if !self.at(TokenKind.DotDot) {
            first = Some(Box.new(marked(mark, self.parse_expr()?)))
        }
        let kind = if self.eat(TokenKind.DotDot) {
            var end: Option[Box[Expr]] = None
            if !self.at(TokenKind.RBracket) {
                // One mark is enough for both.
                let end_mark: Option[Span] = if first.is_some() { None } else { mark }
                end = Some(Box.new(marked(end_mark, self.parse_expr()?)))
            }
            ExprKind.Slice(base: base, start: first, end: end)
        } else {
            // No `..`, so an expression came first.
            ExprKind.Index(base: base, index: first.unwrap())
        }
        let end = self.expect(TokenKind.RBracket, "`]`")?
        Ok(Expr(kind: kind, span: start.merge(end)))
    }

    // `name!(...)` of Rust; `expr` came before the peeked token.
    fn no_macro(self, expr: Expr) -> Result[(), ParseError] {
        if !self.at(TokenKind.Bang) || !(self.peek_at(1).kind == TokenKind.LParen || self.peek_at(1).kind == TokenKind.LBracket) {
            return Ok(())
        }
        match expr.kind {
            ExprKind.Ident(ident) => {
                let name = ident.as_str()
                let bang_span = self.peek().span
                var fixes = List[Fix].new()
                let hint = if name == "println" || name == "print" {
                    "use `io.println(...)` / `io.print(...)` (or `f\"...\"` for formatting)"
                } else if name == "format" {
                    "use an f-string `f\"...\"` instead of `format!(...)`"
                } else if name == "vec" {
                    "use `List[T].new()` with `.push(...)` or `List[T].filled(n, val)`"
                } else if name == "assert" && self.peek_at(1).kind == TokenKind.LParen {
                    fixes.push(Fix.single("remove `!` from `assert!`", Applicability.MachineApplicable, bang_span, ""))
                    "use `assert(...)` without `!`"
                } else {
                    "KS-Lang uses functions, `comptime`, and `f\"...\"` strings instead of `!` macros"
                }
                Err(ParseError(
                    code: Code.E0039,
                    message: f"Rust macro `{name}!` is not used in KS-Lang".to_string(),
                    hint: Some(hint.to_string()),
                    span: expr.span.merge(bang_span),
                    fixes: fixes,
                ))
            }
            _ => Ok(()),
        }
    }

    // The expressions up to `close`, with a `,` between them, behind those in `elems`.
    fn parse_exprs_until(inout self, close: TokenKind, inout elems: List[Expr]) -> Result[(), ParseError] {
        while !self.at_end(close) {
            elems.push(self.parse_expr()?)
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        Ok(())
    }

    fn parse_primary(inout self) -> Result[Expr, ParseError] {
        let tok = self.peek().copy()
        match move tok.kind {
            TokenKind.IntLit(v, suffix) => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.IntLit(v, suffix), span: tok.span))
            }
            TokenKind.FloatLit(v, suffix) => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.FloatLit(v, suffix), span: tok.span))
            }
            TokenKind.True => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.BoolLit(true), span: tok.span))
            }
            TokenKind.False => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.BoolLit(false), span: tok.span))
            }
            TokenKind.StrLit(s) => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.StrLit(s), span: tok.span))
            }
            TokenKind.FStrLit(raw) => {
                let _ = self.bump()
                let parts = fstr.parse_fstr_parts(raw.as_str(), tok.span)?
                Ok(Expr(kind: ExprKind.FStr(parts), span: tok.span))
            }
            TokenKind.CharLit(c) => {
                let _ = self.bump()
                Ok(Expr(kind: ExprKind.CharLit(c), span: tok.span))
            }
            TokenKind.Unsafe => {
                let _ = self.bump()
                let b = self.parse_block()?
                let span = tok.span.merge(b.span)
                Ok(Expr(kind: ExprKind.Unsafe(b), span: span))
            }
            TokenKind.At => self.parse_block_attr(tok.span),
            TokenKind.LParen => {
                let _ = self.bump()
                if self.eat(TokenKind.RParen) {
                    return Ok(Expr(kind: ExprKind.UnitLit, span: tok.span.merge(self.tokens[checked self.pos - 1].span)))
                }
                let first = self.parse_expr()?
                if self.eat(TokenKind.Comma) {
                    var elems = List[Expr].with_capacity(1)
                    elems.push(move first)
                    self.parse_exprs_until(TokenKind.RParen, &elems)?
                    let end = self.expect(TokenKind.RParen, "`)`")?
                    return Ok(Expr(kind: ExprKind.TupleLit(elems), span: tok.span.merge(end)))
                }
                let _ = self.expect(TokenKind.RParen, "`)`")?
                Ok(first)
            }
            TokenKind.LBracket => {
                let _ = self.bump()
                var elems = List[Expr].new()
                self.parse_exprs_until(TokenKind.RBracket, &elems)?
                let end = self.expect(TokenKind.RBracket, "`]`")?
                Ok(Expr(kind: ExprKind.ArrayLit(elems), span: tok.span.merge(end)))
            }
            TokenKind.Ident(name) => {
                // `self` and `Self` are values and types that are there; nothing can have the other words as
                // its name.
                if name.as_str() != "self" && name.as_str() != "Self" && self.peek().kind.reserved_word().is_some() {
                    return Err(self.no_name())
                }
                self.parse_name(move name, tok.span)
            }
            TokenKind.Pipe => Err(no_pipe_closure(tok.span)),
            TokenKind.OrOr => Err(no_pipe_closure(tok.span)),
            TokenKind.Else => Err(self.lone_else(tok.span)),
            _ => {
                let is_operator = self.at(TokenKind.Plus) ||
                    self.at(TokenKind.Slash) ||
                    self.at(TokenKind.Percent) ||
                    self.at(TokenKind.AndAnd) ||
                    self.at(TokenKind.EqEq)
                let hint = if is_operator {
                    Some("to go on with an expression on the next line, end the line before it with the operator".to_string())
                } else {
                    None
                }
                Err(ParseError(
                    code: Code.E0002,
                    message: f"expected expression, found `{self.peek().kind:?}`".to_string(),
                    hint: hint,
                    span: tok.span,
                    fixes: List.new(),
                ))
            }
        }
    }

    fn lone_else(self, span: Span) -> ParseError {
        var fixes = List[Fix].new()
        if self.if_end <= span.start && self.src.byte_len() >= span.start && self.src[checked self.if_end..span.start].trim().is_empty() {
            let gap = Span.new(self.if_end, span.start)
            fixes.push(Fix.single("put `else` behind the `}`", Applicability.MachineApplicable, gap, " "))
        }
        ParseError(
            code: Code.E0002,
            message: "`else` without an `if` before it".to_string(),
            hint: Some("`else` must follow the closing brace of its `if` on the same line: `} else {`".to_string()),
            span: span,
            fixes: fixes,
        )
    }

    // `@fast_math { ... }`; the `@` at `at` comes next.
    fn parse_block_attr(inout self, at: Span) -> Result[Expr, ParseError] {
        let _ = self.bump()
        let (attr_name, attr_span) = self.expect_ident()?
        if attr_name.as_str() == "relaxed" {
            let full_span = at.merge(attr_span)
            return Err(fixable(
                Code.E0002,
                "`@relaxed` was renamed to `@fast_math`",
                "replace `@relaxed { ... }` with `@fast_math { ... }`",
                full_span,
                "replace `@relaxed` with `@fast_math`",
                full_span,
                "@fast_math",
            ))
        }
        if attr_name.as_str() != "fast_math" {
            let message = f"unsupported block attribute `@{attr_name}`; only `@fast_math {{ ... }}` is supported".to_string()
            return Err(ParseError.plain(Code.E0002, move message, at.merge(attr_span)))
        }
        let b = self.parse_block()?
        let span = at.merge(b.span)
        Ok(Expr(kind: ExprKind.Relaxed(b), span: span))
    }

    // What starts with a name: a variable, a call, a struct or a type with arguments. The name comes next.
    fn parse_name(inout self, move name: String, name_span: Span) -> Result[Expr, ParseError] {
        let _ = self.bump()
        let is_pascal = types.starts_upper(name.as_str())
        var type_args = List[TypeArg].new()
        var end = name_span
        // Check for explicit generic type arguments:
        // - PascalCase type name followed by `[...]` (e.g. `Pair[i64, f64](...)`, `Option[i64].None`)
        // - lowercase fn name followed by `[...](...)` (e.g. `id[i64](42)`)
        if self.at(TokenKind.LBracket) {
            let saved = self.here()
            let _ = self.bump() // consume `[`
            match self.parse_type_arg_list() {
                Ok((parsed_args, rbracket_span)) => {
                    if (is_pascal && !self.is_table_index(name.as_str(), parsed_args)) || self.at(TokenKind.LParen) {
                        type_args = parsed_args
                        end = rbracket_span
                    } else {
                        self.go_back(saved)
                    }
                }
                Err(e) => {
                    if is_pascal && e.code == Code.E0039 {
                        return Err(e)
                    }
                    self.go_back(saved)
                }
            }
        } else if is_pascal {
            match self.rust_angle_generics_error(self.pos, true) {
                Some(e) => return Err(e)
                None => {}
            }
        }
        if is_pascal && self.at(TokenKind.LBrace) {
            self.no_braced_struct(name.as_str(), name_span)?
        }
        if self.eat(TokenKind.LParen) {
            if self.peek().kind.is_ident() && self.peek_at(1).kind == TokenKind.Colon {
                var fields = List[FieldInit].new()
                while !self.at_end(TokenKind.RParen) {
                    let (f_name, f_start) = self.expect_ident()?
                    let _ = self.expect(TokenKind.Colon, "`:`")?
                    let value_at = self.peek().span.start
                    let value = self.parse_expr()?
                    let f_span = f_start.merge(value.span)
                    fields.push(FieldInit(name: f_name, value_at: value_at, value: value, span: f_span))
                    if !self.eat(TokenKind.Comma) {
                        break
                    }
                }
                let close = self.expect(TokenKind.RParen, "`)`")?
                Ok(Expr(kind: ExprKind.StructLit(name: name, type_args: type_args, fields: fields), span: name_span.merge(close)))
            } else {
                let (args, close) = self.parse_call_args(false)?
                Ok(Expr(kind: ExprKind.Call(callee: name, type_args: type_args, args: args), span: name_span.merge(close)))
            }
        } else if !type_args.is_empty() {
            Ok(Expr(kind: ExprKind.TypeApp(qualifier: None, name: name, type_args: type_args), span: name_span.merge(end)))
        } else {
            Ok(Expr(kind: ExprKind.Ident(name), span: name_span))
        }
    }

    // `Point { x: 1 }` of Rust; the `{` comes next.
    fn no_braced_struct(inout self, name: Str, name_span: Span) -> Result[(), ParseError] {
        var look = 1usize
        while self.peek_at(look).kind == TokenKind.Nl {
            look += 1
        }
        if !self.peek_at(look).kind.is_ident() || self.peek_at(look + 1).kind != TokenKind.Colon {
            return Ok(())
        }
        let lbrace_span = self.bump_span()
        self.skip_newlines()
        var ok_pairs = true
        var field_count = 0usize
        while !self.at_end(TokenKind.RBrace) {
            if self.expect_ident().is_err() || self.expect(TokenKind.Colon, "`:`").is_err() || self.parse_expr().is_err() {
                ok_pairs = false
                break
            }
            field_count += 1
            if !self.eat(TokenKind.Comma) {
                self.skip_newlines()
                break
            }
            self.skip_newlines()
        }
        var full_span = name_span.merge(lbrace_span)
        var fixes = List[Fix].new()
        if ok_pairs && self.at(TokenKind.RBrace) {
            let rb = self.bump_span()
            if field_count > 0 {
                full_span = name_span.merge(rb)
                var edits = List[TextEdit].new()
                edits.push(TextEdit(span: lbrace_span, replacement: "(".to_string(), label: "replace `{` with `(`".to_string()))
                edits.push(TextEdit(span: rb, replacement: ")".to_string(), label: "replace `}` with `)`".to_string()))
                fixes.push(Fix(
                    label: f"use parentheses for struct literal `{name}(...)`".to_string(),
                    applicability: Applicability.MachineApplicable,
                    edits: edits,
                ))
            }
        }
        Err(ParseError(
            code: Code.E0039,
            message: f"Rust braced struct literal `{name} {{ ... }}` uses parentheses in KS-Lang".to_string(),
            hint: Some(f"write `{name}(field: value)` instead of `{name} {{ field: value }}`".to_string()),
            span: full_span,
            fixes: fixes,
        ))
    }
}

fn no_pipe_closure(span: Span) -> ParseError {
    ParseError.with_hint(
        Code.E0039,
        "Rust pipe closure syntax `|...|` is not used in KS-Lang".to_string(),
        "use `fn(x: T) -> R => expr` (or `fn(x: T) -> R { ... }`) for closures",
        span,
    )
}
