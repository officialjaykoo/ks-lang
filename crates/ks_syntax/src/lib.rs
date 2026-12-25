//! Lexer, AST, and recursive-descent parser for KS-Lang.

pub mod ast;
pub mod attrs;
pub mod diag;
pub mod lexer;
pub mod parser;

pub use ast::*;
pub use diag::{
    error_topic, json_escape, lookup_error, Applicability, ErrorInfo, Fix, TextEdit, ERROR_CATALOG, ERROR_TOPICS,
};
pub use lexer::{lex, Span, Token, TokenKind};
pub use parser::{parse, parse_all, parse_part, placeholder_expr, ParseError};
