// The lexer: the text of one file to `Tokens`, flat lists that own no text. The rules are those of
// `crates/ks_syntax/src/lexer.rs`: the same tokens, spans and errors.
//
// A token is a kind, a start and a value of 4 bytes, with the lists of each apart. The value of a name is its id in
// `Names`, that of a literal the index in the list of its kind, and that of all others their length. So the end
// is not stored: `Tokens.end` finds it from the kind and the value.

use base.errors.Span
use base.names
use base.names.FIRST_ENDING
use base.names.KEYWORD_COUNT
use base.names.Names
use base.names.NO_NAME
use base.names.WIDTH
use base.text

@derive(Copy, Eq, Show)
pub enum TokenKind {
    Nl, Eof,
    Fn, Let, Var, Type, Enum, Trait, Impl, For, In, While, Loop, Break, Continue, Return, If, Else, Match, Use, Pub, Move, Inout,
    Comptime, Defer, ErrDefer, Unsafe, Extern, Par, TaskGroup, Region, CancelShield, True, False,
    FloatLit, IntLit, StrLit, FStrLit, CharLit, Ident,
    Arrow, FatArrow, DotDot, PlusEq, MinusEq, StarEq, SlashEq, PercentEq, AmpEq, PipeEq, CaretEq, ShlEq, ShrEq, Shl, Shr, EqEq,
    BangEq, LtEq, GtEq, AndAnd, OrOr, Plus, Minus, Star, Slash, Percent, Eq, Lt, Gt, Bang, Amp, Pipe, Caret, Dot, Comma, Colon,
    Question, At, LParen, RParen, LBracket, RBracket, LBrace, RBrace,
    // `//`, which is no token. In `File.inner`, what stands in front of the tokens of an f-string.
    Comment,
}

@soa
@derive(Copy)
pub type Token {
    pub kind: TokenKind,
    pub start: u32,
    pub value: u32,
}

@derive(Copy)
pub type IntLit {
    pub value: u128,
    pub suffix: u32, // the id of a name, or `NO_NAME`
    pub end: u32,
}

@derive(Copy)
pub type FloatLit {
    pub value: f64,
    pub suffix: u32,
    pub end: u32,
}

@derive(Copy)
pub type CharLit {
    pub value: char,
    pub end: u32,
}

// The text `from..to` of a string: of the source, or of `Tokens.text` if there were escapes. That of an
// f-string is always as it is in the source.
@derive(Copy)
pub type StrLit {
    pub from: u32,
    pub to: u32,
    pub end: u32,
    pub is_unescaped: bool,
}

pub type LexError {
    pub message: String,
    pub span: Span,
}

// All of one file. The last token is `Eof`.
pub type Tokens {
    pub list: List[Token],
    pub ints: List[IntLit],
    pub floats: List[FloatLit],
    pub chars: List[CharLit],
    pub strs: List[StrLit],
    pub text: String,
    pub errors: List[LexError],
}

impl Tokens {
    // With room for what `n` bytes of source usually give.
    pub fn new(n: usize) -> Tokens {
        Tokens(
            list: List[Token].with_capacity(n / 3 + 16),
            ints: List[IntLit].with_capacity(n / 128 + 4),
            floats: List[FloatLit].new(),
            chars: List[CharLit].new(),
            strs: List[StrLit].with_capacity(n / 256 + 4),
            text: String.new(),
            errors: List[LexError].new(),
        )
    }

    // The end of token `i`.
    pub fn end(self, i: usize, names: Names) -> u32 {
        let t = self.list[checked i]
        let at = t.value.to_usize()
        match t.kind {
            TokenKind.IntLit => self.ints[checked at].end,
            TokenKind.FloatLit => self.floats[checked at].end,
            TokenKind.CharLit => self.chars[checked at].end,
            TokenKind.StrLit => self.strs[checked at].end,
            TokenKind.FStrLit => self.strs[checked at].end,
            TokenKind.Ident => t.start + names.text_len(t.value),
            _ => t.start + t.value,
        }
    }

    // Where tokens `first..=last` are.
    pub fn span(self, first: usize, last: usize, names: Names) -> Span {
        Span(start: self.list[checked first].start, end: self.end(last, names))
    }

    pub fn str_text(self, lit: StrLit, src: Str) -> Str {
        let all = if lit.is_unescaped { self.text.as_str() } else { src }
        all[checked lit.from.to_usize()..lit.to.to_usize()]
    }
}

// The kind of each id of a keyword, and behind them that of all other names.
comptime let KEYWORD_KINDS: Array[TokenKind, 34] = [
    TokenKind.Ident, TokenKind.Fn, TokenKind.Let, TokenKind.Var, TokenKind.Type, TokenKind.Enum, TokenKind.Trait,
    TokenKind.Impl, TokenKind.For, TokenKind.In, TokenKind.While, TokenKind.Loop, TokenKind.If, TokenKind.Else, TokenKind.Match,
    TokenKind.Use, TokenKind.Pub, TokenKind.Move, TokenKind.Inout, TokenKind.Comptime, TokenKind.Defer, TokenKind.ErrDefer,
    TokenKind.Unsafe, TokenKind.Extern, TokenKind.Par, TokenKind.TaskGroup, TokenKind.Region, TokenKind.CancelShield,
    TokenKind.Break, TokenKind.Continue, TokenKind.Return, TokenKind.True, TokenKind.False, TokenKind.Ident,
]

// The id of the name that a kind stands for, or `NO_NAME`.
pub fn keyword(kind: TokenKind) -> u32 {
    for id in 1..33usize {
        if KEYWORD_KINDS[id] == kind { return id.wrapping_to_u32() }
    }
    NO_NAME
}

// What starts with a byte.
@derive(Copy, Eq)
enum Class { Other, Space, Line, Name, Digit, Quote, Single, OpenBlock, CloseBlock, Operator }

fn class_table() -> Array[Class, 256] {
    var t: Array[Class, 256] = Array.filled(Class.Other)
    t[9] = Class.Space
    t[32] = Class.Space
    t[10] = Class.Line
    t[13] = Class.Line
    for b in 48..58usize { t[b] = Class.Digit }
    for b in 65..91usize { t[b] = Class.Name }
    for b in 97..123usize { t[b] = Class.Name }
    t[95] = Class.Name
    t[34] = Class.Quote
    t[39] = Class.Quote
    t[123] = Class.OpenBlock
    t[125] = Class.CloseBlock
    let operators: Array[usize, 13] = [33, 37, 38, 42, 43, 45, 46, 47, 60, 61, 62, 94, 124]
    for i in 0..13usize { t[operators[i] & 127] = Class.Operator }
    // ( ) , : ? @ [ ]
    let singles: Array[usize, 8] = [40, 41, 44, 58, 63, 64, 91, 93]
    for i in 0..8usize { t[singles[i] & 127] = Class.Single }
    t
}

// The second byte of an operator of two.
fn second_table() -> Array[u8, 256] {
    var t: Array[u8, 256] = Array.filled(0)
    t[61] = 1 // =
    t[62] = 2 // >
    t[38] = 3 // &
    t[124] = 4 // |
    t[46] = 5 // .
    t[60] = 6 // <
    t[47] = 7 // /
    t
}

// The operator of a first byte and the number of the second one, or that of the first byte alone.
fn operator_table() -> Array[TokenKind, 1024] {
    var t: Array[TokenKind, 1024] = Array.filled(TokenKind.Eof)
    let single: Array[(usize, TokenKind), 21] = [
        (33, TokenKind.Bang), (37, TokenKind.Percent), (38, TokenKind.Amp), (42, TokenKind.Star), (43, TokenKind.Plus),
        (44, TokenKind.Comma), (45, TokenKind.Minus), (46, TokenKind.Dot), (47, TokenKind.Slash), (58, TokenKind.Colon),
        (60, TokenKind.Lt), (61, TokenKind.Eq), (62, TokenKind.Gt), (63, TokenKind.Question), (64, TokenKind.At),
        (94, TokenKind.Caret), (124, TokenKind.Pipe),
        (40, TokenKind.LParen), (41, TokenKind.RParen), (91, TokenKind.LBracket), (93, TokenKind.RBracket),
    ]
    for i in 0..21usize {
        let (b, kind) = single[i]
        for second in 0..8usize { t[(b * 8 + second) & 1023] = kind }
    }
    let double: Array[(usize, usize, TokenKind), 20] = [
        (33, 1, TokenKind.BangEq), (37, 1, TokenKind.PercentEq), (38, 1, TokenKind.AmpEq), (38, 3, TokenKind.AndAnd),
        (42, 1, TokenKind.StarEq), (43, 1, TokenKind.PlusEq), (45, 1, TokenKind.MinusEq), (45, 2, TokenKind.Arrow),
        (46, 5, TokenKind.DotDot), (47, 1, TokenKind.SlashEq), (47, 7, TokenKind.Comment), (60, 1, TokenKind.LtEq),
        (60, 6, TokenKind.Shl), (61, 1, TokenKind.EqEq), (61, 2, TokenKind.FatArrow), (62, 1, TokenKind.GtEq),
        (62, 2, TokenKind.Shr), (94, 1, TokenKind.CaretEq), (124, 1, TokenKind.PipeEq), (124, 4, TokenKind.OrOr),
    ]
    for i in 0..20usize {
        let (b, second, kind) = double[i]
        t[(b * 8 + second) & 1023] = kind
    }
    t
}

comptime let CLASSES: Array[Class, 256] = class_table()
comptime let SECONDS: Array[u8, 256] = second_table()
comptime let OPERATORS: Array[TokenKind, 1024] = operator_table()

fn is_digit(b: u8) -> bool { b >= 48u8 && b <= 57u8 }
pub fn is_lower(b: u8) -> bool { b >= 97u8 && b <= 122u8 }
fn is_digit_or_line(b: u8) -> bool { is_digit(b) || b == 95u8 }
fn is_hex_or_line(b: u8) -> bool { is_digit_or_line(b) || (b >= 97u8 && b <= 102u8) || (b >= 65u8 && b <= 70u8) }
fn is_binary_or_line(b: u8) -> bool { b == 48u8 || b == 49u8 || b == 95u8 }

// The byte at `at`, or 0 behind the end, which starts no token.
fn byte_at(bytes: Slice[u8], at: usize) -> u8 {
    if at < bytes.len() { bytes[at] } else { 0u8 }
}

fn skip_while(bytes: Slice[u8], from: usize, is_part: fn(u8) -> bool) -> usize {
    var at = from
    while at < bytes.len() && is_part(bytes[at]) { at += 1 }
    at
}

// The first byte from `from` on that is `a` or `b`, or the end.
fn find_either(bytes: Slice[u8], from: usize, a: u8, b: u8) -> usize {
    let (all_a, all_b) = (Simd[u8, WIDTH].splat(a), Simd[u8, WIDTH].splat(b))
    var at = from
    while at < bytes.len() {
        let v = names.load(bytes, at)
        let found = ((v == all_a) | (v == all_b)).to_bitmask()
        if found != 0 {
            return at + found.trailing_zeros().to_usize()
        }
        at += WIDTH
    }
    bytes.len()
}

fn skip_spaces(bytes: Slice[u8], from: usize) -> usize {
    var at = from
    loop {
        let others = (names.load(bytes, at) != Simd[u8, WIDTH].splat(32u8)).to_bitmask()
        if others != 0 {
            return at + others.trailing_zeros().to_usize()
        }
        at += WIDTH
    }
}

// The `quote` that ends the text from `from` on, or where the text cannot go on, whether there is a quote, and
// whether there was a `\`.
fn scan_quoted(bytes: Slice[u8], from: usize, quote: u8) -> (usize, bool, bool) {
    var at = from
    var has_escape = false
    loop {
        at = find_either(bytes, at, quote, 92u8)
        if at >= bytes.len() {
            return (bytes.len(), false, has_escape)
        }
        if byte_at(bytes, at) == quote {
            return (at, true, has_escape)
        }
        // A `\` before the end of a line or of the file is no escape.
        if at + 1 >= bytes.len() || byte_at(bytes, at + 1) == 10u8 {
            return (at, false, has_escape)
        }
        has_escape = true
        at += 2
    }
}

// Behind a type suffix such as `usize`, if there is one at `at`.
fn skip_suffix(bytes: Slice[u8], at: usize) -> usize {
    if is_lower(byte_at(bytes, at)) { skip_while(bytes, at, fn(b) => is_lower(b) || is_digit(b)) } else { at }
}

// Behind the exponent `e-10` at `at`, or `at` if there is none.
fn skip_exponent(bytes: Slice[u8], at: usize) -> usize {
    if byte_at(bytes, at) | 32u8 != 101u8 {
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
        let digits = match byte_at(bytes, start + 1) {
            120u8 => skip_while(bytes, start + 2, is_hex_or_line),
            98u8 => skip_while(bytes, start + 2, is_binary_or_line),
            _ => start + 2,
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

// What `\c` stands for, in every kind of literal.
pub fn escape(c: char) -> Option[char] {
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

pub fn char_len(c: char) -> usize {
    let n = c.to_u32()
    if n < 0x80u32 { 1 } else if n < 0x800u32 { 2 } else if n < 0x10000u32 { 3 } else { 4 }
}

fn span(start: usize, end: usize) -> Span {
    Span(start: start.wrapping_to_u32(), end: end.wrapping_to_u32())
}

pub fn unknown_escape(c: char, span: Span) -> LexError {
    let message = f"unknown escape `\\{text.escape_debug(c)}`: there are `\\n`, `\\t`, `\\r`, `\\0`, `\\\\`, `\\'` and `\\\"`".to_string()
    LexError(message: message, span: span)
}

fn char_value(inner: Str, span: Span) -> Result[char, LexError] {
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

impl Tokens {
    fn add(inout self, kind: TokenKind, start: usize, value: usize) {
        self.list.push(Token(kind: kind, start: start.wrapping_to_u32(), value: value.wrapping_to_u32()))
    }

    fn ends_with(self, kind: TokenKind) -> bool {
        let n = self.list.len()
        n > 0 && self.list[n - 1].kind == kind
    }

    fn add_int(inout self, value: u128, suffix: u32, start: usize, end: usize) {
        self.add(TokenKind.IntLit, start, self.ints.len())
        self.ints.push(IntLit(value: value, suffix: suffix, end: end.wrapping_to_u32()))
    }

    // Any integer; `start..end` is what `scan_number` found.
    fn read_int(inout self, src: Str, start: usize, end: usize, inout names: Names) {
        let raw = src[checked start..end]
        let bytes = raw.as_bytes()
        let is_hex = raw.starts_with("0x")
        let is_binary = raw.starts_with("0b")
        let base = if is_hex { 16u128 } else if is_binary { 2u128 } else { 10u128 }
        var at = if is_hex || is_binary { 2usize } else { 0usize }
        var value = 0u128
        var has_digits = false
        while at < bytes.len() {
            let b = bytes[at]
            if b != 95u8 {
                let digit = if is_digit(b) { b - 48u8 } else if is_hex && is_hex_or_line(b) { (b | 32u8) - 87u8 } else { 255u8 }
                if digit.to_u128() >= base { break }
                has_digits = true
                if value > (!0u128 - digit.to_u128()) / checked base {
                    self.wrong_int(raw, "number too large to fit in target type", start, end)
                    return
                }
                value = value * base + digit.to_u128()
            }
            at += 1
        }
        if !has_digits {
            self.wrong_int(raw, "cannot parse integer from empty string", start, end)
            return
        }
        let suffix = if at < bytes.len() { names.intern(bytes, at).0 } else { NO_NAME }
        self.add_int(value, suffix, start, end)
    }

    fn wrong_int(inout self, raw: Str, why: Str, start: usize, end: usize) {
        self.errors.push(LexError(message: f"invalid integer literal `{raw}`: {why}".to_string(), span: span(start, end)))
        self.add_int(0, NO_NAME, start, end)
    }

    // The number at `start`, if it is not only digits and a suffix. Gives its end.
    @cold
    fn read_number(inout self, src: Str, start: usize, inout names: Names) -> usize {
        let (end, is_float) = scan_number(src.as_bytes(), start)
        if !is_float {
            self.read_int(src, start, end, &names)
            return end
        }
        let raw = src[checked start..end]
        // `t.1.0` is two tuple fields, not the float `1.0`.
        if self.ends_with(TokenKind.Dot) && raw.bytes().all(fn(b) => is_digit(b) || b == 46u8) {
            let dot = start + raw.find(".").unwrap()
            self.read_int(src, start, dot, &names)
            self.add(TokenKind.Dot, dot, 1)
            self.read_int(src, dot + 1, end, &names)
            return end
        }
        let has_suffix = raw.ends_with("f32") || raw.ends_with("f64")
        let number = if has_suffix { raw[checked ..raw.byte_len() - 3] } else { raw }
        // Only what is a number comes here.
        let value = if number.contains("_") {
            number.replaced("_", "").try_parse_f64().unwrap()
        } else {
            number.try_parse_f64().unwrap()
        }
        let suffix = if has_suffix { names.intern(raw.as_bytes(), number.byte_len()).0 } else { NO_NAME }
        self.add(TokenKind.FloatLit, start, self.floats.len())
        self.floats.push(FloatLit(value: value, suffix: suffix, end: end.wrapping_to_u32()))
        end
    }

    // Adds what `src[from..to]` stands for to `text`, or an error and nothing.
    @cold
    fn unescape(inout self, src: Str, from: usize, to: usize) -> (usize, usize) {
        let start = self.text.byte_len()
        var at = from
        while at < to {
            let next = find_either(src.as_bytes()[checked ..to], at, 92u8, 92u8)
            self.text.push_str(src[checked at..next])
            if next >= to { break }
            // `scan_quoted` took only a `\` with a character behind it.
            let c = src[checked next + 1..to].chars().next().unwrap()
            at = next + 1 + char_len(c)
            match escape(c) {
                Some(e) => self.text.push(e),
                None => {
                    self.errors.push(unknown_escape(c, span(next, at)))
                    self.text.truncate(start)
                    break
                }
            }
        }
        (start, self.text.byte_len())
    }

    // The literal between quotes at `start`, whose text is from `open` on. Gives its end.
    fn read_quoted(inout self, src: Str, start: usize, open: usize, quote: u8) -> usize {
        let (to, is_closed, has_escape) = scan_quoted(src.as_bytes(), open, quote)
        if !is_closed || (quote == 39u8 && to == open) {
            self.unexpected(src, start, to)
            return to
        }
        let end = to + 1
        if quote == 39u8 {
            let value = match char_value(src[checked open..to], span(start, end)) {
                Ok(c) => c,
                Err(e) => {
                    self.errors.push(move e)
                    ' '
                }
            }
            self.add(TokenKind.CharLit, start, self.chars.len())
            self.chars.push(CharLit(value: value, end: end.wrapping_to_u32()))
            return end
        }
        let is_raw = open == start + 2
        let is_unescaped = has_escape && !is_raw
        let (first, last) = if is_unescaped { self.unescape(src, open, to) } else { (open, to) }
        self.add(if is_raw { TokenKind.FStrLit } else { TokenKind.StrLit }, start, self.strs.len())
        self.strs.push(StrLit(
            from: first.wrapping_to_u32(), to: last.wrapping_to_u32(), end: end.wrapping_to_u32(), is_unescaped: is_unescaped,
        ))
        end
    }

    @cold
    fn unexpected(inout self, src: Str, start: usize, end: usize) {
        self.errors.push(LexError(message: f"unexpected token `{src[checked start..end]}`".to_string(), span: span(start, end)))
    }
}

// Lexes a file, with the newline rule of SPEC §2, and goes on after an error: a wrong literal has some other
// value in the tokens, a `;` ends the statement, and anything else is left out.
pub fn lex(src: Str, inout names: Names) -> Tokens {
    var out = Tokens.new(src.byte_len())
    lex_into(src, &out, &names)
    out
}

// Puts the tokens of `src`, with an `Eof`, behind those in `out`. Their places count from the start of `src`.
pub fn lex_into(src: Str, inout out: Tokens, inout names: Names) {
    let bytes = src.as_bytes()
    let n = bytes.len()
    // The highest bit of a number of a token has a meaning in the tree.
    assert(n < 0x8000_0000)
    var depth = 0usize // of `()` and `[]` in the innermost `{}`
    // The depth in front of each open `{`. It holds again behind the `}`, so a missing `)` ends with the block it is in.
    var blocks = List[usize].new()
    var can_end = false // the last token can end a statement
    var at = 0usize

    while at < n {
        // Branches, here and for the length of an operator, let the CPU guess where the next token starts.
        var b = bytes[at]
        if b == 32u8 {
            at += 1
            b = byte_at(bytes, at)
        }
        let start = at
        match CLASSES[b.to_usize()] {
            Class.Name => {
                let (id, end) = names.intern(bytes, start)
                at = end
                if byte_at(bytes, end) == 34u8 && b == 102u8 && end == start + 1 {
                    let count = out.list.len()
                    at = out.read_quoted(src, start, start + 2, 34u8)
                    can_end = can_end || out.list.len() > count
                    continue
                }
                let is_keyword = id <= KEYWORD_COUNT
                let which = if is_keyword { id.to_usize() } else { 33usize }
                out.add(KEYWORD_KINDS[which], start, if is_keyword { end - start } else { id.to_usize() })
                can_end = id >= FIRST_ENDING
            }
            Class.Operator => {
                let second = SECONDS[byte_at(bytes, at + 1).to_usize()].to_usize()
                var kind = OPERATORS[(b.to_usize() * 8 + second) & 1023]
                if second == 0 || kind == OPERATORS[(b.to_usize() * 8) & 1023] {
                    // A line starting with `.` continues the previous line (multiline method chains).
                    if b == 46u8 && out.ends_with(TokenKind.Nl) { let _ = out.list.pop() }
                    out.add(kind, start, 1)
                    at = start + 1
                    can_end = false
                    continue
                }
                var len = 2usize
                match kind {
                    TokenKind.Comment => {
                        at = find_either(bytes, at + 2, 10u8, 10u8)
                        continue
                    }
                    TokenKind.Shl => if byte_at(bytes, at + 2) == 61u8 {
                        kind = TokenKind.ShlEq
                        len = 3
                    }
                    TokenKind.Shr => if byte_at(bytes, at + 2) == 61u8 {
                        kind = TokenKind.ShrEq
                        len = 3
                    }
                    _ => {}
                }
                out.add(kind, start, len)
                at = start + len
                can_end = false
            }
            Class.Line => {
                if b == 13u8 && byte_at(bytes, at + 1) != 10u8 {
                    at += 1
                    out.unexpected(src, start, at)
                    continue
                }
                at += if b == 10u8 { 1 } else { 2 }
                if depth == 0 && can_end {
                    out.add(TokenKind.Nl, start, at - start)
                    can_end = false
                }
                at = skip_spaces(bytes, at)
            }
            // What never starts a longer token, all without a branch: the CPU cannot guess which one comes next.
            Class.Single => {
                let is_open = (b == 40u8) | (b == 91u8)
                let is_close = (b == 41u8) | (b == 93u8)
                depth = depth + (if is_open { 1 } else { 0 }) - (if is_close & (depth > 0) { 1 } else { 0 })
                out.add(OPERATORS[(b.to_usize() * 8) & 1023], start, 1)
                at += 1
                can_end = is_close | (b == 63u8)
            }
            Class.Digit => {
                var value = (b - 48u8).to_u64()
                at = start + 1
                while at < n && is_digit(bytes[at]) {
                    // With too many digits it is not used.
                    value = value.wrapping_mul(10).wrapping_add((bytes[at] - 48u8).to_u64())
                    at += 1
                }
                can_end = true
                let next = byte_at(bytes, at)
                let goes_on = next == 95u8 || next | 32u8 == 101u8 || next == 120u8 || next == 98u8 ||
                    (next == 46u8 && is_digit(byte_at(bytes, at + 1))) || at - start > 19
                if goes_on {
                    at = out.read_number(src, start, &names)
                    continue
                }
                let digits = at
                var suffix = NO_NAME
                if is_lower(next) {
                    at = skip_suffix(bytes, at)
                    let behind = byte_at(bytes, at)
                    let is_whole = CLASSES[behind.to_usize()] != Class.Name
                    suffix = names.intern(if is_whole { bytes } else { bytes[checked ..at] }, digits).0
                }
                out.add_int(value.to_u128(), suffix, start, at)
            }
            Class.OpenBlock => {
                blocks.push(depth)
                depth = 0
                out.add(TokenKind.LBrace, start, 1)
                at += 1
                can_end = false
            }
            Class.CloseBlock => {
                depth = blocks.pop().unwrap_or(depth)
                out.add(TokenKind.RBrace, start, 1)
                at += 1
                can_end = true
            }
            Class.Quote => {
                let count = out.list.len()
                at = out.read_quoted(src, start, start + 1, b)
                // An error leaves the last token as it is.
                can_end = can_end || out.list.len() > count
            }
            Class.Space => { at += 1 }
            Class.Other => {
                if at >= n { break }
                at += 1
                while byte_at(bytes, at) & 0xC0u8 == 0x80u8 { at += 1 }
                out.unexpected(src, start, at)
                if b == 59u8 && depth == 0 && can_end {
                    out.add(TokenKind.Nl, start, 1)
                    can_end = false
                }
            }
        }
    }
    out.add(TokenKind.Eof, n, 0)
}
