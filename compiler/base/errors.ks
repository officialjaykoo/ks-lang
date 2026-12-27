// Errors of the parser. While it runs, an error is only its kind and its tokens: many are thrown away again. The text
// and the fixes are made by `report`, for those that are left.

use parse.lexer
use parse.lexer.LexError
use parse.lexer.Span
use parse.lexer.TokenKind
use parse.lexer.Tokens
use base.names
use base.names.Names
use base.text

@derive(Copy, Eq, Show)
pub enum Code { E0001, E0002, E0003, E0004, E0005, E0006, E0007, E0008, E0009, E0011, E0012, E0013, E0014, E0015, E0016, E0017, E0018, E0019, E0020, E0021, E0022, E0023, E0024, E0025, E0026, E0027, E0029, E0031, E0032, E0033, E0037, E0039, E0042, E0044, E0047, E0049, E0050, E0051, E0052, E0053, E0054, E0055, E0056, E0061, E0062, E0063 }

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
    // The report with number `last` in `Parser.ready`, for the f-string at `first`.
    Ready,
    // Something behind a statement or an arm on its line.
    LineEndOfStmt,
    LineEndOfArm,
    LineEndOfField,
    LineEndOfVariant,
    LineEndOfAssocType,
    LineEndOfMethod,
    LineEndOfItem,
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
    Item,
    Abi,
    SelfOutside,
    // `Trait[T] for`, with the brackets.
    TraitArgs,
    // `I.Item` without `:` or `=` behind it at `last`, and one whose `I` is not before it.
    AssocColon,
    AssocOwner,
    // Attributes: `@` and the name.
    UnknownAttribute,
    UnknownMethodAttribute,
    RepeatedAttribute,
    RelaxedAttribute,
    ColdArgs,
    // The condition of a `requires` that some caller could not know about.
    ExportRequires,
    TestRequires,
    ReferenceRequires,
    MainRequires,
    TraitRequires,
    // What is written in another way in Rust: these and `Reference`, `DoubleColon` and `AngleGenerics`.
    ConstStmt,
    ConstItem,
    ConstFn,
    StructItem,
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
    pub fn new(code: Code, message: Str, move hint: Option[String], span: Span) -> Report {
        Report(code: code, message: message.to_string(), hint: hint, span: span, fixes: List.new())
    }

    fn plain(move message: String, span: Span) -> Report {
        Report(code: Code.E0002, message: message, hint: None, span: span, fixes: List.new())
    }

    pub fn hinted(code: Code, message: Str, hint: Str, span: Span) -> Report {
        Report(code: code, message: message.to_string(), hint: Some(hint.to_string()), span: span, fixes: List.new())
    }

    // With one fix that replaces `span`.
    pub fn replacing(move self, label: Str, replacement: Str) -> Report {
        let span = self.span
        self.replacing_at(span, label, replacement)
    }

    pub fn replacing_at(move self, span: Span, label: Str, replacement: Str) -> Report {
        self.fixed(label, one_edit(span, label, replacement))
    }

    // The same for a fix that may be wrong: only the programmer knows.
    pub fn maybe_replacing_at(move self, span: Span, label: Str, replacement: Str) -> Report {
        var fixed = self.replacing_at(span, label, replacement)
        fixed.fixes[checked 0].applicability = Applicability.MaybeIncorrect
        fixed
    }

    pub fn fixed(move self, label: Str, move edits: List[TextEdit]) -> Report {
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
fn reserved_word(tokens: Tokens, i: usize, all: Names) -> Option[Str] {
    let t = tokens.list[checked i]
    let id = if t.kind == TokenKind.Ident { t.value } else { lexer.keyword(t.kind) }
    if names.is_reserved(id) || (id != names.NO_NAME && t.kind != TokenKind.Ident) { Some(all.name(id)) } else { None }
}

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
    let span = tokens.span(first, last, all)
    var found = String.new()
    push_token(tokens, first, src, all, &found)
    match e.kind {
        ErrorKind.Token => Report.plain(f"expected {symbol(e.want)}, found `{found}`".to_string(), span),
        ErrorKind.Type => Report.plain(f"expected type, found `{found}`".to_string(), span),
        ErrorKind.Pattern => Report.plain(f"expected pattern, found `{found}`".to_string(), span),
        ErrorKind.Name => match reserved_word(tokens, first, all) {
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
        ErrorKind.LineEndOfField => line_end(" or a `,`", "a field", found.as_str(), span),
        ErrorKind.LineEndOfVariant => line_end(" or a `,`", "a variant", found.as_str(), span),
        ErrorKind.LineEndOfAssocType => line_end("", "an associated type", found.as_str(), span),
        ErrorKind.LineEndOfMethod => line_end("", "a method", found.as_str(), span),
        ErrorKind.LineEndOfItem => line_end("", "a declaration", found.as_str(), span),
        // The parser has it, so it never comes here.
        ErrorKind.Ready => Report.plain(String.new(), span),
        ErrorKind.Item => Report.plain(f"expected item (`fn`, `type`, `enum`, `impl`, `use`), found `{found}`".to_string(), span),
        ErrorKind.Abi => Report.hinted(
            Code.E0002, f"expected ABI string literal (e.g. `\"C\"`), found `{found}`".to_string().as_str(),
            "write `extern \"C\" fn name(...)`", span,
        ),
        ErrorKind.SelfOutside => Report.hinted(
            Code.E0002, "`self` parameter is only valid inside an `impl` or `trait` block",
            "move this function into an `impl Type { ... }` block or give the parameter an explicit type", span,
        ),
        ErrorKind.TraitArgs => Report.hinted(
            Code.E0002, "a trait takes no type arguments",
            "give the types with `type Name = ...` in the `impl`, for each `type Name` of the trait", span,
        ),
        ErrorKind.AssocColon => {
            var next = String.new()
            push_token(tokens, last, src, all, &next)
            let (owner, name) = (all.name(tokens.list[checked first].value), all.name(tokens.list[checked first + 2].value))
            Report.plain(f"expected `:` or `=` after `{owner}.{name}`, found `{next}`".to_string(), tokens.span(last, last, all))
        }
        ErrorKind.AssocOwner => {
            let (owner, name) = (all.name(tokens.list[checked first].value), all.name(tokens.list[checked first + 2].value))
            Report.hinted(
                Code.E0002, f"`{owner}.{name}` needs a type parameter `{owner}` before it in the same list".to_string().as_str(),
                f"write `[{owner}: Trait, {owner}.{name}: Bound]`".to_string().as_str(), span,
            )
        }
        ErrorKind.UnknownAttribute => unknown_attribute("attribute", all.name(tokens.list[checked last].value), ITEM_ATTRIBUTES[..], span),
        ErrorKind.UnknownMethodAttribute =>
            unknown_attribute("method attribute", all.name(tokens.list[checked last].value), METHOD_ATTRIBUTES[..], span),
        ErrorKind.RepeatedAttribute => Report.hinted(
            Code.E0002, f"duplicate attribute `@{all.name(tokens.list[checked last].value)}`".to_string().as_str(), "remove one of them", span,
        ),
        ErrorKind.RelaxedAttribute => {
            let label = "replace `@relaxed` with `@fast_math`"
            Report.hinted(Code.E0002, "`@relaxed` was renamed to `@fast_math`", label, span).replacing(label, "@fast_math")
        }
        ErrorKind.ColdArgs => Report.plain("`@cold` takes no arguments".to_string(), span),
        ErrorKind.ExportRequires => no_caller("`@export` function", span),
        ErrorKind.TestRequires => no_caller("`@test` function", span),
        ErrorKind.ReferenceRequires => no_caller("`@reference` function", span),
        ErrorKind.MainRequires => no_caller("`main`", span),
        ErrorKind.TraitRequires => Report.hinted(Code.E0047, "a trait method cannot have `requires`", CHECK_IN_BODY, span),
        ErrorKind.ConstItem => {
            let r = Report.hinted(
                Code.E0039, "Rust `const` is written `comptime let` in KS-Lang",
                "replace `const` with `comptime let`, as in `comptime let MAX: i64 = 10`", span,
            )
            r.replacing("replace `const` with `comptime let`", "comptime let")
        }
        ErrorKind.ConstFn => {
            let r = Report.hinted(
                Code.E0039, "KS-Lang has no `const fn`",
                "write a plain `fn`: any function without effects also runs at compile time", span,
            )
            r.replacing_at(Span(start: span.start, end: tokens.list[checked last + 1].start), "remove `const`", "")
        }
        ErrorKind.StructItem => {
            let label = "replace `struct` with `type`"
            Report.hinted(Code.E0039, "Rust `struct` is written `type` in KS-Lang", label, span).replacing(label, "type")
        }
        ErrorKind.BlockEnd => Report.hinted(
            Code.E0002,
            f"expected `}}`, found `{found}`".to_string().as_str(),
            "a `}` is missing before this; functions and types cannot be declared in a block",
            span,
        ),
        ErrorKind.BraceLine => brace_line(tokens, first, src, all, span),
        ErrorKind.LoneElse => lone_else(None, span),
        ErrorKind.ElseBehindIf => {
            let gap = gap_before(tokens, first, all)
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

comptime let CHECK_IN_BODY: Str = "check the condition in the body with `if` or `assert`"

fn no_caller(what: Str, span: Span) -> Report {
    let message = f"{what} cannot have `requires`: it is called from outside the program".to_string()
    Report.hinted(Code.E0047, message.as_str(), CHECK_IN_BODY, span)
}

// The error of the lexer as one of the parser.
pub fn lex_report(src: Str, e: LexError) -> Report {
    if e.span.end != e.span.start + 1 || src.as_bytes()[checked e.span.start.to_usize()] != 59u8 {
        return Report.new(Code.E0001, e.message.as_str(), None, e.span)
    }
    let r = Report.hinted(
        Code.E0039, "semicolons `;` are not used in KS-Lang", "KS-Lang terminates statements with newlines; remove `;`", e.span,
    )
    r.replacing("remove `;`", "")
}

// Those of items without the ones that only std may use, and those of methods.
comptime let ITEM_ATTRIBUTES: Array[Str, 12] = [
    "align", "c", "cold", "derive", "export", "fast_math", "link", "multiversion", "reference", "reference_case", "soa", "test",
]
comptime let METHOD_ATTRIBUTES: Array[Str, 2] = ["cold", "fast_math"]

fn unknown_attribute(what: Str, name: Str, known: Slice[Str], span: Span) -> Report {
    var list = String.new()
    var close: Option[(usize, Str)] = None
    for (i, k) in known.iter().enumerate() {
        if i > 0 { list.push_str(", ") }
        list.write_format(f"`@{k}`")
        let d = edit_distance(name, k)
        if d > (larger(k.byte_len(), name.byte_len()) + 2) / 3 { continue }
        let is_closer = match close {
            Some((best, best_k)) => (d, k) < (best, best_k),
            None => true,
        }
        if is_closer { close = Some((d, k)) }
    }
    let message = f"unknown {what} `@{name}`".to_string()
    match close {
        Some((_, k)) => {
            let hint = f"did you mean `@{k}`? The known attributes here are {list}".to_string()
            var r = Report.new(Code.E0002, message.as_str(), Some(hint), span)
            r = r.replacing(f"replace `@{name}` with `@{k}`".to_string().as_str(), f"@{k}".to_string().as_str())
            r.fixes[checked 0].applicability = Applicability.MaybeIncorrect
            r
        }
        None => Report.new(Code.E0002, message.as_str(), Some(f"the known attributes here are {list}".to_string()), span),
    }
}

fn larger(a: usize, b: usize) -> usize { if a > b { a } else { b } }
fn smaller(a: usize, b: usize) -> usize { if a < b { a } else { b } }

// Edits that turn `a` into `b`; swapping two neighbours is one edit.
fn edit_distance(a_text: Str, b_text: Str) -> usize {
    let (a, b) = (a_text.as_bytes(), b_text.as_bytes())
    let width = b.len() + 1
    var d = List[usize].filled((a.len() + 1) * width, 0)
    for i in 0..a.len() + 1 {
        for j in 0..b.len() + 1 {
            let at = i * width + j
            if i == 0 || j == 0 {
                d[checked at] = i + j
                continue
            }
            let replace = d[checked at - width - 1] + (if a[checked i - 1] != b[checked j - 1] { 1 } else { 0 })
            var best = smaller(smaller(replace, d[checked at - width] + 1), d[checked at - 1] + 1)
            if i > 1 && j > 1 && a[checked i - 1] == b[checked j - 2] && a[checked i - 2] == b[checked j - 1] {
                best = smaller(best, d[checked at - 2 * width - 2] + 1)
            }
            d[checked at] = best
        }
    }
    d[checked a.len() * width + b.len()]
}

// How far a name is from one that exists: 0 also for other upper and lower case, and for the same words in another order.
pub fn name_distance(name: Str, known: Str) -> usize {
    if words_of(name) == words_of(known) { 0 } else { edit_distance(name, known) }
}

fn words_of(name: Str) -> String {
    let small = name.to_string().lowercased()
    var words = List[Str].new()
    for word in small.as_str().split("_") { words.push(move word) }
    words.sort()
    var all = String.new()
    for word in words { all.write_format(f"{word}_") }
    all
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
fn gap_before(tokens: Tokens, i: usize, all: Names) -> Span {
    var before = i
    while before > 0 && (before == i || tokens.list[checked before].kind == TokenKind.Nl) { before -= 1 }
    Span(start: tokens.end(before, all), end: tokens.list[checked i].start)
}

fn brace_line(tokens: Tokens, brace: usize, src: Str, all: Names, span: Span) -> Report {
    let gap = gap_before(tokens, brace, all)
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
