// The parser: tokens to a `Tree`. The rules, errors and places are those of `crates/ks_syntax/src/parser`. Its other
// methods are in the files of this folder.
//
// A method that parses something gives the id of its node, or an error that it does not record.

use base.errors.Report
use base.names
use base.names.Names
use parse.exprs
use parse.fstr
use parse.fstr.Places
use parse.items
use parse.lexer.Token
use parse.lexer.TokenKind
use parse.lexer.Tokens
use parse.loops
use parse.patterns
use parse.stmts
use parse.syntax_errors.ErrorKind
use parse.syntax_errors.ParseError
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part
use parse.tree.Tree
use parse.types

pub type Parser {
    pub src: String,
    pub tokens: Tokens,
    // Those of the expressions in f-strings. While one is parsed, `tokens` and `inner` have changed places, and
    // `is_inner` is set. An expression there is parsed without its source and without going on after an error.
    pub inner: Tokens,
    pub is_inner: bool,
    // Where the f-string starts that is parsed now, one of the file. The places of inner tokens count from there.
    pub origin: u32,
    // Where the text of that f-string is, or of the one in it whose placeholder is parsed now.
    pub places: Places,
    // The table of the caller, for as long as the parser works.
    pub names: Names,
    pub tree: Tree,
    pub pos: usize,
    // Where the part that is parsed now starts.
    pub part: Part,
    // The children of the nodes that are not finished. The last list on it is the innermost one.
    pub waiting: List[u32],
    // Those after which the parser went on.
    pub errors: List[ParseError],
    // Those of f-strings: a `ParseError` cannot say all of them.
    pub ready: List[Report],
    // The length of `errors` at the start of the item.
    pub item_errors: usize,
    // An item starts inside of a block: all blocks up to the item around them end here.
    pub unwinding: bool,
    // The `}` of the last `if` without `else`.
    pub if_end: usize,
}

// A state for `go_back`.
@derive(Copy)
pub type Saved {
    pos: usize,
    nodes: usize,
    extra: usize,
    waiting: usize,
    errors: usize,
}

fn index(i: usize) -> u32 { i.wrapping_to_u32() }

impl Parser {
    pub fn new(move src: String, move tokens: Tokens) -> Parser {
        let tree = Tree.new(tokens.list.len())
        Parser.over(move src, move tokens, move tree)
    }

    // One that puts its nodes behind those of `tree`.
    pub fn over(move src: String, move tokens: Tokens, move tree: Tree) -> Parser {
        let count = tokens.list.len()
        assert(count > 0)
        Parser(
            src: src,
            tokens: tokens,
            inner: Tokens.new(0),
            is_inner: false,
            origin: 0,
            places: Places.of_file(),
            names: Names.empty(),
            tree: tree,
            pos: 0,
            part: Part(token: 0, nodes: 0, node_count: 0, extra: 0, extra_count: 0, inner: 0, members: 0, close: 0),
            waiting: List[u32].with_capacity(64),
            errors: List.new(),
            ready: List.new(),
            item_errors: 0,
            unwinding: false,
            if_end: count,
        )
    }

    // What is parsed from here on counts from the next token.
    pub fn start_part(inout self) {
        self.part = Part(
            token: index(self.pos), nodes: index(self.tree.nodes.len()), node_count: 0,
            extra: index(self.tree.extra.len()), extra_count: 0,
            inner: index(self.inner.list.len()), members: 0, close: 0,
        )
    }

    pub fn end_part(inout self) {
        self.part.node_count = index(self.tree.nodes.len()) - self.part.nodes
        self.part.extra_count = index(self.tree.extra.len()) - self.part.extra
        self.tree.parts.push(self.part.copy())
    }

    pub fn here(self) -> Saved {
        Saved(
            pos: self.pos, nodes: self.tree.nodes.len(), extra: self.tree.extra.len(), waiting: self.waiting.len(),
            errors: self.errors.len(),
        )
    }

    pub fn go_back(inout self, to: Saved) {
        self.pos = to.pos
        self.tree.nodes.truncate(to.nodes)
        self.tree.extra.truncate(to.extra)
        self.waiting.truncate(to.waiting)
        self.errors.truncate(to.errors)
        self.unwinding = false
    }

    // The kind of token `i`. Behind the last one, `Eof`, there is only that.
    pub fn kind_at(self, i: usize) -> TokenKind {
        if i < self.tokens.list.len() { self.tokens.list[i].kind } else { TokenKind.Eof }
    }

    pub fn kind(self) -> TokenKind {
        self.kind_at(self.pos)
    }

    pub fn at(self, kind: TokenKind) -> bool {
        self.kind() == kind
    }

    // Whether the next token is `kind`, or the end of the file.
    pub fn at_end(self, kind: TokenKind) -> bool {
        self.at(kind) || self.at(TokenKind.Eof)
    }

    // The value of the next token: the id of a name, or the index of a literal.
    pub fn value(self) -> u32 {
        self.value_at(self.pos)
    }

    pub fn value_at(self, i: usize) -> u32 {
        if i < self.tokens.list.len() { self.tokens.list[i].value } else { 0 }
    }

    // Whether the name at token `i` starts with a capital letter.
    pub fn is_upper(self, i: usize) -> bool {
        let b = self.names.name(self.value_at(i)).as_bytes()[checked 0]
        b >= 65u8 && b <= 90u8
    }

    // Goes to the next token, but not behind `Eof`.
    pub fn bump(inout self) {
        if self.pos + 1 < self.tokens.list.len() { self.pos += 1 }
    }

    pub fn eat(inout self, kind: TokenKind) -> bool {
        let is_there = self.at(kind)
        if is_there { self.bump() }
        is_there
    }

    // Gives the index of the token.
    pub fn expect(inout self, kind: TokenKind) -> Result[usize, ParseError] {
        let at = self.pos
        if !self.eat(kind) {
            return Err(ParseError(kind: ErrorKind.Token, want: kind, first: index(at), last: index(at)))
        }
        Ok(at)
    }

    // The error `kind` for tokens `first..=last`.
    @cold
    pub fn error(self, kind: ErrorKind, first: usize, last: usize) -> ParseError {
        let end = self.tokens.list.len() - 1
        ParseError(kind: kind, want: TokenKind.Eof, first: index(first), last: index(if last < end { last } else { end }))
    }

    pub fn error_here(self, kind: ErrorKind) -> ParseError {
        self.error(kind, self.pos, self.pos)
    }

    // The name of something that the program declares, or that it can have declared.
    pub fn expect_ident(inout self) -> Result[u32, ParseError] {
        if names.is_reserved(self.value()) && self.at(TokenKind.Ident) {
            return Err(self.error_here(ErrorKind.Name))
        }
        self.expect_name()
    }

    // Like `expect_ident`, but also `self`: for parameters and captures.
    pub fn expect_ident_or_self(inout self) -> Result[u32, ParseError] {
        if self.value() == names.SELF { self.expect_name() } else { self.expect_ident() }
    }

    // The name after a `.`, which may also be a word like `select`, as in `mask.select(a, b)`.
    pub fn expect_name(inout self) -> Result[u32, ParseError] {
        if !self.at(TokenKind.Ident) {
            return Err(self.error_here(ErrorKind.Name))
        }
        let name = self.value()
        self.bump()
        Ok(name)
    }

    // Adds a node for the tokens `first..=last`.
    pub fn add(inout self, kind: NodeKind, first: usize, last: usize, a: u32, b: u32) -> u32 {
        let id = index(self.tree.nodes.len()) - self.part.nodes
        let base = self.part.token
        self.tree.nodes.push(Node(kind: kind, first: index(first).wrapping_sub(base), last: index(last).wrapping_sub(base), a: a, b: b))
        id
    }

    // Token `i` as nodes have it.
    pub fn token_place(self, i: usize) -> u32 {
        index(i).wrapping_sub(self.part.token)
    }

    // A node for all from `first` to the token before the next one.
    pub fn finish(inout self, kind: NodeKind, first: usize, a: u32, b: u32) -> u32 {
        self.add(kind, first, self.pos - 1, a, b)
    }

    // The next number goes to this place in `extra`.
    pub fn extra_place(self) -> u32 {
        index(self.tree.extra.len()) - self.part.extra
    }

    // Moves the list that starts at `from` in `waiting` to `extra`.
    pub fn take_list(inout self, from: usize) {
        for i in from..self.waiting.len() { self.tree.extra.push(self.waiting[i]) }
        self.waiting.truncate(from)
    }

    pub fn count_from(self, from: usize) -> u32 {
        index(self.waiting.len() - from)
    }

    pub fn kind_of(self, id: u32) -> NodeKind {
        self.tree.nodes[checked (self.part.nodes + id).to_usize()].kind
    }

    // The first and the last token of node `id`, as indexes of all tokens.
    pub fn first_of(self, id: u32) -> usize {
        self.part.token.wrapping_add(self.tree.nodes[checked (self.part.nodes + id).to_usize()].first).to_usize()
    }

    pub fn last_of(self, id: u32) -> usize {
        self.part.token.wrapping_add(self.tree.nodes[checked (self.part.nodes + id).to_usize()].last).to_usize()
    }

    // The error for the path separator `::` of Rust.
    pub fn check_double_colon(self) -> Result[(), ParseError] {
        if self.at(TokenKind.Colon) && self.kind_at(self.pos + 1) == TokenKind.Colon {
            let i = self.pos
            if self.tokens.list[checked i].start + 1 == self.tokens.list[checked i + 1].start {
                return Err(self.error(ErrorKind.DoubleColon, i, i + 1))
            }
        }
        Ok(())
    }

    // The error for the generics `<T, ...>` of Rust, if they start at token `open`. In an expression, `needs_follow`, they
    // are only taken for that if a `.`, `(` or `:` comes behind them, and never if there is a token in them that no
    // type argument has: `A < x || y > (z + 1)` is right.
    @cold
    pub fn angle_generics(self, open: usize, needs_follow: bool) -> Option[ParseError] {
        var (angles, brackets, parens) = (1usize, 0usize, 0usize)
        var i = open + 1
        loop {
            match self.kind_at(i) {
                TokenKind.Lt => { angles += 1 }
                TokenKind.Gt => { angles -= 1 }
                TokenKind.Shr => {
                    if angles < 2 { return None }
                    angles -= 2
                }
                TokenKind.LBracket => { brackets += 1 }
                TokenKind.RBracket => {
                    if brackets == 0 { return None }
                    brackets -= 1
                }
                TokenKind.LParen => { parens += 1 }
                TokenKind.RParen => {
                    if parens == 0 { return None }
                    parens -= 1
                }
                TokenKind.Ident => {}
                TokenKind.Dot => {}
                TokenKind.Comma => {}
                TokenKind.Star => {}
                TokenKind.IntLit => {}
                TokenKind.StrLit => {}
                TokenKind.Fn => {}
                TokenKind.Extern => {}
                TokenKind.Arrow => {}
                _ => return None
            }
            if angles == 0 {
                let next = self.kind_at(i + 1)
                let has_follow = next == TokenKind.Dot || next == TokenKind.LParen || next == TokenKind.Colon
                return if needs_follow && !has_follow { None } else { Some(self.error(ErrorKind.AngleGenerics, open, i)) }
            }
            i += 1
        }
    }

    pub fn skip_newlines(inout self) {
        while self.at(TokenKind.Nl) { self.bump() }
    }

    // Whether there is a new line between tokens `i` and `next`, or only in a comment between them.
    pub fn has_line_between(self, i: usize, next: usize) -> bool {
        if self.is_inner { return false }
        let t = self.tokens.list[checked i]
        // A name has no new line in it, so its end is not needed.
        let from = match t.kind {
            TokenKind.Ident => t.start,
            TokenKind.StrLit => self.tokens.strs[checked t.value.to_usize()].end,
            TokenKind.FStrLit => self.tokens.strs[checked t.value.to_usize()].end,
            TokenKind.CharLit => self.tokens.chars[checked t.value.to_usize()].end,
            TokenKind.IntLit => t.start,
            TokenKind.FloatLit => t.start,
            _ => t.start + t.value,
        }
        let bytes = self.src.as_bytes()
        for at in from.to_usize()..self.tokens.list[checked next].start.to_usize() {
            if bytes[checked at] == 10u8 { return true }
        }
        false
    }

    // If a `{` comes next, on this line or another one.
    pub fn at_brace(self) -> bool {
        var next = self.pos
        while self.kind_at(next) == TokenKind.Nl { next += 1 }
        self.kind_at(next) == TokenKind.LBrace
    }

    // The `{` of a construct, which is on the line of the token before it (SPEC §2). On another line it is an error, but
    // the parser goes on, so that `ksc fix` can move every one at once.
    pub fn open_brace(inout self) -> Result[(), ParseError] {
        var next = self.pos
        while self.kind_at(next) == TokenKind.Nl { next += 1 }
        if self.kind_at(next) != TokenKind.LBrace {
            let _ = self.expect(TokenKind.LBrace)?
        }
        var before = self.pos - 1
        while before > 0 && self.kind_at(before) == TokenKind.Nl { before -= 1 }
        if self.has_line_between(before, next) {
            self.errors.push(self.error(ErrorKind.BraceLine, next, next))
        }
        self.pos = next + 1
        Ok(())
    }
}
