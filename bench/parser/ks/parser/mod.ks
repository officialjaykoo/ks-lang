// The parser: `crates/ks_syntax/src/parser/mod.rs`. Its methods are in the files of this folder.

use ast.Item
use ast.Module
use diag
use diag.Applicability
use diag.Fix
use diag.TextEdit
use lexer
use lexer.LexError
use lexer.Span
use lexer.Token
use lexer.TokenKind
use parser.exprs
use parser.fstr
use parser.items
use parser.patterns
use parser.types

// The code of an error. A `Str` cannot say that it is a literal, so what holds one could not be
// returned from a function with a temporary argument.
@derive(Eq, Show, Copy)
pub enum Code { E0001, E0002, E0027, E0039, E0047, E0050 }

pub type ParseError {
    pub code: Code,
    pub message: String,
    pub hint: Option[String],
    pub span: Span,
    pub fixes: List[Fix],
}

impl ParseError {
    // An error without a hint and fixes.
    pub fn plain(code: Code, move message: String, span: Span) -> ParseError {
        ParseError(code: code, message: message, hint: None, span: span, fixes: List.new())
    }

    pub fn with_hint(code: Code, move message: String, hint: Str, span: Span) -> ParseError {
        ParseError(code: code, message: message, hint: Some(hint.to_string()), span: span, fixes: List.new())
    }
}

// The first error only. See `parse_all`.
pub fn parse(src: Str) -> Result[Module, ParseError] {
    let (module, errors) = parse_all(src)
    match errors.into_iter().next() {
        Some(e) => Err(e),
        None => Ok(module),
    }
}

// Parses the items in `start..end` of `src`, with their places in `src`.
pub fn parse_part(src: Str, start: usize, end: usize) -> Result[Module, ParseError] {
    var (tokens, lex_errors) = lexer.lex_all(src[checked start..end])
    for i in 0..tokens.len() {
        let span = tokens[i].span
        tokens[i].span = Span.new(start + span.start, start + span.end)
    }
    match lex_errors.first() {
        Some(e) => {
            let span = Span.new(start + e.span.start, start + e.span.end)
            return Err(lex_error(src, e.message.as_str(), span))
        }
        None => {}
    }
    var parser = Parser.new(move tokens, src, true)
    let module = parser.parse_module()
    match parser.errors.into_iter().next() {
        Some(e) => Err(e),
        None => Ok(module),
    }
}

// Parses all of `src`, and gives every error in the order of the source. What has an error is not
// in the module: it goes on at the next statement, method or item.
pub fn parse_all(src: Str) -> (Module, List[ParseError]) {
    let (tokens, lex_errors) = lexer.lex_all(src)
    parse_tokens(src, move tokens, move lex_errors)
}

fn is_same_line(src: Str, a: usize, b: usize) -> bool {
    !(if a < b { src[checked a..b] } else { src[checked b..a] }).contains("\n")
}

// `parse_all` after the lexer.
pub fn parse_tokens(src: Str, move tokens: List[Token], move lex_errors: List[LexError]) -> (Module, List[ParseError]) {
    var errors = List[ParseError].new()
    for e in lex_errors {
        if src[checked e.span.start..].starts_with("\"") {
            // Without its other quote, all text after some place is read the wrong way around.
            errors.push(lex_error(src, e.message.as_str(), e.span))
            return (Module(items: List.new()), errors)
        }
    }
    var parser = Parser.new(move tokens, src, true)
    let module = parser.parse_module()
    errors = parser.errors
    if !lex_errors.is_empty() {
        // The parser may stop at what the lexer left out.
        errors.retain(fn(p) => !lex_errors.iter().any(fn(l) =>
            !src[checked l.span.start..].starts_with(";") && is_same_line(src, l.span.start, p.span.start)))
        errors.retain(fn(p) => !lex_errors.iter().any(fn(l) => l.span.start == p.span.start))
        for e in lex_errors {
            errors.push(lex_error(src, e.message.as_str(), e.span))
        }
    }
    errors.sort_by_key(fn(e) => (e.span.start, e.span.end))
    // Only the first error at each place.
    var kept = 0usize
    for i in 0..errors.len() {
        if kept == 0 || errors[checked i].span.start != errors[checked kept - 1].span.start {
            errors.swap(checked kept, checked i)
            kept += 1
        }
    }
    errors.truncate(kept)
    (module, errors)
}

fn lex_error(src: Str, message: Str, span: Span) -> ParseError {
    if src[checked span.start..span.end] == ";" {
        ParseError(
            code: Code.E0039,
            message: "semicolons `;` are not used in KS-Lang".to_string(),
            hint: Some("KS-Lang terminates statements with newlines; remove `;`".to_string()),
            span: span,
            fixes: diag.one_fix(Fix.single("remove `;`", Applicability.MachineApplicable, span, "")),
        )
    } else {
        ParseError.plain(Code.E0001, message.to_string(), span)
    }
}

pub type Parser {
    pub tokens: List[Token],
    pub pos: usize,
    // Not a `Str`: with one, no method that changes the parser can take a temporary argument.
    pub src: String,
    // Goes on after an error, which is then in `errors`.
    recovers: bool,
    errors: List[ParseError],
    // The length of `errors` at the start of the item.
    item_errors: usize,
    // An item starts inside of a block: all blocks up to the item around them end here.
    unwinding: bool,
    // The end of the last `if` without `else`.
    pub if_end: usize,
}

impl Parser {
    fn new(move tokens: List[Token], src: Str, recovers: bool) -> Parser {
        Parser(tokens: tokens, pos: 0, src: src.to_string(), recovers: recovers, errors: List.new(), item_errors: 0, unwinding: false, if_end: !0usize)
    }

    // A parser for one expression, which stops at the first error.
    pub fn for_expr(move tokens: List[Token]) -> Parser {
        Parser.new(move tokens, "", false)
    }

    // A state for `go_back`.
    pub fn here(self) -> (usize, usize) {
        (self.pos, self.errors.len())
    }

    pub fn go_back(inout self, saved: (usize, usize)) {
        self.pos = saved.0
        self.errors.truncate(saved.1)
        self.unwinding = false
    }

    fn record(inout self, move e: ParseError) {
        // After another error, brackets that do not match say nothing new.
        let rest = self.src[checked e.span.start..]
        let closing = [")", "]", "}", "=>", "else"]
        let brackets = [")", "]", "}", "{", "("]
        let is_bracket = self.unwinding ||
            rest.is_empty() ||
            closing[..].iter().any(fn(t) => rest.starts_with(t)) ||
            brackets[..].iter().any(fn(t) => e.message.starts_with(f"expected `{t}`".to_string().as_str())) ||
            e.message.starts_with("expected pattern")
        if !is_bracket || self.errors.len() == self.item_errors {
            self.errors.push(move e)
        }
        self.unwinding = false
    }

    // The token at `i`, or the last one, which is the end of the file.
    fn token_at(self, i: usize) -> let Token {
        let last = self.tokens.len() - 1
        self.tokens[checked (if i < last { i } else { last })]
    }

    fn kind_at(self, i: usize) -> let TokenKind {
        self.token_at(i).kind
    }

    // If a function, type, impl or the like starts at token `i`, which no statement does.
    fn declares(self, i: usize) -> bool {
        match self.kind_at(i) {
            TokenKind.Fn => self.kind_at(i + 1).is_ident(),
            TokenKind.Unsafe => self.kind_at(i + 1) == TokenKind.Fn || self.kind_at(i + 1) == TokenKind.Impl,
            TokenKind.Pub => true,
            TokenKind.Type => true,
            TokenKind.Enum => true,
            TokenKind.Impl => true,
            TokenKind.Trait => true,
            TokenKind.Use => true,
            // Loops have attributes too.
            TokenKind.At => {
                var next = i + 2
                if self.kind_at(next) == TokenKind.LParen {
                    while self.kind_at(next) != TokenKind.RParen && self.kind_at(next) != TokenKind.Eof {
                        next += 1
                    }
                    next += 1
                }
                while self.kind_at(next) == TokenKind.Nl {
                    next += 1
                }
                self.declares(next)
            }
            _ => false,
        }
    }

    // If an item starts at token `i`, at the start of a line. Those in a block are indented.
    fn is_item(self, i: usize) -> bool {
        let start = self.tokens[checked i].span.start
        (self.declares(i) || self.kind_at(i) == TokenKind.Extern || self.kind_at(i) == TokenKind.Comptime) &&
            (start == 0 || self.src.as_bytes()[checked start - 1] == 10u8)
    }

    fn is_first_in_line(self) -> bool {
        let before = self.tokens[checked self.pos - 1].span.end
        self.src[checked before..self.peek().span.start].contains("\n")
    }

    // What was parsed before this, `what`, ends at the end of its line, or before a `}`.
    pub fn expect_line_end(self, what: Str, or: Str) -> Result[(), ParseError] {
        // Between `(` and `)`, a new line is no token.
        if self.at(TokenKind.Nl) ||
            self.at(TokenKind.RBrace) ||
            self.at(TokenKind.Eof) ||
            self.kind_at(self.pos - 1) == TokenKind.Nl ||
            (self.src.byte_len() != 0 && self.is_first_in_line()) {
            return Ok(())
        }
        Err(ParseError.with_hint(
            Code.E0050,
            f"expected a new line{or} after {what}, found `{self.peek().kind:?}`".to_string(),
            "two things side by side on one line: an operator, a `,` or a `(` may be missing, or the second one belongs on its own line",
            self.peek().span,
        ))
    }

    // The error for an item that starts inside of a block.
    pub fn check_block_end(inout self) -> Result[(), ParseError] {
        if !self.recovers || !self.declares(self.pos) {
            return Ok(())
        }
        self.unwinding = true
        Err(ParseError.with_hint(
            Code.E0002,
            f"expected `}}`, found `{self.peek().kind:?}`".to_string(),
            "a `}` is missing before this; functions and types cannot be declared in a block",
            self.peek().span,
        ))
    }

    // After an error in the statement at token `at`, goes to the end of its line, or of the block.
    pub fn recover_stmt(inout self, at: usize, move e: ParseError) -> Result[(), ParseError] {
        if !self.recovers || self.unwinding {
            return Err(e)
        }
        self.record(move e)
        let error = self.pos
        self.pos = at
        var depth = 0usize
        loop {
            match self.peek().kind {
                TokenKind.Eof => return Ok(())
                TokenKind.LBrace => { depth += 1 }
                TokenKind.RBrace => {
                    if depth == 0 { return Ok(()) }
                    depth -= 1
                }
                TokenKind.Nl => if depth == 0 && self.pos >= error { return Ok(()) }
                _ => if self.pos > at && self.is_item(self.pos) { return Ok(()) }
            }
            self.pos += 1
        }
    }

    // The error for an item that a method cannot be, inside of an impl or trait.
    pub fn check_impl_end(inout self) -> Result[(), ParseError] {
        if self.at(TokenKind.Impl) || self.at(TokenKind.Trait) || self.at(TokenKind.Enum) || self.at(TokenKind.Use) {
            self.check_block_end()
        } else {
            Ok(())
        }
    }

    // After an error in the method at token `at`, goes to the next one, or to the end of the impl.
    pub fn recover_method(inout self, at: usize, move e: ParseError) -> Result[(), ParseError] {
        if !self.recovers || (self.unwinding && self.is_item(self.pos)) {
            return Err(e)
        }
        if self.unwinding {
            self.record(move e)
            return Ok(())
        }
        if self.declares(at) || self.errors.len() == self.item_errors {
            self.record(move e)
        }
        self.pos = at
        var depth = 0usize
        loop {
            match self.peek().kind {
                TokenKind.Eof => return Ok(())
                TokenKind.LBrace => { depth += 1 }
                TokenKind.RBrace => {
                    if depth == 0 { return Ok(()) }
                    depth -= 1
                }
                _ => {
                    if self.pos > at &&
                        self.declares(self.pos) &&
                        ((depth == 0 && self.is_first_in_line()) || self.is_item(self.pos)) {
                        return Ok(())
                    }
                }
            }
            self.pos += 1
        }
    }

    pub fn peek(self) -> let Token {
        self.token_at(self.pos)
    }

    pub fn peek_at(self, offset: usize) -> let Token {
        self.token_at(self.pos + offset)
    }

    // Whether the next token is `kind`.
    pub fn at(self, kind: TokenKind) -> bool {
        self.peek().kind == kind
    }

    // Whether the next token is `kind`, or the end of the file.
    pub fn at_end(self, kind: TokenKind) -> bool {
        self.at(kind) || self.at(TokenKind.Eof)
    }

    pub fn bump(inout self) -> Token {
        let tok = self.peek().clone()
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1
        }
        tok
    }

    pub fn bump_span(inout self) -> Span {
        let tok = self.bump()
        tok.span
    }

    pub fn skip_newlines(inout self) {
        while self.at(TokenKind.Nl) {
            let _ = self.bump()
        }
    }

    pub fn eat(inout self, expected: TokenKind) -> bool {
        if self.at(expected) {
            let _ = self.bump()
            true
        } else {
            false
        }
    }

    pub fn expect(inout self, expected: TokenKind, label: Str) -> Result[Span, ParseError] {
        let tok = self.peek().clone()
        if tok.kind == expected {
            let _ = self.bump()
            Ok(tok.span)
        } else {
            Err(ParseError.plain(Code.E0002, f"expected {label}, found `{tok.kind:?}`".to_string(), tok.span))
        }
    }

    // The name of something that the program declares, or that it can have declared.
    pub fn expect_ident(inout self) -> Result[(String, Span), ParseError] {
        match self.peek().kind.reserved_word() {
            None => self.expect_name(),
            Some(_) => Err(self.no_name()),
        }
    }

    // Like `expect_ident`, but also `self`: for parameters and captures.
    pub fn expect_ident_or_self(inout self) -> Result[(String, Span), ParseError] {
        match self.peek().kind.reserved_word() {
            None => self.expect_name(),
            Some(word) => if word == "self" { self.expect_name() } else { Err(self.no_name()) },
        }
    }

    // The name after a `.`, which may also be a word like `select`, as in `mask.select(a, b)`.
    pub fn expect_name(inout self) -> Result[(String, Span), ParseError] {
        let tok = self.peek().clone()
        match move tok.kind {
            TokenKind.Ident(name) => {
                let _ = self.bump()
                Ok((name, tok.span))
            }
            _ => Err(self.no_name()),
        }
    }

    // If a `{` comes next, on this line or another one.
    pub fn at_brace(self) -> bool {
        var next = 0usize
        while self.peek_at(next).kind == TokenKind.Nl {
            next += 1
        }
        self.peek_at(next).kind == TokenKind.LBrace
    }

    // The `{` of a construct, which is on the line of the token before it (SPEC §2). On another line it is
    // an error, but the parser goes on, so that `ksc fix` can move every one at once.
    pub fn open_brace(inout self) -> Result[Span, ParseError] {
        if !self.at_brace() {
            return self.expect(TokenKind.LBrace, "`{`")
        }
        var before = self.pos
        while before > 0 && self.token_at(before - 1).kind == TokenKind.Nl {
            before -= 1
        }
        let end = if before > 0 { self.token_at(before - 1).span.end } else { 0usize }
        self.skip_newlines()
        let brace = self.expect(TokenKind.LBrace, "`{`")?
        if self.src.byte_len() == 0 {
            return Ok(brace)
        }
        let gap = self.src[checked end..brace.start]
        if gap.contains("\n") {
            var edits = List[TextEdit].new()
            if gap.trim().is_empty() {
                edits.push(TextEdit(span: Span.new(end, brace.start), replacement: " ".to_string(), label: "move the `{`".to_string()))
            } else {
                // A comment is in between.
                edits.push(TextEdit(span: Span.new(end, end), replacement: " {".to_string(), label: "move the `{`".to_string()))
                edits.push(TextEdit(span: brace, replacement: "".to_string(), label: "move the `{`".to_string()))
            }
            let fix = Fix(
                label: "move the `{` to the end of the line before it".to_string(),
                applicability: Applicability.MachineApplicable,
                edits: edits,
            )
            let e = ParseError(
                code: Code.E0002,
                message: "a `{` must be on the line of what it opens".to_string(),
                hint: Some("move the `{` to the end of the line before it".to_string()),
                span: brace,
                fixes: diag.one_fix(move fix),
            )
            if !self.recovers {
                return Err(e)
            }
            self.errors.push(move e)
        }
        Ok(brace)
    }

    // The error for the next token, where a name is expected.
    pub fn no_name(self) -> ParseError {
        let span = self.peek().span
        match self.peek().kind.reserved_word() {
            Some(word) => ParseError.with_hint(
                Code.E0002,
                f"expected identifier, found `{word}`".to_string(),
                f"`{word}` is a reserved word of KS-Lang; use another name".to_string().as_str(),
                span,
            ),
            None => ParseError.plain(Code.E0002, f"expected identifier, found `{self.peek().kind:?}`".to_string(), span),
        }
    }

    // Recognizes Rust `::` path separator and returns an `E0039` diagnostic with a fix to `.`.
    pub fn check_rust_double_colon(self) -> Result[(), ParseError] {
        if self.at(TokenKind.Colon) &&
            self.peek_at(1).kind == TokenKind.Colon &&
            self.peek().span.end == self.peek_at(1).span.start {
            let full = self.peek().span.merge(self.peek_at(1).span)
            return Err(ParseError(
                code: Code.E0039,
                message: "Rust path separator `::` is written `.` in KS-Lang".to_string(),
                hint: Some("replace `::` with `.`".to_string()),
                span: full,
                fixes: diag.one_fix(Fix.single("replace `::` with `.`", Applicability.MachineApplicable, full, ".")),
            ))
        }
        Ok(())
    }

    // Recognizes Rust `<T, ...>` angle-bracket generics starting at `lt_idx`.
    // When `require_expr_follow` is true (expression position), only matches if the closing `>`
    // is followed by `.`, `(`, or `:` so valid `<` comparisons are never misclassified.
    // Restricts interior tokens to type-argument syntax so expressions like `A < x || y > (z + 1)`
    // are never misidentified as generics.
    pub fn rust_angle_generics_error(self, lt_idx: usize, require_expr_follow: bool) -> Option[ParseError] {
        if lt_idx >= self.tokens.len() || self.tokens[lt_idx].kind != TokenKind.Lt {
            return None
        }
        let lt_span = self.tokens[lt_idx].span
        var depth_angle = 1usize
        var depth_brack = 0usize
        var depth_paren = 0usize
        var i = lt_idx + 1
        while i < self.tokens.len() {
            let span = self.tokens[i].span
            match self.tokens[i].kind {
                TokenKind.Lt => { depth_angle += 1 }
                TokenKind.Gt => {
                    depth_angle -= 1
                    if depth_angle == 0 {
                        return self.angle_error(i, lt_span, span, require_expr_follow)
                    }
                }
                TokenKind.Shr => {
                    if depth_angle < 2 {
                        return None
                    }
                    depth_angle -= 2
                    if depth_angle == 0 {
                        // `>>` closes both inner and outer generics; replace the outer `>` first.
                        return self.angle_error(i, lt_span, Span.new(span.start + 1, span.end), require_expr_follow)
                    }
                }
                TokenKind.LBracket => { depth_brack += 1 }
                TokenKind.RBracket => {
                    if depth_brack == 0 {
                        return None
                    }
                    depth_brack -= 1
                }
                TokenKind.LParen => { depth_paren += 1 }
                TokenKind.RParen => {
                    if depth_paren == 0 {
                        return None
                    }
                    depth_paren -= 1
                }
                TokenKind.Ident(_) => {}
                TokenKind.Dot => {}
                TokenKind.Comma => {}
                TokenKind.Star => {}
                TokenKind.IntLit(_, _) => {}
                TokenKind.StrLit(_) => {}
                TokenKind.Fn => {}
                TokenKind.Extern => {}
                TokenKind.Arrow => {}
                _ => return None
            }
            i += 1
        }
        None
    }

    // The error for the generics that end at token `i`.
    fn angle_error(self, i: usize, lt_span: Span, gt_span: Span, require_expr_follow: bool) -> Option[ParseError] {
        if require_expr_follow {
            if i + 1 >= self.tokens.len() {
                return None
            }
            let ok_follow = match self.kind_at(i + 1) {
                TokenKind.Dot => true,
                TokenKind.LParen => true,
                TokenKind.Colon => true,
                _ => false,
            }
            if !ok_follow {
                return None
            }
        }
        var edits = List[TextEdit].new()
        edits.push(TextEdit(span: lt_span, replacement: "[".to_string(), label: "replace `<` with `[`".to_string()))
        edits.push(TextEdit(span: gt_span, replacement: "]".to_string(), label: "replace `>` with `]`".to_string()))
        Some(ParseError(
            code: Code.E0039,
            message: "Rust angle-bracket generics `<...>` are written `[...]` in KS-Lang".to_string(),
            hint: Some("replace `<...>` with `[...]` (e.g. `List[i64]`)".to_string()),
            span: lt_span.merge(gt_span),
            fixes: diag.one_fix(Fix(
                label: "replace `<...>` with `[...]`".to_string(),
                applicability: Applicability.MachineApplicable,
                edits: edits,
            )),
        ))
    }

    fn parse_module(inout self) -> Module {
        var parsed = List[Item].new()
        self.skip_newlines()
        while !self.at(TokenKind.Eof) {
            let at = self.pos
            self.item_errors = self.errors.len()
            match self.parse_item() {
                Ok(item) => {
                    parsed.push(move item)
                    if self.errors.len() == self.item_errors {
                        match self.expect_line_end("a declaration", "") {
                            Ok(_) => {}
                            Err(e) => self.record(move e)
                        }
                    }
                    self.skip_newlines()
                    if self.errors.len() == self.item_errors {
                        continue
                    }
                    // Its last `}` may be the wrong one.
                }
                Err(e) => {
                    self.record(move e)
                    if self.pos < at + 1 { self.pos = at + 1 }
                }
            }
            while !self.at(TokenKind.Eof) && !self.is_item(self.pos) {
                self.pos += 1
            }
        }
        Module(items: parsed)
    }
}
