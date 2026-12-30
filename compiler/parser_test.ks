// What the comparison with the Rust parser (`bench/parser/run.py file-compare`) does not see.

use base.names.Names
use parse.files
use parse.files.File
use parse.lexer
use parse.lexer.TokenKind
use parse.parser.Parser
use parse.tree.Part

fn parse_types(src: Str, inout names: Names) -> Parser {
    let tokens = lexer.lex(src, &names)
    var p = Parser.new(src.to_string(), move tokens)
    swap(&p.names, &names)
    while !p.at(TokenKind.Eof) {
        p.start_part()
        assert(p.parse_type().is_ok())
        p.end_part()
        let _ = p.eat(TokenKind.Nl)
    }
    swap(&p.names, &names)
    p
}

fn parse_stmts(src: Str, inout names: Names) -> Parser {
    let tokens = lexer.lex(src, &names)
    var p = Parser.new(src.to_string(), move tokens)
    swap(&p.names, &names)
    while !p.at(TokenKind.Eof) {
        p.start_part()
        assert(p.parse_stmt().is_ok())
        p.end_part()
        let _ = p.eat(TokenKind.Nl)
    }
    swap(&p.names, &names)
    assert(p.errors.is_empty())
    p
}

// Whether the last parts of both have the same numbers.
fn end_same(alone: Parser, behind: Parser) -> bool {
    let (x, y) = (alone.tree.parts[checked 0], behind.tree.parts[checked behind.tree.parts.len() - 1])
    assert(y.token > 0 && y.nodes > 0 && y.extra > 0)
    var is_same = x.node_count == y.node_count && x.extra_count == y.extra_count
    for id in 0..x.node_count {
        let (m, n) = (alone.tree.node(x, id), behind.tree.node(y, id))
        is_same = is_same && m.kind == n.kind && m.first == n.first && m.last == n.last && m.a == n.a && m.b == n.b
    }
    for at in 0..x.extra_count { is_same = is_same && alone.tree.number(x, at) == behind.tree.number(y, at) }
    is_same
}

// The numbers in a part do not depend on what is in front of it.
@test
fn test_a_part_is_the_same_anywhere() {
    var names = Names.new()
    let ty = "Map[Str, fn(List[i64], *a.B) -> (u8, C[4]) + Sync]"
    let types = parse_types(ty, &names)
    assert(end_same(types, parse_types(f"(i64, D[X, 7])\nfn(A)\n{ty}\n".to_string().as_str(), &names)))
    let stmt = "x[1] += vector for(width: 4) i in 0..n { a.f[T](k: &b[checked i..], (c + 1) * 2); match d { P.Q(r, ..) => { r.0? } } }".replaced("; ", "\n")
    let stmts = parse_stmts(stmt.as_str(), &names)
    assert(end_same(stmts, parse_stmts(f"let y: T = f(1, g(2))\n{stmt}\n".to_string().as_str(), &names)))
}

@test
fn test_go_back() {
    var names = Names.new()
    let tokens = lexer.lex("Map[A, B]", &names)
    var p = Parser.new("Map[A, B]".to_string(), move tokens)
    p.start_part()
    let start = p.here()
    let first = p.parse_type().unwrap_or(99)
    p.go_back(start)
    assert(p.pos == 0 && p.tree.nodes.is_empty() && p.tree.extra.is_empty() && p.waiting.is_empty())
    assert(p.parse_type().unwrap_or(98) == first)
}

// Whether both parts have the same nodes and numbers, at the same places of their files.
fn is_same_part(a: File, x: Part, b: File, y: Part, names: Names) -> bool {
    var is_same = x.token == y.token && x.node_count == y.node_count && x.members == y.members && x.close == y.close
    if !is_same { return false }
    for id in 0..x.node_count {
        let (m, n) = (a.tree.node(x, id), b.tree.node(y, id))
        let (s, t) = (a.span(x, m.first, m.last, names), b.span(y, n.first, n.last, names))
        is_same = is_same && m.kind == n.kind && m.first == n.first && m.last == n.last && m.a == n.a && m.b == n.b
        is_same = is_same && s.start == t.start && s.end == t.end
    }
    // An f-string that was read two times leaves unused numbers, but always the same ones.
    is_same = is_same && x.extra_count == y.extra_count
    if !is_same { return false }
    for at in 0..x.extra_count { is_same = is_same && a.tree.number(x, at) == b.tree.number(y, at) }
    is_same
}

// Changes `from` to `to` in part `which`, which is parsed alone, and compares all with a new file.
fn change_part(inout file: File, which: usize, from: Str, to: Str, inout names: Names) -> bool {
    let (before, behind) = file.src.as_str().split_once(from).unwrap()
    let src = f"{before}{to}{behind}".to_string()
    let old = file.tree.parts.clone()
    let is_alone = file.parse_part(which, src.clone(), &names)
    let new = files.parse_file(move src, &names)
    assert(file.src.as_str() == new.src.as_str())
    assert(file.tree.parts.len() == new.tree.parts.len() && file.errors.len() == new.errors.len())
    for i in 0..new.tree.parts.len() {
        assert(is_same_part(file, file.tree.parts[checked i], new, new.tree.parts[checked i], names))
        // The others stay where they are.
        if is_alone && i != which { assert(file.tree.parts[checked i].nodes == old[checked i].nodes) }
        if is_alone && i != which { assert(file.tree.parts[checked i].extra == old[checked i].extra) }
    }
    is_alone
}

comptime let CODE: Str = "use a.b
@cold
pub fn f[T: Copy](x: T, inout y: i64) -> i64 requires y > 0 {
    let s = f\"{x} and {g(y, 2):>4}\"
    y + 1
}

impl Show for T {
    type Item = i64
    pub fn one(self) -> i64 { 1 }
    fn two(self) -> Str { f\"{self.a}\" }
}

trait Add {
    fn add(self, b: i64) -> i64
    fn twice(self) -> i64 { self.add(2) }
}
fn last() { f(1, 2) }
"

@test
fn test_one_part_again() {
    var names = Names.new()
    var file = files.parse_file(CODE.to_string(), &names)
    assert(file.errors.is_empty())
    // `use`, `f`, `impl` with 3 members, `trait` with 2 and `last`.
    assert(file.tree.parts.len() == 10)
    assert(file.owner(3).unwrap_or(0) == 2 && file.owner(5).unwrap_or(0) == 2 && file.owner(8).unwrap_or(0) == 6)
    assert(file.owner(2).is_none() && file.owner(9).is_none())
    // More tokens, fewer, and as many as before.
    assert(change_part(&file, 1, "y + 1", "let z = [y, f(x, y)]\n    z[0] * f\"{z[1]}\".len()", &names))
    assert(change_part(&file, 1, "{x} and ", "", &names))
    assert(change_part(&file, 1, "f[T", "f2[T", &names))
    assert(change_part(&file, 4, "{ 1 }", "{ if self.a { 1 } else { 2 } }", &names))
    assert(change_part(&file, 5, "{self.a}", "{self.b.c():?}{1}", &names))
    assert(change_part(&file, 3, "Item = i64", "Item = List[i64]", &names))
    assert(change_part(&file, 6, "Add", "Add[T]", &names))
    assert(change_part(&file, 2, "for T", "for m.T[A]", &names))
    assert(change_part(&file, 7, "b: i64", "b: i64, c: i64", &names))
    assert(change_part(&file, 9, "f(1, 2)", "", &names))
    // The change is not all in the part, ends it early, adds another or has an error.
    assert(!change_part(&file, 0, "Add", "Sub", &names))
    assert(!change_part(&file, 9, "last() {", "last() { }\nfn more() {", &names))
    assert(!change_part(&file, 5, "fn two", "type B = A\n    fn two", &names))
    assert(!change_part(&file, 1, "requires y", "requires )", &names))
    assert(!file.errors.is_empty())
    assert(!change_part(&file, 1, "requires )", "requires y", &names))
    assert(file.errors.is_empty())
}
