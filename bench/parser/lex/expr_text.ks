// Expressions and statements of `compiler/` as `{:?}` of Rust writes those of `crates/ks_syntax`.

use parse.files
use base.errors.Span
use base.names
use base.names.Names
use parse.fstr
use base.text
use tree_text.Shown
use parse.tree
use parse.tree.Node
use parse.tree.NodeKind
use tree_text.int_of
use tree_text.push_literal
use tree_text.push_name
use tree_text.push_node
use tree_text.push_opt_name
use tree_text.push_span
use tree_text.push_type_arg
use tree_text.span_of

pub fn end_node(p: Shown, all: Names, n: Node, inout buf: String) {
    buf.push_str(", span: ")
    push_span(span_of(p, all, n.first, n.last), &buf)
    buf.push_str(" }")
}

// Where token `i` of the part starts.
fn start_of(p: Shown, all: Names, i: u32) -> u32 { span_of(p, all, i, i).start }

fn is_block(kind: NodeKind) -> bool { kind == NodeKind.Block || kind == NodeKind.ValueBlock }

fn push_exprs(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push('[')
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        push_expr(p, all, p.file.tree.number(p.part, at + i), &buf)
    }
    buf.push(']')
}

pub fn push_type_args(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push('[')
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        push_type_arg(p, all, p.file.tree.number(p.part, at + i), &buf)
    }
    buf.push(']')
}

pub fn push_names(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push('[')
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        push_name(p.file.tree.number(p.part, at + i), all, &buf)
    }
    buf.push(']')
}

pub fn push_opt_type(p: Shown, all: Names, id: u32, inout buf: String) {
    if id == tree.NONE {
        buf.push_str("None")
        return
    }
    buf.push_str("Some(")
    push_node(p, all, id, &buf)
    buf.push(')')
}

pub fn push_opt_expr(p: Shown, all: Names, id: u32, inout buf: String) {
    if id == tree.NONE {
        buf.push_str("None")
        return
    }
    buf.push_str("Some(")
    push_expr(p, all, id, &buf)
    buf.push(')')
}

fn push_args(p: Shown, all: Names, at: u32, count: u32, inout buf: String) {
    buf.push('[')
    for i in 0..count {
        if i > 0 { buf.push_str(", ") }
        let id = p.file.tree.number(p.part, at + i)
        let n = p.file.tree.node(p.part, id)
        let mark = match n.kind {
            NodeKind.InoutArg => "Inout",
            NodeKind.MoveArg => "Move",
            _ => "None",
        }
        let is_alone = n.kind != NodeKind.InoutArg && n.kind != NodeKind.MoveArg && n.kind != NodeKind.NamedArg
        let name = if is_alone { names.NO_NAME } else { n.b }
        buf.push_str("CallArg { name: ")
        push_opt_name(name, all, &buf)
        let value_at = start_of(p, all, if name == names.NO_NAME { n.first } else { n.first + 2 })
        buf.write_format(f", value_at: {value_at}, mark: {mark}, expr: ")
        push_expr(p, all, if is_alone { id } else { n.a }, &buf)
        end_node(p, all, n, &buf)
    }
    buf.push(']')
}

pub fn push_block(p: Shown, all: Names, id: u32, inout buf: String) { push_body(p, all, id, tree.NONE, &buf) }

// A block with the condition of `requires` as its first statement, if there is one.
pub fn push_body(p: Shown, all: Names, id: u32, requires: u32, inout buf: String) {
    let n = p.file.tree.node(p.part, id)
    assert(is_block(n.kind))
    let stmts = if n.kind == NodeKind.ValueBlock { n.b - 1 } else { n.b }
    buf.push_str("Block { stmts: [")
    if requires != tree.NONE {
        buf.push_str("Stmt { kind: ")
        wrapped(p, all, "Requires", requires, &buf)
        end_node(p, all, p.file.tree.node(p.part, requires), &buf)
        if stmts > 0 { buf.push_str(", ") }
    }
    for i in 0..stmts {
        if i > 0 { buf.push_str(", ") }
        push_stmt(p, all, p.file.tree.number(p.part, n.a + i), &buf)
    }
    buf.push_str("], tail: ")
    push_opt_expr(p, all, if stmts < n.b { p.file.tree.number(p.part, n.a + stmts) } else { tree.NONE }, &buf)
    end_node(p, all, n, &buf)
}

fn binary_name(kind: NodeKind) -> Str {
    match kind {
        NodeKind.Add => "Add",
        NodeKind.Sub => "Sub",
        NodeKind.Mul => "Mul",
        NodeKind.Div => "Div",
        NodeKind.Rem => "Rem",
        NodeKind.BitAnd => "BitAnd",
        NodeKind.BitOr => "BitOr",
        NodeKind.BitXor => "BitXor",
        NodeKind.Shl => "Shl",
        NodeKind.Shr => "Shr",
        NodeKind.EqualTo => "Eq",
        NodeKind.NotEqual => "Ne",
        NodeKind.Less => "Lt",
        NodeKind.LessEq => "Le",
        NodeKind.Greater => "Gt",
        NodeKind.GreaterEq => "Ge",
        NodeKind.And => "And",
        NodeKind.Or => "Or",
        _ => "",
    }
}

fn wrapped(p: Shown, all: Names, kind: Str, inner: u32, inout buf: String) {
    buf.write_format(f"{kind}(")
    push_expr(p, all, inner, &buf)
    buf.push(')')
}

fn wrapped_block(p: Shown, all: Names, kind: Str, block: u32, inout buf: String) {
    buf.write_format(f"{kind}(")
    push_block(p, all, block, &buf)
    buf.push(')')
}

fn named_block(p: Shown, all: Names, kind: Str, n: Node, inout buf: String) {
    buf.write_format(f"{kind} {{ name: ")
    push_name(n.a, all, &buf)
    buf.push_str(", body: ")
    push_block(p, all, n.b, &buf)
    buf.push_str(" }")
}

// The start of a variant with one expression in it: `Kind { field: Expr { .. }`.
fn first_field(p: Shown, all: Names, start: Str, value: u32, inout buf: String) {
    buf.push_str(start)
    push_expr(p, all, value, &buf)
}

pub fn push_expr(p: Shown, all: Names, id: u32, inout buf: String) {
    let n = p.file.tree.node(p.part, id)
    let (a, b) = (n.a, n.b)
    buf.push_str("Expr { kind: ")
    let op = binary_name(n.kind)
    if !op.is_empty() {
        buf.write_format(f"Binary {{ op: {op}, lhs: ")
        push_expr(p, all, a, &buf)
        first_field(p, all, ", rhs: ", b, &buf)
        buf.push_str(" }")
        end_node(p, all, n, &buf)
        return
    }
    match n.kind {
        NodeKind.Int => push_literal(p, all, n.last, &buf),
        NodeKind.Float => push_literal(p, all, n.last, &buf),
        NodeKind.Str => push_literal(p, all, n.last, &buf),
        NodeKind.Char => push_literal(p, all, n.last, &buf),
        NodeKind.Bool => buf.write_format(f"BoolLit({a != 0})"),
        NodeKind.Unit => buf.push_str("UnitLit"),
        NodeKind.Name => buf.write_format(f"Ident(\"{all.name(a)}\")"),
        NodeKind.FStr => {
            buf.push_str("FStr([")
            for i in 0..b {
                if i > 0 { buf.push_str(", ") }
                push_piece(p, all, p.file.tree.number(p.part, a + i), &buf)
            }
            buf.push_str("])")
        }
        NodeKind.TypeName => {
            buf.push_str("TypeApp { qualifier: ")
            push_opt_name(p.file.tree.number(p.part, b), all, &buf)
            buf.push_str(", name: ")
            push_name(a, all, &buf)
            buf.push_str(", type_args: ")
            push_type_args(p, all, b + 2, p.file.tree.number(p.part, b + 1), &buf)
            buf.push_str(" }")
        }
        NodeKind.Array => {
            buf.push_str("ArrayLit(")
            push_exprs(p, all, a, b, &buf)
            buf.push(')')
        }
        NodeKind.Tuple => {
            buf.push_str("TupleLit(")
            push_exprs(p, all, a, b, &buf)
            buf.push(')')
        }
        NodeKind.StructLit => push_struct(p, all, a, b, &buf),
        NodeKind.Field => {
            first_field(p, all, "Field { base: ", a, &buf)
            buf.push_str(", field: ")
            push_name(b, all, &buf)
            buf.push_str(" }")
        }
        NodeKind.TupleField => {
            first_field(p, all, "TupleIndex { base: ", a, &buf)
            let index = int_of(p, n.last)
            buf.write_format(f", index: {index.wrapping_to_u64()} }}")
        }
        NodeKind.Index => {
            first_field(p, all, "Index { base: ", a, &buf)
            first_field(p, all, ", index: ", b, &buf)
            buf.push_str(" }")
        }
        NodeKind.Slice => {
            first_field(p, all, "Slice { base: ", a, &buf)
            buf.push_str(", start: ")
            push_opt_expr(p, all, p.file.tree.number(p.part, b), &buf)
            buf.push_str(", end: ")
            push_opt_expr(p, all, p.file.tree.number(p.part, b + 1), &buf)
            buf.push_str(" }")
        }
        NodeKind.Call => {
            let count = p.file.tree.number(p.part, b)
            buf.push_str("Call { callee: ")
            push_name(a, all, &buf)
            buf.push_str(", type_args: ")
            push_type_args(p, all, b + 2, count, &buf)
            buf.push_str(", args: ")
            push_args(p, all, b + 2 + count, p.file.tree.number(p.part, b + 1), &buf)
            buf.push_str(" }")
        }
        NodeKind.CallValue => {
            first_field(p, all, "CallValue { callee: ", a, &buf)
            buf.push_str(", args: ")
            push_args(p, all, b + 1, p.file.tree.number(p.part, b), &buf)
            buf.push_str(" }")
        }
        NodeKind.MethodCall => {
            let count = p.file.tree.number(p.part, b + 1)
            first_field(p, all, "MethodCall { base: ", a, &buf)
            buf.push_str(", method: ")
            push_name(p.file.tree.number(p.part, b), all, &buf)
            buf.push_str(", type_args: ")
            push_type_args(p, all, b + 3, count, &buf)
            buf.push_str(", args: ")
            push_args(p, all, b + 3 + count, p.file.tree.number(p.part, b + 2), &buf)
            buf.push_str(" }")
        }
        NodeKind.Move => wrapped(p, all, "Move", a, &buf),
        NodeKind.Try => wrapped(p, all, "Try", a, &buf),
        NodeKind.Checked => wrapped(p, all, "Checked", a, &buf),
        NodeKind.Neg => {
            first_field(p, all, "Unary { op: Neg, expr: ", a, &buf)
            buf.push_str(" }")
        }
        NodeKind.Not => {
            first_field(p, all, "Unary { op: Not, expr: ", a, &buf)
            buf.push_str(" }")
        }
        NodeKind.If => {
            first_field(p, all, "If { cond: ", a, &buf)
            buf.push_str(", then_block: ")
            push_block(p, all, p.file.tree.number(p.part, b), &buf)
            buf.push_str(", else_branch: ")
            push_opt_expr(p, all, p.file.tree.number(p.part, b + 1), &buf)
            buf.push_str(" }")
        }
        NodeKind.Match => {
            first_field(p, all, "Match { scrutinee: ", a, &buf)
            buf.push_str(", arms: [")
            for i in 0..p.file.tree.number(p.part, b) {
                if i > 0 { buf.push_str(", ") }
                let arm = p.file.tree.node(p.part, p.file.tree.number(p.part, b + 1 + i))
                buf.push_str("MatchArm { pattern: ")
                push_node(p, all, arm.a, &buf)
                first_field(p, all, ", body: ", arm.b, &buf)
                end_node(p, all, arm, &buf)
            }
            buf.push_str("] }")
        }
        NodeKind.Closure => push_closure(p, all, a, b, &buf),
        NodeKind.Block => wrapped_block(p, all, "Block", id, &buf),
        NodeKind.ValueBlock => wrapped_block(p, all, "Block", id, &buf),
        NodeKind.Unsafe => wrapped_block(p, all, "Unsafe", a, &buf),
        NodeKind.Relaxed => wrapped_block(p, all, "Relaxed", a, &buf),
        NodeKind.Comptime => wrapped_block(p, all, "Comptime", a, &buf),
        NodeKind.CancelShield => wrapped_block(p, all, "CancelShield", a, &buf),
        NodeKind.TaskGroup => named_block(p, all, "TaskGroup", n, &buf),
        NodeKind.Region => named_block(p, all, "Region", n, &buf),
        NodeKind.ParFor => push_par_for(p, all, a, b, &buf),
        NodeKind.VectorFor => {
            buf.push_str("VectorFor { var: ")
            push_name(p.file.tree.number(p.part, b), all, &buf)
            first_field(p, all, ", start: ", p.file.tree.number(p.part, b + 1), &buf)
            first_field(p, all, ", end: ", p.file.tree.number(p.part, b + 2), &buf)
            let width = p.file.tree.number(p.part, b + 3)
            if width == tree.NONE {
                buf.push_str(", width: None")
            } else {
                let value = int_of(p, width)
                let shown = if value > 18446744073709551615u128 { 0u128 } else { value }
                buf.write_format(f", width: Some({shown})")
            }
            buf.push_str(", body: ")
            push_block(p, all, a, &buf)
            buf.push_str(" }")
        }
        NodeKind.Return => {
            buf.push_str("Return(")
            push_opt_expr(p, all, a, &buf)
            buf.push(')')
        }
        NodeKind.Break => buf.push_str("Break"),
        NodeKind.Continue => buf.push_str("Continue"),
        _ => assert(false),
    }
    end_node(p, all, n, &buf)
}

// The text between the quotes of the f-string at token `i`.
fn fstr_text(p: Shown, i: u32) -> Str {
    if i & tree.INNER != 0 {
        let at = p.file.inner.list[checked files.inner_index(p.part, i)].value
        return p.file.inner.str_text(p.file.inner.strs[checked at.to_usize()], "")
    }
    let at = p.file.tokens.list[checked (p.part.token + i).to_usize()].value
    let lit = p.file.tokens.strs[checked at.to_usize()]
    p.file.tokens.str_text(lit, p.file.src.as_str())
}

fn push_piece(p: Shown, all: Names, id: u32, inout buf: String) {
    let n = p.file.tree.node(p.part, id)
    if n.kind == NodeKind.FStrText {
        var text_of = String.new()
        fstr.unescaped(fstr_text(p, n.first)[checked n.a.to_usize()..n.b.to_usize()], &text_of)
        buf.push_str("Literal(")
        text.debug_str(text_of.as_str(), &buf)
        buf.push(')')
        return
    }
    first_field(p, all, "Placeholder { expr: ", n.a, &buf)
    var numbers: Array[u32, 6] = [0, 32, 0, 0, 0, 0]
    if n.kind == NodeKind.FStrFormat {
        for i in 0..6usize { numbers[i] = p.file.tree.number(p.part, n.b + 2 + i.wrapping_to_u32()) }
    }
    let flags = numbers[0]
    let align = match flags & tree.ALIGN {
        0 => "Default",
        1 => "Left",
        2 => "Right",
        _ => "Center",
    }
    let (is_debug, is_lower, is_upper) = (flags & tree.DEBUG != 0, flags & tree.LOWER_HEX != 0, flags & tree.UPPER_HEX != 0)
    buf.write_format(f", spec: FmtSpec {{ debug: {is_debug}, lower_hex: {is_lower}, upper_hex: {is_upper}, binary: {flags & tree.BINARY != 0}")
    buf.write_format(f", align: {align}, fill: ")
    text.debug_char(numbers[1].try_to_char().unwrap(), &buf)
    buf.push_str(", width: ")
    push_opt_u64(flags & tree.HAS_WIDTH != 0, tree.join_u64(numbers[2], numbers[3]), &buf)
    buf.push_str(", precision: ")
    push_opt_u64(flags & tree.HAS_PRECISION != 0, tree.join_u64(numbers[4], numbers[5]), &buf)
    let start = start_of(p, all, n.first)
    buf.push_str(" }, span: ")
    push_span(Span(start: start + p.file.tree.number(p.part, n.b), end: start + p.file.tree.number(p.part, n.b + 1)), &buf)
    buf.push_str(" }")
}

fn push_opt_u64(is_there: bool, value: u64, inout buf: String) {
    if is_there { buf.write_format(f"Some({value})") } else { buf.push_str("None") }
}

fn push_struct(p: Shown, all: Names, name: u32, at: u32, inout buf: String) {
    let count = p.file.tree.number(p.part, at)
    buf.push_str("StructLit { name: ")
    push_name(name, all, &buf)
    buf.push_str(", type_args: ")
    push_type_args(p, all, at + 2, count, &buf)
    buf.push_str(", fields: [")
    for i in 0..p.file.tree.number(p.part, at + 1) {
        if i > 0 { buf.push_str(", ") }
        let init = p.file.tree.node(p.part, p.file.tree.number(p.part, at + 2 + count + i))
        buf.push_str("FieldInit { name: ")
        push_name(init.a, all, &buf)
        buf.write_format(f", value_at: {start_of(p, all, init.first + 2)}, value: ")
        push_expr(p, all, init.b, &buf)
        end_node(p, all, init, &buf)
    }
    buf.push_str("] }")
}

fn push_closure(p: Shown, all: Names, body: u32, at: u32, inout buf: String) {
    let (captures, params) = (p.file.tree.number(p.part, at + 1), p.file.tree.number(p.part, at + 2))
    buf.push_str("Closure { captures: [")
    for i in 0..captures {
        if i > 0 { buf.push_str(", ") }
        let c = p.file.tree.node(p.part, p.file.tree.number(p.part, at + 3 + i))
        let mode = if c.kind == NodeKind.MoveCapture { "Move" } else { "Inout" }
        buf.write_format(f"ClosureCapture {{ mode: {mode}, name: ")
        push_name(c.a, all, &buf)
        end_node(p, all, c, &buf)
    }
    buf.push_str("], params: [")
    for i in 0..params {
        if i > 0 { buf.push_str(", ") }
        let c = p.file.tree.node(p.part, p.file.tree.number(p.part, at + 3 + captures + i))
        buf.write_format(f"ClosureParam {{ is_inout: {c.kind == NodeKind.InoutClosureParam}, name: ")
        push_name(c.a, all, &buf)
        buf.push_str(", ty: ")
        push_opt_type(p, all, c.b, &buf)
        end_node(p, all, c, &buf)
    }
    buf.push_str("], ret_ty: ")
    push_opt_type(p, all, p.file.tree.number(p.part, at), &buf)
    first_field(p, all, ", body: ", body, &buf)
    buf.push_str(" }")
}

fn push_par_for(p: Shown, all: Names, body: u32, at: u32, inout buf: String) {
    buf.push_str("ParFor { idx_var: ")
    push_opt_name(p.file.tree.number(p.part, at), all, &buf)
    buf.push_str(", var: ")
    push_name(p.file.tree.number(p.part, at + 1), all, &buf)
    let end = p.file.tree.number(p.part, at + 3)
    if end == tree.NONE {
        wrapped(p, all, ", iter: Slice", p.file.tree.number(p.part, at + 2), &buf)
    } else {
        first_field(p, all, ", iter: Range { start: ", p.file.tree.number(p.part, at + 2), &buf)
        first_field(p, all, ", end: ", end, &buf)
        buf.push_str(" }")
    }
    buf.push_str(", grain: ")
    push_opt_expr(p, all, p.file.tree.number(p.part, at + 4), &buf)
    buf.push_str(", reduce: ")
    let reduce = p.file.tree.number(p.part, at + 5)
    if reduce == tree.NONE {
        buf.push_str("None")
    } else {
        let n = p.file.tree.node(p.part, reduce)
        buf.push_str("Some(ParReduce { op: ")
        match n.b {
            0 => buf.push_str("Add"),
            1 => buf.push_str("Mul"),
            2 => buf.push_str("Min"),
            3 => buf.push_str("Max"),
            _ => wrapped(p, all, "Custom", n.b - 4, &buf),
        }
        first_field(p, all, ", init: ", n.a, &buf)
        end_node(p, all, n, &buf)
        buf.push(')')
    }
    buf.push_str(", body: ")
    push_block(p, all, body, &buf)
    buf.push_str(" }")
}

fn push_binding(p: Shown, all: Names, is_var: bool, name: u32, ty: u32, value: u32, inout buf: String) {
    buf.write_format(f"Binding {{ mutable: {is_var}, name: ")
    push_name(name, all, &buf)
    buf.push_str(", ty: ")
    push_opt_type(p, all, ty, &buf)
    first_field(p, all, ", value: ", value, &buf)
    buf.push_str(" }")
}

fn push_tuple_binding(p: Shown, all: Names, is_var: bool, value: u32, at: u32, inout buf: String) {
    buf.write_format(f"TupleBinding {{ mutable: {is_var}, names: ")
    push_names(p, all, at + 2, p.file.tree.number(p.part, at + 1), &buf)
    buf.push_str(", ty: ")
    push_opt_type(p, all, p.file.tree.number(p.part, at), &buf)
    first_field(p, all, ", value: ", value, &buf)
    buf.push_str(" }")
}

pub fn push_stmt(p: Shown, all: Names, id: u32, inout buf: String) {
    let n = p.file.tree.node(p.part, id)
    let (a, b) = (n.a, n.b)
    buf.push_str("Stmt { kind: ")
    if !tree.is_statement(n.kind) {
        wrapped(p, all, "Expr", id, &buf)
        end_node(p, all, n, &buf)
        return
    }
    match n.kind {
        NodeKind.Let => push_binding(p, all, false, a, tree.NONE, b, &buf),
        NodeKind.Var => push_binding(p, all, true, a, tree.NONE, b, &buf),
        NodeKind.TypedLet => push_binding(p, all, false, a, p.file.tree.number(p.part, b), p.file.tree.number(p.part, b + 1), &buf),
        NodeKind.TypedVar => push_binding(p, all, true, a, p.file.tree.number(p.part, b), p.file.tree.number(p.part, b + 1), &buf),
        NodeKind.TupleLet => push_tuple_binding(p, all, false, a, b, &buf),
        NodeKind.TupleVar => push_tuple_binding(p, all, true, a, b, &buf),
        NodeKind.ForRange => {
            buf.push_str("For { var: ")
            push_name(p.file.tree.number(p.part, b), all, &buf)
            first_field(p, all, ", start: ", p.file.tree.number(p.part, b + 1), &buf)
            first_field(p, all, ", end: ", p.file.tree.number(p.part, b + 2), &buf)
            buf.push_str(", body: ")
            push_block(p, all, a, &buf)
            buf.push_str(" }")
        }
        NodeKind.ForEach => {
            buf.push_str("ForIter { bindings: ")
            push_names(p, all, b + 3, p.file.tree.number(p.part, b + 2), &buf)
            buf.write_format(f", is_tuple: {p.file.tree.number(p.part, b + 1) == 1}")
            first_field(p, all, ", iter: ", p.file.tree.number(p.part, b), &buf)
            buf.push_str(", body: ")
            push_block(p, all, a, &buf)
            buf.push_str(" }")
        }
        NodeKind.While => {
            first_field(p, all, "While { cond: ", a, &buf)
            buf.push_str(", body: ")
            push_block(p, all, b, &buf)
            buf.push_str(" }")
        }
        NodeKind.Loop => {
            buf.push_str("Loop { body: ")
            push_block(p, all, a, &buf)
            buf.push_str(" }")
        }
        NodeKind.Defer => wrapped_block(p, all, "Defer", a, &buf),
        NodeKind.ErrDefer => wrapped_block(p, all, "ErrDefer", a, &buf),
        _ => {
            first_field(p, all, "Assign { target: ", a, &buf)
            buf.push_str(", op: ")
            n.kind.show(&buf)
            first_field(p, all, ", value: ", b, &buf)
            buf.push_str(" }")
        }
    }
    end_node(p, all, n, &buf)
}
