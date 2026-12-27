// F-strings: `crates/ks_syntax/src/parser/fstr.rs`. The tokens of a placeholder go to the end of `Parser.inner`. In front
// of those of each f-string of the file stands a token `Comment` whose value is the token of the f-string in its part,
// so that `File.span` finds it.

use errors
use errors.Code
use errors.ErrorKind
use errors.ParseError
use errors.Report
use lexer
use lexer.Span
use lexer.Token
use lexer.TokenKind
use lexer.Tokens
use parser.Parser
use tree
use tree.INNER
use tree.NodeKind

comptime let PREFIX: Str = "invalid expression in f-string placeholder: "

// What an `FStrText` stands for, `raw`, is put behind `buf`.
pub fn unescaped(raw: Str, inout buf: String) {
    var chars = raw.chars()
    loop {
        match chars.next() {
            Some('\\') => buf.push(lexer.escape(chars.next().unwrap_or('\\')).unwrap_or('\\'))
            Some(c) => {
                // `{{` and `}}`.
                if c == '{' || c == '}' { let _ = chars.next() }
                buf.push(c)
            }
            None => return
        }
    }
}

// The text of an f-string without its escapes, but `\'` as it is: a placeholder may have the char `'\''`. The numbers are
// where each byte comes from, and the end.
fn unescape(text: Str, start: u32) -> Result[(String, List[u32]), Report] {
    var out = String.with_capacity(text.byte_len())
    var at = List[u32].with_capacity(text.byte_len() + 1)
    var chars = text.chars()
    var i = 0usize
    loop {
        let from = i
        var c = match chars.next() {
            Some(c) => c,
            None => break
        }
        i += lexer.char_len(c)
        if c == '\\' && text.as_bytes()[checked i] != 39u8 {
            let next = chars.next().unwrap()
            i += lexer.char_len(next)
            match lexer.escape(next) {
                Some(e) => { c = e }
                None => {
                    let e = lexer.unknown_escape(next, Span(start: start + from.wrapping_to_u32(), end: start + i.wrapping_to_u32()))
                    return Err(Report.new(Code.E0001, e.message.as_str(), None, e.span))
                }
            }
        }
        out.push(c)
        while at.len() < out.byte_len() { at.push(from.wrapping_to_u32()) }
    }
    at.push(text.byte_len().wrapping_to_u32())
    Ok((out, at))
}

// The `}` of the placeholder whose text starts at `from`, or the end of `bytes`, and the `:` in front of the format, or
// the same end.
fn find_close(bytes: Slice[u8], from: usize) -> (usize, usize) {
    var i = from
    var (depth, parens, brackets) = (1usize, 0usize, 0usize)
    var quote = 0u8
    var colon = bytes.len()
    while i < bytes.len() {
        let b = bytes[i]
        if quote != 0u8 {
            if b == 92u8 && bytes.len() - i > 1 { i += 1 } else if b == quote { quote = 0 }
            i += 1
            continue
        }
        match b {
            34u8 => { quote = b }
            39u8 => { quote = b }
            40u8 => { parens += 1 }
            41u8 => { if parens > 0 { parens -= 1 } }
            91u8 => { brackets += 1 }
            93u8 => { if brackets > 0 { brackets -= 1 } }
            123u8 => { depth += 1 }
            125u8 => {
                depth -= 1
                if depth == 0 { return (i, if colon < i { colon } else { i }) }
            }
            58u8 => { if depth == 1 && parens == 0 && brackets == 0 && colon == bytes.len() { colon = i } }
            _ => {}
        }
        i += 1
    }
    (i, i)
}

fn is_digit(c: char) -> bool { c >= '0' && c <= '9' }

fn align_of(c: char) -> u32 {
    match c {
        '<' => 1,
        '>' => 2,
        '^' => 3,
        _ => 0,
    }
}

// The digits from `i` on, as a number, and their end.
fn read_digits(chars: Slice[char], from: usize, what: Str, place: Span) -> Result[(u64, usize), Report] {
    var i = from
    var text = String.new()
    while i < chars.len() && is_digit(chars[i]) {
        text.push(chars[i])
        i += 1
    }
    match text.try_parse_usize() {
        Some(n) => Ok((n.to_u64(), i)),
        None => Err(Report.new(Code.E0027, f"invalid {what} `{text}` in format specifier".to_string().as_str(), None, place)),
    }
}

// The numbers of a `FStrFormat` from `[[fill]align][0][width][.precision][?|x|X|b]`.
fn parse_format(raw: Str, place: Span) -> Result[Array[u32, 6], Report] {
    let chars: List[char] = raw.chars().collect()
    let at = fn(i: usize) => if i < chars.len() { chars[i] } else { '\0' }
    var (flags, fill, width, precision, i) = (0u32, ' ', 0u64, 0u64, 0usize)
    if align_of(at(1)) != 0 {
        fill = at(0)
        flags = align_of(at(1))
        i = 2
    } else if align_of(at(0)) != 0 {
        flags = align_of(at(0))
        i = 1
    }
    // `0` in front of the width.
    if at(i) == '0' && is_digit(at(i + 1)) {
        fill = '0'
        if flags == 0 { flags = 2 }
        i += 1
    }
    if is_digit(at(i)) {
        let (n, end) = read_digits(chars[..], i, "width", place)?
        width = n
        i = end
        flags = flags | tree.HAS_WIDTH
    }
    if at(i) == '.' {
        i += 1
        if !is_digit(at(i)) {
            return Err(Report.new(
                Code.E0027, "expected precision digits after `.` in format specifier",
                Some("write e.g. `{x:.2}` for 2 decimal places".to_string()), place,
            ))
        }
        let (n, end) = read_digits(chars[..], i, "precision", place)?
        precision = n
        i = end
        flags = flags | tree.HAS_PRECISION
    }
    if i < chars.len() {
        let kind = match chars[i] {
            '?' => tree.DEBUG,
            'x' => tree.LOWER_HEX,
            'X' => tree.UPPER_HEX,
            'b' => tree.BINARY,
            other => return Err(Report.new(
                Code.E0027, f"unknown format specifier `{other}`".to_string().as_str(),
                Some("supported specifiers are `?` (Debug), `x`/`X` (hex), `b` (binary), width/alignment (`<`/`>`/`^`), and `.precision`".to_string()),
                place,
            ))
        }
        flags = flags | kind
        i += 1
    }
    if i < chars.len() {
        return Err(Report.new(Code.E0027, f"unexpected trailing characters in format specifier `:{raw}`".to_string().as_str(), None, place))
    }
    Ok([
        flags, fill.to_u32(), width.wrapping_to_u32(), (width >> 32).wrapping_to_u32(), precision.wrapping_to_u32(),
        (precision >> 32).wrapping_to_u32(),
    ])
}

// Where the bytes of a text are in the source: `start` is that of its first, and `at` where each comes from, or empty if
// there is no escape in it.
type Places {
    start: u32,
    at: List[u32],
}

impl Places {
    fn offset(self, i: usize) -> u32 {
        if self.at.is_empty() { i.wrapping_to_u32() } else { self.at[checked i] }
    }

    fn of(self, i: usize) -> u32 { self.start + self.offset(i) }
}

// Moves the tokens from `first` on, of the text from `from` on, to their places.
fn place_tokens(inout tokens: Tokens, first: usize, from: usize, text: Str, places: Places) {
    for i in first..tokens.list.len() {
        let t = tokens.list[checked i]
        let start = from + t.start.to_usize()
        tokens.list[checked i].start = places.of(start)
        let at = t.value.to_usize()
        match t.kind {
            TokenKind.Ident => {}
            TokenKind.IntLit => { tokens.ints[checked at].end = places.of(from + tokens.ints[checked at].end.to_usize()) }
            TokenKind.FloatLit => { tokens.floats[checked at].end = places.of(from + tokens.floats[checked at].end.to_usize()) }
            TokenKind.CharLit => { tokens.chars[checked at].end = places.of(from + tokens.chars[checked at].end.to_usize()) }
            TokenKind.StrLit => place_str(&tokens, at, from, text, places)
            TokenKind.FStrLit => place_str(&tokens, at, from, text, places)
            _ => { tokens.list[checked i].value = places.of(start + at) - places.of(start) }
        }
    }
}

// The text that was lexed is not kept, so a string of it is copied.
fn place_str(inout tokens: Tokens, at: usize, from: usize, text: Str, places: Places) {
    var lit = tokens.strs[checked at]
    lit.end = places.of(from + lit.end.to_usize())
    if !lit.is_unescaped {
        let start = tokens.text.byte_len()
        tokens.text.push_str(text[checked lit.from.to_usize()..lit.to.to_usize()])
        lit.from = start.wrapping_to_u32()
        lit.to = tokens.text.byte_len().wrapping_to_u32()
        lit.is_unescaped = true
    }
    tokens.strs[checked at] = lit
}

impl Parser {
    // The f-string that is the next token.
    pub fn parse_fstr(inout self) -> Result[u32, ParseError] {
        let token = self.pos
        let lit = self.tokens.strs[checked self.value().to_usize()]
        let start = self.tokens.list[checked token].start
        self.bump()
        let next = self.pos
        let if_end = self.if_end
        let place = self.token_place(token)
        let from = self.waiting.len()
        let parsed = if self.is_inner {
            // Its text is among what is written to now.
            let text = self.tokens.str_text(lit, "").to_string()
            self.parse_fstr_text(text.as_str(), place, start + 2)
        } else {
            var src = String.new()
            swap(&src, &self.src)
            swap(&self.tokens, &self.inner)
            let base = self.part.token
            self.part.token = self.part.inner.wrapping_sub(INNER)
            self.is_inner = true
            self.origin = start
            self.tokens.list.push(Token(kind: TokenKind.Comment, start: 0, value: place))
            let parsed = self.parse_fstr_text(src.as_str()[checked lit.from.to_usize()..lit.to.to_usize()], place, 2)
            self.is_inner = false
            self.part.token = base
            swap(&self.tokens, &self.inner)
            swap(&src, &self.src)
            parsed
        }
        self.pos = next
        self.if_end = if_end
        match parsed {
            Ok(_) => {
                let (at, count) = (self.extra_place(), self.count_from(from))
                self.take_list(from)
                Ok(self.add_placed(NodeKind.FStr, place, at, count))
            }
            Err(report) => {
                self.waiting.truncate(from)
                self.ready.push(move report)
                Err(self.error(ErrorKind.Ready, token, self.ready.len() - 1))
            }
        }
    }

    // A node of the f-string at `place`.
    fn add_placed(inout self, kind: NodeKind, place: u32, a: u32, b: u32) -> u32 {
        let token = self.part.token.wrapping_add(place).to_usize()
        self.add(kind, token, token, a, b)
    }

    // Puts the nodes of what is between the quotes in `waiting`. `place` is the token of the f-string, `start` where the
    // text starts, counted from `origin`.
    fn parse_fstr_text(inout self, text: Str, place: u32, start: u32) -> Result[(), Report] {
        if !text.contains("\\") {
            return self.parse_pieces(text, place, Places(start: start, at: List.new()))
        }
        let (raw, at) = unescape(text, self.origin + start)?
        self.parse_pieces(raw.as_str(), place, Places(start: start, at: at))
    }

    fn parse_pieces(inout self, raw: Str, place: u32, places: Places) -> Result[(), Report] {
        let bytes = raw.as_bytes()
        var (i, text_from) = (0usize, 0usize)
        let origin = self.origin
        let span = fn(from: usize, to: usize) => Span(start: origin + places.of(from), end: origin + places.of(to))
        loop {
            while i < bytes.len() && bytes[i] != 123u8 && bytes[i] != 125u8 { i += 1 }
            let is_twice = i + 1 < bytes.len() && bytes[i + 1] == bytes[i]
            if is_twice {
                i += 2
                continue
            }
            let is_end = i >= bytes.len()
            if !is_end && bytes[checked i] == 125u8 {
                return Err(Report.new(
                    Code.E0027, "unmatched `}` in f-string", Some("escape a literal closing brace as `}}`".to_string()), span(i, i + 1),
                ))
            }
            if i > text_from {
                let id = self.add_placed(NodeKind.FStrText, place, places.offset(text_from), places.offset(i))
                self.waiting.push(id)
            }
            if is_end { return Ok(()) }
            let open = i
            let (close, colon) = find_close(bytes, open + 1)
            if close >= bytes.len() {
                return Err(Report.new(
                    Code.E0027, "unclosed `{` in f-string",
                    Some("close the placeholder with `}` or escape a literal brace as `{{`".to_string()), span(open, open + 1),
                ))
            }
            let untrimmed = raw[checked open + 1..colon]
            let code = untrimmed.trim()
            if code.is_empty() {
                return Err(Report.new(
                    Code.E0027, "empty placeholder `{}` in f-string",
                    Some("put an expression inside `{...}`, e.g. `f\"{x}\"`".to_string()), span(open, close + 1),
                ))
            }
            let value = self.parse_placeholder(code, colon - untrimmed.trim_start().byte_len(), places)?
            let format = if colon < close { Some(parse_format(raw[checked colon + 1..close], span(open, close + 1))?) } else { None }
            let at = self.extra_place()
            self.tree.extra.push(places.offset(open))
            self.tree.extra.push(places.offset(close + 1))
            var kind = NodeKind.FStrValue
            match format {
                Some(numbers) => {
                    kind = NodeKind.FStrFormat
                    for n in numbers[..] { self.tree.extra.push(n) }
                }
                None => {}
            }
            let id = self.add_placed(kind, place, value, at)
            self.waiting.push(id)
            i = close + 1
            text_from = i
        }
    }

    // The expression `code`, which starts at byte `from` of the text.
    fn parse_placeholder(inout self, code: Str, from: usize, places: Places) -> Result[u32, Report] {
        let first = self.tokens.list.len()
        lexer.lex_into(code, &self.tokens, &self.names)
        if !self.tokens.errors.is_empty() {
            let e = self.tokens.errors[checked 0].span
            let message = f"{PREFIX}{self.tokens.errors[checked 0].message}".to_string()
            self.tokens.errors.clear()
            let span = Span(
                start: self.origin + places.of(from + e.start.to_usize()), end: self.origin + places.of(from + e.end.to_usize()),
            )
            return Err(Report.new(Code.E0027, message.as_str(), None, span))
        }
        place_tokens(&self.tokens, first, from, code, places)
        self.pos = first
        match self.parse_expr() {
            Ok(value) => {
                self.skip_newlines()
                if self.at(TokenKind.Eof) { return Ok(value) }
                var found = String.new()
                errors.push_token(self.tokens, self.pos, "", self.names, &found)
                let span = self.tokens.span(self.pos, self.pos, "", self.names)
                Err(Report.new(
                    Code.E0027, f"unexpected trailing token `{found}` in f-string placeholder".to_string().as_str(), None,
                    Span(start: self.origin + span.start, end: self.origin + span.end),
                ))
            }
            Err(e) => {
                let is_ready = e.kind == ErrorKind.Ready
                let r = self.take_report(e)
                let start = if is_ready { 0u32 } else { self.origin }
                let message = f"{PREFIX}{r.message}".to_string()
                let span = Span(start: start + r.span.start, end: start + r.span.end)
                Err(Report(code: Code.E0027, message: message, hint: r.hint, span: span, fixes: List.new()))
            }
        }
    }

    // The error `e` as it is shown, of one that is not looked at again.
    pub fn take_report(inout self, e: ParseError) -> Report {
        if e.kind != ErrorKind.Ready {
            return errors.report(e, self.tokens, self.src.as_str(), self.names)
        }
        var report = Report.new(Code.E0027, "", None, Span(start: 0, end: 0))
        swap(&report, &self.ready[checked e.last.to_usize()])
        report
    }
}
