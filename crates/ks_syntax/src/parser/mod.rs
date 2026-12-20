mod exprs;
mod fstr;
mod items;
mod patterns;
mod types;

use crate::ast::Module;
use crate::diag::{Applicability, Fix, TextEdit};
use crate::lexer::{lex, Span, Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    pub fixes: Vec<Fix>,
}

pub fn parse(src: &str) -> Result<Module, ParseError> {
    let tokens = lex(src).map_err(|e| {
        if src.get(e.span.start..e.span.end) == Some(";") {
            ParseError {
                code: "E0039",
                message: "semicolons `;` are not used in KS-Lang".into(),
                hint: Some("KS-Lang terminates statements with newlines; remove `;`".into()),
                span: e.span,
                fixes: vec![Fix::single(
                    "remove `;`",
                    Applicability::MachineApplicable,
                    e.span,
                    "",
                )],
            }
        } else {
            ParseError {
                code: "E0001",
                message: e.message,
                hint: None,
                span: e.span,
                fixes: Vec::new(),
            }
        }
    })?;
    let mut parser = Parser { tokens, pos: 0 };
    parser.parse_module()
}

pub(super) struct Parser {
    pub(super) tokens: Vec<Token>,
    pub(super) pos: usize,
}

impl Parser {
    pub(super) fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    pub(super) fn peek_at(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    pub(super) fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    pub(super) fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokenKind::Nl) {
            self.bump();
        }
    }

    pub(super) fn eat(&mut self, expected: &TokenKind) -> bool {
        if &self.peek().kind == expected {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(super) fn expect(&mut self, expected: TokenKind, label: &str) -> Result<Span, ParseError> {
        let tok = self.peek().clone();
        if tok.kind == expected {
            self.bump();
            Ok(tok.span)
        } else {
            Err(ParseError {
                code: "E0002",
                message: format!("expected {label}, found `{:?}`", tok.kind),
                hint: None,
                span: tok.span,
                fixes: Vec::new(),
            })
        }
    }

    pub(super) fn expect_ident(&mut self) -> Result<(String, Span), ParseError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(name) => {
                self.bump();
                Ok((name, tok.span))
            }
            _ => Err(ParseError {
                code: "E0002",
                message: format!("expected identifier, found `{:?}`", tok.kind),
                hint: None,
                span: tok.span,
                fixes: Vec::new(),
            }),
        }
    }

    /// Recognizes Rust `::` path separator and returns an `E0039` diagnostic with a fix to `.`.
    pub(super) fn check_rust_double_colon(&self) -> Result<(), ParseError> {
        if matches!(self.peek().kind, TokenKind::Colon)
            && matches!(self.peek_at(1).kind, TokenKind::Colon)
            && self.peek().span.end == self.peek_at(1).span.start
        {
            let full = self.peek().span.merge(self.peek_at(1).span);
            return Err(ParseError {
                code: "E0039",
                message: "Rust path separator `::` is written `.` in KS-Lang".into(),
                hint: Some("replace `::` with `.`".into()),
                span: full,
                fixes: vec![Fix::single(
                    "replace `::` with `.`",
                    Applicability::MachineApplicable,
                    full,
                    ".",
                )],
            });
        }
        Ok(())
    }

    /// Recognizes Rust `<T, ...>` angle-bracket generics starting at `lt_idx`.
    /// When `require_expr_follow` is true (expression position), only matches if the closing `>`
    /// is followed by `.`, `(`, or `:` so valid `<` comparisons are never misclassified.
    /// Restricts interior tokens to type-argument syntax so expressions like `A < x || y > (z + 1)`
    /// are never misidentified as generics.
    pub(super) fn rust_angle_generics_error(
        &self,
        lt_idx: usize,
        require_expr_follow: bool,
    ) -> Option<ParseError> {
        if !matches!(self.tokens.get(lt_idx).map(|t| &t.kind), Some(TokenKind::Lt)) {
            return None;
        }
        let lt_span = self.tokens[lt_idx].span;
        let mut depth_angle = 1usize;
        let mut depth_brack = 0usize;
        let mut depth_paren = 0usize;
        let mut i = lt_idx + 1;
        while i < self.tokens.len() {
            let tok = &self.tokens[i];
            match &tok.kind {
                TokenKind::Lt => depth_angle += 1,
                TokenKind::Gt | TokenKind::Shr => {
                    let close_count = if matches!(tok.kind, TokenKind::Shr) { 2 } else { 1 };
                    if close_count > depth_angle {
                        return None;
                    }
                    depth_angle -= close_count;
                    if depth_angle == 0 {
                        let gt_span = if close_count == 2 {
                            // `>>` closes both inner and outer generics; replace the outer `>` first.
                            Span::new(tok.span.start + 1, tok.span.end)
                        } else {
                            tok.span
                        };
                        if require_expr_follow {
                            let next = self.tokens.get(i + 1).map(|t| &t.kind);
                            let ok_follow = matches!(
                                next,
                                Some(TokenKind::Dot | TokenKind::LParen | TokenKind::Colon)
                            );
                            if !ok_follow {
                                return None;
                            }
                        }
                        let full = lt_span.merge(gt_span);
                        return Some(ParseError {
                            code: "E0039",
                            message: "Rust angle-bracket generics `<...>` are written `[...]` in KS-Lang".into(),
                            hint: Some("replace `<...>` with `[...]` (e.g. `List[i64]`)".into()),
                            span: full,
                            fixes: vec![Fix {
                                label: "replace `<...>` with `[...]`".into(),
                                applicability: Applicability::MachineApplicable,
                                edits: vec![
                                    TextEdit {
                                        span: lt_span,
                                        replacement: "[".into(),
                                        label: "replace `<` with `[`".into(),
                                    },
                                    TextEdit {
                                        span: gt_span,
                                        replacement: "]".into(),
                                        label: "replace `>` with `]`".into(),
                                    },
                                ],
                            }],
                        });
                    }
                }
                TokenKind::LBracket => depth_brack += 1,
                TokenKind::RBracket => {
                    if depth_brack == 0 {
                        return None;
                    }
                    depth_brack -= 1;
                }
                TokenKind::LParen => depth_paren += 1,
                TokenKind::RParen => {
                    if depth_paren == 0 {
                        return None;
                    }
                    depth_paren -= 1;
                }
                TokenKind::Ident(_)
                | TokenKind::Dot
                | TokenKind::Comma
                | TokenKind::Star
                | TokenKind::IntLit(_, _)
                | TokenKind::StrLit(_)
                | TokenKind::Fn
                | TokenKind::Extern
                | TokenKind::Arrow => {}
                _ => return None,
            }
            i += 1;
        }
        None
    }

    fn parse_module(&mut self) -> Result<Module, ParseError> {
        let mut items = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek().kind, TokenKind::Eof) {
            items.push(self.parse_item()?);
            self.skip_newlines();
        }
        Ok(Module { items })
    }
}
