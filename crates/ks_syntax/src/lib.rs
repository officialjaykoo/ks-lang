//! Lexer, AST, and recursive-descent parser for KS-Lang.

pub mod ast;
pub mod lexer;
pub mod parser;

pub use ast::*;
pub use lexer::{lex, Span, Token, TokenKind};
pub use parser::{parse, ParseError};
