//! Lexer, AST, and recursive-descent parser for KS-Lang.

pub mod ast;
pub mod diag;
pub mod lexer;
pub mod parser;

pub use ast::*;
pub use diag::{lookup_error, ErrorInfo, ERROR_CATALOG};
pub use lexer::{lex, lex_legacy_1a, Span, Token, TokenKind};
pub use parser::{collect_step1a_edits, parse, MigrateEdit, ParseError};
