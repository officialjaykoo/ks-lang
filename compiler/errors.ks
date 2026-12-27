// Errors of the parser. While it runs, an error is only its kind and its tokens: many are thrown away again. The text
// and the fixes are made by `report`, for those that are left.

use lexer.Span
use lexer.TokenKind
use lexer.Tokens
use names
use names.Names
use text

@derive(Copy, Eq, Show)
pub enum Code { E0001, E0002, E0027, E0039, E0047, E0050 }

@derive(Copy, Eq)
pub enum ErrorKind {
    // `want` is missing at `first`.
    Token,
    Name,
    Type,
    Pattern,
    // `&T`, with its second token.
    Reference,
    // `let T` or `inout T`.
    PlaceType,
    CAbi,
    Marker,
    DoubleColon,
    // `<..>`, whose last `>` may be the end of a `>>`.
    AngleGenerics,
    NoIntAfterMinus,
    IntTooLarge,
    NegativeTooLarge,
}

@derive(Copy)
pub type ParseError {
    pub kind: ErrorKind,
    pub want: TokenKind,
    pub first: u32,
    pub last: u32,
}

// How safe a fix is to apply without a look at it.
@derive(Copy, Eq, Show)
pub enum Applicability { MachineApplicable, MaybeIncorrect }

pub type TextEdit {
    pub span: Span,
    pub replacement: String,
    pub label: String,
}

pub type Fix {
    pub label: String,
    pub applicability: Applicability,
    pub edits: List[TextEdit],
}

// An error as it is shown.
pub type Report {
    pub code: Code,
    pub message: String,
    pub hint: Option[String],
    pub span: Span,
    pub fixes: List[Fix],
}

impl Report {
    fn plain(move message: String, span: Span) -> Report {
        Report(code: Code.E0002, message: message, hint: None, span: span, fixes: List.new())
    }

    fn hinted(code: Code, message: Str, hint: Str, span: Span) -> Report {
        Report(code: code, message: message.to_string(), hint: Some(hint.to_string()), span: span, fixes: List.new())
    }

    // With one fix that replaces `span`.
    fn replacing(move self, label: Str, replacement: Str) -> Report {
        var edits = List[TextEdit].with_capacity(1)
        edits.push(TextEdit(span: self.span, replacement: replacement.to_string(), label: label.to_string()))
        self.fixed(label, move edits)
    }

    fn fixed(move self, label: Str, move edits: List[TextEdit]) -> Report {
        var fixes = List[Fix].with_capacity(1)
        fixes.push(Fix(label: label.to_string(), applicability: Applicability.MachineApplicable, edits: edits))
        Report(code: self.code, message: self.message, hint: self.hint, span: self.span, fixes: fixes)
    }
}

// The token that must come, as an error names it.
fn symbol(kind: TokenKind) -> Str {
    match kind {
        TokenKind.LParen => "`(`",
        TokenKind.RParen => "`)`",
        TokenKind.LBracket => "`[`",
        TokenKind.RBracket => "`]`",
        TokenKind.LBrace => "`{`",
        TokenKind.RBrace => "`}`",
        TokenKind.Fn => "`fn`",
        _ => "another token",
    }
}

// The word of a token that cannot be used as a name.
fn reserved_word(tokens: Tokens, i: usize, src: Str, all: Names) -> Option[Str] {
    let t = tokens.list[checked i]
    let is_word = match t.kind {
        TokenKind.Ident => names.is_reserved(t.value),
        TokenKind.FStrLit => false,
        // Only keywords start with a letter.
        _ => t.start.to_usize() < src.byte_len() && is_letter(src.as_bytes()[checked t.start.to_usize()]),
    }
    if is_word { Some(src[checked t.start.to_usize()..tokens.end(i, src, all).to_usize()]) } else { None }
}

fn is_letter(b: u8) -> bool { b >= 97u8 && b <= 122u8 }

fn push_suffix(suffix: u32, all: Names, inout buf: String) {
    if suffix == names.NO_NAME { buf.push_str(", None)") } else { buf.write_format(f", Some(\"{all.name(suffix)}\"))") }
}

fn push_text(kind: Str, value: Str, inout buf: String) {
    buf.push_str(kind)
    text.debug_str(value, &buf)
    buf.push(')')
}

// Token `i` as errors show it: `Ident("x")`, `Comma`.
pub fn push_token(tokens: Tokens, i: usize, src: Str, all: Names, inout buf: String) {
    let t = tokens.list[checked i]
    let at = t.value.to_usize()
    match t.kind {
        TokenKind.Ident => buf.write_format(f"Ident(\"{all.name(t.value)}\")"),
        TokenKind.IntLit => {
            let lit = tokens.ints[checked at]
            buf.write_format(f"IntLit({lit.value}")
            push_suffix(lit.suffix, all, &buf)
        }
        TokenKind.FloatLit => {
            let lit = tokens.floats[checked at]
            buf.push_str("FloatLit(")
            text.debug_f64(lit.value, &buf)
            push_suffix(lit.suffix, all, &buf)
        }
        TokenKind.CharLit => {
            buf.push_str("CharLit(")
            text.debug_char(tokens.chars[checked at].value, &buf)
            buf.push(')')
        }
        TokenKind.StrLit => push_text("StrLit(", tokens.str_text(tokens.strs[checked at], src), &buf),
        TokenKind.FStrLit => push_text("FStrLit(", tokens.str_text(tokens.strs[checked at], src), &buf),
        _ => t.kind.show(&buf),
    }
}

pub fn report(e: ParseError, tokens: Tokens, src: Str, all: Names) -> Report {
    let (first, last) = (e.first.to_usize(), e.last.to_usize())
    let span = tokens.span(first, last, src, all)
    var found = String.new()
    push_token(tokens, first, src, all, &found)
    match e.kind {
        ErrorKind.Token => Report.plain(f"expected {symbol(e.want)}, found `{found}`".to_string(), span),
        ErrorKind.Type => Report.plain(f"expected type, found `{found}`".to_string(), span),
        ErrorKind.Pattern => Report.plain(f"expected pattern, found `{found}`".to_string(), span),
        ErrorKind.Name => match reserved_word(tokens, first, src, all) {
            Some(word) => Report.hinted(
                Code.E0002,
                f"expected identifier, found `{word}`".to_string().as_str(),
                f"`{word}` is a reserved word of KS-Lang; use another name".to_string().as_str(),
                span,
            ),
            None => Report.plain(f"expected identifier, found `{found}`".to_string(), span),
        }
        ErrorKind.Reference => reference(tokens, last, span),
        ErrorKind.PlaceType => Report.hinted(
            Code.E0002,
            "`let T` and `inout T` are not types: they are only allowed after `->` of a named function or method, which then returns a place",
            "write the type alone; closures, trait methods, fields and variables cannot hold a place",
            span,
        ),
        ErrorKind.CAbi => Report.hinted(
            Code.E0002,
            f"expected `\"C\"` after `extern` in function pointer type, found `{found}`".to_string().as_str(),
            "write `extern \"C\" fn(A, B) -> R`",
            span,
        ),
        ErrorKind.Marker => {
            let name = all.name(tokens.list[checked first].value)
            Report.plain(f"expected `Sendable` or `Sync`, found `{name}`".to_string(), span)
        }
        ErrorKind.DoubleColon => {
            let r = Report.hinted(Code.E0039, "Rust path separator `::` is written `.` in KS-Lang", "replace `::` with `.`", span)
            r.replacing("replace `::` with `.`", ".")
        }
        ErrorKind.AngleGenerics => angle_generics(tokens, first, Span(start: span.end - 1, end: span.end)),
        ErrorKind.NoIntAfterMinus => Report.plain("expected integer literal after `-` in pattern".to_string(), span),
        ErrorKind.IntTooLarge => too_large("", tokens, last, span),
        ErrorKind.NegativeTooLarge => too_large("-", tokens, last, span),
    }
}

fn too_large(sign: Str, tokens: Tokens, i: usize, span: Span) -> Report {
    let value = tokens.ints[checked tokens.list[checked i].value.to_usize()].value
    Report.plain(f"integer literal `{sign}{value}` is out of range for `i64` pattern".to_string(), span)
}

fn reference(tokens: Tokens, second: usize, span: Span) -> Report {
    let t = tokens.list[checked second]
    if t.kind == TokenKind.Ident && t.value == names.STR {
        let r = Report.hinted(Code.E0039, "Rust `&str` is written `Str` in KS-Lang", "replace `&str` with `Str`", span)
        return r.replacing("replace `&str` with `Str`", "Str")
    }
    let (message, hint) = if t.kind == TokenKind.Ident && t.value == names.MUT {
        ("KS-Lang has no `&mut T` type", "a function that changes its argument declares `inout name: T`; `&` stands only at the call, `f(&x)`")
    } else if t.kind == TokenKind.LBracket {
        ("KS-Lang has no `&[T]` type", "a view of elements is `Slice[T]`, and `xs[..]` makes one")
    } else {
        ("KS-Lang has no `&T` type", "write `T`: a parameter is borrowed unless it says `move`")
    }
    Report.hinted(Code.E0039, message, hint, span)
}

fn angle_generics(tokens: Tokens, open: usize, close: Span) -> Report {
    let start = tokens.list[checked open].start
    var edits = List[TextEdit].with_capacity(2)
    edits.push(TextEdit(span: Span(start: start, end: start + 1), replacement: "[".to_string(), label: "replace `<` with `[`".to_string()))
    edits.push(TextEdit(span: close, replacement: "]".to_string(), label: "replace `>` with `]`".to_string()))
    let r = Report.hinted(
        Code.E0039,
        "Rust angle-bracket generics `<...>` are written `[...]` in KS-Lang",
        "replace `<...>` with `[...]` (e.g. `List[i64]`)",
        Span(start: start, end: close.end),
    )
    r.fixed("replace `<...>` with `[...]`", move edits)
}
