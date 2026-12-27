//! The body of each function of the program without type arguments, as one line that says all that it means:
//!
//!     fn NAME, a tab, the parameters, the result and the body
//!
//! NAME is as in `types.rs`: `module::name`, `module::Type__method`, or `of module::Trait.method TYPE`. An expression is
//! `(kind parts):type@start-end`, a place too. A local is `%` and a number in the order of the text; behind the first one is its
//! type. Something that runs with a check has `checked ` in front. What the check of moves adds is left out: drops, and which locals change or need a drop.

use std::collections::HashMap;
use std::fmt::Write;

use ks_sema::*;

use crate::types::Types;

pub struct Functions<'a> {
    pub hir: &'a HirModule,
    pub types: &'a Types<'a>,
    /// By the number of the function.
    names: HashMap<usize, String>,
}

/// One function while it is written.
struct Writer<'a> {
    of: &'a Functions<'a>,
    id: usize,
    f: &'a HirFn,
    out: String,
    numbers: HashMap<usize, usize>,
}

/// `IoPrintln` -> `io_println`: of what `Debug` says, the name in front of the parts.
fn snake(value: &impl std::fmt::Debug) -> String {
    let text = format!("{value:?}");
    let name: String = text.chars().take_while(|c| c.is_alphanumeric()).collect();
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('_');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

/// True if nothing behind the expression runs.
fn ends(e: &HirExpr) -> bool {
    match &e.kind {
        HirExprKind::Return { .. } | HirExprKind::Break { .. } | HirExprKind::Continue { .. } => true,
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => b.tail.as_ref().is_some_and(|e| ends(e)),
        HirExprKind::If { then_block, else_branch: Some(other), .. } => then_block.tail.as_ref().is_some_and(|e| ends(e)) && ends(other),
        HirExprKind::Match { arms, .. } => arms.iter().all(|a| ends(&a.body)),
        _ => false,
    }
}

impl<'a> Functions<'a> {
    pub fn of(hir: &'a HirModule, types: &'a Types<'a>) -> Self {
        let mut names = HashMap::new();
        for ((module, name, args), id) in hir.origins.functions.iter().filter(|(_, id)| **id < hir.functions.len()) {
            let args = if args.is_empty() { String::new() } else { format!("[{}]", types.all(args).join(", ")) };
            let name = match hir.origins.trait_methods.get(id) {
                Some(m) => {
                    let args = if m.args.is_empty() { String::new() } else { format!("[{}]", types.all(&m.args).join(", ")) };
                    format!("of {}::{}.{} {}{args}", types.module(m.of.0), m.of.1, m.name, types.text(&m.ty))
                }
                None => format!("{}::{name}{args}", types.module(*module)),
            };
            names.insert(*id, name);
        }
        Functions { hir, types, names }
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for ((module, _, args), id) in &self.hir.origins.functions {
            let of_trait = self.hir.origins.trait_methods.get(id);
            let is_std = of_trait.map_or(*module, |m| m.module) == 0;
            let is_whole = of_trait.map_or(args.is_empty(), |m| m.args.is_empty() && !m.is_default);
            let Some(f) = self.hir.functions.get(*id) else { continue };
            // What the compiler makes for closures is a job of its own.
            if self.names[id].contains("closure") {
                continue;
            }
            lines.push(format!("{} {}\t{}", if is_std { "std" } else if is_whole { "fn" } else { "instance" }, self.names[id], Writer { of: self, id: *id, f, out: String::new(), numbers: HashMap::new() }.function()));
        }
        lines.sort();
        lines
    }
}

impl Writer<'_> {
    fn function(mut self) -> String {
        for p in &self.f.params {
            write!(self.out, "{} ", snake(&p.conv)).expect("a string takes all");
            self.local(p.local_id);
            self.out.push_str("; ");
        }
        let ret = self.of.types.text(&self.f.ret_ty);
        write!(self.out, "-> {ret} ").expect("a string takes all");
        for fact in self.of.hir.requires.get(&self.id).into_iter().flatten().flat_map(|r| &r.facts) {
            write!(self.out, "requires {} >=", fact.max).expect("a string takes all");
            for (term, factor) in &fact.terms {
                write!(self.out, " {factor}*{}", term.param).expect("a string takes all");
                term.fields.iter().for_each(|f| write!(self.out, ".{f}").expect("a string takes all"));
                self.out.push_str(if term.is_len { " len" } else if term.is_zero { " zero" } else { "" });
            }
            self.out.push_str("; ");
        }
        self.block(&self.f.body);
        self.out
    }

    fn local(&mut self, id: usize) {
        let next = self.numbers.len();
        let number = *self.numbers.entry(id).or_insert(next);
        write!(self.out, "%{number}").expect("a string takes all");
        if number == next {
            let ty = self.of.types.text(&self.f.locals[id].ty);
            write!(self.out, ":{ty}").expect("a string takes all");
        }
    }

    /// A block that is no expression, with its type.
    fn block(&mut self, b: &HirBlock) {
        self.inside(b);
        let ty = self.of.types.text(&b.ty);
        write!(self.out, ":{ty}").expect("a string takes all");
    }

    fn inside(&mut self, b: &HirBlock) {
        self.out.push('{');
        for s in &b.stmts {
            self.stmt(s);
            self.out.push_str("; ");
        }
        if let Some(tail) = &b.tail {
            self.expr(tail);
        }
        self.out.push('}');
    }

    /// One that is an expression of type `ty`. The type of a block whose end nothing reaches means nothing.
    fn block_value(&mut self, b: &HirBlock, ty: &Ty) {
        let is_unreached = b.tail.as_ref().map_or(b.ty != Ty::Unit, |e| ends(e));
        if b.ty == *ty || is_unreached { self.inside(b) } else { self.block(b) }
    }

    fn stmt(&mut self, s: &HirStmt) {
        match s {
            HirStmt::Let { local_id, value } => {
                self.out.push_str("let ");
                self.local(*local_id);
                self.out.push_str(" = ");
                self.expr(value);
            }
            HirStmt::BindBorrow { local_id, place } => {
                self.out.push_str("lend ");
                self.local(*local_id);
                self.out.push_str(" = ");
                self.place(place);
            }
            HirStmt::Hold { place, part } => {
                self.out.push_str("hold ");
                match part {
                    HoldPart::Len => self.out.push_str("len "),
                    HoldPart::Elements => self.out.push_str("elements "),
                    HoldPart::OtherElements(local) => {
                        self.out.push_str("others ");
                        self.local(*local);
                        self.out.push(' ');
                    }
                }
                self.place(place);
            }
            HirStmt::Assign { target, op, value, .. } => {
                write!(self.out, "{} ", snake(op)).expect("a string takes all");
                self.place(target);
                self.out.push(' ');
                self.expr(value);
            }
            HirStmt::For { var_local, start, end, body } => {
                self.out.push_str("for ");
                self.local(*var_local);
                self.out.push(' ');
                self.exprs([start, end]);
                self.out.push(' ');
                self.block(body);
            }
            HirStmt::While { cond, body } => {
                self.out.push_str("while ");
                self.expr(cond);
                self.out.push(' ');
                self.block(body);
            }
            HirStmt::Loop { body, breaks } => {
                self.out.push_str(if *breaks { "loop " } else { "endless " });
                self.block(body);
            }
            HirStmt::Defer(body) => {
                self.out.push_str("defer ");
                self.block(body);
            }
            HirStmt::ErrDefer(body) => {
                self.out.push_str("errdefer ");
                self.block(body);
            }
            HirStmt::Expr(e) => self.expr(e),
        }
    }

    fn end(&mut self, ty: &Ty, span: ks_syntax::Span) {
        let ty = self.of.types.text(ty);
        write!(self.out, "):{ty}@{}-{}", span.start, span.end).expect("a string takes all");
    }

    fn place(&mut self, p: &HirPlace) {
        match &p.kind {
            HirPlaceKind::Local(id) => {
                self.out.push('(');
                self.local(*id);
            }
            HirPlaceKind::Field { base, field_idx } => {
                write!(self.out, "(field {field_idx} ").expect("a string takes all");
                self.place(base);
            }
            HirPlaceKind::TupleIndex { base, index } => {
                write!(self.out, "(field {index} ").expect("a string takes all");
                self.place(base);
            }
            HirPlaceKind::Index { base, index } => {
                self.out.push_str("(index ");
                self.place(base);
                self.out.push(' ');
                self.expr(index);
            }
            HirPlaceKind::DerefCapture(base) => {
                self.out.push_str("(deref ");
                self.place(base);
            }
            HirPlaceKind::Call { call, .. } => {
                // The place around it has the same span and the `checked`.
                self.out.push_str("(call_place ");
                self.unmarked(call);
            }
        }
        self.end(&p.ty, p.span);
    }

    fn exprs<'e>(&mut self, all: impl IntoIterator<Item = &'e HirExpr>) {
        for (i, e) in all.into_iter().enumerate() {
            if i > 0 {
                self.out.push(' ');
            }
            self.expr(e);
        }
    }

    /// The parts of a literal, with the order in which they run if that is another one.
    fn fields(&mut self, fields: &[HirExpr], order: &[usize]) {
        if !order.iter().enumerate().all(|(i, o)| i == *o) {
            write!(self.out, " order {order:?}").expect("a string takes all");
        }
        for e in fields {
            self.out.push(' ');
            self.expr(e);
        }
    }

    fn pattern(&mut self, p: &HirPattern) {
        let all = |w: &mut Self, head: &str, parts: &[HirPattern]| {
            w.out.push_str(head);
            for (i, p) in parts.iter().enumerate() {
                w.out.push_str(if i > 0 { ", " } else { "" });
                w.pattern(p);
            }
            w.out.push(']');
        };
        match p {
            HirPattern::Wildcard => self.out.push('_'),
            HirPattern::Bind(id) => self.local(*id),
            HirPattern::IntLit(n) => write!(self.out, "{n}").expect("a string takes all"),
            HirPattern::BoolLit(b) => write!(self.out, "{b}").expect("a string takes all"),
            HirPattern::CharLit(c) => write!(self.out, "char:{c}").expect("a string takes all"),
            HirPattern::Variant { variant_idx, fields, .. } => all(self, &format!("variant {variant_idx}["), fields),
            HirPattern::Tuple(parts) | HirPattern::Struct(parts) => all(self, "parts[", parts),
        }
    }

    fn expr(&mut self, e: &HirExpr) {
        if self.of.hir.checked.contains(&(self.f.mod_idx, e.span)) {
            self.out.push_str("checked ");
        }
        self.unmarked(e);
    }

    /// `e` without its `checked`.
    fn unmarked(&mut self, e: &HirExpr) {
        use HirExprKind as K;
        let value = |w: &mut Self, text: String| w.out.push_str(&text);
        match &e.kind {
            // A place that is read has the place and type of the read.
            K::Place(p) => return self.place(p),
            K::MoveLocal(id) => {
                self.out.push_str("(move ");
                self.local(*id);
            }
            // The number behind a `-`.
            K::IntLit(i64::MIN) => value(self, format!("(int {}", i64::MIN.unsigned_abs())),
            K::IntVal(n) if *n == i128::MIN as u128 => value(self, format!("(int {n}")),
            K::IntLit(n) => value(self, format!("(int {n}")),
            K::U8Lit(n) => value(self, format!("(int {n}")),
            K::UsizeLit(n) => value(self, format!("(int {n}")),
            K::IntVal(n) if e.ty.is_signed_int() => value(self, format!("(int {}", *n as i128)),
            K::IntVal(n) => value(self, format!("(int {n}")),
            K::FloatLit(x) => value(self, format!("(float {x:?}")),
            K::BoolLit(b) => value(self, format!("({b}")),
            K::CharLit(c) => value(self, format!("(char {c}")),
            K::StrLit(s) => value(self, format!("(str {}", crate::types::quoted(s))),
            K::UnitLit => value(self, "(unit".into()),
            K::MoveField(p) => {
                self.out.push_str("(move ");
                self.place(p);
            }
            K::AddrOf(p) => {
                self.out.push_str("(address ");
                self.place(p);
            }
            K::FnItemLit(id) => value(self, format!("(function {}", self.of.names[id])),
            K::StructLit { fields, order, .. } => {
                self.out.push_str("(make");
                self.fields(fields, order);
            }
            K::EnumLit { variant_idx, fields, order, .. } => {
                write!(self.out, "(variant {variant_idx}").expect("a string takes all");
                self.fields(fields, order);
            }
            K::ArrayLit(parts) => {
                self.out.push_str("(array");
                self.fields(parts, &[]);
            }
            K::TupleLit(parts) => {
                self.out.push_str("(tuple");
                self.fields(parts, &[]);
            }
            K::ArrayFilled { value, .. } => {
                self.out.push_str("(filled ");
                self.expr(value);
            }
            K::TupleIndex { base, index } => {
                write!(self.out, "(field {index} ").expect("a string takes all");
                self.expr(base);
            }
            K::Try { expr, .. } => {
                self.out.push_str("(try ");
                self.expr(expr);
            }
            K::Slice { base, start, end } => {
                self.out.push_str("(slice ");
                self.expr(base);
                for part in [start, end] {
                    self.out.push(' ');
                    match part {
                        Some(e) => self.expr(e),
                        None => self.out.push('_'),
                    }
                }
            }
            K::Cast { expr, kind, .. } => {
                write!(self.out, "({}_cast ", snake(kind)).expect("a string takes all");
                self.expr(expr);
            }
            K::TryCast { expr, .. } => {
                self.out.push_str("(try_cast ");
                self.expr(expr);
            }
            K::Call { callee, args } => {
                match callee {
                    HirCallee::Fn(id) => write!(self.out, "(call {}", self.of.names.get(id).map_or("?", |n| n)),
                    HirCallee::ExternFn(id) => write!(self.out, "(call extern {}", self.of.hir.extern_fns[*id].name),
                    HirCallee::Builtin(b) => {
                        let types: Vec<String> = b.tys().into_iter().map(|t| self.of.types.text(t)).collect();
                        write!(self.out, "(call {}[{}]", snake(b), types.join(", "))
                    }
                }
                .expect("a string takes all");
                for arg in args {
                    self.out.push(' ');
                    match arg {
                        HirArg::Value(e) => self.expr(e),
                        HirArg::Inout(p) => {
                            self.out.push('&');
                            self.place(p);
                        }
                    }
                }
            }
            K::Unary { op, expr } => {
                write!(self.out, "({} ", snake(op)).expect("a string takes all");
                self.expr(expr);
            }
            K::Binary { op, lhs, rhs } => {
                write!(self.out, "({} ", snake(op)).expect("a string takes all");
                self.exprs([&**lhs, &**rhs]);
            }
            K::If { cond, then_block, else_branch } => {
                self.out.push_str("(if ");
                self.expr(cond);
                self.out.push(' ');
                self.block(then_block);
                if let Some(e) = else_branch {
                    self.out.push(' ');
                    self.expr(e);
                }
            }
            K::Match { scrutinee, arms } => {
                self.out.push_str("(match ");
                self.expr(scrutinee);
                for arm in arms {
                    self.out.push_str(" | ");
                    self.pattern(&arm.pattern);
                    self.out.push_str(" => ");
                    self.expr(&arm.body);
                }
            }
            K::Block(b) => {
                self.out.push_str("(block ");
                self.block_value(b, &e.ty);
            }
            K::Relaxed(b) => {
                self.out.push_str("(relaxed ");
                self.block_value(b, &e.ty);
            }
            K::Return { value, .. } => {
                self.out.push_str("(return");
                if let Some(e) = value {
                    self.out.push(' ');
                    self.expr(e);
                }
            }
            K::Break { .. } => self.out.push_str("(break"),
            K::Continue { .. } => self.out.push_str("(continue"),
            // Of later jobs: closures, and what std does with them, and `Simd`. The name alone, so that KS cannot be the same by chance.
            K::AddrOfLocal(_) | K::ClosureLit { .. } | K::CFnPtr(_) | K::BoxClosure { .. } | K::CallBoxedFn { .. } | K::ThreadSpawn { .. }
            | K::ScopeSpawn { .. } | K::TaskGroupSpawn { .. } | K::MutElemAccess { .. } | K::RcAccess { .. } | K::AddrAccess { .. }
            | K::ParFor { .. } | K::VectorFor { .. } | K::SimdOp { .. } | K::SimdLoad { .. } | K::SimdStore { .. } => {
                write!(self.out, "(later {}", snake(&e.kind)).expect("a string takes all");
            }
        }
        self.end(&e.ty, e.span);
    }
}
