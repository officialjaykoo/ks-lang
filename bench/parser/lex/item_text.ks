// Items of `compiler/` as `{:?}` of Rust writes those of `crates/ks_syntax`.

use expr_text.end_node
use expr_text.push_block
use expr_text.push_body
use expr_text.push_expr
use expr_text.push_names
use expr_text.push_opt_type
use expr_text.push_type_args
use base.errors.Span
use parse.lexer.TokenKind
use parse.lexer.Tokens
use base.names
use base.names.Names
use base.text
use parse.tree
use parse.tree.Node
use parse.tree.NodeKind
use tree_text.Shown
use tree_text.push_name
use tree_text.push_node
use tree_text.push_opt_name
use tree_text.push_span
use tree_text.span_of

// The item that part `which` is or starts. Gives the part behind it and its members.
pub fn push_item(inout p: Shown, all: Names, which: usize, inout buf: String) -> usize {
    p.part = p.file.tree.parts[checked which].clone()
    let n = p.file.tree.node(p.part, p.part.node_count - 1)
    assert(n.kind == NodeKind.Item)
    let decl = p.file.tree.node(p.part, n.a)
    let count = p.file.tree.number(p.part, n.b + 1)
    buf.push_str("Item { attrs: [")
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        push_attribute(p, all, p.file.tree.node(p.part, p.file.tree.number(p.part, n.b + 2 + i)), &buf)
    }
    buf.write_format(f"], is_pub: {p.file.tree.number(p.part, n.b) == 1}, kind: ")
    match decl.kind {
        NodeKind.Fn => {
            buf.push_str("Fn(")
            push_fn(p, all, decl, &buf)
        }
        NodeKind.ExternFn => {
            buf.push_str("ExternFn(")
            push_extern_fn(p, all, decl, &buf)
        }
        NodeKind.Type => {
            buf.push_str("Type(")
            push_type_def(p, all, decl, &buf)
        }
        NodeKind.Enum => {
            buf.push_str("Enum(")
            push_enum(p, all, decl, &buf)
        }
        NodeKind.Use => {
            buf.push_str("Use(")
            push_names(p, all, decl.a, decl.b, &buf)
        }
        NodeKind.ComptimeBlock => {
            buf.push_str("ComptimeBlock(")
            push_block(p, all, decl.a, &buf)
        }
        NodeKind.ComptimeLet => {
            buf.push_str("ComptimeConst { name: ")
            push_name(decl.a, all, &buf)
            buf.push_str(", ty: ")
            push_opt_type(p, all, p.file.tree.number(p.part, decl.b), &buf)
            buf.push_str(", value: ")
            push_expr(p, all, p.file.tree.number(p.part, decl.b + 1), &buf)
            buf.push_str(" }")
        }
        NodeKind.Trait => push_trait(&p, all, which, decl, &buf)
        NodeKind.Impl => push_impl(&p, all, which, decl, &buf)
        _ => assert(false)
    }
    p.part = p.file.tree.parts[checked which].clone()
    if decl.kind != NodeKind.ComptimeLet { buf.push(')') }
    let has_members = decl.kind == NodeKind.Trait || decl.kind == NodeKind.Impl
    buf.push_str(", span: ")
    push_span(span_of(p, all, n.first, if has_members { p.part.close } else { n.last }), &buf)
    buf.push_str(" }\n")
    which + 1 + p.part.members.to_usize()
}

// A number or text as an argument of an attribute.
fn push_value(tokens: Tokens, i: usize, src: Str, all: Names, inout buf: String) {
    let t = tokens.list[checked i]
    let at = t.value.to_usize()
    match t.kind {
        TokenKind.IntLit => buf.write_format(f"{tokens.ints[checked at].value}")
        TokenKind.FloatLit => buf.push_str(text.show_f64(tokens.floats[checked at].value).as_str())
        TokenKind.StrLit => buf.push_str(tokens.str_text(tokens.strs[checked at], src))
        _ => buf.push_str(all.name(t.value))
    }
}

fn push_attribute(p: Shown, all: Names, n: Node, inout buf: String) {
    buf.push_str("Attr { name: ")
    push_name(n.a, all, &buf)
    buf.push_str(", args: [")
    let count = p.file.tree.number(p.part, n.b)
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        let at = (p.part.token + p.file.tree.number(p.part, n.b + 2 + i)).to_usize()
        var arg = String.new()
        push_value(p.file.tokens, at, p.file.src.as_str(), all, &arg)
        let next = p.file.tokens.list[checked at + 1].kind
        if next == TokenKind.Eq || next == TokenKind.Colon {
            arg.push('=')
            let is_negative = p.file.tokens.list[checked at + 2].kind == TokenKind.Minus
            if is_negative { arg.push('-') }
            push_value(p.file.tokens, if is_negative { at + 3 } else { at + 2 }, p.file.src.as_str(), all, &arg)
        }
        text.debug_str(arg.as_str(), &buf)
    }
    buf.push_str("], expr_args: [")
    for i in 0..p.file.tree.number(p.part, n.b + 1) {
        if i > 0 { buf.push_str(", ") }
        push_expr(p, all, p.file.tree.number(p.part, n.b + 2 + count + i), &buf)
    }
    buf.push(']')
    end_node(p, all, n, &buf)
}

fn push_generics(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push('[')
    var is_first = true
    for i in 0..count {
        let n = p.file.tree.node(p.part, p.file.tree.number(p.part, at + i))
        if n.kind == NodeKind.AssocBound { continue }
        if !is_first { buf.push_str(", ") }
        is_first = false
        let is_comptime = n.kind == NodeKind.ComptimeGeneric
        buf.write_format(f"GenericParam {{ is_comptime: {is_comptime}, name: ")
        push_name(n.a, all, &buf)
        buf.push_str(", const_ty: ")
        push_opt_type(p, all, if is_comptime { n.b } else { tree.NONE }, &buf)
        buf.push_str(", bounds: ")
        if is_comptime { buf.push_str("[]") } else { push_names(p, all, n.b + 1, p.file.tree.number(p.part, n.b), &buf) }
        buf.push_str(", assoc: [")
        if !is_comptime { push_assoc_bounds(p, all, at, count, i, &buf) }
        buf.push(']')
        end_node(p, all, n, &buf)
    }
    buf.push(']')
}

// Those of the generic with number `which`: the first one of its name has them all.
fn push_assoc_bounds(p: Shown, all: Names, at: u32, count: u32, which: u32, inout buf: String) {
    let owner = p.file.tree.node(p.part, p.file.tree.number(p.part, at + which)).a
    for i in 0..which {
        let n = p.file.tree.node(p.part, p.file.tree.number(p.part, at + i))
        if n.kind == NodeKind.Generic && n.a == owner { return }
    }
    var is_first = true
    for i in which + 1..count {
        let n = p.file.tree.node(p.part, p.file.tree.number(p.part, at + i))
        if n.kind != NodeKind.AssocBound || p.file.tree.number(p.part, n.b) != owner { continue }
        if !is_first { buf.push_str(", ") }
        is_first = false
        buf.push_str("AssocBound { name: ")
        push_name(n.a, all, &buf)
        buf.push_str(", bounds: ")
        push_names(p, all, n.b + 3, p.file.tree.number(p.part, n.b + 2), &buf)
        buf.push_str(", equals: ")
        push_opt_type(p, all, p.file.tree.number(p.part, n.b + 1), &buf)
        end_node(p, all, n, &buf)
    }
}

fn push_params(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push('[')
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        let n = p.file.tree.node(p.part, p.file.tree.number(p.part, at + i))
        let (mode, is_self) = match n.kind {
            NodeKind.Param => ("Let", false),
            NodeKind.InoutParam => ("Inout", false),
            NodeKind.MoveParam => ("Sink", false),
            NodeKind.ComptimeParam => ("Comptime", false),
            NodeKind.SelfParam => ("Let", true),
            NodeKind.InoutSelfParam => ("Inout", true),
            NodeKind.MoveSelfParam => ("Sink", true),
            _ => ("Comptime", true),
        }
        buf.write_format(f"Param {{ conv: {mode}, name: ")
        push_name(if is_self { names.SELF } else { n.a }, all, &buf)
        buf.write_format(f", is_self: {is_self}, ty: ")
        if is_self {
            buf.push_str("TypeExpr { kind: Named { qualifier: None, name: \"Self\", args: [] }, span: ")
            push_span(span_of(p, all, n.last, n.last), &buf)
            buf.push_str(" }")
        } else {
            push_node(p, all, n.b, &buf)
        }
        end_node(p, all, n, &buf)
    }
    buf.push(']')
}

fn push_fn(p: Shown, all: Names, n: Node, inout buf: String) {
    let at = n.b
    let flags = p.file.tree.number(p.part, at)
    let (generics, params) = (p.file.tree.number(p.part, at + 4), p.file.tree.number(p.part, at + 5))
    buf.write_format(f"FnDef {{ is_unsafe: {flags & tree.UNSAFE != 0}, is_relaxed: {flags & tree.FAST_MATH != 0}, ")
    buf.write_format(f"is_cold: {flags & tree.COLD != 0}, name: ")
    push_name(n.a, all, &buf)
    buf.push_str(", generics: ")
    push_generics(p, all, at + 6, generics, &buf)
    buf.push_str(", params: ")
    push_params(p, all, at + 6 + generics, params, &buf)
    buf.push_str(", ret_ty: ")
    push_opt_type(p, all, p.file.tree.number(p.part, at + 1), &buf)
    let place = if flags & tree.LET_PLACE != 0 { "Some(Let)" } else if flags & tree.INOUT_PLACE != 0 { "Some(Inout)" } else { "None" }
    buf.write_format(f", ret_place: {place}, body: ")
    push_body(p, all, p.file.tree.number(p.part, at + 3), p.file.tree.number(p.part, at + 2), &buf)
    end_node(p, all, n, &buf)
}

fn push_extern_fn(p: Shown, all: Names, n: Node, inout buf: String) {
    let abi = p.file.tokens.list[checked (p.part.token + p.file.tree.number(p.part, n.b)).to_usize()].value
    buf.push_str("ExternFnDef { abi: ")
    text.debug_str(p.file.tokens.str_text(p.file.tokens.strs[checked abi.to_usize()], p.file.src.as_str()), &buf)
    buf.push_str(", name: ")
    push_name(n.a, all, &buf)
    buf.push_str(", params: ")
    push_params(p, all, n.b + 3, p.file.tree.number(p.part, n.b + 2), &buf)
    buf.push_str(", ret_ty: ")
    push_opt_type(p, all, p.file.tree.number(p.part, n.b + 1), &buf)
    end_node(p, all, n, &buf)
}

fn push_fields(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push('[')
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        let n = p.file.tree.node(p.part, p.file.tree.number(p.part, at + i))
        buf.write_format(f"FieldDef {{ is_pub: {n.kind == NodeKind.PubFieldDef}, name: ")
        if n.a == names.NO_NAME { buf.write_format(f"\"_{i}\"") } else { push_name(n.a, all, &buf) }
        buf.push_str(", ty: ")
        push_node(p, all, n.b, &buf)
        end_node(p, all, n, &buf)
    }
    buf.push(']')
}

// `Kind { name: "..", generics: [..]`
fn start_def(p: Shown, all: Names, kind: Str, name: u32, at: u32, count: u32, inout buf: String) {
    buf.push_str(kind)
    buf.push_str(" { name: ")
    push_name(name, all, &buf)
    buf.push_str(", generics: ")
    push_generics(p, all, at, count, &buf)
}

fn push_type_def(p: Shown, all: Names, n: Node, inout buf: String) {
    let generics = p.file.tree.number(p.part, n.b)
    start_def(p, all, "TypeDef", n.a, n.b + 2, generics, &buf)
    buf.push_str(", fields: ")
    push_fields(p, all, n.b + 2 + generics, p.file.tree.number(p.part, n.b + 1), &buf)
    end_node(p, all, n, &buf)
}

fn push_enum(p: Shown, all: Names, n: Node, inout buf: String) {
    let generics = p.file.tree.number(p.part, n.b)
    start_def(p, all, "EnumDef", n.a, n.b + 2, generics, &buf)
    buf.push_str(", variants: [")
    for i in 0..p.file.tree.number(p.part, n.b + 1) {
        if i > 0 { buf.push_str(", ") }
        let v = p.file.tree.node(p.part, p.file.tree.number(p.part, n.b + 2 + generics + i))
        buf.push_str("VariantDef { name: ")
        push_name(v.a, all, &buf)
        buf.push_str(", fields: ")
        push_fields(p, all, v.b + 1, p.file.tree.number(p.part, v.b), &buf)
        end_node(p, all, v, &buf)
    }
    buf.push(']')
    end_node(p, all, n, &buf)
}

// The root of member `which`, which is shown now.
fn show_member(inout p: Shown, which: usize) -> Node {
    p.part = p.file.tree.parts[checked which].clone()
    p.file.tree.node(p.part, p.part.node_count - 1)
}

// The end of an impl or trait, part `which`: its place goes on to its `}`.
fn end_members(inout p: Shown, all: Names, which: usize, n: Node, inout buf: String) {
    p.part = p.file.tree.parts[checked which].clone()
    buf.push_str("], span: ")
    push_span(span_of(p, all, n.first, p.part.close), &buf)
    buf.push_str(" }")
}

fn push_trait(inout p: Shown, all: Names, which: usize, n: Node, inout buf: String) {
    let end = which + 1 + p.part.members.to_usize()
    buf.push_str("Trait(")
    start_def(p, all, "TraitDef", n.a, n.b + 1, p.file.tree.number(p.part, n.b), &buf)
    buf.push_str(", assoc_types: [")
    var is_first = true
    for i in which + 1..end {
        let m = show_member(&p, i)
        if m.kind != NodeKind.AssocType { continue }
        if !is_first { buf.push_str(", ") }
        is_first = false
        push_name(m.a, all, &buf)
    }
    buf.push_str("], methods: [")
    is_first = true
    for i in which + 1..end {
        let m = show_member(&p, i)
        if m.kind != NodeKind.Fn { continue }
        if !is_first { buf.push_str(", ") }
        is_first = false
        let (generics, params) = (p.file.tree.number(p.part, m.b + 4), p.file.tree.number(p.part, m.b + 5))
        start_def(p, all, "TraitMethod", m.a, m.b + 6, generics, &buf)
        buf.push_str(", params: ")
        push_params(p, all, m.b + 6 + generics, params, &buf)
        buf.push_str(", ret_ty: ")
        push_opt_type(p, all, p.file.tree.number(p.part, m.b + 1), &buf)
        buf.push_str(", default_body: ")
        let body = p.file.tree.number(p.part, m.b + 3)
        if body == tree.NONE {
            buf.push_str("None")
        } else {
            buf.push_str("Some(")
            push_block(p, all, body, &buf)
            buf.push(')')
        }
        end_node(p, all, m, &buf)
    }
    end_members(&p, all, which, n, &buf)
}

fn push_impl(inout p: Shown, all: Names, which: usize, n: Node, inout buf: String) {
    let end = which + 1 + p.part.members.to_usize()
    let generics = p.file.tree.number(p.part, n.b + 4)
    buf.write_format(f"Impl(ImplDef {{ is_unsafe: {p.file.tree.number(p.part, n.b + 3) == 1}, generics: ")
    push_generics(p, all, n.b + 6, generics, &buf)
    buf.push_str(", trait_mod: ")
    push_opt_name(p.file.tree.number(p.part, n.b), all, &buf)
    buf.push_str(", trait_name: ")
    push_opt_name(p.file.tree.number(p.part, n.b + 1), all, &buf)
    buf.push_str(", target_mod: ")
    push_opt_name(p.file.tree.number(p.part, n.b + 2), all, &buf)
    buf.push_str(", target: ")
    push_name(n.a, all, &buf)
    buf.push_str(", target_args: ")
    push_type_args(p, all, n.b + 6 + generics, p.file.tree.number(p.part, n.b + 5), &buf)
    buf.push_str(", assoc_types: [")
    var is_first = true
    for i in which + 1..end {
        let m = show_member(&p, i)
        if m.kind != NodeKind.AssocType { continue }
        if !is_first { buf.push_str(", ") }
        is_first = false
        buf.push('(')
        push_name(m.a, all, &buf)
        buf.push_str(", ")
        push_node(p, all, m.b, &buf)
        buf.push_str(", ")
        push_span(span_of(p, all, m.first, m.last), &buf)
        buf.push(')')
    }
    buf.push_str("], methods: [")
    is_first = true
    for i in which + 1..end {
        let m = show_member(&p, i)
        if m.kind != NodeKind.Fn { continue }
        if !is_first { buf.push_str(", ") }
        is_first = false
        buf.write_format(f"ImplMethod {{ is_pub: {p.file.tree.number(p.part, m.b) & tree.PUB != 0}, def: ")
        push_fn(p, all, m, &buf)
        buf.push_str(" }")
    }
    end_members(&p, all, which, n, &buf)
}
