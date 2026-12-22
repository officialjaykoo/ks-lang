//! Checks the bodies of generic functions against the bounds of their type parameters.
//!
//! A generic body is compiled once for each set of types it is used with, and each copy may use all
//! that its types can do. That alone would let `fn f(io: Io)` call a method of `BlockingIo` that
//! `Io` lacks. So each body is also checked with *stand-ins*: empty structs, one for each type
//! parameter, that implement exactly the traits in its bounds. The results are thrown away.
//!
//! A stand-in is `Copy`, because no bound can ask for that: moves are checked for the types in use.
//! What else no bound can express is left to the types in use too, see `beyond_bounds`.

use std::cell::OnceCell;
use std::collections::HashMap;

use ks_syntax::*;

use crate::hir::*;

use super::items::{fn_has_comptime_param, fn_has_fn_param};
use super::modules::{SourceModule, TargetKey};
use super::mono::MonoContext;
use super::{FnSig, ModuleError, SemaError};

/// Starts the number that keeps stand-ins of the same name apart.
const NUMBER: char = '#';

/// The declarations of the stand-ins, and the bodies to check with them.
#[derive(Default)]
pub(super) struct Stubs {
    types: Vec<StubType>,
    impls: Vec<StubImpl>,
    bodies: Vec<GenericBody>,
}

struct StubType {
    owner: usize,
    def: TypeDef,
    is_assoc: bool,
}

struct StubImpl {
    trait_key: (usize, String),
    target: TargetKey,
    imp: ImplDef,
}

/// What a type parameter is replaced with.
enum Arg {
    StandIn(usize, String),
    /// A comptime parameter keeps a value it is used with.
    Known(Ty),
}

struct GenericBody {
    mod_id: usize,
    kind: BodyKind,
    span: Span,
    /// The type parameters and their bounds, for the hint.
    bounds: Vec<String>,
}

enum BodyKind {
    Fn { name: String, args: Vec<Arg>, comptime: Vec<(String, Ty)> },
    /// Method `method` of impl `item` of the module.
    Method { item: usize, method: usize, outer: Vec<Arg>, args: Vec<Arg> },
    /// A default method of a trait, for a `Self` with only that trait.
    Default { trait_key: (usize, String), method: String, this: Arg, args: Vec<Arg> },
}

struct Builder<'b, 'a> {
    mono: &'b MonoContext<'a>,
    stubs: Stubs,
}

/// Checks every generic body of the user's modules. Leaves the functions and types in `mono` as
/// they were.
pub(super) fn check_generic_bodies<'a>(
    mono: &mut MonoContext<'a>,
    modules: &'a [SourceModule],
    stubs: &'a OnceCell<Stubs>,
) -> Result<(), ModuleError> {
    let mut builder = Builder { mono, stubs: Stubs::default() };
    for (idx, sm) in modules.iter().enumerate() {
        builder.collect(idx + 1, &sm.ast).map_err(|e| in_module(idx + 1, e))?;
    }
    let found = builder.stubs;
    if found.bodies.is_empty() {
        return Ok(());
    }
    let stubs = stubs.get_or_init(|| found);

    let functions = mono.functions.len();
    let sizes = (mono.structs.len(), mono.enums.len(), mono.closures.len(), mono.extern_fns.len());
    let (multiversion, uses_par_pool) = (mono.multiversion_fns.len(), mono.uses_par_pool);
    declare(mono, stubs)?;
    for body in &stubs.bodies {
        check_body(mono, modules, stubs, body)?;
    }
    mono.functions.truncate(functions);
    mono.structs.truncate(sizes.0);
    mono.enums.truncate(sizes.1);
    mono.closures.truncate(sizes.2);
    mono.extern_fns.truncate(sizes.3);
    mono.multiversion_fns.truncate(multiversion);
    mono.uses_par_pool = uses_par_pool;
    for ids in [&mut mono.c_abi_fns, &mut mono.len_fns, &mut mono.noinline_fns] {
        ids.retain(|id| *id < functions);
    }
    Ok(())
}

fn in_module(mod_id: usize, e: SemaError) -> ModuleError {
    ModuleError {
        mod_idx: mod_id.checked_sub(1),
        code: e.code,
        message: e.message,
        hint: e.hint,
        span: e.span,
        fixes: e.fixes,
    }
}

impl Builder<'_, '_> {
    fn collect(&mut self, mod_id: usize, module: &Module) -> Result<(), SemaError> {
        for (item, it) in module.items.iter().enumerate() {
            match &it.kind {
                ItemKind::Fn(f) if has_type_param(&f.generics) => self.collect_fn(mod_id, f)?,
                ItemKind::Impl(imp) => self.collect_impl(mod_id, item, imp)?,
                ItemKind::Trait(t) if t.generics.is_empty() => self.collect_trait(mod_id, t)?,
                _ => {}
            }
        }
        Ok(())
    }

    fn collect_fn(&mut self, mod_id: usize, f: &FnDef) -> Result<(), SemaError> {
        let is_comptime = |p: &&Param| p.conv == ParamConv::Comptime;
        if fn_has_comptime_param(f) && fn_has_fn_param(f) {
            return Ok(());
        }
        let names: Vec<&String> = f.params.iter().filter(is_comptime).map(|p| &p.name).collect();
        let used = self.used_args(mod_id, &f.name);
        let Some(args) = self.args(mod_id, &f.generics, used.as_deref())? else {
            return Ok(());
        };
        let mut comptime = Vec::new();
        for (i, name) in names.into_iter().enumerate() {
            let Some(value) = used.as_ref().and_then(|u| u.get(f.generics.len() + i)) else {
                return Ok(());
            };
            comptime.push((name.clone(), value.clone()));
        }
        let kind = BodyKind::Fn { name: f.name.clone(), args, comptime };
        self.add_body(mod_id, kind, f.span, &[&f.generics]);
        Ok(())
    }

    fn collect_impl(&mut self, mod_id: usize, item: usize, imp: &ImplDef) -> Result<(), SemaError> {
        let target = self.mono.resolve_target_key(mod_id, imp.target_mod.as_deref(), &imp.target, imp.span)?;
        let used = match &target {
            TargetKey::Named(m, n) => self.used_type_args(*m, n),
            _ => None,
        };
        for (method, m) in imp.methods.iter().enumerate() {
            let def = &m.def;
            let generic = has_type_param(&imp.generics) || has_type_param(&def.generics);
            // A trait method with an `fn` parameter cannot be called at all.
            if !generic || fn_has_comptime_param(def) || (imp.trait_name.is_some() && fn_has_fn_param(def)) {
                continue;
            }
            let Some(outer) = self.args(mod_id, &imp.generics, used.as_deref())? else {
                continue;
            };
            let base = self.mono.mod_prefixed_name(mod_id, target.display_name());
            let used = self.used_args(mod_id, &format!("{base}__{}", def.name));
            let used = used.as_ref().and_then(|u| u.get(imp.generics.len()..));
            let Some(args) = self.args(mod_id, &def.generics, used)? else {
                continue;
            };
            let kind = BodyKind::Method { item, method, outer, args };
            self.add_body(mod_id, kind, def.span, &[&imp.generics, &def.generics]);
        }
        Ok(())
    }

    fn collect_trait(&mut self, mod_id: usize, t: &TraitDef) -> Result<(), SemaError> {
        let this = GenericParam {
            is_comptime: false,
            name: "Self".into(),
            const_ty: None,
            bounds: vec![t.name.clone()],
            span: t.span,
        };
        for m in t.methods.iter().filter(|m| m.default_body.is_some()) {
            if m.params.iter().any(|p| p.conv == ParamConv::Comptime || matches!(p.ty.kind, TypeExprKind::Fn { .. })) {
                continue;
            }
            let Some(args) = self.args(mod_id, &m.generics, None)? else {
                continue;
            };
            let trait_key = (mod_id, t.name.clone());
            let kind = BodyKind::Default { trait_key, method: m.name.clone(), this: self.stand_in(mod_id, &this)?, args };
            self.add_body(mod_id, kind, m.span, &[std::slice::from_ref(&this), &m.generics]);
        }
        Ok(())
    }

    fn add_body(&mut self, mod_id: usize, kind: BodyKind, span: Span, generics: &[&[GenericParam]]) {
        let shown = |g: &GenericParam| match g.bounds.is_empty() {
            true => format!("`{}` has no bounds", shown_name(g)),
            false => format!("`{}: {}`", shown_name(g), g.bounds.join(" + ")),
        };
        let bounds = generics.iter().copied().flatten().filter(|g| !g.is_comptime).map(shown).collect();
        self.stubs.bodies.push(GenericBody { mod_id, kind, span, bounds });
    }

    /// One argument for each of `generics`, or `None` if a comptime parameter has no known value.
    fn args(&mut self, mod_id: usize, generics: &[GenericParam], used: Option<&[Ty]>) -> Result<Option<Vec<Arg>>, SemaError> {
        let mut args = Vec::with_capacity(generics.len());
        for (i, g) in generics.iter().enumerate() {
            args.push(if g.is_comptime {
                let Some(value) = used.and_then(|u| u.get(i)) else {
                    return Ok(None);
                };
                Arg::Known(value.clone())
            } else {
                self.stand_in(mod_id, g)?
            });
        }
        Ok(Some(args))
    }

    /// The arguments of the first use of a function, for its comptime parameters.
    fn used_args(&self, mod_id: usize, name: &str) -> Option<Vec<Ty>> {
        first_use(&self.mono.fn_insts, mod_id, name)
    }

    fn used_type_args(&self, mod_id: usize, name: &str) -> Option<Vec<Ty>> {
        first_use(&self.mono.struct_insts, mod_id, name).or_else(|| first_use(&self.mono.enum_insts, mod_id, name))
    }

    fn stand_in(&mut self, mod_id: usize, g: &GenericParam) -> Result<Arg, SemaError> {
        let shown = shown_name(g).to_string();
        let name = self.add_type(mod_id, &shown, false, g.span);
        for bound in &g.bounds {
            let trait_key = self.mono.resolve_trait_target(mod_id, None, bound, g.span)?;
            self.add_impl(trait_key, TargetKey::Named(mod_id, name.clone()), &shown, g.span);
        }
        Ok(Arg::StandIn(mod_id, name))
    }

    fn add_type(&mut self, owner: usize, shown: &str, is_assoc: bool, span: Span) -> String {
        // No source text can spell this name. Messages leave the number out.
        let name = format!("{shown}{NUMBER}{}", self.stubs.types.len());
        let def = TypeDef { name: name.clone(), generics: Vec::new(), fields: Vec::new(), span };
        self.stubs.types.push(StubType { owner, def, is_assoc });
        name
    }

    /// An impl whose methods never return. It belongs to the module of the trait, where the types
    /// in the signatures have their meaning.
    fn add_impl(&mut self, trait_key: (usize, String), target: TargetKey, shown: &str, span: Span) {
        let (_, t) = self.mono.trait_defs[&trait_key];
        let assoc_types = (t.assoc_types.iter())
            .map(|a| {
                let name = self.add_type(trait_key.0, &format!("{shown}.{a}"), true, span);
                let kind = TypeExprKind::Named { qualifier: None, name, args: Vec::new() };
                (a.clone(), TypeExpr { kind, span }, span)
            })
            .collect();
        let methods = (t.methods.iter())
            .filter(|m| m.default_body.is_none())
            .map(|m| {
                let empty = Block { stmts: Vec::new(), tail: None, span };
                let body = Block { stmts: vec![Stmt { kind: StmtKind::Loop { body: empty }, span }], tail: None, span };
                let def = FnDef {
                    is_unsafe: false,
                    is_relaxed: false,
                    is_cold: false,
                    name: m.name.clone(),
                    generics: m.generics.clone(),
                    params: m.params.clone(),
                    ret_ty: m.ret_ty.clone(),
                    ret_place: None,
                    body,
                    span,
                };
                ImplMethod { is_pub: true, def }
            })
            .collect();
        let imp = ImplDef {
            is_unsafe: false,
            generics: Vec::new(),
            trait_mod: None,
            trait_name: Some(trait_key.1.clone()),
            target_mod: None,
            target: target.display_name().to_string(),
            target_args: Vec::new(),
            assoc_types,
            methods,
            span,
        };
        self.stubs.impls.push(StubImpl { trait_key, target, imp });
    }
}

fn has_type_param(generics: &[GenericParam]) -> bool {
    generics.iter().any(|g| !g.is_comptime)
}

/// `Io` for the type parameter behind `io: Io`.
fn shown_name(g: &GenericParam) -> &str {
    g.name.split('(').next().unwrap_or(&g.name)
}

fn first_use(insts: &HashMap<(usize, String, Vec<Ty>), usize>, mod_id: usize, name: &str) -> Option<Vec<Ty>> {
    let uses = insts.iter().filter(|((m, n, _), _)| *m == mod_id && n == name);
    uses.min_by_key(|(_, id)| **id).map(|((_, _, args), _)| args.clone())
}

fn declare<'a>(mono: &mut MonoContext<'a>, stubs: &'a Stubs) -> Result<(), ModuleError> {
    for t in &stubs.types {
        mono.type_defs.insert((t.owner, t.def.name.clone()), (true, &t.def));
        let sid = mono
            .instantiate_struct(t.owner, &t.def.name, Vec::new(), t.def.span)
            .map_err(|e| in_module(t.owner, e))?;
        mono.stand_ins.insert(sid);
    }
    for i in &stubs.impls {
        mono.trait_impls.insert((i.trait_key.clone(), i.target.clone()), (i.trait_key.0, &i.imp));
    }
    Ok(())
}

fn check_body<'a>(
    mono: &mut MonoContext<'a>,
    modules: &'a [SourceModule],
    stubs: &Stubs,
    body: &GenericBody,
) -> Result<(), ModuleError> {
    let report = |mut e: ModuleError| {
        let bounds = body.bounds.join(", ");
        e.message = without_numbers(&e.message);
        e.hint = Some(format!("a generic function may use only what its bounds promise, whatever types it is used with; here {bounds}"));
        Err(e)
    };
    if let Err(e) = mono.queue_body(modules, body) {
        let e = in_module(body.mod_id, e);
        return if beyond_bounds(stubs, &e) { Ok(()) } else { report(e) };
    }
    while let Err(e) = super::comptime_eval::drain_worklist(mono) {
        if !beyond_bounds(stubs, &e) {
            return report(e);
        }
    }
    Ok(())
}

/// `T` for each `T#12` in `message`.
fn without_numbers(message: &str) -> String {
    let mut parts = message.split(NUMBER);
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |text, part| text + part.trim_start_matches(|c: char| c.is_ascii_digit()))
}

/// True for errors that no bound could prevent, so only the types in use can tell: errors inside
/// std, whose bodies are trusted, about associated types, which take no bounds, about the numbers a
/// `Simd` needs, and at compile time.
fn beyond_bounds(stubs: &Stubs, e: &ModuleError) -> bool {
    e.mod_idx.is_none()
        || matches!(e.code, "E0029" | "E0030")
        || (e.message.contains(" element type `") && e.message.contains("` is not supported"))
        || stubs.types.iter().any(|t| t.is_assoc && e.message.contains(&format!("{}`", t.def.name)))
}

impl<'a> MonoContext<'a> {
    pub(super) fn is_stand_in(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Struct(sid) if self.stand_ins.contains(sid))
    }

    fn stub_ty(&mut self, arg: &Arg, span: Span) -> Result<Ty, SemaError> {
        match arg {
            Arg::StandIn(owner, name) => Ok(Ty::Struct(self.instantiate_struct(*owner, name, Vec::new(), span)?)),
            Arg::Known(ty) => Ok(ty.clone()),
        }
    }

    fn stub_tys(&mut self, args: &[Arg], span: Span) -> Result<Vec<Ty>, SemaError> {
        args.iter().map(|a| self.stub_ty(a, span)).collect()
    }

    /// Puts `body` on the worklist, with stand-ins for its type parameters.
    fn queue_body(&mut self, modules: &'a [SourceModule], body: &GenericBody) -> Result<(), SemaError> {
        let (mod_id, span) = (body.mod_id, body.span);
        match &body.kind {
            BodyKind::Fn { name, args, comptime } => {
                let args = self.stub_tys(args, span)?;
                let (_, _, def) = self.fn_defs[&(mod_id, name.clone())];
                if !comptime.is_empty() {
                    let values = (comptime.iter())
                        .filter_map(|(n, t)| match t {
                            Ty::Comptime(v) => Some((n.clone(), (**v).clone())),
                            _ => None,
                        })
                        .collect();
                    self.instantiate_fn_with_comptime(mod_id, name, args, values, span)?;
                } else if fn_has_fn_param(def) {
                    let subst = names_to_types(&def.generics, &args);
                    let callables = self.stub_callables(mod_id, &def.params, &subst)?;
                    self.instantiate_fn_with_overrides(mod_id, name, args, callables, span)?;
                } else {
                    self.instantiate_fn(mod_id, name, args, span)?;
                }
            }
            BodyKind::Method { item, method, outer, args } => {
                let ItemKind::Impl(imp) = &modules[mod_id - 1].ast.items[*item].kind else {
                    unreachable!("collected from an impl");
                };
                let def = &imp.methods[*method].def;
                let outer = self.stub_tys(outer, span)?;
                let args = self.stub_tys(args, span)?;
                let mut subst = names_to_types(&imp.generics, &outer);
                let kind = TypeExprKind::Named {
                    qualifier: imp.target_mod.clone(),
                    name: imp.target.clone(),
                    args: imp.target_args.clone(),
                };
                let target = self.resolve_type(mod_id, &TypeExpr { kind, span: imp.span }, &subst)?;
                if let Some(name) = &imp.trait_name {
                    let key = self.resolve_trait_target(mod_id, imp.trait_mod.as_deref(), name, span)?;
                    self.instantiate_trait_method(&key, &target, &def.name, args, span)?;
                    return Ok(());
                }
                let key = self.resolve_target_key(mod_id, imp.target_mod.as_deref(), &imp.target, span)?;
                let target_args = self.target_type_args(&target);
                if fn_has_fn_param(def) {
                    subst.insert("Self".into(), target.clone());
                    subst.extend(names_to_types(&def.generics, &args));
                    let callables = self.stub_callables(mod_id, &def.params, &subst)?;
                    self.instantiate_inherent_method_with_overrides(
                        mod_id, &key, &target, target_args, &def.name, args, callables, span,
                    )?;
                } else {
                    self.instantiate_inherent_method(mod_id, &key, &target, target_args, &def.name, args, span)?;
                }
            }
            BodyKind::Default { trait_key, method, this, args } => {
                let this = self.stub_ty(this, span)?;
                let args = self.stub_tys(args, span)?;
                self.instantiate_trait_method(trait_key, &this, method, args, span)?;
            }
        }
        Ok(())
    }

    /// A function without a body for each `fn(...) -> ...` parameter.
    fn stub_callables(
        &mut self,
        mod_id: usize,
        params: &[Param],
        subst: &HashMap<String, Ty>,
    ) -> Result<Vec<(usize, Ty)>, SemaError> {
        let mut callables = Vec::new();
        for (i, p) in params.iter().enumerate() {
            if !matches!(p.ty.kind, TypeExprKind::Fn { .. }) {
                continue;
            }
            if let Ty::FnSig { params, ret } = self.resolve_type(mod_id, &p.ty, subst)? {
                let params = params.into_iter().map(|t| (ParamConv::Let, t)).collect();
                callables.push((i, Ty::FnItem(self.fn_sigs.len())));
                self.fn_sigs.push(FnSig { params, ret_ty: *ret });
                self.functions.push(None);
            }
        }
        Ok(callables)
    }
}

fn names_to_types(generics: &[GenericParam], args: &[Ty]) -> HashMap<String, Ty> {
    generics.iter().map(|g| g.name.clone()).zip(args.iter().cloned()).collect()
}
