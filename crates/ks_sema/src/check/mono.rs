use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};

use ks_syntax::{
    BinOp, FnMarks,
    Block, EnumDef, ExternFnDef, FnDef, ImplDef, Param, Span, TraitDef, TraitMethod, TypeArg,
    TypeDef, TypeExpr, TypeExprKind,
};

use crate::derive::SAME_FIELDS;
use crate::hir::*;

use super::items::takes_fn_without_self;
use super::recover::reported;
use super::ModuleError;
use crate::std_index::{self, Kind};
use super::tables::{Defs, Impls};
use super::modules::{is_visible, ModScope, ResolvedTypeTarget, TargetKey, PRELUDE_MOD};
use super::places::place_ret_ty;
use super::{err, FnSig, SemaError};

/// The marker traits after a function type in a list of type arguments.
pub(super) fn fn_marks(arg: &TypeArg) -> FnMarks {
    match arg {
        TypeArg::Type(TypeExpr { kind: TypeExprKind::Fn { marks, .. }, .. }) => *marks,
        _ => FnMarks::default(),
    }
}

pub(super) enum MonoBody<'a> {
    Fn(&'a FnDef),
    TraitDefault(&'a TraitMethod),
}

impl<'a> MonoBody<'a> {
    pub(super) fn name(&self) -> &str {
        match self {
            MonoBody::Fn(f) => &f.name,
            MonoBody::TraitDefault(m) => &m.name,
        }
    }

    pub(super) fn params(&self) -> &[Param] {
        match self {
            MonoBody::Fn(f) => &f.params,
            MonoBody::TraitDefault(m) => &m.params,
        }
    }

    pub(super) fn block(&self) -> &'a Block {
        match self {
            MonoBody::Fn(f) => &f.body,
            MonoBody::TraitDefault(m) => m.default_body.as_ref().unwrap(),
        }
    }

    pub(super) fn is_unsafe(&self) -> bool {
        match self {
            MonoBody::Fn(f) => f.is_unsafe,
            MonoBody::TraitDefault(_) => false,
        }
    }

    pub(super) fn is_relaxed(&self) -> bool {
        match self {
            MonoBody::Fn(f) => f.is_relaxed,
            MonoBody::TraitDefault(_) => false,
        }
    }

    pub(super) fn is_cold(&self) -> bool {
        match self {
            MonoBody::Fn(f) => f.is_cold,
            MonoBody::TraitDefault(_) => false,
        }
    }

    pub(super) fn span(&self) -> Span {
        match self {
            MonoBody::Fn(f) => f.span,
            MonoBody::TraitDefault(m) => m.span,
        }
    }
}

pub(super) struct MonoTask<'a> {
    pub(super) fn_id: usize,
    pub(super) mod_id: usize,
    pub(super) mangled_name: String,
    pub(super) is_test: bool,
    pub(super) export_name: Option<String>,
    pub(super) body: MonoBody<'a>,
    pub(super) subst: HashMap<String, Ty>,
}

/// See `MonoContext::program_method`.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ProgramMethod {
    Inherent,
    OfTrait,
}

pub(super) struct ReferenceSpec<'a> {
    pub(super) mod_id: usize,
    pub(super) fast_name: String,
    pub(super) ref_name: String,
    pub(super) tol: Option<f64>,
    pub(super) attr_span: Span,
    pub(super) cases: Vec<(&'a [ks_syntax::Expr], Span)>,
}

/// Demand-driven monomorphization collector (inspired by `rustc_monomorphize::collector`).
pub(super) struct MonoContext<'a> {
    pub(super) mod_scopes: Vec<ModScope>,

    /// Every error so far, in the order they were found.
    pub(super) errors: Vec<ModuleError>,
    /// The check returns its first error and records none: it may run again in another way.
    pub(super) first_error_only: bool,
    /// The check of the arms of a `match` runs only for the errors besides moves out of parts of its value. The names are those from
    /// around it: they are no such part.
    pub(super) hide_borrowed_moves: Option<HashSet<String>>,
    /// That check met such a move.
    pub(super) hid_borrowed_move: bool,
    /// The names of items whose declaration is wrong. What mentions one is not reported.
    pub(super) broken_names: HashSet<String>,
    pub(super) broken_structs: HashSet<usize>,
    pub(super) broken_enums: HashSet<usize>,
    /// The bodies with errors, by module and start.
    pub(super) failed_bodies: HashSet<(usize, usize)>,
    /// The methods, by module and start, whose signature is not the one of the trait. Nothing checks their
    /// bodies, and a call of one fails without an error of its own.
    pub(super) wrong_methods: HashSet<(usize, usize)>,
    /// The bodies whose check failed, with their module.
    pub(super) failed_at: Vec<(Option<usize>, Span)>,
    /// See `Origins::accesses`.
    pub(super) access_texts: Option<HashMap<usize, String>>,
    /// A function that needs itself without an end was left out.
    pub(super) is_endless: bool,
    /// Some check failed. There must be an error then, if need be `hidden`.
    pub(super) failed: bool,
    /// The first error that was left out because it follows from another.
    pub(super) hidden: Option<ModuleError>,

    pub(super) type_defs: Defs<'a, (bool, &'a TypeDef)>,
    pub(super) type_is_repr_c: HashSet<(usize, String)>,
    pub(super) type_is_soa: HashSet<(usize, String)>,
    pub(super) type_align: HashMap<(usize, String), u32>,
    pub(super) enum_defs: Defs<'a, (bool, &'a EnumDef)>,
    pub(super) trait_defs: Defs<'a, (bool, &'a TraitDef)>,
    pub(super) fn_defs: Defs<'a, (bool, bool, &'a FnDef)>,
    pub(super) fn_export_names: HashMap<(usize, String), String>,
    pub(super) fn_multiversion: HashMap<(usize, String), Vec<MvTarget>>,
    pub(super) extern_fn_defs: Defs<'a, (bool, &'a ExternFnDef)>,
    pub(super) extern_fns: Vec<HirExternFn>,
    pub(super) extern_fn_insts: HashMap<(usize, String), usize>,
    pub(super) extern_symbol_sigs: HashMap<String, (Vec<Ty>, Ty)>,
    pub(super) link_libs: Vec<String>,
    pub(super) c_abi_fns: HashSet<usize>,
    /// Module-level `comptime let` constants: `(mod_id, name) -> (is_pub, ty, val)`.
    pub(super) comptime_consts: HashMap<(usize, String), (bool, Ty, crate::comptime::ComptimeVal)>,
    /// Names of module-level `comptime let` declarations registered in Pass 1 (for visibility checks).
    pub(super) comptime_const_vis: HashMap<(usize, String), bool>,
    pub(super) impls: Impls<'a>,
    /// Per-module unqualified user enum variant name -> owning enum name (for suggestion diagnostics).
    pub(super) user_variant_owner: HashMap<(usize, String), String>,

    pub(super) structs: Vec<HirStruct>,
    pub(super) struct_insts: HashMap<(usize, String, Vec<Ty>), usize>,
    pub(super) struct_origin: Vec<(usize, String, Vec<Ty>)>,

    pub(super) enums: Vec<HirEnum>,
    pub(super) enum_insts: HashMap<(usize, String, Vec<Ty>), usize>,
    pub(super) enum_origin: Vec<(usize, String, Vec<Ty>)>,

    pub(super) fn_sigs: Vec<FnSig>,
    pub(super) fn_insts: HashMap<(usize, String, Vec<Ty>), usize>,
    /// For `Origins`.
    pub(super) trait_methods: HashMap<usize, OfTrait>,
    pub(super) functions: Vec<Option<HirFn>>,
    pub(super) fn_is_prelude: Vec<bool>,
    /// Instances of std `clear` methods.
    pub(super) std_clear_fns: HashSet<usize>,
    /// Methods declared `unsafe fn`.
    pub(super) unsafe_methods: HashSet<usize>,
    /// Instances of std methods that only read the length of their receiver.
    pub(super) std_len_fns: HashSet<usize>,
    /// See `HirModule::len_fns`.
    pub(super) len_fns: HashMap<usize, LenFn>,
    pub(super) len_effects: HashMap<usize, LenEffect>,
    pub(super) bit_ops: HashMap<usize, BinOp>,
    /// See `HirModule::requires`.
    pub(super) requires: HashMap<usize, Vec<HirRequires>>,
    pub(super) noinline_fns: HashSet<usize>,
    /// See `HirModule::region_fns`.
    pub(super) region_fns: Option<(usize, usize)>,
    /// See `HirModule::task_fns`.
    pub(super) task_fns: Option<TaskFns>,
    pub(super) task_fns_found: bool,
    /// See `HirModule::job_fns`.
    pub(super) job_fns: Option<JobFns>,
    pub(super) job_fns_found: bool,
    /// See `HirModule::cell_fns`.
    pub(super) cell_fns: Option<CellFns>,
    /// See `HirModule::memory_fns`.
    pub(super) memory_fns: Option<MemoryFns>,
    /// See `HirModule::cancels`.
    pub(super) cancels: bool,
    /// See `HirModule::checked`.
    pub(super) checked: HashSet<(Option<usize>, Span)>,
    /// The arguments with `checked` in front: the callee, which parameter, the module, the mark.
    pub(super) marked_args: Vec<(usize, usize, usize, Span)>,
    /// How many types are being declared, whose fields may still be missing.
    pub(super) open_types: usize,
    /// The types that `check_sizes` has seen.
    pub(super) sized: super::sizes::SizedTypes,
    /// The fields of structs, by module, name and number, of which it was said that they only lend.
    pub(super) said_lent: HashSet<(usize, String, usize)>,
    /// Marker traits to check again when no type is open: trait, type, use, position.
    pub(super) marker_checks: RefCell<Vec<(LangItem, Ty, String, Span)>>,
    pub(super) closures: Vec<HirClosure>,
    /// One of them has `holds_str`.
    pub(super) closures_hold_str: bool,
    /// For each closure, the name and root of the value behind each environment field.
    pub(super) closure_captures: Vec<Vec<(String, super::moves::CaptureRoot)>>,
    /// For each closure, how many `region` blocks are around each of its locals.
    pub(super) closure_regions: Vec<Vec<usize>>,
    /// For each closure, what its names end with.
    pub(super) closure_labels: Vec<String>,
    /// What stands for the functions that are values in the names of instances.
    pub(super) fn_item_labels: HashMap<usize, String>,
    /// How many labels start with each name. See `label`.
    pub(super) labels: HashMap<String, usize>,
    /// The name of the function that is checked.
    pub(super) current_fn: String,
    /// The number of it, and what asked for each function. See `check_instances_end`.
    pub(super) current_id: Option<usize>,
    pub(super) askers: Vec<super::sizes::Asker>,
    pub(super) worklist: VecDeque<MonoTask<'a>>,
    pub(super) reference_specs: Vec<ReferenceSpec<'a>>,
    pub(super) multiversion_fns: Vec<HirMultiversion>,
    /// Structs that stand for type parameters while generic bodies are checked.
    pub(super) stand_ins: HashSet<usize>,
    /// The associated types of stand-ins that a bound like `I.Item = i64` fixes.
    pub(super) stand_in_assoc: HashMap<(Ty, String), Ty>,
    /// The associated types that are being looked up now.
    pub(super) open_assoc: Vec<(Ty, String)>,
    pub(super) bound_calls: super::bound_calls::BoundCalls,
    /// What the types of the program say about copies.
    pub(super) declared_copies: HashMap<(usize, String), super::copies::Declared>,
    /// The type and the place of the last error about a type that is not `Copy` or `Copyable`. Only `record`
    /// knows the module of the place.
    pub(super) lacks_copy: std::cell::RefCell<Option<(Span, Ty)>>,
    /// Where the type arguments of the innermost open call that has some start, until something reads them.
    pub(super) unread_type_args: Option<Span>,
}

/// `i64[Str]`, as a type or in front of a `.`.
pub(super) fn built_in_with_args(name: &str, span: Span) -> SemaError {
    err(format!("built-in type `{name}` does not take type arguments"), span)
}

impl<'a> MonoContext<'a> {
    /// The std item called `name` in module `mod_id`, if the compiler knows it.
    pub(super) fn lang_of(&self, mod_id: usize, name: &str) -> Option<LangItem> {
        if mod_id != PRELUDE_MOD {
            return None;
        }
        std_index::lang_named(name)
    }

    /// True for the `drop` of a user's `impl Drop`.
    pub(super) fn is_drop_body(&self, body: &MonoBody<'_>) -> bool {
        let MonoBody::Fn(f) = body else {
            return false;
        };
        f.name == "drop"
            && self.impls.own_of_traits().any(|(t, (module, imp))| {
                module != PRELUDE_MOD
                    && imp.methods.iter().any(|m| std::ptr::eq(&m.def, *f))
                    && self.trait_lang(t) == Some(LangItem::Drop)
            })
    }

    pub(super) fn trait_lang(&self, key: &(usize, String)) -> Option<LangItem> {
        self.lang_of(key.0, &key.1)
    }

    /// The module and name of `item`.
    pub(super) fn lang_key(&self, item: LangItem) -> (usize, String) {
        (PRELUDE_MOD, std_index::lang_item(item).0.to_string())
    }

    pub(super) fn lang_target(&self, item: LangItem) -> TargetKey {
        let (m, n) = self.lang_key(item);
        TargetKey::Named(m, n)
    }

    pub(super) fn lang_struct(
        &mut self,
        item: LangItem,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let (m, n) = self.lang_key(item);
        self.instantiate_struct(m, &n, type_args, span)
    }

    pub(super) fn lang_enum(
        &mut self,
        item: LangItem,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let (m, n) = self.lang_key(item);
        self.instantiate_enum(m, &n, type_args, span)
    }

    /// Records instance `fn_id` of the function `name` if std marks it `@noinline`.
    pub(super) fn note_noinline(&mut self, mod_id: usize, name: &str, fn_id: usize) {
        if mod_id == PRELUDE_MOD && std_index::find(Kind::Fn, name).is_some_and(|d| d.is_noinline) {
            self.noinline_fns.insert(fn_id);
        }
    }

    /// If the variants of an enum have at most four fields, all of them numbers and the like. To compare
    /// more is so much code that `eq` would no longer be inlined with it, not even for a variant without.
    fn has_few_fields(&self, ty: &Ty) -> bool {
        let Ty::Enum(id) = ty else { return false };
        let mut fields = self.enums[*id].variants.iter().flat_map(|v| &v.fields);
        fields.clone().count() <= 4 && fields.all(|(_, ty)| ty.is_numeric() || matches!(ty, Ty::Bool | Ty::Char))
    }

    pub(super) fn fn_in_prelude(&self, fn_id: usize) -> bool {
        self.fn_is_prelude.get(fn_id) == Some(&true)
    }

    /// Has the body of a function checked later.
    pub(super) fn queue(&mut self, task: MonoTask<'a>) {
        if task.fn_id >= self.fn_is_prelude.len() {
            self.fn_is_prelude.resize(task.fn_id + 1, false);
        }
        self.fn_is_prelude[task.fn_id] = task.mod_id == PRELUDE_MOD;
        if let Err(e) = self.check_instances_end(&task) {
            self.record(task.mod_id, e);
            self.is_endless = true;
            return;
        }
        self.worklist.push_back(task);
    }

    pub(super) fn new() -> Self {
        Self {
            mod_scopes: Vec::new(),
            errors: Vec::new(),
            first_error_only: false,
            hide_borrowed_moves: None,
            hid_borrowed_move: false,
            broken_names: HashSet::new(),
            broken_structs: HashSet::new(),
            broken_enums: HashSet::new(),
            said_lent: HashSet::new(),
            failed_bodies: HashSet::new(),
            wrong_methods: HashSet::new(),
            failed_at: Vec::new(),
            access_texts: None,
            is_endless: false,
            failed: false,
            hidden: None,
            type_defs: Defs::new(Kind::Type, std_index::type_def),
            type_is_repr_c: HashSet::new(),
            type_is_soa: HashSet::new(),
            type_align: HashMap::new(),
            enum_defs: Defs::new(Kind::Enum, std_index::enum_def),
            trait_defs: Defs::new(Kind::Trait, std_index::trait_def),
            fn_defs: Defs::new(Kind::Fn, std_index::fn_def),
            fn_export_names: HashMap::new(),
            fn_multiversion: HashMap::new(),
            extern_fn_defs: Defs::new(Kind::ExternFn, std_index::extern_fn_def),
            extern_fns: Vec::new(),
            extern_fn_insts: HashMap::new(),
            extern_symbol_sigs: HashMap::new(),
            link_libs: Vec::new(),
            c_abi_fns: HashSet::new(),
            comptime_consts: HashMap::new(),
            comptime_const_vis: HashMap::new(),
            impls: Impls::default(),
            user_variant_owner: HashMap::new(),
            structs: Vec::new(),
            struct_insts: HashMap::new(),
            struct_origin: Vec::new(),
            enums: Vec::new(),
            enum_insts: HashMap::new(),
            enum_origin: Vec::new(),
            fn_sigs: Vec::new(),
            fn_insts: HashMap::new(),
            trait_methods: HashMap::new(),
            functions: Vec::new(),
            fn_is_prelude: Vec::new(),
            std_clear_fns: HashSet::new(),
            unsafe_methods: HashSet::new(),
            std_len_fns: HashSet::new(),
            len_fns: HashMap::new(),
            len_effects: HashMap::new(),
            bit_ops: HashMap::new(),
            requires: HashMap::new(),
            noinline_fns: HashSet::new(),
            region_fns: None,
            task_fns: None,
            cancels: false,
            task_fns_found: false,
            job_fns: None,
            job_fns_found: false,
            cell_fns: None,
            memory_fns: None,
            checked: HashSet::new(),
            marked_args: Vec::new(),
            open_types: 0,
            sized: Default::default(),
            marker_checks: RefCell::new(Vec::new()),
            closures: Vec::new(),
            closures_hold_str: false,
            closure_captures: Vec::new(),
            closure_regions: Vec::new(),
            closure_labels: Vec::new(),
            fn_item_labels: HashMap::new(),
            labels: HashMap::new(),
            current_fn: "comptime".into(),
            current_id: None,
            askers: Vec::new(),
            worklist: VecDeque::new(),
            reference_specs: Vec::new(),
            multiversion_fns: Vec::new(),
            stand_ins: HashSet::new(),
            stand_in_assoc: HashMap::new(),
            open_assoc: Vec::new(),
            bound_calls: Default::default(),
            declared_copies: HashMap::new(),
            lacks_copy: Default::default(),
            unread_type_args: None,
        }
    }

    pub(super) fn mangle_ty(&self, ty: &Ty) -> String {
        if let Some(p) = ty.primitive_name() {
            return p.into();
        }
        match ty {
            Ty::Unit => "unit".into(),
            Ty::Never => "never".into(),
            Ty::Struct(id) => self.structs[*id].name.clone(),
            Ty::Enum(id) => self.enums[*id].name.clone(),
            Ty::Tuple(elems) => {
                let parts: Vec<String> = elems.iter().map(|e| self.mangle_ty(e)).collect();
                format!("tup_{}", parts.join("_"))
            }
            Ty::Array { elem, len } => format!("arr_{}_{}", self.mangle_ty(elem), len),
            Ty::Simd { elem, len } => format!("simd_{}_{}", self.mangle_ty(elem), len),
            Ty::Mask { elem, len } => format!("mask_{}_{}", self.mangle_ty(elem), len),
            Ty::Slice(elem) => format!("slice_{}", self.mangle_ty(elem)),
            Ty::SliceMut(elem) => format!("slicemut_{}", self.mangle_ty(elem)),
            Ty::Ptr(inner) => format!("ptr_{}", self.mangle_ty(inner)),
            Ty::CFn { params, ret } => {
                let ps: Vec<String> = params.iter().map(|p| self.mangle_ty(p)).collect();
                format!("cfn_{}_r_{}", ps.join("_"), self.mangle_ty(ret))
            }
            Ty::CapturePtr { ty, .. } => format!("cptr_{}", self.mangle_ty(ty)),
            Ty::Closure(id) => format!("cls_{}", self.closure_labels[*id]),
            Ty::FnItem(id) => match self.fn_item_labels.get(id) {
                Some(label) => format!("fni_{label}"),
                None => format!("fni_{id}"),
            },
            Ty::FnSig { params, ret } => {
                let ps: Vec<String> = params.iter().map(|p| self.mangle_ty(p)).collect();
                format!("fn_{}_r_{}", ps.join("_"), self.mangle_ty(ret))
            }
            Ty::BoxedFn { params, ret, marks } => {
                let ps: Vec<String> = params.iter().map(|p| self.mangle_ty(p)).collect();
                let marks = marks.text().replace(" + ", "_");
                format!("boxfn_{}_r_{}{marks}", ps.join("_"), self.mangle_ty(ret))
            }
            Ty::Comptime(v) => v.mangle_suffix(),
            _ => unreachable!(),
        }
    }

    /// The name of a type in messages, as the user writes it: `Option[geo.Point]`.
    fn shown_name(&self, mod_id: usize, name: &str, args: &[Ty]) -> String {
        let mut out = match mod_id {
            0 | 1 => String::new(),
            _ => format!("{}.", self.mod_scopes[mod_id].name),
        };
        out.push_str(name);
        if !args.is_empty() {
            let args: Vec<String> = args
                .iter()
                .map(|t| match t {
                    Ty::Comptime(v) => v.mangle_suffix(),
                    _ => t.display(&self.structs, &self.enums),
                })
                .collect();
            out.push_str(&format!("[{}]", args.join(", ")));
        }
        out
    }

    pub(super) fn mangle_name(&self, base: &str, args: &[Ty]) -> String {
        if args.is_empty() {
            base.to_string()
        } else {
            let parts: Vec<String> = args.iter().map(|t| self.mangle_ty(t)).collect();
            format!("{base}__{}", parts.join("__"))
        }
    }

    /// A name for a part of the function that is checked: `main.0`, `main.1`. A number for the
    /// whole program would rename the closures of all later functions when one is added, and
    /// with that build the modules they are in again.
    pub(super) fn label(&mut self) -> String {
        let name = self.current_fn.clone();
        self.label_of(&name)
    }

    fn label_of(&mut self, name: &str) -> String {
        const LONGEST: usize = 80;
        let mut base = name.to_string();
        // Names of instances hold those of closures, whose names hold those of instances.
        if name.len() > LONGEST {
            let mut hash = DefaultHasher::new();
            name.hash(&mut hash);
            base = name.chars().take(LONGEST / 2).collect();
            base.push_str(&format!(".{:016x}", hash.finish()));
        }
        let n = self.labels.entry(base.clone()).or_default();
        *n += 1;
        format!("{base}.{}", *n - 1)
    }

    /// Names a function that becomes a value.
    pub(super) fn name_fn_item(&mut self, fn_id: usize, mod_id: usize, name: &str) {
        if !self.fn_item_labels.contains_key(&fn_id) {
            let name = self.mod_prefixed_name(mod_id, name);
            let label = self.label_of(&format!("fn.{name}"));
            self.fn_item_labels.insert(fn_id, label);
        }
    }

    pub(super) fn mod_prefixed_name(&self, mod_id: usize, name: &str) -> String {
        if mod_id <= 1 {
            name.to_string()
        } else {
            let m = self.mod_scopes[mod_id].name.replace('.', "_");
            format!("{m}__{name}")
        }
    }

    /// The return type of a function, the one place where `Never` may stand.
    pub(super) fn resolve_ret_type(
        &mut self,
        from_mod: usize,
        ty: &TypeExpr,
        subst: &HashMap<String, Ty>,
    ) -> Result<Ty, SemaError> {
        match &ty.kind {
            TypeExprKind::Named { qualifier: None, name, args } if name == "Never" && args.is_empty() => Ok(Ty::Never),
            _ => self.resolve_type(from_mod, ty, subst),
        }
    }

    pub(super) fn resolve_type(
        &mut self,
        from_mod: usize,
        ty: &TypeExpr,
        subst: &HashMap<String, Ty>,
    ) -> Result<Ty, SemaError> {
        match &ty.kind {
            TypeExprKind::Unit => Ok(Ty::Unit),
            TypeExprKind::Tuple(elems) => {
                if elems.is_empty() {
                    return Ok(Ty::Unit);
                }
                let mut resolved = Vec::with_capacity(elems.len());
                for e in elems {
                    resolved.push(self.resolve_type(from_mod, e, subst)?);
                }
                Ok(Ty::Tuple(resolved))
            }
            TypeExprKind::Ptr(inner) => {
                let it = self.resolve_type(from_mod, inner, subst)?;
                Ok(Ty::Ptr(Box::new(it)))
            }
            TypeExprKind::CFn { params, ret } => {
                let mut ps = Vec::with_capacity(params.len());
                for p in params {
                    let pt = self.resolve_type(from_mod, p, subst)?;
                    self.check_c_abi_type(&pt, false, false, "extern \"C\" fn parameter", p.span)?;
                    ps.push(pt);
                }
                let r = self.resolve_type(from_mod, ret, subst)?;
                self.check_c_abi_type(&r, true, false, "extern \"C\" fn return type", ret.span)?;
                Ok(Ty::CFn {
                    params: ps,
                    ret: Box::new(r),
                })
            }
            TypeExprKind::Fn { params, ret, .. } => {
                let mut ps = Vec::with_capacity(params.len());
                for p in params {
                    ps.push(self.resolve_type(from_mod, p, subst)?);
                }
                let r = self.resolve_type(from_mod, ret, subst)?;
                Ok(Ty::FnSig {
                    params: ps,
                    ret: Box::new(r),
                })
            }
            TypeExprKind::Named {
                qualifier,
                name,
                args,
            } => {
                // Associated type projection `T.Item` or `Self.Item`
                if let Some(q) = qualifier
                    && let Some(base_ty) = subst.get(q).cloned()
                {
                    if !args.is_empty() {
                        return Err(err(
                            format!("associated type `{name}` does not take type arguments"),
                            ty.span,
                        ));
                    }
                    return self.resolve_assoc_type(from_mod, &base_ty, name, ty.span);
                }
                if qualifier.is_none()
                    && let Some(t) = subst.get(name)
                {
                    if !args.is_empty() {
                        return Err(err(
                            format!("type parameter `{name}` does not take type arguments"),
                            ty.span,
                        ));
                    }
                    return Ok(t.clone());
                }
                if qualifier.is_none() {
                    if let Some(prim) = Ty::from_primitive_name(name) {
                        if !args.is_empty() {
                            return Err(built_in_with_args(name, ty.span));
                        }
                        return Ok(prim);
                    }
                    if name == "Never" {
                        let mut e = err("`Never` is not the type of a value", ty.span);
                        e.hint = Some("only a KS function that never returns can have it, as its return type".into());
                        return Err(e);
                    }
                    if name == "__Lent"
                        && from_mod == PRELUDE_MOD
                        && let [TypeArg::Type(t)] = args.as_slice()
                    {
                        let elem = self.resolve_type(from_mod, t, subst)?;
                        return Ok(self.lent_elem(elem));
                    }
                    let builtin = BuiltinType::parse(name);
                    if matches!(builtin, Some(BuiltinType::Slice | BuiltinType::SliceMut)) {
                        if args.len() != 1 {
                            return Err(err(
                                format!("`{name}` expects 1 type argument: `{name}[T]`"),
                                ty.span,
                            ));
                        }
                        let elem = match &args[0] {
                            TypeArg::Type(t) => self.resolve_type(from_mod, t, subst)?,
                            TypeArg::ConstInt(_, s) => {
                                return Err(err(format!("argument to `{name}` must be a type"), *s));
                            }
                            TypeArg::ConstExpr(e) => {
                                return Err(err(format!("argument to `{name}` must be a type"), e.span));
                            }
                        };
                        if elem.is_slice_view() {
                            return Err(err(
                                format!(
                                    "`{}` is second-class and cannot be nested inside `{name}`",
                                    elem.display(&self.structs, &self.enums)
                                ),
                                ty.span,
                            ));
                        }
                        return Ok(if builtin == Some(BuiltinType::Slice) {
                            Ty::Slice(Box::new(elem))
                        } else {
                            Ty::SliceMut(Box::new(elem))
                        });
                    }
                    if builtin == Some(BuiltinType::Array) {
                        if args.len() != 2 {
                            return Err(err(
                                "`Array` expects 2 arguments: `Array[T, N]`",
                                ty.span,
                            ));
                        }
                        let elem = match &args[0] {
                            TypeArg::Type(t) => self.resolve_type(from_mod, t, subst)?,
                            TypeArg::ConstInt(_, s) => {
                                return Err(err("first argument to `Array` must be a type", *s));
                            }
                            TypeArg::ConstExpr(e) => {
                                return Err(err("first argument to `Array` must be a type", e.span));
                            }
                        };
                        if elem.is_slice_view() {
                            return Err(err(
                                format!(
                                    "`{}` is second-class and cannot be stored in an `Array`",
                                    elem.display(&self.structs, &self.enums)
                                ),
                                ty.span,
                            ));
                        }
                        let len = self.resolve_array_len(from_mod, &args[1], subst)?;
                        return Ok(Ty::Array {
                            elem: Box::new(elem),
                            len,
                        });
                    }
                    if matches!(builtin, Some(BuiltinType::Simd | BuiltinType::Mask)) {
                        if args.len() != 2 {
                            return Err(err(
                                format!("`{name}` expects 2 arguments: `{name}[T, N]`"),
                                ty.span,
                            ));
                        }
                        let elem = match &args[0] {
                            TypeArg::Type(t) => self.resolve_type(from_mod, t, subst)?,
                            TypeArg::ConstInt(_, s) => {
                                return Err(err(
                                    format!("first argument to `{name}` must be a type"),
                                    *s,
                                ));
                            }
                            TypeArg::ConstExpr(e) => {
                                return Err(err(
                                    format!("first argument to `{name}` must be a type"),
                                    e.span,
                                ));
                            }
                        };
                        let len = self.resolve_array_len(from_mod, &args[1], subst)?;
                        super::methods::simd::validate_simd_params(self, name, &elem, len, ty.span)?;
                        return Ok(if builtin == Some(BuiltinType::Simd) {
                            Ty::Simd {
                                elem: Box::new(elem),
                                len,
                            }
                        } else {
                            Ty::Mask {
                                elem: Box::new(elem),
                                len,
                            }
                        });
                    }
                }
                let resolved_args = self.resolve_type_args(from_mod, args, subst)?;
                let target =
                    self.resolve_type_target(from_mod, qualifier.as_deref(), name, ty.span)?;
                let marks = args.iter().map(fn_marks).find(|m| *m != FnMarks::default()).unwrap_or_default();
                if let Some(ResolvedTypeTarget::Struct(m, n)) = &target
                    && self.lang_of(*m, n) == Some(LangItem::Box)
                    && let [Ty::FnSig { params, ret }] = resolved_args.as_slice()
                {
                    return Ok(Ty::BoxedFn {
                        params: params.clone(),
                        ret: ret.clone(),
                        marks,
                    });
                }
                if marks != FnMarks::default() {
                    return Err(err(
                        format!("data-race error: only a `Box[fn(..)]` can promise `{}`", marks.text().trim_start_matches(" + ")),
                        ty.span,
                    ));
                }
                match target {
                    Some(ResolvedTypeTarget::Struct(m, n)) => {
                        let id = self.instantiate_struct(m, &n, resolved_args, ty.span)?;
                        Ok(Ty::Struct(id))
                    }
                    Some(ResolvedTypeTarget::Enum(m, n)) => {
                        let id = self.instantiate_enum(m, &n, resolved_args, ty.span)?;
                        Ok(Ty::Enum(id))
                    }
                    None => {
                        let full = match qualifier {
                            Some(q) => format!("{q}.{name}"),
                            None => name.clone(),
                        };
                        Err(err(format!("unknown type `{full}`"), ty.span))
                    }
                }
            }
        }
    }

    pub(super) fn lookup_comptime_const(
        &mut self,
        from_mod: usize,
        qualifier: Option<&str>,
        name: &str,
        span: Span,
    ) -> Result<Option<(Ty, crate::comptime::ComptimeVal)>, SemaError> {
        if let Some(q) = qualifier {
            let Some(target_mod) = self.lookup_imported_mod(from_mod, q, name, span)? else {
                return Ok(None);
            };
            if target_mod == PRELUDE_MOD {
                self.eval_std_const(name, span)?;
            }
            if let Some((is_pub, ty, val)) = self.comptime_consts.get(&(target_mod, name.to_string())) {
                self.check_visibility(from_mod, target_mod, *is_pub, "comptime constant", name, span)?;
                return Ok(Some((ty.clone(), val.clone())));
            }
            return Ok(None);
        }
        if from_mod == PRELUDE_MOD {
            self.eval_std_const(name, span)?;
        }
        if let Some((_, ty, val)) = self.comptime_consts.get(&(from_mod, name.to_string())) {
            return Ok(Some((ty.clone(), val.clone())));
        }
        if let Some((target_mod, orig_name)) = self.mod_scopes[from_mod].imported_items.get(name).cloned() {
            if target_mod == PRELUDE_MOD {
                self.eval_std_const(&orig_name, span)?;
            }
            if let Some((_, ty, val)) = self.comptime_consts.get(&(target_mod, orig_name)) {
                return Ok(Some((ty.clone(), val.clone())));
            }
        }
        Ok(None)
    }

    /// Has the constant `name` of std in `comptime_consts`, if there is one.
    fn eval_std_const(&mut self, name: &str, span: Span) -> Result<(), SemaError> {
        if std_index::find(Kind::Const, name).is_none() || self.comptime_consts.contains_key(&(PRELUDE_MOD, name.to_string())) {
            return Ok(());
        }
        let item = std_index::constant(name).expect("the index has it");
        // As if it were there from the start: with no function that waits for its check.
        let worklist = std::mem::take(&mut self.worklist);
        let current_fn = std::mem::replace(&mut self.current_fn, "comptime".into());
        let found = super::items::eval_module_comptimes(self, PRELUDE_MOD, std::slice::from_ref(item));
        self.worklist.extend(worklist);
        self.current_fn = current_fn;
        self.at_declaration(PRELUDE_MOD, span, found)
    }

    pub(super) fn resolve_array_len(
        &mut self,
        from_mod: usize,
        arg: &TypeArg,
        subst: &HashMap<String, Ty>,
    ) -> Result<usize, SemaError> {
        match arg {
            TypeArg::ConstInt(n, _) => Ok(*n as usize),
            TypeArg::ConstExpr(e) => {
                let (_, val) = super::comptime_eval::eval_comptime_expr(
                    self,
                    from_mod,
                    subst,
                    e,
                    Some(&Ty::Usize),
                )?;
                val.as_usize().ok_or_else(|| {
                    err(
                        "comptime error: `Array` length must evaluate to a non-negative integer",
                        e.span,
                    )
                })
            }
            TypeArg::Type(t) => {
                if let TypeExprKind::Named {
                    qualifier,
                    name,
                    args,
                } = &t.kind
                    && args.is_empty()
                {
                    if qualifier.is_none()
                        && let Some(Ty::Comptime(v)) = subst.get(name)
                    {
                        return v.as_usize().ok_or_else(|| {
                            err(
                                format!("comptime error: `Array` length `{name}` must be a non-negative integer"),
                                t.span,
                            )
                        });
                    }
                    if let Some((_, v)) =
                        self.lookup_comptime_const(from_mod, qualifier.as_deref(), name, t.span)?
                    {
                        return v.as_usize().ok_or_else(|| {
                            err(
                                format!("comptime error: `Array` length `{name}` must be a non-negative integer"),
                                t.span,
                            )
                        });
                    }
                }
                Err(err(
                    "second argument to `Array` must be a constant integer or comptime value",
                    t.span,
                ))
            }
        }
    }

    /// Notes that these type arguments mean something for their call: see `FnChecker::with_type_args`.
    pub(super) fn read_type_args(&mut self, args: &[TypeArg]) {
        if self.unread_type_args.is_some() && args.first().map(TypeArg::span) == self.unread_type_args {
            self.unread_type_args = None;
        }
    }

    pub(super) fn resolve_type_args(
        &mut self,
        from_mod: usize,
        args: &[TypeArg],
        subst: &HashMap<String, Ty>,
    ) -> Result<Vec<Ty>, SemaError> {
        self.read_type_args(args);
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            match a {
                TypeArg::Type(t) => {
                    // Check if a bare identifier refers to a comptime constant rather than a type.
                    if let TypeExprKind::Named {
                        qualifier,
                        name,
                        args: sub_args,
                    } = &t.kind
                        && sub_args.is_empty()
                        && !(qualifier.is_none() && subst.contains_key(name))
                        && let Some((_, val)) =
                            self.lookup_comptime_const(from_mod, qualifier.as_deref(), name, t.span)?
                    {
                        out.push(Ty::Comptime(Box::new(val)));
                        continue;
                    }
                    out.push(self.resolve_type(from_mod, t, subst)?);
                }
                TypeArg::ConstInt(n, _) => {
                    out.push(Ty::Comptime(Box::new(crate::comptime::ComptimeVal::UInt {
                        val: *n as u128,
                        ty: Ty::Usize,
                    })));
                }
                TypeArg::ConstExpr(e) => {
                    let (_, val) =
                        super::comptime_eval::eval_comptime_expr(self, from_mod, subst, e, None)?;
                    out.push(Ty::Comptime(Box::new(val)));
                }
            }
        }
        Ok(out)
    }

    pub(super) fn instantiate_struct(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        if let Some(&id) = self.struct_insts.get(&key) {
            return if self.broken_structs.contains(&id) { Err(reported()) } else { Ok(id) };
        }
        self.open_types += 1;
        let id = self.declare_struct(mod_id, name, type_args, span);
        self.open_types -= 1;
        let sized = if self.open_types == 0 { self.check_sizes() } else { Ok(()) };
        let id = sized.and(self.finish_marker_checks()).and(id);
        if id.is_err()
            && let Some(&id) = self.struct_insts.get(&key)
        {
            self.broken_structs.insert(id);
        }
        self.at_declaration(mod_id, span, id)
    }

    fn declare_struct(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        let (_, def) = *self
            .type_defs
            .get(&(mod_id, name.to_string()))
            .ok_or_else(|| err(format!("unknown struct `{name}`"), span))?;
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!(
                    "`{name}` expects {} type argument(s), got {}",
                    def.generics.len(),
                    type_args.len()
                ),
                span,
            ));
        }
        self.check_ends(mod_id, name, def.span)?;
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        if matches!(self.lang_of(mod_id, name), Some(LangItem::Mutex | LangItem::RwLock)) {
            let place = format!("cannot be wrapped in `{name}[T]`");
            self.require_marker(LangItem::Sendable, &type_args[0], &place, span)?;
        }
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        self.check_assoc_bounds(mod_id, &def.generics, &subst, span)?;
        let is_repr_c = self.type_is_repr_c.contains(&(mod_id, name.to_string()));
        let is_soa = self.type_is_soa.contains(&(mod_id, name.to_string()));
        if is_soa && def.fields.is_empty() {
            return Err(err(
                format!("`@soa` struct `{name}` must have at least one field"),
                def.span,
            ));
        }
        let lang = self.lang_of(mod_id, name);
        let soa_elem = if lang == Some(LangItem::List) {
            if let Ty::Struct(esid) = type_args[0]
                && self.structs[esid].is_soa
            {
                Some(esid)
            } else {
                None
            }
        } else {
            None
        };
        let align = match mod_id {
            PRELUDE_MOD => std_index::find(Kind::Type, name).and_then(|d| d.align),
            _ => self.type_align.get(&(mod_id, name.to_string())).copied(),
        };
        let flags = lang.map_or_else(TypeFlags::default, |item| std_index::lang_item(item).1);
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled = self.mangle_name(&base, &type_args);
        let shown = self.shown_name(mod_id, name, &type_args);
        let id = self.structs.len();
        self.structs.push(HirStruct {
            name: mangled,
            shown,
            fields: Vec::new(),
            is_repr_c,
            is_soa,
            soa_elem,
            align,
            lang,
            flags,
        });
        self.struct_origin.push((mod_id, name.to_string(), type_args));
        self.struct_insts.insert(key, id);

        if let Some(esid) = soa_elem {
            let elem_fields = self.structs[esid].fields.clone();
            let mut fields = Vec::with_capacity(elem_fields.len() + 2);
            for (fi, (_, fty)) in elem_fields.into_iter().enumerate() {
                fields.push((format!("__soa_{fi}"), Ty::Ptr(Box::new(fty))));
            }
            fields.push(("len".to_string(), Ty::Usize));
            fields.push(("cap".to_string(), Ty::Usize));
            self.structs[id].fields = fields;
            return Ok(id);
        }

        let mut fields = Vec::with_capacity(def.fields.len());
        for f in &def.fields {
            let ty = self.resolve_type(mod_id, &f.ty, &subst)?;
            // Whether another type lends is known when all types are there: see `check_lent_fields`.
            if ty.is_slice_view() {
                return Err(self.stores_view(&ty, name, &f.name, f.span));
            }
            if is_repr_c {
                self.check_c_abi_type(&ty, false, true, &format!("`@c` struct `{name}` field `{}`", f.name), f.span)?;
            }
            fields.push((f.name.clone(), ty));
        }
        self.structs[id].fields = fields;
        Ok(id)
    }

    pub(super) fn instantiate_enum(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        if let Some(&id) = self.enum_insts.get(&key) {
            return if self.broken_enums.contains(&id) { Err(reported()) } else { Ok(id) };
        }
        self.open_types += 1;
        let id = self.declare_enum(mod_id, name, type_args, span);
        self.open_types -= 1;
        let sized = if self.open_types == 0 { self.check_sizes() } else { Ok(()) };
        let id = sized.and(self.finish_marker_checks()).and(id);
        if id.is_err()
            && let Some(&id) = self.enum_insts.get(&key)
        {
            self.broken_enums.insert(id);
        }
        self.at_declaration(mod_id, span, id)
    }

    fn declare_enum(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        let (_, def) = *self
            .enum_defs
            .get(&(mod_id, name.to_string()))
            .ok_or_else(|| err(format!("unknown enum `{name}`"), span))?;
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!(
                    "`{name}` expects {} type argument(s), got {}",
                    def.generics.len(),
                    type_args.len()
                ),
                span,
            ));
        }
        self.check_ends(mod_id, name, def.span)?;
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        self.check_assoc_bounds(mod_id, &def.generics, &subst, span)?;
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled = self.mangle_name(&base, &type_args);
        let shown = self.shown_name(mod_id, name, &type_args);
        let id = self.enums.len();
        self.enums.push(HirEnum {
            name: mangled,
            shown,
            lang: self.lang_of(mod_id, name),
            variants: Vec::new(),
        });
        self.enum_origin.push((mod_id, name.to_string(), type_args));
        self.enum_insts.insert(key, id);

        let mut variants = Vec::with_capacity(def.variants.len());
        for v in &def.variants {
            let mut fields = Vec::with_capacity(v.fields.len());
            for f in &v.fields {
                let ty = self.resolve_type(mod_id, &f.ty, &subst)?;
                if ty.is_slice_view() {
                    return Err(err(
                        format!(
                            "`{}` is second-class and cannot be stored in enum `{name}` variant `{}`",
                            ty.display(&self.structs, &self.enums),
                            v.name
                        ),
                        f.span,
                    ));
                }
                fields.push((f.name.clone(), ty));
            }
            variants.push(HirVariant {
                name: v.name.clone(),
                fields,
            });
        }
        self.enums[id].variants = variants;
        Ok(id)
    }

    /// The program has a function that may wait.
    pub(super) fn need_task_fns(&mut self, span: Span) -> Result<(), SemaError> {
        // These functions wait themselves.
        if std::mem::replace(&mut self.task_fns_found, true) {
            return Ok(());
        }
        let mut find = |name: &str| self.instantiate_fn(PRELUDE_MOD, name, Vec::new(), span);
        self.task_fns = Some(TaskFns {
            block_on: find("__block_on")?,
            group_new: find("__group_new")?,
            group_wait: find("__group_wait")?,
        });
        self.need_job_fns(span)
    }

    /// The program has a `par for` or a task group.
    pub(super) fn need_job_fns(&mut self, span: Span) -> Result<(), SemaError> {
        if std::mem::replace(&mut self.job_fns_found, true) {
            return Ok(());
        }
        let mut find = |name: &str| self.instantiate_fn(PRELUDE_MOD, name, Vec::new(), span);
        self.job_fns = Some(JobFns {
            par_for: find("__par_for")?,
            par_reduce: find("__par_reduce")?,
            group_new: find("__jobs_new")?,
            task_new: find("__task_new")?,
            task_start: find("__task_start")?,
        });
        Ok(())
    }

    /// The program has a thread or a task with a result.
    pub(super) fn need_cell_fns(&mut self, span: Span) -> Result<(), SemaError> {
        if self.cell_fns.is_none() {
            let mut find = |name: &str| self.instantiate_fn(PRELUDE_MOD, name, Vec::new(), span);
            self.cell_fns = Some(CellFns { new: find("__cell_new")?, done: find("__cell_done")?, give: find("__cell_give")? });
        }
        Ok(())
    }

    /// Every program has them.
    pub(super) fn need_memory_fns(&mut self) -> Result<(), SemaError> {
        let mut find = |name: &str| self.instantiate_fn(PRELUDE_MOD, name, Vec::new(), Span::new(0, 0));
        self.memory_fns = Some(MemoryFns {
            alloc: find("__alloc")?,
            alloc_zeroed: find("__alloc_zeroed")?,
            realloc: find("__realloc")?,
            dealloc: find("__dealloc")?,
        });
        Ok(())
    }

    pub(super) fn instantiate_fn(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let found = self.instantiate_fn_here(mod_id, name, type_args, span);
        self.at_declaration(mod_id, span, found)
    }

    fn instantiate_fn_here(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string(), type_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(id);
        }
        let (_, is_test, def) = *self
            .fn_defs
            .get(&(mod_id, name.to_string()))
            .ok_or_else(|| err(format!("undefined function `{name}`"), span))?;
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!(
                    "function `{name}` expects {} type argument(s), got {}",
                    def.generics.len(),
                    type_args.len()
                ),
                span,
            ));
        }
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        self.check_assoc_bounds(mod_id, &def.generics, &subst, span)?;
        let mut params = Vec::with_capacity(def.params.len());
        for p in &def.params {
            let ty = self.resolve_type(mod_id, &p.ty, &subst)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match &def.ret_ty {
            Some(t) => self.resolve_ret_type(mod_id, t, &subst)?,
            None => Ty::Unit,
        };
        if mod_id != PRELUDE_MOD && !self.ty_is_returnable(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from function `{name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                def.span,
            ));
        }
        let ret_ty = place_ret_ty(ret_ty, def.ret_place);
        if is_test && (!params.is_empty() || ret_ty != Ty::Unit || !def.generics.is_empty()) {
            return Err(err(
                "`@test` functions must take no parameters, no generics, and return `()`",
                def.span,
            ));
        }
        let export_name = self.fn_export_names.get(&(mod_id, name.to_string())).cloned();
        if let Some(ref exp) = export_name {
            if !def.generics.is_empty() {
                return Err(err(
                    format!("`@export(\"{exp}\")` cannot be applied to generic function `{name}`"),
                    def.span,
                ));
            }
            for (conv, pty) in &params {
                if *conv != ks_syntax::ParamConv::Let {
                    return Err(err(
                        format!("`@export(\"{exp}\")` function `{name}` cannot have `inout`, `move`, or `comptime` parameters; use `*T` for pointers"),
                        def.span,
                    ));
                }
                self.check_c_abi_type(pty, false, false, &format!("`@export(\"{exp}\")` parameter"), def.span)?;
            }
            self.check_c_abi_type(&ret_ty, true, false, &format!("`@export(\"{exp}\")` return type"), def.span)?;
        }
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled_name = self.mangle_name(&base, &type_args);
        let fn_id = self.fn_sigs.len();
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        if let Some(targets) = self.fn_multiversion.get(&(mod_id, name.to_string())).cloned() {
            self.multiversion_fns.push(HirMultiversion { fn_id, targets });
        }
        self.note_noinline(mod_id, name, fn_id);
        self.queue(MonoTask {
            fn_id,
            mod_id,
            mangled_name,
            is_test: is_test && mod_id == 1,
            export_name,
            body: MonoBody::Fn(def),
            subst,
        });
        Ok(fn_id)
    }

    pub(super) fn check_c_abi_type(
        &self,
        ty: &Ty,
        allow_unit: bool,
        allow_by_val_struct: bool,
        context: &str,
        span: Span,
    ) -> Result<(), SemaError> {
        match ty {
            Ty::Unit if allow_unit => Ok(()),
            Ty::Bool
            | Ty::Char
            | Ty::I8
            | Ty::I16
            | Ty::I32
            | Ty::I64
            | Ty::Isize
            | Ty::U8
            | Ty::U16
            | Ty::U32
            | Ty::U64
            | Ty::Usize
            | Ty::F32
            | Ty::F64
            | Ty::Ptr(_)
            | Ty::CFn { .. } => Ok(()),
            Ty::Struct(sid) if self.structs[*sid].is_repr_c => {
                if allow_by_val_struct {
                    Ok(())
                } else {
                    let sname = &self.structs[*sid].name;
                    Err(err(
                        format!(
                            "FFI error: passing or returning `@c` struct `{sname}` by value in {context} is not yet portable across x86-64 SysV/Win64; pass `*{sname}` instead"
                        ),
                        span,
                    ))
                }
            }
            Ty::Array { elem, .. } if allow_by_val_struct => {
                self.check_c_abi_type(elem, false, true, context, span)
            }
            Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => Err(err(
                format!(
                    "FFI error: `{}` is not C-ABI-compatible in {context}; pass `.as_ptr()` and `.len()` across the C boundary instead",
                    ty.display(&self.structs, &self.enums)
                ),
                span,
            )),
            Ty::Simd { .. } | Ty::Mask { .. } => Err(err(
                format!(
                    "FFI error: `{}` cannot be passed or returned across C ABI / `@export` boundary yet; pass a pointer or scalar array instead",
                    ty.display(&self.structs, &self.enums)
                ),
                span,
            )),
            _ => Err(err(
                format!(
                    "FFI error: `{}` is not C-ABI-compatible in {context} (annotate structs with `@c` and pass by `*T`)",
                    ty.display(&self.structs, &self.enums)
                ),
                span,
            )),
        }
    }

    fn format_extern_sig(&self, params: &[Ty], ret_ty: &Ty) -> String {
        let ps: Vec<String> = params
            .iter()
            .map(|t| t.display(&self.structs, &self.enums))
            .collect();
        format!("({}) -> {}", ps.join(", "), ret_ty.display(&self.structs, &self.enums))
    }

    pub(super) fn check_and_instantiate_extern_fn_def(
        &mut self,
        mod_id: usize,
        def: &'a ExternFnDef,
    ) -> Result<usize, SemaError> {
        let name = def.name.as_str();
        let empty = HashMap::new();
        let mut params = Vec::with_capacity(def.params.len());
        for p in &def.params {
            let ty = self.resolve_type(mod_id, &p.ty, &empty)?;
            self.check_c_abi_type(
                &ty,
                false,
                false,
                &format!("extern \"C\" fn `{name}` parameter `{}`", p.name),
                p.span,
            )?;
            params.push(ty);
        }
        let ret_ty = match &def.ret_ty {
            Some(t) => {
                let rt = self.resolve_type(mod_id, t, &empty)?;
                self.check_c_abi_type(
                    &rt,
                    true,
                    false,
                    &format!("extern \"C\" fn `{name}` return type"),
                    t.span,
                )?;
                rt
            }
            None => Ty::Unit,
        };

        // Check against compiler/runtime-declared C symbols (LLVM ABI level).
        if let Some(rt_sig) = runtime_extern_sig(name) {
            let decl_str = self.format_extern_sig(&params, &ret_ty);
            match rt_sig {
                RuntimeExternSig::Variadic(rt_desc) => {
                    return Err(err(
                        format!(
                            "conflicting extern declaration for `{name}`: declared `{decl_str}`, but compiler runtime declares variadic `{rt_desc}`"
                        ),
                        def.span,
                    ));
                }
                RuntimeExternSig::Fixed { params: rt_params, ret: rt_ret, desc: rt_desc } => {
                    let abi_params: Vec<CAbiTy> = params
                        .iter()
                        .filter_map(ty_to_c_abi)
                        .collect();
                    let abi_ret = ty_to_c_abi(&ret_ty);
                    if abi_params.len() != params.len()
                        || abi_params.as_slice() != rt_params
                        || abi_ret != Some(rt_ret)
                    {
                        return Err(err(
                            format!(
                                "conflicting extern declaration for `{name}`: declared `{decl_str}`, but compiler runtime declares `{rt_desc}`"
                            ),
                            def.span,
                        ));
                    }
                }
            }
        }

        // Check against any earlier user `extern "C" fn` declaration of the same symbol.
        if let Some((prev_params, prev_ret)) = self.extern_symbol_sigs.get(name) {
            if prev_params != &params || prev_ret != &ret_ty {
                let decl_str = self.format_extern_sig(&params, &ret_ty);
                let prev_str = self.format_extern_sig(prev_params, prev_ret);
                return Err(err(
                    format!(
                        "conflicting extern declaration for `{name}`: declared `{decl_str}`, previously declared as `{prev_str}`"
                    ),
                    def.span,
                ));
            }
        } else {
            self.extern_symbol_sigs
                .insert(def.name.clone(), (params.clone(), ret_ty.clone()));
        }

        let key = (mod_id, def.name.clone());
        if let Some(&id) = self.extern_fn_insts.get(&key) {
            return Ok(id);
        }
        let id = self.extern_fns.len();
        self.extern_fns.push(HirExternFn {
            name: def.name.clone(),
            params,
            ret_ty,
        });
        self.extern_fn_insts.insert(key, id);
        Ok(id)
    }

    pub(super) fn instantiate_extern_fn(
        &mut self,
        mod_id: usize,
        name: &str,
        span: Span,
    ) -> Result<usize, SemaError> {
        let key = (mod_id, name.to_string());
        if let Some(&id) = self.extern_fn_insts.get(&key) {
            return Ok(id);
        }
        let (_, def) = *self
            .extern_fn_defs
            .get(&key)
            .ok_or_else(|| err(format!("undefined extern function `{name}`"), span))?;
        let found = self.check_and_instantiate_extern_fn_def(mod_id, def);
        self.at_declaration(mod_id, span, found)
    }

    pub(super) fn instantiate_fn_with_comptime(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        comptime_param_vals: Vec<(String, crate::comptime::ComptimeVal)>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let found = self.instantiate_fn_with_comptime_here(mod_id, name, type_args, comptime_param_vals, span);
        self.at_declaration(mod_id, span, found)
    }

    fn instantiate_fn_with_comptime_here(
        &mut self,
        mod_id: usize,
        name: &str,
        type_args: Vec<Ty>,
        comptime_param_vals: Vec<(String, crate::comptime::ComptimeVal)>,
        span: Span,
    ) -> Result<usize, SemaError> {
        let mut key_args = type_args.clone();
        for (_, v) in &comptime_param_vals {
            key_args.push(Ty::Comptime(Box::new(v.clone())));
        }
        let key = (mod_id, name.to_string(), key_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(id);
        }
        let (_, is_test, def) = *self
            .fn_defs
            .get(&(mod_id, name.to_string()))
            .ok_or_else(|| err(format!("undefined function `{name}`"), span))?;
        if type_args.len() != def.generics.len() {
            return Err(err(
                format!(
                    "function `{name}` expects {} type argument(s), got {}",
                    def.generics.len(),
                    type_args.len()
                ),
                span,
            ));
        }
        self.check_trait_bounds(mod_id, &def.generics, &type_args, span)?;
        let mut subst = HashMap::new();
        for (gp, ty) in def.generics.iter().zip(type_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        self.check_assoc_bounds(mod_id, &def.generics, &subst, span)?;
        for (pname, val) in &comptime_param_vals {
            subst.insert(pname.clone(), Ty::Comptime(Box::new(val.clone())));
        }
        let mut params = Vec::new();
        for p in &def.params {
            if p.conv == ks_syntax::ParamConv::Comptime {
                continue;
            }
            let ty = self.resolve_type(mod_id, &p.ty, &subst)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match &def.ret_ty {
            Some(t) => self.resolve_ret_type(mod_id, t, &subst)?,
            None => Ty::Unit,
        };
        if mod_id != PRELUDE_MOD && !self.ty_is_returnable(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from function `{name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                def.span,
            ));
        }
        let ret_ty = place_ret_ty(ret_ty, def.ret_place);
        if is_test && (!params.is_empty() || ret_ty != Ty::Unit || !def.generics.is_empty()) {
            return Err(err(
                "`@test` functions must take no parameters, no generics, and return `()`",
                def.span,
            ));
        }
        let base = self.mod_prefixed_name(mod_id, name);
        let mangled_name = self.mangle_name(&base, &key_args);
        let fn_id = self.fn_sigs.len();
        self.note_noinline(mod_id, name, fn_id);
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.queue(MonoTask {
            fn_id,
            mod_id,
            mangled_name,
            is_test: is_test && mod_id == 1,
            export_name: None,
            body: MonoBody::Fn(def),
            subst,
        });
        Ok(fn_id)
    }

    /// The method of an `impl Type` block; one that `from_mod` may call if there is one. Those of the
    /// program come first, so that a new method of std changes no program. Std knows only its own.
    pub(super) fn inherent_method(
        &self,
        from_mod: usize,
        target_key: &TargetKey,
        method_name: &str,
    ) -> Option<(usize, &'a ImplDef, &'a ks_syntax::ImplMethod)> {
        if self.trait_of_call(from_mod, target_key, method_name).is_some() {
            return None;
        }
        let mut blocks = self.impls.with_method(target_key, method_name);
        if from_mod == PRELUDE_MOD {
            blocks.retain(|(impl_mod, _)| *impl_mod == PRELUDE_MOD);
        } else {
            blocks.sort_by_key(|(impl_mod, _)| (*impl_mod == PRELUDE_MOD, *impl_mod != from_mod));
        }
        let mut found = None;
        for (impl_mod, imp) in blocks {
            if let Some(m) = imp.methods.iter().find(|m| m.def.name == method_name) {
                if is_visible(from_mod, impl_mod, m.is_pub) {
                    return Some((impl_mod, imp, m));
                }
                found = found.or(Some((impl_mod, imp, m)));
            }
        }
        found
    }

    /// Whether `x.method_name()`, written in `from_mod`, calls a method that the program declares.
    pub(super) fn program_method(&self, from_mod: usize, ty: &Ty, method_name: &str) -> Option<ProgramMethod> {
        if from_mod == PRELUDE_MOD || !self.impls.program_has(method_name) {
            return None;
        }
        let target_key = TargetKey::from_ty(ty, self)?;
        if let Some(of) = self.trait_of_call(from_mod, &target_key, method_name) {
            return (of.0 != PRELUDE_MOD).then_some(ProgramMethod::OfTrait);
        }
        if let Some((impl_mod, _, m)) = self.inherent_method(from_mod, &target_key, method_name)
            && impl_mod != PRELUDE_MOD
            && is_visible(from_mod, impl_mod, m.is_pub)
        {
            return Some(ProgramMethod::Inherent);
        }
        let traits = self.traits_with_method(from_mod, ty, method_name);
        traits.iter().any(|t| t.0 != PRELUDE_MOD).then_some(ProgramMethod::OfTrait)
    }

    /// Whether it is a `Str` or a `String`.
    pub(super) fn is_text(&self, ty: &Ty) -> bool {
        *ty == Ty::Str || matches!(ty, Ty::Struct(id) if self.structs[*id].lang == Some(LangItem::String))
    }

    /// Remembers what the compiler knows about the method of a std type.
    pub(super) fn note_std_method(&mut self, fn_id: usize, impl_mod: usize, target_ty: &Ty, method_name: &str) {
        if impl_mod != PRELUDE_MOD {
            return;
        }
        let bit_op = match method_name {
            "shl" => Some(BinOp::Shl),
            "shr" => Some(BinOp::Shr),
            "bit_and" => Some(BinOp::BitAnd),
            _ => None,
        };
        if let Some(op) = bit_op.filter(|_| *target_ty == Ty::U64) {
            self.bit_ops.insert(fn_id, op);
        }
        match method_name {
            "clear" => self.std_clear_fns.insert(fn_id),
            "len" | "is_empty" | "capacity" => self.std_len_fns.insert(fn_id),
            _ => false,
        };
        let list = LenFn { fields: Vec::new(), is_len: true, is_empty: method_name == "is_empty" };
        let len = match target_ty {
            Ty::Struct(sid) => match self.structs[*sid].lang {
                Some(LangItem::List) => Some(list),
                Some(LangItem::Bytes | LangItem::String) => Some(LenFn { fields: vec![0], ..list }),
                Some(LangItem::Deque) => {
                    let field = self.structs[*sid].fields.iter().position(|(name, _)| name == "len");
                    field.map(|f| LenFn { fields: vec![f], is_len: false, ..list })
                }
                _ => None,
            },
            _ => (target_ty.is_slice_view() || *target_ty == Ty::Str).then_some(list),
        };
        let is_text = self.is_text(target_ty);
        let has_len = len.as_ref().is_some_and(|len| len.is_len);
        let is_deque = matches!(target_ty, Ty::Struct(sid) if self.structs[*sid].lang == Some(LangItem::Deque));
        let len_name = if is_text { "byte_len" } else { "len" };
        if let Some(len) = len.filter(|_| method_name == len_name || method_name == "is_empty") {
            self.len_fns.insert(fn_id, len);
        }
        // Other names than those of a list, and `push` adds up to four bytes.
        if is_text {
            if let Some(effect) = LenEffect::of_text(method_name) {
                self.len_effects.insert(fn_id, effect);
            }
            return;
        }
        let effect = if is_deque { LenEffect::of_deque(method_name) } else { LenEffect::of(method_name) };
        // A method cannot replace the view that it is called on.
        let is_ours = matches!(target_ty, Ty::Struct(_)) || effect == Some(LenEffect::Keep);
        if let Some(effect) = effect.filter(|_| is_ours && (has_len || is_deque)) {
            self.len_effects.insert(fn_id, effect);
        }
    }

    pub(super) fn instantiate_inherent_method(
        &mut self,
        from_mod: usize,
        target_key: &TargetKey,
        target_ty: &Ty,
        target_args: Vec<Ty>,
        method_name: &str,
        method_args: Vec<Ty>,
        span: Span,
    ) -> Result<Option<(usize, bool)>, SemaError> {
        if let Ty::Struct(list_sid) = target_ty
            && let Some(elem_sid) = self.structs[*list_sid].soa_elem
            && self.program_method(from_mod, target_ty, method_name).is_none()
        {
            if let Some(res) =
                self.instantiate_soa_list_method(*list_sid, elem_sid, method_name, span)?
            {
                if !method_args.is_empty() {
                    let msg = format!("method `{method_name}` expects 0 type argument(s), got {}", method_args.len());
                    return Err(err(msg, span));
                }
                return Ok(Some(res));
            }
        }
        let Some((impl_mod, imp, m)) = self.inherent_method(from_mod, target_key, method_name) else {
            return Ok(None);
        };
        // The code of std is for lists that have their elements in one array.
        if impl_mod == PRELUDE_MOD
            && let Ty::Struct(list_sid) = target_ty
            && let Some(elem_sid) = self.structs[*list_sid].soa_elem
        {
            return Err(self.no_soa_method(elem_sid, method_name, span));
        }
        if !is_visible(from_mod, impl_mod, m.is_pub) {
            let mod_name = &self.mod_scopes[impl_mod].name;
            return Err(err(
                format!(
                    "method `{method_name}` on `{}` in module `{mod_name}` is private",
                    target_key.display_name()
                ),
                span,
            ));
        }
        let has_self = m.def.params.first().is_some_and(|p| p.is_self);
        if takes_fn_without_self(&m.def) {
            return Err(reported());
        }

        let mut all_args = target_args.clone();
        all_args.extend(method_args.iter().cloned());
        let inst_key_name = format!(
            "{}__{}",
            self.mod_prefixed_name(impl_mod, target_key.display_name()),
            method_name
        );
        let key = (impl_mod, inst_key_name.clone(), all_args.clone());
        if let Some(&id) = self.fn_insts.get(&key) {
            return Ok(Some((id, has_self)));
        }

        if target_args.len() != imp.generics.len() {
            return Err(err(
                format!(
                    "impl for `{}` expects {} type argument(s), got {}",
                    target_key.display_name(),
                    imp.generics.len(),
                    target_args.len()
                ),
                span,
            ));
        }
        if method_args.len() != m.def.generics.len() {
            return Err(err(
                format!(
                    "method `{method_name}` expects {} type argument(s), got {}",
                    m.def.generics.len(),
                    method_args.len()
                ),
                span,
            ));
        }
        self.check_trait_bounds(impl_mod, &imp.generics, &target_args, span)?;
        self.check_trait_bounds(impl_mod, &m.def.generics, &method_args, span)?;

        let mut subst = HashMap::new();
        subst.insert("Self".into(), target_ty.clone());
        for (gp, ty) in imp.generics.iter().zip(target_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        for (gp, ty) in m.def.generics.iter().zip(method_args.iter()) {
            subst.insert(gp.name.clone(), ty.clone());
        }
        self.check_assoc_bounds(impl_mod, &imp.generics, &subst, span)?;
        self.check_assoc_bounds(impl_mod, &m.def.generics, &subst, span)?;

        let mut params = Vec::with_capacity(m.def.params.len());
        for p in &m.def.params {
            let ty = self.resolve_type(impl_mod, &p.ty, &subst);
            let ty = self.at_declaration(impl_mod, span, ty)?;
            params.push((p.conv, ty));
        }
        let ret_ty = match &m.def.ret_ty {
            Some(t) => {
                let ty = self.resolve_ret_type(impl_mod, t, &subst);
                self.at_declaration(impl_mod, span, ty)?
            }
            None => Ty::Unit,
        };
        if impl_mod != PRELUDE_MOD && !self.ty_is_returnable(&ret_ty) {
            return Err(err(
                format!(
                    "`{}` is second-class and cannot be returned from method `{method_name}`",
                    ret_ty.display(&self.structs, &self.enums)
                ),
                m.def.span,
            ));
        }
        let ret_ty = place_ret_ty(ret_ty, m.def.ret_place);

        let mangled_name = self.mangle_name(&inst_key_name, &all_args);
        let fn_id = self.fn_sigs.len();
        if m.def.is_unsafe {
            self.unsafe_methods.insert(fn_id);
        }
        self.note_std_method(fn_id, impl_mod, target_ty, method_name);
        if method_name == SAME_FIELDS && !self.has_few_fields(target_ty) {
            self.noinline_fns.insert(fn_id);
        }
        self.fn_sigs.push(FnSig { params, ret_ty });
        self.functions.push(None);
        self.fn_insts.insert(key, fn_id);
        self.queue(MonoTask {
            fn_id,
            mod_id: impl_mod,
            mangled_name,
            is_test: false,
            export_name: None,
            body: MonoBody::Fn(&m.def),
            subst,
        });
        Ok(Some((fn_id, has_self)))
    }

    pub(super) fn unify_type_expr(
        &self,
        pat: &TypeExpr,
        actual: &Ty,
        generic_names: &[String],
        inferred: &mut HashMap<String, Ty>,
    ) {
        match &pat.kind {
            // `T.Item` comes here too, and says nothing about `T`.
            TypeExprKind::Named { qualifier, name, args } => {
                if qualifier.is_none() && generic_names.iter().any(|g| g == name) {
                    inferred.entry(name.clone()).or_insert_with(|| actual.clone());
                    return;
                }
                let builtin = BuiltinType::parse(name);
                match actual {
                    Ty::Struct(sid) => {
                        let (_, orig_name, orig_args) = &self.struct_origin[*sid];
                        if orig_name == name && args.len() == orig_args.len() {
                            for (a, ct) in args.iter().zip(orig_args.iter()) {
                                if let TypeArg::Type(t) = a {
                                    self.unify_type_expr(t, ct, generic_names, inferred);
                                }
                            }
                        }
                    }
                    Ty::Enum(eid) => {
                        let (_, orig_name, orig_args) = &self.enum_origin[*eid];
                        if orig_name == name && args.len() == orig_args.len() {
                            for (a, ct) in args.iter().zip(orig_args.iter()) {
                                if let TypeArg::Type(t) = a {
                                    self.unify_type_expr(t, ct, generic_names, inferred);
                                }
                            }
                        }
                    }
                    Ty::Array { elem, len } if builtin == Some(BuiltinType::Array) => {
                        if let Some(TypeArg::Type(t)) = args.first() {
                            self.unify_type_expr(t, elem, generic_names, inferred);
                        }
                        if let Some(TypeArg::Type(TypeExpr {
                            kind:
                                TypeExprKind::Named {
                                    qualifier: None,
                                    name: n,
                                    args: sub_a,
                                },
                            ..
                        })) = args.get(1)
                            && sub_a.is_empty()
                            && generic_names.iter().any(|g| g == n)
                        {
                            inferred.entry(n.clone()).or_insert_with(|| {
                                Ty::Comptime(Box::new(crate::comptime::ComptimeVal::UInt {
                                    val: *len as u128,
                                    ty: Ty::Usize,
                                }))
                            });
                        }
                    }
                    Ty::Simd { elem, len } if builtin == Some(BuiltinType::Simd) => {
                        if let Some(TypeArg::Type(t)) = args.first() {
                            self.unify_type_expr(t, elem, generic_names, inferred);
                        }
                        if let Some(TypeArg::Type(TypeExpr {
                            kind:
                                TypeExprKind::Named {
                                    qualifier: None,
                                    name: n,
                                    args: sub_a,
                                },
                            ..
                        })) = args.get(1)
                            && sub_a.is_empty()
                            && generic_names.iter().any(|g| g == n)
                        {
                            inferred.entry(n.clone()).or_insert_with(|| {
                                Ty::Comptime(Box::new(crate::comptime::ComptimeVal::UInt {
                                    val: *len as u128,
                                    ty: Ty::Usize,
                                }))
                            });
                        }
                    }
                    Ty::Mask { elem, len } if builtin == Some(BuiltinType::Mask) => {
                        if let Some(TypeArg::Type(t)) = args.first() {
                            self.unify_type_expr(t, elem, generic_names, inferred);
                        }
                        if let Some(TypeArg::Type(TypeExpr {
                            kind:
                                TypeExprKind::Named {
                                    qualifier: None,
                                    name: n,
                                    args: sub_a,
                                },
                            ..
                        })) = args.get(1)
                            && sub_a.is_empty()
                            && generic_names.iter().any(|g| g == n)
                        {
                            inferred.entry(n.clone()).or_insert_with(|| {
                                Ty::Comptime(Box::new(crate::comptime::ComptimeVal::UInt {
                                    val: *len as u128,
                                    ty: Ty::Usize,
                                }))
                            });
                        }
                    }
                    Ty::Slice(elem) if builtin == Some(BuiltinType::Slice) => {
                        if let Some(TypeArg::Type(t)) = args.first() {
                            self.unify_type_expr(t, elem, generic_names, inferred);
                        }
                    }
                    Ty::SliceMut(elem) if builtin == Some(BuiltinType::SliceMut) => {
                        if let Some(TypeArg::Type(t)) = args.first() {
                            self.unify_type_expr(t, elem, generic_names, inferred);
                        }
                    }
                    _ => {}
                }
            }
            TypeExprKind::Tuple(pat_elems) => {
                if let Ty::Tuple(act_elems) = actual
                    && pat_elems.len() == act_elems.len()
                {
                    for (pe, ae) in pat_elems.iter().zip(act_elems.iter()) {
                        self.unify_type_expr(pe, ae, generic_names, inferred);
                    }
                }
            }
            _ => {}
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CAbiTy {
    Void,
    I1,
    I8,
    I16,
    I32,
    I64,
    I128,
    F32,
    F64,
    Ptr,
}

fn ty_to_c_abi(ty: &Ty) -> Option<CAbiTy> {
    Some(match ty {
        Ty::Unit => CAbiTy::Void,
        Ty::Bool => CAbiTy::I1,
        Ty::I8 | Ty::U8 => CAbiTy::I8,
        Ty::I16 | Ty::U16 => CAbiTy::I16,
        Ty::I32 | Ty::U32 | Ty::Char => CAbiTy::I32,
        Ty::I64 | Ty::U64 | Ty::Isize | Ty::Usize => CAbiTy::I64,
        Ty::I128 | Ty::U128 => CAbiTy::I128,
        Ty::F32 => CAbiTy::F32,
        Ty::F64 => CAbiTy::F64,
        Ty::Ptr(_) | Ty::CFn { .. } => CAbiTy::Ptr,
        _ => return None,
    })
}

enum RuntimeExternSig {
    Variadic(&'static str),
    Fixed {
        params: &'static [CAbiTy],
        ret: CAbiTy,
        desc: &'static str,
    },
}

/// Returns the LLVM C ABI signature of symbols that `ks_codegen` or std declares.
fn runtime_extern_sig(name: &str) -> Option<RuntimeExternSig> {
    use CAbiTy::*;
    use RuntimeExternSig::*;
    Some(match name {
        "printf" => Variadic("printf(ptr, ...) -> i32"),
        "snprintf" => Variadic("snprintf(ptr, i64, ptr, ...) -> i32"),
        "clock" => Fixed { params: &[], ret: I64, desc: "clock() -> i64" },
        "time" => Fixed { params: &[Ptr], ret: I64, desc: "time(*u8) -> i64" },
        "strlen" => Fixed { params: &[Ptr], ret: I64, desc: "strlen(*u8) -> usize" },
        "fopen" => Fixed { params: &[Ptr, Ptr], ret: Ptr, desc: "fopen(*u8, *u8) -> *u8" },
        "fwrite" => Fixed {
            params: &[Ptr, I64, I64, Ptr],
            ret: I64,
            desc: "fwrite(*u8, usize, usize, *u8) -> usize",
        },
        "fread" => Fixed {
            params: &[Ptr, I64, I64, Ptr],
            ret: I64,
            desc: "fread(*u8, usize, usize, *u8) -> usize",
        },
        "ferror" => Fixed { params: &[Ptr], ret: I32, desc: "ferror(*u8) -> i32" },
        "fclose" => Fixed { params: &[Ptr], ret: I32, desc: "fclose(*u8) -> i32" },
        "fflush" => Fixed { params: &[Ptr], ret: I32, desc: "fflush(*u8) -> i32" },
        "malloc" => Fixed { params: &[I64], ret: Ptr, desc: "malloc(usize) -> *u8" },
        "calloc" => Fixed { params: &[I64, I64], ret: Ptr, desc: "calloc(usize, usize) -> *u8" },
        "realloc" => Fixed { params: &[Ptr, I64], ret: Ptr, desc: "realloc(*u8, usize) -> *u8" },
        "free" => Fixed { params: &[Ptr], ret: Void, desc: "free(*u8) -> ()" },
        #[cfg(windows)]
        "_read" => Fixed { params: &[I32, Ptr, I32], ret: I32, desc: "_read(i32, *u8, u32) -> i32" },
        #[cfg(not(windows))]
        "read" => Fixed { params: &[I32, Ptr, I64], ret: I64, desc: "read(i32, *u8, usize) -> isize" },
        #[cfg(windows)]
        "_write" => Fixed { params: &[I32, Ptr, I32], ret: I32, desc: "_write(i32, *u8, i32) -> i32" },
        #[cfg(not(windows))]
        "write" => Fixed { params: &[I32, Ptr, I64], ret: I64, desc: "write(i32, *u8, usize) -> isize" },
        #[cfg(windows)]
        "_setmode" => Fixed { params: &[I32, I32], ret: I32, desc: "_setmode(i32, i32) -> i32" },
        _ => return None,
    })
}
