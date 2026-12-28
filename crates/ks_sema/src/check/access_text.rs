//! The access list of a function as one line, to compare it with that of the checker in `compiler/`. Not used by the compiler.
//!
//! Locals and values are numbered in the order of the text, and those of a closure stand in its literal. What a closure captured is
//! the variable itself. A value that holds no view is `_`, as nothing asks for it: what only makes or drops such values is left out.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use ks_syntax::{ParamConv, Span};

use crate::access::{AccessArg, AccessKind, AccessOp, Base, CaptureSource, Elem, Path, Step, Val};
use crate::hir::*;

use super::moves::CaptureRoot;
use super::FnChecker;

struct Writer<'c, 'a, 'm> {
    ck: &'c FnChecker<'a, 'm>,
    out: String,
    body: usize,
    locals: HashMap<CaptureRoot, usize>,
    count: usize,
    vals: HashMap<(usize, Val), usize>,
    /// The values that can hold a view.
    known: HashSet<(usize, Val)>,
}

impl FnChecker<'_, '_> {
    pub(super) fn access_text(&self, params: &[HirParam], body: &HirBlock, span: Span) -> String {
        let ops = self.accesses(&self.locals, params, body, span);
        let mut w = Writer { ck: self, out: String::new(), body: self.body_id, locals: HashMap::new(), count: 0, vals: HashMap::new(), known: HashSet::new() };
        for p in params {
            w.local(p.local_id);
            w.out.push(' ');
        }
        w.ops(&ops);
        w.out
    }
}

impl Writer<'_, '_, '_> {
    fn text(&mut self, text: impl std::fmt::Display) {
        write!(self.out, "{text}").expect("a string takes all");
    }

    fn number_of(&mut self, root: CaptureRoot) -> usize {
        let next = self.count;
        let n = *self.locals.entry(root).or_insert(next);
        self.count = self.count.max(n + 1);
        n
    }

    fn root(&mut self, root: CaptureRoot) {
        let n = self.number_of(root);
        self.text(format_args!("%{n}"));
    }

    fn local(&mut self, id: usize) {
        self.root(CaptureRoot::Local { body: self.body, id });
    }

    fn val(&mut self, val: Val) {
        if self.known.contains(&(self.body, val)) { self.number(val) } else { self.text("_") }
    }

    fn number(&mut self, val: Val) {
        let next = self.vals.len();
        let n = *self.vals.entry((self.body, val)).or_insert(next);
        self.text(format_args!("v{n}"));
    }

    fn made(&mut self, val: Val) {
        self.known.insert((self.body, val));
        self.text(" -> ");
        self.number(val);
    }

    /// The parts that are left out where something is dropped.
    fn gone(&mut self, parts: &[Vec<usize>]) {
        for part in parts {
            self.text(" -");
            for (i, number) in part.iter().enumerate() {
                self.text(if i == 0 { "" } else { "." });
                self.text(number);
            }
        }
    }

    fn at(&mut self, span: Span) {
        self.text(format_args!(" @{}-{}", span.start, span.end));
    }

    fn path(&mut self, path: &Path) {
        let mut steps = &path.steps[..];
        match path.base {
            Base::Temp(v) => self.number(v),
            Base::Local(0) if self.body != self.ck.body_id && matches!(steps, [Step::Field(_), ..]) => {
                let Step::Field(f) = steps[0] else { unreachable!() };
                steps = &steps[1..];
                match self.ck.mono.closure_captures[self.body - 1].get(f) {
                    Some((_, root)) => self.root(*root),
                    None => self.text("?"),
                }
            }
            Base::Local(id) => self.local(id),
        }
        for s in steps {
            match s {
                Step::Field(i) | Step::Tuple(i) => self.text(format_args!(".{i}")),
                Step::Index(Elem::Any) => self.text("[]"),
                Step::Index(Elem::Own(i)) => self.text(format_args!("[own {i}]")),
                Step::Index(Elem::Current(at)) => self.text(format_args!("[at {at}]")),
                Step::Index(Elem::NotCurrent(at)) => self.text(format_args!("[not {at}]")),
                Step::Len => self.text(".len"),
                Step::Deref => self.text("*"),
            }
        }
    }

    fn some_path(&mut self, path: Option<&Path>) {
        match path {
            Some(p) => self.path(p),
            None => self.text("-"),
        }
    }

    fn arg(&mut self, a: &AccessArg) {
        self.text(match a.conv {
            ParamConv::Inout => "inout ",
            ParamConv::Sink => "move ",
            _ => "let ",
        });
        self.val(a.val);
        self.text(" ");
        self.some_path(a.place.as_ref());
        self.text(" ");
        self.some_path(a.lend.as_ref());
        self.text(" ");
        match a.ptr {
            Some(p) => self.val(p),
            None => self.text("-"),
        }
        self.at(a.span);
    }

    fn list(&mut self, name: &str, ops: &[AccessOp]) {
        self.text(name);
        self.text("{");
        self.ops(ops);
        self.text("}");
    }

    fn ops(&mut self, ops: &[AccessOp]) {
        for op in ops {
            let before = self.out.len();
            self.op(op);
            if self.out.len() > before {
                self.text("; ");
            }
        }
    }

    fn views(&self, ty: &Ty) -> bool {
        self.ck.mono.ty_holds_view(ty)
    }

    fn op(&mut self, op: &AccessOp) {
        match op {
            AccessOp::Access { kind, path, ty, out, span } => {
                self.text(match kind {
                    AccessKind::Read => "read ",
                    AccessKind::Modify => "modify ",
                    AccessKind::Consume => "consume ",
                });
                self.path(path);
                if let Some(out) = out
                    && (matches!(ty, Ty::Ptr(_)) || self.views(ty))
                {
                    self.made(*out);
                }
                self.at(*span);
            }
            AccessOp::Borrow { path, exclusive, out } => {
                self.text(if *exclusive { "borrow& " } else { "borrow " });
                self.path(path);
                self.made(*out);
            }
            AccessOp::Lend { path, val } => {
                self.text("lend ");
                self.path(path);
                self.text(" ");
                self.val(*val);
            }
            AccessOp::Derive { out, from, ty } => {
                let known: Vec<Val> = from.iter().copied().filter(|v| self.known.contains(&(self.body, *v))).collect();
                if known.is_empty() || ty.as_ref().is_some_and(|t| !matches!(t, Ty::Ptr(_)) && !self.views(t)) {
                    return;
                }
                self.text("from");
                for v in known {
                    self.text(" ");
                    self.val(v);
                }
                self.made(*out);
            }
            AccessOp::Bind { local, val, by_ref } => {
                self.text(if *by_ref { "bind& " } else { "bind " });
                self.local(*local);
                self.text(" ");
                self.val(*val);
            }
            AccessOp::Store { path, val, drop_old } => {
                self.text("store ");
                self.path(path);
                self.text(" ");
                self.val(*val);
                match drop_old {
                    AssignDrop::Full => {}
                    AssignDrop::Skip => self.text(" -"),
                    AssignDrop::Partial(gone) => self.gone(gone),
                }
            }
            AccessOp::Escape { val, thread, span, .. } => {
                self.text(if *thread { "to_thread " } else { "to_box " });
                self.val(*val);
                self.at(*span);
            }
            AccessOp::Closure { id, captures, out, span } => {
                self.text("closure [");
                // One that captures nothing has a field without a name.
                for c in captures.iter().take(self.ck.mono.closure_captures[*id].len()) {
                    match c {
                        CaptureSource::Ref { path, mutable } => {
                            self.text(if *mutable { "inout " } else { "let " });
                            self.path(path);
                        }
                        CaptureSource::Value { val, path } => {
                            self.text("own ");
                            self.val(*val);
                            self.text(" ");
                            self.some_path(path.as_ref());
                        }
                    }
                    self.text("; ");
                }
                self.text("] ");
                let f = self.ck.mono.functions[self.ck.mono.closures[*id].call_fn_id].as_ref().expect("a closure is checked at its literal");
                let outer = std::mem::replace(&mut self.body, id + 1);
                for field in 0..self.ck.mono.closure_captures[*id].len() {
                    if let (_, root @ CaptureRoot::EnvField { .. }) = self.ck.mono.closure_captures[*id][field]
                        && matches!(root, CaptureRoot::EnvField { body, .. } if body == id + 1)
                    {
                        self.root(root);
                        self.text(" ");
                    }
                }
                for p in &f.params[1..] {
                    self.local(p.local_id);
                    self.text(" ");
                }
                let mut ops = self.ck.accesses(&f.locals, &f.params, &f.body, f.span);
                if !f.body.stmts.is_empty() {
                    // A closure that runs once first puts what it took in variables of its own: here they are the captures.
                    let fields = f.body.stmts.iter().filter_map(|s| match s {
                        HirStmt::Let { local_id, value: HirExpr { kind: HirExprKind::MoveField(HirPlace { kind: HirPlaceKind::Field { field_idx, .. }, .. }), .. } } => {
                            Some((*local_id, *field_idx))
                        }
                        _ => None,
                    });
                    for (id, field) in fields {
                        let root = self.ck.mono.closure_captures[self.body - 1][field].1;
                        let n = self.number_of(root);
                        self.locals.insert(CaptureRoot::Local { body: self.body, id }, n);
                    }
                    let binds = ops.iter().enumerate().filter(|(_, o)| matches!(o, AccessOp::Bind { .. }));
                    let first = binds.map(|(i, _)| i).nth(f.body.stmts.len() - 1).expect("each one is bound") + 1;
                    ops.drain(..first);
                    ops.retain(|o| !matches!(o, AccessOp::End { local: 0, .. }));
                }
                self.list("", &ops);
                self.body = outer;
                self.made(*out);
                self.at(*span);
            }
            AccessOp::Call { args, ret, out, span, .. } => {
                self.text("call [");
                for a in args {
                    self.arg(a);
                    self.text("; ");
                }
                self.text("]");
                if self.views(ret) {
                    self.made(*out);
                }
                self.at(*span);
            }
            AccessOp::InPlace { container, base, closure, ret, out, span, .. } => {
                self.text("in_place ");
                self.path(container);
                self.text(" ");
                self.val(*base);
                self.text(" ");
                self.val(*closure);
                if self.views(ret) {
                    self.made(*out);
                }
                self.at(*span);
            }
            AccessOp::Held { val, span } => {
                self.text("held ");
                self.val(*val);
                self.at(*span);
            }
            AccessOp::Drop { val, span, .. } => {
                if self.known.contains(&(self.body, *val)) {
                    self.text("drop ");
                    self.val(*val);
                    self.at(*span);
                }
            }
            AccessOp::Spawn { scope, task } => {
                self.text("spawn ");
                self.path(scope);
                self.text(" ");
                self.val(*task);
            }
            AccessOp::ParFor { captures, span } => {
                self.text("par_for [");
                for a in captures {
                    self.arg(a);
                    self.text("; ");
                }
                self.text("]");
                self.at(*span);
            }
            AccessOp::Deferred { ops, on_err } => self.list(if *on_err { "errdefer " } else { "defer " }, ops),
            AccessOp::Succeeds => self.text("succeeds"),
            AccessOp::Branch(arms) => {
                self.text("branch ");
                for a in arms {
                    self.list("", a);
                }
            }
            AccessOp::Loop(ops) => self.list("loop ", ops),
            AccessOp::Break => self.text("break"),
            AccessOp::Continue => self.text("continue"),
            AccessOp::End { local, gone, span, .. } => {
                self.text("end ");
                self.local(*local);
                self.at(*span);
                self.gone(gone);
            }
            AccessOp::EndTemps { from, keep } => {
                let mut dead: Vec<usize> = self.vals.iter().filter(|((b, v), _)| *b == self.body && v >= from).map(|(_, n)| *n).collect();
                if dead.is_empty() {
                    return;
                }
                dead.sort_unstable();
                self.text("temps");
                dead.iter().for_each(|n| self.text(format_args!(" {n}")));
                if let Some(keep) = keep.filter(|v| self.known.contains(&(self.body, *v))) {
                    self.text(" keep ");
                    self.val(keep);
                }
            }
            AccessOp::Exit { val, span, .. } => {
                self.text("exit ");
                match val {
                    Some(v) => self.val(*v),
                    None => self.text("_"),
                }
                self.at(*span);
            }
        }
    }
}
