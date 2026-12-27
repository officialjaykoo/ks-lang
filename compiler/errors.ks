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
    Expr,
    // Something behind a statement or an arm on its line.
    LineEndOfStmt,
    LineEndOfArm,
    // An item in a block.
    BlockEnd,
    // A `{` on a line of its own.
    BraceLine,
    // `else` without an `if`, and one that is only on another line than the `}` of the `if`.
    LoneElse,
    ElseBehindIf,
    Capture,
    WidthWithoutName,
    VectorOption,
    WidthValue,
    ParOption,
    RelaxedName,
    BlockAttribute,
    // What is written in another way in Rust: these and `Reference`, `DoubleColon` and `AngleGenerics`.
    ConstStmt,
    LetMut,
    IfLet,
    WhileLet,
    AndMut,
    Macro,
    PipeClosure,
    // `Point { x: 1 }`, and only up to its `{` if there is an error in it.
    BracedStruct,
    BracedStructStart,
}

// Whether this is an error for the syntax of Rust, `E0039`.
pub fn is_rust(kind: ErrorKind) -> bool {
    match kind {
        ErrorKind.Reference => true,
        ErrorKind.DoubleColon => true,
        ErrorKind.AngleGenerics => true,
        ErrorKind.ConstStmt => true,
        ErrorKind.LetMut => true,
        ErrorKind.IfLet => true,
        ErrorKind.WhileLet => true,
        ErrorKind.AndMut => true,
        ErrorKind.Macro => true,
        ErrorKind.PipeClosure => true,
        ErrorKind.BracedStruct => true,
        ErrorKind.BracedStructStart => true,
        _ => false,
    }
}

@derive(Copy)
pub type ParseError {
    pub kind: ErrorKind,
    pub want: TokenKind,
    pub first: u32,
    pub last: u32,
}

impl ParseError {
    // Whether it is about a bracket or pattern that is not there.
    pub fn is_bracket(self) -> bool {
        if self.kind == ErrorKind.Pattern || self.kind == ErrorKind.BlockEnd { return true }
        if self.kind != ErrorKind.Token { return false }
        match self.want {
            TokenKind.LParen => true,
            TokenKind.RParen => true,
            TokenKind.RBracket => true,
            TokenKind.LBrace => true,
            TokenKind.RBrace => true,
            _ => false,
        }
    }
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
        let span = self.span
        self.replacing_at(span, label, replacement)
    }

    fn replacing_at(move self, span: Span, label: Str, replacement: Str) -> Report {
        self.fixed(label, one_edit(span, label, replacement))
    }

    fn fixed(move self, label: Str, move edits: List[TextEdit]) -> Report {
        var fixes = List[Fix].with_capacity(1)
        fixes.push(Fix(label: label.to_string(), applicability: Applicability.MachineApplicable, edits: edits))
        Report(code: self.code, message: self.message, hint: self.hint, span: self.span, fixes: fixes)
    }
}

fn one_edit(span: Span, label: Str, replacement: Str) -> List[TextEdit] {
    var edits = List[TextEdit].with_capacity(2)
    edits.push(TextEdit(span: span, replacement: replacement.to_string(), label: label.to_string()))
    edits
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
        TokenKind.For => "`for`",
        TokenKind.In => "`in`",
        TokenKind.Eq => "`=`",
        TokenKind.FatArrow => "`=>`",
        TokenKind.Comma => "`,`",
        TokenKind.Colon => "`:`",
        TokenKind.DotDot => "`..`",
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
        ErrorKind.Expr => {
            let message = f"expected expression, found `{found}`".to_string()
            if goes_on(tokens.list[checked first].kind) {
                Report.hinted(
                    Code.E0002, message.as_str(),
                    "to go on with an expression on the next line, end the line before it with the operator", span,
                )
            } else {
                Report.plain(move message, span)
            }
        }
        ErrorKind.LineEndOfStmt => line_end("", "a statement", found.as_str(), span),
        ErrorKind.LineEndOfArm => line_end(" or a `,`", "a match arm", found.as_str(), span),
        ErrorKind.BlockEnd => Report.hinted(
            Code.E0002,
            f"expected `}}`, found `{found}`".to_string().as_str(),
            "a `}` is missing before this; functions and types cannot be declared in a block",
            span,
        ),
        ErrorKind.BraceLine => brace_line(tokens, first, src, all, span),
        ErrorKind.LoneElse => lone_else(None, span),
        ErrorKind.ElseBehindIf => {
            let gap = gap_before(tokens, first, src, all)
            lone_else(if src[checked gap.start.to_usize()..gap.end.to_usize()].trim().is_empty() { Some(gap) } else { None }, span)
        }
        ErrorKind.Capture => Report.plain("closure capture must start with `&` or `move`".to_string(), span),
        ErrorKind.WidthWithoutName => {
            let n = tokens.ints[checked tokens.list[checked first].value.to_usize()].value
            let r = Report.hinted(
                Code.E0002, "the width of `vector for` is given by name",
                f"write `vector for(width: {n})`; valid widths are 2, 4, 8, or 16".to_string().as_str(), span,
            )
            r.replacing_at(Span(start: span.start, end: span.start), "add `width: `", "width: ")
        }
        ErrorKind.VectorOption => Report.hinted(
            Code.E0002,
            f"unknown `vector for` option `{all.name(tokens.list[checked first].value)}`; expected `width`".to_string().as_str(),
            "use `vector for(width: 4) i in 0..n { ... }`",
            span,
        ),
        ErrorKind.WidthValue => Report.hinted(
            Code.E0002, "expected integer lane width in `vector for(width: N)`", "valid widths are 2, 4, 8, or 16", span,
        ),
        ErrorKind.ParOption => Report.hinted(
            Code.E0002,
            f"expected `grain` option in `par for(...)`, found `{all.name(tokens.list[checked first].value)}`".to_string().as_str(),
            "write `par for(grain: 64) i in 0..n { ... }`",
            span,
        ),
        ErrorKind.RelaxedName => {
            let r = Report.hinted(
                Code.E0002, "`@relaxed` was renamed to `@fast_math`", "replace `@relaxed { ... }` with `@fast_math { ... }`", span,
            )
            r.replacing("replace `@relaxed` with `@fast_math`", "@fast_math")
        }
        ErrorKind.BlockAttribute => {
            let name = all.name(tokens.list[checked last].value)
            Report.plain(f"unsupported block attribute `@{name}`; only `@fast_math {{ ... }}` is supported".to_string(), span)
        }
        ErrorKind.ConstStmt => Report.hinted(
            Code.E0039, "KS-Lang has no `const` in a function",
            "write `let`, or put `comptime let NAME: T = ...` outside the function", span,
        ),
        ErrorKind.LetMut => {
            let r = Report.hinted(Code.E0039, "Rust `let mut` is written `var` in KS-Lang", "replace `let mut` with `var`", span)
            r.replacing("replace `let mut` with `var`", "var")
        }
        ErrorKind.IfLet => Report.hinted(
            Code.E0039, "KS-Lang has no `if let`", "use `match`: `match value { Some(x) => { ... }, _ => { ... } }`", span,
        ),
        ErrorKind.WhileLet => Report.hinted(
            Code.E0039, "KS-Lang has no `while let`",
            "use `loop` with `match`: `loop { match value { Some(x) => { ... }, _ => break } }`", span,
        ),
        ErrorKind.AndMut => {
            let r = Report.hinted(
                Code.E0039, "Rust `&mut` call-site marker is written `&` in KS-Lang",
                "replace `&mut x` with `&x` for `inout` arguments", span,
            )
            let removed = Span(start: tokens.list[checked last].start, end: tokens.list[checked last + 1].start)
            r.replacing_at(removed, "replace `&mut ` with `&`", "")
        }
        ErrorKind.Macro => rust_macro(tokens, first, last, all, span),
        ErrorKind.PipeClosure => Report.hinted(
            Code.E0039, "Rust pipe closure syntax `|...|` is not used in KS-Lang",
            "use `fn(x: T) -> R => expr` (or `fn(x: T) -> R { ... }`) for closures", span,
        ),
        ErrorKind.BracedStruct => {
            let r = braced_struct(all.name(tokens.list[checked first].value), span)
            // The `{` is behind the name or its type arguments.
            var (open, depth) = (first + 1, 0usize)
            while depth > 0 || tokens.list[checked open].kind != TokenKind.LBrace {
                let kind = tokens.list[checked open].kind
                if kind == TokenKind.LBracket { depth += 1 }
                if kind == TokenKind.RBracket { depth -= 1 }
                open += 1
            }
            let start = tokens.list[checked open].start
            var edits = one_edit(Span(start: start, end: start + 1), "replace `{` with `(`", "(")
            edits.push(TextEdit(span: Span(start: span.end - 1, end: span.end), replacement: ")".to_string(), label: "replace `}` with `)`".to_string()))
            r.fixed(f"use parentheses for struct literal `{all.name(tokens.list[checked first].value)}(...)`".to_string().as_str(), move edits)
        }
        ErrorKind.BracedStructStart => braced_struct(all.name(tokens.list[checked first].value), span),
    }
}

// Whether an expression that starts with this may go on with that of the line before.
fn goes_on(kind: TokenKind) -> bool {
    match kind {
        TokenKind.Plus => true,
        TokenKind.Slash => true,
        TokenKind.Percent => true,
        TokenKind.AndAnd => true,
        TokenKind.EqEq => true,
        _ => false,
    }
}

fn line_end(or: Str, what: Str, found: Str, span: Span) -> Report {
    Report.hinted(
        Code.E0050,
        f"expected a new line{or} after {what}, found `{found}`".to_string().as_str(),
        "two things side by side on one line: an operator, a `,` or a `(` may be missing, or the second one belongs on its own line",
        span,
    )
}

// From the end of the last token before token `i` that is no new line, to its start.
fn gap_before(tokens: Tokens, i: usize, src: Str, all: Names) -> Span {
    var before = i
    while before > 0 && (before == i || tokens.list[checked before].kind == TokenKind.Nl) { before -= 1 }
    Span(start: tokens.end(before, src, all), end: tokens.list[checked i].start)
}

fn brace_line(tokens: Tokens, brace: usize, src: Str, all: Names, span: Span) -> Report {
    let gap = gap_before(tokens, brace, src, all)
    let has_comment = !src[checked gap.start.to_usize()..gap.end.to_usize()].trim().is_empty()
    var edits = if has_comment {
        one_edit(Span(start: gap.start, end: gap.start), "move the `{`", " {")
    } else {
        one_edit(gap, "move the `{`", " ")
    }
    if has_comment { edits.push(TextEdit(span: span, replacement: String.new(), label: "move the `{`".to_string())) }
    let hint = "move the `{` to the end of the line before it"
    Report.hinted(Code.E0002, "a `{` must be on the line of what it opens", hint, span).fixed(hint, move edits)
}

fn lone_else(gap: Option[Span], span: Span) -> Report {
    let r = Report.hinted(
        Code.E0002, "`else` without an `if` before it",
        "`else` must follow the closing brace of its `if` on the same line: `} else {`", span,
    )
    match gap {
        Some(gap) => r.replacing_at(gap, "put `else` behind the `}`", " "),
        None => r,
    }
}

fn rust_macro(tokens: Tokens, first: usize, bang: usize, all: Names, span: Span) -> Report {
    let name = tokens.list[checked first].value
    let is_assert = name == names.ASSERT && tokens.list[checked bang + 1].kind == TokenKind.LParen
    let hint = if name == names.PRINTLN || name == names.PRINT {
        "use `io.println(...)` / `io.print(...)` (or `f\"...\"` for formatting)"
    } else if name == names.FORMAT {
        "use an f-string `f\"...\"` instead of `format!(...)`"
    } else if name == names.VEC {
        "use `List[T].new()` with `.push(...)` or `List[T].filled(n, val)`"
    } else if is_assert {
        "use `assert(...)` without `!`"
    } else {
        "KS-Lang uses functions, `comptime`, and `f\"...\"` strings instead of `!` macros"
    }
    let r = Report.hinted(Code.E0039, f"Rust macro `{all.name(name)}!` is not used in KS-Lang".to_string().as_str(), hint, span)
    if !is_assert { return r }
    r.replacing_at(Span(start: span.end - 1, end: span.end), "remove `!` from `assert!`", "")
}

fn braced_struct(name: Str, span: Span) -> Report {
    Report.hinted(
        Code.E0039,
        f"Rust braced struct literal `{name} {{ ... }}` uses parentheses in KS-Lang".to_string().as_str(),
        f"write `{name}(field: value)` instead of `{name} {{ field: value }}`".to_string().as_str(),
        span,
    )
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
