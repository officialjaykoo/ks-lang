use logos::Logos;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Logos, Debug, Clone, PartialEq)]
#[logos(skip r"[ \t]+")]
#[logos(skip r"//[^\n]*")]
pub enum RawToken {
    #[regex(r"\r?\n")]
    Newline,

    #[token("/*")]
    BlockCommentStart,

    // Keywords
    #[token("fn")]
    Fn,
    #[token("let")]
    Let,
    #[token("mut")]
    Mut,
    #[token("var")]
    Var,
    #[token("type")]
    Type,
    #[token("enum")]
    Enum,
    #[token("trait")]
    Trait,
    #[token("impl")]
    Impl,
    #[token("for")]
    For,
    #[token("in")]
    In,
    #[token("while")]
    While,
    #[token("loop")]
    Loop,
    #[token("break")]
    Break,
    #[token("continue")]
    Continue,
    #[token("return")]
    Return,
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("match")]
    Match,
    #[token("use")]
    Use,
    #[token("pub")]
    Pub,
    #[token("move")]
    Move,
    #[token("inout")]
    Inout,
    #[token("sink")]
    Sink,
    #[token("comptime")]
    Comptime,
    #[token("defer")]
    Defer,
    #[token("errdefer")]
    ErrDefer,
    #[token("unsafe")]
    Unsafe,
    #[token("extern")]
    Extern,
    #[token("par")]
    Par,
    #[token("task_group")]
    TaskGroup,
    #[token("region")]
    Region,
    #[token("true")]
    True,
    #[token("false")]
    False,

    // Literals
    #[regex(r"[0-9][0-9_]*\.[0-9][0-9_]*([eE][+-]?[0-9][0-9_]*)?|[0-9][0-9_]*[eE][+-]?[0-9][0-9_]*", |lex| lex.slice().to_string())]
    FloatLit(String),

    #[regex(r"0x[0-9a-fA-F_]+([a-z][a-z0-9]*)?|0b[01_]+([a-z][a-z0-9]*)?|[0-9][0-9_]*([a-z][a-z0-9]*)?", |lex| lex.slice().to_string())]
    IntLit(String),

    #[regex(r#"f"([^"\\]|\\.)*""#, |lex| lex.slice().to_string())]
    FStrLit(String),

    #[regex(r#""([^"\\]|\\.)*""#, |lex| lex.slice().to_string())]
    StrLit(String),

    #[regex(r"'([^'\\]|\\.)+'", |lex| lex.slice().to_string())]
    CharLit(String),

    // Identifiers
    #[regex(r"[A-Za-z_][A-Za-z0-9_]*", |lex| lex.slice().to_string())]
    Ident(String),

    // Multi-char operators
    #[token("->")]
    Arrow,
    #[token("=>")]
    FatArrow,
    #[token("..")]
    DotDot,
    #[token("+=")]
    PlusEq,
    #[token("-=")]
    MinusEq,
    #[token("*=")]
    StarEq,
    #[token("/=")]
    SlashEq,
    #[token("%=")]
    PercentEq,
    #[token("&=")]
    AmpEq,
    #[token("|=")]
    PipeEq,
    #[token("^=")]
    CaretEq,
    #[token("<<=")]
    ShlEq,
    #[token(">>=")]
    ShrEq,
    #[token("<<")]
    Shl,
    #[token(">>")]
    Shr,
    #[token("==")]
    EqEq,
    #[token("!=")]
    BangEq,
    #[token("<=")]
    LtEq,
    #[token(">=")]
    GtEq,
    #[token("&&")]
    AndAnd,
    #[token("||")]
    OrOr,

    // Single-char operators & delimiters
    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("=")]
    Eq,
    #[token("<")]
    Lt,
    #[token(">")]
    Gt,
    #[token("!")]
    Bang,
    #[token("&")]
    Amp,
    #[token("|")]
    Pipe,
    #[token("^")]
    Caret,
    #[token(".")]
    Dot,
    #[token(",")]
    Comma,
    #[token(":")]
    Colon,
    #[token(";")]
    Semi,
    #[token("?")]
    Question,
    #[token("@")]
    At,
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Statement-ending newline (SPEC §2)
    Nl,
    Eof,

    // Keywords
    Fn,
    Let,
    Mut,
    Var,
    Type,
    Enum,
    Trait,
    Impl,
    For,
    In,
    While,
    Loop,
    Break,
    Continue,
    Return,
    If,
    Else,
    Match,
    Use,
    Pub,
    Move,
    Inout,
    Sink,
    Comptime,
    Defer,
    ErrDefer,
    Unsafe,
    Extern,
    Par,
    TaskGroup,
    Region,
    True,
    False,

    // Literals
    FloatLit(f64),
    IntLit(u128, Option<String>),
    StrLit(String),
    FStrLit(String),
    CharLit(char),
    Ident(String),

    // Operators & delimiters
    Arrow,
    FatArrow,
    DotDot,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Shl,
    Shr,
    EqEq,
    BangEq,
    LtEq,
    GtEq,
    AndAnd,
    OrOr,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    Lt,
    Gt,
    Bang,
    Amp,
    Pipe,
    Caret,
    Dot,
    Comma,
    Colon,
    Semi,
    Question,
    At,
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
}

impl TokenKind {
    fn can_end_stmt(&self) -> bool {
        matches!(
            self,
            TokenKind::Ident(_)
                | TokenKind::IntLit(_, _)
                | TokenKind::FloatLit(_)
                | TokenKind::StrLit(_)
                | TokenKind::FStrLit(_)
                | TokenKind::CharLit(_)
                | TokenKind::True
                | TokenKind::False
                | TokenKind::RParen
                | TokenKind::RBracket
                | TokenKind::RBrace
                | TokenKind::Question
                | TokenKind::Return
                | TokenKind::Break
                | TokenKind::Continue
        )
    }
}

#[derive(Debug, Clone)]
pub struct LexError {
    pub message: String,
    pub span: Span,
}

fn parse_char_lit(raw: &str, span: Span) -> Result<char, LexError> {
    let inner = &raw[1..raw.len() - 1];
    let mut chars = inner.chars();
    let ch = match chars.next() {
        Some('\\') => match chars.next() {
            Some('n') => '\n',
            Some('t') => '\t',
            Some('r') => '\r',
            Some('0') => '\0',
            Some('\\') => '\\',
            Some('\'') => '\'',
            Some('"') => '"',
            Some(other) => {
                return Err(LexError {
                    message: format!("unknown escape `\\{other}` in char literal"),
                    span,
                });
            }
            None => {
                return Err(LexError {
                    message: "unterminated escape in char literal".into(),
                    span,
                });
            }
        },
        Some(c) => c,
        None => {
            return Err(LexError {
                message: "empty char literal".into(),
                span,
            });
        }
    };
    if chars.next().is_some() {
        return Err(LexError {
            message: "char literal may only contain a single Unicode scalar".into(),
            span,
        });
    }
    Ok(ch)
}

fn unescape_str(raw: &str) -> String {
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn parse_int_lit(raw: &str, span: Span) -> Result<TokenKind, LexError> {
    // Split numeric prefix from optional type suffix (e.g. `10usize`, `42i64`).
    let (radix, body) = if let Some(rest) = raw.strip_prefix("0x") {
        (16, rest)
    } else if let Some(rest) = raw.strip_prefix("0b") {
        (2, rest)
    } else {
        (10, raw)
    };

    let split_idx = body
        .find(|c: char| match radix {
            16 => !(c.is_ascii_hexdigit() || c == '_'),
            2 => !(c == '0' || c == '1' || c == '_'),
            _ => !(c.is_ascii_digit() || c == '_'),
        })
        .unwrap_or(body.len());

    let digits = body[..split_idx].replace('_', "");
    let suffix = if split_idx < body.len() {
        Some(body[split_idx..].to_string())
    } else {
        None
    };

    let val = u128::from_str_radix(&digits, radix).map_err(|e| LexError {
        message: format!("invalid integer literal `{raw}`: {e}"),
        span,
    })?;
    Ok(TokenKind::IntLit(val, suffix))
}

/// Lexes KS-Lang source into tokens (Step 1a+: semicolons, `let mut`, nested `/* ... */` comments).
pub fn lex(src: &str) -> Result<Vec<Token>, LexError> {
    lex_with_mode(src, false)
}

/// Lexes pre-Step-1a KS-Lang source using the legacy Go-style newline rule (used by `ks-migrate`).
pub fn lex_legacy_1a(src: &str) -> Result<Vec<Token>, LexError> {
    lex_with_mode(src, true)
}

fn lex_with_mode(src: &str, emit_nl: bool) -> Result<Vec<Token>, LexError> {
    let mut out: Vec<Token> = Vec::new();
    let mut depth: usize = 0; // tracks () and []
    let mut lexer = RawToken::lexer(src);

    while let Some(res) = lexer.next() {
        let range = lexer.span();
        let span = Span::new(range.start, range.end);
        let raw = res.map_err(|_| LexError {
            message: format!("unexpected token `{}`", &src[range.start..range.end]),
            span,
        })?;

        if raw == RawToken::BlockCommentStart {
            let rem = lexer.remainder().as_bytes();
            let mut cdepth = 1usize;
            let mut i = 0usize;
            while i < rem.len() && cdepth > 0 {
                if i + 1 < rem.len() && rem[i] == b'/' && rem[i + 1] == b'*' {
                    cdepth += 1;
                    i += 2;
                } else if i + 1 < rem.len() && rem[i] == b'*' && rem[i + 1] == b'/' {
                    cdepth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if cdepth > 0 {
                return Err(LexError {
                    message: "unterminated block comment `/*`".into(),
                    span,
                });
            }
            lexer.bump(i);
            continue;
        }

        if raw == RawToken::Newline {
            if emit_nl
                && depth == 0
                && let Some(prev) = out.last()
                && prev.kind.can_end_stmt()
            {
                out.push(Token {
                    kind: TokenKind::Nl,
                    span,
                });
            }
            continue;
        }

        let kind = match raw {
            RawToken::Newline | RawToken::BlockCommentStart => unreachable!(),
            RawToken::Fn => TokenKind::Fn,
            RawToken::Let => TokenKind::Let,
            RawToken::Mut => TokenKind::Mut,
            RawToken::Var => TokenKind::Var,
            RawToken::Type => TokenKind::Type,
            RawToken::Enum => TokenKind::Enum,
            RawToken::Trait => TokenKind::Trait,
            RawToken::Impl => TokenKind::Impl,
            RawToken::For => TokenKind::For,
            RawToken::In => TokenKind::In,
            RawToken::While => TokenKind::While,
            RawToken::Loop => TokenKind::Loop,
            RawToken::Break => TokenKind::Break,
            RawToken::Continue => TokenKind::Continue,
            RawToken::Return => TokenKind::Return,
            RawToken::If => TokenKind::If,
            RawToken::Else => TokenKind::Else,
            RawToken::Match => TokenKind::Match,
            RawToken::Use => TokenKind::Use,
            RawToken::Pub => TokenKind::Pub,
            RawToken::Move => TokenKind::Move,
            RawToken::Inout => TokenKind::Inout,
            RawToken::Sink => TokenKind::Sink,
            RawToken::Comptime => TokenKind::Comptime,
            RawToken::Defer => TokenKind::Defer,
            RawToken::ErrDefer => TokenKind::ErrDefer,
            RawToken::Unsafe => TokenKind::Unsafe,
            RawToken::Extern => TokenKind::Extern,
            RawToken::Par => TokenKind::Par,
            RawToken::TaskGroup => TokenKind::TaskGroup,
            RawToken::Region => TokenKind::Region,
            RawToken::True => TokenKind::True,
            RawToken::False => TokenKind::False,
            RawToken::FloatLit(s) => {
                let clean = s.replace('_', "");
                let val = clean.parse::<f64>().map_err(|e| LexError {
                    message: format!("invalid float literal `{s}`: {e}"),
                    span,
                })?;
                TokenKind::FloatLit(val)
            }
            RawToken::IntLit(s) => parse_int_lit(&s, span)?,
            RawToken::StrLit(s) => TokenKind::StrLit(unescape_str(&s)),
            RawToken::FStrLit(s) => TokenKind::FStrLit(unescape_str(&s[1..])),
            RawToken::CharLit(s) => TokenKind::CharLit(parse_char_lit(&s, span)?),
            RawToken::Ident(s) => TokenKind::Ident(s),
            RawToken::Arrow => TokenKind::Arrow,
            RawToken::FatArrow => TokenKind::FatArrow,
            RawToken::DotDot => TokenKind::DotDot,
            RawToken::PlusEq => TokenKind::PlusEq,
            RawToken::MinusEq => TokenKind::MinusEq,
            RawToken::StarEq => TokenKind::StarEq,
            RawToken::SlashEq => TokenKind::SlashEq,
            RawToken::PercentEq => TokenKind::PercentEq,
            RawToken::AmpEq => TokenKind::AmpEq,
            RawToken::PipeEq => TokenKind::PipeEq,
            RawToken::CaretEq => TokenKind::CaretEq,
            RawToken::ShlEq => TokenKind::ShlEq,
            RawToken::ShrEq => TokenKind::ShrEq,
            RawToken::Shl => TokenKind::Shl,
            RawToken::Shr => TokenKind::Shr,
            RawToken::EqEq => TokenKind::EqEq,
            RawToken::BangEq => TokenKind::BangEq,
            RawToken::LtEq => TokenKind::LtEq,
            RawToken::GtEq => TokenKind::GtEq,
            RawToken::AndAnd => TokenKind::AndAnd,
            RawToken::OrOr => TokenKind::OrOr,
            RawToken::Plus => TokenKind::Plus,
            RawToken::Minus => TokenKind::Minus,
            RawToken::Star => TokenKind::Star,
            RawToken::Slash => TokenKind::Slash,
            RawToken::Percent => TokenKind::Percent,
            RawToken::Eq => TokenKind::Eq,
            RawToken::Lt => TokenKind::Lt,
            RawToken::Gt => TokenKind::Gt,
            RawToken::Bang => TokenKind::Bang,
            RawToken::Amp => TokenKind::Amp,
            RawToken::Pipe => TokenKind::Pipe,
            RawToken::Caret => TokenKind::Caret,
            RawToken::Dot => TokenKind::Dot,
            RawToken::Comma => TokenKind::Comma,
            RawToken::Colon => TokenKind::Colon,
            RawToken::Semi => TokenKind::Semi,
            RawToken::Question => TokenKind::Question,
            RawToken::At => TokenKind::At,
            RawToken::LParen => {
                depth += 1;
                TokenKind::LParen
            }
            RawToken::RParen => {
                depth = depth.saturating_sub(1);
                TokenKind::RParen
            }
            RawToken::LBracket => {
                depth += 1;
                TokenKind::LBracket
            }
            RawToken::RBracket => {
                depth = depth.saturating_sub(1);
                TokenKind::RBracket
            }
            RawToken::LBrace => TokenKind::LBrace,
            RawToken::RBrace => TokenKind::RBrace,
        };

        out.push(Token { kind, span });
    }

    let eof_pos = src.len();
    out.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(eof_pos, eof_pos),
    });
    Ok(out)
}
