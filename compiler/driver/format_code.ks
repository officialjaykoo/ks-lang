// Token-based KS source formatter (`ksc fmt` and `ksc lsp`).
//
// Model: gofmt / zig fmt. Fixed style with no options; author line breaks are preserved.
// Operates on lexed tokens + comments extracted from token gaps, then verifies that
// re-lexing and re-parsing the output produces identical tokens, comments, and AST.

use base.errors.Report
use base.names.Names
use parse.files
use parse.files.File
use parse.lexer.Token
use parse.lexer.TokenKind
use parse.tree.Part

pub enum FormatResult {
    Ok(String),
    SyntaxErrors(List[Report]),
    Bug(String),
}

@derive(Copy)
type FmtTok {
    kind: TokenKind,
    start: u32,
    end: u32,
}

@derive(Clone)
type FmtLine {
    items: List[FmtTok],
    comment_start: u32,
    comment_end: u32,
    has_comment: bool,
}

impl FmtLine {
    fn empty() -> FmtLine {
        FmtLine(items: List.new(), comment_start: 0, comment_end: 0, has_comment: false)
    }

    fn is_blank(self) -> bool {
        self.items.is_empty() && !self.has_comment
    }
}

// Extract all `// ...` comments (without trailing \r or \n) from gaps between tokens.
fn extract_comments(src: Str, file: File, names: Names) -> List[(u32, u32)] {
    var out = List[(u32, u32)].new()
    let bytes = src.as_bytes()
    var prev_end = 0usize
    for i in 0..file.tokens.list.len() {
        let tok = file.tokens.list[checked i]
        if tok.kind == TokenKind.Nl { continue }
        let start = if tok.kind == TokenKind.Eof { bytes.len() } else { tok.start.to_usize() }
        scan_gap_comments(bytes, prev_end, start, &out)
        if tok.kind == TokenKind.Eof { break }
        prev_end = file.tokens.end(i, names).to_usize()
    }
    out
}

fn scan_gap_comments(bytes: Slice[u8], from: usize, to: usize, inout out: List[(u32, u32)]) {
    var at = from
    while at < to {
        if at + 1 < to && bytes[checked at] == 47u8 && bytes[checked at + 1] == 47u8 {
            let cstart = at
            at += 2
            while at < to && bytes[checked at] != 10u8 { at += 1 }
            var cend = at
            if cend > cstart && bytes[checked cend - 1] == 13u8 { cend -= 1 }
            out.push((cstart.wrapping_to_u32(), cend.wrapping_to_u32()))
        } else {
            at += 1
        }
    }
}

// Group tokens and comments into source lines while keeping every line break.
fn build_lines(src: Str, file: File, names: Names) -> List[FmtLine] {
    var lines = List[FmtLine].new()
    var cur = FmtLine.empty()
    let bytes = src.as_bytes()
    var prev_end = 0usize

    for i in 0..file.tokens.list.len() {
        let tok = file.tokens.list[checked i]
        if tok.kind == TokenKind.Nl { continue }
        let start = if tok.kind == TokenKind.Eof { bytes.len() } else { tok.start.to_usize() }

        // Scan gap `prev_end..start` for comments and newlines.
        var at = prev_end
        while at < start {
            let b = bytes[checked at]
            if b == 47u8 && at + 1 < start && bytes[checked at + 1] == 47u8 {
                let cstart = at
                at += 2
                while at < start && bytes[checked at] != 10u8 { at += 1 }
                var cend = at
                if cend > cstart && bytes[checked cend - 1] == 13u8 { cend -= 1 }
                cur.comment_start = cstart.wrapping_to_u32()
                cur.comment_end = cend.wrapping_to_u32()
                cur.has_comment = true
            } else if b == 10u8 {
                lines.push(move cur)
                cur = FmtLine.empty()
                at += 1
            } else {
                at += 1
            }
        }

        if tok.kind == TokenKind.Eof { break }
        let end = file.tokens.end(i, names)
        cur.items.push(FmtTok(kind: tok.kind, start: tok.start, end: end))
        prev_end = end.to_usize()
    }
    if !cur.is_blank() { lines.push(move cur) }
    lines
}

fn is_open_bracket(k: TokenKind) -> bool {
    k == TokenKind.LParen || k == TokenKind.LBracket || k == TokenKind.LBrace
}

fn is_close_bracket(k: TokenKind) -> bool {
    k == TokenKind.RParen || k == TokenKind.RBracket || k == TokenKind.RBrace
}

fn is_value_end(k: TokenKind) -> bool {
    match k {
        TokenKind.Ident => true,
        TokenKind.IntLit => true,
        TokenKind.FloatLit => true,
        TokenKind.CharLit => true,
        TokenKind.StrLit => true,
        TokenKind.FStrLit => true,
        TokenKind.True => true,
        TokenKind.False => true,
        TokenKind.RParen => true,
        TokenKind.RBracket => true,
        TokenKind.RBrace => true,
        TokenKind.Question => true,
        _ => false,
    }
}

fn is_continuation_end(k: TokenKind) -> bool {
    match k {
        TokenKind.Eq => true,
        TokenKind.PlusEq => true,
        TokenKind.MinusEq => true,
        TokenKind.StarEq => true,
        TokenKind.SlashEq => true,
        TokenKind.PercentEq => true,
        TokenKind.AmpEq => true,
        TokenKind.PipeEq => true,
        TokenKind.CaretEq => true,
        TokenKind.ShlEq => true,
        TokenKind.ShrEq => true,
        TokenKind.Plus => true,
        TokenKind.Minus => true,
        TokenKind.Star => true,
        TokenKind.Slash => true,
        TokenKind.Percent => true,
        TokenKind.Amp => true,
        TokenKind.Pipe => true,
        TokenKind.Caret => true,
        TokenKind.Shl => true,
        TokenKind.Shr => true,
        TokenKind.EqEq => true,
        TokenKind.BangEq => true,
        TokenKind.Lt => true,
        TokenKind.LtEq => true,
        TokenKind.Gt => true,
        TokenKind.GtEq => true,
        TokenKind.AndAnd => true,
        TokenKind.OrOr => true,
        TokenKind.Arrow => true,
        TokenKind.FatArrow => true,
        TokenKind.Dot => true,
        TokenKind.DotDot => true,
        TokenKind.Colon => true,
        TokenKind.Return => true,
        TokenKind.Else => true,
        TokenKind.In => true,
        TokenKind.Let => true,
        TokenKind.Var => true,
        TokenKind.If => true,
        TokenKind.While => true,
        TokenKind.Match => true,
        TokenKind.For => true,
        TokenKind.Defer => true,
        TokenKind.ErrDefer => true,
        _ => false,
    }
}

fn is_continuation_start(k: TokenKind) -> bool {
    match k {
        TokenKind.Dot => true,
        TokenKind.AndAnd => true,
        TokenKind.OrOr => true,
        TokenKind.Plus => true,
        TokenKind.Slash => true,
        TokenKind.Percent => true,
        TokenKind.EqEq => true,
        TokenKind.BangEq => true,
        TokenKind.Lt => true,
        TokenKind.LtEq => true,
        TokenKind.Gt => true,
        TokenKind.GtEq => true,
        TokenKind.Pipe => true,
        TokenKind.Caret => true,
        TokenKind.Shl => true,
        TokenKind.Shr => true,
        TokenKind.Arrow => true,
        TokenKind.FatArrow => true,
        TokenKind.Question => true,
        _ => false,
    }
}

fn tok_text(src: Str, t: FmtTok) -> Str {
    src[checked t.start.to_usize()..t.end.to_usize()]
}

// Whether `-`, `&`, or `*` at `idx` on a line is prefix/unary rather than binary.
fn is_prefix_op(src: Str, items: List[FmtTok], idx: usize, prev_line_last: Option[TokenKind], in_delim: bool) -> bool {
    if idx == 0 {
        if !in_delim { return true }
        return match prev_line_last {
            Some(k) => !is_value_end(k),
            None => true,
        }
    }
    let prev = items[checked idx - 1]
    if prev.kind == TokenKind.Ident && tok_text(src, prev) == "checked" { return true }
    !is_value_end(prev.kind)
}

// Decide whether to emit a single space between `prev` and `curr` on the same line.
fn need_space(src: Str, items: List[FmtTok], idx: usize, prev_is_prefix: bool) -> bool {
    let prev = items[checked idx - 1]
    let curr = items[checked idx]
    let pk = prev.kind
    let ck = curr.kind

    // Never space after these.
    if pk == TokenKind.LParen || pk == TokenKind.LBracket || pk == TokenKind.Dot || pk == TokenKind.At || pk == TokenKind.Bang { return false }
    if prev_is_prefix { return false }

    // Never space before these.
    if ck == TokenKind.Comma || ck == TokenKind.Colon || ck == TokenKind.Question || ck == TokenKind.Dot || ck == TokenKind.RParen || ck == TokenKind.RBracket { return false }

    // Braces: `{}` has no space; `{ x }` has spaces inside.
    if pk == TokenKind.LBrace && ck == TokenKind.RBrace { return false }
    if pk == TokenKind.LBrace || ck == TokenKind.RBrace { return true }

    // Ranges `..`: no spaces around `..`, except before `..` after `,`, `checked`, keywords, or operators.
    if pk == TokenKind.DotDot { return false }
    if ck == TokenKind.DotDot {
        if pk == TokenKind.Ident && tok_text(src, prev) == "checked" { return true }
        if is_value_end(pk) { return false }
        return true
    }

    // Calls, generics, indexes, function types: no space before `(` or `[` when attached.
    if ck == TokenKind.LParen {
        if pk == TokenKind.Ident {
            let t = tok_text(src, prev)
            if t == "checked" || t == "requires" || t == "region" || t == "vector" { return true }
            return false
        }
        if pk == TokenKind.Fn || pk == TokenKind.RParen || pk == TokenKind.RBracket { return false }
        return true
    }
    if ck == TokenKind.LBracket {
        if pk == TokenKind.Ident {
            let t = tok_text(src, prev)
            if t == "checked" || t == "requires" || t == "region" || t == "vector" { return true }
            return false
        }
        if pk == TokenKind.IntLit || pk == TokenKind.RParen || pk == TokenKind.RBracket || pk == TokenKind.StrLit || pk == TokenKind.FStrLit || pk == TokenKind.Impl || pk == TokenKind.Fn { return false }
        return true
    }

    true
}

// Whether a line's last code token is an unclosed opening bracket.
fn ends_with_open_bracket(line: FmtLine) -> bool {
    if line.items.is_empty() { return false }
    is_open_bracket(line.items[checked line.items.len() - 1].kind)
}

// Whether a line's first code token is a closing bracket.
fn starts_with_close_bracket(line: FmtLine) -> bool {
    if line.items.is_empty() { return false }
    is_close_bracket(line.items[checked 0].kind)
}

// Find the next non-blank line index from `from`, or `lines.len()`.
fn next_non_blank(lines: List[FmtLine], from: usize) -> usize {
    var i = from
    while i < lines.len() && lines[checked i].is_blank() { i += 1 }
    i
}

// Format a single KS source string. Always runs the round-trip SAFETY check.
pub fn format_source(src: Str) -> FormatResult {
    let uses_crlf = src.contains("\r\n")
    let nl = if uses_crlf { "\r\n" } else { "\n" }

    var names = Names.new()
    let file = files.parse_file(src.to_string(), &names)
    if !file.errors.is_empty() {
        return FormatResult.SyntaxErrors(file.errors)
    }

    let lines = build_lines(src, file, names)
    var out = String.with_capacity(src.byte_len() + 64)

    // Stack of base indent levels for each open `(`, `[`, `{`.
    var open_stack = List[usize].new()
    var prev_ended_open = false
    var prev_ended_cont = false
    var prev_line_last: Option[TokenKind] = None
    var in_cont = false
    var cont_depth = 0usize
    var had_output = false
    var blank_pending = false

    for li in 0..lines.len() {
        let line = lines[checked li].clone()
        if line.is_blank() {
            if had_output && !prev_ended_open {
                let nxt = next_non_blank(lines, li + 1)
                if nxt < lines.len() && !starts_with_close_bracket(lines[checked nxt]) {
                    blank_pending = true
                }
            }
            continue
        }

        if blank_pending {
            out.push_str(nl)
            blank_pending = false
        }

        // Base indent from the bracket stack before this line.
        let base_indent = if open_stack.is_empty() { 0usize } else { open_stack[checked open_stack.len() - 1] + 1 }

        // Count leading closing brackets on this line.
        var lead_close = 0usize
        while lead_close < line.items.len() && is_close_bracket(line.items[checked lead_close].kind) {
            lead_close += 1
        }

        // Determine indent for this line.
        var line_indent = base_indent
        if lead_close > 0 {
            var popped = base_indent
            for _ in 0..lead_close {
                if !open_stack.is_empty() { popped = open_stack.pop().unwrap() }
            }
            line_indent = popped
            if open_stack.len() <= cont_depth { in_cont = false }
        } else if !line.items.is_empty() {
            let first_k = line.items[checked 0].kind
            let starts_cont = is_continuation_start(first_k)
            if prev_ended_cont || starts_cont {
                if !in_cont {
                    in_cont = true
                    cont_depth = open_stack.len()
                }
                line_indent = base_indent + 1
            } else if in_cont && open_stack.len() == cont_depth {
                in_cont = false
            }
        } else if in_cont && open_stack.len() == cont_depth && prev_ended_cont {
            // Comment inside a continued expression aligns with the continuation.
            line_indent = base_indent + 1
        }

        // Emit indentation (4 spaces per level).
        for _ in 0..line_indent { out.push_str("    ") }

        // Emit code tokens with canonical spacing.
        let in_delim = !open_stack.is_empty()
        var prev_is_prefix = false
        for ti in 0..line.items.len() {
            let tok = line.items[checked ti]
            if ti > 0 && need_space(src, line.items, ti, prev_is_prefix) {
                out.push(' ')
            }
            out.push_str(tok_text(src, tok))
            prev_is_prefix = (tok.kind == TokenKind.Minus || tok.kind == TokenKind.Amp || tok.kind == TokenKind.Star) &&
                is_prefix_op(src, line.items, ti, prev_line_last, in_delim)
        }

        // Emit comment (verbatim text, 1 space before trailing comment).
        if line.has_comment {
            if !line.items.is_empty() { out.push(' ') }
            out.push_str(src[checked line.comment_start.to_usize()..line.comment_end.to_usize()])
        }

        out.push_str(nl)
        had_output = true

        // Update bracket stack for remaining tokens after leading closes.
        if !line.items.is_empty() {
            var opened_any = false
            for ti in lead_close..line.items.len() {
                let k = line.items[checked ti].kind
                if is_open_bracket(k) {
                    open_stack.push(line_indent)
                    opened_any = true
                } else if is_close_bracket(k) {
                    if !open_stack.is_empty() { let _ = open_stack.pop() }
                }
            }
            let last_k = line.items[checked line.items.len() - 1].kind
            prev_ended_open = ends_with_open_bracket(line)
            prev_ended_cont = !prev_ended_open && is_continuation_end(last_k)
            prev_line_last = Some(last_k)
            if !prev_ended_cont && !opened_any && open_stack.len() <= cont_depth {
                in_cont = false
            }
        }
    }

    // SAFETY: re-lex and re-parse the formatted output and verify tokens, comments, and AST match.
    match verify_same(src, file, names, out.as_str()) {
        Ok(_) => FormatResult.Ok(out),
        Err(why) => FormatResult.Bug(why),
    }
}

fn effective_tok_count(toks: List[Token]) -> usize {
    var n = toks.len()
    while n > 0 && (toks[checked n - 1].kind == TokenKind.Eof || toks[checked n - 1].kind == TokenKind.Nl) {
        n -= 1
    }
    n
}

fn verify_same(old_src: Str, old_file: File, old_names: Names, new_src: Str) -> Result[(), String] {
    var new_names = Names.new()
    let new_file = files.parse_file(new_src.to_string(), &new_names)
    if !new_file.errors.is_empty() {
        return Err(f"formatter produced syntax error: {new_file.errors[checked 0].message}".to_string())
    }

    // 1. Compare all tokens (kind and text), ignoring trailing `Nl` before `Eof`
    //    so files without a final newline are not falsely rejected.
    let old_n = effective_tok_count(old_file.tokens.list)
    let new_n = effective_tok_count(new_file.tokens.list)
    if old_n != new_n {
        return Err(f"formatter changed token count ({old_n} -> {new_n})".to_string())
    }
    for i in 0..old_n {
        let a = old_file.tokens.list[checked i]
        let b = new_file.tokens.list[checked i]
        if a.kind != b.kind {
            return Err(f"formatter changed token kind at index {i}".to_string())
        }
        if a.kind != TokenKind.Nl && a.kind != TokenKind.Eof {
            let ta = old_src[checked a.start.to_usize()..old_file.tokens.end(i, old_names).to_usize()]
            let tb = new_src[checked b.start.to_usize()..new_file.tokens.end(i, new_names).to_usize()]
            if ta != tb {
                return Err(f"formatter changed token text at index {i}: `{ta}` -> `{tb}`".to_string())
            }
        }
    }

    // 2. Compare all comments in order.
    let old_comments = extract_comments(old_src, old_file, old_names)
    let new_comments = extract_comments(new_src, new_file, new_names)
    if old_comments.len() != new_comments.len() {
        return Err(f"formatter changed comment count ({old_comments.len()} -> {new_comments.len()})".to_string())
    }
    for i in 0..old_comments.len() {
        let ca = old_src[checked old_comments[checked i].0.to_usize()..old_comments[checked i].1.to_usize()]
        let cb = new_src[checked new_comments[checked i].0.to_usize()..new_comments[checked i].1.to_usize()]
        if ca != cb {
            return Err(f"formatter changed comment at index {i}".to_string())
        }
    }

    // 3. Compare the parse tree part-by-part.
    if old_file.tree.parts.len() != new_file.tree.parts.len() {
        return Err(f"formatter changed part count ({old_file.tree.parts.len()} -> {new_file.tree.parts.len()})".to_string())
    }
    for pi in 0..old_file.tree.parts.len() {
        let pa: Part = old_file.tree.parts[checked pi]
        let pb: Part = new_file.tree.parts[checked pi]
        if pa.node_count != pb.node_count || pa.extra_count != pb.extra_count || pa.members != pb.members {
            return Err(f"formatter changed AST shape in part {pi}".to_string())
        }
        for ni in 0..pa.node_count {
            let na = old_file.tree.node(pa, ni)
            let nb = new_file.tree.node(pb, ni)
            if na.kind != nb.kind || na.a != nb.a || na.b != nb.b {
                return Err(f"formatter changed AST node {ni} in part {pi}".to_string())
            }
        }
        for ei in 0..pa.extra_count {
            if old_file.tree.number(pa, ei) != new_file.tree.number(pb, ei) {
                return Err(f"formatter changed AST extra {ei} in part {pi}".to_string())
            }
        }
    }

    Ok(())
}
