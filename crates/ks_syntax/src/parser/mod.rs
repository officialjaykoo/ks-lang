mod exprs;
mod fstr;
mod items;
mod patterns;
mod types;

pub use fstr::placeholder_expr;
use fstr::Places;

use crate::ast::Module;
use crate::diag::{Applicability, Fix, TextEdit};
use crate::lexer::{lex_all, LexError, Span, Token, TokenKind};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    pub fixes: Vec<Fix>,
}

/// The first error only. See [`parse_all`].
pub fn parse(src: &str) -> Result<Module, ParseError> {
    let (module, errors) = parse_all(src);
    errors.into_iter().next().map_or(Ok(module), Err)
}

/// Parses the items in `start..end` of `src`. The places in them count from `origin`, where `src` starts.
pub fn parse_part(src: &str, start: usize, end: usize, origin: usize) -> Result<Module, ParseError> {
    let (mut tokens, lex_errors) = lex_all(&src[start..end]);
    let from = origin + start;
    for t in &mut tokens {
        t.span = Span::new(from + t.span.start, from + t.span.end);
    }
    if let Some(e) = lex_errors.first() {
        let span = Span::new(from + e.span.start, from + e.span.end);
        return Err(lex_error(src, &LexError { message: e.message.clone(), span }));
    }
    let mut parser = Parser { tokens, pos: 0, origin, src, places: Places::default(), recovers: true, errors: Vec::new(), item_errors: 0, unwinding: false, if_end: usize::MAX };
    let module = parser.parse_module();
    parser.errors.into_iter().next().map_or(Ok(module), Err)
}

/// Parses all of `src`, and gives every error in the order of the source. What has an error is not
/// in the module: it goes on at the next statement, method or item.
pub fn parse_all(src: &str) -> (Module, Vec<ParseError>) {
    let (tokens, lex_errors) = lex_all(src);
    if let Some(quote) = lex_errors.iter().find(|e| src[e.span.start..].starts_with('"')) {
        // Without its other quote, all text after some place is read the wrong way around.
        return (Module { items: Vec::new() }, vec![lex_error(src, quote)]);
    }
    let mut parser = Parser { tokens, pos: 0, src, origin: 0, places: Places::default(), recovers: true, errors: Vec::new(), item_errors: 0, unwinding: false, if_end: usize::MAX };
    let module = parser.parse_module();
    let mut errors = parser.errors;
    if !lex_errors.is_empty() {
        // The parser may stop at what the lexer left out.
        let same_line = |a: usize, b: usize| !src[a.min(b)..a.max(b)].contains('\n');
        let is_semicolon = |e: &LexError| src[e.span.start..].starts_with(';');
        errors.retain(|p| !lex_errors.iter().any(|l| !is_semicolon(l) && same_line(l.span.start, p.span.start)));
        errors.retain(|p| !lex_errors.iter().any(|l| l.span.start == p.span.start));
        errors.extend(lex_errors.iter().map(|e| lex_error(src, e)));
    }
    errors.sort_by_key(|e| (e.span.start, e.span.end));
    errors.dedup_by_key(|e| e.span.start);
    (module, errors)
}

fn lex_error(src: &str, e: &LexError) -> ParseError {
    if src.get(e.span.start..e.span.end) == Some(";") {
        ParseError {
            code: "E0039",
            message: "semicolons `;` are not used in KS-Lang".into(),
            hint: Some("KS-Lang terminates statements with newlines; remove `;`".into()),
            span: e.span,
            fixes: vec![Fix::single("remove `;`", Applicability::MachineApplicable, e.span, "")],
        }
    } else {
        ParseError { code: "E0001", message: e.message.clone(), hint: None, span: e.span, fixes: Vec::new() }
    }
}

pub(super) struct Parser<'a> {
    pub(super) tokens: Vec<Token>,
    pub(super) pos: usize,
    src: &'a str,
    /// The place where `src` starts.
    origin: usize,
    /// Where the text of the tokens is in the source, if they are of an f-string.
    places: Places<'a>,
    /// Goes on after an error, which is then in `errors`.
    recovers: bool,
    errors: Vec<ParseError>,
    /// The length of `errors` at the start of the item.
    item_errors: usize,
    /// An item starts inside of a block: all blocks up to the item around them end here.
    unwinding: bool,
    /// The end of the last `if` without `else`.
    if_end: usize,
}

impl<'a> Parser<'a> {
    /// A parser for one expression of an f-string, which stops at the first error.
    pub(super) fn for_expr(tokens: Vec<Token>, places: Places<'a>) -> Self {
        Parser { tokens, pos: 0, src: "", origin: 0, places, recovers: false, errors: Vec::new(), item_errors: 0, unwinding: false, if_end: usize::MAX }
    }

    /// A state for [`Parser::go_back`].
    pub(super) fn here(&self) -> (usize, usize) {
        (self.pos, self.errors.len())
    }

    pub(super) fn go_back(&mut self, (pos, errors): (usize, usize)) {
        self.pos = pos;
        self.errors.truncate(errors);
        self.unwinding = false;
    }

    /// The source between two places, if there is any.
    pub(super) fn text(&self, from: usize, to: usize) -> Option<&'a str> {
        self.src.get(from.checked_sub(self.origin)?..to.checked_sub(self.origin)?)
    }

    fn record(&mut self, e: ParseError) {
        // After another error, brackets that do not match say nothing new.
        let rest = &self.src[e.span.start - self.origin..];
        let is_bracket = self.unwinding
            || rest.is_empty()
            || [")", "]", "}", "=>", "else"].iter().any(|t| rest.starts_with(t))
            || [")", "]", "}", "{", "("].iter().any(|t| e.message.starts_with(&format!("expected `{t}`")))
            || e.message.starts_with("expected pattern");
        if !is_bracket || self.errors.len() == self.item_errors {
            self.errors.push(e);
        }
        self.unwinding = false;
    }

    fn kind_at(&self, i: usize) -> &TokenKind {
        &self.tokens[i.min(self.tokens.len() - 1)].kind
    }

    /// If a function, type, impl or the like starts at token `i`, which no statement does.
    fn declares(&self, i: usize) -> bool {
        match self.kind_at(i) {
            TokenKind::Fn => matches!(self.kind_at(i + 1), TokenKind::Ident(_)),
            TokenKind::Unsafe => matches!(self.kind_at(i + 1), TokenKind::Fn | TokenKind::Impl),
            TokenKind::Pub | TokenKind::Type | TokenKind::Enum | TokenKind::Impl | TokenKind::Trait | TokenKind::Use => true,
            // Loops have attributes too.
            TokenKind::At => {
                let mut next = i + 2;
                if matches!(self.kind_at(next), TokenKind::LParen) {
                    while !matches!(self.kind_at(next), TokenKind::RParen | TokenKind::Eof) {
                        next += 1;
                    }
                    next += 1;
                }
                while matches!(self.kind_at(next), TokenKind::Nl) {
                    next += 1;
                }
                self.declares(next)
            }
            _ => false,
        }
    }

    /// If an item starts at token `i`, at the start of a line. Those in a block are indented.
    fn is_item(&self, i: usize) -> bool {
        let start = self.tokens[i].span.start;
        (self.declares(i) || matches!(self.kind_at(i), TokenKind::Extern | TokenKind::Comptime))
            && (start == self.origin || self.src.as_bytes()[start - self.origin - 1] == b'\n')
    }

    fn is_first_in_line(&self) -> bool {
        let before = self.tokens[self.pos - 1].span.end;
        self.text(before, self.peek().span.start).is_some_and(|t| t.contains('\n'))
    }

    /// What was parsed before this, `what`, ends at the end of its line, or before a `}`.
    pub(super) fn expect_line_end(&self, what: &str, or: &str) -> Result<(), ParseError> {
        let next = self.peek();
        // Between `(` and `)`, a new line is no token.
        if matches!(next.kind, TokenKind::Nl | TokenKind::RBrace | TokenKind::Eof)
            || matches!(self.kind_at(self.pos - 1), TokenKind::Nl)
            || !self.src.is_empty() && self.is_first_in_line()
        {
            return Ok(());
        }
        Err(ParseError {
            code: "E0050",
            message: format!("expected a new line{or} after {what}, found `{:?}`", next.kind),
            hint: Some("two things side by side on one line: an operator, a `,` or a `(` may be missing, or the second one belongs on its own line".into()),
            span: next.span,
            fixes: Vec::new(),
        })
    }

    /// The error for an item that starts inside of a block.
    pub(super) fn check_block_end(&mut self) -> Result<(), ParseError> {
        if !self.recovers || !self.declares(self.pos) {
            return Ok(());
        }
        self.unwinding = true;
        let tok = self.peek();
        Err(ParseError {
            code: "E0002",
            message: format!("expected `}}`, found `{:?}`", tok.kind),
            hint: Some("a `}` is missing before this; functions and types cannot be declared in a block".into()),
            span: tok.span,
            fixes: Vec::new(),
        })
    }

    /// After an error in the statement at token `at`, goes to the end of its line, or of the block.
    pub(super) fn recover_stmt(&mut self, at: usize, e: ParseError) -> Result<(), ParseError> {
        if !self.recovers || self.unwinding {
            return Err(e);
        }
        self.record(e);
        let error = self.pos;
        self.pos = at;
        let mut depth = 0usize;
        loop {
            match self.peek().kind {
                TokenKind::Eof => return Ok(()),
                TokenKind::RBrace if depth == 0 => return Ok(()),
                TokenKind::Nl if depth == 0 && self.pos >= error => return Ok(()),
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => depth -= 1,
                _ if self.pos > at && self.is_item(self.pos) => return Ok(()),
                _ => {}
            }
            self.pos += 1;
        }
    }

    /// The error for an item that a method cannot be, inside of an impl or trait.
    pub(super) fn check_impl_end(&mut self) -> Result<(), ParseError> {
        match self.peek().kind {
            TokenKind::Impl | TokenKind::Trait | TokenKind::Enum | TokenKind::Use => self.check_block_end(),
            _ => Ok(()),
        }
    }

    /// After an error in the method at token `at`, goes to the next one, or to the end of the impl.
    pub(super) fn recover_method(&mut self, at: usize, e: ParseError) -> Result<(), ParseError> {
        if !self.recovers || self.unwinding && self.is_item(self.pos) {
            return Err(e);
        }
        if self.unwinding {
            self.record(e);
            return Ok(());
        }
        if self.declares(at) || self.errors.len() == self.item_errors {
            self.record(e);
        }
        self.pos = at;
        let mut depth = 0usize;
        loop {
            match self.peek().kind {
                TokenKind::Eof => return Ok(()),
                TokenKind::RBrace if depth == 0 => return Ok(()),
                TokenKind::LBrace => depth += 1,
                TokenKind::RBrace => depth -= 1,
                _ if self.pos > at && self.declares(self.pos) && (depth == 0 && self.is_first_in_line() || self.is_item(self.pos)) => {
                    return Ok(());
                }
                _ => {}
            }
            self.pos += 1;
        }
    }

    pub(super) fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    pub(super) fn peek_at(&self, offset: usize) -> &Token {
        &self.tokens[(self.pos + offset).min(self.tokens.len() - 1)]
    }

    pub(super) fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    pub(super) fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokenKind::Nl) {
            self.bump();
        }
    }

    pub(super) fn eat(&mut self, expected: &TokenKind) -> bool {
        if &self.peek().kind == expected {
            self.bump();
            true
        } else {
            false
        }
    }

    pub(super) fn expect(&mut self, expected: TokenKind, label: &str) -> Result<Span, ParseError> {
        let tok = self.peek().clone();
        if tok.kind == expected {
            self.bump();
            Ok(tok.span)
        } else {
            Err(ParseError {
                code: "E0002",
                message: format!("expected {label}, found `{:?}`", tok.kind),
                hint: None,
                span: tok.span,
                fixes: Vec::new(),
            })
        }
    }

    /// The name of something that the program declares, or that it can have declared.
    pub(super) fn expect_ident(&mut self) -> Result<(String, Span), ParseError> {
        match self.peek().kind.reserved_word() {
            None => self.expect_name(),
            Some(_) => Err(self.no_name()),
        }
    }

    /// Like [`expect_ident`](Self::expect_ident), but also `self`: for parameters and captures.
    pub(super) fn expect_ident_or_self(&mut self) -> Result<(String, Span), ParseError> {
        match self.peek().kind.reserved_word() {
            None | Some("self") => self.expect_name(),
            Some(_) => Err(self.no_name()),
        }
    }

    /// The name after a `.`, which may also be a word like `select`, as in `mask.select(a, b)`.
    pub(super) fn expect_name(&mut self) -> Result<(String, Span), ParseError> {
        let tok = self.peek().clone();
        let TokenKind::Ident(name) = tok.kind else {
            return Err(self.no_name());
        };
        self.bump();
        Ok((name, tok.span))
    }

    /// The error for a token where a name is expected.
    pub(super) fn no_name(&self) -> ParseError {
        let tok = self.peek();
        let word = tok.kind.reserved_word();
        ParseError {
            code: "E0002",
            message: match word {
                Some(word) => format!("expected identifier, found `{word}`"),
                None => format!("expected identifier, found `{:?}`", tok.kind),
            },
            hint: word.map(|word| format!("`{word}` is a reserved word of KS-Lang; use another name")),
            span: tok.span,
            fixes: Vec::new(),
        }
    }

    /// If a `{` comes next, on this line or another one.
    pub(super) fn at_brace(&self) -> bool {
        let next = (0..).find(|i| !matches!(self.peek_at(*i).kind, TokenKind::Nl)).unwrap_or(0);
        self.peek_at(next).kind == TokenKind::LBrace
    }

    /// The `{` of a construct, which is on the line of the token before it (SPEC §2). On another line it is
    /// an error, but the parser goes on, so that `ksc fix` can move every one at once.
    pub(super) fn open_brace(&mut self) -> Result<Span, ParseError> {
        if !self.at_brace() {
            return self.expect(TokenKind::LBrace, "`{`");
        }
        let before = (0..self.pos).rev().map(|i| &self.tokens[i]).find(|t| t.kind != TokenKind::Nl);
        let end = before.map_or(self.origin, |t| t.span.end);
        self.skip_newlines();
        let brace = self.expect(TokenKind::LBrace, "`{`")?;
        let gap = self.text(end, brace.start).unwrap_or("");
        if gap.contains('\n') {
            let edit = |span, replacement: &str| TextEdit { span, replacement: replacement.into(), label: "move the `{`".into() };
            let edits = if gap.trim().is_empty() {
                vec![edit(Span::new(end, brace.start), " ")]
            } else {
                // A comment is in between.
                vec![edit(Span::new(end, end), " {"), edit(brace, "")]
            };
            let e = ParseError {
                code: "E0002",
                message: "a `{` must be on the line of what it opens".into(),
                hint: Some("move the `{` to the end of the line before it".into()),
                span: brace,
                fixes: vec![Fix { label: "move the `{` to the end of the line before it".into(), applicability: Applicability::MachineApplicable, edits }],
            };
            if !self.recovers {
                return Err(e);
            }
            self.errors.push(e);
        }
        Ok(brace)
    }

    /// Recognizes Rust `::` path separator and returns an `E0039` diagnostic with a fix to `.`.
    pub(super) fn check_rust_double_colon(&self) -> Result<(), ParseError> {
        if matches!(self.peek().kind, TokenKind::Colon)
            && matches!(self.peek_at(1).kind, TokenKind::Colon)
            && self.peek().span.end == self.peek_at(1).span.start
        {
            let full = self.peek().span.merge(self.peek_at(1).span);
            return Err(ParseError {
                code: "E0039",
                message: "Rust path separator `::` is written `.` in KS-Lang".into(),
                hint: Some("replace `::` with `.`".into()),
                span: full,
                fixes: vec![Fix::single(
                    "replace `::` with `.`",
                    Applicability::MachineApplicable,
                    full,
                    ".",
                )],
            });
        }
        Ok(())
    }

    /// Recognizes Rust `<T, ...>` angle-bracket generics starting at `lt_idx`.
    /// When `require_expr_follow` is true (expression position), only matches if the closing `>`
    /// is followed by `.`, `(`, or `:` so valid `<` comparisons are never misclassified.
    /// Restricts interior tokens to type-argument syntax so expressions like `A < x || y > (z + 1)`
    /// are never misidentified as generics.
    pub(super) fn rust_angle_generics_error(
        &self,
        lt_idx: usize,
        require_expr_follow: bool,
    ) -> Option<ParseError> {
        if !matches!(self.tokens.get(lt_idx).map(|t| &t.kind), Some(TokenKind::Lt)) {
            return None;
        }
        let lt_span = self.tokens[lt_idx].span;
        let mut depth_angle = 1usize;
        let mut depth_brack = 0usize;
        let mut depth_paren = 0usize;
        let mut i = lt_idx + 1;
        while i < self.tokens.len() {
            let tok = &self.tokens[i];
            match &tok.kind {
                TokenKind::Lt => depth_angle += 1,
                TokenKind::Gt | TokenKind::Shr => {
                    let close_count = if matches!(tok.kind, TokenKind::Shr) { 2 } else { 1 };
                    if close_count > depth_angle {
                        return None;
                    }
                    depth_angle -= close_count;
                    if depth_angle == 0 {
                        let gt_span = if close_count == 2 {
                            // `>>` closes both inner and outer generics; replace the outer `>` first.
                            Span::new(tok.span.start + 1, tok.span.end)
                        } else {
                            tok.span
                        };
                        if require_expr_follow {
                            let next = self.tokens.get(i + 1).map(|t| &t.kind);
                            let ok_follow = matches!(
                                next,
                                Some(TokenKind::Dot | TokenKind::LParen | TokenKind::Colon)
                            );
                            if !ok_follow {
                                return None;
                            }
                        }
                        let full = lt_span.merge(gt_span);
                        return Some(ParseError {
                            code: "E0039",
                            message: "Rust angle-bracket generics `<...>` are written `[...]` in KS-Lang".into(),
                            hint: Some("replace `<...>` with `[...]` (e.g. `List[i64]`)".into()),
                            span: full,
                            fixes: vec![Fix {
                                label: "replace `<...>` with `[...]`".into(),
                                applicability: Applicability::MachineApplicable,
                                edits: vec![
                                    TextEdit {
                                        span: lt_span,
                                        replacement: "[".into(),
                                        label: "replace `<` with `[`".into(),
                                    },
                                    TextEdit {
                                        span: gt_span,
                                        replacement: "]".into(),
                                        label: "replace `>` with `]`".into(),
                                    },
                                ],
                            }],
                        });
                    }
                }
                TokenKind::LBracket => depth_brack += 1,
                TokenKind::RBracket => {
                    if depth_brack == 0 {
                        return None;
                    }
                    depth_brack -= 1;
                }
                TokenKind::LParen => depth_paren += 1,
                TokenKind::RParen => {
                    if depth_paren == 0 {
                        return None;
                    }
                    depth_paren -= 1;
                }
                TokenKind::Ident(_)
                | TokenKind::Dot
                | TokenKind::Comma
                | TokenKind::Star
                | TokenKind::IntLit(_, _)
                | TokenKind::StrLit(_)
                | TokenKind::Fn
                | TokenKind::Extern
                | TokenKind::Arrow => {}
                _ => return None,
            }
            i += 1;
        }
        None
    }

    fn parse_module(&mut self) -> Module {
        let mut items = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek().kind, TokenKind::Eof) {
            let at = self.pos;
            self.item_errors = self.errors.len();
            match self.parse_item() {
                Ok(item) => {
                    items.push(item);
                    if self.errors.len() == self.item_errors
                        && let Err(e) = self.expect_line_end("a declaration", "")
                    {
                        self.record(e);
                    }
                    self.skip_newlines();
                    if self.errors.len() == self.item_errors {
                        continue;
                    }
                    // Its last `}` may be the wrong one.
                }
                Err(e) => {
                    self.record(e);
                    self.pos = self.pos.max(at + 1);
                }
            }
            while !matches!(self.peek().kind, TokenKind::Eof) && !self.is_item(self.pos) {
                self.pos += 1;
            }
        }
        Module { items }
    }
}
