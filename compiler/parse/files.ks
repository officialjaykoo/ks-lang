// A whole file: its text to tokens, tree and errors. This is where a program starts to use the parser.
//
//     var names = Names.new()
//     var file = files.parse_file(io.read_file("a.ks")?, &names)
//     for part in file.tree.parts { .. }

use base.errors.Report
use base.errors.Span
use base.names.Names
use parse.lexer
use parse.lexer.FloatLit
use parse.lexer.IntLit
use parse.lexer.LexError
use parse.lexer.StrLit
use parse.lexer.TokenKind
use parse.lexer.Tokens
use parse.parser.Parser
use parse.syntax_errors
use parse.tree
use parse.tree.INNER
use parse.tree.NONE
use parse.tree.PIECE
use parse.tree.Part
use parse.tree.Tree

pub type File {
    pub src: String,
    pub tokens: Tokens,
    // The tokens of the expressions in f-strings.
    pub inner: Tokens,
    pub tree: Tree,
    // In the order of the source. What has an error is not in the tree, up to the statement, member or item around it.
    pub errors: List[Report],
}

pub fn empty() -> File {
    File(src: String.new(), tokens: Tokens.new(0), inner: Tokens.new(0), tree: Tree.empty(), errors: List.new())
}

// Never fails: it goes on after each error. Files with the same `names` have the same ids for their names.
pub fn parse_file(move src: String, inout names: Names) -> File {
    let tokens = lexer.lex(src.as_str(), &names)
    parse_tokens(move src, move tokens, &names)
}

// The same if the lexer was there already.
pub fn parse_tokens(move src: String, move tokens: Tokens, inout names: Names) -> File {
    var p = Parser.new(move src, move tokens)
    // Without its other quote, all text after some place is read the wrong way around.
    var found = List[Report].new()
    for e in p.tokens.errors {
        if p.src.as_bytes()[checked e.span.start.to_usize()] == 34u8 {
            found.push(syntax_errors.lex_report(p.src.as_str(), e))
            break
        }
    }
    if found.is_empty() {
        swap(&p.names, &names)
        p.parse_items()
        found = reports(&p)
        swap(&p.names, &names)
    }
    File(src: p.src, tokens: p.tokens, inner: p.inner, tree: p.tree, errors: found)
}

fn is_same_line(src: Str, a: u32, b: u32) -> bool {
    let (from, to) = if a < b { (a, b) } else { (b, a) }
    !src[checked from.to_usize()..to.to_usize()].contains("\n")
}

// Whether the error at `at` only says what the lexer said already, because the parser stopped at what it left out.
fn is_known(src: Str, at: u32, lex_errors: List[LexError]) -> bool {
    lex_errors.iter().any(fn(e) => e.span.start == at ||
        (src.as_bytes()[checked e.span.start.to_usize()] != 59u8 && is_same_line(src, e.span.start, at)))
}

// The errors of the lexer and the parser, each place once.
fn reports(inout p: Parser) -> List[Report] {
    var all = List[Report].new()
    if p.errors.is_empty() && p.tokens.errors.is_empty() { return all }
    for i in 0..p.errors.len() {
        let e = p.errors[checked i]
        let report = p.take_report(e)
        if !is_known(p.src.as_str(), report.span.start, p.tokens.errors) { all.push(move report) }
    }
    for e in p.tokens.errors { all.push(syntax_errors.lex_report(p.src.as_str(), e)) }
    all.sort_by_key(fn(e) => (e.span.start, e.span.end))
    var kept = 0usize
    for i in 0..all.len() {
        if kept == 0 || all[checked i].span.start != all[checked kept - 1].span.start {
            all.swap(checked kept, checked i)
            kept += 1
        }
    }
    all.truncate(kept)
    all
}

impl File {
    // Where tokens `first..=last` of a part are, as a node has them.
    pub fn span(self, part: Part, first: u32, last: u32, names: Names) -> Span {
        // One end is in an f-string and the other one is not, or is in another one.
        let (from, to) = (self.outer(part, first), self.outer(part, last))
        if (from.1 || to.1) && (from.0 != to.0 || from.1 != to.1) { return Span(start: self.span(part, first, first, names).start, end: self.span(part, last, last, names).end) }
        if first & (INNER | PIECE) == PIECE {
            let piece = self.tree.node(part, first & (PIECE - 1))
            let start = self.span(part, piece.first, piece.first, names).start
            return Span(start: start + self.tree.number(part, piece.b), end: start + self.tree.number(part, piece.b + 1))
        }
        if first & INNER == 0 {
            return self.tokens.span((part.token + first).to_usize(), (part.token + last).to_usize(), names)
        }
        let (i, k) = (inner_index(part, first), inner_index(part, last))
        // The one of the f-string is in front of them.
        var head = i
        while self.inner.list[checked head].kind != TokenKind.Comment { head -= 1 }
        let origin = self.tokens.list[checked (part.token + self.inner.list[checked head].value).to_usize()].start
        let span = self.inner.span(i, k, names)
        Span(start: origin + span.start, end: origin + span.end)
    }

    // The token of the text in front that a token is in or is, and whether it is in an f-string.
    fn outer(self, part: Part, token: u32) -> (u32, bool) {
        if token & (INNER | PIECE) == PIECE { return self.outer(part, self.tree.node(part, token & (PIECE - 1)).first) }
        if token & INNER == 0 { return (token, false) }
        var head = inner_index(part, token)
        while self.inner.list[checked head].kind != TokenKind.Comment { head -= 1 }
        (self.inner.list[checked head].value, true)
    }

    // Whether token `a` starts in front of `b`.
    pub fn is_before(self, part: Part, a: u32, b: u32) -> bool {
        let (x, y) = (self.outer(part, a), self.outer(part, b))
        if x.0 != y.0 { x.0 < y.0 } else if x.1 != y.1 { y.1 } else { a < b }
    }

    // What is written there.
    pub fn text(self, part: Part, first: u32, last: u32, names: Names) -> Str {
        let span = self.span(part, first, last, names)
        self.src[checked span.start.to_usize()..span.end.to_usize()]
    }

    // The part whose member `which` is, if it is one.
    pub fn owner(self, which: usize) -> Option[usize] {
        var i = 0usize
        while i < which {
            let members = self.tree.parts[checked i].members.to_usize()
            if which <= i + members { return Some(i) }
            i += members + 1
        }
        None
    }

    // Parses only part `which` again, after a change of the text that is all inside of it: `src` is the new text of the
    // file. The other parts keep their nodes, and the new ones go to the end of the lists. Of an impl or trait, the part is
    // only its head. Gives false if that was not possible, as after an error or if the part now ends somewhere else, and has
    // parsed the whole file then.
    pub fn parse_part(inout self, which: usize, move src: String, inout names: Names) -> bool {
        let old = self.tree.parts[checked which].copy()
        let owner = self.owner(which)
        let (start, end) = (old.token.to_usize(), self.end_of(which, owner))
        let tokens = lexer.lex(src.as_str(), &names)
        let is_simple = self.errors.is_empty() && tokens.errors.is_empty() && self.is_same_around(start, end, src.as_str(), tokens)
        if !is_simple {
            self = parse_file(move src, &names)
            return false
        }
        // Wraps around if there are fewer tokens now, and so does what it is added to.
        let more = tokens.list.len().wrapping_sub(self.tokens.list.len())
        let parts = self.tree.parts.len()
        let kind = self.tree.root_kind(old)
        let rest = self.src.byte_len() - self.tokens.list[checked end].start.to_usize()
        var p = Parser.over(move src, move tokens, Tree.empty())
        swap(&p.tree, &self.tree)
        swap(&p.inner, &self.inner)
        swap(&p.names, &names)
        p.pos = start
        let is_right = match owner {
            Some(head) => p.parse_member(p.is_trait(head)).is_ok(),
            None => p.parse_item_again(),
        }
        swap(&p.names, &names)
        let is_whole = is_right && p.errors.is_empty() && p.pos == end.wrapping_add(more) && p.tree.parts.len() == parts + 1 &&
            // The lexer has no state, so all tokens from here on are the old ones.
            p.tokens.list[checked p.pos].start.to_usize() == p.src.byte_len() - rest &&
            p.tree.root_kind(p.tree.parts[checked parts]) == kind
        if !is_whole {
            self = parse_file(move p.src, &names)
            return false
        }
        swap(&p.tree, &self.tree)
        swap(&p.inner, &self.inner)
        swap(&p.tokens, &self.tokens)
        swap(&p.src, &self.src)
        let shift = more.wrapping_to_u32()
        var new = self.tree.parts.pop().unwrap()
        new.members = old.members
        // 0 is that of a part without a `}` around members. An empty impl or trait has one, for `end_of`.
        new.close = if old.close == 0 { 0 } else { old.close.wrapping_add(shift) }
        self.tree.parts[checked which] = new
        for i in which + 1..parts { self.tree.parts[checked i].token = self.tree.parts[checked i].token.wrapping_add(shift) }
        match owner {
            Some(head) => { self.tree.parts[checked head].close = self.tree.parts[checked head].close.wrapping_add(shift) }
            None => {}
        }
        true
    }

    // The first token behind part `which` and its new lines: of the next part, or the `}` around it, or `Eof`.
    fn end_of(self, which: usize, owner: Option[usize]) -> usize {
        let part = self.tree.parts[checked which]
        if part.close != 0 && part.members == 0 { return (part.token + part.close).to_usize() }
        match owner {
            Some(i) => {
                let head = self.tree.parts[checked i]
                if which == i + head.members.to_usize() { return (head.token + head.close).to_usize() }
            }
            None => {}
        }
        if which + 1 < self.tree.parts.len() { self.tree.parts[checked which + 1].token.to_usize() } else { self.tokens.list.len() - 1 }
    }

    // Whether `src`, with its `tokens`, is the text of the file up to token `start` and from token `end` on.
    fn is_same_around(self, start: usize, end: usize, src: Str, tokens: Tokens) -> bool {
        let old = self.src.as_bytes()
        let new = src.as_bytes()
        let from = self.tokens.list[checked start].start.to_usize()
        let rest = old.len() - self.tokens.list[checked end].start.to_usize()
        new.len() >= from + rest && start < tokens.list.len() && tokens.list[checked start].start.to_usize() == from &&
            old[checked ..from] == new[checked ..from] && old[checked old.len() - rest..] == new[checked new.len() - rest..]
    }
}

// The literals at tokens of a part.
pub fn int_at(f: File, part: Part, token: u32) -> IntLit {
    if token & INNER != 0 { return f.inner.ints[checked f.inner.list[checked inner_index(part, token)].value.to_usize()] }
    f.tokens.ints[checked f.tokens.list[checked (part.token + token).to_usize()].value.to_usize()]
}

pub fn float_at(f: File, part: Part, token: u32) -> FloatLit {
    if token & INNER != 0 { return f.inner.floats[checked f.inner.list[checked inner_index(part, token)].value.to_usize()] }
    f.tokens.floats[checked f.tokens.list[checked (part.token + token).to_usize()].value.to_usize()]
}

pub fn str_at(f: File, part: Part, token: u32) -> StrLit {
    if token & INNER != 0 { return f.inner.strs[checked f.inner.list[checked inner_index(part, token)].value.to_usize()] }
    f.tokens.strs[checked f.tokens.list[checked (part.token + token).to_usize()].value.to_usize()]
}

pub fn text_at(f: File, part: Part, token: u32) -> Str {
    let lit = str_at(f, part, token)
    if token & INNER != 0 { f.inner.str_text(lit, f.src.as_str()) } else { f.tokens.str_text(lit, f.src.as_str()) }
}

// The index in `File.inner` of a token of a part that has the bit `INNER`.
pub fn inner_index(part: Part, token: u32) -> usize {
    (part.inner + (token - INNER)).to_usize()
}
