mod access_text;
mod addresses;
mod arg_names;
mod bound_calls;
mod cancel;
mod closures;
mod comptime_eval;
mod copies;
mod ctors;
mod exprs;
mod fmt;
mod generic_bodies;
mod intrinsics;
mod io_params;
mod items;
mod loans;
mod methods;
mod modules;
mod mono;
mod moves;
mod par;
mod patterns;
mod places;
mod prelude;
mod recover;
mod reference;
mod regions;
mod requires;
mod soa;
mod same;
mod signatures;
mod silent;
mod sizes;
mod similar;
#[cfg(test)]
mod std_test;
mod stmts;
mod tables;
mod traits;
mod vec_for;

use std::collections::{HashMap, HashSet};

use ks_syntax::{Fix, Item, Module, ParamConv, Span};

use crate::hir::*;

pub use self::modules::SourceModule;
pub use self::prelude::{prelude_files, prelude_source};
pub use self::similar::name_suggestion;
pub(crate) use self::io_params::expand_items as expand_std_io;
pub(crate) use self::modules::{OF_STD, PRELUDE_MOD};
pub use self::modules::{std_module_names, std_path};
use self::mono::MonoContext;

#[derive(Debug, Clone)]
pub struct SemaError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    pub fixes: Vec<Fix>,
}

#[derive(Debug, Clone)]
pub struct ModuleError {
    /// Index into the user `SourceModule` slice (`None` if originating in the prelude).
    pub mod_idx: Option<usize>,
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    pub fixes: Vec<Fix>,
}

impl ModuleError {
    /// `e` in module `mod_id`, where its places have to be: see `MonoContext::at_declaration`.
    pub(super) fn new(mod_id: usize, e: SemaError) -> Self {
        debug_assert!(
            mod_id == modules::PRELUDE_MOD
                || !e.fixes.iter().flat_map(|f| &f.edits).map(|edit| edit.span).chain([e.span]).any(crate::std_index::is_in_std),
            "an error in a file of the program has a place in std: {e:?}"
        );
        Self { mod_idx: mod_id.checked_sub(1), code: e.code, message: e.message, hint: e.hint, span: e.span, fixes: e.fixes }
    }
}

pub(super) fn err(message: impl Into<String>, span: Span) -> SemaError {
    let message = message.into();
    let (code, mut hint) = classify_sema_error(&message);
    if code == "E0006" && message.contains("[let ") {
        hint = Some("`let T` is an element that stays in its container; to get a value of your own, take it out with `match` and copy it: `Some(x) => Some(x.clone())`".into());
    } else if code == "E0006" && (message.contains("(let ") || message.contains(", let ")) {
        hint = Some("`let T` is an element that stays in its container; use the parts of the tuple, or make a new tuple with a copy: `(p.0, p.1.clone())`".into());
    }
    SemaError {
        code,
        message,
        hint,
        span,
        fixes: Vec::new(),
    }
}

pub(super) fn err_with_fix(message: impl Into<String>, span: Span, fix: Fix) -> SemaError {
    let mut e = err(message, span);
    e.fixes.push(fix);
    e
}

fn classify_sema_error(msg: &str) -> (&'static str, Option<String>) {
    if msg.contains("region escape:") || msg.contains("cannot allocate type with `Drop` in a region") {
        ("E0035", Some("keep region-allocated values and views inside their `region` block, copy out plain values, and use `Pool[T]` for types with `Drop`".into()))
    } else if msg.contains("par for error:") {
        ("E0034", Some("write only to disjoint indices (`out[i]` or `out[i * stride + j]`), use `reduce(+: init)` for reductions, or use `Atomic*`/`Mutex[T]`".into()))
    } else if msg.contains("data-race error:") || msg.contains("not `Sendable`") || msg.contains("not `Sync`") {
        ("E0033", Some("use `move` captures of `Sendable` values for `thread_spawn`, or share via `Mutex[T]`, `RwLock[T]`, or `Atomic*` inside `thread_scope`/`task_group`".into()))
    } else if msg == "undefined variable `env`" {
        ("E0003", Some("the arguments of the program are `io.args()`, with `let io = BlockingIo.new()`".into()))
    } else if msg.contains("undefined variable") {
        ("E0003", Some("check the spelling or declare the binding with `let` / `var`".into()))
    } else if msg.contains("undefined function") || msg.contains("unknown method") {
        ("E0004", Some("check the name, receiver type, or `use` imports".into()))
    } else if msg == "unknown trait `Copyable`" {
        ("E0005", Some("in KS-Lang this is `Clone`".into()))
    } else if msg.contains("unknown type") || msg.contains("unknown trait") || msg.contains("unknown struct") || msg.contains("unknown enum") {
        ("E0005", Some("import the type/trait with `use` or check its spelling".into()))
    } else if msg.contains("duplicate ") {
        ("E0007", Some("rename one of the duplicate definitions".into()))
    } else if msg.contains("cannot mutate immutable") || msg.contains("cannot pass immutable") || msg.contains("cannot call mutating method") || msg.contains("cannot capture immutable") {
        ("E0008", Some("declare the binding with `var` instead of `let`; a parameter has to be `inout`".into()))
    } else if msg.contains("parameter is `inout`") {
        ("E0009", Some("prefix the argument with `&` at the call site".into()))
    } else if msg.contains("parameter is `move`") {
        ("E0009", Some("prefix the argument with `move` (or pass `x.clone()`)".into()))
    } else if msg.contains("unexpected `&`") {
        ("E0009", Some("remove `&` from this argument".into()))
    } else if msg.contains("exclusivity violation") && msg.contains("a closure this call can run") {
        ("E0040", Some("use the value through the closure or through the argument, not both: drop it from the closure and pass it in as a parameter, copy it first with `.clone()`, or make two separate calls".into()))
    } else if msg.contains(": it borrows from `") || msg.contains("this loop iterates over a view of") {
        ("E0041", Some("make the view again after the change, finish using it before the change, or copy the data out first".into()))
    } else if msg.contains("exclusivity violation") {
        ("E0010", Some("pass distinct variables or copy one argument first with `.clone()`".into()))
    } else if msg.contains("implements `Drop`") {
        ("E0011", Some("types implementing `Drop` cannot be partially moved; move the whole struct or call `.clone()` on the field".into()))
    } else if msg.contains("partially move") {
        ("E0011", Some("move the whole struct or call `.clone()` on the field instead of moving a field on only some paths".into()))
    } else if msg.contains("use of moved") || msg.contains("use of partially moved") || msg.contains("cannot move out of borrowed") || msg.contains("cannot assign to field of moved") {
        ("E0011", Some("call `.clone()` before moving, or re-assign the `var` (or moved field) before reusing it".into()))
    } else if msg.contains("non-exhaustive `match`") {
        ("E0012", Some("add arms for the missing cases or a catch-all `_ => ...` arm".into()))
    } else if msg.contains("must be qualified as") {
        ("E0013", Some("prefix user enum variants with their enum name (`Enum.Variant`)".into()))
    } else if msg.contains("cannot infer type") || msg.contains("type argument(s)") {
        ("E0014", Some("specify explicit type arguments in brackets, e.g. `f[i64](...)`".into()))
    } else if msg.contains("does not implement trait") {
        ("E0015", Some("add `impl Trait for Type { ... }` for this type".into()))
    } else if msg.contains("missing required method") || msg.contains("missing associated type") || msg.contains("not a member of trait") || msg.contains("has no associated type") || msg.contains("has convention") {
        ("E0016", Some("check the trait definition and implement all required methods and associated types".into()))
    } else if msg.contains("conflicting implementations") {
        ("E0017", Some("keep at most one `impl Trait for Type` per `(Trait, Type)` pair".into()))
    } else if msg.contains("orphan rule violation") {
        ("E0018", Some("define either the trait or a local wrapper `type` in the current package".into()))
    } else if msg.contains("`?`") {
        ("E0019", Some("use `?` only on `Option`/`Result` inside a function returning a matching `Option`/`Result`".into()))
    } else if msg.contains("cannot find module") || msg.contains("no item `") || msg.contains("no function `") || msg.contains("no type `") || msg.contains("no trait `") || msg.contains("unknown module") {
        ("E0020", Some("verify the `.ks` file path and exported item name".into()))
    } else if msg.contains("is private") {
        ("E0021", Some("mark the item or method with `pub` in its defining module".into()))
    } else if msg.contains("cannot call `.to_") || msg.contains("cannot call `.try_to_") || msg.contains("cannot call `.wrapping_to_") || msg.contains("cannot call `.truncated_to_") || msg.contains("cannot apply unary") || msg.contains("is not implemented for") || msg.contains("cannot index type") || msg.contains("cannot slice type") || msg.contains("arithmetic operator") || msg.contains("compound assignment") {
        ("E0022", Some("use a numeric type or implement the corresponding operator trait".into()))
    } else if (msg.contains("inside `defer`") || msg.contains("`errdefer`")) && !msg.starts_with("comptime error:") {
        ("E0023", Some("keep `defer`/`errdefer` blocks free of `return`, `?`, `break`, and `continue`".into()))
    } else if msg.contains("second-class") {
        ("E0024", Some("use an owned type such as `List[T]` or `String` when storing in fields or returning".into()))
    } else if msg.contains("`Drop.drop`") || msg.contains("compiler intrinsic") {
        ("E0025", Some("let scope exit call `Drop.drop` automatically; do not call internal intrinsics from user code".into()))
    } else if msg.contains("unsafe operation:") {
        ("E0031", Some("wrap the call or raw pointer operation in an `unsafe { ... }` block or mark the enclosing function `unsafe fn`".into()))
    } else if msg.contains("`@soa`") {
        ("E0037", Some("`@soa` is supported on non-`@c`, non-empty `type` structs; `@soa` `List[T]` stores one array per field and does not support contiguous slice/pointer views".into()))
    } else if msg.contains("conflicting extern declaration") {
        ("E0038", Some("match the existing or compiler runtime C ABI signature for this symbol".into()))
    } else if msg.contains("FFI error:") || msg.contains("`@c`") || msg.contains("`@export`") || msg.contains("`@link`") {
        ("E0032", Some("use C-ABI-compatible types (`*T`, primitives, `@c` structs by `*S`, `extern \"C\" fn(...)`), and pass `Str`/`Bytes`/`Slice` via `.as_ptr()` and `.len()`".into()))
    } else if msg.contains("requires a type annotation in KS-Lang") {
        ("E0039", Some("KS-Lang does not infer closure parameter types without an expected function type; write `fn(x: T) -> R => ...`".into()))
    } else if msg.contains("type mismatch: expected") {
        // Before the next line: the types of a mismatch can be `Box[fn(..)]`.
        ("E0006", None)
    } else if msg.contains("closure") || msg.contains("Box[fn") {
        ("E0026", Some("capture outer variables with `move` for escaping `Box[fn(..)]` closures, or add parameter type annotations".into()))
    } else if msg.contains("format string") || msg.contains("format placeholder") || msg.contains("format specifier") || msg.contains("format precision") || msg.contains("format argument") {
        ("E0027", Some("ensure placeholder types implement `Show` (or `Debug` for `:?`), integer types for `:x`/`:X`/`:b`, and float types for `:.N`".into()))
    } else if msg.starts_with("unknown `@derive` trait `Copyable`") {
        ("E0028", Some("in KS-Lang this is `Clone`".into()))
    } else if msg.contains("`@derive`") {
        ("E0028", Some("supported `@derive` traits on `type`/`enum` are `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Clone`".into()))
    } else if msg.contains("comptime evaluation limit exceeded") {
        ("E0030", Some("check for infinite loops or unbounded recursion inside `comptime` code".into()))
    } else if msg.contains("comptime error") || msg.contains("comptime assertion") || msg.contains("compile_error") || msg.contains("comptime parameter") || msg.contains("comptime generic") {
        ("E0029", Some("ensure all values used at comptime are compile-time constants and do not perform I/O or heap allocation".into()))
    } else {
        ("E0006", None)
    }
}

#[derive(Clone)]
struct FnSig {
    params: Vec<(ParamConv, Ty)>,
    ret_ty: Ty,
}

const PAR_KERNEL_BODY: usize = usize::MAX;

struct FnChecker<'a, 'm> {
    mono: &'m mut MonoContext<'a>,
    mod_id: usize,
    subst: &'m HashMap<String, Ty>,
    ret_ty: Ty,
    in_defer: bool,
    in_unsafe: bool,
    in_relaxed: bool,
    in_runtime_branch: bool,
    locals: Vec<HirLocal>,
    moved: Vec<bool>,
    /// Per-local set of moved field-index paths (e.g. `[0]` for `p.a`, `[0, 1]` for `p.a.b`).
    /// Empty for locals with no partial field moves.
    partial_moved: Vec<HashSet<Vec<usize>>>,
    /// The loops around the current statement.
    loops: Vec<moves::LoopFrame>,
    /// Locals that an earlier iteration of a loop around the current statement may have moved.
    moved_by_loop: HashSet<usize>,
    /// What the `defer`s of the blocks around move when these end.
    moved_in_defer: Vec<usize>,
    /// Locals, and fields of locals, that moved without a `move` in the source.
    moved_unmarked: HashSet<(usize, Vec<usize>)>,
    /// The closure literal checked next is started exactly once, as a thread or a task.
    starts_once: bool,
    /// The closure literal checked next must not change its captured values.
    freezes_captures: bool,
    /// This is `main`, a test, or a closure in one.
    may_make_io: bool,
    borrowed: Vec<bool>,
    /// How many `region` blocks are around the current statement, and around each local.
    region_depth: usize,
    local_decl_region: Vec<usize>,
    local_decl_scope: Vec<usize>,
    /// A `region` opens in this body or in a closure in it.
    opens_region: bool,
    /// This is the body of a user's `Drop.drop`, or a closure in it: no `Io` may be used.
    in_drop: bool,
    /// `BlockingIo.new()` is called in this body or in a closure in it.
    makes_io: bool,
    /// Locals that hold a value made with `.addr()`.
    address_locals: HashSet<usize>,
    scopes: Vec<HashMap<String, usize>>,
    capture_map: HashMap<String, closures::CaptureBinding>,
    /// Keeps local ids of nested bodies apart in `CaptureRoot`: 0 for a function,
    /// `PAR_KERNEL_BODY` for a `par for` kernel, `closure_id + 1` for a closure.
    body_id: usize,
    /// Virtual SoA element bindings from `for p in ps` / `ps.iter()` / `m.with_mut`:
    /// maps `local_id -> (list_place, idx_local, is_mut)`.
    soa_elem_bindings: HashMap<usize, (HirPlace, usize, bool)>,
    /// Virtual SoA mutable-element iterator bindings from `for m in ps.iter_mut()`:
    /// maps `local_id -> (list_place, idx_local)`.
    soa_mut_iter_bindings: HashMap<usize, (HirPlace, usize)>,
    /// The closure on an element of an `@soa` list whose body is checked in place.
    in_place: Option<methods::soa::InPlace>,
    /// The current statement looked up a name whose declaration failed.
    uses_broken: std::cell::Cell<bool>,
    /// The locals of such names.
    broken: HashSet<usize>,
    /// Locals whose moves say nothing any more: there was an error about one, or a new value failed.
    forgiven: HashSet<usize>,
    /// For each local, whether something looked it up, other than an assignment to it.
    read: Vec<std::cell::Cell<bool>>,
    /// Locals that were assigned after their declaration, while nothing had read them.
    assigned: HashSet<usize>,
    /// A branch was left out because its condition is known at compile time.
    skips_branch: bool,
    /// Nothing gets to the current statement. What has moved is no error there: see `moves.rs`.
    gone: bool,
    /// This is one copy of a generic body, or of the default body of a trait method.
    varies: bool,
}

/// Single-module entry point (backwards compatible with existing tests).
pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let wrapped = [SourceModule {
        name: "main".into(),
        ast: module.clone(),
    }];
    check_modules(&wrapped).map_err(|failure| {
        let e = failure.errors.into_iter().next().expect("a failure has an error");
        SemaError { code: e.code, message: e.message, hint: e.hint, span: e.span, fixes: e.fixes }
    })
}

/// Why a program has no HIR.
#[derive(Debug, Clone)]
pub struct Failure {
    /// Every mistake that was found, once, in the order of the source.
    pub errors: Vec<ModuleError>,
    /// The functions without an error, for the checks that need MIR.
    pub rest: Option<Box<Rest>>,
}

#[derive(Debug, Clone)]
pub struct Rest {
    /// The functions in `failed` never return here.
    pub hir: HirModule,
    /// For each function, if it has an error.
    pub failed: Vec<bool>,
    /// The bodies with an error, with their module.
    pub failed_at: Vec<(Option<usize>, Span)>,
    /// The functions in the source, with their module. Those of `hir` may be a part of one.
    pub written: Vec<(Option<usize>, Span)>,
}

/// Puts errors in the order of the source, and leaves out a second one at the same place.
pub fn sort_errors(errors: &mut Vec<ModuleError>) {
    if errors.iter().any(|e| e.mod_idx.is_some()) {
        // An error inside std says little next to those in the program.
        errors.retain(|e| e.mod_idx.is_some());
    }
    errors.sort_by_key(|e| (e.mod_idx, e.span.start, e.span.end));
    errors.dedup_by_key(|e| (e.mod_idx, e.span.start, e.span.end));
}

/// Wall-clock timings for semantic analysis phases (populated only when requested).
#[derive(Debug, Default, Clone, Copy)]
pub struct SemaTimings {
    pub semantic_check: std::time::Duration,
    pub monomorphization: std::time::Duration,
}

/// Multi-file entry point: `modules[0]` is the root module, `modules[1..]` are imported modules.
pub fn check_modules(modules: &[SourceModule]) -> Result<HirModule, Failure> {
    check_modules_inner(modules, None)
}

/// Same as [`check_modules`], also recording wall-clock phase timings.
pub fn check_modules_timed(
    modules: &[SourceModule],
) -> Result<(HirModule, SemaTimings), Failure> {
    let mut timings = SemaTimings::default();
    let hir = check_modules_inner(modules, Some(&mut timings))?;
    Ok((hir, timings))
}

/// The same check, but what a generic body or type does wrong is said about its type parameters, also if a use of it fails
/// too: `bench/sema` compares that with the checker in `compiler/`, which checks each generic body once.
pub fn check_modules_by_bounds(modules: &[SourceModule]) -> Result<HirModule, Failure> {
    match check_program(modules, None, Default::default(), ByBounds::First) {
        Checked::Found(found) => check_twice(modules, None, Some(found)),
        _ => unreachable!("it ends with what it found"),
    }
}

/// The same check, which also fills `Origins::accesses`.
pub fn check_modules_with_accesses(modules: &[SourceModule]) -> Result<HirModule, Failure> {
    let mut calls = bound_calls::BoundCalls::default();
    loop {
        match check_program(modules, None, calls, ByBounds::Listed) {
            Checked::Done(result) => return *result,
            Checked::Again(found) => calls = found,
            Checked::Found(_) => unreachable!("only for `First`"),
        }
    }
}

fn check_modules_inner(
    modules: &[SourceModule],
    timings: Option<&mut SemaTimings>,
) -> Result<HirModule, Failure> {
    check_twice(modules, timings, None)
}

fn check_twice(modules: &[SourceModule], mut timings: Option<&mut SemaTimings>, found: Option<FoundByBounds>) -> Result<HirModule, Failure> {
    let by = || found.clone().map_or(ByBounds::Last, ByBounds::Known);
    match check_program(modules, timings.as_deref_mut(), Default::default(), by()) {
        Checked::Done(result) => *result,
        Checked::Again(calls) => match check_program(modules, timings, calls, by()) {
            Checked::Done(result) => *result,
            _ => unreachable!("only the first check notes calls"),
        },
        Checked::Found(_) => unreachable!("only for `First`"),
    }
}

enum Checked {
    Done(Box<Result<HirModule, Failure>>),
    /// See `bound_calls`.
    Again(bound_calls::BoundCalls),
    Found(FoundByBounds),
}

/// When generic bodies are checked with stand-ins.
enum ByBounds {
    /// Behind the uses, and only those without an error from one.
    Last,
    /// All of them, and nothing else is of interest.
    First,
    Known(FoundByBounds),
    /// Like `Last`, for a program that is right.
    Listed,
}

/// The errors with stand-ins, and the bodies that have some.
#[derive(Clone, Default)]
struct FoundByBounds {
    errors: Vec<ModuleError>,
    bodies: HashSet<(usize, usize)>,
    said_lent: HashSet<(usize, String, usize)>,
}

fn check_program(
    modules: &[SourceModule],
    timings: Option<&mut SemaTimings>,
    calls: bound_calls::BoundCalls,
    by_bounds: ByBounds,
) -> Checked {
    let t_sema = timings.as_ref().map(|_| std::time::Instant::now());
    let stubs = std::cell::OnceCell::new();
    let mut mono = MonoContext::new();
    mono.bound_calls = calls;
    mono.access_texts = matches!(by_bounds, ByBounds::Listed).then(HashMap::new);
    if let ByBounds::Known(found) = &by_bounds {
        mono.failed_bodies.clone_from(&found.bodies);
        mono.said_lent.clone_from(&found.said_lent);
    }

    // Expand `@derive(...)` attributes into AST `impl` blocks before registration.
    let mut expanded_mods: Vec<SourceModule> = Vec::with_capacity(modules.len());
    for (idx, sm) in modules.iter().enumerate() {
        let (mut ast, errors) = crate::derive::expand_derives(&sm.ast);
        for (item, e) in errors {
            mono.record(idx + 1, e);
            items::mark_broken(&mut mono, &sm.ast.items[item]);
        }
        io_params::expand_io_params(&mut ast);
        expanded_mods.push(SourceModule { name: sm.name.clone(), ast });
    }
    let modules = &expanded_mods;

    // Pass 1: register top-level items in user modules (1..=N). Those of std, module 0, are found
    // when something asks for them.
    mono.mod_scopes.push(modules::ModScope::new("prelude".into()));

    let mut name_to_mod: HashMap<String, usize> = HashMap::new();
    for (idx, sm) in modules.iter().enumerate() {
        name_to_mod.insert(sm.name.clone(), idx + 1);
        mono.mod_scopes.push(modules::ModScope { use_at: modules::use_at(&sm.ast), ..modules::ModScope::new(sm.name.clone()) });
        each_item(&mut mono, idx + 1, sm, items::register_module_items);
    }

    // Pass 2: resolve `use` imports and check item visibility.
    for (idx, sm) in modules.iter().enumerate() {
        items::check_brought_in_once(&mut mono, idx + 1, &sm.ast.items);
        each_item(&mut mono, idx + 1, sm, |mono, mod_id, item| items::resolve_module_imports(mono, mod_id, item, &name_to_mod));
    }

    // Pass 3: register impl blocks (inherent and `impl Trait for Type`, enforcing coherence & orphan rule).
    for (idx, sm) in modules.iter().enumerate() {
        each_item(&mut mono, idx + 1, sm, items::register_module_impls);
    }

    // Before a constant can call a method, and again for those with a constant in a type.
    let by_constant: Vec<_> = modules.iter().enumerate().map(|(idx, sm)| mono.check_signatures(idx + 1, &sm.ast.items, None)).collect();

    for (idx, sm) in modules.iter().enumerate() {
        each_item(&mut mono, idx + 1, sm, |mono, mod_id, items| items.iter().try_for_each(|item| mono.check_derived_copy(mod_id, item)));
    }

    // Pass 3.5: evaluate module-level `comptime let` constants and `comptime { ... }` blocks.
    for (idx, sm) in modules.iter().enumerate() {
        each_item(&mut mono, idx + 1, sm, items::eval_module_comptimes);
    }
    for (idx, (sm, methods)) in modules.iter().zip(&by_constant).enumerate() {
        if !methods.is_empty() {
            mono.check_signatures(idx + 1, &sm.ast.items, Some(methods));
        }
    }
    let all_declared = mono.broken_names.is_empty();

    // Pass 4: seed concrete roots from all user modules.
    for (idx, sm) in modules.iter().enumerate() {
        each_item(&mut mono, idx + 1, sm, items::seed_concrete_roots);
    }

    // Validate `@reference(...)` equivalence checks and collect root-module checks.
    let reference_checks = reference::resolve_reference_checks(&mut mono);

    // Pass 5: drain the monomorphization worklist, instantiating `Drop.drop` impls
    // for all reachable structs/enums until a fixpoint is reached.
    let t_mono = timings.as_ref().map(|_| std::time::Instant::now());
    let mut struct_drops: Vec<Option<usize>> = Vec::new();
    let mut enum_drops: Vec<Option<usize>> = Vec::new();
    let drop_trait_key = mono.lang_key(LangItem::Drop);
    if let Err(e) = mono.need_memory_fns() {
        mono.record(0, e);
    }

    loop {
        // The errors are in `mono`.
        let _ = comptime_eval::drain_worklist(&mut mono);

        // Instantiate `Drop.drop` for any newly created concrete structs and enums.
        let mut added_drop = false;
        while struct_drops.len() < mono.structs.len() {
            let sid = struct_drops.len();
            let ty = Ty::Struct(sid);
            let span = Span::new(0, 0);
            let drop_fid = mono
                .instantiate_trait_method(&drop_trait_key, &ty, "drop", Vec::new(), span)
                .unwrap_or_else(|e| {
                    mono.record(mono.struct_origin[sid].0, e);
                    None
                })
                .map(|(fid, _)| fid);
            if drop_fid.is_some() {
                added_drop = true;
            }
            struct_drops.push(drop_fid);
        }
        while enum_drops.len() < mono.enums.len() {
            let eid = enum_drops.len();
            let ty = Ty::Enum(eid);
            let span = Span::new(0, 0);
            let drop_fid = mono
                .instantiate_trait_method(&drop_trait_key, &ty, "drop", Vec::new(), span)
                .unwrap_or_else(|e| {
                    mono.record(mono.enum_origin[eid].0, e);
                    None
                })
                .map(|(fid, _)| fid);
            if drop_fid.is_some() {
                added_drop = true;
            }
            enum_drops.push(drop_fid);
        }
        if !added_drop && mono.worklist.is_empty() {
            break;
        }
    }

    let marked = requires::check_marked_args(&mono);
    mono.errors.extend(marked);
    // The bounds of a generic body may name what is not declared. The signatures of traits are checked anyway.
    let numbered: Vec<_> = modules.iter().enumerate().map(|(idx, sm)| (idx + 1, &sm.ast)).collect();
    let access_texts = mono.access_texts.take().unwrap_or_default();
    match by_bounds {
        ByBounds::Last | ByBounds::Listed => {
            let found = generic_bodies::check_generic_bodies(&mut mono, &numbered, &stubs, all_declared, false);
            mono.extend_errors(found);
        }
        ByBounds::First => {
            mono.failed_bodies.clear();
            mono.said_lent.clear();
            let errors = generic_bodies::check_generic_bodies(&mut mono, &numbered, &stubs, all_declared, true);
            return Checked::Found(FoundByBounds { errors, bodies: mono.failed_bodies, said_lent: mono.said_lent });
        }
        ByBounds::Known(found) => {
            // The first of two errors at one place stays.
            let of_uses = std::mem::take(&mut mono.errors);
            mono.extend_errors(found.errors);
            mono.errors.extend(of_uses);
            if all_declared {
                // The calls of bodies are compared in the first check only.
                let _ = generic_bodies::check_generic_bodies(&mut mono, &numbered, &stubs, all_declared, false);
            }
        }
    }
    if all_declared {
        let wrong = mono.bound_calls.wrong();
        if !wrong.is_empty() {
            return Checked::Again(bound_calls::BoundCalls::with(wrong));
        }
    }
    mono.errors.retain(|e| !e.code.is_empty());

    let mut errors = std::mem::take(&mut mono.errors);
    let failed_at = std::mem::take(&mut mono.failed_at);
    let failed: Vec<bool> = mono.functions.iter().map(Option::is_none).collect();
    if errors.is_empty() && (mono.failed || failed.contains(&true)) {
        // Never accepts a program after a failed check, and never rejects one without an error.
        errors.push(mono.hidden.take().unwrap_or_else(|| ModuleError {
            mod_idx: Some(0),
            code: "E0001",
            message: "internal error: this program failed a check that gave no error".into(),
            hint: Some("this is a bug in the compiler; please report the program".into()),
            span: Span::new(0, 0),
            fixes: Vec::new(),
        }));
    }
    let types_are_whole = mono.broken_structs.is_empty() && mono.broken_enums.is_empty() && all_declared;
    let mut functions: Vec<HirFn> = std::mem::take(&mut mono.functions)
        .into_iter()
        .enumerate()
        .map(|(id, f)| f.unwrap_or_else(|| without_body(id, &mono.fn_sigs[id])))
        .collect();
    for fid in &mono.c_abi_fns {
        if let Some(f) = functions.get_mut(*fid) {
            f.is_c_abi = true;
        }
    }

    if let (Some(t), Some(ts), Some(tm)) = (timings, t_sema, t_mono) {
        let now = std::time::Instant::now();
        t.semantic_check = tm.saturating_duration_since(ts);
        t.monomorphization = now.saturating_duration_since(tm);
    }

    let hir = HirModule {
        structs: mono.structs,
        enums: mono.enums,
        functions,
        extern_fns: mono.extern_fns,
        link_libs: mono.link_libs,
        closures: mono.closures,
        struct_drops,
        enum_drops,
        job_fns: mono.job_fns,
        cell_fns: mono.cell_fns,
        memory_fns: mono.memory_fns,
        cancels: mono.cancels,
        reference_checks,
        multiversion_fns: mono.multiversion_fns,
        len_fns: mono.len_fns,
        region_fns: mono.region_fns,
        task_fns: mono.task_fns,
        noinline_fns: mono.noinline_fns,
        checked: mono.checked,
        requires: mono.requires,
        len_effects: mono.len_effects,
        bit_ops: mono.bit_ops,
        origins: Origins {
            structs: mono.struct_origin,
            enums: mono.enum_origin,
            functions: mono.fn_insts,
            trait_methods: mono.trait_methods,
            constants: mono.comptime_consts,
            accesses: access_texts,
        },
    };
    if errors.is_empty() {
        return Checked::Done(Box::new(Ok(hir)));
    }
    sort_errors(&mut errors);
    let written = recover::written_functions(modules);
    recover::keep_first_of_each_mistake(&mut errors, &written);
    let rest = types_are_whole.then(|| Box::new(Rest { hir, failed, failed_at, written }));
    Checked::Done(Box::new(Err(Failure { errors, rest })))
}

/// Runs `check` for each item of the module, and records the errors.
fn each_item<'a>(
    mono: &mut MonoContext<'a>,
    mod_id: usize,
    module: &'a SourceModule,
    check: impl Fn(&mut MonoContext<'a>, usize, &'a [Item]) -> Result<(), SemaError>,
) {
    for item in &module.ast.items {
        if let Err(e) = check(mono, mod_id, std::slice::from_ref(item)) {
            mono.record(mod_id, e);
            items::mark_broken(mono, item);
        }
    }
}

/// Stands for a function with an error. It never returns.
fn without_body(id: usize, sig: &FnSig) -> HirFn {
    let block = |stmts| HirBlock { stmts, tail: None, ty: Ty::Unit, partial_drops: Vec::new() };
    let mut body = block(vec![HirStmt::Loop { body: block(Vec::new()), breaks: false, span: Span::new(0, 0) }]);
    let ret_ty = if sig.ret_ty == Ty::Never { Ty::Unit } else { sig.ret_ty.clone() };
    body.ty = ret_ty.clone();
    let name = |i: usize| format!("_{i}");
    let param = |(i, (conv, ty)): (usize, &(ParamConv, Ty))| HirParam { conv: *conv, name: name(i), ty: ty.clone(), local_id: i };
    let local = |(i, (conv, ty)): (usize, &(ParamConv, Ty))| HirLocal {
        name: name(i),
        ty: ty.clone(),
        mutable: *conv != ParamConv::Let,
        is_param_ptr: *conv == ParamConv::Inout || ty.is_aggregate(),
        needs_drop: false,
    };
    HirFn {
        name: format!("__failed_{id}"),
        mod_idx: None,
        span: Span::new(0, 0),
        is_test: false,
        export_name: None,
        is_c_abi: false,
        has_shared_ref_param: false,
        relaxed: false,
        is_cold: false,
        params: sig.params.iter().enumerate().map(param).collect(),
        ret_ty,
        locals: sig.params.iter().enumerate().map(local).collect(),
        body,
    }
}
