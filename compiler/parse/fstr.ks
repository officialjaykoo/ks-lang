// F-strings: `crates/ks_syntax/src/parser/fstr.rs`. The tokens of a placeholder go to the end of `Parser.inner`. In front
// of those of each f-string of the file stands a token `Comment` whose value is the token of the f-string in its part,
// so that `File.span` finds it.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use parse.lexer
use parse.lexer.Token
use parse.lexer.TokenKind
use parse.lexer.Tokens
use parse.parser.Parser
use parse.syntax_errors
use parse.syntax_errors.ErrorKind
use parse.syntax_errors.ParseError
use parse.tree
use parse.tree.INNER
use parse.tree.NodeKind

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

// A `\c` that there is not, and where in the text.
type WrongEscape {
    c: char,
    from: usize,
    to: usize,
}

// The text of an f-string without its escapes, but `\'` as it is: a placeholder may have the char `'\''`. The numbers are
// where each byte comes from, and the end.
fn unescape(text: Str) -> Result[(String, List[u32]), WrongEscape] {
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
                None => return Err(WrongEscape(c: next, from: from, to: i))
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

// Where the bytes of the text of an f-string, without its escapes, are in the source, counted from `Parser.origin`.
pub type Places {
    // The place of the first byte.
    start: u32,
    // Where each byte and the end come from in the text with its escapes, or empty if it has none.
    at: List[u32],
    // Their places, if that text is itself in one that had escapes. Empty if they are `start` and what `at` says.
    nested: List[u32],
}

impl Places {
    // Those of a text that starts at `Parser.origin` and is as it is in the source.
    pub fn of_file() -> Places { Places(start: 0, at: List.new(), nested: List.new()) }

    fn offset(self, i: usize) -> u32 {
        if self.at.is_empty() { i.wrapping_to_u32() } else { self.at[checked i] }
    }

    fn of(self, i: usize) -> u32 {
        if self.nested.is_empty() { self.start + self.offset(i) } else { self.nested[checked i] }
    }

    // The byte at `place`, which is the start of a token.
    fn find(self, place: u32) -> usize {
        // The places go up, and a token is never nearer to the start in the source than in the text.
        var (low, high) = (0usize, (place - self.start).to_usize())
        while low < high {
            let mid = low + (high - low) / 2
            if self.of_or_end(mid) < place { low = mid + 1 } else { high = mid }
        }
        low
    }

    // Like `of`, and behind the end the highest number.
    fn of_or_end(self, i: usize) -> u32 {
        let count = if self.nested.is_empty() { self.at.len() } else { self.nested.len() }
        if count > 0 && i >= count { !0u32 } else { self.of(i) }
    }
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
            let first = self.places.find(start) + 2
            self.parse_fstr_text(text.as_str(), place, start, first)
        } else {
            var src = String.new()
            swap(&src, &self.src)
            swap(&self.tokens, &self.inner)
            let base = self.part.token
            self.part.token = self.part.inner.wrapping_sub(INNER)
            self.is_inner = true
            self.origin = start
            self.tokens.list.push(Token(kind: TokenKind.Comment, start: 0, value: place))
            let parsed = self.parse_fstr_text(src.as_str()[checked lit.from.to_usize()..lit.to.to_usize()], place, 0, 2)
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

    // Puts the nodes of what is between the quotes in `waiting`. `place` is the token of the f-string, which starts at
    // `start`, and `first` the byte of the text at `places` that its own one starts with.
    fn parse_fstr_text(inout self, text: Str, place: u32, start: u32, first: usize) -> Result[(), Report] {
        var raw = String.new()
        var places = Places(start: self.places.of(first), at: List.new(), nested: List.new())
        let has_escape = text.contains("\\")
        if has_escape {
            match unescape(text) {
                Ok(found) => {
                    raw = found.0
                    places.at = found.1
                }
                Err(e) => {
                    let wrong = lexer.unknown_escape(e.c, self.span_of(first + e.from, first + e.to))
                    return Err(Report.new(Code.E0001, wrong.message.as_str(), None, wrong.span))
                }
            }
        }
        let text = if has_escape { raw.as_str() } else { text }
        if !self.places.at.is_empty() || !self.places.nested.is_empty() {
            for i in 0..text.byte_len() + 1 { places.nested.push(self.places.of(first + places.offset(i).to_usize())) }
        }
        swap(&self.places, &places)
        let parsed = self.parse_pieces(text, place, start)
        swap(&self.places, &places)
        parsed
    }

    // Where the bytes `from..to` of the text at `places` are in the file.
    fn span_of(self, from: usize, to: usize) -> Span {
        Span(start: self.origin + self.places.of(from), end: self.origin + self.places.of(to))
    }

    fn parse_pieces(inout self, raw: Str, place: u32, start: u32) -> Result[(), Report] {
        let bytes = raw.as_bytes()
        var (i, text_from) = (0usize, 0usize)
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
                    Code.E0027, "unmatched `}` in f-string", Some("escape a literal closing brace as `}}`".to_string()), self.span_of(i, i + 1),
                ))
            }
            if i > text_from {
                let id = self.add_placed(NodeKind.FStrText, place, self.places.offset(text_from), self.places.offset(i))
                self.waiting.push(id)
            }
            if is_end { return Ok(()) }
            let open = i
            let (close, colon) = find_close(bytes, open + 1)
            if close >= bytes.len() {
                return Err(Report.new(
                    Code.E0027, "unclosed `{` in f-string",
                    Some("close the placeholder with `}` or escape a literal brace as `{{`".to_string()), self.span_of(open, open + 1),
                ))
            }
            let untrimmed = raw[checked open + 1..colon]
            let code = untrimmed.trim()
            if code.is_empty() {
                return Err(Report.new(
                    Code.E0027, "empty placeholder `{}` in f-string",
                    Some("put an expression inside `{...}`, e.g. `f\"{x}\"`".to_string()), self.span_of(open, close + 1),
                ))
            }
            let value = self.parse_placeholder(code, colon - untrimmed.trim_start().byte_len())?
            let format = if colon < close { Some(parse_format(raw[checked colon + 1..close], self.span_of(open, close + 1))?) } else { None }
            let at = self.extra_place()
            self.tree.extra.push(self.places.of(open) - start)
            self.tree.extra.push(self.places.of(close + 1) - start)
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
    fn parse_placeholder(inout self, code: Str, from: usize) -> Result[u32, Report] {
        let first = self.tokens.list.len()
        lexer.lex_into(code, &self.tokens, &self.names)
        if !self.tokens.errors.is_empty() {
            let e = self.tokens.errors[checked 0].span
            let message = f"{PREFIX}{self.tokens.errors[checked 0].message}".to_string()
            self.tokens.errors.clear()
            return Err(Report.new(
                Code.E0027, message.as_str(), None, self.span_of(from + e.start.to_usize(), from + e.end.to_usize()),
            ))
        }
        place_tokens(&self.tokens, first, from, code, self.places)
        self.pos = first
        match self.parse_expr() {
            Ok(value) => {
                self.skip_newlines()
                if self.at(TokenKind.Eof) { return Ok(value) }
                var found = String.new()
                syntax_errors.push_token(self.tokens, self.pos, "", self.names, &found)
                let span = self.tokens.span(self.pos, self.pos, self.names)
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
            return syntax_errors.report(e, self.tokens, self.src.as_str(), self.names)
        }
        var report = Report.new(Code.E0027, "", None, Span(start: 0, end: 0))
        swap(&report, &self.ready[checked e.last.to_usize()])
        report
    }
}
