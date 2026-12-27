// Nodes and errors of `compiler/` as `{:?}` of Rust writes those of `crates/ks_syntax`.

use parse.syntax_errors
use base.errors.Report
use expr_text
use parse.files
use parse.files.File
use base.errors.Span
use base.names
use base.names.Names
use base.text
use parse.lexer.IntLit
use parse.tree
use parse.tree.Part
use parse.tree.NodeKind

pub fn push_span(s: Span, inout buf: String) {
    buf.write_format(f"Span {{ start: {s.start}, end: {s.end} }}")
}

pub fn push_name(id: u32, all: Names, inout buf: String) {
    buf.write_format(f"\"{all.name(id)}\"")
}

pub fn push_opt_name(id: u32, all: Names, inout buf: String) {
    if id == names.NO_NAME { buf.push_str("None") } else { buf.write_format(f"Some(\"{all.name(id)}\")") }
}

// A file and the part whose nodes are shown now.
pub type Shown {
    pub file: File,
    pub part: Part,
}

pub fn span_of(p: Shown, all: Names, first: u32, last: u32) -> Span {
    p.file.span(p.part, first, last, all)
}

// Token `i` of the part, as errors show it.
pub fn push_literal(p: Shown, all: Names, i: u32, inout buf: String) {
    if i & tree.INNER != 0 {
        syntax_errors.push_token(p.file.inner, files.inner_index(p.part, i), "", all, &buf)
    } else {
        syntax_errors.push_token(p.file.tokens, (p.part.token + i).to_usize(), p.file.src.as_str(), all, &buf)
    }
}

// Token `i`, which is an integer.
fn int_lit(p: Shown, i: u32) -> IntLit {
    if i & tree.INNER != 0 {
        let at = p.file.inner.list[checked files.inner_index(p.part, i)].value
        return p.file.inner.ints[checked at.to_usize()]
    }
    let at = p.file.tokens.list[checked (p.part.token + i).to_usize()].value
    p.file.tokens.ints[checked at.to_usize()]
}

pub fn int_of(p: Shown, i: u32) -> u128 { int_lit(p, i).value }

// The nodes at `count` places of `extra` from `at` on, as a list.
pub fn push_list(p: Shown, all: Names, at: u32, count: u32, are_args: bool, inout buf: String) {
    buf.push('[')
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        let id = p.file.tree.number(p.part, at + i)
        if are_args { push_type_arg(p, all, id, &buf) } else { push_node(p, all, id, &buf) }
    }
    buf.push(']')
}

pub fn push_type_arg(p: Shown, all: Names, id: u32, inout buf: String) {
    let n = p.file.tree.node(p.part, id)
    if n.kind == NodeKind.ConstInt {
        buf.write_format(f"ConstInt({tree.join_u64(n.a, n.b)}, ")
        push_span(span_of(p, all, n.first, n.last), &buf)
    } else if is_type(n.kind) {
        buf.push_str("Type(")
        push_node(p, all, id, &buf)
    } else {
        buf.push_str("ConstExpr(")
        expr_text.push_expr(p, all, id, &buf)
    }
    buf.push(')')
}

pub fn is_type(kind: NodeKind) -> bool {
    match kind {
        NodeKind.UnitType => true,
        NodeKind.NameType => true,
        NodeKind.AppType => true,
        NodeKind.TupleType => true,
        NodeKind.PtrType => true,
        NodeKind.FnType => true,
        NodeKind.CFnType => true,
        _ => false,
    }
}

fn push_named(p: Shown, all: Names, name: u32, qualifier: u32, inout buf: String) {
    buf.push_str("Named { qualifier: ")
    push_opt_name(qualifier, all, &buf)
    buf.push_str(", name: ")
    push_name(name, all, &buf)
    buf.push_str(", args: ")
}

// A type or pattern.
pub fn push_node(p: Shown, all: Names, id: u32, inout buf: String) {
    let n = p.file.tree.node(p.part, id)
    let (a, b) = (n.a, n.b)
    buf.push_str(if is_type(n.kind) { "TypeExpr { kind: " } else { "Pattern { kind: " })
    match n.kind {
        NodeKind.UnitType => buf.push_str("Unit"),
        NodeKind.NameType => {
            push_named(p, all, a, b, &buf)
            buf.push_str("[] }")
        }
        NodeKind.AppType => {
            push_named(p, all, a, p.file.tree.number(p.part, b), &buf)
            push_list(p, all, b + 2, p.file.tree.number(p.part, b + 1), true, &buf)
            buf.push_str(" }")
        }
        NodeKind.TupleType => push_tuple(p, all, a, b, &buf),
        NodeKind.PtrType => {
            buf.push_str("Ptr(")
            push_node(p, all, a, &buf)
            buf.push(')')
        }
        NodeKind.FnType => {
            push_fn(p, all, "Fn", a, b, &buf)
            let marks = p.file.tree.number(p.part, a)
            let (sendable, sync) = (marks & tree.SENDABLE_MARK != 0, marks & tree.SYNC_MARK != 0)
            buf.write_format(f", marks: FnMarks {{ sendable: {sendable}, sync: {sync} }} }}")
        }
        NodeKind.CFnType => {
            push_fn(p, all, "CFn", a, b, &buf)
            buf.push_str(" }")
        }
        NodeKind.AnyPattern => buf.push_str("Wildcard"),
        NodeKind.NamePattern => buf.write_format(f"Ident(\"{all.name(a)}\")"),
        NodeKind.IntPattern => {
            buf.write_format(f"IntLit({tree.join_u64(a, b).wrapping_to_i64()}, ")
            push_opt_name(int_lit(p, n.last).suffix, all, &buf)
            buf.push(')')
        }
        NodeKind.BoolPattern => buf.write_format(f"BoolLit({a != 0})"),
        NodeKind.CharPattern => {
            buf.push_str("CharLit(")
            text.debug_char(a.try_to_char().unwrap(), &buf)
            buf.push(')')
        }
        NodeKind.TuplePattern => push_tuple(p, all, a, b, &buf),
        NodeKind.VariantPattern => push_variant(p, all, a, b, &buf),
        _ => assert(false),
    }
    buf.push_str(", span: ")
    push_span(span_of(p, all, n.first, n.last), &buf)
    buf.push_str(" }")
}

fn push_tuple(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push_str("Tuple(")
    push_list(p, all, at, count, false, &buf)
    buf.push(')')
}

fn push_fn(p: Shown, all: Names, kind: Str, at: u32, count: u32, inout buf: String) {
    buf.push_str(kind)
    buf.push_str(" { params: ")
    push_list(p, all, at + 2, count, false, &buf)
    buf.push_str(", ret: ")
    push_node(p, all, p.file.tree.number(p.part, at + 1), &buf)
}

fn push_variant(p: Shown, all: Names, name: u32, at: u32, inout buf: String) {
    buf.push_str("Variant { mod_name: ")
    push_opt_name(p.file.tree.number(p.part, at), all, &buf)
    buf.push_str(", enum_name: ")
    push_opt_name(p.file.tree.number(p.part, at + 1), all, &buf)
    buf.push_str(", variant: ")
    push_name(name, all, &buf)
    buf.push_str(", fields: [")
    for i in 0..p.file.tree.number(p.part, at + 3) {
        if i > 0 { buf.push_str(", ") }
        buf.push_str("FieldPattern { field: ")
        push_opt_name(p.file.tree.number(p.part, at + 4 + 2 * i), all, &buf)
        buf.push_str(", pattern: ")
        push_node(p, all, p.file.tree.number(p.part, at + 5 + 2 * i), &buf)
        buf.push_str(" }")
    }
    buf.push_str("], rest: ")
    let rest = p.file.tree.number(p.part, at + 2)
    if rest == tree.NONE {
        buf.push_str("None")
    } else {
        buf.push_str("Some(")
        push_span(span_of(p, all, rest, rest), &buf)
        buf.push(')')
    }
    buf.push_str(" }")
}

pub fn push_report(e: Report, inout buf: String) {
    buf.push_str("ParseError { code: \"")
    e.code.show(&buf)
    buf.push_str("\", message: ")
    text.debug_str(e.message.as_str(), &buf)
    buf.push_str(", hint: ")
    match e.hint {
        Some(hint) => {
            buf.push_str("Some(")
            text.debug_str(hint.as_str(), &buf)
            buf.push(')')
        }
        None => buf.push_str("None"),
    }
    buf.push_str(", span: ")
    push_span(e.span, &buf)
    buf.push_str(", fixes: [")
    for (i, fix) in e.fixes.iter().enumerate() {
        if i > 0 { buf.push_str(", ") }
        buf.push_str("Fix { label: ")
        text.debug_str(fix.label.as_str(), &buf)
        buf.push_str(", applicability: ")
        fix.applicability.show(&buf)
        buf.push_str(", edits: [")
        for (k, edit) in fix.edits.iter().enumerate() {
            if k > 0 { buf.push_str(", ") }
            buf.push_str("TextEdit { span: ")
            push_span(edit.span, &buf)
            buf.push_str(", replacement: ")
            text.debug_str(edit.replacement.as_str(), &buf)
            buf.push_str(", label: ")
            text.debug_str(edit.label.as_str(), &buf)
            buf.push_str(" }")
        }
        buf.push_str("] }")
    }
    buf.push_str("] }")
}
