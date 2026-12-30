// Types and closures: `crates/ks_syntax/src/parser/types.rs`.

use ast.CaptureMode
use ast.ClosureCapture
use ast.ClosureParam
use ast.Expr
use ast.ExprKind
use ast.FnMarks
use ast.TypeArg
use ast.TypeExpr
use ast.TypeExprKind
use diag
use diag.Applicability
use diag.Fix
use lexer.Span
use lexer.TokenKind
use parser.Code
use parser.ParseError
use parser.Parser

fn starts_lower(name: Str) -> bool {
    match name.bytes().next() {
        Some(b) => b >= 97u8 && b <= 122u8,
        None => false,
    }
}

pub fn starts_upper(name: Str) -> bool {
    match name.bytes().next() {
        Some(b) => b >= 65u8 && b <= 90u8,
        None => false,
    }
}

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
        TokenKind.IntLit(_, _) => true,
        TokenKind.True => true,
        TokenKind.False => true,
        TokenKind.CharLit(_) => true,
        TokenKind.StrLit(_) => true,
        TokenKind.Minus => true,
        TokenKind.Bang => true,
        TokenKind.Comptime => true,
        _ => false,
    }
}

impl Parser {
    // The error for `&T`, which is no type.
    fn no_reference(self) -> ParseError {
        let span = self.peek().span.merge(self.peek_at(1).span)
        var fixes = List[Fix].new()
        let (message, hint) = if self.peek_at(1).kind.is_word("str") {
            fixes = diag.one_fix(Fix.single("replace `&str` with `Str`", Applicability.MachineApplicable, span, "Str"))
            ("Rust `&str` is written `Str` in KS-Lang", "replace `&str` with `Str`")
        } else if self.peek_at(1).kind.is_word("mut") {
            ("KS-Lang has no `&mut T` type", "a function that changes its argument declares `inout name: T`; `&` stands only at the call, `f(&x)`")
        } else if self.peek_at(1).kind == TokenKind.LBracket {
            ("KS-Lang has no `&[T]` type", "a view of elements is `Slice[T]`, and `xs[..]` makes one")
        } else {
            ("KS-Lang has no `&T` type", "write `T`: a parameter is borrowed unless it says `move`")
        }
        ParseError(code: Code.E0039, message: message.to_string(), hint: Some(hint.to_string()), span: span, fixes: fixes)
    }

    // The types up to a `)`, with a `,` between them.
    fn parse_type_list(inout self) -> Result[List[TypeExpr], ParseError] {
        var types = List[TypeExpr].new()
        while !self.at_end(TokenKind.RParen) {
            types.push(self.parse_type_expr()?)
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        Ok(types)
    }

    // `(A, B) -> R` of a function type, and its end.
    fn parse_fn_type(inout self) -> Result[(List[TypeExpr], TypeExpr, Span), ParseError] {
        let _ = self.expect(TokenKind.LParen, "`(`")?
        let params = self.parse_type_list()?
        let end = self.expect(TokenKind.RParen, "`)`")?
        if self.eat(TokenKind.Arrow) {
            let ret = self.parse_type_expr()?
            let ret_end = ret.span
            Ok((params, ret, ret_end))
        } else {
            Ok((params, TypeExpr(kind: TypeExprKind.Unit, span: end), end))
        }
    }

    pub fn parse_type_expr(inout self) -> Result[TypeExpr, ParseError] {
        let tok = self.peek().clone()
        match move tok.kind {
            TokenKind.Amp => Err(self.no_reference()),
            TokenKind.Let => Err(no_place_type(tok.span)),
            TokenKind.Inout => Err(no_place_type(tok.span)),
            TokenKind.LParen => {
                let _ = self.bump()
                if self.at(TokenKind.RParen) {
                    let end = self.bump_span()
                    return Ok(TypeExpr(kind: TypeExprKind.Unit, span: tok.span.merge(end)))
                }
                let elems = self.parse_type_list()?
                let end = self.expect(TokenKind.RParen, "`)`")?
                Ok(TypeExpr(kind: TypeExprKind.Tuple(elems), span: tok.span.merge(end)))
            }
            TokenKind.Star => {
                let _ = self.bump()
                let inner = self.parse_type_expr()?
                let end = inner.span
                Ok(TypeExpr(kind: TypeExprKind.Ptr(Box.new(move inner)), span: tok.span.merge(end)))
            }
            TokenKind.Extern => {
                let _ = self.bump()
                let is_c = match self.peek().kind {
                    TokenKind.StrLit(abi) => abi.as_str() == "C",
                    _ => false,
                }
                if !is_c {
                    return Err(ParseError.with_hint(
                        Code.E0002,
                        f"expected `\"C\"` after `extern` in function pointer type, found `{self.peek().kind:?}`".to_string(),
                        "write `extern \"C\" fn(A, B) -> R`",
                        self.peek().span,
                    ))
                }
                let _ = self.bump()
                let _ = self.expect(TokenKind.Fn, "`fn`")?
                let (params, ret, end) = self.parse_fn_type()?
                Ok(TypeExpr(kind: TypeExprKind.CFn(params: params, ret: Box.new(move ret)), span: tok.span.merge(end)))
            }
            TokenKind.Fn => {
                let _ = self.bump()
                let (params, ret, end) = self.parse_fn_type()?
                let marks = FnMarks(sendable: false, sync: false)
                Ok(TypeExpr(kind: TypeExprKind.Fn(params: params, ret: Box.new(move ret), marks: marks), span: tok.span.merge(end)))
            }
            TokenKind.Ident(first) => {
                let _ = self.bump()
                self.check_rust_double_colon()?
                var end = tok.span
                let (qualifier, name) = if self.eat(TokenKind.Dot) {
                    let (second, s_span) = self.expect_ident()?
                    end = s_span
                    (Some(first), second)
                } else {
                    (None, first)
                }
                match self.rust_angle_generics_error(self.pos, false) {
                    Some(e) => return Err(e)
                    None => {}
                }
                var args = List[TypeArg].new()
                if self.eat(TokenKind.LBracket) {
                    let (parsed_args, rbracket_span) = self.parse_type_arg_list()?
                    args = parsed_args
                    end = rbracket_span
                }
                Ok(TypeExpr(kind: TypeExprKind.Named(qualifier: qualifier, name: name, args: args), span: tok.span.merge(end)))
            }
            _ => Err(ParseError.plain(Code.E0002, f"expected type, found `{self.peek().kind:?}`".to_string(), tok.span))
        }
    }

    pub fn parse_type_arg_list(inout self) -> Result[(List[TypeArg], Span), ParseError] {
        var args = List[TypeArg].new()
        while !self.at_end(TokenKind.RBracket) {
            args.push(self.parse_type_arg()?)
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        let end = self.expect(TokenKind.RBracket, "`]`")?
        Ok((args, end))
    }

    fn parse_type_arg(inout self) -> Result[TypeArg, ParseError] {
        let next_is_expr_op = is_expr_op(self.peek_at(1).kind)
        var is_expr = starts_const_arg(self.peek().kind)
        match self.peek().kind {
            TokenKind.IntLit(v, _) => {
                if !next_is_expr_op {
                    let value = v.wrapping_to_u64()
                    return Ok(TypeArg.ConstInt(value, self.bump_span()))
                }
            }
            TokenKind.Ident(name) => {
                if next_is_expr_op {
                    if starts_upper(name.as_str()) && self.peek_at(1).kind == TokenKind.Lt {
                        match self.rust_angle_generics_error(self.pos + 1, false) {
                            Some(e) => return Err(e)
                            None => {}
                        }
                    }
                    is_expr = true
                }
            }
            _ => {}
        }
        if is_expr {
            return Ok(TypeArg.ConstExpr(self.parse_expr()?))
        }
        var ty = self.parse_type_expr()?
        var marks = FnMarks(sendable: false, sync: false)
        let is_fn = match ty.kind {
            TypeExprKind.Fn(_, _, _) => true,
            _ => false,
        }
        while is_fn && self.eat(TokenKind.Plus) {
            let (name, span) = self.expect_ident()?
            if name.as_str() == "Sendable" {
                marks.sendable = true
            } else if name.as_str() == "Sync" {
                marks.sync = true
            } else {
                return Err(ParseError.plain(Code.E0002, f"expected `Sendable` or `Sync`, found `{name}`".to_string(), span))
            }
            ty.span = ty.span.merge(span)
        }
        match move ty.kind {
            TypeExprKind.Fn(params, ret, _) => {
                Ok(TypeArg.Type(TypeExpr(kind: TypeExprKind.Fn(params: params, ret: ret, marks: marks), span: ty.span)))
            }
            kind => Ok(TypeArg.Type(TypeExpr(kind: kind, span: ty.span)))
        }
    }

    pub fn parse_closure(inout self) -> Result[Expr, ParseError] {
        let start = self.expect(TokenKind.Fn, "`fn`")?
        var captures = List[ClosureCapture].new()
        if self.eat(TokenKind.LBracket) {
            while !self.at_end(TokenKind.RBracket) {
                let c_start = self.peek().span
                let mode = if self.eat(TokenKind.Amp) {
                    CaptureMode.Inout
                } else if self.eat(TokenKind.Move) {
                    CaptureMode.Move
                } else {
                    return Err(ParseError.plain(Code.E0002, "closure capture must start with `&` or `move`".to_string(), c_start))
                }
                let (name, c_end) = self.expect_ident_or_self()?
                captures.push(ClosureCapture(mode: mode, name: name, span: c_start.merge(c_end)))
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            let _ = self.expect(TokenKind.RBracket, "`]`")?
        }
        let _ = self.expect(TokenKind.LParen, "`(`")?
        var params = List[ClosureParam].new()
        while !self.at_end(TokenKind.RParen) {
            let is_inout = self.eat(TokenKind.Inout)
            let (name, p_start) = self.expect_ident()?
            var p_end = p_start
            var ty: Option[TypeExpr] = None
            if self.eat(TokenKind.Colon) {
                let t = self.parse_type_expr()?
                p_end = t.span
                ty = Some(t)
            }
            params.push(ClosureParam(is_inout: is_inout, name: name, ty: ty, span: p_start.merge(p_end)))
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        let _ = self.expect(TokenKind.RParen, "`)`")?
        let ret_ty = if self.eat(TokenKind.Arrow) { Some(self.parse_type_expr()?) } else { None }
        let body = if self.eat(TokenKind.FatArrow) {
            self.parse_expr()?
        } else {
            let b = self.parse_block()?
            let span = b.span
            Expr(kind: ExprKind.Block(b), span: span)
        }
        let span = start.merge(body.span)
        Ok(Expr(
            kind: ExprKind.Closure(captures: captures, params: params, ret_ty: ret_ty, body: Box.new(move body)),
            span: span,
        ))
    }

    // After `NAME[args]`, whether this is an element of a constant table and not a type with
    // arguments. Types other than the primitives start with a capital letter.
    pub fn is_table_index(self, name: Str, args: List[TypeArg]) -> bool {
        if args.len() != 1 {
            return false
        }
        match args[0] {
            TypeArg.Type(t) => match t.kind {
                TypeExprKind.Named(_, inner, _) => {
                    (starts_lower(inner.as_str()) || inner.starts_with("_")) && !is_primitive_type_name(inner.as_str())
                }
                _ => false,
            }
            _ => {
                let is_constant = name.byte_len() > 1 && !name.bytes().any(fn(b) => b >= 97u8 && b <= 122u8)
                is_constant || !self.at(TokenKind.Dot)
            }
        }
    }
}

fn no_place_type(span: Span) -> ParseError {
    ParseError.with_hint(
        Code.E0002,
        "`let T` and `inout T` are not types: they are only allowed after `->` of a named function or method, which then returns a place".to_string(),
        "write the type alone; closures, trait methods, fields and variables cannot hold a place",
        span,
    )
}

comptime let PRIMITIVES: Array[Str, 16] = [
    "bool", "char", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64",
]

fn is_primitive_type_name(name: Str) -> bool {
    PRIMITIVES[..].iter().any(fn(p) => p == name)
}
