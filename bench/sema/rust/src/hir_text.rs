//! The body of each function of the program without type arguments, as one line that says all that it means:
//!
//!     fn NAME, a tab, the parameters, the result and the body
//!
//! NAME is as in `types.rs`: `module::name`, `module::Type__method`, or `of module::Trait.method TYPE`. An expression is
//! `(kind parts):type@start-end`, a place too. A local is `%` and a number in the order of the text; behind the first one is its
//! type. Something that runs with a check has `checked ` in front. A closure has its body in it, with locals of its own for what
//! it captures: `(closure [copy %2:i64 = (%0):i64@7-8] let %3:i64; -> i64 BODY)`. What the check of moves adds is left out: drops, and which locals change or need a drop.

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
    /// By the number of the closure they are in, plus 1, and their own. What the closure captures comes from `CAPTURED` on.
    numbers: HashMap<(usize, usize), usize>,
    count: usize,
    /// The closure whose body `f` is, plus 1.
    body: usize,
    /// The counter of a `par for` that a local is a copy of.
    same: HashMap<(usize, usize), usize>,
    /// Whether what a closure captures is a pointer.
    is_ptr: HashMap<(usize, usize), bool>,
}

const CAPTURED: usize = 1 << 32;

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
        let names = hir.origins.functions.values().filter(|id| **id < hir.functions.len()).map(|id| (*id, types.function(*id))).collect();
        Functions { hir, types, names }
    }

    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        for ((module, _, args), id) in &self.hir.origins.functions {
            let of_trait = self.hir.origins.trait_methods.get(id);
            let is_std = of_trait.map_or(*module, |m| m.module) == 0;
            let is_whole = of_trait.map_or(args.is_empty(), |m| m.args.is_empty() && !m.is_default);
            let Some(f) = self.hir.functions.get(*id) else { continue };
            let texts = &self.hir.origins.accesses;
            let text = match texts.get(id) {
                _ if self.names[id].starts_with("std::__soa_List__") => "(columns)".into(),
                Some(text) => text.clone(),
                None if !texts.is_empty() => continue,
                None => Writer { of: self, id: *id, f, out: String::new(), numbers: HashMap::new(), count: 0, body: 0, same: HashMap::new(), is_ptr: HashMap::new() }.function(),
            };
            lines.push(format!("{} {}\t{}", if is_std { "std" } else if is_whole { "fn" } else { "instance" }, self.names[id], text));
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
        let next = self.count;
        let of = *self.same.get(&(self.body, id)).unwrap_or(&id);
        let number = *self.numbers.entry((self.body, of)).or_insert(next);
        self.count = self.count.max(number + 1);
        write!(self.out, "%{number}").expect("a string takes all");
        if number == next {
            let ty = self.of.types.text(&self.f.locals[id].ty);
            write!(self.out, ":{ty}").expect("a string takes all");
        }
    }

    /// The number of what the closure around captures, if the place is that and no part of it.
    fn captured(&self, p: &HirPlace) -> Option<usize> {
        let field = |p: &HirPlace| match &p.kind {
            HirPlaceKind::Field { base, field_idx } if self.body > 0 && matches!(base.kind, HirPlaceKind::Local(0)) => Some(*field_idx),
            _ => None,
        };
        let is_ptr = |i: usize| self.is_ptr[&(self.body, i)];
        match &p.kind {
            HirPlaceKind::DerefCapture(base) => field(base).filter(|i| is_ptr(*i)),
            _ => field(p).filter(|i| !is_ptr(*i)),
        }
    }

    fn closure(&mut self, id: usize, fields: &[HirExpr]) {
        let hir = self.of.hir;
        let closure = &hir.closures[id];
        let f = &hir.functions[closure.call_fn_id];
        let (outer, body) = (self.body, id + 1);
        self.out.push_str("(closure [");
        let fields = if hir.structs[closure.env_struct_id].fields[0].0 == "_dummy" { &[] } else { fields };
        for (i, e) in fields.iter().enumerate() {
            self.out.push_str(if i > 0 { ", " } else { "" });
            let from_outer = |p: &HirPlace| match p.kind {
                HirPlaceKind::Field { field_idx, .. } => self.is_ptr[&(outer, field_idx)],
                _ => false,
            };
            let ptr = match &e.kind {
                HirExprKind::AddrOfLocal(_) => true,
                HirExprKind::Place(p) => from_outer(p),
                _ => false,
            };
            self.is_ptr.insert((body, i), ptr);
            let (ty, is_changed) = match &e.ty {
                Ty::CapturePtr { ty, mutable } if ptr => (&**ty, *mutable),
                ty => (ty, false),
            };
            let is_moved = matches!(e.kind, HirExprKind::MoveLocal(_));
            self.out.push_str(if is_moved { "move " } else if is_changed { "inout " } else if ptr { "let " } else { "copy " });
            let number = self.count;
            self.count += 1;
            self.numbers.insert((body, CAPTURED + i), number);
            let text = self.of.types.text(ty);
            write!(self.out, "%{number}:{text} = (").expect("a string takes all");
            match &e.kind {
                HirExprKind::AddrOfLocal(local) | HirExprKind::MoveLocal(local) => self.local(*local),
                HirExprKind::Place(HirPlace { kind: HirPlaceKind::Local(local), .. }) => self.local(*local),
                HirExprKind::Place(HirPlace { kind: HirPlaceKind::Field { field_idx, .. }, .. }) => {
                    let number = self.numbers[&(outer, CAPTURED + field_idx)];
                    write!(self.out, "%{number}").expect("a string takes all");
                }
                _ => unreachable!("a local, or what is captured already"),
            }
            self.end(ty, e.span);
        }
        self.out.push_str("] ");
        let f = std::mem::replace(&mut self.f, f);
        self.body = body;
        for p in &self.f.params[1..] {
            write!(self.out, "{} ", snake(&p.conv)).expect("a string takes all");
            self.local(p.local_id);
            self.out.push_str("; ");
        }
        // A closure that runs once first puts what it took in variables of its own.
        for stmt in &self.f.body.stmts {
            if let HirStmt::Let { local_id, value: HirExpr { kind: HirExprKind::MoveField(HirPlace { kind: HirPlaceKind::Field { field_idx, .. }, .. }), .. } } = stmt {
                let number = self.numbers[&(body, CAPTURED + field_idx)];
                self.numbers.insert((body, *local_id), number);
            }
        }
        let ret = self.of.types.text(&self.f.ret_ty);
        write!(self.out, "-> {ret} ").expect("a string takes all");
        self.expr(self.f.body.tail.as_ref().expect("the body is an expression"));
        self.f = f;
        self.body = outer;
    }

    /// The `par for` in a block that the checker made around it.
    fn par_block<'e>(&self, b: &'e HirBlock) -> Option<&'e HirExpr> {
        let is_made = |s: &HirStmt| match s {
            HirStmt::Let { local_id, .. } => self.f.locals[*local_id].name.starts_with("__par_"),
            // What a closure around the loop has captured is lent to it.
            HirStmt::BindBorrow { local_id, place } => {
                self.f.locals[*local_id].name.starts_with("__par_") || b.tail.as_ref().is_some_and(|e| e.span == place.span) || b.stmts.iter().any(|s| matches!(s, HirStmt::Let { local_id, .. } if self.f.locals[*local_id].name.starts_with("__par_")))
            }
            _ => false,
        };
        if !is_made(b.stmts.first()?) {
            return None;
        }
        let values = b.stmts.iter().filter_map(|s| if let HirStmt::Let { value, .. } = s { Some(value) } else { None });
        b.tail.as_deref().into_iter().chain(values).find(|e| matches!(e.kind, HirExprKind::ParFor { .. }))
    }

    /// `(par_for START END or KIND LIST.., GRAIN INIT OPERATOR [CAPTURES] STRIDES {BODY}`, without what the checker adds to it.
    fn par_for(&mut self, e: &HirExpr, around: &[HirStmt]) {
        use HirExprKind as K;
        let K::ParFor { start, end, grain, env_struct_id, env_fields, env_written, kernel_fn_id, reduce_init, acc_ty, .. } = &e.kind else { unreachable!() };
        let hir = self.of.hir;
        let locals = &self.f.locals;
        let made = |name: &str| {
            around.iter().find_map(|s| match s {
                HirStmt::Let { local_id, value } if locals[*local_id].name == name => Some(value),
                _ => None,
            })
        };
        fn first_place(e: &HirExpr) -> Option<&HirPlace> {
            match &e.kind {
                K::Place(p) => Some(p),
                K::Cast { expr, .. } => first_place(expr),
                K::Slice { base, .. } => first_place(base),
                K::Call { args, .. } => args.iter().find_map(|a| match a {
                    HirArg::Value(e) => first_place(e),
                    HirArg::Inout(p) => Some(p),
                }),
                _ => None,
            }
        }
        let kernel = &hir.functions[*kernel_fn_id];
        let HirStmt::For { var_local: counter, body, .. } = kernel.body.stmts.iter().find(|s| matches!(s, HirStmt::For { .. })).expect("the loop") else { unreachable!() };
        // The statements that the checker puts in front have the place of the whole loop.
        let is_made = |s: &&HirStmt| match s {
            HirStmt::Let { value, .. } => value.span == e.span,
            HirStmt::BindBorrow { place, .. } => place.span == e.span,
            HirStmt::Expr(of) => of.span == e.span,
            _ => false,
        };
        let prefix = body.stmts.iter().take_while(is_made).count();
        self.out.push_str("(par_for");
        let names: Vec<&str> = hir.structs[*env_struct_id].fields.iter().map(|f| f.0.as_str()).collect();
        if let Some(base) = made("__par_cbase") {
            let offsets = made("__par_offs");
            self.out.push_str(if offsets.is_some() { " offsets " } else { " chunks " });
            self.lent(first_place(base).expect("a variable"), around, None);
            self.out.push(' ');
            let size = offsets.or(made("__par_csize")).expect("one of them");
            match &size.kind {
                K::Slice { base, start: None, end: None } => self.of_lent(base, around),
                K::Call { args, .. } if offsets.is_some() && size.span == args.first().map_or(size.span, |a| if let HirArg::Value(e) = a { e.span } else { size.span }) && !args.is_empty() => {
                    let HirArg::Value(list) = &args[0] else { unreachable!() };
                    self.of_lent(list, around);
                }
                _ => self.expr(size),
            }
        } else if kernel.locals[*counter].name == "__par_i" {
            self.out.push_str(" elements ");
            match made("__par_list") {
                Some(value) => self.expr(value),
                None => {
                    let place = first_place(end).cloned().unwrap_or_else(|| {
                        let of = body.stmts[..prefix].iter().rev().find_map(|s| match s {
                            HirStmt::BindBorrow { place, .. } | HirStmt::Let { value: HirExpr { kind: K::Place(place), .. }, .. } => Some(place),
                            _ => None,
                        });
                        let HirPlaceKind::Index { base, .. } = &of.expect("the element").kind else { unreachable!() };
                        let HirPlaceKind::Local(id) = base.kind else { unreachable!() };
                        let K::AddrOfLocal(id) = env_fields[id - 2].kind else { unreachable!() };
                        HirPlace { kind: HirPlaceKind::Local(id), ty: base.ty.clone(), span: end.span }
                    });
                    self.lent(&place, around, Some(end.span));
                }
            }
        } else {
            for (bound, name) in [(start, "__par_start"), (end, "__par_end")] {
                self.out.push(' ');
                self.expr(made(name).unwrap_or(bound));
            }
        }
        self.out.push(' ');
        match grain.as_deref() {
            None => self.out.push('_'),
            Some(HirExpr { kind: K::Cast { expr, .. }, span, .. }) if *span == expr.span && expr.ty == Ty::Usize => self.expr(expr),
            Some(e) => self.expr(e),
        }
        self.out.push(' ');
        let is_custom = matches!((acc_ty, &e.ty), (Some(Ty::Tuple(_)), _)) && matches!(reduce_init.as_deref(), Some(HirExpr { kind: K::TupleLit(p), .. }) if matches!(p[0].kind, K::BoolLit(true)) && p[0].span == p[1].span);
        match reduce_init.as_deref() {
            None => self.out.push('_'),
            Some(HirExpr { kind: K::TupleLit(parts), .. }) if is_custom => self.expr(&parts[1]),
            Some(e) => self.expr(e),
        }
        if is_custom {
            match made("__par_op") {
                Some(op) => {
                    self.out.push(' ');
                    self.expr(op);
                }
                None => self.out.push_str(" function"),
            }
        }
        self.out.push_str(" [");
        let (outer, inner) = (self.body, usize::MAX - *kernel_fn_id);
        for (i, field) in env_fields.iter().enumerate().filter(|(i, _)| !names[*i].starts_with('_')) {
            let is_ptr = matches!(field.kind, K::AddrOfLocal(_));
            let ty = self.of.types.text(match &field.ty {
                Ty::CapturePtr { ty, .. } if is_ptr => ty,
                ty => ty,
            });
            let number = self.count;
            self.count += 1;
            self.numbers.insert((inner, i + 2), number);
            let how = if !is_ptr { "copy" } else if env_written[i] { "inout" } else { "let" };
            write!(self.out, "{how} %{number}:{ty} = (").expect("a string takes all");
            let place = match &field.kind {
                K::AddrOfLocal(id) => HirPlace { kind: HirPlaceKind::Local(*id), ty: field.ty.clone(), span: e.span },
                K::Place(p) => p.clone(),
                _ => unreachable!("a variable"),
            };
            self.lent_number(&place, around);
            self.out.push_str("); ");
        }
        let checks = around.iter().skip_while(|s| !matches!(s, HirStmt::Let { local_id, .. } if locals[*local_id].name == "__par_end")).filter(|s| matches!(s, HirStmt::Expr(_))).count();
        write!(self.out, "] {checks} {{").expect("a string takes all");
        let f = std::mem::replace(&mut self.f, kernel);
        self.body = inner;
        for s in &body.stmts[..prefix] {
            if let HirStmt::Let { local_id, value: HirExpr { kind: K::Cast { expr, .. }, .. } } = s
                && matches!(expr.kind, K::Place(HirPlace { kind: HirPlaceKind::Local(id), .. }) if id == *counter)
            {
                self.same.insert((inner, *local_id), *counter);
            }
        }
        let mut value = None;
        for s in &body.stmts[prefix..] {
            if let HirStmt::Let { local_id, value: v } = s
                && kernel.locals[*local_id].name == "__rval"
            {
                value = Some(v);
                break;
            }
            self.stmt(s);
            self.out.push_str("; ");
        }
        if let Some(e) = value.or(body.tail.as_deref()) {
            self.expr(e);
        }
        self.out.push('}');
        self.f = f;
        self.body = outer;
    }

    /// The number of a variable, which can be one that a closure around it captured.
    fn lent_number(&mut self, p: &HirPlace, around: &[HirStmt]) {
        let found = around.iter().find_map(|s| match (s, &p.kind) {
            (HirStmt::BindBorrow { local_id, place }, HirPlaceKind::Local(id)) if local_id == id => Some(place),
            _ => None,
        });
        let p = found.unwrap_or(p);
        match self.captured(p) {
            Some(i) => {
                let number = self.numbers[&(self.body, CAPTURED + i)];
                write!(self.out, "%{number}").expect("a string takes all");
            }
            None => {
                let HirPlaceKind::Local(id) = p.kind else { unreachable!("a variable") };
                self.local(id);
            }
        }
    }

    fn lent(&mut self, p: &HirPlace, around: &[HirStmt], span: Option<ks_syntax::Span>) {
        self.out.push('(');
        self.lent_number(p, around);
        self.end(&p.ty, span.unwrap_or(p.span));
    }

    fn of_lent(&mut self, e: &HirExpr, around: &[HirStmt]) {
        match &e.kind {
            HirExprKind::Place(p) if matches!(p.kind, HirPlaceKind::Local(_)) => self.lent(p, around, None),
            _ => self.expr(e),
        }
    }

    /// The call of a value that is no plain function.
    fn call_value(&mut self, callee: &HirPlace) {
        self.out.push_str("(call_value ");
        self.place(callee);
    }

    fn args(&mut self, args: &[HirArg]) {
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
                    HoldPart::Changes => self.out.push_str("changes "),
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
            HirStmt::Loop { body, breaks, .. } => {
                self.out.push_str(if *breaks { "loop " } else { "endless " });
                self.block(body);
            }
            HirStmt::Defer(body, _) => {
                self.out.push_str("defer ");
                self.block(body);
            }
            HirStmt::ErrDefer(body, _) => {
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
        if let Some(i) = self.captured(p) {
            let number = self.numbers[&(self.body, CAPTURED + i)];
            write!(self.out, "(%{number}").expect("a string takes all");
            return self.end(&p.ty, p.span);
        }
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
                match self.captured(p) {
                    Some(i) => {
                        let number = self.numbers[&(self.body, CAPTURED + i)];
                        write!(self.out, "%{number}").expect("a string takes all");
                    }
                    None => self.place(p),
                }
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
            K::Call { callee: HirCallee::Fn(id), args } if self.of.hir.closures.iter().any(|c| c.call_fn_id == *id) => {
                let HirArg::Inout(callee) = &args[0] else { unreachable!("the closure") };
                self.call_value(callee);
                self.args(&args[1..]);
            }
            K::CallBoxedFn { callee, args } => {
                let K::Place(callee) = &callee.kind else { unreachable!("a place") };
                self.call_value(callee);
                for arg in args {
                    self.out.push(' ');
                    self.expr(arg);
                }
            }
            // The function is known, but not whether the place is there.
            K::Block(HirBlock { stmts, tail: Some(call), .. })
                if matches!(&stmts[..], [HirStmt::Let { local_id, value }] if self.f.locals[*local_id].name == "__fn" && matches!(value.kind, K::Place(_))) =>
            {
                let ([HirStmt::Let { value: HirExpr { kind: K::Place(callee), .. }, .. }], K::Call { args, .. }) = (&stmts[..], &call.kind) else { unreachable!("a call") };
                self.call_value(callee);
                self.args(args);
            }
            K::ClosureLit { closure_id, fields } => self.closure(*closure_id, fields),
            K::MutElemAccess { elem_expr: on, closure_expr, .. }
            | K::RcAccess { rc_expr: on, closure_expr, .. }
            | K::AddrAccess { addr_expr: on, closure_expr, .. } => {
                let changes = match &closure_expr.ty {
                    Ty::Closure(id) => {
                        let call = self.of.hir.closures[*id].call_fn_id;
                        self.of.hir.functions[call].params[1].conv == ks_syntax::ParamConv::Inout
                    }
                    _ => unreachable!("a closure"),
                };
                let (name, called) = match &e.kind {
                    K::RcAccess { kind: RcAccessKind::GetMut { is_unique_fn: id, .. }, .. } => ("get_mut", Some(*id)),
                    K::RcAccess { kind: RcAccessKind::MakeMut { make_unique_fn: id }, .. } => ("make_mut", Some(*id)),
                    _ => (if changes { "with_mut" } else { "with_ref" }, None),
                };
                write!(self.out, "(inside {name} ").expect("a string takes all");
                match (&e.kind, &on.kind) {
                    // The address that is stored in a `RegionBox`.
                    (K::AddrAccess { .. }, K::Place(HirPlace { kind: HirPlaceKind::Field { base, .. }, .. })) => self.place(base),
                    _ => self.expr(on),
                }
                self.out.push(' ');
                self.expr(closure_expr);
                if let Some(id) = called {
                    write!(self.out, " {}", self.of.names[&id]).expect("a string takes all");
                }
            }
            K::ThreadSpawn { closure_expr, .. } => {
                self.out.push_str("(spawn ");
                self.expr(closure_expr);
            }
            K::ScopeSpawn { scope_expr: on, closure_expr, .. } | K::TaskGroupSpawn { group_expr: on, closure_expr, .. } => {
                self.out.push_str("(spawn ");
                self.expr(on);
                self.out.push(' ');
                self.expr(closure_expr);
            }
            K::BoxClosure { closure_expr, .. } => {
                self.out.push_str("(box ");
                self.expr(closure_expr);
            }
            K::CFnPtr(id) => value(self, format!("(function {}", self.of.names[id])),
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
                self.args(args);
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
            K::Block(HirBlock { stmts, .. }) if matches!(stmts.first(), Some(HirStmt::Let { local_id, .. }) if self.f.locals[*local_id].name == "__soa_sk_len") => {
                let [HirStmt::Let { value: HirExpr { kind: K::Call { args, .. }, .. }, .. }, HirStmt::Expr(HirExpr { kind: K::If { then_block, .. }, .. }), ..] = &stmts[..] else { unreachable!("two") };
                let [_, HirStmt::Let { local_id: index, .. }, HirStmt::While { body, .. }, ..] = &then_block.stmts[..] else { unreachable!("a loop") };
                let HirStmt::Expr(HirExpr { kind: K::Call { args: written, .. }, .. }) = &body.stmts[1] else { unreachable!("the key") };
                let (HirArg::Value(list), HirArg::Value(key)) = (&args[0], &written[2]) else { unreachable!("values") };
                self.out.push_str("(sort_columns ");
                self.expr(list);
                self.out.push(' ');
                self.local(*index);
                self.out.push(' ');
                self.expr(key);
            }
            K::Block(b) if self.par_block(b).is_some() => {
                let of = self.par_block(b).expect("was there");
                self.par_for(of, &b.stmts);
            }
            K::ParFor { .. } => self.par_for(e, &[]),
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
            // Of later jobs: what std does with closures, and `Simd`. The name alone, so that KS cannot be the same by chance.
            K::SimdOp { op, args } => {
                let (name, numbers) = lane_op(op);
                write!(self.out, "(lanes {name}").expect("a string takes all");
                self.fields(args, &[]);
                for n in numbers {
                    write!(self.out, " {n}").expect("a string takes all");
                }
            }
            K::SimdLoad { src, idx, unchecked, .. } => {
                self.out.push_str(if *unchecked { "(lanes load_unchecked " } else { "(lanes load " });
                self.exprs([&**src, &**idx]);
            }
            K::SimdStore { vec, dst_place, idx, unchecked, .. } => {
                self.out.push_str(if *unchecked { "(lanes store_unchecked " } else { "(lanes store " });
                self.expr(vec);
                self.out.push_str(" &");
                self.place(dst_place);
                self.out.push(' ');
                self.expr(idx);
            }
            K::VectorFor { var_local, start, end, width, body } => {
                write!(self.out, "(vector_for {width} ").expect("a string takes all");
                self.local(*var_local);
                self.out.push(' ');
                self.exprs([&**start, &**end]);
                self.out.push(' ');
                self.block(body);
            }
            K::AddrOfLocal(_) => {
                write!(self.out, "(later {}", snake(&e.kind)).expect("a string takes all");
            }
        }
        self.end(&e.ty, e.span);
    }
}

/// The method that an operation on lanes is written as, and the numbers of lanes in it.
fn lane_op(op: &SimdOp) -> (&'static str, Vec<usize>) {
    use SimdOp as O;
    match op {
        O::Get(n) => ("get", vec![*n]),
        O::Set(n) => ("set", vec![*n]),
        O::Shuffle(all) => ("shuffle", all.clone()),
        _ => {
            let name = match op {
                O::Splat => "splat",
                O::From => "from",
                O::Min => "min",
                O::Max => "max",
                O::MinFast => "min_fast",
                O::MaxFast => "max_fast",
                O::Abs => "abs",
                O::Sqrt => "sqrt",
                O::ApproxRecipSqrt => "approx_recip_sqrt",
                O::ApproxRecip => "approx_recip",
                O::MulAdd => "mul_add",
                O::Floor => "floor",
                O::Ceil => "ceil",
                O::Round => "round",
                O::Sum => "sum",
                O::Product => "product",
                O::ReduceMin => "reduce_min",
                O::ReduceMax => "reduce_max",
                O::TableLookup => "table_lookup_16",
                O::TableLookupFast => "table_lookup_16_fast",
                O::MaskAny => "any",
                O::MaskAll => "all",
                O::MaskSelect => "select",
                O::MaskToBitmask => "to_bitmask",
                O::Get(_) | O::Set(_) | O::Shuffle(_) => unreachable!("was before"),
            };
            (name, Vec::new())
        }
    }
}
