//! Every type in the HIR of a program, with those inside of it, and every value that is an argument of one or a
//! constant, each once. The text says all that makes two of them different: kinds in front, then the parts in `[]`.
//!
//!     type main::P[i64, Array[Str, 4usize]]     a `type` or `enum`, with its module; one in std is in `std`
//!     fn[i64, Str]  cfn[..]  box+Sync[..]       the result first, then the parameters
//!     closure NAME  item NAME                   numbers in Rust. The name is that of the function in the program. In the text of
//!                                               `hir_text.rs` it is where a closure starts, or the function with its arguments
//!     -1i64  f64:3ff8000000000000  char:97  "a\n"
//!     values[1i64, "a"]  array[..]  value[type main::P, ..]  variant 2[type main::E, ..]

use std::collections::{HashMap, HashSet};

use ks_sema::comptime::ComptimeVal;
use ks_sema::*;

pub struct Types<'a> {
    hir: &'a HirModule,
    modules: Vec<&'a str>,
    seen: HashSet<Ty>,
    /// Whether closures and functions have names that KS can know.
    by_place: bool,
    /// By the number of a function, its module, name and arguments.
    functions: HashMap<usize, &'a (usize, String, Vec<Ty>)>,
    /// By the number of a function, what is written in it, in this order.
    inside: HashMap<usize, Vec<Inside>>,
    /// By the number of a closure, the function that it is in, for `bench/mir`: then the names of closures have it.
    owners: HashMap<usize, usize>,
    /// The closures that are nowhere in the code.
    #[allow(dead_code)]
    pub unused: HashSet<usize>,
    /// In the order of `seen`, what is inside first.
    pub texts: Vec<String>,
}

/// A closure, or the functions of a `par for` and the type of its captures.
#[derive(Clone, Copy)]
pub enum Inside {
    Closure(usize),
    ParFor { kernel: usize, join: Option<usize>, env: usize },
}

fn listed(head: &str, parts: Vec<String>) -> String {
    format!("{head}[{}]", parts.join(", "))
}

pub fn quoted(text: &str) -> String {
    let escapes = [('\\', "\\\\"), ('"', "\\\""), ('\n', "\\n"), ('\r', "\\r"), ('\0', "\\0")];
    format!("\"{}\"", escapes.iter().fold(text.to_string(), |s, (c, e)| s.replace(*c, e)))
}

impl<'a> Types<'a> {
    /// `modules` are the names of the modules of the program.
    pub fn of(hir: &'a HirModule, modules: &[&'a str]) -> Self {
        let modules = ["std"].iter().chain(modules).copied().collect();
        let mut types = Types { hir, modules, seen: HashSet::new(), by_place: false, functions: hir.origins.functions.iter().map(|(of, id)| (*id, of)).collect(), inside: HashMap::new(), owners: HashMap::new(), unused: HashSet::new(), texts: Vec::new() };
        for (id, f) in hir.functions.iter().enumerate() {
            f.params.iter().for_each(|p| types.add(&p.ty));
            f.locals.iter().for_each(|l| types.add(&l.ty));
            types.add(&f.ret_ty);
            types.block(&f.body);
            let inside = types.inside.remove(&usize::MAX).unwrap_or_default();
            types.inside.insert(id, inside);
        }
        for f in &hir.extern_fns {
            f.params.iter().chain([&f.ret_ty]).for_each(|t| types.add(t));
        }
        for c in &hir.closures {
            c.params.iter().chain([&c.ret_ty]).for_each(|t| types.add(t));
        }
        // All of them, also what only another type has.
        (0..hir.structs.len()).for_each(|id| types.add(&Ty::Struct(id)));
        (0..hir.enums.len()).for_each(|id| types.add(&Ty::Enum(id)));
        hir.structs.iter().flat_map(|s| &s.fields).for_each(|(_, t)| types.add(t));
        hir.enums.iter().flat_map(|e| &e.variants).flat_map(|v| &v.fields).for_each(|(_, t)| types.add(t));
        let mut functions: Vec<_> = hir.origins.functions.iter().filter(|(_, id)| **id < hir.functions.len()).collect();
        functions.sort_by_key(|(_, id)| **id);
        functions.iter().flat_map(|((_, _, args), _)| args).for_each(|t| types.add(t));
        let mut constants: Vec<_> = hir.origins.constants.iter().collect();
        constants.sort_by_key(|(name, _)| *name);
        for (_, (_, ty, value)) in constants {
            types.add(ty);
            types.add(&Ty::Comptime(Box::new(value.clone())));
        }
        types
    }

    /// `of module::Trait.method TYPE`, a tab, the module of the `impl` of the trait for the type, `own` or `default`, and the
    /// types as for `sig`, if the method has no type arguments. For all other functions `sig module::name`, a tab, and the result and parameters of each function without type arguments; `fields TYPE`, a
    /// tab, and the types of the fields of each type. Those of an `enum` are the ones of all variants. `drop TYPE`, a tab,
    /// and `yes` or `no` for each type.
    pub fn heads(&self) -> Vec<String> {
        let hir = self.hir;
        let mut lines = Vec::new();
        for ((module, name, args), id) in &hir.origins.functions {
            let Some(f) = hir.functions.get(*id) else { continue };
            let types: Vec<Ty> = std::iter::once(f.ret_ty.clone()).chain(f.params.iter().map(|p| p.ty.clone())).collect();
            if let Some(m) = hir.origins.trait_methods.get(id) {
                let types = if m.args.is_empty() { self.all(&types).join("; ") } else { "..".into() };
                let (of, ty, module) = (self.modules[m.of.0], self.text(&m.ty), self.modules[m.module]);
                lines.push(format!("of {of}::{}.{} {ty}\t{module} {}; {types}", m.of.1, m.name, if m.is_default { "default" } else { "own" }));
            } else if args.is_empty() {
                lines.push(format!("sig {}::{name}\t{}", self.modules[*module], self.all(&types).join("; ")));
            }
        }
        let mut fields = |ty: Ty, types: Vec<Ty>| lines.push(format!("fields {}\t{}", self.text(&ty), self.all(&types).join("; ")));
        for (id, s) in hir.structs.iter().enumerate().filter(|(_, s)| s.soa_elem.is_none()) {
            fields(Ty::Struct(id), s.fields.iter().map(|f| f.1.clone()).collect());
        }
        for (id, e) in hir.enums.iter().enumerate() {
            fields(Ty::Enum(id), e.variants.iter().flat_map(|v| &v.fields).map(|f| f.1.clone()).collect());
        }
        let types = self.seen.iter().filter(|t| !matches!(t, Ty::Comptime(_)));
        lines.extend(types.map(|t| format!("drop {}\t{}", self.text(t), if hir.ty_needs_drop(t) { "yes" } else { "no" })));
        lines.sort();
        lines
    }

    pub fn by_place(mut self) -> Self {
        self.by_place = true;
        self
    }

    /// Names closures by the function that they are in too. Gives the names of the functions of each `par for`, as in `bench/mir/mir_text.ks`,
    /// their numbers, and the type of the captures.
    #[allow(dead_code)]
    pub fn with_owners(&mut self) -> Vec<(String, usize, usize)> {
        let mut loops = Vec::new();
        for id in self.functions.keys().copied().filter(|id| *id < self.hir.functions.len()).collect::<Vec<_>>() {
            self.own(id, id, "", &mut 0, &mut loops);
        }
        // Sema can look at a closure twice: what was made for the first time can still name that one.
        let start = |id: usize| { let f = &self.hir.functions[self.hir.closures[id].call_fn_id]; (f.mod_idx, f.span.start) };
        for id in 0..self.hir.closures.len() {
            if self.owners.contains_key(&id) {
                continue;
            }
            if let Some(next) = (id + 1..self.hir.closures.len()).find(|next| self.owners.contains_key(next) && !self.unused.contains(next) && start(*next) == start(id)) {
                self.owners.insert(id, self.owners[&next]);
                self.unused.insert(id);
            }
        }
        loops.into_iter().map(|(kind, path, owner, id, env)| (format!("{kind} {path} of {}", self.function(owner)), id, env)).collect()
    }

    fn own(&mut self, owner: usize, of: usize, path: &str, count: &mut usize, loops: &mut Vec<(&'static str, String, usize, usize, usize)>) {
        for inside in self.inside.get(&of).cloned().unwrap_or_default() {
            match inside {
                Inside::Closure(id) => {
                    if self.owners.insert(id, owner).is_none() {
                        self.own(owner, self.hir.closures[id].call_fn_id, path, count, loops);
                    }
                }
                Inside::ParFor { kernel, join, env } => {
                    let path = format!("{path}{count}");
                    *count += 1;
                    loops.push(("kernel", path.clone(), owner, kernel, env));
                    loops.extend(join.map(|join| ("join", path.clone(), owner, join, env)));
                    self.own(owner, kernel, &format!("{path}."), &mut 0, loops);
                }
            }
        }
    }

    fn note(&mut self, inside: Inside) {
        self.inside.entry(usize::MAX).or_default().push(inside);
    }

    /// Each type by its text. For `bench/mir`.
    #[allow(dead_code)]
    pub fn by_text(&self) -> Vec<(String, Ty)> {
        self.seen.iter().map(|t| (self.text(t), t.clone())).collect()
    }

    /// The function `id` with its arguments: `module::name`, `module::Type__method`, or `of module::Trait.method TYPE`.
    pub fn function(&self, id: usize) -> String {
        let listed = |args: &[Ty]| if args.is_empty() { String::new() } else { format!("[{}]", self.all(args).join(", ")) };
        if let Some(m) = self.hir.origins.trait_methods.get(&id) {
            return format!("of {}::{}.{} {}{}", self.module(m.of.0), m.of.1, m.name, self.text(&m.ty), listed(&m.args));
        }
        let (module, name, args) = self.functions[&id];
        format!("{}::{name}{}", self.module(*module), listed(args))
    }

    /// Checks that the text says as much as the type does.
    pub fn check(&self) {
        let texts: HashMap<&String, ()> = self.texts.iter().map(|t| (t, ())).collect();
        assert_eq!(texts.len(), self.seen.len(), "different types with the same text");
    }

    fn value(&mut self, v: ComptimeVal) {
        self.add(&Ty::Comptime(Box::new(v)));
    }

    fn add(&mut self, ty: &Ty) {
        if self.seen.contains(ty) {
            return;
        }
        let hir = self.hir;
        let len = |n: usize| ComptimeVal::UInt { val: n as u128, ty: Ty::Usize };
        match ty {
            Ty::Slice(t) | Ty::SliceMut(t) | Ty::Ptr(t) | Ty::CapturePtr { ty: t, .. } => self.add(t),
            Ty::CFn { params, ret } | Ty::FnSig { params, ret } | Ty::BoxedFn { params, ret, .. } => {
                params.iter().chain([&**ret]).for_each(|t| self.add(t));
            }
            Ty::Struct(id) => hir.origins.structs[*id].2.iter().for_each(|t| self.add(t)),
            Ty::Enum(id) => hir.origins.enums[*id].2.iter().for_each(|t| self.add(t)),
            Ty::Tuple(parts) => parts.iter().for_each(|t| self.add(t)),
            Ty::Array { elem, len: n } | Ty::Simd { elem, len: n } | Ty::Mask { elem, len: n } => {
                self.add(elem);
                self.value(len(*n));
            }
            Ty::Comptime(v) => match &**v {
                ComptimeVal::Int { ty, .. } | ComptimeVal::UInt { ty, .. } | ComptimeVal::Float { ty, .. } => self.add(ty),
                ComptimeVal::Tuple(parts) | ComptimeVal::Array(parts) => parts.iter().for_each(|v| self.value(v.clone())),
                ComptimeVal::Struct { struct_id, fields } => {
                    self.add(&Ty::Struct(*struct_id));
                    fields.iter().for_each(|v| self.value(v.clone()));
                }
                ComptimeVal::Enum { enum_id, fields, .. } => {
                    self.add(&Ty::Enum(*enum_id));
                    fields.iter().for_each(|v| self.value(v.clone()));
                }
                ComptimeVal::Unit | ComptimeVal::Bool(_) | ComptimeVal::Char(_) | ComptimeVal::Str(_) => {}
            },
            _ => {}
        }
        self.seen.insert(ty.clone());
        self.texts.push(self.text(ty));
    }

    pub fn module(&self, number: usize) -> &str {
        self.modules[number]
    }

    fn declared(&self, (module, name, args): &(usize, String, Vec<Ty>)) -> String {
        listed(&format!("type {}::{name}", self.modules[*module]), self.all(args))
    }

    pub fn all(&self, types: &[Ty]) -> Vec<String> {
        types.iter().map(|t| self.text(t)).collect()
    }

    pub fn text(&self, ty: &Ty) -> String {
        let one = |head: &str, t: &Ty| listed(head, vec![self.text(t)]);
        let sized = |head: &str, t: &Ty, n: usize| listed(head, vec![self.text(t), format!("{n}usize")]);
        let call = |head: &str, params: &[Ty], ret: &Ty| listed(head, [vec![self.text(ret)], self.all(params)].concat());
        if let Some(name) = ty.primitive_name() {
            return name.into();
        }
        match ty {
            Ty::Unit => "()".into(),
            Ty::Never => "Never".into(),
            Ty::Slice(t) => one("Slice", t),
            Ty::SliceMut(t) => one("SliceMut", t),
            Ty::Ptr(t) => one("Ptr", t),
            Ty::CapturePtr { ty, mutable } => one(if *mutable { "inout" } else { "let" }, ty),
            Ty::CFn { params, ret } => call("cfn", params, ret),
            Ty::FnSig { params, ret } => call("fn", params, ret),
            Ty::BoxedFn { params, ret, marks } => call(&format!("box{}", marks.text().replace(' ', "")), params, ret),
            Ty::Closure(id) if self.by_place => {
                let f = &self.hir.functions[self.hir.closures[*id].call_fn_id];
                let owner = self.owners.get(id).map_or(String::new(), |of| format!(" of {}", self.function(*of)));
                format!("closure {}@{}{owner}[]", self.modules[f.mod_idx.map_or(0, |i| i + 1)], f.span.start)
            }
            Ty::FnItem(id) if self.by_place => format!("item {}[]", self.function(*id)),
            Ty::Closure(id) => listed(&format!("closure {}", self.hir.functions[self.hir.closures[*id].call_fn_id].name), Vec::new()),
            Ty::FnItem(id) => listed(&format!("item {}", self.hir.functions[*id].name), Vec::new()),
            Ty::Struct(id) => self.declared(&self.hir.origins.structs[*id]),
            Ty::Enum(id) => self.declared(&self.hir.origins.enums[*id]),
            Ty::Tuple(parts) => listed("tuple", self.all(parts)),
            Ty::Array { elem, len } => sized("Array", elem, *len),
            Ty::Simd { elem, len } => sized("Simd", elem, *len),
            Ty::Mask { elem, len } => sized("Mask", elem, *len),
            Ty::Comptime(v) => self.value_text(v),
            _ => unreachable!("a primitive"),
        }
    }

    fn value_text(&self, v: &ComptimeVal) -> String {
        let all = |values: &[ComptimeVal]| values.iter().map(|v| self.value_text(v)).collect::<Vec<_>>();
        match v {
            ComptimeVal::Unit => "unit".into(),
            ComptimeVal::Bool(b) => b.to_string(),
            ComptimeVal::Char(c) => format!("char:{c}"),
            ComptimeVal::Int { val, ty } => format!("{val}{}", self.text(ty)),
            ComptimeVal::UInt { val, ty } => format!("{val}{}", self.text(ty)),
            ComptimeVal::Float { bits, ty } => format!("{}:{bits:016x}", self.text(ty)),
            ComptimeVal::Str(s) => quoted(s),
            ComptimeVal::Tuple(values) => listed("values", all(values)),
            ComptimeVal::Array(values) => listed("array", all(values)),
            ComptimeVal::Struct { struct_id, fields } => listed("value", [vec![self.text(&Ty::Struct(*struct_id))], all(fields)].concat()),
            ComptimeVal::Enum { enum_id, variant_idx, fields } => {
                listed(&format!("variant {variant_idx}"), [vec![self.text(&Ty::Enum(*enum_id))], all(fields)].concat())
            }
        }
    }

    fn block(&mut self, b: &HirBlock) {
        self.add(&b.ty);
        b.stmts.iter().for_each(|s| self.stmt(s));
        b.tail.iter().for_each(|e| self.expr(e));
    }

    fn stmt(&mut self, s: &HirStmt) {
        match s {
            HirStmt::Let { value, .. } => self.expr(value),
            HirStmt::BindBorrow { place, .. } | HirStmt::Hold { place, .. } => self.place(place),
            HirStmt::Assign { target, value, .. } => {
                self.place(target);
                self.expr(value);
            }
            HirStmt::For { start, end, body, .. } => {
                self.expr(start);
                self.expr(end);
                self.block(body);
            }
            HirStmt::While { cond, body } => {
                self.expr(cond);
                self.block(body);
            }
            HirStmt::Loop { body, .. } | HirStmt::Defer(body, _) | HirStmt::ErrDefer(body, _) => self.block(body),
            HirStmt::Expr(e) => self.expr(e),
        }
    }

    fn place(&mut self, p: &HirPlace) {
        self.add(&p.ty);
        match &p.kind {
            HirPlaceKind::Local(_) => {}
            HirPlaceKind::Field { base, .. } | HirPlaceKind::TupleIndex { base, .. } | HirPlaceKind::DerefCapture(base) => self.place(base),
            HirPlaceKind::Index { base, index } => {
                self.place(base);
                self.expr(index);
            }
            HirPlaceKind::Call { call, .. } => self.expr(call),
        }
    }

    fn exprs<'e>(&mut self, all: impl IntoIterator<Item = &'e HirExpr>) {
        all.into_iter().for_each(|e| self.expr(e));
    }

    // Without `_`, so that a new kind of node cannot be forgotten here.
    fn expr(&mut self, e: &HirExpr) {
        use HirExprKind as K;
        self.add(&e.ty);
        match &e.kind {
            K::IntLit(_) | K::U8Lit(_) | K::UsizeLit(_) | K::IntVal(_) | K::FloatLit(_) | K::BoolLit(_) | K::CharLit(_) | K::StrLit(_)
            | K::UnitLit | K::MoveLocal(_) | K::AddrOfLocal(_) | K::FnItemLit(_) | K::CFnPtr(_) | K::Break { .. } | K::Continue { .. } => {}
            K::Place(p) | K::MoveField(p) | K::AddrOf(p) => self.place(p),
            K::ClosureLit { closure_id, fields } => {
                self.exprs(fields);
                self.note(Inside::Closure(*closure_id));
            }
            K::StructLit { fields, .. } | K::EnumLit { fields, .. } => self.exprs(fields),
            K::ArrayLit(parts) | K::TupleLit(parts) | K::SimdOp { args: parts, .. } => self.exprs(parts),
            K::BoxClosure { closure_expr: e, .. } | K::TupleIndex { base: e, .. } | K::Try { expr: e, .. } | K::ArrayFilled { value: e, .. }
            | K::Unary { expr: e, .. } => self.expr(e),
            K::CallBoxedFn { callee, args } => {
                self.expr(callee);
                self.exprs(args);
            }
            K::ThreadSpawn { closure_expr, ret_ty, .. } => {
                self.expr(closure_expr);
                self.add(ret_ty);
            }
            K::ScopeSpawn { scope_expr: a, closure_expr: b, .. }
            | K::TaskGroupSpawn { group_expr: a, closure_expr: b, .. }
            | K::MutElemAccess { elem_expr: a, closure_expr: b, .. }
            | K::Binary { lhs: a, rhs: b, .. } => self.exprs([&**a, &**b]),
            K::RcAccess { rc_expr: a, closure_expr: b, inner_ty, .. } | K::AddrAccess { addr_expr: a, closure_expr: b, inner_ty, .. } => {
                self.exprs([&**a, &**b]);
                self.add(inner_ty);
            }
            K::ParFor { start, end, grain, env_fields, reduce_init, acc_ty, kernel_fn_id, combine_fn_id, env_struct_id, .. } => {
                self.exprs([&**start, &**end]);
                self.exprs(grain.iter().chain(reduce_init).map(|e| &**e));
                self.exprs(env_fields);
                acc_ty.iter().for_each(|t| self.add(t));
                self.note(Inside::ParFor { kernel: *kernel_fn_id, join: *combine_fn_id, env: *env_struct_id });
            }
            K::VectorFor { start, end, body, .. } => {
                self.exprs([&**start, &**end]);
                self.block(body);
            }
            K::Slice { base, start, end } => {
                self.expr(base);
                self.exprs(start.iter().chain(end).map(|e| &**e));
            }
            K::Cast { expr, to, .. } | K::TryCast { expr, to, .. } => {
                self.expr(expr);
                self.add(to);
            }
            K::Call { callee, args } => {
                if let HirCallee::Builtin(b) = callee {
                    b.tys().into_iter().for_each(|t| self.add(t));
                }
                for arg in args {
                    match arg {
                        HirArg::Value(e) => self.expr(e),
                        HirArg::Inout(p) => self.place(p),
                    }
                }
            }
            K::If { cond, then_block, else_branch } => {
                self.expr(cond);
                self.block(then_block);
                self.exprs(else_branch.iter().map(|e| &**e));
            }
            K::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                self.exprs(arms.iter().map(|a| &a.body));
            }
            K::Block(b) | K::Relaxed(b) => self.block(b),
            K::Return { value, .. } => self.exprs(value.iter().map(|e| &**e)),
            K::SimdLoad { src, idx, elem, .. } => {
                self.exprs([&**src, &**idx]);
                self.add(elem);
            }
            K::SimdStore { vec, dst_place, idx, elem, .. } => {
                self.exprs([&**vec, &**idx]);
                self.place(dst_place);
                self.add(elem);
            }
        }
    }
}
