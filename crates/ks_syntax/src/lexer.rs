use logos::Logos;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

    // Keywords
    #[token("fn")]
    Fn,
    #[token("let")]
    Let,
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
    #[token("cancel_shield")]
    CancelShield,
    #[token("true")]
    True,
    #[token("false")]
    False,

    // Literals
    #[regex(r"([0-9][0-9_]*\.[0-9][0-9_]*([eE][+-]?[0-9][0-9_]*)?|[0-9][0-9_]*[eE][+-]?[0-9][0-9_]*)(_?(f32|f64))?", |lex| lex.slice().to_string())]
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
    Comptime,
    Defer,
    ErrDefer,
    Unsafe,
    Extern,
    Par,
    TaskGroup,
    Region,
    CancelShield,
    True,
    False,

    // Literals
    FloatLit(f64, Option<String>),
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
                | TokenKind::FloatLit(_, _)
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
            Some(c) => escape(c).ok_or_else(|| unknown_escape(c, span))?,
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

/// What `\c` stands for, in every kind of literal.
fn escape(c: char) -> Option<char> {
    Some(match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        '\\' | '\'' | '"' => c,
        _ => return None,
    })
}

fn unknown_escape(c: char, span: Span) -> LexError {
    let message = format!("unknown escape `\\{}`: there are `\\n`, `\\t`, `\\r`, `\\0`, `\\\\`, `\\'` and `\\\"`", c.escape_debug());
    LexError { message, span }
}

/// The text `inner` stands for, and for each byte of it (and its end) the offset in `inner`. `place`
/// gives the place of such an offset in the source. A `\'` stays as it is with `keep_quotes`.
pub(crate) fn unescape_mapped(inner: &str, place: impl Fn(usize) -> usize, keep_quotes: bool) -> Result<(String, Vec<usize>), LexError> {
    let mut out = String::with_capacity(inner.len());
    let mut at = Vec::with_capacity(inner.len() + 1);
    let mut chars = inner.char_indices();
    while let Some((i, c)) = chars.next() {
        let c = match (c, chars.as_str().chars().next()) {
            ('\\', Some(next)) if !(keep_quotes && next == '\'') => {
                chars.next();
                let span = Span::new(place(i), place(i + 1 + next.len_utf8()));
                escape(next).ok_or_else(|| unknown_escape(next, span))?
            }
            _ => c,
        };
        out.push(c);
        at.resize(out.len(), i);
    }
    at.push(inner.len());
    Ok((out, at))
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

/// Lexes KS-Lang source into tokens, applying the Go-style newline rule (SPEC §2).
pub fn lex(src: &str) -> Result<Vec<Token>, LexError> {
    let (tokens, errors) = lex_all(src);
    errors.into_iter().next().map_or(Ok(tokens), Err)
}

/// Like [`lex`], but goes on after an error: a wrong literal has some other value in the tokens, a
/// `;` ends the statement, and anything else is left out.
pub(crate) fn lex_all(src: &str) -> (Vec<Token>, Vec<LexError>) {
    let mut out: Vec<Token> = Vec::new();
    let mut errors = Vec::new();
    let mut depth: usize = 0; // tracks () and []
    // The depth at each open `{`. A missing `)` ends with the block it is in.
    let mut blocks: Vec<usize> = Vec::new();

    for (res, range) in RawToken::lexer(src).spanned() {
        let span = Span::new(range.start, range.end);
        let mut or = |r: Result<TokenKind, LexError>, other: TokenKind| {
            r.unwrap_or_else(|e| {
                errors.push(e);
                other
            })
        };
        let Ok(raw) = res else {
            let text = &src[range.start..range.end];
            errors.push(LexError { message: format!("unexpected token `{text}`"), span });
            if text == ";" && depth == 0 && out.last().is_some_and(|t| t.kind.can_end_stmt()) {
                out.push(Token { kind: TokenKind::Nl, span });
            }
            continue;
        };

        if raw == RawToken::Newline {
            if depth == 0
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

        // `t.1.0` is two tuple fields, not the float `1.0`.
        if let RawToken::FloatLit(text) = &raw
            && out.last().is_some_and(|t| t.kind == TokenKind::Dot)
            && let Some((first, second)) = text.split_once('.')
            && text.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        {
            let dot = range.start + first.len();
            let (left, right) = (Span::new(range.start, dot), Span::new(dot + 1, range.end));
            out.push(Token { kind: or(parse_int_lit(first, left), TokenKind::IntLit(0, None)), span: left });
            out.push(Token { kind: TokenKind::Dot, span: Span::new(dot, dot + 1) });
            out.push(Token { kind: or(parse_int_lit(second, right), TokenKind::IntLit(0, None)), span: right });
            continue;
        }

        let kind = match raw {
            RawToken::Newline => unreachable!(),
            RawToken::Fn => TokenKind::Fn,
            RawToken::Let => TokenKind::Let,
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
            RawToken::Comptime => TokenKind::Comptime,
            RawToken::Defer => TokenKind::Defer,
            RawToken::ErrDefer => TokenKind::ErrDefer,
            RawToken::Unsafe => TokenKind::Unsafe,
            RawToken::Extern => TokenKind::Extern,
            RawToken::Par => TokenKind::Par,
            RawToken::TaskGroup => TokenKind::TaskGroup,
            RawToken::Region => TokenKind::Region,
            RawToken::CancelShield => TokenKind::CancelShield,
            RawToken::True => TokenKind::True,
            RawToken::False => TokenKind::False,
            RawToken::FloatLit(s) => {
                let (num_part, suffix) = if let Some(stripped) = s.strip_suffix("f32") {
                    (stripped, Some("f32".to_string()))
                } else if let Some(stripped) = s.strip_suffix("f64") {
                    (stripped, Some("f64".to_string()))
                } else {
                    (s.as_str(), None)
                };
                let clean = num_part.replace('_', "");
                let val = clean.parse::<f64>().map_err(|e| LexError {
                    message: format!("invalid float literal `{s}`: {e}"),
                    span,
                });
                or(val.map(|v| TokenKind::FloatLit(v, suffix)), TokenKind::FloatLit(0.0, None))
            }
            RawToken::IntLit(s) => or(parse_int_lit(&s, span), TokenKind::IntLit(0, None)),
            RawToken::StrLit(s) => {
                let text = unescape_mapped(&s[1..s.len() - 1], |i| range.start + 1 + i, false);
                or(text.map(|(text, _)| TokenKind::StrLit(text)), TokenKind::StrLit(String::new()))
            },
            RawToken::FStrLit(s) => TokenKind::FStrLit(s[2..s.len() - 1].to_string()),
            RawToken::CharLit(s) => or(parse_char_lit(&s, span).map(TokenKind::CharLit), TokenKind::CharLit(' ')),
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
            RawToken::LBrace => {
                blocks.push(depth);
                TokenKind::LBrace
            }
            RawToken::RBrace => {
                depth = blocks.pop().unwrap_or(depth);
                TokenKind::RBrace
            }
        };

        // A line starting with `.` continues the previous line (multiline method chains).
        if kind == TokenKind::Dot && matches!(out.last().map(|t| &t.kind), Some(TokenKind::Nl)) {
            out.pop();
        }

        out.push(Token { kind, span });
    }

    let eof_pos = src.len();
    out.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(eof_pos, eof_pos),
    });
    (out, errors)
}

impl TokenKind {
    /// The word itself, if it cannot be used as a name.
    ///
    /// Those that are an `Ident` are found by the parser: `self` and `Self` name something, `vector`
    /// starts a loop, `Mask` has a method `select`, and the others are kept free for later.
    pub fn reserved_word(&self) -> Option<&'static str> {
        Some(match self {
            TokenKind::Fn => "fn",
            TokenKind::Let => "let",
            TokenKind::Var => "var",
            TokenKind::Type => "type",
            TokenKind::Enum => "enum",
            TokenKind::Trait => "trait",
            TokenKind::Impl => "impl",
            TokenKind::For => "for",
            TokenKind::In => "in",
            TokenKind::While => "while",
            TokenKind::Loop => "loop",
            TokenKind::Break => "break",
            TokenKind::Continue => "continue",
            TokenKind::Return => "return",
            TokenKind::If => "if",
            TokenKind::Else => "else",
            TokenKind::Match => "match",
            TokenKind::Use => "use",
            TokenKind::Pub => "pub",
            TokenKind::Move => "move",
            TokenKind::Inout => "inout",
            TokenKind::Comptime => "comptime",
            TokenKind::Defer => "defer",
            TokenKind::ErrDefer => "errdefer",
            TokenKind::Unsafe => "unsafe",
            TokenKind::Extern => "extern",
            TokenKind::Par => "par",
            TokenKind::TaskGroup => "task_group",
            TokenKind::Region => "region",
            TokenKind::CancelShield => "cancel_shield",
            TokenKind::True => "true",
            TokenKind::False => "false",
            TokenKind::Ident(name) => {
                const NAMES: [&str; 17] = [
                    "self", "Self", "vector", "select", "timeout", "ensures", "async", "await", "as",
                    "const", "static", "where", "yield", "try", "mod", "dyn", "macro",
                ];
                NAMES.into_iter().find(|word| word == name)?
            }
            _ => return None,
        })
    }
}
