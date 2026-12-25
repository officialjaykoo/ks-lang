// The lexer: `crates/ks_syntax/src/lexer.rs`, by hand and not from regular expressions.

use text

@derive(Copy)
pub type Span { pub start: usize, pub end: usize }

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span(start: start, end: end)
    }

    pub fn merge(self, other: Span) -> Span {
        Span(
            start: if other.start < self.start { other.start } else { self.start },
            end: if other.end > self.end { other.end } else { self.end },
        )
    }
}

impl Debug for Span {
    fn debug(self, inout buf: String) {
        buf.write_format(f"Span {{ start: {self.start}, end: {self.end} }}")
    }
}

// The type behind a number, as in `10usize`. A type of its own, as std has no `copy` and no `==` for an
// `Option[String]`.
@derive(Show)
pub type Suffix { pub name: Option[String] }

impl Suffix {
    pub fn none() -> Suffix {
        Suffix(name: None)
    }
}

impl Copyable for Suffix {
    fn copy(self) -> Suffix {
        match self.name {
            Some(name) => Suffix(name: Some(name.copy())),
            None => Suffix(name: None),
        }
    }
}

impl Eq for Suffix {
    fn eq(self, rhs: Suffix) -> bool {
        match self.name {
            Some(a) => match rhs.name {
                Some(b) => a == b,
                None => false,
            }
            None => rhs.name.is_none(),
        }
    }
}

@derive(Copyable, Debug)
pub type Token {
    pub kind: TokenKind,
    pub span: Span,
}

@derive(Copyable, Eq, Show)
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
    FloatLit(f64, Suffix),
    IntLit(u128, Suffix),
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

// The word itself, if it is a name to the lexer but cannot be declared.
fn reserved_name(name: Str) -> Option[Str] {
    Some(if name == "self" {
        "self"
    } else if name == "Self" {
        "Self"
    } else if name == "vector" {
        "vector"
    } else if name == "select" {
        "select"
    } else if name == "timeout" {
        "timeout"
    } else if name == "ensures" {
        "ensures"
    } else if name == "async" {
        "async"
    } else if name == "await" {
        "await"
    } else if name == "as" {
        "as"
    } else if name == "const" {
        "const"
    } else if name == "static" {
        "static"
    } else if name == "where" {
        "where"
    } else if name == "yield" {
        "yield"
    } else if name == "try" {
        "try"
    } else if name == "mod" {
        "mod"
    } else if name == "dyn" {
        "dyn"
    } else if name == "macro" {
        "macro"
    } else {
        return None
    })
}

impl TokenKind {
    fn can_end_stmt(self) -> bool {
        match self {
            TokenKind.Ident(_) => true,
            TokenKind.IntLit(_, _) => true,
            TokenKind.FloatLit(_, _) => true,
            TokenKind.StrLit(_) => true,
            TokenKind.FStrLit(_) => true,
            TokenKind.CharLit(_) => true,
            TokenKind.True => true,
            TokenKind.False => true,
            TokenKind.RParen => true,
            TokenKind.RBracket => true,
            TokenKind.RBrace => true,
            TokenKind.Question => true,
            TokenKind.Return => true,
            TokenKind.Break => true,
            TokenKind.Continue => true,
            _ => false,
        }
    }

    pub fn is_ident(self) -> bool {
        match self {
            TokenKind.Ident(_) => true,
            _ => false,
        }
    }

    // Whether this is the name `word`.
    pub fn is_word(self, word: Str) -> bool {
        match self {
            TokenKind.Ident(name) => name.as_str() == word,
            _ => false,
        }
    }

    // The word itself, if it cannot be used as a name.
    //
    // Those that are an `Ident` are found by the parser: `self` and `Self` name something, `vector`
    // starts a loop, `Mask` has a method `select`, and the others are kept free for later.
    pub fn reserved_word(self) -> Option[Str] {
        Some(match self {
            TokenKind.Fn => "fn",
            TokenKind.Let => "let",
            TokenKind.Var => "var",
            TokenKind.Type => "type",
            TokenKind.Enum => "enum",
            TokenKind.Trait => "trait",
            TokenKind.Impl => "impl",
            TokenKind.For => "for",
            TokenKind.In => "in",
            TokenKind.While => "while",
            TokenKind.Loop => "loop",
            TokenKind.Break => "break",
            TokenKind.Continue => "continue",
            TokenKind.Return => "return",
            TokenKind.If => "if",
            TokenKind.Else => "else",
            TokenKind.Match => "match",
            TokenKind.Use => "use",
            TokenKind.Pub => "pub",
            TokenKind.Move => "move",
            TokenKind.Inout => "inout",
            TokenKind.Comptime => "comptime",
            TokenKind.Defer => "defer",
            TokenKind.ErrDefer => "errdefer",
            TokenKind.Unsafe => "unsafe",
            TokenKind.Extern => "extern",
            TokenKind.Par => "par",
            TokenKind.TaskGroup => "task_group",
            TokenKind.Region => "region",
            TokenKind.CancelShield => "cancel_shield",
            TokenKind.True => "true",
            TokenKind.False => "false",
            TokenKind.Ident(name) => return reserved_name(name.as_str()),
            _ => return None
        })
    }
}

pub type LexError {
    pub message: String,
    pub span: Span,
}

// What `\c` stands for, in every kind of literal.
fn escape(c: char) -> Option[char] {
    match c {
        'n' => Some('\n'),
        't' => Some('\t'),
        'r' => Some('\r'),
        '0' => Some('\0'),
        '\\' => Some(c),
        '\'' => Some(c),
        '"' => Some(c),
        _ => None,
    }
}

fn unknown_escape(c: char, span: Span) -> LexError {
    let message = f"unknown escape `\\{text.escape_debug(c)}`: there are `\\n`, `\\t`, `\\r`, `\\0`, `\\\\`, `\\'` and `\\\"`".to_string()
    LexError(message: message, span: span)
}

fn parse_char_lit(inner: Str, span: Span) -> Result[char, LexError] {
    var chars = inner.chars()
    let ch = match chars.next() {
        Some('\\') => match chars.next() {
            Some(c) => match escape(c) {
                Some(e) => e,
                None => return Err(unknown_escape(c, span))
            }
            None => return Err(LexError(message: "unterminated escape in char literal".to_string(), span: span))
        }
        Some(c) => c,
        None => return Err(LexError(message: "empty char literal".to_string(), span: span))
    }
    if chars.next().is_some() {
        return Err(LexError(message: "char literal may only contain a single Unicode scalar".to_string(), span: span))
    }
    Ok(ch)
}

pub fn len_utf8(c: char) -> usize {
    let n = c.to_u32()
    if n < 0x80u32 { 1 } else if n < 0x800u32 { 2 } else if n < 0x10000u32 { 3 } else { 4 }
}

// The text `inner` stands for, and for each byte of it (and its end) the offset in `inner`, which
// starts at `start` in the source. A `\'` stays as it is with `keep_quotes`.
pub fn unescape_mapped(inner: Str, start: usize, keep_quotes: bool) -> Result[(String, List[usize]), LexError] {
    var out = String.with_capacity(inner.byte_len())
    var at = List[usize].with_capacity(inner.byte_len() + 1)
    var chars = inner.chars()
    var i = 0usize
    var ahead = chars.next()
    loop {
        let c = match ahead {
            Some(c) => c,
            None => break
        }
        ahead = chars.next()
        let from = i
        i += len_utf8(c)
        var meant = c
        if c == '\\' {
            match ahead {
                Some(next) => {
                    if !(keep_quotes && next == '\'') {
                        ahead = chars.next()
                        i += len_utf8(next)
                        match escape(next) {
                            Some(e) => { meant = e }
                            None => return Err(unknown_escape(next, Span.new(start + from, start + i)))
                        }
                    }
                }
                None => {}
            }
        }
        out.push(meant)
        while at.len() < out.byte_len() { at.push(from) }
    }
    at.push(inner.byte_len())
    Ok((out, at))
}

fn is_digit(b: u8) -> bool { b >= 48u8 && b <= 57u8 }
fn is_lower(b: u8) -> bool { b >= 97u8 && b <= 122u8 }
fn is_digit_or_line(b: u8) -> bool { is_digit(b) || b == 95u8 }
fn is_hex_or_line(b: u8) -> bool { is_digit_or_line(b) || (b >= 97u8 && b <= 102u8) || (b >= 65u8 && b <= 70u8) }
fn is_name_start(b: u8) -> bool { is_lower(b) || (b >= 65u8 && b <= 90u8) || b == 95u8 }
fn is_name(b: u8) -> bool { is_name_start(b) || is_digit(b) }

// The byte at `at`, or 0 behind the end, which starts no token.
pub fn byte_at(bytes: Slice[u8], at: usize) -> u8 {
    if at < bytes.len() { bytes[at] } else { 0u8 }
}

fn skip_while(bytes: Slice[u8], from: usize, is_part: fn(u8) -> bool) -> usize {
    var at = from
    while at < bytes.len() && is_part(bytes[at]) { at += 1 }
    at
}

// Behind a type suffix such as `usize`, if there is one at `at`.
fn skip_suffix(bytes: Slice[u8], at: usize) -> usize {
    if is_lower(byte_at(bytes, at)) { skip_while(bytes, at, fn(b) => is_lower(b) || is_digit(b)) } else { at }
}

// Behind the exponent `e-10` at `at`, or `at` if there is none.
fn skip_exponent(bytes: Slice[u8], at: usize) -> usize {
    let e = byte_at(bytes, at)
    if e != 101u8 && e != 69u8 {
        return at
    }
    let sign = byte_at(bytes, at + 1)
    let digits = if sign == 43u8 || sign == 45u8 { at + 2 } else { at + 1 }
    if is_digit(byte_at(bytes, digits)) { skip_while(bytes, digits, is_digit_or_line) } else { at }
}

// Where the number at `start` ends, and whether it is a float. The longest one that fits: `1e5` is a float,
// `1e5x` an integer with a suffix.
fn scan_number(bytes: Slice[u8], start: usize) -> (usize, bool) {
    let whole = skip_while(bytes, start, is_digit_or_line)
    var int_end = skip_suffix(bytes, whole)
    if byte_at(bytes, start) == 48u8 {
        let base = byte_at(bytes, start + 1)
        let digits = if base == 120u8 {
            skip_while(bytes, start + 2, is_hex_or_line)
        } else if base == 98u8 {
            skip_while(bytes, start + 2, fn(b) => b == 48u8 || b == 49u8 || b == 95u8)
        } else {
            start + 2
        }
        if digits > start + 2 {
            let end = skip_suffix(bytes, digits)
            if end > int_end { int_end = end }
        }
    }
    let point = if byte_at(bytes, whole) == 46u8 && is_digit(byte_at(bytes, whole + 1)) {
        skip_while(bytes, whole + 1, is_digit_or_line)
    } else {
        whole
    }
    var float_end = skip_exponent(bytes, point)
    if float_end == whole {
        return (int_end, false)
    }
    let name = if byte_at(bytes, float_end) == 95u8 { float_end + 1 } else { float_end }
    if byte_at(bytes, name) == 102u8 {
        let (a, b) = (byte_at(bytes, name + 1), byte_at(bytes, name + 2))
        if (a == 51u8 && b == 50u8) || (a == 54u8 && b == 52u8) { float_end = name + 3 }
    }
    if float_end >= int_end { (float_end, true) } else { (int_end, false) }
}

fn parse_int_lit(raw: Str, span: Span) -> Result[TokenKind, LexError] {
    // Split numeric prefix from optional type suffix (e.g. `10usize`, `42i64`).
    let bytes = raw.as_bytes()
    let is_hex = raw.starts_with("0x")
    let is_binary = raw.starts_with("0b")
    let base = if is_hex { 16u128 } else if is_binary { 2u128 } else { 10u128 }
    var at = if is_hex || is_binary { 2usize } else { 0usize }
    var value = 0u128
    var has_digits = false
    let most = !0u128
    while at < bytes.len() {
        let b = bytes[at]
        at += 1
        if b == 95u8 { continue }
        let digit = if is_digit(b) {
            b - 48u8
        } else if is_hex && is_hex_or_line(b) {
            (b | 32u8) - 87u8
        } else {
            255u8
        }
        if digit.to_u128() >= base {
            at -= 1
            break
        }
        has_digits = true
        if value > (most - digit.to_u128()) / checked base {
            return Err(LexError(message: f"invalid integer literal `{raw}`: number too large to fit in target type".to_string(), span: span))
        }
        value = value * base + digit.to_u128()
    }
    if !has_digits {
        return Err(LexError(message: f"invalid integer literal `{raw}`: cannot parse integer from empty string".to_string(), span: span))
    }
    let suffix = if at < raw.byte_len() { Suffix(name: Some(raw[checked at..].to_string())) } else { Suffix.none() }
    Ok(TokenKind.IntLit(value, suffix))
}

fn parse_float_lit(raw: Str) -> TokenKind {
    let is_f32 = raw.ends_with("f32")
    let has_suffix = is_f32 || raw.ends_with("f64")
    let number = if has_suffix { raw[checked ..raw.byte_len() - 3] } else { raw }
    // The lexer took only what is a number.
    let value = if number.contains("_") {
        number.replaced("_", "").try_parse_f64().unwrap()
    } else {
        number.try_parse_f64().unwrap()
    }
    let suffix = if has_suffix { Suffix(name: Some((if is_f32 { "f32" } else { "f64" }).to_string())) } else { Suffix.none() }
    TokenKind.FloatLit(value, suffix)
}

fn keyword(word: Str) -> Option[TokenKind] {
    // Asks for the first byte first: most names are no keywords.
    match byte_at(word.as_bytes(), 0) {
        98u8 => if word == "break" { return Some(TokenKind.Break) }
        99u8 => {
            if word == "continue" { return Some(TokenKind.Continue) }
            if word == "comptime" { return Some(TokenKind.Comptime) }
            if word == "cancel_shield" { return Some(TokenKind.CancelShield) }
        }
        100u8 => if word == "defer" { return Some(TokenKind.Defer) }
        101u8 => {
            if word == "else" { return Some(TokenKind.Else) }
            if word == "enum" { return Some(TokenKind.Enum) }
            if word == "extern" { return Some(TokenKind.Extern) }
            if word == "errdefer" { return Some(TokenKind.ErrDefer) }
        }
        102u8 => {
            if word == "fn" { return Some(TokenKind.Fn) }
            if word == "for" { return Some(TokenKind.For) }
            if word == "false" { return Some(TokenKind.False) }
        }
        105u8 => {
            if word == "if" { return Some(TokenKind.If) }
            if word == "in" { return Some(TokenKind.In) }
            if word == "impl" { return Some(TokenKind.Impl) }
            if word == "inout" { return Some(TokenKind.Inout) }
        }
        108u8 => {
            if word == "let" { return Some(TokenKind.Let) }
            if word == "loop" { return Some(TokenKind.Loop) }
        }
        109u8 => {
            if word == "match" { return Some(TokenKind.Match) }
            if word == "move" { return Some(TokenKind.Move) }
        }
        112u8 => {
            if word == "pub" { return Some(TokenKind.Pub) }
            if word == "par" { return Some(TokenKind.Par) }
        }
        114u8 => {
            if word == "return" { return Some(TokenKind.Return) }
            if word == "region" { return Some(TokenKind.Region) }
        }
        116u8 => {
            if word == "type" { return Some(TokenKind.Type) }
            if word == "true" { return Some(TokenKind.True) }
            if word == "trait" { return Some(TokenKind.Trait) }
            if word == "task_group" { return Some(TokenKind.TaskGroup) }
        }
        117u8 => {
            if word == "use" { return Some(TokenKind.Use) }
            if word == "unsafe" { return Some(TokenKind.Unsafe) }
        }
        118u8 => if word == "var" { return Some(TokenKind.Var) }
        119u8 => if word == "while" { return Some(TokenKind.While) }
        _ => {}
    }
    None
}

// The operator or bracket at `at`, and its length.
fn operator(bytes: Slice[u8], at: usize) -> Option[(TokenKind, usize)] {
    let next = byte_at(bytes, at + 1)
    let has_eq = next == 61u8
    Some(match byte_at(bytes, at) {
        33u8 => if has_eq { (TokenKind.BangEq, 2) } else { (TokenKind.Bang, 1) }
        37u8 => if has_eq { (TokenKind.PercentEq, 2) } else { (TokenKind.Percent, 1) }
        38u8 => if has_eq { (TokenKind.AmpEq, 2) } else if next == 38u8 { (TokenKind.AndAnd, 2) } else { (TokenKind.Amp, 1) }
        40u8 => (TokenKind.LParen, 1),
        41u8 => (TokenKind.RParen, 1),
        42u8 => if has_eq { (TokenKind.StarEq, 2) } else { (TokenKind.Star, 1) }
        43u8 => if has_eq { (TokenKind.PlusEq, 2) } else { (TokenKind.Plus, 1) }
        44u8 => (TokenKind.Comma, 1),
        45u8 => if has_eq { (TokenKind.MinusEq, 2) } else if next == 62u8 { (TokenKind.Arrow, 2) } else { (TokenKind.Minus, 1) }
        46u8 => if next == 46u8 { (TokenKind.DotDot, 2) } else { (TokenKind.Dot, 1) }
        47u8 => if has_eq { (TokenKind.SlashEq, 2) } else { (TokenKind.Slash, 1) }
        58u8 => (TokenKind.Colon, 1),
        60u8 => {
            if has_eq {
                (TokenKind.LtEq, 2)
            } else if next == 60u8 {
                if byte_at(bytes, at + 2) == 61u8 { (TokenKind.ShlEq, 3) } else { (TokenKind.Shl, 2) }
            } else {
                (TokenKind.Lt, 1)
            }
        }
        61u8 => if has_eq { (TokenKind.EqEq, 2) } else if next == 62u8 { (TokenKind.FatArrow, 2) } else { (TokenKind.Eq, 1) }
        62u8 => {
            if has_eq {
                (TokenKind.GtEq, 2)
            } else if next == 62u8 {
                if byte_at(bytes, at + 2) == 61u8 { (TokenKind.ShrEq, 3) } else { (TokenKind.Shr, 2) }
            } else {
                (TokenKind.Gt, 1)
            }
        }
        63u8 => (TokenKind.Question, 1),
        64u8 => (TokenKind.At, 1),
        91u8 => (TokenKind.LBracket, 1),
        93u8 => (TokenKind.RBracket, 1),
        94u8 => if has_eq { (TokenKind.CaretEq, 2) } else { (TokenKind.Caret, 1) }
        123u8 => (TokenKind.LBrace, 1),
        124u8 => if has_eq { (TokenKind.PipeEq, 2) } else if next == 124u8 { (TokenKind.OrOr, 2) } else { (TokenKind.Pipe, 1) }
        125u8 => (TokenKind.RBrace, 1),
        _ => return None
    })
}

// Behind the character at `at`.
fn next_char(bytes: Slice[u8], at: usize) -> usize {
    var next = at + 1
    while next < bytes.len() && bytes[next] & 0xC0u8 == 0x80u8 { next += 1 }
    next
}

// The `quote` that ends the text from `from` on, or where the text cannot go on, and whether there is a quote.
fn scan_quoted(bytes: Slice[u8], from: usize, quote: u8) -> (usize, bool) {
    var at = from
    while at < bytes.len() {
        let b = bytes[at]
        if b == quote {
            return (at, true)
        }
        if b == 92u8 {
            // A `\` before the end of a line or of the file is no escape.
            if at + 1 >= bytes.len() || byte_at(bytes, at + 1) == 10u8 {
                return (at, false)
            }
            at += 1
        }
        at += 1
    }
    (bytes.len(), false)
}

fn ends_stmt(out: List[Token]) -> bool {
    match out.last() {
        Some(t) => t.kind.can_end_stmt(),
        None => false,
    }
}

fn ends_with(out: List[Token], kind: TokenKind) -> bool {
    match out.last() {
        Some(t) => t.kind == kind,
        None => false,
    }
}

// What was read, or `other` and one more error.
fn kind_or(move r: Result[TokenKind, LexError], move other: TokenKind, inout errors: List[LexError]) -> TokenKind {
    match r {
        Ok(kind) => kind,
        Err(e) => {
            errors.push(move e)
            other
        }
    }
}

// Lexes KS-Lang source into tokens, applying the Go-style newline rule (SPEC §2).
pub fn lex(src: Str) -> Result[List[Token], LexError] {
    let (tokens, errors) = lex_all(src)
    match errors.into_iter().next() {
        Some(e) => Err(e),
        None => Ok(tokens),
    }
}

// Like `lex`, but goes on after an error: a wrong literal has some other value in the tokens, a
// `;` ends the statement, and anything else is left out.
pub fn lex_all(src: Str) -> (List[Token], List[LexError]) {
    let bytes = src.as_bytes()
    var out = List[Token].new()
    var errors = List[LexError].new()
    var depth = 0usize // tracks () and []
    // The depth at each open `{`. A missing `)` ends with the block it is in.
    var blocks = List[usize].new()
    var at = 0usize

    while at < bytes.len() {
        let start = at
        let b = bytes[at]
        if b == 32u8 || b == 9u8 {
            at += 1
            continue
        }
        if b == 10u8 || (b == 13u8 && byte_at(bytes, at + 1) == 10u8) {
            at += if b == 10u8 { 1 } else { 2 }
            if depth == 0 && ends_stmt(out) {
                out.push(Token(kind: TokenKind.Nl, span: Span.new(start, at)))
            }
            continue
        }
        if b == 47u8 && byte_at(bytes, at + 1) == 47u8 {
            at = skip_while(bytes, at, fn(b) => b != 10u8)
            continue
        }

        if is_name_start(b) && !(b == 102u8 && byte_at(bytes, at + 1) == 34u8) {
            at = skip_while(bytes, at + 1, is_name)
            let word = src[checked start..at]
            let kind = match keyword(word) {
                Some(kind) => kind,
                None => TokenKind.Ident(word.to_string()),
            }
            out.push(Token(kind: kind, span: Span.new(start, at)))
            continue
        }

        if is_digit(b) {
            let (end, is_float) = scan_number(bytes, start)
            at = end
            let raw = src[checked start..end]
            let span = Span.new(start, end)
            if !is_float {
                let kind = kind_or(parse_int_lit(raw, span), TokenKind.IntLit(0, Suffix.none()), &errors)
                out.push(Token(kind: kind, span: span))
                continue
            }
            // `t.1.0` is two tuple fields, not the float `1.0`.
            if ends_with(out, TokenKind.Dot) && raw.bytes().all(fn(b) => is_digit(b) || b == 46u8) {
                let dot = start + raw.find(".").unwrap()
                let (left, right) = (Span.new(start, dot), Span.new(dot + 1, end))
                let first = kind_or(parse_int_lit(src[checked start..dot], left), TokenKind.IntLit(0, Suffix.none()), &errors)
                out.push(Token(kind: first, span: left))
                out.push(Token(kind: TokenKind.Dot, span: Span.new(dot, dot + 1)))
                let second = kind_or(parse_int_lit(src[checked dot + 1..end], right), TokenKind.IntLit(0, Suffix.none()), &errors)
                out.push(Token(kind: second, span: right))
                continue
            }
            out.push(Token(kind: parse_float_lit(raw), span: span))
            continue
        }

        if b == 34u8 || b == 39u8 || b == 102u8 {
            // `f` comes here only in front of a `"`.
            let open = if b == 102u8 { start + 2 } else { start + 1 }
            let (end, is_closed) = scan_quoted(bytes, open, if b == 39u8 { 39u8 } else { 34u8 })
            if !is_closed || (b == 39u8 && end == open) {
                at = end
                errors.push(unexpected(src, start, at))
                continue
            }
            at = end + 1
            let span = Span.new(start, at)
            let inner = src[checked open..end]
            let kind = if b == 102u8 {
                TokenKind.FStrLit(inner.to_string())
            } else if b == 34u8 {
                match unescape_mapped(inner, open, false) {
                    Ok((value, _)) => TokenKind.StrLit(value),
                    Err(e) => {
                        errors.push(move e)
                        TokenKind.StrLit(String.new())
                    }
                }
            } else {
                match parse_char_lit(inner, span) {
                    Ok(c) => TokenKind.CharLit(c),
                    Err(e) => {
                        errors.push(move e)
                        TokenKind.CharLit(' ')
                    }
                }
            }
            out.push(Token(kind: kind, span: span))
            continue
        }

        match operator(bytes, at) {
            Some((kind, len)) => {
                at += len
                match kind {
                    TokenKind.LParen => { depth += 1 }
                    TokenKind.LBracket => { depth += 1 }
                    TokenKind.RParen => { depth = if depth > 0 { depth - 1 } else { 0 } }
                    TokenKind.RBracket => { depth = if depth > 0 { depth - 1 } else { 0 } }
                    TokenKind.LBrace => blocks.push(depth),
                    TokenKind.RBrace => { depth = blocks.pop().unwrap_or(depth) }
                    // A line starting with `.` continues the previous line (multiline method chains).
                    TokenKind.Dot => if ends_with(out, TokenKind.Nl) { let _ = out.pop() }
                    _ => {}
                }
                out.push(Token(kind: kind, span: Span.new(start, at)))
            }
            None => {
                at = next_char(bytes, at)
                errors.push(unexpected(src, start, at))
                if b == 59u8 && depth == 0 && ends_stmt(out) {
                    out.push(Token(kind: TokenKind.Nl, span: Span.new(start, at)))
                }
            }
        }
    }

    out.push(Token(kind: TokenKind.Eof, span: Span.new(bytes.len(), bytes.len())))
    (out, errors)
}

fn unexpected(src: Str, start: usize, end: usize) -> LexError {
    LexError(message: f"unexpected token `{src[checked start..end]}`".to_string(), span: Span.new(start, end))
}
