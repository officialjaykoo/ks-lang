use crate::Span;
use crate::ast::*;
use crate::attrs::{repeated_attr, unknown_attr, ITEM_ATTRS, METHOD_ATTRS, STD_ATTRS};
use crate::lexer::TokenKind;

use super::{ParseError, Parser};

/// A `requires` that some caller could not know about.
fn no_caller(message: &str, span: Span) -> ParseError {
    ParseError {
        code: "E0047",
        message: message.into(),
        hint: Some("check the condition in the body with `if` or `assert`".into()),
        span,
        fixes: Vec::new(),
    }
}

impl Parser<'_> {
    pub(super) fn parse_item(&mut self) -> Result<Item, ParseError> {
        let start = self.peek().span;
        let mut attrs: Vec<Attr> = Vec::new();
        while self.eat(&TokenKind::At) {
            let a_start = self.tokens[self.pos - 1].span;
            let (name, mut a_end) = self.expect_ident()?;
            let name_span = a_start.merge(a_end);
            let known = ITEM_ATTRS.contains(&name.as_str()) || STD_ATTRS.contains(&name.as_str());
            if !known && name != "relaxed" {
                return Err(unknown_attr("attribute", &name, ITEM_ATTRS, name_span));
            }
            if attrs.iter().any(|a| a.name == name)
                && let Some(e) = repeated_attr(&name, name_span)
            {
                return Err(e);
            }
            let mut args = Vec::new();
            let mut expr_args = Vec::new();
            if self.eat(&TokenKind::LParen) {
                if name == "reference_case" {
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        expr_args.push(self.parse_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                } else {
                    while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                        if let TokenKind::StrLit(s) = self.peek().kind.clone() {
                            self.bump();
                            args.push(s);
                        } else if let TokenKind::IntLit(n, _) = self.peek().kind.clone() {
                            self.bump();
                            args.push(n.to_string());
                        } else if let TokenKind::FloatLit(f, _) = self.peek().kind.clone() {
                            self.bump();
                            args.push(f.to_string());
                        } else {
                            let (arg, _) = self.expect_ident()?;
                            if self.eat(&TokenKind::Eq) || self.eat(&TokenKind::Colon) {
                                let neg = self.eat(&TokenKind::Minus);
                                let val_str = match self.peek().kind.clone() {
                                    TokenKind::FloatLit(f, _) => {
                                        self.bump();
                                        if neg { format!("-{f}") } else { f.to_string() }
                                    }
                                    TokenKind::IntLit(n, _) => {
                                        self.bump();
                                        if neg { format!("-{n}") } else { n.to_string() }
                                    }
                                    TokenKind::StrLit(s) if !neg => {
                                        self.bump();
                                        s
                                    }
                                    _ => {
                                        let (v, _) = self.expect_ident()?;
                                        v
                                    }
                                };
                                args.push(format!("{arg}={val_str}"));
                            } else {
                                args.push(arg);
                            }
                        }
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                }
                a_end = self.expect(TokenKind::RParen, "`)`")?;
            }
            attrs.push(Attr {
                name,
                args,
                expr_args,
                span: a_start.merge(a_end),
            });
            self.skip_newlines();
        }
        if let Some(old) = attrs.iter().find(|a| a.name == "relaxed") {
            return Err(ParseError {
                code: "E0002",
                message: "`@relaxed` was renamed to `@fast_math`".into(),
                hint: Some("replace `@relaxed` with `@fast_math`".into()),
                span: old.span,
                fixes: vec![crate::diag::Fix::single(
                    "replace `@relaxed` with `@fast_math`",
                    crate::diag::Applicability::MachineApplicable,
                    old.span,
                    "@fast_math",
                )],
            });
        }
        let is_relaxed = attrs.iter().any(|a| a.name == "fast_math");
        let is_cold = attrs.iter().any(|a| a.name == "cold");
        let is_pub = self.eat(&TokenKind::Pub);
        let (kind, end) = match &self.peek().kind {
            TokenKind::Fn => {
                let mut f = self.parse_fn(false, false)?;
                f.is_relaxed = is_relaxed;
                f.is_cold = is_cold;
                let end = f.span;
                (ItemKind::Fn(f), end)
            }
            TokenKind::Unsafe => {
                let u_start = self.bump().span;
                if self.peek().kind == TokenKind::Impl {
                    let mut i = self.parse_impl_def()?;
                    i.is_unsafe = true;
                    i.span = u_start.merge(i.span);
                    let end = i.span;
                    (ItemKind::Impl(i), end)
                } else {
                    let mut f = self.parse_fn(false, true)?;
                    f.is_relaxed = is_relaxed;
                    f.is_cold = is_cold;
                    f.span = u_start.merge(f.span);
                    let end = f.span;
                    (ItemKind::Fn(f), end)
                }
            }
            TokenKind::Extern => {
                let ef = self.parse_extern_fn()?;
                let end = ef.span;
                (ItemKind::ExternFn(ef), end)
            }
            TokenKind::Type => {
                let t = self.parse_type_def()?;
                let end = t.span;
                (ItemKind::Type(t), end)
            }
            TokenKind::Enum => {
                let e = self.parse_enum_def()?;
                let end = e.span;
                (ItemKind::Enum(e), end)
            }
            TokenKind::Trait => {
                let tr = self.parse_trait_def()?;
                let end = tr.span;
                (ItemKind::Trait(tr), end)
            }
            TokenKind::Impl => {
                let i = self.parse_impl_def()?;
                let end = i.span;
                (ItemKind::Impl(i), end)
            }
            TokenKind::Use => {
                self.bump();
                let mut path = Vec::new();
                let (first, mut end) = self.expect_ident()?;
                path.push(first);
                loop {
                    self.check_rust_double_colon()?;
                    if !self.eat(&TokenKind::Dot) {
                        break;
                    }
                    let (seg, s) = self.expect_ident()?;
                    path.push(seg);
                    end = s;
                }
                (ItemKind::Use(path), end)
            }
            TokenKind::Comptime => {
                self.bump();
                if self.eat(&TokenKind::Let) {
                    let (name, _) = self.expect_ident()?;
                    let ty = if self.eat(&TokenKind::Colon) {
                        Some(self.parse_type_expr()?)
                    } else {
                        None
                    };
                    self.expect(TokenKind::Eq, "`=`")?;
                    let value = self.parse_expr()?;
                    let end = value.span;
                    (ItemKind::ComptimeConst { name, ty, value }, end)
                } else {
                    let b = self.parse_block()?;
                    let end = b.span;
                    (ItemKind::ComptimeBlock(b), end)
                }
            }
            TokenKind::Ident(s) if s == "const" && self.peek_at(1).kind == TokenKind::Fn => {
                let sp = self.peek().span;
                let word = Span::new(sp.start, self.peek_at(1).span.start);
                return Err(ParseError {
                    code: "E0039",
                    message: "KS-Lang has no `const fn`".into(),
                    hint: Some("write a plain `fn`: any function without effects also runs at compile time".into()),
                    span: sp,
                    fixes: vec![crate::diag::Fix::single("remove `const`", crate::diag::Applicability::MachineApplicable, word, "")],
                });
            }
            TokenKind::Ident(s) if s == "const" => {
                let sp = self.peek().span;
                return Err(ParseError {
                    code: "E0039",
                    message: "Rust `const` is written `comptime let` in KS-Lang".into(),
                    hint: Some("replace `const` with `comptime let`, as in `comptime let MAX: i64 = 10`".into()),
                    span: sp,
                    fixes: vec![crate::diag::Fix::single("replace `const` with `comptime let`", crate::diag::Applicability::MachineApplicable, sp, "comptime let")],
                });
            }
            TokenKind::Ident(s) if s == "struct" => {
                let sp = self.peek().span;
                return Err(ParseError {
                    code: "E0039",
                    message: "Rust `struct` is written `type` in KS-Lang".into(),
                    hint: Some("replace `struct` with `type`".into()),
                    span: sp,
                    fixes: vec![crate::diag::Fix::single(
                        "replace `struct` with `type`",
                        crate::diag::Applicability::MachineApplicable,
                        sp,
                        "type",
                    )],
                });
            }
            other => {
                return Err(ParseError {
                    code: "E0002",
                    message: format!(
                        "expected item (`fn`, `type`, `enum`, `impl`, `use`), found `{other:?}`"
                    ),
                    hint: None,
                    span: self.peek().span,
                    fixes: Vec::new(),
                });
            }
        };
        if let ItemKind::Fn(f) = &kind
            && let Some(cond) = f.requires()
        {
            let caller = ["export", "test", "reference"].into_iter().find(|name| attrs.iter().any(|a| a.name == *name));
            let caller = caller.map(|name| format!("`@{name}` function")).or((f.name == "main").then(|| "`main`".into()));
            if let Some(f) = caller {
                return Err(no_caller(&format!("{f} cannot have `requires`: it is called from outside the program"), cond.span));
            }
        }
        Ok(Item {
            attrs,
            is_pub,
            kind,
            span: start.merge(end),
        })
    }

    pub(super) fn parse_generics(&mut self) -> Result<Vec<GenericParam>, ParseError> {
        let mut params = Vec::new();
        if !self.eat(&TokenKind::LBracket) {
            return Ok(params);
        }
        while !matches!(self.peek().kind, TokenKind::RBracket | TokenKind::Eof) {
            let start = self.peek().span;
            let is_comptime = self.eat(&TokenKind::Comptime);
            let (name, mut end) = self.expect_ident()?;
            if !is_comptime && self.eat(&TokenKind::Dot) {
                let bound = self.parse_assoc_bound(&name, start)?;
                let Some(owner) = params.iter_mut().find(|p: &&mut GenericParam| !p.is_comptime && p.name == name) else {
                    return Err(ParseError {
                        code: "E0002",
                        message: format!("`{name}.{}` needs a type parameter `{name}` before it in the same list", bound.name),
                        hint: Some(format!("write `[{name}: Trait, {name}.{}: Bound]`", bound.name)),
                        span: bound.span,
                        fixes: Vec::new(),
                    });
                };
                owner.assoc.push(bound);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
                continue;
            }
            let mut const_ty = None;
            let mut bounds = Vec::new();
            if self.eat(&TokenKind::Colon) {
                if is_comptime {
                    let t = self.parse_type_expr()?;
                    end = t.span;
                    const_ty = Some(t);
                } else {
                    end = self.parse_bounds(&mut bounds)?;
                }
            }
            params.push(GenericParam {
                is_comptime,
                name,
                const_ty,
                bounds,
                assoc: Vec::new(),
                span: start.merge(end),
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RBracket, "`]`")?;
        Ok(params)
    }

    /// `A + B` after the `:` of a type parameter.
    fn parse_bounds(&mut self, bounds: &mut Vec<String>) -> Result<Span, ParseError> {
        loop {
            let (b, end) = self.expect_ident()?;
            bounds.push(b);
            if !self.eat(&TokenKind::Plus) {
                return Ok(end);
            }
        }
    }

    /// The rest of `I.Item: A + B` or `I.Item = T`, after the dot.
    fn parse_assoc_bound(&mut self, owner: &str, start: Span) -> Result<AssocBound, ParseError> {
        let (name, _) = self.expect_ident()?;
        let mut bounds = Vec::new();
        let mut equals = None;
        let end = if self.eat(&TokenKind::Eq) {
            let t = self.parse_type_expr()?;
            let end = t.span;
            equals = Some(t);
            end
        } else {
            self.expect(TokenKind::Colon, &format!("`:` or `=` after `{owner}.{name}`"))?;
            self.parse_bounds(&mut bounds)?
        };
        Ok(AssocBound { name, bounds, equals, span: start.merge(end) })
    }

    pub(super) fn parse_extern_fn(&mut self) -> Result<ExternFnDef, ParseError> {
        let start = self.expect(TokenKind::Extern, "`extern`")?;
        let abi = match self.peek().kind.clone() {
            TokenKind::StrLit(s) => {
                self.bump();
                s
            }
            other => {
                return Err(ParseError {
                    code: "E0002",
                    message: format!("expected ABI string literal (e.g. `\"C\"`), found `{other:?}`"),
                    hint: Some("write `extern \"C\" fn name(...)`".into()),
                    span: self.peek().span,
                    fixes: Vec::new(),
                });
            }
        };
        self.expect(TokenKind::Fn, "`fn`")?;
        let (name, _) = self.expect_ident()?;
        self.expect(TokenKind::LParen, "`(`")?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let p_start = self.peek().span;
            let (p_name, _) = self.expect_ident()?;
            self.expect(TokenKind::Colon, "`:`")?;
            let ty = self.parse_type_expr()?;
            let p_span = p_start.merge(ty.span);
            params.push(Param {
                conv: ParamConv::Let,
                name: p_name,
                is_self: false,
                ty,
                span: p_span,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let mut end = self.expect(TokenKind::RParen, "`)`")?;
        let ret_ty = if self.eat(&TokenKind::Arrow) {
            let r = self.parse_type_expr()?;
            end = r.span;
            Some(r)
        } else {
            None
        };
        Ok(ExternFnDef {
            abi,
            name,
            params,
            ret_ty,
            span: start.merge(end),
        })
    }

    pub(super) fn parse_fn(&mut self, in_impl: bool, is_unsafe: bool) -> Result<FnDef, ParseError> {
        let start = self.expect(TokenKind::Fn, "`fn`")?;
        let (name, _) = self.expect_ident()?;
        let generics = self.parse_generics()?;
        self.expect(TokenKind::LParen, "`(`")?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let p_start = self.peek().span;
            let conv = if self.eat(&TokenKind::Inout) {
                ParamConv::Inout
            } else if self.eat(&TokenKind::Move) {
                ParamConv::Sink
            } else if matches!(self.peek().kind, TokenKind::Sink) {
                let sp = self.bump().span;
                return Err(ParseError {
                    code: "E0002",
                    message: "`sink` parameter mode was renamed to `move`".into(),
                    hint: Some("replace `sink x: T` / `sink self` with `move x: T` / `move self`".into()),
                    span: sp,
                    fixes: vec![crate::diag::Fix::single(
                        "replace `sink` with `move`",
                        crate::diag::Applicability::MachineApplicable,
                        sp,
                        "move",
                    )],
                });
            } else if self.eat(&TokenKind::Comptime) {
                ParamConv::Comptime
            } else {
                ParamConv::Let
            };
            let (p_name, p_name_span) = self.expect_ident_or_self()?;
            let (is_self, ty, p_span) = if p_name == "self" {
                if !in_impl {
                    return Err(ParseError {
                        code: "E0002",
                        message: "`self` parameter is only valid inside an `impl` or `trait` block"
                            .into(),
                        hint: Some("move this function into an `impl Type { ... }` block or give the parameter an explicit type".into()),
                        span: p_name_span,
                        fixes: Vec::new(),
                    });
                }
                let ty = TypeExpr {
                    kind: TypeExprKind::Named {
                        qualifier: None,
                        name: "Self".to_string(),
                        args: Vec::new(),
                    },
                    span: p_name_span,
                };
                (true, ty, p_start.merge(p_name_span))
            } else {
                self.expect(TokenKind::Colon, "`:`")?;
                let ty = self.parse_type_expr()?;
                let p_span = p_start.merge(ty.span);
                (false, ty, p_span)
            };
            params.push(Param {
                conv,
                name: p_name,
                is_self,
                ty,
                span: p_span,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RParen, "`)`")?;
        let mut ret_place = None;
        let ret_ty = if self.eat(&TokenKind::Arrow) {
            if self.eat(&TokenKind::Let) {
                ret_place = Some(RetPlace::Let);
            } else if self.eat(&TokenKind::Inout) {
                ret_place = Some(RetPlace::Inout);
            }
            Some(self.parse_type_expr()?)
        } else {
            None
        };
        let requires = self.parse_requires()?;
        let mut body = self.parse_block()?;
        let span = start.merge(body.span);
        if let Some(cond) = requires {
            let span = cond.span;
            body.stmts.insert(0, Stmt { kind: StmtKind::Requires(cond), span });
        }
        Ok(FnDef {
            is_unsafe,
            is_relaxed: false,
            is_cold: false,
            name,
            generics,
            params,
            ret_ty,
            ret_place,
            body,
            span,
        })
    }

    /// `requires <condition>` before the body of a function. `requires` is a name anywhere else.
    fn parse_requires(&mut self) -> Result<Option<Expr>, ParseError> {
        let mut at = 0;
        while matches!(self.peek_at(at).kind, TokenKind::Nl) {
            at += 1;
        }
        if !matches!(&self.peek_at(at).kind, TokenKind::Ident(s) if s == "requires") {
            return Ok(None);
        }
        self.skip_newlines();
        self.bump();
        Ok(Some(self.parse_expr()?))
    }

    pub(super) fn parse_enum_def(&mut self) -> Result<EnumDef, ParseError> {
        let start = self.expect(TokenKind::Enum, "`enum`")?;
        let (name, _) = self.expect_ident()?;
        let generics = self.parse_generics()?;
        self.open_brace()?;
        self.skip_newlines();
        let mut variants = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (v_name, v_start) = self.expect_ident()?;
            let mut v_end = v_start;
            let mut fields = Vec::new();
            if self.eat(&TokenKind::LParen) {
                let mut idx = 0usize;
                while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
                    // Support both named `Circle(r: f64)` and positional `Some(i64)` fields.
                    let is_named = matches!(self.peek().kind, TokenKind::Ident(_))
                        && matches!(self.peek_at(1).kind, TokenKind::Colon);
                    if is_named {
                        let (f_name, f_start) = self.expect_ident()?;
                        self.expect(TokenKind::Colon, "`:`")?;
                        let ty = self.parse_type_expr()?;
                        let f_span = f_start.merge(ty.span);
                        fields.push(FieldDef {
                            is_pub: false,
                            name: f_name,
                            ty,
                            span: f_span,
                        });
                    } else {
                        let ty = self.parse_type_expr()?;
                        let f_span = ty.span;
                        fields.push(FieldDef {
                            is_pub: false,
                            name: format!("_{idx}"),
                            ty,
                            span: f_span,
                        });
                    }
                    idx += 1;
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                v_end = self.expect(TokenKind::RParen, "`)`")?;
            }
            variants.push(VariantDef {
                name: v_name,
                fields,
                span: v_start.merge(v_end),
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect_line_end("a variant", " or a `,`")?;
            }
            self.skip_newlines();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(EnumDef {
            name,
            generics,
            variants,
            span: start.merge(end),
        })
    }

    pub(super) fn parse_trait_def(&mut self) -> Result<TraitDef, ParseError> {
        let start = self.expect(TokenKind::Trait, "`trait`")?;
        let (name, _) = self.expect_ident()?;
        let generics = self.parse_generics()?;
        self.open_brace()?;
        self.skip_newlines();
        let mut assoc_types = Vec::new();
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            self.check_impl_end()?;
            let at = self.pos;
            if let Err(e) = self.parse_trait_method(&mut assoc_types, &mut methods) {
                self.recover_method(at, e)?;
            }
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(TraitDef {
            name,
            generics,
            assoc_types,
            methods,
            span: start.merge(end),
        })
    }

    /// Parses one method or associated type.
    fn parse_trait_method(&mut self, assoc_types: &mut Vec<String>, methods: &mut Vec<TraitMethod>) -> Result<(), ParseError> {
        if self.eat(&TokenKind::Type) {
            let (assoc_name, _) = self.expect_ident()?;
            assoc_types.push(assoc_name);
            self.expect_line_end("an associated type", "")?;
            self.skip_newlines();
            return Ok(());
        }
        let m_start = self.expect(TokenKind::Fn, "`fn`")?;
        let (m_name, _) = self.expect_ident()?;
        let m_generics = self.parse_generics()?;
        self.expect(TokenKind::LParen, "`(`")?;
        let mut params = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RParen | TokenKind::Eof) {
            let p_start = self.peek().span;
            let conv = if self.eat(&TokenKind::Inout) {
                ParamConv::Inout
            } else if self.eat(&TokenKind::Move) {
                ParamConv::Sink
            } else if matches!(self.peek().kind, TokenKind::Sink) {
                let sp = self.bump().span;
                return Err(ParseError {
                    code: "E0002",
                    message: "`sink` parameter mode was renamed to `move`".into(),
                    hint: Some("replace `sink x: T` / `sink self` with `move x: T` / `move self`".into()),
                    span: sp,
                    fixes: vec![crate::diag::Fix::single(
                        "replace `sink` with `move`",
                        crate::diag::Applicability::MachineApplicable,
                        sp,
                        "move",
                    )],
                });
            } else {
                ParamConv::Let
            };
            let (p_name, p_name_span) = self.expect_ident_or_self()?;
            let (is_self, ty, p_span) = if p_name == "self" {
                let ty = TypeExpr {
                    kind: TypeExprKind::Named {
                        qualifier: None,
                        name: "Self".to_string(),
                        args: Vec::new(),
                    },
                    span: p_name_span,
                };
                (true, ty, p_start.merge(p_name_span))
            } else {
                self.expect(TokenKind::Colon, "`:`")?;
                let ty = self.parse_type_expr()?;
                let p_span = p_start.merge(ty.span);
                (false, ty, p_span)
            };
            params.push(Param {
                conv,
                name: p_name,
                is_self,
                ty,
                span: p_span,
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let mut m_end = self.expect(TokenKind::RParen, "`)`")?;
        let ret_ty = if self.eat(&TokenKind::Arrow) {
            let t = self.parse_type_expr()?;
            m_end = t.span;
            Some(t)
        } else {
            None
        };
        if let Some(cond) = self.parse_requires()? {
            return Err(no_caller("a trait method cannot have `requires`", cond.span));
        }
        let default_body = if self.at_brace() {
            let b = self.parse_block()?;
            m_end = b.span;
            Some(b)
        } else {
            None
        };
        methods.push(TraitMethod {
            name: m_name,
            generics: m_generics,
            params,
            ret_ty,
            default_body,
            span: m_start.merge(m_end),
        });
        self.expect_line_end("a method", "")?;
        self.skip_newlines();
        Ok(())
    }

    pub(super) fn parse_impl_def(&mut self) -> Result<ImplDef, ParseError> {
        let start = self.expect(TokenKind::Impl, "`impl`")?;
        let generics = self.parse_generics()?;
        let (first_mod, first_name) = self.parse_opt_qualified_ident()?;
        let first_args = if self.eat(&TokenKind::LBracket) {
            let (args, _) = self.parse_type_arg_list()?;
            args
        } else {
            Vec::new()
        };

        let (trait_mod, trait_name, target_mod, target, target_args) =
            if self.eat(&TokenKind::For) {
                let (tmod, tname) = self.parse_opt_qualified_ident()?;
                let targs = if self.eat(&TokenKind::LBracket) {
                    let (args, _) = self.parse_type_arg_list()?;
                    args
                } else {
                    Vec::new()
                };
                (first_mod, Some(first_name), tmod, tname, targs)
            } else {
                (None, None, first_mod, first_name, first_args)
            };

        self.open_brace()?;
        self.skip_newlines();
        let mut assoc_types = Vec::new();
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            self.check_impl_end()?;
            let at = self.pos;
            if let Err(e) = self.parse_impl_method(&mut assoc_types, &mut methods) {
                self.recover_method(at, e)?;
            }
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(ImplDef {
            is_unsafe: false,
            generics,
            trait_mod,
            trait_name,
            target_mod,
            target,
            target_args,
            assoc_types,
            methods,
            span: start.merge(end),
        })
    }

    /// Parses one method or associated type.
    fn parse_impl_method(&mut self, assoc_types: &mut Vec<(String, TypeExpr, Span)>, methods: &mut Vec<ImplMethod>) -> Result<(), ParseError> {
        if self.eat(&TokenKind::Type) {
            let a_start = self.tokens[self.pos - 1].span;
            let (aname, _) = self.expect_ident()?;
            self.expect(TokenKind::Eq, "`=`")?;
            let aty = self.parse_type_expr()?;
            let aspan = a_start.merge(aty.span);
            assoc_types.push((aname, aty, aspan));
            self.expect_line_end("an associated type", "")?;
            self.skip_newlines();
            return Ok(());
        }
        let mut m_relaxed = false;
        let mut m_cold = false;
        while self.eat(&TokenKind::At) {
            let a_start = self.tokens[self.pos - 1].span;
            let (aname, a_end) = self.expect_ident()?;
            if aname == "relaxed" {
                let full_span = a_start.merge(a_end);
                return Err(ParseError {
                    code: "E0002",
                    message: "`@relaxed` was renamed to `@fast_math`".into(),
                    hint: Some("replace `@relaxed` with `@fast_math`".into()),
                    span: full_span,
                    fixes: vec![crate::diag::Fix::single(
                        "replace `@relaxed` with `@fast_math`",
                        crate::diag::Applicability::MachineApplicable,
                        full_span,
                        "@fast_math",
                    )],
                });
            }
            let given = if aname == "cold" { m_cold } else { m_relaxed };
            if given
                && METHOD_ATTRS.contains(&aname.as_str())
                && let Some(e) = repeated_attr(&aname, a_start.merge(a_end))
            {
                return Err(e);
            }
            if aname == "fast_math" {
                m_relaxed = true;
            } else if aname == "cold" {
                if self.eat(&TokenKind::LParen) {
                    return Err(ParseError {
                        code: "E0002",
                        message: "`@cold` takes no arguments".into(),
                        hint: None,
                        span: a_start.merge(a_end),
                        fixes: Vec::new(),
                    });
                }
                m_cold = true;
            } else {
                let span = a_start.merge(a_end);
                return Err(unknown_attr("method attribute", &aname, METHOD_ATTRS, span));
            }
            self.skip_newlines();
        }
        let is_pub = self.eat(&TokenKind::Pub);
        let is_unsafe = self.eat(&TokenKind::Unsafe);
        let mut def = self.parse_fn(true, is_unsafe)?;
        def.is_relaxed = m_relaxed;
        def.is_cold = m_cold;
        methods.push(ImplMethod { is_pub, def });
        self.expect_line_end("a method", "")?;
        self.skip_newlines();
        Ok(())
    }

    fn parse_opt_qualified_ident(&mut self) -> Result<(Option<String>, String), ParseError> {
        let (first, _) = self.expect_ident()?;
        if self.eat(&TokenKind::Dot) {
            let (second, _) = self.expect_ident()?;
            Ok((Some(first), second))
        } else {
            Ok((None, first))
        }
    }

    pub(super) fn parse_type_def(&mut self) -> Result<TypeDef, ParseError> {
        let start = self.expect(TokenKind::Type, "`type`")?;
        let (name, _) = self.expect_ident()?;
        let generics = self.parse_generics()?;
        self.open_brace()?;
        self.skip_newlines();
        let mut fields = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let start = self.peek().span;
            let is_pub = self.eat(&TokenKind::Pub);
            let (f_name, _) = self.expect_ident()?;
            self.expect(TokenKind::Colon, "`:`")?;
            let ty = self.parse_type_expr()?;
            let f_span = start.merge(ty.span);
            fields.push(FieldDef {
                is_pub,
                name: f_name,
                ty,
                span: f_span,
            });
            if !self.eat(&TokenKind::Comma) {
                self.expect_line_end("a field", " or a `,`")?;
            }
            self.skip_newlines();
        }
        let end = self.expect(TokenKind::RBrace, "`}`")?;
        Ok(TypeDef {
            name,
            generics,
            fields,
            span: start.merge(end),
        })
    }
}
