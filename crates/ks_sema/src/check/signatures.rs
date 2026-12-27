//! The methods of an `impl` have the signatures that the trait gives them.
//!
//! Both signatures are read as [`Form`]s, types in which every name stands for one declaration, and
//! compared part by part. `Self`, the associated types and the type parameters of the `impl` are put in
//! first, and the type parameters of a method count by their position. No type is made for this, so
//! it works for generic methods too. A form that cannot be read has an error elsewhere: the types of a
//! trait are checked in `generic_bodies`, those of an `impl` with its methods.

use std::collections::HashMap;

use ks_syntax::*;

use crate::comptime::ComptimeVal;
use crate::hir::{BuiltinType, Ty};

use super::generic_bodies::shown_name;
use super::io_params::is_hidden;
use super::modules::{ResolvedTypeTarget, TargetKey, PRELUDE_MOD};
use super::mono::{fn_marks, MonoContext};
use super::traits::place_of;
use super::{err, SemaError};

type Key = (usize, String);

/// A type or a compile-time value in a signature.
#[derive(Clone, PartialEq)]
enum Form {
    /// A type parameter: first those of the `impl`, then those of the method.
    Param(usize),
    /// `T.Item` of a type parameter.
    Assoc(Box<Form>, String),
    BuiltIn(String, Vec<Form>),
    Declared(Key, Vec<Form>),
    Tuple(Vec<Form>),
    Ptr(Box<Form>),
    Fn(Vec<Form>, Box<Form>, FnMarks),
    CFn(Vec<Form>, Box<Form>),
    Value(ComptimeVal),
    /// `N + 1` with a parameter in it.
    Sum(BinOp, Box<Form>, Box<Form>),
}

/// The names that a signature may use, in the module `module`.
struct Names {
    module: usize,
    known: HashMap<String, Form>,
}

/// What a type parameter says besides its name.
#[derive(PartialEq)]
struct Demands {
    /// The type of a comptime parameter.
    value: Option<Form>,
    bounds: Vec<Key>,
    assoc: Vec<(String, Vec<Key>, Option<Form>)>,
}

/// The type parameters by position, as the `impl` calls them, and the module where that is read.
struct Reader<'n> {
    module: usize,
    params: &'n [String],
}

/// So deep that it can only be a circle.
const MAX_DEPTH: usize = 64;

impl<'a> MonoContext<'a> {
    /// Compares the methods of the `impl` blocks of a module with their traits. Gives the numbers of those
    /// methods in `items` that could not be compared, because a constant has no value yet.
    pub(super) fn check_signatures(&mut self, mod_id: usize, items: &'a [Item], only: Option<&[(usize, usize)]>) -> Vec<(usize, usize)> {
        let mut later = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let ItemKind::Impl(imp) = &item.kind else { continue };
            if only.is_some_and(|o| !o.iter().any(|(of, _)| *of == i)) {
                continue;
            }
            let Some(name) = &imp.trait_name else { continue };
            let Ok(of) = self.resolve_trait_target(mod_id, imp.trait_mod.as_deref(), name, imp.span) else { continue };
            let Ok(target) = self.resolve_target_key(mod_id, imp.target_mod.as_deref(), &imp.target, imp.span) else { continue };
            // One with an error is not there.
            if !self.impls.of_trait(&of, &target).is_some_and(|(_, known)| std::ptr::eq(known, imp)) {
                continue;
            }
            for (n, m) in imp.methods.iter().enumerate() {
                if only.is_some_and(|o| !o.contains(&(i, n))) {
                    continue;
                }
                match self.check_signature(mod_id, imp, &of, &target, &m.def) {
                    Ok(true) => {}
                    Ok(false) => later.push((i, n)),
                    Err(e) => {
                        self.record(mod_id, e);
                        self.wrong_methods.insert((mod_id, m.def.span.start));
                    }
                }
            }
        }
        later
    }

    /// False if a part of one of the signatures means nothing.
    pub(super) fn check_signature(&mut self, mod_id: usize, imp: &ImplDef, of: &Key, target: &TargetKey, f: &FnDef) -> Result<bool, SemaError> {
        let (_, t) = self.trait_defs[of];
        let Some(m) = t.methods.iter().find(|m| m.name == f.name) else { return Ok(true) };
        let (name, of_name) = (&f.name, &t.name);

        let written = |gs: &[GenericParam]| gs.iter().filter(|g| !is_hidden(g)).count();
        if f.generics.len() != m.generics.len() && written(&f.generics) != written(&m.generics) {
            let (has, wants) = (written(&f.generics), written(&m.generics));
            return Err(differs(format!("method `{name}` in `impl {of_name}` has {has} type parameter(s), trait expects {wants}"), f.span));
        }

        let of_impl: HashMap<String, Form> = imp.generics.iter().enumerate().map(|(i, g)| (g.name.clone(), Form::Param(i))).collect();
        let args = (0..imp.generics.len()).map(Form::Param).collect();
        let this = match target {
            TargetKey::Named(m, n) => Form::Declared((*m, n.clone()), args),
            TargetKey::Tuple(_) => Form::Tuple(args),
            _ => Form::BuiltIn(target.display_name().into(), args),
        };
        let mut ours = Names { module: mod_id, known: of_impl };
        ours.known.insert("Self".into(), this.clone());
        let mut theirs = Names { module: of.0, known: HashMap::from([("Self".into(), this)]) };
        for (a, ty, _) in &imp.assoc_types {
            let Some(form) = self.form(&ours, ty, MAX_DEPTH) else { return Ok(false) };
            theirs.known.insert(a.clone(), form.clone());
            // `Self.Item` in the trait is the one of this `impl`, whatever other traits the type has.
            theirs.known.insert(format!("Self.{a}"), form.clone());
            ours.known.insert(a.clone(), form);
        }
        for (names, generics) in [(&mut ours, &f.generics), (&mut theirs, &m.generics)] {
            let forms = generics.iter().enumerate().map(|(i, g)| (g.name.clone(), Form::Param(imp.generics.len() + i)));
            names.known.extend(forms);
        }
        // Where the number of `io: Io` differs, the trait may have more than the `impl`.
        let own = f.generics.iter().chain(m.generics.iter().skip(f.generics.len()));
        let params: Vec<String> = imp.generics.iter().chain(own).map(|g| shown_name(g).to_string()).collect();
        let reader = Reader { module: mod_id, params: &params };

        for (i, (g, wanted)) in f.generics.iter().zip(&m.generics).enumerate() {
            if is_hidden(g) || is_hidden(wanted) {
                // A parameter of the method has it as its type.
                continue;
            }
            let (Some(has), Some(wants)) = (self.demands(&ours, g), self.demands(&theirs, wanted)) else { return Ok(false) };
            if has != wants || g.is_comptime != wanted.is_comptime {
                let shown = &params[imp.generics.len() + i];
                let (has, wants) = (self.show_demands(&reader, shown, &has), self.show_demands(&reader, shown, &wants));
                return Err(differs(format!("method `{name}` in `impl {of_name}` has the type parameter `{has}`, trait expects `{wants}`"), g.span));
            }
        }

        for (p, wanted) in f.params.iter().zip(&m.params) {
            if p.is_self != wanted.is_self {
                let wants = if wanted.is_self { "`self`" } else { "one that is not `self`" };
                return Err(differs(format!("parameter `{}` in method `{name}` stands where the trait expects {wants}", p.name), p.span));
            }
            let (Some(has), Some(wants)) = (self.form(&ours, &p.ty, MAX_DEPTH), self.form(&theirs, &wanted.ty, MAX_DEPTH)) else {
                return Ok(false);
            };
            if has != wants {
                let (shown, wants, can_write) = self.show_both(&reader, &has, &wants);
                let e = differs(format!("parameter `{}` in method `{name}` has type `{shown}`, trait expects `{wants}`", p.name), p.ty.span);
                return Err(with_type(e, p.ty.span, &wants, can_write));
            }
        }
        // `[I: Io](io: I)` for `io: Io` is the same, but the bound has to be there.
        for (g, wanted) in f.generics.iter().zip(&m.generics) {
            let (Some(has), Some(wants)) = (self.demands(&ours, g), self.demands(&theirs, wanted)) else { return Ok(false) };
            if has != wants {
                let shown = shown_name(g);
                let (has, wants) = (self.show_demands(&reader, shown, &has), self.show_demands(&reader, shown, &wants));
                return Err(differs(format!("method `{name}` in `impl {of_name}` has the type parameter `{has}`, trait expects `{wants}`"), g.span));
            }
        }

        let (Some(has), Some(wants)) = (self.result_form(&ours, &f.ret_ty), self.result_form(&theirs, &m.ret_ty)) else { return Ok(false) };
        if has != wants {
            let (shown, wants, can_write) = self.show_both(&reader, &has, &wants);
            let e = differs(format!("method `{name}` in `impl {of_name}` returns `{shown}`, trait expects `{wants}`"), f.span);
            return Err(match &f.ret_ty {
                Some(ty) => with_type(SemaError { span: ty.span, ..e }, ty.span, &wants, can_write),
                None => SemaError { hint: Some(format!("write `-> {wants}` after the parameters")), ..e },
            });
        }
        Ok(true)
    }

    fn result_form(&mut self, names: &Names, ty: &Option<TypeExpr>) -> Option<Form> {
        match ty {
            None => Some(Form::Tuple(Vec::new())),
            Some(TypeExpr { kind: TypeExprKind::Named { qualifier: None, name, args }, .. }) if name == "Never" && args.is_empty() => {
                Some(Form::BuiltIn(name.clone(), Vec::new()))
            }
            Some(ty) => self.form(names, ty, MAX_DEPTH),
        }
    }

    fn demands(&mut self, names: &Names, g: &GenericParam) -> Option<Demands> {
        let value = match (&g.const_ty, g.is_comptime) {
            (Some(ty), _) => Some(self.form(names, ty, MAX_DEPTH)?),
            (None, true) => Some(Form::BuiltIn("usize".into(), Vec::new())),
            (None, false) => None,
        };
        let mut assoc = Vec::new();
        for a in &g.assoc {
            let equals = match &a.equals {
                Some(ty) => Some(self.form(names, ty, MAX_DEPTH)?),
                None => None,
            };
            assoc.push((a.name.clone(), self.bounds(names.module, &a.bounds, a.span)?, equals));
        }
        assoc.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
        Some(Demands { value, bounds: self.bounds(names.module, &g.bounds, g.span)?, assoc })
    }

    /// Their order says nothing.
    fn bounds(&self, module: usize, bounds: &[String], span: Span) -> Option<Vec<Key>> {
        let mut keys = bounds.iter().map(|b| self.resolve_trait_target(module, None, b, span).ok()).collect::<Option<Vec<_>>>()?;
        keys.sort();
        keys.dedup();
        Some(keys)
    }

    fn forms<'t>(&mut self, names: &Names, tys: impl IntoIterator<Item = &'t TypeExpr>, depth: usize) -> Option<Vec<Form>> {
        tys.into_iter().map(|t| self.form(names, t, depth)).collect()
    }

    /// Follows `resolve_type`. `None` if that would find an error.
    fn form(&mut self, names: &Names, ty: &TypeExpr, depth: usize) -> Option<Form> {
        let depth = depth.checked_sub(1)?;
        let (qualifier, name, args) = match &ty.kind {
            TypeExprKind::Unit => return Some(Form::Tuple(Vec::new())),
            TypeExprKind::Tuple(parts) => return Some(Form::Tuple(self.forms(names, parts, depth)?)),
            TypeExprKind::Ptr(to) => return Some(Form::Ptr(Box::new(self.form(names, to, depth)?))),
            TypeExprKind::Fn { params, ret, marks } => {
                return Some(Form::Fn(self.forms(names, params, depth)?, Box::new(self.form(names, ret, depth)?), *marks));
            }
            TypeExprKind::CFn { params, ret } => {
                return Some(Form::CFn(self.forms(names, params, depth)?, Box::new(self.form(names, ret, depth)?)));
            }
            TypeExprKind::Named { qualifier, name, args } => (qualifier.as_deref(), name, args),
        };
        if let Some(q) = qualifier
            && let Some(base) = names.known.get(q)
        {
            if !args.is_empty() {
                return None;
            }
            if let Some(known) = names.known.get(&format!("{q}.{name}")) {
                return Some(known.clone());
            }
            return self.assoc_form(names.module, base.clone(), name, depth);
        }
        if qualifier.is_none() {
            if let Some(known) = names.known.get(name) {
                return args.is_empty().then(|| known.clone());
            }
            if Ty::from_primitive_name(name).is_some() {
                return args.is_empty().then(|| Form::BuiltIn(name.clone(), Vec::new()));
            }
            if name == "Never" {
                return None;
            }
            let has_len = match BuiltinType::parse(name) {
                Some(BuiltinType::Slice | BuiltinType::SliceMut) => Some(false),
                Some(BuiltinType::Array | BuiltinType::Simd | BuiltinType::Mask) => Some(true),
                _ if name == "__Lent" && names.module == PRELUDE_MOD => Some(false),
                _ => None,
            };
            if let Some(has_len) = has_len {
                let mut parts = args.iter().map(|a| self.arg_form(names, a, depth)).collect::<Option<Vec<_>>>()?;
                if parts.len() != 1 + usize::from(has_len) {
                    return None;
                }
                // A length is a `usize`, whatever the type of the constant.
                if let Some(Form::Value(v)) = parts.get_mut(1) {
                    *v = ComptimeVal::UInt { val: v.as_usize()? as u128, ty: Ty::Usize };
                }
                return Some(Form::BuiltIn(name.clone(), parts));
            }
        }
        let key = match self.resolve_type_target(names.module, qualifier, name, ty.span).ok()?? {
            ResolvedTypeTarget::Struct(m, n) | ResolvedTypeTarget::Enum(m, n) => (m, n),
        };
        let takes = match self.type_defs.get(&key) {
            Some((_, t)) => t.generics.len(),
            None => self.enum_defs.get(&key)?.1.generics.len(),
        };
        let parts = args.iter().map(|a| self.arg_form(names, a, depth)).collect::<Option<Vec<_>>>()?;
        (parts.len() == takes).then_some(Form::Declared(key, parts))
    }

    /// `base.name`, with the type that the `impl` for `base` gives.
    fn assoc_form(&mut self, module: usize, base: Form, name: &str, depth: usize) -> Option<Form> {
        let (target, args) = match &base {
            Form::Param(_) | Form::Assoc(..) => return Some(Form::Assoc(Box::new(base), name.into())),
            Form::Declared((m, n), args) => (TargetKey::Named(*m, n.clone()), args.clone()),
            Form::Tuple(parts) => (TargetKey::Tuple(parts.len()), parts.clone()),
            Form::BuiltIn(of, args) => (self.resolve_target_key(PRELUDE_MOD, None, of, Span::new(0, 0)).ok()?, args.clone()),
            _ => return None,
        };
        let (impl_mod, imp, ty) = self.assoc_type_of(module, &target, name)?;
        let mut known: HashMap<String, Form> = imp.generics.iter().map(|g| g.name.clone()).zip(args).collect();
        known.insert("Self".into(), base);
        self.form_of_impl(&Names { module: impl_mod, known }, imp, name, ty, depth)
    }

    /// `ty` behind `type name = ` in an `impl`, which may name the associated types in front of it.
    fn form_of_impl(&mut self, names: &Names, imp: &'a ImplDef, name: &str, ty: &TypeExpr, depth: usize) -> Option<Form> {
        let mut known = names.known.clone();
        for (earlier, of, _) in imp.assoc_types.iter().take_while(|(n, _, _)| n != name) {
            if !names.known.contains_key(earlier) && place_of(ty, earlier).is_some() {
                known.insert(earlier.clone(), self.form_of_impl(names, imp, earlier, of, depth)?);
            }
        }
        self.form(&Names { module: names.module, known }, ty, depth)
    }

    fn arg_form(&mut self, names: &Names, arg: &TypeArg, depth: usize) -> Option<Form> {
        match arg {
            TypeArg::Type(ty) if fn_marks(arg) != FnMarks::default() => self.form(names, ty, depth),
            TypeArg::Type(TypeExpr { kind: TypeExprKind::Named { qualifier, name, args }, span })
                if args.is_empty() && !names.known.contains_key(qualifier.as_ref().unwrap_or(name)) =>
            {
                match self.lookup_comptime_const(names.module, qualifier.as_deref(), name, *span).ok()? {
                    Some((_, value)) => Some(Form::Value(value)),
                    None => self.form(names, arg_type(arg)?, depth),
                }
            }
            TypeArg::Type(ty) => self.form(names, ty, depth),
            TypeArg::ConstInt(n, _) => Some(Form::Value(ComptimeVal::UInt { val: u128::from(*n), ty: Ty::Usize })),
            TypeArg::ConstExpr(e) => self.value_form(names, e, depth),
        }
    }

    fn value_form(&mut self, names: &Names, e: &Expr, depth: usize) -> Option<Form> {
        let depth = depth.checked_sub(1)?;
        match &e.kind {
            ExprKind::Ident(name) if names.known.contains_key(name) => names.known.get(name).cloned(),
            ExprKind::Binary { op, lhs, rhs } => {
                let (l, r) = (self.value_form(names, lhs, depth)?, self.value_form(names, rhs, depth)?);
                match (&l, &r) {
                    (Form::Value(_), Form::Value(_)) => self.value_of(names.module, e),
                    _ => Some(Form::Sum(*op, Box::new(l), Box::new(r))),
                }
            }
            _ => self.value_of(names.module, e),
        }
    }

    /// The value of an expression without parameters.
    fn value_of(&mut self, module: usize, e: &Expr) -> Option<Form> {
        // An error in it is for the check of the type, not for the comparison.
        let (errors, failed) = (self.errors.len(), self.failed);
        let mut eval = |ty: Option<&Ty>| super::comptime_eval::eval_comptime_expr(self, module, &HashMap::new(), e, ty);
        let found = eval(None).or_else(|_| eval(Some(&Ty::Usize)));
        self.errors.truncate(errors);
        self.failed = failed;
        found.ok().map(|(_, value)| Form::Value(value))
    }

    /// The texts of two forms that differ, and if the second can stand in the source of the `impl`.
    fn show_both(&self, r: &Reader<'_>, has: &Form, wants: &Form) -> (String, String, bool) {
        let mut can_write = true;
        let has = self.show(r, has, &mut true);
        let wants = self.show(r, wants, &mut can_write);
        (has, wants, can_write)
    }

    fn show(&self, r: &Reader<'_>, form: &Form, can_write: &mut bool) -> String {
        let mut list = |forms: &[Form]| forms.iter().map(|f| self.show(r, f, can_write)).collect::<Vec<_>>().join(", ");
        let with_args = |name: String, args: String| if args.is_empty() { name } else { format!("{name}[{args}]") };
        match form {
            Form::Param(i) => r.params[*i].clone(),
            Form::Assoc(of, name) => format!("{}.{name}", self.show(r, of, can_write)),
            Form::BuiltIn(name, args) => with_args(name.clone(), list(args)),
            Form::Declared((module, name), args) => {
                let args = list(args);
                let here = self.resolve_type_target(r.module, None, name, Span::new(0, 0));
                let means_it = |t: &ResolvedTypeTarget| match t {
                    ResolvedTypeTarget::Struct(m, n) | ResolvedTypeTarget::Enum(m, n) => m == module && n == name,
                };
                let is_known = matches!(&here, Ok(Some(t)) if means_it(t)) && !r.params.contains(name);
                *can_write &= is_known;
                let shown = if is_known || *module == PRELUDE_MOD { name.clone() } else { format!("{}.{name}", self.mod_scopes[*module].name) };
                with_args(shown, args)
            }
            Form::Tuple(parts) => format!("({})", list(parts)),
            Form::Ptr(to) => format!("*{}", self.show(r, to, can_write)),
            Form::Fn(params, ret, marks) => {
                let params = list(params);
                format!("fn({params}) -> {}{}", self.show(r, ret, can_write), marks.text())
            }
            Form::CFn(params, ret) => {
                let params = list(params);
                format!("extern \"C\" fn({params}) -> {}", self.show(r, ret, can_write))
            }
            Form::Value(v) => match v {
                ComptimeVal::UInt { val, .. } => val.to_string(),
                ComptimeVal::Int { val, .. } => val.to_string(),
                ComptimeVal::Bool(b) => b.to_string(),
                _ => {
                    *can_write = false;
                    format!("{v:?}")
                }
            },
            Form::Sum(op, l, rhs) => {
                *can_write = false;
                let op = match op {
                    BinOp::Add => "+",
                    BinOp::Sub => "-",
                    BinOp::Mul => "*",
                    BinOp::Div => "/",
                    _ => "..",
                };
                format!("{} {op} {}", self.show(r, l, can_write), self.show(r, rhs, can_write))
            }
        }
    }

    fn show_demands(&self, r: &Reader<'_>, name: &str, d: &Demands) -> String {
        let bounds = |keys: &[Key]| keys.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>().join(" + ");
        if let Some(value) = &d.value {
            return format!("comptime {name}: {}", self.show(r, value, &mut true));
        }
        let own = if d.bounds.is_empty() { name.to_string() } else { format!("{name}: {}", bounds(&d.bounds)) };
        let of_assoc = |(a, keys, equals): &(String, Vec<Key>, Option<Form>)| match equals {
            Some(form) => format!("{name}.{a} = {}", self.show(r, form, &mut true)),
            None => format!("{name}.{a}: {}", bounds(keys)),
        };
        std::iter::once(own).chain(d.assoc.iter().map(of_assoc)).collect::<Vec<_>>().join(", ")
    }
}

fn arg_type(arg: &TypeArg) -> Option<&TypeExpr> {
    match arg {
        TypeArg::Type(ty) => Some(ty),
        _ => None,
    }
}

fn differs(message: String, span: Span) -> SemaError {
    let mut e = err(message, span);
    e.code = "E0016";
    e.hint = Some("a method of an `impl` has the signature that the trait gives it, with this type as `Self`".into());
    e
}

fn with_type(mut e: SemaError, span: Span, wants: &str, can_write: bool) -> SemaError {
    e.hint = Some(format!("write `{wants}`, or change the trait"));
    if can_write {
        // The body may need a change too.
        e.fixes = vec![Fix::single(format!("write `{wants}`"), Applicability::MaybeIncorrect, span, wants)];
    }
    e
}
