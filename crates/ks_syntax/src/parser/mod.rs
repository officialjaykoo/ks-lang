mod exprs;
mod fstr;
mod items;
mod patterns;
mod types;

use crate::ast::Module;
use crate::diag::Fix;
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
    let tokens = lex(src).map_err(|e| ParseError {
        code: "E0001",
        message: e.message,
        hint: None,
        span: e.span,
        fixes: Vec::new(),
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
