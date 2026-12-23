mod addresses;
mod closures;
mod comptime_eval;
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
mod reference;
mod regions;
mod requires;
mod soa;
mod stmts;
mod traits;
mod vec_for;

use std::collections::{HashMap, HashSet};

use ks_syntax::{Fix, Module, ParamConv, Span};

use crate::hir::*;

pub use self::modules::SourceModule;
pub use self::prelude::{prelude_files, prelude_source};
use self::modules::PRELUDE_MOD;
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

pub(super) fn err(message: impl Into<String>, span: Span) -> SemaError {
    let message = message.into();
    let (code, mut hint) = classify_sema_error(&message);
    if code == "E0006" && message.contains("[let ") {
        hint = Some("`let T` is an element that stays in its container; to get a value of your own, take it out with `match` and copy it: `Some(x) => Some(x.copy())`".into());
    } else if code == "E0006" && (message.contains("(let ") || message.contains(", let ")) {
        hint = Some("`let T` is an element that stays in its container; use the parts of the tuple, or make a new tuple with a copy: `(p.0, p.1.copy())`".into());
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
    } else if msg.contains("undefined variable") {
        ("E0003", Some("check the spelling or declare the binding with `let` / `var`".into()))
    } else if msg.contains("undefined function") || msg.contains("unknown method") {
        ("E0004", Some("check the name, receiver type, or `use` imports".into()))
    } else if msg.contains("unknown type") || msg.contains("unknown trait") || msg.contains("unknown struct") || msg.contains("unknown enum") {
        ("E0005", Some("import the type/trait with `use` or check its spelling".into()))
    } else if msg.contains("duplicate ") {
        ("E0007", Some("rename one of the duplicate definitions".into()))
    } else if msg.contains("cannot mutate immutable") || msg.contains("cannot pass immutable") || msg.contains("cannot call mutating method") || msg.contains("cannot capture immutable") {
        ("E0008", Some("declare the binding with `var` instead of `let`".into()))
    } else if msg.contains("parameter is `inout`") {
        ("E0009", Some("prefix the argument with `&` at the call site".into()))
    } else if msg.contains("parameter is `move`") {
        ("E0009", Some("prefix the argument with `move` (or pass `x.copy()`)".into()))
    } else if msg.contains("unexpected `&`") {
        ("E0009", Some("remove `&` from this argument".into()))
    } else if msg.contains("exclusivity violation") && msg.contains("a closure this call can run") {
        ("E0040", Some("use the value through the closure or through the argument, not both: drop it from the closure and pass it in as a parameter, copy it first with `.copy()`, or make two separate calls".into()))
    } else if msg.contains(": it borrows from `") || msg.contains("this loop iterates over a view of") {
        ("E0041", Some("make the view again after the change, finish using it before the change, or copy the data out first".into()))
    } else if msg.contains("exclusivity violation") {
        ("E0010", Some("pass distinct variables or copy one argument first with `.copy()`".into()))
    } else if msg.contains("implements `Drop`") {
        ("E0011", Some("types implementing `Drop` cannot be partially moved; move the whole struct or call `.copy()` on the field".into()))
    } else if msg.contains("partially move") {
        ("E0011", Some("move the whole struct or call `.copy()` on the field instead of moving a field on only some paths".into()))
    } else if msg.contains("use of moved") || msg.contains("use of partially moved") || msg.contains("cannot move out of borrowed") || msg.contains("cannot assign to field of moved") {
        ("E0011", Some("call `.copy()` before moving, or re-assign the `var` (or moved field) before reusing it".into()))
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
    } else if msg.contains("inside `defer`") || msg.contains("`errdefer`") {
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
    } else if msg.contains("`@derive`") {
        ("E0028", Some("supported `@derive` traits on `type`/`enum` are `Eq`, `Ord`, `Hash`, `Show`, `Debug`, `Copyable`".into()))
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
    /// Stack of `partial_moved` snapshots taken at entry to enclosing loops.
    loop_entry_partial: Vec<Vec<HashSet<Vec<usize>>>>,
    /// The closure literal checked next is started exactly once, as a thread or a task.
    starts_once: bool,
    /// The closure literal checked next must not change its captured values.
    freezes_captures: bool,
    /// This is the body of such a closure, so it may move captured values out.
    may_move_captures: bool,
    moved_captures: bool,
    /// This is `main`, a test, or a closure in one.
    may_make_io: bool,
    /// For each loop around the current statement: whether a `break` leaves it.
    loop_breaks: Vec<bool>,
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
}

/// Single-module entry point (backwards compatible with existing tests).
pub fn check_module(module: &Module) -> Result<HirModule, SemaError> {
    let wrapped = [SourceModule {
        name: "main".into(),
        ast: module.clone(),
    }];
    check_modules(&wrapped).map_err(|e| SemaError {
        code: e.code,
        message: e.message,
        hint: e.hint,
        span: e.span,
        fixes: e.fixes,
    })
}

/// Wall-clock timings for semantic analysis phases (populated only when requested).
#[derive(Debug, Default, Clone, Copy)]
pub struct SemaTimings {
    pub semantic_check: std::time::Duration,
    pub monomorphization: std::time::Duration,
}

/// Multi-file entry point: `modules[0]` is the root module, `modules[1..]` are imported modules.
pub fn check_modules(modules: &[SourceModule]) -> Result<HirModule, ModuleError> {
    check_modules_inner(modules, None)
}

/// Same as [`check_modules`], also recording wall-clock phase timings.
pub fn check_modules_timed(
    modules: &[SourceModule],
) -> Result<(HirModule, SemaTimings), ModuleError> {
    let mut timings = SemaTimings::default();
    let hir = check_modules_inner(modules, Some(&mut timings))?;
    Ok((hir, timings))
}

fn check_modules_inner(
    modules: &[SourceModule],
    timings: Option<&mut SemaTimings>,
) -> Result<HirModule, ModuleError> {
    let t_sema = timings.as_ref().map(|_| std::time::Instant::now());
    let prelude_src = prelude::prelude_source();
    let prelude_mod = ks_syntax::parse(&prelude_src)
        .expect("internal error: failed to parse builtin prelude");
    let stubs = std::cell::OnceCell::new();
    let mut mono = MonoContext::new();

    let to_mod_err = |mod_id: usize, e: SemaError| ModuleError {
        mod_idx: if mod_id == PRELUDE_MOD {
            None
        } else {
            Some(mod_id - 1)
        },
        code: e.code,
        message: e.message,
        hint: e.hint,
        span: e.span,
        fixes: e.fixes,
    };

    // Expand `@derive(...)` attributes into AST `impl` blocks before registration.
    let mut expanded_mods: Vec<SourceModule> = Vec::with_capacity(modules.len());
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        let mut expanded_ast =
            crate::derive::expand_derives(&sm.ast).map_err(|e| to_mod_err(mid, e))?;
        io_params::expand_io_params(&mut expanded_ast);
        expanded_mods.push(SourceModule {
            name: sm.name.clone(),
            ast: expanded_ast,
        });
    }
    let modules = &expanded_mods;

    // Pass 1: register top-level items in prelude (mod 0) and user modules (1..=N).
    items::register_module_items(&mut mono, PRELUDE_MOD, "prelude".into(), &prelude_mod)
        .map_err(|e| to_mod_err(PRELUDE_MOD, e))?;
    mono.check_lang_items().map_err(|e| to_mod_err(PRELUDE_MOD, e))?;

    let mut name_to_mod: HashMap<String, usize> = HashMap::new();
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        name_to_mod.insert(sm.name.clone(), mid);
        items::register_module_items(&mut mono, mid, sm.name.clone(), &sm.ast)
            .map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 2: resolve `use` imports and check item visibility.
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        items::resolve_module_imports(&mut mono, mid, &sm.ast, &name_to_mod)
            .map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 3: register impl blocks (inherent and `impl Trait for Type`, enforcing coherence & orphan rule).
    items::register_module_impls(&mut mono, PRELUDE_MOD, &prelude_mod)
        .map_err(|e| to_mod_err(PRELUDE_MOD, e))?;
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        items::register_module_impls(&mut mono, mid, &sm.ast).map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 3.5: evaluate module-level `comptime let` constants and `comptime { ... }` blocks.
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        items::eval_module_comptimes(&mut mono, mid, &sm.ast).map_err(|e| to_mod_err(mid, e))?;
    }

    // Pass 4: seed concrete roots from all user modules.
    for (idx, sm) in modules.iter().enumerate() {
        let mid = idx + 1;
        items::seed_concrete_roots(&mut mono, mid, &sm.ast).map_err(|e| to_mod_err(mid, e))?;
    }

    // Validate `@reference(...)` equivalence checks and collect root-module checks.
    let reference_checks = reference::resolve_reference_checks(&mut mono)?;

    // Pass 5: drain the monomorphization worklist, instantiating `Drop.drop` impls
    // for all reachable structs/enums until a fixpoint is reached.
    let t_mono = timings.as_ref().map(|_| std::time::Instant::now());
    let mut struct_drops: Vec<Option<usize>> = Vec::new();
    let mut enum_drops: Vec<Option<usize>> = Vec::new();
    let drop_trait_key = mono.lang_key(LangItem::Drop);

    loop {
        comptime_eval::drain_worklist(&mut mono)?;

        // Instantiate `Drop.drop` for any newly created concrete structs and enums.
        let mut added_drop = false;
        while struct_drops.len() < mono.structs.len() {
            let sid = struct_drops.len();
            let ty = Ty::Struct(sid);
            let span = Span::new(0, 0);
            let drop_fid = mono
                .instantiate_trait_method(&drop_trait_key, &ty, "drop", Vec::new(), span)
                .map_err(|e| to_mod_err(mono.struct_origin[sid].0, e))?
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
                .map_err(|e| to_mod_err(mono.enum_origin[eid].0, e))?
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

    requires::check_marked_args(&mono)?;
    generic_bodies::check_generic_bodies(&mut mono, modules, &stubs)?;

    let mut functions: Vec<HirFn> = mono
        .functions
        .into_iter()
        .map(|f| f.expect("monomorphized function body missing"))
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

    Ok(HirModule {
        structs: mono.structs,
        enums: mono.enums,
        functions,
        extern_fns: mono.extern_fns,
        link_libs: mono.link_libs,
        closures: mono.closures,
        struct_drops,
        enum_drops,
        uses_par_pool: mono.uses_par_pool,
        reference_checks,
        multiversion_fns: mono.multiversion_fns,
        len_fns: mono.len_fns,
        noinline_fns: mono.noinline_fns,
        checked: mono.checked,
        requires: mono.requires,
        len_effects: mono.len_effects,
        bit_ops: mono.bit_ops,
    })
}
