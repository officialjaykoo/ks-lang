mod exprs;
mod fstr;
mod items;
mod patterns;
mod types;

use crate::ast::Module;
use crate::lexer::{lex, lex_legacy_1a, Span, Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrateEdit {
    pub start: usize,
    pub end: usize,
    pub replacement: &'static str,
}

pub fn parse(src: &str) -> Result<Module, ParseError> {
    let tokens = lex(src).map_err(|e| ParseError {
        code: "E0001",
        message: e.message,
        hint: None,
        span: e.span,
    })?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        legacy_1a: false,
        migrate_edits: Vec::new(),
    };
    parser.parse_module()
}

/// Parses pre-Step-1a KS-Lang source using the legacy newline rule and returns
/// exact byte-span edits (`var` -> `let mut`, missing `;` insertions) to migrate to Step 1a.
pub fn collect_step1a_edits(src: &str) -> Result<Vec<MigrateEdit>, ParseError> {
    let tokens = lex_legacy_1a(src).map_err(|e| ParseError {
        code: "E0001",
        message: e.message,
        hint: None,
        span: e.span,
    })?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        legacy_1a: true,
        migrate_edits: Vec::new(),
    };
    parser.parse_module()?;
    Ok(parser.migrate_edits)
}

pub(super) struct Parser {
    pub(super) tokens: Vec<Token>,
    pub(super) pos: usize,
    pub(super) legacy_1a: bool,
    pub(super) migrate_edits: Vec<MigrateEdit>,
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
            })
        }
    }

    pub(super) fn expect_semi(&mut self, context: &str, insert_at: usize) -> Result<(), ParseError> {
        if self.eat(&TokenKind::Semi) {
            return Ok(());
        }
        if self.legacy_1a {
            let at = if self.pos > 0 {
                self.tokens[self.pos - 1].span.end.max(insert_at)
            } else {
                insert_at
            };
            self.migrate_edits.push(MigrateEdit {
                start: at,
                end: at,
                replacement: ";",
            });
            return Ok(());
        }
        let tok = self.peek().clone();
        Err(ParseError {
            code: "E0002",
            message: format!("expected `;` {context}, found `{:?}`", tok.kind),
            hint: Some(
                "statements and declarations in KS-Lang end with `;` (omit `;` only on a block's final tail expression or block-bodied statements)".into(),
            ),
            span: tok.span,
        })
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
            }),
        }
    }

    fn parse_module(&mut self) -> Result<Module, ParseError> {
        let mut items = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek().kind, TokenKind::Eof) {
            if self.eat(&TokenKind::Semi) {
                self.skip_newlines();
                continue;
            }
            items.push(self.parse_item()?);
            self.skip_newlines();
        }
        Ok(Module { items })
    }
}
