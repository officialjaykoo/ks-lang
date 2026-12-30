// Tokens, tree and errors as `{:?}` of Rust writes them. Types with fields have `@derive(Debug)`, which gives
// the same text; that of enums does not (`Shape.Dot`, not `Dot`), so they are written here.

use ast.ArgMark
use ast.AssignOp
use ast.Attr
use ast.BinOp
use ast.Block
use ast.CaptureMode
use ast.Expr
use ast.ExprKind
use ast.FStrPart
use ast.FmtAlign
use ast.FmtSpec
use ast.ItemKind
use ast.ParIter
use ast.ParReduce
use ast.ParReduceOp
use ast.ParamConv
use ast.PatternKind
use ast.RetPlace
use ast.StmtKind
use ast.TypeArg
use ast.TypeExprKind
use ast.UnaryOp
use diag.Applicability
use lexer.LexError
use lexer.Suffix
use lexer.TokenKind
use parser.ParseError
use text

// `Name(a)`
fn one[A: Debug](name: Str, a: A, inout buf: String) {
    buf.push_str(name)
    buf.push('(')
    a.debug(&buf)
    buf.push(')')
}

// `Name { a: 1`, to go on with `field`.
fn first[A: Debug](name: Str, field_name: Str, a: A, inout buf: String) {
    buf.push_str(name)
    buf.push_str(" { ")
    buf.push_str(field_name)
    buf.push_str(": ")
    a.debug(&buf)
}

fn field[A: Debug](name: Str, a: A, inout buf: String) {
    buf.push_str(", ")
    buf.push_str(name)
    buf.push_str(": ")
    a.debug(&buf)
}

// `{:?}` of a `Box` has no `Box(..)` in Rust.
fn boxed(e: Option[Box[Expr]], inout buf: String) {
    match e {
        Some(e) => one("Some", e.value(), &buf),
        None => buf.push_str("None"),
    }
}

fn boxed_field(name: Str, e: Option[Box[Expr]], inout buf: String) {
    buf.push_str(", ")
    buf.push_str(name)
    buf.push_str(": ")
    boxed(e, &buf)
}

fn close(inout buf: String) {
    buf.push_str(" }")
}

fn str_in(name: Str, s: Str, inout buf: String) {
    buf.push_str(name)
    buf.push('(')
    text.debug_str(s, &buf)
    buf.push(')')
}

fn char_in(c: char, inout buf: String) {
    buf.push_str("CharLit(")
    text.debug_char(c, &buf)
    buf.push(')')
}

fn float_in(v: f64, suffix: Suffix, inout buf: String) {
    buf.push_str("FloatLit(")
    text.debug_f64(v, &buf)
    buf.push_str(", ")
    suffix.debug(&buf)
    buf.push(')')
}

fn int_in(v: u128, suffix: Suffix, inout buf: String) {
    buf.write_format(f"IntLit({v}, ")
    suffix.debug(&buf)
    buf.push(')')
}

impl Debug for Suffix {
    fn debug(self, inout buf: String) { self.name.debug(&buf) }
}

impl Debug for TokenKind {
    fn debug(self, inout buf: String) {
        match self {
            TokenKind.FloatLit(v, suffix) => float_in(v, suffix, &buf),
            TokenKind.IntLit(v, suffix) => int_in(v, suffix, &buf),
            TokenKind.StrLit(s) => str_in("StrLit", s.as_str(), &buf),
            TokenKind.FStrLit(s) => str_in("FStrLit", s.as_str(), &buf),
            TokenKind.CharLit(c) => char_in(c, &buf),
            TokenKind.Ident(s) => str_in("Ident", s.as_str(), &buf),
            _ => self.show(&buf),
        }
    }
}

impl Debug for LexError {
    fn debug(self, inout buf: String) {
        buf.push_str("LexError { message: ")
        text.debug_str(self.message.as_str(), &buf)
        field("span", self.span, &buf)
        close(&buf)
    }
}

impl Debug for ParseError {
    fn debug(self, inout buf: String) {
        buf.push_str("ParseError { code: ")
        text.debug_str(f"{self.code}".to_string().as_str(), &buf)
        buf.push_str(", message: ")
        text.debug_str(self.message.as_str(), &buf)
        field("hint", self.hint, &buf)
        field("span", self.span, &buf)
        field("fixes", self.fixes, &buf)
        close(&buf)
    }
}

impl Debug for Applicability { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for ParamConv { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for RetPlace { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for AssignOp { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for UnaryOp { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for BinOp { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for ArgMark { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for CaptureMode { fn debug(self, inout buf: String) { self.show(&buf) } }
impl Debug for FmtAlign { fn debug(self, inout buf: String) { self.show(&buf) } }

// Its strings are text of the source, which may have any character.
impl Debug for Attr {
    fn debug(self, inout buf: String) {
        first("Attr", "name", self.name, &buf)
        buf.push_str(", args: [")
        for (i, a) in self.args.iter().enumerate() {
            if i > 0 { buf.push_str(", ") }
            text.debug_str(a.as_str(), &buf)
        }
        buf.push(']')
        field("expr_args", self.expr_args, &buf)
        field("span", self.span, &buf)
        close(&buf)
    }
}

impl Debug for Block {
    fn debug(self, inout buf: String) {
        first("Block", "stmts", self.stmts, &buf)
        boxed_field("tail", self.tail, &buf)
        field("span", self.span, &buf)
        close(&buf)
    }
}

impl Debug for ParReduce {
    fn debug(self, inout buf: String) {
        first("ParReduce", "op", self.op, &buf)
        field("init", self.init.value(), &buf)
        field("span", self.span, &buf)
        close(&buf)
    }
}

impl Debug for ItemKind {
    fn debug(self, inout buf: String) {
        match self {
            ItemKind.Fn(d) => one("Fn", d, &buf),
            ItemKind.ExternFn(d) => one("ExternFn", d, &buf),
            ItemKind.Type(d) => one("Type", d, &buf),
            ItemKind.Enum(d) => one("Enum", d, &buf),
            ItemKind.Trait(d) => one("Trait", d, &buf),
            ItemKind.Impl(d) => one("Impl", d, &buf),
            ItemKind.Use(path) => one("Use", path, &buf),
            ItemKind.ComptimeConst(name, ty, value) => {
                first("ComptimeConst", "name", name, &buf)
                field("ty", ty, &buf)
                field("value", value, &buf)
                close(&buf)
            }
            ItemKind.ComptimeBlock(b) => one("ComptimeBlock", b, &buf),
        }
    }
}

impl Debug for TypeExprKind {
    fn debug(self, inout buf: String) {
        match self {
            TypeExprKind.Unit => buf.push_str("Unit"),
            TypeExprKind.Named(qualifier, name, args) => {
                first("Named", "qualifier", qualifier, &buf)
                field("name", name, &buf)
                field("args", args, &buf)
                close(&buf)
            }
            TypeExprKind.Tuple(types) => one("Tuple", types, &buf),
            TypeExprKind.Ptr(inner) => one("Ptr", inner.value(), &buf),
            TypeExprKind.Fn(params, ret, marks) => {
                first("Fn", "params", params, &buf)
                field("ret", ret.value(), &buf)
                field("marks", marks, &buf)
                close(&buf)
            }
            TypeExprKind.CFn(params, ret) => {
                first("CFn", "params", params, &buf)
                field("ret", ret.value(), &buf)
                close(&buf)
            }
        }
    }
}

impl Debug for TypeArg {
    fn debug(self, inout buf: String) {
        match self {
            TypeArg.Type(t) => one("Type", t, &buf),
            TypeArg.ConstInt(v, span) => {
                buf.write_format(f"ConstInt({v}, ")
                span.debug(&buf)
                buf.push(')')
            }
            TypeArg.ConstExpr(e) => one("ConstExpr", e, &buf),
        }
    }
}

impl Debug for StmtKind {
    fn debug(self, inout buf: String) {
        match self {
            StmtKind.Binding(mutable, name, ty, value) => {
                first("Binding", "mutable", mutable, &buf)
                field("name", name, &buf)
                field("ty", ty, &buf)
                field("value", value, &buf)
                close(&buf)
            }
            StmtKind.TupleBinding(mutable, names, ty, value) => {
                first("TupleBinding", "mutable", mutable, &buf)
                field("names", names, &buf)
                field("ty", ty, &buf)
                field("value", value, &buf)
                close(&buf)
            }
            StmtKind.Assign(target, op, value) => {
                first("Assign", "target", target, &buf)
                field("op", op, &buf)
                field("value", value, &buf)
                close(&buf)
            }
            StmtKind.For(variable, start, end, body) => {
                first("For", "var", variable, &buf)
                field("start", start, &buf)
                field("end", end, &buf)
                field("body", body, &buf)
                close(&buf)
            }
            StmtKind.ForIter(bindings, is_tuple, iter, body) => {
                first("ForIter", "bindings", bindings, &buf)
                field("is_tuple", is_tuple, &buf)
                field("iter", iter, &buf)
                field("body", body, &buf)
                close(&buf)
            }
            StmtKind.While(cond, body) => {
                first("While", "cond", cond, &buf)
                field("body", body, &buf)
                close(&buf)
            }
            StmtKind.Loop(body) => {
                first("Loop", "body", body, &buf)
                close(&buf)
            }
            StmtKind.Defer(b) => one("Defer", b, &buf),
            StmtKind.ErrDefer(b) => one("ErrDefer", b, &buf),
            StmtKind.Requires(e) => one("Requires", e, &buf),
            StmtKind.Expr(e) => one("Expr", e, &buf),
        }
    }
}

impl Debug for PatternKind {
    fn debug(self, inout buf: String) {
        match self {
            PatternKind.Wildcard => buf.push_str("Wildcard"),
            PatternKind.Ident(name) => one("Ident", name, &buf),
            PatternKind.IntLit(v) => one("IntLit", v, &buf),
            PatternKind.BoolLit(v) => one("BoolLit", v, &buf),
            PatternKind.CharLit(c) => char_in(c, &buf),
            PatternKind.Variant(mod_name, enum_name, variant, fields, rest) => {
                first("Variant", "mod_name", mod_name, &buf)
                field("enum_name", enum_name, &buf)
                field("variant", variant, &buf)
                field("fields", fields, &buf)
                field("rest", rest, &buf)
                close(&buf)
            }
            PatternKind.Tuple(pats) => one("Tuple", pats, &buf),
        }
    }
}

impl Debug for FmtSpec {
    fn debug(self, inout buf: String) {
        first("FmtSpec", "debug", self.debug, &buf)
        field("lower_hex", self.lower_hex, &buf)
        field("upper_hex", self.upper_hex, &buf)
        field("binary", self.binary, &buf)
        field("align", self.align, &buf)
        buf.push_str(", fill: ")
        text.debug_char(self.fill, &buf)
        field("width", self.width, &buf)
        field("precision", self.precision, &buf)
        close(&buf)
    }
}

impl Debug for FStrPart {
    fn debug(self, inout buf: String) {
        match self {
            FStrPart.Literal(s) => str_in("Literal", s.as_str(), &buf),
            FStrPart.Placeholder(expr, spec, span) => {
                first("Placeholder", "expr", expr, &buf)
                field("spec", spec, &buf)
                field("span", span, &buf)
                close(&buf)
            }
        }
    }
}

impl Debug for ParReduceOp {
    fn debug(self, inout buf: String) {
        match self {
            ParReduceOp.Add => buf.push_str("Add"),
            ParReduceOp.Mul => buf.push_str("Mul"),
            ParReduceOp.Min => buf.push_str("Min"),
            ParReduceOp.Max => buf.push_str("Max"),
            ParReduceOp.Custom(e) => one("Custom", e.value(), &buf),
        }
    }
}

impl Debug for ParIter {
    fn debug(self, inout buf: String) {
        match self {
            ParIter.Range(start, end) => {
                first("Range", "start", start.value(), &buf)
                field("end", end.value(), &buf)
                close(&buf)
            }
            ParIter.Slice(e) => one("Slice", e.value(), &buf),
        }
    }
}

impl Debug for ExprKind {
    fn debug(self, inout buf: String) {
        match self {
            ExprKind.IntLit(v, suffix) => int_in(v, suffix, &buf),
            ExprKind.FloatLit(v, suffix) => float_in(v, suffix, &buf),
            ExprKind.BoolLit(v) => one("BoolLit", v, &buf),
            ExprKind.StrLit(s) => str_in("StrLit", s.as_str(), &buf),
            ExprKind.FStr(parts) => one("FStr", parts, &buf),
            ExprKind.CharLit(c) => char_in(c, &buf),
            ExprKind.UnitLit => buf.push_str("UnitLit"),
            ExprKind.Ident(name) => one("Ident", name, &buf),
            ExprKind.TypeApp(qualifier, name, type_args) => {
                first("TypeApp", "qualifier", qualifier, &buf)
                field("name", name, &buf)
                field("type_args", type_args, &buf)
                close(&buf)
            }
            ExprKind.Move(e) => one("Move", e.value(), &buf),
            ExprKind.Try(e) => one("Try", e.value(), &buf),
            ExprKind.ArrayLit(elems) => one("ArrayLit", elems, &buf),
            ExprKind.TupleLit(elems) => one("TupleLit", elems, &buf),
            ExprKind.TupleIndex(base, index) => {
                first("TupleIndex", "base", base.value(), &buf)
                field("index", index, &buf)
                close(&buf)
            }
            ExprKind.StructLit(name, type_args, fields) => {
                first("StructLit", "name", name, &buf)
                field("type_args", type_args, &buf)
                field("fields", fields, &buf)
                close(&buf)
            }
            ExprKind.Field(base, field_name) => {
                first("Field", "base", base.value(), &buf)
                field("field", field_name, &buf)
                close(&buf)
            }
            ExprKind.MethodCall(base, method, type_args, args) => {
                first("MethodCall", "base", base.value(), &buf)
                field("method", method, &buf)
                field("type_args", type_args, &buf)
                field("args", args, &buf)
                close(&buf)
            }
            ExprKind.Index(base, index) => {
                first("Index", "base", base.value(), &buf)
                field("index", index.value(), &buf)
                close(&buf)
            }
            ExprKind.Checked(e) => one("Checked", e.value(), &buf),
            ExprKind.Slice(base, start, end) => {
                first("Slice", "base", base.value(), &buf)
                boxed_field("start", start, &buf)
                boxed_field("end", end, &buf)
                close(&buf)
            }
            ExprKind.Call(callee, type_args, args) => {
                first("Call", "callee", callee, &buf)
                field("type_args", type_args, &buf)
                field("args", args, &buf)
                close(&buf)
            }
            ExprKind.CallValue(callee, args) => {
                first("CallValue", "callee", callee.value(), &buf)
                field("args", args, &buf)
                close(&buf)
            }
            ExprKind.Unary(op, expr) => {
                first("Unary", "op", op, &buf)
                field("expr", expr.value(), &buf)
                close(&buf)
            }
            ExprKind.Binary(op, lhs, rhs) => {
                first("Binary", "op", op, &buf)
                field("lhs", lhs.value(), &buf)
                field("rhs", rhs.value(), &buf)
                close(&buf)
            }
            ExprKind.If(cond, then_block, else_branch) => {
                first("If", "cond", cond.value(), &buf)
                field("then_block", then_block, &buf)
                boxed_field("else_branch", else_branch, &buf)
                close(&buf)
            }
            ExprKind.Match(scrutinee, arms) => {
                first("Match", "scrutinee", scrutinee.value(), &buf)
                field("arms", arms, &buf)
                close(&buf)
            }
            ExprKind.Closure(captures, params, ret_ty, body) => {
                first("Closure", "captures", captures, &buf)
                field("params", params, &buf)
                field("ret_ty", ret_ty, &buf)
                field("body", body.value(), &buf)
                close(&buf)
            }
            ExprKind.Block(b) => one("Block", b, &buf),
            ExprKind.Unsafe(b) => one("Unsafe", b, &buf),
            ExprKind.Relaxed(b) => one("Relaxed", b, &buf),
            ExprKind.CancelShield(b) => one("CancelShield", b, &buf),
            ExprKind.Comptime(b) => one("Comptime", b, &buf),
            ExprKind.ParFor(idx_var, variable, iter, grain, reduce, body) => {
                first("ParFor", "idx_var", idx_var, &buf)
                field("var", variable, &buf)
                field("iter", iter, &buf)
                boxed_field("grain", grain, &buf)
                field("reduce", reduce, &buf)
                field("body", body, &buf)
                close(&buf)
            }
            ExprKind.VectorFor(variable, start, end, width, body) => {
                first("VectorFor", "var", variable, &buf)
                field("start", start.value(), &buf)
                field("end", end.value(), &buf)
                field("width", width, &buf)
                field("body", body, &buf)
                close(&buf)
            }
            ExprKind.TaskGroup(name, body) => {
                first("TaskGroup", "name", name, &buf)
                field("body", body, &buf)
                close(&buf)
            }
            ExprKind.Region(name, body) => {
                first("Region", "name", name, &buf)
                field("body", body, &buf)
                close(&buf)
            }
            ExprKind.Return(e) => {
                buf.push_str("Return(")
                boxed(e, &buf)
                buf.push(')')
            },
            ExprKind.Break => buf.push_str("Break"),
            ExprKind.Continue => buf.push_str("Continue"),
        }
    }
}
