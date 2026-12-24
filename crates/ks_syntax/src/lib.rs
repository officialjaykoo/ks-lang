//! Lexer, AST, and recursive-descent parser for KS-Lang.

pub mod ast;
pub mod attrs;
pub mod diag;
pub mod lexer;
pub mod parser;

pub use ast::*;
pub use diag::{json_escape, lookup_error, Applicability, ErrorInfo, Fix, TextEdit, ERROR_CATALOG};
pub use lexer::{lex, Span, Token, TokenKind};
pub use parser::{parse, parse_all, placeholder_expr, ParseError};
