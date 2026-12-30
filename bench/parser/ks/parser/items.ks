// Functions, types, traits and impls: `crates/ks_syntax/src/parser/items.rs`.

use ast.AssocBound
use ast.Attr
use ast.EnumDef
use ast.Expr
use ast.ExternFnDef
use ast.FieldDef
use ast.FnDef
use ast.GenericParam
use ast.ImplDef
use ast.ImplMethod
use ast.Item
use ast.ItemKind
use ast.Param
use ast.ParamConv
use ast.RetPlace
use ast.Stmt
use ast.StmtKind
use ast.TraitDef
use ast.TraitMethod
use ast.TypeArg
use ast.TypeDef
use ast.TypeExpr
use ast.TypeExprKind
use ast.VariantDef
use attrs
use lexer.Span
use lexer.TokenKind
use parser.Code
use parser.ParseError
use parser.Parser
use parser.exprs
use text

// A `requires` that some caller could not know about.
fn no_caller(message: Str, span: Span) -> ParseError {
    ParseError.with_hint(Code.E0047, message.to_string(), "check the condition in the body with `if` or `assert`", span)
}

fn renamed_relaxed(span: Span) -> ParseError {
    exprs.fixable(
        Code.E0002,
        "`@relaxed` was renamed to `@fast_math`",
        "replace `@relaxed` with `@fast_math`",
        span,
        "replace `@relaxed` with `@fast_math`",
        span,
        "@fast_math",
    )
}

fn has_attr(list: List[Attr], name: Str) -> bool {
    list.iter().any(fn(a) => a.name.as_str() == name)
}

impl Parser {
    pub fn parse_item(inout self) -> Result[Item, ParseError] {
        let start = self.peek().span
        var given = List[Attr].new()
        while self.eat(TokenKind.At) {
            let attr = self.parse_attr(given)?
            given.push(move attr)
            self.skip_newlines()
        }
        for a in given {
            if a.name.as_str() == "relaxed" {
                return Err(renamed_relaxed(a.span))
            }
        }
        let is_relaxed = has_attr(given, "fast_math")
        let is_cold = has_attr(given, "cold")
        let is_pub = self.eat(TokenKind.Pub)
        let (kind, end) = self.parse_item_kind(is_relaxed, is_cold)?
        match kind {
            ItemKind.Fn(f) => match f.requires_span() {
                Some(span) => {
                    let names = ["export", "test", "reference"]
                    for name in names[..] {
                        if has_attr(given, name) {
                            let message = f"`@{name}` function cannot have `requires`: it is called from outside the program".to_string()
                            return Err(no_caller(message.as_str(), span))
                        }
                    }
                    if f.name.as_str() == "main" {
                        return Err(no_caller("`main` cannot have `requires`: it is called from outside the program", span))
                    }
                }
                None => {}
            }
            _ => {}
        }
        Ok(Item(attrs: given, is_pub: is_pub, kind: kind, span: start.merge(end)))
    }

    // One attribute behind those in `given`, after its `@`.
    fn parse_attr(inout self, given: List[Attr]) -> Result[Attr, ParseError] {
        let a_start = self.tokens[checked self.pos - 1].span
        let (name, name_end) = self.expect_ident()?
        var a_end = name_end
        let name_span = a_start.merge(a_end)
        let known = attrs.is_one_of(name.as_str(), attrs.ITEM_ATTRS[..]) || attrs.is_one_of(name.as_str(), attrs.STD_ATTRS[..])
        if !known && name.as_str() != "relaxed" {
            return Err(attrs.unknown_attr("attribute", name.as_str(), attrs.ITEM_ATTRS[..], name_span))
        }
        if has_attr(given, name.as_str()) {
            match attrs.repeated_attr(name.as_str(), name_span) {
                Some(e) => return Err(e)
                None => {}
            }
        }
        var args = List[String].new()
        var expr_args = List[Expr].new()
        if self.eat(TokenKind.LParen) {
            while !self.at_end(TokenKind.RParen) {
                if name.as_str() == "reference_case" {
                    expr_args.push(self.parse_expr()?)
                } else {
                    args.push(self.parse_attr_arg()?)
                }
                if !self.eat(TokenKind.Comma) {
                    break
                }
            }
            a_end = self.expect(TokenKind.RParen, "`)`")?
        }
        Ok(Attr(name: name, args: args, expr_args: expr_args, span: a_start.merge(a_end)))
    }

    // The next token as text, if it is a number, or a string and `!is_negative`.
    fn literal_text(self, is_negative: bool) -> Option[String] {
        let sign = if is_negative { "-" } else { "" }
        match self.peek().kind {
            TokenKind.StrLit(s) => if is_negative { None } else { Some(s.clone()) }
            TokenKind.IntLit(n, _) => Some(f"{sign}{n}".to_string()),
            TokenKind.FloatLit(v, _) => Some(f"{sign}{text.show_f64(v)}".to_string()),
            _ => None,
        }
    }

    fn parse_attr_arg(inout self) -> Result[String, ParseError] {
        match self.literal_text(false) {
            Some(value) => {
                let _ = self.bump()
                return Ok(value)
            }
            None => {}
        }
        let (arg, _) = self.expect_ident()?
        if !self.eat(TokenKind.Eq) && !self.eat(TokenKind.Colon) {
            return Ok(arg)
        }
        let is_negative = self.eat(TokenKind.Minus)
        let value = match self.literal_text(is_negative) {
            Some(value) => {
                let _ = self.bump()
                value
            }
            None => {
                let (v, _) = self.expect_ident()?
                v
            }
        }
        Ok(f"{arg}={value}".to_string())
    }

    fn parse_item_kind(inout self, is_relaxed: bool, is_cold: bool) -> Result[(ItemKind, Span), ParseError] {
        match self.peek().kind {
            TokenKind.Fn => {
                var f = self.parse_fn(false, false)?
                f.is_relaxed = is_relaxed
                f.is_cold = is_cold
                let end = f.span
                Ok((ItemKind.Fn(f), end))
            }
            TokenKind.Unsafe => {
                let u_start = self.bump_span()
                if self.at(TokenKind.Impl) {
                    var i = self.parse_impl_def()?
                    i.is_unsafe = true
                    i.span = u_start.merge(i.span)
                    let end = i.span
                    Ok((ItemKind.Impl(i), end))
                } else {
                    var f = self.parse_fn(false, true)?
                    f.is_relaxed = is_relaxed
                    f.is_cold = is_cold
                    f.span = u_start.merge(f.span)
                    let end = f.span
                    Ok((ItemKind.Fn(f), end))
                }
            }
            TokenKind.Extern => {
                let ef = self.parse_extern_fn()?
                let end = ef.span
                Ok((ItemKind.ExternFn(ef), end))
            }
            TokenKind.Type => {
                let t = self.parse_type_def()?
                let end = t.span
                Ok((ItemKind.Type(t), end))
            }
            TokenKind.Enum => {
                let e = self.parse_enum_def()?
                let end = e.span
                Ok((ItemKind.Enum(e), end))
            }
            TokenKind.Trait => {
                let tr = self.parse_trait_def()?
                let end = tr.span
                Ok((ItemKind.Trait(tr), end))
            }
            TokenKind.Impl => {
                let i = self.parse_impl_def()?
                let end = i.span
                Ok((ItemKind.Impl(i), end))
            }
            TokenKind.Use => {
                let _ = self.bump()
                var path = List[String].new()
                let (first, first_end) = self.expect_ident()?
                var end = first_end
                path.push(move first)
                loop {
                    self.check_rust_double_colon()?
                    if !self.eat(TokenKind.Dot) {
                        break
                    }
                    let (seg, s) = self.expect_ident()?
                    path.push(move seg)
                    end = s
                }
                Ok((ItemKind.Use(path), end))
            }
            TokenKind.Comptime => {
                let _ = self.bump()
                if self.eat(TokenKind.Let) {
                    let (name, _) = self.expect_ident()?
                    let ty = if self.eat(TokenKind.Colon) { Some(self.parse_type_expr()?) } else { None }
                    let _ = self.expect(TokenKind.Eq, "`=`")?
                    let value = self.parse_expr()?
                    let end = value.span
                    Ok((ItemKind.ComptimeConst(name: name, ty: ty, value: value), end))
                } else {
                    let b = self.parse_block()?
                    let end = b.span
                    Ok((ItemKind.ComptimeBlock(b), end))
                }
            }
            _ => Err(self.no_item()),
        }
    }

    // The error for the next token, which starts no item.
    fn no_item(self) -> ParseError {
        let span = self.peek().span
        if self.peek().kind.is_word("const") && self.peek_at(1).kind == TokenKind.Fn {
            return exprs.fixable(
                Code.E0039,
                "KS-Lang has no `const fn`",
                "write a plain `fn`: any function without effects also runs at compile time",
                span,
                "remove `const`",
                Span.new(span.start, self.peek_at(1).span.start),
                "",
            )
        }
        if self.peek().kind.is_word("const") {
            return exprs.fixable(
                Code.E0039,
                "Rust `const` is written `comptime let` in KS-Lang",
                "replace `const` with `comptime let`, as in `comptime let MAX: i64 = 10`",
                span,
                "replace `const` with `comptime let`",
                span,
                "comptime let",
            )
        }
        if self.peek().kind.is_word("struct") {
            return exprs.fixable(
                Code.E0039,
                "Rust `struct` is written `type` in KS-Lang",
                "replace `struct` with `type`",
                span,
                "replace `struct` with `type`",
                span,
                "type",
            )
        }
        ParseError.plain(Code.E0002, f"expected item (`fn`, `type`, `enum`, `impl`, `use`), found `{self.peek().kind:?}`".to_string(), span)
    }

    pub fn parse_generics(inout self) -> Result[List[GenericParam], ParseError] {
        var params = List[GenericParam].new()
        if !self.eat(TokenKind.LBracket) {
            return Ok(params)
        }
        while !self.at_end(TokenKind.RBracket) {
            let start = self.peek().span
            let is_comptime = self.eat(TokenKind.Comptime)
            let (name, name_end) = self.expect_ident()?
            var end = name_end
            if !is_comptime && self.eat(TokenKind.Dot) {
                let bound = self.parse_assoc_bound(name.as_str(), start)?
                var owner: Option[usize] = None
                for (i, p) in params.iter().enumerate() {
                    if owner.is_none() && !p.is_comptime && p.name == name { owner = Some(i) }
                }
                match owner {
                    Some(i) => params[checked i].assoc.push(move bound)
                    None => return Err(ParseError.with_hint(
                        Code.E0002,
                        f"`{name}.{bound.name}` needs a type parameter `{name}` before it in the same list".to_string(),
                        f"write `[{name}: Trait, {name}.{bound.name}: Bound]`".to_string().as_str(),
                        bound.span,
                    ))
                }
                if !self.eat(TokenKind.Comma) {
                    break
                }
                continue
            }
            var const_ty: Option[TypeExpr] = None
            var bounds = List[String].new()
            if self.eat(TokenKind.Colon) {
                if is_comptime {
                    let t = self.parse_type_expr()?
                    end = t.span
                    const_ty = Some(t)
                } else {
                    end = self.parse_bounds(&bounds)?
                }
            }
            params.push(GenericParam(
                is_comptime: is_comptime,
                name: name,
                const_ty: const_ty,
                bounds: bounds,
                assoc: List.new(),
                span: start.merge(end),
            ))
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        let _ = self.expect(TokenKind.RBracket, "`]`")?
        Ok(params)
    }

    // `A + B` after the `:` of a type parameter.
    fn parse_bounds(inout self, inout bounds: List[String]) -> Result[Span, ParseError] {
        loop {
            let (b, end) = self.expect_ident()?
            bounds.push(move b)
            if !self.eat(TokenKind.Plus) {
                return Ok(end)
            }
        }
    }

    // The rest of `I.Item: A + B` or `I.Item = T`, after the dot.
    fn parse_assoc_bound(inout self, owner: Str, start: Span) -> Result[AssocBound, ParseError] {
        let (name, _) = self.expect_ident()?
        var bounds = List[String].new()
        var equals: Option[TypeExpr] = None
        let end = if self.eat(TokenKind.Eq) {
            let t = self.parse_type_expr()?
            let end = t.span
            equals = Some(t)
            end
        } else {
            let _ = self.expect(TokenKind.Colon, f"`:` or `=` after `{owner}.{name}`".to_string().as_str())?
            self.parse_bounds(&bounds)?
        }
        Ok(AssocBound(name: name, bounds: bounds, equals: equals, span: start.merge(end)))
    }

    pub fn parse_extern_fn(inout self) -> Result[ExternFnDef, ParseError] {
        let start = self.expect(TokenKind.Extern, "`extern`")?
        let abi = match self.peek().kind {
            TokenKind.StrLit(s) => s.clone(),
            _ => return Err(ParseError.with_hint(
                Code.E0002,
                f"expected ABI string literal (e.g. `\"C\"`), found `{self.peek().kind:?}`".to_string(),
                "write `extern \"C\" fn name(...)`",
                self.peek().span,
            ))
        }
        let _ = self.bump()
        let _ = self.expect(TokenKind.Fn, "`fn`")?
        let (name, _) = self.expect_ident()?
        let _ = self.expect(TokenKind.LParen, "`(`")?
        var params = List[Param].new()
        while !self.at_end(TokenKind.RParen) {
            let p_start = self.peek().span
            let (p_name, _) = self.expect_ident()?
            let _ = self.expect(TokenKind.Colon, "`:`")?
            let ty = self.parse_type_expr()?
            let p_span = p_start.merge(ty.span)
            params.push(Param(conv: ParamConv.Let, name: p_name, is_self: false, ty: ty, span: p_span))
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        var end = self.expect(TokenKind.RParen, "`)`")?
        var ret_ty: Option[TypeExpr] = None
        if self.eat(TokenKind.Arrow) {
            let r = self.parse_type_expr()?
            end = r.span
            ret_ty = Some(r)
        }
        Ok(ExternFnDef(abi: abi, name: name, params: params, ret_ty: ret_ty, span: start.merge(end)))
    }

    // The parameters of a function or method up to the `)`. `self` needs `in_impl`; a trait method has no
    // `comptime` ones.
    fn parse_params(inout self, in_impl: bool, in_trait: bool) -> Result[List[Param], ParseError] {
        var params = List[Param].new()
        while !self.at_end(TokenKind.RParen) {
            let p_start = self.peek().span
            let conv = if self.eat(TokenKind.Inout) {
                ParamConv.Inout
            } else if self.eat(TokenKind.Move) {
                ParamConv.Sink
            } else if !in_trait && self.eat(TokenKind.Comptime) {
                ParamConv.Comptime
            } else {
                ParamConv.Let
            }
            let (p_name, p_name_span) = self.expect_ident_or_self()?
            let is_self = p_name.as_str() == "self"
            let ty = if is_self {
                if !in_impl {
                    return Err(ParseError.with_hint(
                        Code.E0002,
                        "`self` parameter is only valid inside an `impl` or `trait` block".to_string(),
                        "move this function into an `impl Type { ... }` block or give the parameter an explicit type",
                        p_name_span,
                    ))
                }
                let kind = TypeExprKind.Named(qualifier: None, name: "Self".to_string(), args: List.new())
                TypeExpr(kind: kind, span: p_name_span)
            } else {
                let _ = self.expect(TokenKind.Colon, "`:`")?
                self.parse_type_expr()?
            }
            let p_span = p_start.merge(ty.span)
            params.push(Param(conv: conv, name: p_name, is_self: is_self, ty: ty, span: p_span))
            if !self.eat(TokenKind.Comma) {
                break
            }
        }
        Ok(params)
    }

    pub fn parse_fn(inout self, in_impl: bool, is_unsafe: bool) -> Result[FnDef, ParseError] {
        let start = self.expect(TokenKind.Fn, "`fn`")?
        let (name, _) = self.expect_ident()?
        let generics = self.parse_generics()?
        let _ = self.expect(TokenKind.LParen, "`(`")?
        let params = self.parse_params(in_impl, false)?
        let _ = self.expect(TokenKind.RParen, "`)`")?
        var ret_place: Option[RetPlace] = None
        var ret_ty: Option[TypeExpr] = None
        if self.eat(TokenKind.Arrow) {
            if self.eat(TokenKind.Let) {
                ret_place = Some(RetPlace.Let)
            } else if self.eat(TokenKind.Inout) {
                ret_place = Some(RetPlace.Inout)
            }
            ret_ty = Some(self.parse_type_expr()?)
        }
        let requires_cond = self.parse_requires()?
        var body = self.parse_block()?
        let span = start.merge(body.span)
        match requires_cond {
            Some(cond) => {
                let cond_span = cond.span
                body.stmts.insert(0, Stmt(kind: StmtKind.Requires(cond), span: cond_span))
            }
            None => {}
        }
        Ok(FnDef(
            is_unsafe: is_unsafe,
            is_relaxed: false,
            is_cold: false,
            name: name,
            generics: generics,
            params: params,
            ret_ty: ret_ty,
            ret_place: ret_place,
            body: body,
            span: span,
        ))
    }

    // `requires <condition>` before the body of a function. `requires` is a name anywhere else.
    fn parse_requires(inout self) -> Result[Option[Expr], ParseError] {
        var at = 0usize
        while self.peek_at(at).kind == TokenKind.Nl {
            at += 1
        }
        if !self.peek_at(at).kind.is_word("requires") {
            return Ok(None)
        }
        self.skip_newlines()
        let _ = self.bump()
        Ok(Some(self.parse_expr()?))
    }

    pub fn parse_enum_def(inout self) -> Result[EnumDef, ParseError] {
        let start = self.expect(TokenKind.Enum, "`enum`")?
        let (name, _) = self.expect_ident()?
        let generics = self.parse_generics()?
        let _ = self.open_brace()?
        self.skip_newlines()
        var variants = List[VariantDef].new()
        while !self.at_end(TokenKind.RBrace) {
            let (v_name, v_start) = self.expect_ident()?
            var v_end = v_start
            var fields = List[FieldDef].new()
            if self.eat(TokenKind.LParen) {
                var idx = 0usize
                while !self.at_end(TokenKind.RParen) {
                    // Support both named `Circle(r: f64)` and positional `Some(i64)` fields.
                    if self.peek().kind.is_ident() && self.peek_at(1).kind == TokenKind.Colon {
                        fields.push(self.parse_field(false)?)
                    } else {
                        let ty = self.parse_type_expr()?
                        let f_span = ty.span
                        fields.push(FieldDef(is_pub: false, name: f"_{idx}".to_string(), ty: ty, span: f_span))
                    }
                    idx += 1
                    if !self.eat(TokenKind.Comma) {
                        break
                    }
                }
                v_end = self.expect(TokenKind.RParen, "`)`")?
            }
            variants.push(VariantDef(name: v_name, fields: fields, span: v_start.merge(v_end)))
            if !self.eat(TokenKind.Comma) {
                self.expect_line_end("a variant", " or a `,`")?
            }
            self.skip_newlines()
        }
        let end = self.expect(TokenKind.RBrace, "`}`")?
        Ok(EnumDef(name: name, generics: generics, variants: variants, span: start.merge(end)))
    }

    // `name: T`, and `pub name: T` in a type.
    fn parse_field(inout self, in_type: bool) -> Result[FieldDef, ParseError] {
        let start = self.peek().span
        let is_pub = in_type && self.eat(TokenKind.Pub)
        let (name, _) = self.expect_ident()?
        let _ = self.expect(TokenKind.Colon, "`:`")?
        let ty = self.parse_type_expr()?
        let span = start.merge(ty.span)
        Ok(FieldDef(is_pub: is_pub, name: name, ty: ty, span: span))
    }

    pub fn parse_trait_def(inout self) -> Result[TraitDef, ParseError] {
        let start = self.expect(TokenKind.Trait, "`trait`")?
        let (name, _) = self.expect_ident()?
        let generics = self.parse_generics()?
        let _ = self.open_brace()?
        self.skip_newlines()
        var assoc_types = List[String].new()
        var methods = List[TraitMethod].new()
        while !self.at_end(TokenKind.RBrace) {
            self.check_impl_end()?
            let at = self.pos
            match self.parse_trait_method(&assoc_types, &methods) {
                Ok(_) => {}
                Err(e) => self.recover_method(at, move e)?
            }
        }
        let end = self.expect(TokenKind.RBrace, "`}`")?
        Ok(TraitDef(name: name, generics: generics, assoc_types: assoc_types, methods: methods, span: start.merge(end)))
    }

    // Parses one method or associated type.
    fn parse_trait_method(inout self, inout assoc_types: List[String], inout methods: List[TraitMethod]) -> Result[(), ParseError] {
        if self.eat(TokenKind.Type) {
            let (assoc_name, _) = self.expect_ident()?
            assoc_types.push(move assoc_name)
            self.expect_line_end("an associated type", "")?
            self.skip_newlines()
            return Ok(())
        }
        let start = self.expect(TokenKind.Fn, "`fn`")?
        let (name, _) = self.expect_ident()?
        let generics = self.parse_generics()?
        let _ = self.expect(TokenKind.LParen, "`(`")?
        let params = self.parse_params(true, true)?
        var end = self.expect(TokenKind.RParen, "`)`")?
        var ret_ty: Option[TypeExpr] = None
        if self.eat(TokenKind.Arrow) {
            let t = self.parse_type_expr()?
            end = t.span
            ret_ty = Some(t)
        }
        match self.parse_requires()? {
            Some(cond) => return Err(no_caller("a trait method cannot have `requires`", cond.span))
            None => {}
        }
        let default_body = if self.at_brace() {
            let b = self.parse_block()?
            end = b.span
            Some(b)
        } else {
            None
        }
        methods.push(TraitMethod(
            name: name,
            generics: generics,
            params: params,
            ret_ty: ret_ty,
            default_body: default_body,
            span: start.merge(end),
        ))
        self.expect_line_end("a method", "")?
        self.skip_newlines()
        Ok(())
    }

    // `[A, B]` behind the name of a type, if it is there.
    fn parse_opt_type_args(inout self) -> Result[List[TypeArg], ParseError] {
        if !self.eat(TokenKind.LBracket) {
            return Ok(List.new())
        }
        let (args, _) = self.parse_type_arg_list()?
        Ok(args)
    }

    pub fn parse_impl_def(inout self) -> Result[ImplDef, ParseError] {
        let start = self.expect(TokenKind.Impl, "`impl`")?
        let generics = self.parse_generics()?
        let (first_mod, first_name) = self.parse_opt_qualified_ident()?
        let args_start = self.peek().span
        var first_args = List[TypeArg].new()
        var args_end: Option[Span] = None
        if self.eat(TokenKind.LBracket) {
            let (args, end) = self.parse_type_arg_list()?
            first_args = args
            args_end = Some(end)
        }

        var trait_mod: Option[String] = None
        var trait_name: Option[String] = None
        var (target_mod, target, target_args) = (first_mod, first_name, first_args)
        if self.eat(TokenKind.For) {
            match args_end {
                Some(end) => return Err(ParseError.with_hint(
                    Code.E0002,
                    "a trait takes no type arguments".to_string(),
                    "give the types with `type Name = ...` in the `impl`, for each `type Name` of the trait",
                    args_start.merge(end),
                ))
                None => {}
            }
            let (for_mod, for_name) = self.parse_opt_qualified_ident()?
            let for_args = self.parse_opt_type_args()?
            trait_mod = target_mod
            trait_name = Some(target)
            target_mod = for_mod
            target = for_name
            target_args = for_args
        }

        let _ = self.open_brace()?
        self.skip_newlines()
        var assoc_types = List[(String, TypeExpr, Span)].new()
        var methods = List[ImplMethod].new()
        while !self.at_end(TokenKind.RBrace) {
            self.check_impl_end()?
            let at = self.pos
            match self.parse_impl_method(&assoc_types, &methods) {
                Ok(_) => {}
                Err(e) => self.recover_method(at, move e)?
            }
        }
        let end = self.expect(TokenKind.RBrace, "`}`")?
        Ok(ImplDef(
            is_unsafe: false,
            generics: generics,
            trait_mod: trait_mod,
            trait_name: trait_name,
            target_mod: target_mod,
            target: target,
            target_args: target_args,
            assoc_types: assoc_types,
            methods: methods,
            span: start.merge(end),
        ))
    }

    // Parses one method or associated type.
    fn parse_impl_method(
        inout self,
        inout assoc_types: List[(String, TypeExpr, Span)],
        inout methods: List[ImplMethod],
    ) -> Result[(), ParseError] {
        if self.eat(TokenKind.Type) {
            let start = self.tokens[checked self.pos - 1].span
            let (name, _) = self.expect_ident()?
            let _ = self.expect(TokenKind.Eq, "`=`")?
            let ty = self.parse_type_expr()?
            let span = start.merge(ty.span)
            assoc_types.push((name, ty, span))
            self.expect_line_end("an associated type", "")?
            self.skip_newlines()
            return Ok(())
        }
        var is_relaxed = false
        var is_cold = false
        while self.eat(TokenKind.At) {
            let a_start = self.tokens[checked self.pos - 1].span
            let (attr, a_end) = self.expect_ident()?
            let name = attr.as_str()
            let span = a_start.merge(a_end)
            if name == "relaxed" {
                return Err(renamed_relaxed(span))
            }
            let given = if name == "cold" { is_cold } else { is_relaxed }
            if given && attrs.is_one_of(name, attrs.METHOD_ATTRS[..]) {
                match attrs.repeated_attr(name, span) {
                    Some(e) => return Err(e)
                    None => {}
                }
            }
            if name == "fast_math" {
                is_relaxed = true
            } else if name == "cold" {
                if self.eat(TokenKind.LParen) {
                    return Err(ParseError.plain(Code.E0002, "`@cold` takes no arguments".to_string(), span))
                }
                is_cold = true
            } else {
                return Err(attrs.unknown_attr("method attribute", name, attrs.METHOD_ATTRS[..], span))
            }
            self.skip_newlines()
        }
        let is_pub = self.eat(TokenKind.Pub)
        let is_unsafe = self.eat(TokenKind.Unsafe)
        var def = self.parse_fn(true, is_unsafe)?
        def.is_relaxed = is_relaxed
        def.is_cold = is_cold
        methods.push(ImplMethod(is_pub: is_pub, def: def))
        self.expect_line_end("a method", "")?
        self.skip_newlines()
        Ok(())
    }

    fn parse_opt_qualified_ident(inout self) -> Result[(Option[String], String), ParseError] {
        let (first, _) = self.expect_ident()?
        if self.eat(TokenKind.Dot) {
            let (second, _) = self.expect_ident()?
            Ok((Some(first), second))
        } else {
            Ok((None, first))
        }
    }

    pub fn parse_type_def(inout self) -> Result[TypeDef, ParseError] {
        let start = self.expect(TokenKind.Type, "`type`")?
        let (name, _) = self.expect_ident()?
        let generics = self.parse_generics()?
        let _ = self.open_brace()?
        self.skip_newlines()
        var fields = List[FieldDef].new()
        while !self.at_end(TokenKind.RBrace) {
            fields.push(self.parse_field(true)?)
            if !self.eat(TokenKind.Comma) {
                self.expect_line_end("a field", " or a `,`")?
            }
            self.skip_newlines()
        }
        let end = self.expect(TokenKind.RBrace, "`}`")?
        Ok(TypeDef(name: name, generics: generics, fields: fields, span: start.merge(end)))
    }
}
