// What the comparison with the Rust parser (`bench/parser/run.py part-compare`) does not see.

use lexer
use lexer.TokenKind
use names.Names
use parser.Parser

fn parse_types(src: Str, inout names: Names) -> Parser {
    let tokens = lexer.lex(src, &names)
    var p = Parser.new(src.to_string(), move tokens)
    while !p.at(TokenKind.Eof) {
        p.start_part()
        assert(p.parse_type().is_ok())
        p.end_part()
        let _ = p.eat(TokenKind.Nl)
    }
    p
}

fn parse_stmts(src: Str, inout names: Names) -> Parser {
    let tokens = lexer.lex(src, &names)
    var p = Parser.new(src.to_string(), move tokens)
    while !p.at(TokenKind.Eof) {
        p.start_part()
        assert(p.parse_stmt().is_ok())
        p.end_part()
        let _ = p.eat(TokenKind.Nl)
    }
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
