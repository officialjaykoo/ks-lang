//! Checks the bodies of generic functions against the bounds of their type parameters.
//!
//! A generic body is compiled once for each set of types it is used with, and each copy may use all
//! that its types can do. That alone would let `fn f(io: Io)` call a method of `BlockingIo` that
//! `Io` lacks. So each body is also checked with *stand-ins*: empty structs, one for each type
//! parameter, that implement exactly the traits in its bounds. The results are thrown away.
//!
//! A stand-in owns something, like a `String`, unless a bound says `Copy`. Its associated types are
//! stand-ins too, with the traits that bounds like `I.Item: Show` give them, or the type that
//! `I.Item = i64` names. A `T: SimdElem` can only be one of ten types, so the body is checked with each
//! of them instead. A comptime parameter gets a value from a use, or without a use sample values: the
//! body has to be right for one of them.

use std::cell::OnceCell;
use std::collections::HashMap;

use ks_syntax::*;

use crate::comptime::ComptimeVal;
use crate::hir::*;

use super::items::{fn_has_comptime_param, fn_has_fn_param, takes_fn_and_comptime, takes_fn_without_self};
use super::modules::TargetKey;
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
}

struct StubImpl {
    trait_key: (usize, String),
    target: TargetKey,
    imp: ImplDef,
}

/// What a type parameter is replaced with.
#[derive(Clone)]
enum Arg {
    StandIn(usize, String),
    /// The value of a comptime parameter, or a type that a `Simd` can hold.
    Known(Ty),
}

/// What to check a body with for one parameter.
enum Choice {
    /// The body has to be right with each of these.
    Every(Vec<Arg>),
    /// The body has to be right with one of these.
    AnyOf(Vec<Arg>),
}

/// The most sets of sample values to try for one body.
const MAX_SAMPLES: usize = 200;

/// All sets of arguments: the body has to be right with one set of each group.
fn combine(choices: &[Choice]) -> Vec<Vec<Vec<Arg>>> {
    let mut groups = vec![vec![Vec::new()]];
    let with = |row: &Vec<Arg>, a: &Arg| {
        let mut row = row.clone();
        row.push(a.clone());
        row
    };
    for c in choices {
        groups = match c {
            Choice::Every(xs) => {
                let extend = |g: &Vec<Vec<Arg>>| xs.iter().map(|x| g.iter().map(|r| with(r, x)).collect()).collect::<Vec<_>>();
                groups.iter().flat_map(extend).collect()
            }
            Choice::AnyOf(xs) => {
                let extend = |g: &Vec<Vec<Arg>>| {
                    g.iter().flat_map(|r| xs.iter().map(|x| with(r, x))).take(MAX_SAMPLES).collect::<Vec<_>>()
                };
                groups.iter().map(extend).collect()
            }
        };
    }
    groups
}

const SIMD_ELEMS: [Ty; 10] =
    [Ty::I64, Ty::F64, Ty::U8, Ty::I8, Ty::I16, Ty::I32, Ty::U16, Ty::U32, Ty::U64, Ty::F32];

struct GenericBody {
    mod_id: usize,
    /// One of these has to be right.
    tries: Vec<BodyKind>,
    span: Span,
    /// The type parameters and their bounds, for the hint.
    bounds: Vec<String>,
    /// The associated types of an impl without type parameters. What is wrong there is not about the bounds.
    apart: Vec<Span>,
    /// The numbers of the type parameters with `SimdElem`, and the traits of their bounds.
    elems: Vec<(usize, Vec<super::bound_calls::TraitKey>)>,
}

enum BodyKind {
    Fn { name: String, args: Vec<Arg>, comptime: Vec<(String, Ty)> },
    /// Method `method` of impl `item` of the module. `comptime` has the values by parameter index.
    Method { item: usize, method: usize, outer: Vec<Arg>, args: Vec<Arg>, comptime: Vec<(usize, Ty)> },
    /// A default method of a trait, for a `Self` with only that trait.
    Default { trait_key: (usize, String), method: String, this: Arg, args: Vec<Arg> },
    /// The types in the signature of method `method` of a trait. Without `args`, a comptime parameter has a type
    /// without sample values, and only the types of those parameters are checked.
    Signature { trait_key: (usize, String), method: usize, this: Arg, args: Option<Vec<Arg>> },
    /// The fields of a type or enum that nothing uses.
    Type { name: String, args: Vec<Arg> },
}

impl BodyKind {
    /// The type for the type parameter with this number, counted from those of the impl on.
    fn known(&self, i: usize) -> Option<Ty> {
        let arg = match self {
            BodyKind::Fn { args, .. } => args.get(i),
            BodyKind::Method { outer, args, .. } => outer.iter().chain(args).nth(i),
            // Behind `Self`.
            BodyKind::Default { args, .. } => args.get(i.checked_sub(1)?),
            _ => None,
        };
        if let Arg::Known(ty) = arg? { Some(ty.clone()) } else { None }
    }
}

struct Builder<'b, 'a> {
    mono: &'b mut MonoContext<'a>,
    stubs: Stubs,
    fn_uses: Uses,
    /// Those of structs and enums.
    type_uses: [Uses; 2],
    all: bool,
}

/// Checks every generic body of `modules`, which have their numbers, and the signatures in traits; without `bodies`
/// only the signatures. Leaves the functions and types in `mono` as they were. With `all`, types in use are checked too, and
/// `failed_bodies` has those with an error at the end.
pub(super) fn check_generic_bodies<'a>(
    mono: &mut MonoContext<'a>,
    modules: &[(usize, &'a Module)],
    stubs: &'a OnceCell<Stubs>,
    bodies: bool,
    all: bool,
) -> Vec<ModuleError> {
    let (functions, failed_at) = (mono.functions.len(), mono.failed_at.len());
    // A body that fails with some stand-ins may be right.
    let hidden = (mono.failed, mono.hidden.take());
    let sizes = (mono.structs.len(), mono.enums.len(), mono.closures.len(), mono.extern_fns.len());
    let sized = mono.sized;
    let multiversion = mono.multiversion_fns.len();
    let std_fns = (mono.task_fns, mono.task_fns_found, mono.job_fns, mono.job_fns_found, mono.cell_fns, mono.cancels);
    let mut builder = Builder { mono, stubs: Stubs::default(), fn_uses: Uses::default(), type_uses: Default::default(), all };
    let mut errors = Vec::new();
    for (mod_id, module) in modules {
        builder.collect(*mod_id, module, bodies, &mut errors);
    }
    let found = builder.stubs;
    if found.bodies.is_empty() {
        (mono.failed, mono.hidden) = hidden;
        return errors;
    }
    let stubs = stubs.get_or_init(|| found);

    match declare(mono, stubs) {
        Ok(()) => {
            // Those of the functions in use are for the caller.
            let known = std::mem::take(&mut mono.errors);
            let (mut failed, mut wrong, mut in_bodies) = (Vec::new(), Vec::new(), Vec::new());
            for body in &stubs.bodies {
                let found = check_body(mono, modules, body);
                if let Some((mod_id, span)) = body_block(modules, body).filter(|_| !found.is_empty()) {
                    failed.push((mod_id, span.start));
                    if found.iter().any(|e| is_inside(e, mod_id, span)) {
                        wrong.push((mod_id, span));
                    }
                }
                in_bodies.extend(found.into_iter().map(|e| (body.mod_id, body.span, e)));
            }
            // What a use finds in a body that is wrong for any type only follows from that.
            in_bodies.retain(|(mod_id, own, e)| {
                is_inside(e, *mod_id, *own) || !wrong.iter().any(|(mod_id, span)| is_inside(e, *mod_id, *span))
            });
            errors.extend(in_bodies.into_iter().map(|(.., e)| e));
            if all {
                mono.failed_bodies.extend(failed);
            }
            mono.errors = known;
        }
        Err(e) => errors.push(e),
    }
    (mono.failed, mono.hidden) = hidden;
    mono.functions.truncate(functions);
    mono.failed_at.truncate(failed_at);
    mono.structs.truncate(sizes.0);
    mono.enums.truncate(sizes.1);
    mono.sized = sized;
    mono.closures.truncate(sizes.2);
    mono.extern_fns.truncate(sizes.3);
    mono.multiversion_fns.truncate(multiversion);
    (mono.task_fns, mono.task_fns_found, mono.job_fns, mono.job_fns_found, mono.cell_fns, mono.cancels) = std_fns;
    for ids in [&mut mono.c_abi_fns, &mut mono.noinline_fns] {
        ids.retain(|id| *id < functions);
    }
    mono.requires.retain(|id, _| *id < functions);
    mono.len_fns.retain(|id, _| *id < functions);
    mono.len_effects.retain(|id, _| *id < functions);
    mono.bit_ops.retain(|id, _| *id < functions);
    errors
}

fn in_module(mod_id: usize, e: SemaError) -> ModuleError {
    ModuleError::new(mod_id, e)
}

impl Builder<'_, '_> {
    fn collect(&mut self, mod_id: usize, module: &Module, bodies: bool, errors: &mut Vec<ModuleError>) {
        for (item, it) in module.items.iter().enumerate() {
            if let ItemKind::Trait(t) = &it.kind {
                self.collect_signatures(mod_id, t, errors);
            }
            if !bodies {
                continue;
            }
            let collected = match &it.kind {
                ItemKind::Fn(f) => self.collect_fn(mod_id, f),
                ItemKind::Impl(imp) => self.collect_impl(mod_id, item, imp, errors),
                ItemKind::Trait(t) if t.generics.is_empty() => self.collect_trait(mod_id, t),
                ItemKind::Type(t) => self.collect_type(mod_id, &t.name, &t.generics, t.span),
                ItemKind::Enum(e) => self.collect_type(mod_id, &e.name, &e.generics, e.span),
                _ => Ok(()),
            };
            errors.extend(collected.err().filter(|e| !e.is_reported()).map(|e| in_module(mod_id, e)));
        }
    }

    fn collect_fn(&mut self, mod_id: usize, f: &FnDef) -> Result<(), SemaError> {
        let is_comptime = fn_has_comptime_param(f) || f.generics.iter().any(|g| g.is_comptime);
        let used = self.used_args(mod_id, &f.name);
        // A use checks the body, unless a type parameter hides what its type can do. A function that
        // depends on nothing is checked without a use.
        let depends = is_comptime || fn_has_fn_param(f);
        if !has_type_param(&f.generics) && (!depends || used.is_some()) {
            return Ok(());
        }
        if takes_fn_and_comptime(f) {
            return Ok(());
        }
        let Some(mut choices) = self.choices(mod_id, &f.generics, used.as_deref())? else {
            return Ok(());
        };
        let params: Vec<&Param> = f.params.iter().filter(|p| p.conv == ParamConv::Comptime).collect();
        for (i, p) in params.iter().enumerate() {
            let known = used.as_ref().and_then(|u| u.get(f.generics.len() + i));
            let Some(choice) = self.values(mod_id, known, Some(&p.ty)) else {
                return Ok(());
            };
            choices.push(choice);
        }
        for group in combine(&choices) {
            let kind = |mut args: Vec<Arg>| {
                let values = args.split_off(f.generics.len());
                let known = |(p, v): (&&Param, Arg)| match v {
                    Arg::Known(v) => Some((p.name.clone(), v)),
                    Arg::StandIn(..) => None,
                };
                let comptime = params.iter().zip(values).filter_map(known).collect();
                BodyKind::Fn { name: f.name.clone(), args, comptime }
            };
            self.add_body(mod_id, group.into_iter().map(kind).collect(), f.span, &[&f.generics]);
        }
        Ok(())
    }

    fn collect_type(&mut self, mod_id: usize, name: &str, generics: &[GenericParam], span: Span) -> Result<(), SemaError> {
        // One without parameters is checked where it is declared.
        if generics.is_empty() || (!self.all && self.used_type_args(mod_id, name).is_some()) {
            return Ok(());
        }
        let Some(choices) = self.choices(mod_id, generics, None)? else {
            return Ok(());
        };
        for group in combine(&choices) {
            let kind = |args| BodyKind::Type { name: name.to_string(), args };
            self.add_body(mod_id, group.into_iter().map(kind).collect(), span, &[]);
        }
        Ok(())
    }

    fn collect_impl(&mut self, mod_id: usize, item: usize, imp: &ImplDef, errors: &mut Vec<ModuleError>) -> Result<(), SemaError> {
        let target = self.mono.resolve_target_key(mod_id, imp.target_mod.as_deref(), &imp.target, imp.span)?;
        let used = match &target {
            TargetKey::Named(m, n) => self.used_type_args(*m, n),
            _ => None,
        };
        let mut found = None;
        for method in 0..imp.methods.len() {
            // One wrong method does not hide what is wrong in the others.
            let Err(e) = self.collect_method(mod_id, item, imp, method, &target, used.as_deref()) else { continue };
            if !e.is_reported() && found.as_ref().is_none_or(|(span, message)| *span != e.span || *message != e.message) {
                found = Some((e.span, e.message.clone()));
                errors.push(in_module(mod_id, e));
            }
        }
        Ok(())
    }

    fn collect_method(
        &mut self,
        mod_id: usize,
        item: usize,
        imp: &ImplDef,
        method: usize,
        target: &TargetKey,
        used: Option<&[Ty]>,
    ) -> Result<(), SemaError> {
        let def = &imp.methods[method].def;
        // One with an `fn` parameter cannot be called at all in a trait, and is an error already without `self` or with a value.
        if fn_has_fn_param(def) && (imp.trait_name.is_some() || takes_fn_without_self(def) || fn_has_comptime_param(def)) {
            return Ok(());
        }
        let base = self.mono.mod_prefixed_name(mod_id, target.display_name());
        let used_method = self.used_args(mod_id, &format!("{base}__{}", def.name));
        let is_comptime = fn_has_comptime_param(def)
            || imp.generics.iter().chain(&def.generics).any(|g| g.is_comptime);
        let generic = has_type_param(&imp.generics) || has_type_param(&def.generics);
        let depends = is_comptime || fn_has_fn_param(def);
        if !generic && (!depends || used_method.is_some()) {
            return Ok(());
        }
        let Some(mut choices) = self.choices(mod_id, &imp.generics, used)? else {
            return Ok(());
        };
        let used_method = used_method.as_ref().and_then(|u| u.get(imp.generics.len()..));
        let Some(own) = self.choices(mod_id, &def.generics, used_method)? else {
            return Ok(());
        };
        choices.extend(own);
        let params: Vec<(usize, &Param)> =
            def.params.iter().enumerate().filter(|(_, p)| p.conv == ParamConv::Comptime).collect();
        let values = params.iter().enumerate().map(|(i, (_, p))| {
            let known = used_method.and_then(|u| u.get(def.generics.len() + i));
            self.values(mod_id, known, Some(&p.ty))
        });
        let Some(values) = values.collect::<Option<Vec<_>>>() else {
            return Ok(());
        };
        choices.extend(values);
        for group in combine(&choices) {
            let kind = |mut outer: Vec<Arg>| {
                let mut args = outer.split_off(imp.generics.len());
                let values = args.split_off(def.generics.len());
                let known = |((i, _), v): (&(usize, &Param), Arg)| match v {
                    Arg::Known(v) => Some((*i, v)),
                    Arg::StandIn(..) => None,
                };
                let comptime = params.iter().zip(values).filter_map(known).collect();
                BodyKind::Method { item, method, outer, args, comptime }
            };
            self.add_body(mod_id, group.into_iter().map(kind).collect(), def.span, &[&imp.generics, &def.generics]);
            if imp.generics.is_empty()
                && let Some(body) = self.stubs.bodies.last_mut()
            {
                body.apart = imp.assoc_types.iter().map(|(_, ty, _)| ty.span).collect();
            }
        }
        Ok(())
    }

    fn collect_signatures(&mut self, mod_id: usize, t: &TraitDef, errors: &mut Vec<ModuleError>) {
        // One with an error is not there, and its name may be one of std.
        if !self.mono.trait_defs.get(&(mod_id, t.name.clone())).is_some_and(|(_, known)| std::ptr::eq(*known, t)) {
            return;
        }
        let mut this = None;
        for (method, m) in t.methods.iter().enumerate() {
            // What is wrong with a bound is found here too.
            let choices = self.choices(mod_id, &m.generics, None);
            let arg = match &this {
                Some(arg) => Ok(Arg::clone(arg)),
                None => self.stand_in(mod_id, &self_param(t)),
            };
            let (choices, arg) = match (choices, arg) {
                (Ok(choices), Ok(arg)) => (choices, arg),
                (Err(e), _) | (_, Err(e)) => {
                    errors.push(in_module(mod_id, e));
                    continue;
                }
            };
            this = Some(arg.clone());
            let kind = |args| BodyKind::Signature { trait_key: (mod_id, t.name.clone()), method, this: arg.clone(), args };
            let groups = match choices {
                Some(choices) => combine(&choices).into_iter().map(|g| g.into_iter().map(|args| kind(Some(args))).collect()).collect(),
                None => vec![vec![kind(None)]],
            };
            for tries in groups {
                self.add_body(mod_id, tries, m.span, &[]);
            }
        }
    }

    fn collect_trait(&mut self, mod_id: usize, t: &TraitDef) -> Result<(), SemaError> {
        let this = self_param(t);
        for m in t.methods.iter().filter(|m| m.default_body.is_some()) {
            if m.params.iter().any(|p| matches!(p.ty.kind, TypeExprKind::Fn { .. })) {
                continue;
            }
            // `collect_signatures` has the errors.
            let Ok(Some(choices)) = self.choices(mod_id, &m.generics, None) else {
                continue;
            };
            let this_arg = self.stand_in(mod_id, &this)?;
            for group in combine(&choices) {
                let kind = |args| BodyKind::Default {
                    trait_key: (mod_id, t.name.clone()),
                    method: m.name.clone(),
                    this: this_arg.clone(),
                    args,
                };
                self.add_body(mod_id, group.into_iter().map(kind).collect(), m.span, &[std::slice::from_ref(&this), &m.generics]);
            }
        }
        Ok(())
    }

    fn add_body(&mut self, mod_id: usize, tries: Vec<BodyKind>, span: Span, generics: &[&[GenericParam]]) {
        let shown = |g: &GenericParam| {
            let name = shown_name(g);
            let own = match g.bounds.is_empty() {
                true => format!("`{name}` has no bounds"),
                false => format!("`{name}: {}`", g.bounds.join(" + ")),
            };
            let of_assoc = |a: &AssocBound| match a.equals {
                Some(_) => format!("`{name}.{}` is fixed", a.name),
                None => format!("`{name}.{}: {}`", a.name, a.bounds.join(" + ")),
            };
            std::iter::once(own).chain(g.assoc.iter().map(of_assoc)).collect::<Vec<_>>()
        };
        let bounds = generics.iter().copied().flatten().filter(|g| !g.is_comptime).flat_map(shown).collect();
        let mut elems = Vec::new();
        for (i, g) in generics.iter().copied().flatten().enumerate() {
            if !g.is_comptime && self.has_bound(mod_id, g, LangItem::SimdElem).unwrap_or(false) {
                let traits = g.bounds.iter().filter_map(|b| self.mono.resolve_trait_target(mod_id, None, b, g.span).ok());
                elems.push((i, traits.collect()));
            }
        }
        self.stubs.bodies.push(GenericBody { mod_id, tries, span, bounds, apart: Vec::new(), elems });
    }

    /// What to check a body with for each of `generics`, or `None` if a comptime parameter has a type
    /// without sample values.
    fn choices(&mut self, mod_id: usize, generics: &[GenericParam], used: Option<&[Ty]>) -> Result<Option<Vec<Choice>>, SemaError> {
        let mut choices = Vec::with_capacity(generics.len());
        for (i, g) in generics.iter().enumerate() {
            choices.push(if g.is_comptime {
                let Some(choice) = self.values(mod_id, used.and_then(|u| u.get(i)), g.const_ty.as_ref()) else {
                    return Ok(None);
                };
                choice
            } else if self.has_bound(mod_id, g, LangItem::SimdElem)? {
                Choice::Every(self.simd_elems(mod_id, g)?)
            } else {
                Choice::Every(vec![self.stand_in(mod_id, g)?])
            });
        }
        Ok(Some(choices))
    }

    /// The value of a comptime parameter in a use, or sample values of its type.
    fn values(&mut self, mod_id: usize, known: Option<&Ty>, ty: Option<&TypeExpr>) -> Option<Choice> {
        if let Some(value) = known {
            return Some(Choice::Every(vec![Arg::Known(value.clone())]));
        }
        let ty = match ty {
            Some(t) => self.mono.resolve_type(mod_id, t, &HashMap::new()).ok()?,
            None => Ty::Usize,
        };
        let samples = self.samples(&ty)?;
        Some(Choice::AnyOf(samples.into_iter().map(|v| Arg::Known(Ty::Comptime(Box::new(v)))).collect()))
    }

    fn samples(&self, ty: &Ty) -> Option<Vec<ComptimeVal>> {
        const NUMBERS: [u8; 9] = [4, 8, 2, 16, 1, 0, 3, 32, 64];
        // One sample of each part at a time.
        let together = |parts: Vec<Vec<ComptimeVal>>| {
            let most = parts.iter().map(Vec::len).max().unwrap_or(1);
            (0..most).map(|i| parts.iter().map(|p| p[i % p.len()].clone()).collect()).collect::<Vec<Vec<_>>>()
        };
        Some(match ty {
            Ty::Bool => vec![ComptimeVal::Bool(true), ComptimeVal::Bool(false)],
            Ty::Char => vec![ComptimeVal::Char('a' as u32), ComptimeVal::Char('0' as u32)],
            Ty::Str => vec![ComptimeVal::Str("a".into()), ComptimeVal::Str(String::new())],
            Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::I128 | Ty::Isize => {
                NUMBERS.iter().map(|n| ComptimeVal::Int { val: (*n).into(), ty: ty.clone() }).collect()
            }
            Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::U128 | Ty::Usize => {
                NUMBERS.iter().map(|n| ComptimeVal::UInt { val: (*n).into(), ty: ty.clone() }).collect()
            }
            Ty::F32 | Ty::F64 => {
                let number = |n: &u8| ComptimeVal::Float { bits: f64::from(*n).to_bits(), ty: ty.clone() };
                NUMBERS.iter().map(number).collect()
            }
            Ty::Tuple(ts) => {
                let parts = ts.iter().map(|t| self.samples(t)).collect::<Option<_>>()?;
                together(parts).into_iter().map(ComptimeVal::Tuple).collect()
            }
            Ty::Array { elem, len } => {
                self.samples(elem)?.into_iter().map(|v| ComptimeVal::Array(vec![v; *len])).collect()
            }
            _ => return None,
        })
    }

    fn has_bound(&self, mod_id: usize, g: &GenericParam, item: LangItem) -> Result<bool, SemaError> {
        for b in &g.bounds {
            let key = self.mono.resolve_trait_target(mod_id, None, b, g.span)?;
            if self.mono.trait_lang(&key) == Some(item) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// The types that a `Simd` can hold and that have all bounds of `g`.
    fn simd_elems(&self, mod_id: usize, g: &GenericParam) -> Result<Vec<Arg>, SemaError> {
        let keys = g.bounds.iter().map(|b| self.mono.resolve_trait_target(mod_id, None, b, g.span)).collect::<Result<Vec<_>, _>>()?;
        let fits = |t: &Ty| keys.iter().all(|k| self.mono.implements_trait(k, t));
        Ok(SIMD_ELEMS.into_iter().filter(fits).map(Arg::Known).collect())
    }

    /// The arguments of the first use of a function, for its comptime parameters.
    fn used_args(&mut self, mod_id: usize, name: &str) -> Option<Vec<Ty>> {
        self.fn_uses.first(&self.mono.fn_insts, mod_id, name)
    }

    fn used_type_args(&mut self, mod_id: usize, name: &str) -> Option<Vec<Ty>> {
        let [structs, enums] = &mut self.type_uses;
        structs.first(&self.mono.struct_insts, mod_id, name).or_else(|| enums.first(&self.mono.enum_insts, mod_id, name))
    }

    fn stand_in(&mut self, mod_id: usize, g: &GenericParam) -> Result<Arg, SemaError> {
        let shown = shown_name(g).to_string();
        let name = self.add_type(mod_id, &shown, g.span);
        let mut known = Vec::new();
        for bound in &g.bounds {
            let trait_key = self.mono.resolve_trait_target(mod_id, None, bound, g.span)?;
            known.extend(self.mono.trait_defs[&trait_key].1.assoc_types.iter().cloned());
            self.add_impl(trait_key, TargetKey::Named(mod_id, name.clone()), &shown, g.span, (mod_id, &g.assoc))?;
        }
        if let Some(a) = g.assoc.iter().find(|a| !known.contains(&a.name)) {
            let mut e = super::err(format!("no bound of `{shown}` has an associated type `{}`", a.name), a.span);
            e.code = "E0015";
            return Err(e);
        }
        Ok(Arg::StandIn(mod_id, name))
    }

    fn add_type(&mut self, owner: usize, shown: &str, span: Span) -> String {
        // No source text can spell this name. Messages leave the number out.
        let name = format!("{shown}{NUMBER}{}", self.stubs.types.len());
        let def = TypeDef { name: name.clone(), generics: Vec::new(), fields: Vec::new(), span };
        self.stubs.types.push(StubType { owner, def });
        name
    }

    /// An impl whose methods never return. It belongs to the module of the trait, where the types
    /// in the signatures have their meaning.
    fn add_impl(
        &mut self,
        trait_key: (usize, String),
        target: TargetKey,
        shown: &str,
        span: Span,
        (mod_id, assoc): (usize, &[AssocBound]),
    ) -> Result<(), SemaError> {
        let (_, t) = self.mono.trait_defs[&trait_key];
        let mut assoc_types = Vec::new();
        for a in &t.assoc_types {
            let shown = format!("{shown}.{a}");
            let name = self.add_type(trait_key.0, &shown, span);
            for of in assoc.iter().filter(|of| of.name == *a) {
                for bound in &of.bounds {
                    let key = self.mono.resolve_trait_target(mod_id, None, bound, of.span)?;
                    if self.mono.trait_lang(&key) == Some(LangItem::SimdElem) {
                        let mut e = super::err(format!("`SimdElem` needs a type parameter, not `{shown}`"), of.span);
                        e.code = "E0015";
                        e.hint = Some(format!("write `[T: SimdElem, ..., {shown} = T]`"));
                        return Err(e);
                    }
                    self.add_impl(key, TargetKey::Named(trait_key.0, name.clone()), &shown, of.span, (mod_id, &[]))?;
                }
            }
            let kind = TypeExprKind::Named { qualifier: None, name, args: Vec::new() };
            assoc_types.push((a.clone(), TypeExpr { kind, span }, span));
        }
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
        Ok(())
    }
}

/// `Self` in a trait.
fn self_param(t: &TraitDef) -> GenericParam {
    GenericParam {
        is_comptime: false,
        name: "Self".into(),
        const_ty: None,
        bounds: vec![t.name.clone()],
        assoc: Vec::new(),
        span: t.span,
    }
}

fn has_type_param(generics: &[GenericParam]) -> bool {
    generics.iter().any(|g| !g.is_comptime)
}

/// `Io` for the type parameter behind `io: Io`.
pub(super) fn shown_name(g: &GenericParam) -> &str {
    g.name.split('(').next().unwrap_or(&g.name)
}

type Instances = HashMap<(usize, String, Vec<Ty>), usize>;

/// The first instance of each item by module and name, with its number.
#[derive(Default)]
struct Uses {
    first: HashMap<usize, HashMap<String, (usize, Vec<Ty>)>>,
    /// How many instances there were.
    seen: usize,
}

impl Uses {
    fn first(&mut self, insts: &Instances, mod_id: usize, name: &str) -> Option<Vec<Ty>> {
        // Instances are only ever added.
        if self.seen != insts.len() {
            self.seen = insts.len();
            for ((m, name, args), &id) in insts {
                let of_module = self.first.entry(*m).or_default();
                match of_module.get_mut(name) {
                    Some(first) if first.0 <= id => {}
                    Some(first) => *first = (id, args.clone()),
                    None => {
                        of_module.insert(name.clone(), (id, args.clone()));
                    }
                }
            }
        }
        self.first.get(&mod_id)?.get(name).map(|(_, args)| args.clone())
    }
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
        mono.impls.add_of_trait(i.trait_key.clone(), i.target.clone(), (i.trait_key.0, &i.imp));
    }
    Ok(())
}

/// The errors in `body`. None if it has one from a use already.
fn check_body<'a>(mono: &mut MonoContext<'a>, modules: &[(usize, &'a Module)], body: &GenericBody) -> Vec<ModuleError> {
    let mut first = None;
    for kind in &body.tries {
        let errors = try_body(mono, modules, body, kind);
        mono.worklist.clear();
        if errors.is_empty() {
            return errors;
        }
        first.get_or_insert(errors);
    }
    first.into_iter().flatten().map(|e| for_any_type(e, body)).collect()
}

fn is_inside(e: &ModuleError, mod_id: usize, span: Span) -> bool {
    e.mod_idx == mod_id.checked_sub(1) && span.start <= e.span.start && e.span.end <= span.end
}

/// The module and the block of the body. `failed_bodies` names it by the start.
fn body_block(modules: &[(usize, &Module)], body: &GenericBody) -> Option<(usize, Span)> {
    let BodyKind::Method { item, method, .. } = body.tries.first()? else {
        let module = modules.iter().find(|(id, _)| *id == body.mod_id)?.1;
        let of_item = |item: &Item| match &item.kind {
            ItemKind::Fn(f) => (f.span == body.span).then_some(f.body.span),
            ItemKind::Trait(t) => t.methods.iter().find(|m| m.span == body.span)?.default_body.as_ref().map(|b| b.span),
            _ => None,
        };
        return module.items.iter().find_map(of_item).map(|span| (body.mod_id, span));
    };
    let ItemKind::Impl(imp) = &modules.iter().find(|(id, _)| *id == body.mod_id)?.1.items[*item].kind else { return None };
    Some((body.mod_id, imp.methods[*method].def.body.span))
}

fn for_any_type(mut e: ModuleError, body: &GenericBody) -> ModuleError {
    e.message = without_numbers(&e.message);
    e.hint = e.hint.map(|hint| without_numbers(&hint));
    if e.mod_idx.is_none() {
        // The place in std says nothing to a user.
        e.mod_idx = body.mod_id.checked_sub(1);
        e.span = body.span;
        e.fixes.clear();
        e.message = format!("a std function used here needs more than the bounds promise: {}", e.message);
    }
    // These do not depend on the types.
    let is_silent = ("E0049"..="E0056").contains(&e.code) || e.code == "E0064";
    // `io: Io` makes a function generic too, but few errors in one are about that.
    let is_generic = body.bounds.iter().any(|b| !b.trim_end_matches('`').ends_with(": Io"));
    let is_ambiguous = e.message.starts_with("ambiguous ");
    let is_apart = e.mod_idx == body.mod_id.checked_sub(1) && body.apart.iter().any(|s| s.start <= e.span.start && e.span.end <= s.end);
    if is_generic && !is_silent && !is_ambiguous && !is_apart {
        let bounds = body.bounds.join(", ");
        let advice = match (e.code, e.hint) {
            ("E0011", _) => "; write `T: Copy` if only values that own nothing are meant, or take a `move` parameter".to_string(),
            (code, Some(hint)) if hint.contains("SimdElem") || matches!(code, "E0009" | "E0042" | "E0043" | "E0044" | "E0045") => format!("; {hint}"),
            ("E0004", Some(hint)) => format!("; {hint}"),
            _ => String::new(),
        };
        e.hint = Some(format!(
            "a generic function may use only what its bounds promise, whatever types it is used with; here {bounds}{advice}"
        ));
    }
    e
}

/// The errors with these stand-ins: all in the body itself, or the first one elsewhere.
fn try_body<'a>(mono: &mut MonoContext<'a>, modules: &[(usize, &'a Module)], body: &GenericBody, kind: &BodyKind) -> Vec<ModuleError> {
    mono.errors.clear();
    if let Err(e) = mono.queue_body(modules, body, kind) {
        mono.record(body.mod_id, e);
    }
    if matches!(kind, BodyKind::Type { .. }) {
        // `Mutex[T]` in a field needs a `T` that is `Sendable`, which each use of the type is checked for.
        mono.errors.retain(|e| e.code != "E0033" || e.message.contains("can promise"));
    }
    let Some(span) = mono.worklist.back().map(|t| t.body.block().span) else {
        mono.errors.retain(|e| !depends_on_values(e));
        mono.errors.truncate(1);
        return std::mem::take(&mut mono.errors);
    };
    let failed = (body.mod_id, span.start);
    let has_failed = mono.failed_bodies.contains(&failed);
    if has_failed && !mono.bound_calls.is_open((body.mod_id, span)) {
        return Vec::new();
    }
    // A function that this one calls is checked with it. Its errors are for its own turn.
    let known = mono.failed_bodies.clone();
    mono.bound_calls.body = Some((body.mod_id, span));
    mono.bound_calls.elems = body.elems.iter().filter_map(|(i, traits)| Some((kind.known(*i)?, traits.clone()))).collect();
    let _ = super::comptime_eval::drain_worklist(mono);
    mono.bound_calls.body = None;
    mono.bound_calls.elems.clear();
    if has_failed {
        mono.errors.clear();
        return Vec::new();
    }
    // The next try, and a later body, start without what this one found.
    mono.failed_bodies = known;
    let mut errors = std::mem::take(&mut mono.errors);
    errors.retain(|e| !depends_on_values(e));
    let is_own = |e: &ModuleError| is_inside(e, body.mod_id, span);
    if errors.iter().any(is_own) {
        errors.retain(is_own);
    } else {
        errors.truncate(1);
    }
    errors
}

/// `T` for each `T#12` in `message`. Any other `#` stays, as in `{x:#x}`.
fn without_numbers(message: &str) -> String {
    let mut parts = message.split(NUMBER);
    let first = parts.next().unwrap_or_default().to_string();
    parts.fold(first, |text, part| match part.trim_start_matches(|c: char| c.is_ascii_digit()) {
        rest if rest.len() == part.len() => text + &NUMBER.to_string() + part,
        rest => text + rest,
    })
}

/// True for errors while running comptime code: a stand-in has no values to run it with. A type in place of
/// a value is wrong with all of them.
fn depends_on_values(e: &ModuleError) -> bool {
    matches!(e.code, "E0029" | "E0030") && !e.message.starts_with("comptime generic parameter ")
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

    /// Gives the stand-ins in `generics` the associated types that bounds like `I.Item = i64` name.
    fn fix_assoc(&mut self, mod_id: usize, generics: &[GenericParam], subst: &HashMap<String, Ty>) -> Result<(), SemaError> {
        for g in generics {
            for a in &g.assoc {
                if let Some(ty) = &a.equals
                    && let Some(owner) = subst.get(&g.name).filter(|t| self.is_stand_in(t)).cloned()
                {
                    let ty = self.resolve_type(mod_id, ty, subst)?;
                    self.stand_in_assoc.insert((owner, a.name.clone()), ty);
                }
            }
        }
        Ok(())
    }

    /// Puts `body` on the worklist, with stand-ins for its type parameters.
    fn queue_body(&mut self, modules: &[(usize, &'a Module)], body: &GenericBody, kind: &BodyKind) -> Result<(), SemaError> {
        let (mod_id, span) = (body.mod_id, body.span);
        match kind {
            BodyKind::Type { name, args } => {
                let args = self.stub_tys(args, span)?;
                if let Some(&(_, def)) = self.type_defs.get(&(mod_id, name.clone())) {
                    self.fix_assoc(mod_id, &def.generics, &names_to_types(&def.generics, &args))?;
                    self.instantiate_struct(mod_id, name, args, span)?;
                } else {
                    let (_, def) = self.enum_defs[&(mod_id, name.clone())];
                    self.fix_assoc(mod_id, &def.generics, &names_to_types(&def.generics, &args))?;
                    self.instantiate_enum(mod_id, name, args, span)?;
                }
            }
            BodyKind::Fn { name, args, comptime } => {
                let args = self.stub_tys(args, span)?;
                let (_, _, def) = self.fn_defs[&(mod_id, name.clone())];
                self.fix_assoc(mod_id, &def.generics, &names_to_types(&def.generics, &args))?;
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
            BodyKind::Method { item, method, outer, args, comptime } => {
                let module: &'a Module = modules.iter().find(|(id, _)| *id == mod_id).expect("the module of the body").1;
                let ItemKind::Impl(imp) = &module.items[*item].kind else {
                    unreachable!("collected from an impl");
                };
                let def = &imp.methods[*method].def;
                let outer = self.stub_tys(outer, span)?;
                let args = self.stub_tys(args, span)?;
                let mut subst = names_to_types(&imp.generics, &outer);
                self.fix_assoc(mod_id, &imp.generics, &subst)?;
                let mut all = subst.clone();
                all.extend(names_to_types(&def.generics, &args));
                self.fix_assoc(mod_id, &def.generics, &all)?;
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
                if !comptime.is_empty() {
                    self.instantiate_inherent_method_with_overrides(
                        mod_id, &key, &target, target_args, &def.name, args, comptime.clone(), span,
                    )?;
                } else if fn_has_fn_param(def) {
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
                let (_, def) = self.trait_defs[trait_key];
                if let Some(m) = def.methods.iter().find(|m| m.name == *method) {
                    let mut subst = names_to_types(&m.generics, &args);
                    subst.insert("Self".into(), this.clone());
                    self.fix_assoc(mod_id, &m.generics, &subst)?;
                }
                self.instantiate_trait_method(trait_key, &this, method, args, span)?;
            }
            BodyKind::Signature { trait_key, method, this, args } => {
                let (_, def) = self.trait_defs[trait_key];
                let m = &def.methods[*method];
                let this = self.stub_ty(this, span)?;
                for ty in m.generics.iter().filter_map(|g| g.const_ty.as_ref()) {
                    self.resolve_type(mod_id, ty, &HashMap::new())?;
                }
                let Some(args) = args else { return Ok(()) };
                let args = self.stub_tys(args, span)?;
                let mut subst = names_to_types(&m.generics, &args);
                subst.insert("Self".into(), this.clone());
                for a in &def.assoc_types {
                    let ty = self.resolve_assoc_type(mod_id, &this, a, span)?;
                    subst.insert(a.clone(), ty);
                }
                self.fix_assoc(mod_id, &m.generics, &subst)?;
                for p in &m.params {
                    self.resolve_type(mod_id, &p.ty, &subst)?;
                }
                if let Some(ty) = &m.ret_ty {
                    self.resolve_ret_type(mod_id, ty, &subst)?;
                }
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

#[cfg(test)]
mod tests {
    #[test]
    fn stand_ins_lose_their_numbers_and_nothing_else_does() {
        assert_eq!(super::without_numbers("`T#0` has no methods, nor `Map[K#1, V#12]`"), "`T` has no methods, nor `Map[K, V]`");
        assert_eq!(super::without_numbers("write `{x:#x}`"), "write `{x:#x}`");
    }
}
