mod expr;
mod order;
mod pattern;
mod stmt;
mod vec_for;

use std::collections::{HashMap, HashSet};
use std::fmt;

use ks_sema::{
    parallel, Builtin, HirBlock, HirCallee, HirExpr, HirExprKind, HirFn, HirModule, HirParam, HirStmt, LangItem, ModuleError, Rest, Ty,
};
use ks_syntax::{BinOp, ParamConv, Span};

use crate::ir::*;
use crate::passes::alias;
use crate::passes::unproven::UnprovenAccess;
use crate::passes::regions::{self, RegionLocals};
use crate::passes::versioning::{version_loops, ForLoop};
use crate::passes::{bounds, lengths, par, suspend, Cx};

/// How many functions a thread takes at a time.
pub(crate) const GRAIN: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirLowerError {
    pub fn_name: String,
    pub reason: String,
}

impl fmt::Display for MirLowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MIR lowering `{}`: {}", self.fn_name, self.reason)
    }
}

impl std::error::Error for MirLowerError {}

/// Why a program has no MIR.
#[derive(Debug, Clone)]
pub enum MirError {
    /// The program is wrong.
    Program(Vec<ModuleError>),
    /// The compiler is.
    Internal(String),
}

impl From<MirLowerError> for MirError {
    fn from(e: MirLowerError) -> Self {
        MirError::Internal(e.to_string())
    }
}

/// `E0046`, or `E0048` for a division, for one of the accesses that `unproven_accesses` found.
fn unproven_error(hir: &HirModule, u: &UnprovenAccess) -> ModuleError {
    let why = match u.kind {
        "requires" => ", which this call requires",
        "call" => ", which this call needs",
        "divide" => ", which this division needs",
        _ => "",
    };
    // A loop ends at the length that a list had in front of it, which is written like the one it has now.
    let known: Vec<&str> = u.known.iter().map(String::as_str).filter(|k| u.missing.split(" and ").all(|m| m != *k)).collect();
    let mut hint = match (u.note, known.as_slice()) {
        // It says why, and what is known is only that the divisor is this sum.
        (None, _) if u.kind == "divide" && u.rewrite.is_some() => String::new(),
        (Some(note), []) => format!("{note}. "),
        (None, []) => "nothing is known here about these numbers. ".into(),
        (note, known) => {
            let note = note.map_or(String::new(), |n| format!("{n}. "));
            format!("{note}known here: `{}`. ", known.join("`, `"))
        }
    };
    if let Some(rewrite) = &u.rewrite {
        hint += &format!("{rewrite}. ");
    }
    hint += "Make sure of it with a loop bound, `if` or `assert`, or let this function require it";
    hint += match u.kind {
        "index" => ". If the index comes from data, `[checked i]` checks it when the program runs",
        "slice" => ". If the range comes from data, `[checked a..b]` checks it when the program runs",
        "divide" => ". If the divisor comes from data, `/ checked n` or `% checked n` checks it when the program runs",
        "simd" => ". If the index comes from data, `checked` in front of it checks it when the program runs",
        _ => ". If it comes from data, `checked` in front of the argument checks it when the program runs",
    };
    ModuleError {
        mod_idx: hir.functions[u.fn_id].mod_idx,
        code: if u.kind == "divide" { "E0048" } else { "E0046" },
        message: format!("cannot prove `{}`{why}", u.missing),
        hint: Some(hint),
        span: u.span,
        fixes: Vec::new(),
    }
}

/// The errors for `list`, in the order of the program. Without `accesses`, only for calls that
/// nothing checks. Instances of a generic function have the same ones.
pub fn unproven_errors(hir: &HirModule, list: &[UnprovenAccess], accesses: bool) -> Vec<ModuleError> {
    let wrong = |u: &&UnprovenAccess| !u.is_meant && (accesses || u.kind == "requires");
    let mut found: Vec<&UnprovenAccess> = list.iter().filter(wrong).collect();
    let place = |u: &UnprovenAccess| (hir.functions[u.fn_id].mod_idx, u.span.start, u.span.end);
    found.sort_by_key(|u| place(u));
    found.dedup_by(|a, b| place(a) == place(b) && a.missing == b.missing);
    found.into_iter().map(|u| unproven_error(hir, u)).collect()
}

/// What later passes need to know about a body besides the MIR.
struct Notes {
    /// The `for` loops over `usize`.
    loops: Vec<ForLoop>,
    regions: Vec<RegionLocals>,
}

/// Gives the body of a function that something else has lowered already.
pub type Made<'a> = &'a (dyn Fn(usize) -> Option<MirBody> + Sync);

/// The bodies of all functions.
fn lower_bodies(hir: &HirModule, made: Made<'_>, level: u8) -> Result<(Vec<MirBody>, Vec<Notes>), MirLowerError> {
    let lowered = {
        let cx = Cx { level, ..Cx::new(hir) };
        parallel::map(hir.functions.len(), GRAIN, |f| lower_fn(hir, cx, f, made)).into_iter().collect::<Result<Vec<_>, _>>()?
    };
    let (mut bodies, notes): (Vec<_>, Vec<_>) = lowered.into_iter().unzip();
    if level >= 16 {
        par::spread_constant_captures(&mut bodies);
    }
    Ok((bodies, notes))
}

pub fn lower_module(hir: &HirModule) -> Result<MirModule, MirError> {
    lower_module_with(hir, &|_| None)
}

/// The same with the bodies of `made`, where there is one. For `bench/mir`, until the KS compiler has its own code generation.
pub fn lower_module_with(hir: &HirModule, made: Made<'_>) -> Result<MirModule, MirError> {
    let (mut bodies, notes) = lower_bodies(hir, made, u8::MAX)?;
    let kept = lengths::kept(bodies.iter(), Cx::new(hir));
    let cx = Cx { kept: Some(&kept), ..Cx::new(hir) };
    let unproven = par::visit_in_order(&mut bodies, cx, &|body| {
        let mut unproven = Vec::new();
        if body.is_finished {
            return Ok(unproven);
        }
        // Std keeps its runtime checks.
        if hir.functions[body.fn_id].mod_idx.is_some() {
            crate::passes::unproven::unproven_accesses(hir, cx, body, &mut unproven);
        }
        version_loops(body, &notes[body.fn_id].loops, cx);
        match bounds::drop_checks(body, cx).first() {
            Some(call) if unproven.iter().all(|u| u.kind == "divide") => {
                Err(MirError::Internal(format!("`{}`: nothing proves `{}` for a call", body.name, call.requires.text)))
            }
            _ => Ok(unproven),
        }
    })?;
    let unproven = unproven.concat();
    let errors = unproven_errors(hir, &unproven, true);
    if !errors.is_empty() {
        return Err(MirError::Program(errors));
    }
    regions::keep_memory(&mut bodies, notes.iter().map(|n| n.regions.as_slice()), hir);
    let mut mir = module_of(hir, bodies);
    mir.suspends = suspend::suspends(&mir, hir, hir.task_fns.map(|t| t.group_wait)).map_err(MirError::Program)?;
    Ok(mir)
}

/// The module with these bodies, without what is known about waits.
fn module_of(hir: &HirModule, bodies: Vec<MirBody>) -> MirModule {
    let mut functions = Vec::with_capacity(hir.functions.len());
    for ((fn_id, f), mut body) in hir.functions.iter().enumerate().zip(bodies) {
        crate::passes::switches::merge_switches(&mut body);
        let param = |p: &HirParam| MirParam {
            conv: p.conv,
            name: p.name.clone(),
            ty: p.ty.clone(),
            noalias: false,
            readonly: false,
        };
        functions.push(MirFn {
            fn_id,
            name: f.name.clone(),
            mod_idx: f.mod_idx,
            span: f.span,
            is_test: f.is_test,
            export_name: f.export_name.clone(),
            is_c_abi: f.is_c_abi,
            has_shared_ref_param: f.has_shared_ref_param,
            relaxed: f.relaxed,
            is_cold: f.is_cold,
            noinline: hir.noinline_fns.contains(&fn_id),
            params: f.params.iter().map(param).collect(),
            ret_ty: f.ret_ty.clone(),
            body,
        });
    }
    let written = alias::written_params(&functions, hir.tables());
    for (f, written) in functions.iter_mut().zip(&written) {
        for (p, (noalias, readonly)) in alias::param_facts(f, written, hir.tables()).into_iter().enumerate() {
            f.params[p].noalias = noalias;
            f.params[p].readonly = readonly;
        }
    }
    let (lists, trades) = alias::exclusive_lists(&functions, hir.tables());
    for (f, lists) in functions.iter_mut().zip(lists) {
        f.body.exclusive_lists = lists;
    }
    MirModule {
        functions,
        structs: hir.structs.clone(),
        enums: hir.enums.clone(),
        closures: hir.closures.clone(),
        struct_drops: hir.struct_drops.clone(),
        enum_drops: hir.enum_drops.clone(),
        extern_fns: hir.extern_fns.clone(),
        link_libs: hir.link_libs.clone(),
        reference_checks: hir.reference_checks.clone(),
        multiversion_fns: hir.multiversion_fns.clone(),
        len_fns: hir.len_fns.clone(),
        requires: hir.requires.clone(),
        len_effects: hir.len_effects.clone(),
        bit_ops: hir.bit_ops.clone(),
        trades,
        suspends: Default::default(),
        task_fns: hir.task_fns,
        job_fns: hir.job_fns,
        cell_fns: hir.cell_fns,
        memory_fns: hir.memory_fns,
    }
}

/// What the passes find out about each function for its callers. For `bench/mir`.
pub struct CallerFacts {
    /// See `lengths::kept`.
    pub kept: std::collections::HashSet<(usize, usize)>,
    /// See `alias::written_params`.
    pub written: Vec<Vec<bool>>,
    pub trades: alias::Trades,
    /// Whether `trades` says something about the parameter: it has lists that nothing else reaches.
    pub has_lists: Vec<Vec<bool>>,
    pub waits: Vec<bool>,
    /// The function calls one that can come back to it.
    pub comes_back: Vec<bool>,
    /// `noalias` and `readonly` of each parameter, the lists that stay apart, and the locals of the parameters.
    pub params: Vec<Vec<(bool, bool)>>,
    pub lists: Vec<Vec<ExclusiveList>>,
    pub locals: Vec<Vec<LocalId>>,
}

pub fn caller_facts(hir: &HirModule, bodies: Vec<MirBody>) -> CallerFacts {
    let kept = lengths::kept(bodies.iter(), Cx::new(hir));
    let comes_back = regions::comes_back(&bodies, hir);
    let mir = module_of(hir, bodies);
    let has_lists = mir.functions.iter().map(|f| alias::params_with_lists(f, hir.tables())).collect();
    let params = mir.functions.iter().map(|f| f.params.iter().map(|p| (p.noalias, p.readonly)).collect()).collect();
    let lists = mir.functions.iter().map(|f| f.body.exclusive_lists.clone()).collect();
    let locals = mir.functions.iter().map(|f| f.body.params.clone()).collect();
    CallerFacts { params, lists, locals, has_lists, kept, written: alias::written_params(&mir.functions, hir.tables()), waits: suspend::waiting(&mir), trades: mir.trades, comes_back }
}

/// Which functions wait, where, and what lives across that, for these bodies. For `bench/mir`.
pub fn waits_of(hir: &HirModule, made: Made<'_>) -> Result<suspend::Suspends, MirError> {
    let (bodies, _) = lower_bodies(hir, made, u8::MAX)?;
    suspend::suspends(&module_of(hir, bodies), hir, hir.task_fns.map(|t| t.group_wait)).map_err(MirError::Program)
}

/// `lower_module` and `verify_module`; the error lists what the verifier found.
pub fn lower_and_verify(hir: &HirModule) -> Result<MirModule, MirError> {
    let mir = lower_module(hir)?;
    crate::verify::verify_module(&mir).map_err(|errs| {
        MirError::Internal(errs.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"))
    })?;
    Ok(mir)
}

/// The bodies, and for each the calls that miss something.
pub type Proven = (Vec<MirBody>, Vec<Vec<ks_syntax::Span>>);

/// All bodies as they are when the prover is done, before loops are copied. For `bench/mir`, like `lower_module_with`; see `Cx::level`.
pub fn proven_bodies(hir: &HirModule, made: Made<'_>, level: u8) -> Result<Proven, MirLowerError> {
    let (mut bodies, _) = lower_bodies(hir, made, level)?;
    let kept = lengths::kept(bodies.iter(), Cx::new(hir));
    let cx = Cx { kept: Some(&kept), level, ..Cx::new(hir) };
    let found = par::visit_in_order(&mut bodies, cx, &|body| {
        Ok::<_, MirLowerError>((body.fn_id, bounds::drop_checks(body, cx).into_iter().map(|u| u.span).collect()))
    })?;
    let mut unproven = vec![Vec::new(); bodies.len()];
    found.into_iter().for_each(|(id, spans)| unproven[id] = spans);
    Ok((bodies, unproven))
}

/// The time to lower these functions on one thread, without the prover. For `bench/mir`.
pub fn time_to_lower(hir: &HirModule, functions: &[usize]) -> std::time::Duration {
    let start = std::time::Instant::now();
    let cx = Cx::new(hir);
    let bodies: Vec<_> = functions.iter().map(|f| lower_fn(hir, cx, *f, &|_| None)).collect();
    let time = start.elapsed();
    drop(bodies);
    time
}

/// The least of seven times that the prover needs for each function, on one thread. For `bench/mir`, like `proven_bodies`.
pub fn time_to_prove(hir: &HirModule, made: Made<'_>, level: u8) -> Result<Vec<std::time::Duration>, MirLowerError> {
    let (bodies, _) = lower_bodies(hir, made, level)?;
    let kept = lengths::kept(bodies.iter(), Cx::new(hir));
    let cx = Cx { kept: Some(&kept), level, ..Cx::new(hir) };
    let once = |body: &MirBody| {
        let mut body = body.clone();
        let start = std::time::Instant::now();
        bounds::drop_checks(&mut body, cx);
        start.elapsed()
    };
    Ok(bodies.iter().map(|body| (0..7).map(|_| once(body)).min().unwrap_or_default()).collect())
}

/// Lowers one function. The rest needs all of them.
fn lower_fn(hir: &HirModule, cx: Cx<'_>, fn_id: usize, made: Made<'_>) -> Result<(MirBody, Notes), MirLowerError> {
    if let Some(mut body) = made(fn_id) {
        if !body.is_finished {
            crate::passes::run_passes(&mut body, cx);
        }
        return Ok((body, Notes { loops: Vec::new(), regions: Vec::new() }));
    }
    let f = &hir.functions[fn_id];
    let mut builder = MirBuilder::new(hir, fn_id, f);
    builder.lower_body(f)?;
    let loops = std::mem::take(&mut builder.for_loops);
    let flags = std::mem::take(&mut builder.drop_flags);
    let mut body = builder.finish();
    crate::passes::run_passes(&mut body, cx);
    let regions = regions::locals(&body, &flags, hir);
    Ok((body, Notes { loops, regions }))
}

/// The accesses that need a runtime check, before loops are copied to get rid of some, and the
/// calls that miss something. Without `std`, only those of the program.
pub fn unproven_accesses(hir: &HirModule, std: bool) -> Result<Vec<UnprovenAccess>, MirLowerError> {
    let (list, bodies) = prove_all(hir, std)?;
    // The compiler ends soon after this, and freeing them one by one takes a while.
    std::mem::forget(bodies);
    Ok(list)
}

/// All that `ksc check` needs: these accesses, and the errors about waits, which count if no access is one.
pub fn check(hir: &HirModule, std: bool) -> Result<(Vec<UnprovenAccess>, Vec<ModuleError>), MirLowerError> {
    let (list, bodies) = prove_all(hir, std)?;
    let mir = module_of(hir, bodies);
    let waits = suspend::suspends(&mir, hir, hir.task_fns.map(|t| t.group_wait)).err().unwrap_or_default();
    std::mem::forget(mir);
    Ok((list, waits))
}

fn prove_all(hir: &HirModule, std: bool) -> Result<(Vec<UnprovenAccess>, Vec<MirBody>), MirLowerError> {
    let (mut bodies, _) = lower_bodies(hir, &|_| None, u8::MAX)?;
    let kept = lengths::kept(bodies.iter(), Cx::new(hir));
    let cx = Cx { kept: Some(&kept), ..Cx::new(hir) };
    let out = par::visit_in_order(&mut bodies, cx, &|body| {
        let mut out = Vec::new();
        if std || hir.functions[body.fn_id].mod_idx.is_some() {
            crate::passes::unproven::unproven_accesses(hir, cx, body, &mut out);
        }
        Ok::<_, MirLowerError>(out)
    })?;
    Ok((out.concat(), bodies))
}

/// The errors of the prover for a program with `errors`: only for functions that reach none of
/// those, as nothing is known about what they do.
pub fn unproven_in_rest(rest: &Rest, errors: &[ModuleError]) -> Vec<ModuleError> {
    let hir = &rest.hir;
    let Ok((bodies, _)) = lower_bodies(hir, &|_| None, u8::MAX) else { return Vec::new() };
    let mut callers = vec![Vec::new(); hir.functions.len()];
    for body in &bodies {
        for block in &body.blocks {
            if let Some(TerminatorKind::Call { callee: MirCallee::Fn(id), .. }) = block.terminator.as_ref().map(|t| &t.kind) {
                callers[*id].push(body.fn_id);
            }
        }
    }
    let mut unknown = rest.failed.clone();
    let mut todo: Vec<usize> = (0..unknown.len()).filter(|&f| unknown[f]).collect();
    while let Some(f) = todo.pop() {
        for &caller in &callers[f] {
            if !std::mem::replace(&mut unknown[caller], true) {
                todo.push(caller);
            }
        }
    }
    let Ok(mut list) = unproven_accesses(hir, false) else { return Vec::new() };
    list.retain(|u| !unknown[u.fn_id]);
    let mut found = unproven_errors(hir, &list, true);
    // The body of a closure or `par for` is a function, and may need what is around it.
    let is_in = |(m, s): &(Option<usize>, Span), mod_idx: Option<usize>, at: Span| *m == mod_idx && s.start <= at.start && at.end <= s.end;
    let is_unknown = |w: &(Option<usize>, Span)| {
        let mut functions = hir.functions.iter().zip(&unknown);
        errors.iter().any(|e| is_in(w, e.mod_idx, e.span))
            || rest.failed_at.iter().any(|(m, at)| is_in(w, *m, *at))
            || functions.any(|(f, &unknown)| unknown && is_in(w, f.mod_idx, f.span))
    };
    found.retain(|e| !rest.written.iter().any(|w| is_in(w, e.mod_idx, e.span) && is_unknown(w)));
    found
}

struct LoopTarget {
    break_bb: BasicBlockId,
    continue_bb: BasicBlockId,
}

#[derive(Clone)]
enum MirCleanup<'a> {
    /// User local (`hir_local_id`, `mir_local_id`) dropped via its drop flag.
    DropLocal(usize, LocalId),
    /// Compiler temporary dropped via its drop flag if not moved out.
    DropTemp(LocalId),
    /// `bool`: whether the `defer` was written inside `@fast_math` (its body keeps that mode,
    /// whichever exit runs it).
    Defer(&'a HirBlock, bool),
    ErrDefer(&'a HirBlock, bool),
}

struct MirScopeFrame<'a> {
    is_loop_body: bool,
    cleanups: Vec<MirCleanup<'a>>,
}

struct MirBuilder<'a> {
    hir: &'a HirModule,
    fn_id: usize,
    fn_name: String,
    fn_span: Span,
    cur_ret_is_result: bool,
    params: Vec<LocalId>,
    locals: Vec<LocalDecl>,
    /// Maps HIR `local_id` -> MIR `LocalId`.
    hir_to_mir_local: Vec<LocalId>,
    /// Maps MIR local with `needs_drop` -> companion `Ty::Bool` drop-flag `LocalId`.
    drop_flags: HashMap<LocalId, LocalId>,
    blocks: Vec<BasicBlockData>,
    cur_bb: BasicBlockId,
    in_relaxed: bool,
    /// The next call writes its result to the return place. See `lower_to_return`.
    call_to_return: bool,
    loop_stack: Vec<LoopTarget>,
    scope_stack: Vec<MirScopeFrame<'a>>,
    /// The call each hidden place local gets its pointer from.
    place_calls: std::collections::HashMap<usize, *const HirExpr>,
    /// The `for` loops over `usize`, inner ones first, and how many of them are around `cur_bb`.
    for_loops: Vec<ForLoop>,
    usize_for_depth: u32,
    /// See `MirBody`.
    checked_indices: HashSet<LocalId>,
    wraps: HashSet<LocalId>,
    checked_ranges: HashSet<Span>,
    call_checks: HashMap<LocalId, CallCheck>,
}

impl<'a> MirBuilder<'a> {
    fn new(hir: &'a HirModule, fn_id: usize, f: &HirFn) -> Self {
        let mut locals = Vec::with_capacity(f.locals.len() + 1);
        // _0: return place
        locals.push(LocalDecl {
            ty: f.ret_ty.clone(),
            name: Some("_return".into()),
            mutable: true,
            conv: None,
            is_param_ptr: false,
            needs_drop: hir.ty_needs_drop(&f.ret_ty),
            span: f.span,
        });

        let mut hir_to_mir_local = vec![LocalId(0); f.locals.len()];
        let mut params = Vec::with_capacity(f.params.len());
        let mut is_param = vec![false; f.locals.len()];

        // _1..=_P: parameters in source order
        for p in &f.params {
            is_param[p.local_id] = true;
            let hloc = &f.locals[p.local_id];
            let mid = LocalId(locals.len() as u32);
            locals.push(LocalDecl {
                ty: p.ty.clone(),
                name: Some(p.name.clone()),
                mutable: hloc.mutable,
                conv: Some(p.conv),
                is_param_ptr: hloc.is_param_ptr,
                needs_drop: hloc.needs_drop,
                span: f.span,
            });
            hir_to_mir_local[p.local_id] = mid;
            params.push(mid);
        }

        // Remaining user locals
        for (hid, hloc) in f.locals.iter().enumerate() {
            if is_param[hid] {
                continue;
            }
            let mid = LocalId(locals.len() as u32);
            locals.push(LocalDecl {
                ty: hloc.ty.clone(),
                name: Some(hloc.name.clone()),
                mutable: hloc.mutable,
                conv: None,
                is_param_ptr: hloc.is_param_ptr,
                needs_drop: hloc.needs_drop,
                span: f.span,
            });
            hir_to_mir_local[hid] = mid;
        }

        let cur_ret_is_result = matches!(
            &f.ret_ty,
            Ty::Enum(eid) if hir.enums[*eid].lang == Some(LangItem::Result)
        );

        Self {
            hir,
            fn_id,
            fn_name: f.name.clone(),
            fn_span: f.span,
            cur_ret_is_result,
            params,
            locals,
            hir_to_mir_local,
            drop_flags: HashMap::new(),
            blocks: vec![BasicBlockData::new(false)],
            cur_bb: START_BLOCK,
            in_relaxed: f.relaxed,
            call_to_return: false,
            loop_stack: Vec::new(),
            scope_stack: Vec::new(),
            place_calls: std::collections::HashMap::new(),
            for_loops: Vec::new(),
            usize_for_depth: 0,
            checked_indices: HashSet::new(),
            wraps: HashSet::new(),
            checked_ranges: HashSet::new(),
            call_checks: HashMap::new(),
        }
    }

    fn finish(self) -> MirBody {
        MirBody {
            fn_id: self.fn_id,
            name: self.fn_name,
            params: self.params,
            locals: self.locals,
            blocks: self.blocks,
            exclusive_lists: Vec::new(),
            is_finished: false,
            proofs: Vec::new(),
            calls: Vec::new(),
            known: None,
            given: Vec::new(),
            nests: Vec::new(),
            checked_indices: self.checked_indices,
            wraps: self.wraps,
            checked_ranges: self.checked_ranges,
            call_checks: self.call_checks,
        }
    }

    /// True if the program has `checked` in front of `e`.
    fn is_checked(&self, e: &HirExpr) -> bool {
        !self.hir.checked.is_empty() && self.hir.checked.contains(&(self.hir.functions[self.fn_id].mod_idx, e.span))
    }

    /// Remembers that the access or division at `span` has a range, an index or a divisor with
    /// `checked` in front.
    fn mark_range(&mut self, span: Span, bounds: &[&HirExpr]) {
        if bounds.iter().any(|e| self.is_checked(e)) {
            self.checked_ranges.insert(span);
        }
    }

    fn unsupported(&self, msg: impl Into<String>) -> MirLowerError {
        MirLowerError {
            fn_name: self.fn_name.clone(),
            reason: msg.into(),
        }
    }

    fn new_block(&mut self, is_cleanup: bool) -> BasicBlockId {
        let id = BasicBlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlockData::new(is_cleanup));
        id
    }

    fn new_raw_temp(&mut self, ty: Ty, span: Span) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        let needs_drop = self.hir.ty_needs_drop(&ty);
        self.locals.push(LocalDecl {
            ty,
            name: None,
            mutable: true,
            conv: None,
            is_param_ptr: false,
            needs_drop,
            span,
        });
        id
    }

    fn new_temp(&mut self, ty: Ty, span: Span) -> LocalId {
        let id = self.new_raw_temp(ty, span);
        if self.locals[id.0 as usize].needs_drop {
            let flag = self.alloc_drop_flag(id, false, span);
            let _ = flag;
        }
        id
    }

    /// Allocates a `Ty::Bool` drop flag for `owner` and initializes it to `init` in `bb0` (if `init == false`
    /// or at function entry) or in `cur_bb`.
    fn alloc_drop_flag(&mut self, owner: LocalId, init: bool, span: Span) -> LocalId {
        let flag_id = LocalId(self.locals.len() as u32);
        let flag_name = self.locals[owner.0 as usize]
            .name
            .as_deref()
            .map(|n| format!("{n}.live"));
        self.locals.push(LocalDecl {
            ty: Ty::Bool,
            name: flag_name,
            mutable: true,
            conv: None,
            is_param_ptr: false,
            needs_drop: false,
            span,
        });
        self.drop_flags.insert(owner, flag_id);
        // Always initialize drop flags in `bb0` so they are defined along all CFG paths (even loops).
        let init_stmt = Statement {
            kind: StatementKind::Assign(
                Place::from_local(flag_id, Ty::Bool),
                Rvalue::Use(Operand::Const(MirConst::Bool(init))),
            ),
            span,
        };
        if self.cur_bb == START_BLOCK {
            self.blocks[START_BLOCK.0 as usize].statements.push(init_stmt);
        } else {
            self.blocks[START_BLOCK.0 as usize].statements.insert(0, init_stmt);
        }
        flag_id
    }

    fn set_drop_flag(&mut self, local: LocalId, live: bool, span: Span) {
        if let Some(&flag_id) = self.drop_flags.get(&local) {
            self.push_stmt(
                StatementKind::Assign(
                    Place::from_local(flag_id, Ty::Bool),
                    Rvalue::Use(Operand::Const(MirConst::Bool(live))),
                ),
                span,
            );
        }
    }

    /// Marks a temp local as live and schedules it to be dropped at the end of the current scope
    /// unless moved out before then.
    fn mark_temp_live(&mut self, temp_id: LocalId, span: Span) {
        if self.locals[temp_id.0 as usize].needs_drop {
            self.set_drop_flag(temp_id, true, span);
            if let Some(frame) = self.scope_stack.last_mut() {
                frame.cleanups.push(MirCleanup::DropTemp(temp_id));
            }
        }
    }

    /// Consumes an operand into an owning destination, clearing any temp drop flag so ownership
    /// transfers without double-dropping.
    fn consume_operand(&mut self, op: Operand, span: Span) -> Operand {
        if let Operand::Move(ref p) = op
            && p.projection.is_empty()
        {
            self.set_drop_flag(p.local, false, span);
        }
        op
    }

    fn is_terminated(&self) -> bool {
        self.blocks[self.cur_bb.0 as usize].terminator.is_some()
    }

    fn push_stmt(&mut self, kind: StatementKind, span: Span) {
        self.blocks[self.cur_bb.0 as usize]
            .statements
            .push(Statement { kind, span });
    }

    fn terminate(&mut self, kind: TerminatorKind, span: Span) {
        let bb = &mut self.blocks[self.cur_bb.0 as usize];
        debug_assert!(bb.terminator.is_none(), "double terminator on bb{}", self.cur_bb.0);
        bb.terminator = Some(Terminator { kind, span });
    }

    fn mir_local(&self, hir_id: usize) -> LocalId {
        self.hir_to_mir_local[hir_id]
    }

    fn operand_for_temp(&self, place: Place) -> Operand {
        if self.hir.ty_needs_drop(&place.ty) {
            Operand::Move(place)
        } else {
            Operand::Copy(place)
        }
    }

    fn lower_body(&mut self, f: &'a HirFn) -> Result<(), MirLowerError> {

        // Allocate drop flags for Sink params (live = true) and user locals (live = false).
        let mut root_cleanups = Vec::new();
        let param_convs: HashMap<usize, ParamConv> =
            f.params.iter().map(|p| (p.local_id, p.conv)).collect();
        for (hid, hloc) in f.locals.iter().enumerate() {
            if !hloc.needs_drop {
                continue;
            }
            let mid = self.mir_local(hid);
            if let Some(&conv) = param_convs.get(&hid) {
                if conv == ParamConv::Sink {
                    self.alloc_drop_flag(mid, true, f.span);
                    root_cleanups.push(MirCleanup::DropLocal(hid, mid));
                }
            } else if !hloc.is_param_ptr {
                self.alloc_drop_flag(mid, false, f.span);
            }
        }

        self.scope_stack.push(MirScopeFrame {
            is_loop_body: false,
            cleanups: root_cleanups,
        });

        let val = self.lower_block_inner(&f.body, false, true, true)?;
        if !self.is_terminated() {
            let err_cond = if self.cur_ret_is_result {
                Some(self.emit_return_place_is_err(f.span))
            } else {
                None
            };
            self.emit_cleanups_from(0, err_cond, &f.body.partial_drops, f.span)?;
        }
        self.scope_stack.pop();

        if !self.is_terminated() {
            if let Some(op) = val {
                let consumed = self.consume_operand(op, f.span);
                let ret_place = Place::from_local(RETURN_PLACE, f.ret_ty.clone());
                self.push_stmt(
                    StatementKind::Assign(ret_place, Rvalue::Use(consumed)),
                    f.span,
                );
            } else if f.ret_ty == Ty::Unit {
                let ret_place = Place::from_local(RETURN_PLACE, Ty::Unit);
                self.push_stmt(
                    StatementKind::Assign(ret_place, Rvalue::Use(Operand::Const(MirConst::Unit))),
                    f.span,
                );
            }
            self.terminate(TerminatorKind::Return, f.span);
        }
        Ok(())
    }

    fn emit_return_place_is_err(&mut self, span: Span) -> Operand {
        let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
        let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
        let tag_tmp = self.new_raw_temp(Ty::I32, span);
        let tag_place = Place::from_local(tag_tmp, Ty::I32);
        self.push_stmt(
            StatementKind::Assign(tag_place.clone(), Rvalue::Discriminant(ret_place)),
            span,
        );
        let eq_tmp = self.new_raw_temp(Ty::Bool, span);
        let eq_place = Place::from_local(eq_tmp, Ty::Bool);
        self.push_stmt(
            StatementKind::Assign(
                eq_place.clone(),
                Rvalue::BinaryOp {
                    op: BinOp::Eq,
                    lhs: Operand::Copy(tag_place),
                    rhs: Operand::Const(MirConst::Int { val: 1, ty: Ty::I32 }),
                    relaxed: false,
                    nonzero: None,
                },
            ),
            span,
        );
        Operand::Copy(eq_place)
    }

    fn emit_drop_place_uncond(&mut self, place: Place, span: Span) {
        if !self.hir.ty_needs_drop(&place.ty) {
            return;
        }
        let next_bb = self.new_block(false);
        self.terminate(
            TerminatorKind::Drop {
                place,
                target: next_bb,
            },
            span,
        );
        self.cur_bb = next_bb;
    }

    fn emit_drop_place_excluding(
        &mut self,
        place: &Place,
        moved_paths: &[&[usize]],
        span: Span,
    ) {
        if moved_paths.is_empty() {
            self.emit_drop_place_uncond(place.clone(), span);
            return;
        }
        if moved_paths.iter().any(|p| p.is_empty()) {
            return;
        }
        if !self.hir.ty_needs_drop(&place.ty) {
            return;
        }
        let fields: Option<(Vec<Ty>, fn(usize) -> PlaceElem)> = match &place.ty {
            Ty::Struct(sid) => {
                let types = self.hir.structs[*sid].fields.iter().map(|(_, t)| t.clone());
                Some((types.collect(), PlaceElem::Field))
            }
            Ty::Tuple(types) => Some((types.clone(), PlaceElem::TupleIndex)),
            _ => None,
        };
        if let Some((types, elem)) = fields {
            for (fi, fty) in types.into_iter().enumerate() {
                let sub_moved: Vec<&[usize]> = moved_paths
                    .iter()
                    .filter(|p| p[0] == fi)
                    .map(|p| &p[1..])
                    .collect();
                if sub_moved.iter().any(|p| p.is_empty()) || !self.hir.ty_needs_drop(&fty) {
                    continue;
                }
                let mut fplace = place.clone();
                fplace.projection.push(elem(fi));
                fplace.ty = fty;
                if sub_moved.is_empty() {
                    self.emit_drop_place_uncond(fplace, span);
                } else {
                    self.emit_drop_place_excluding(&fplace, &sub_moved, span);
                }
            }
        } else {
            self.emit_drop_place_uncond(place.clone(), span);
        }
    }

    fn emit_drop_local_if_live(
        &mut self,
        local: LocalId,
        moved_paths: &[Vec<usize>],
        span: Span,
    ) {
        let Some(&flag_id) = self.drop_flags.get(&local) else {
            return;
        };
        let ty = self.locals[local.0 as usize].ty.clone();
        if !self.hir.ty_needs_drop(&ty) {
            return;
        }
        let do_bb = self.new_block(true);
        let done_bb = self.new_block(false);
        self.terminate(
            TerminatorKind::SwitchInt {
                discr: Operand::Copy(Place::from_local(flag_id, Ty::Bool)),
                targets: vec![(1, do_bb)],
                otherwise: done_bb,
                cold_targets: Vec::new(),
            },
            span,
        );

        self.cur_bb = do_bb;
        self.set_drop_flag(local, false, span);
        let place = Place::from_local(local, ty);
        if moved_paths.is_empty() {
            self.emit_drop_place_uncond(place, span);
        } else {
            let refs: Vec<&[usize]> = moved_paths.iter().map(|p| p.as_slice()).collect();
            self.emit_drop_place_excluding(&place, &refs, span);
        }
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Goto { target: done_bb }, span);
        }
        self.cur_bb = done_bb;
    }

    fn emit_cleanups_from(
        &mut self,
        from_depth: usize,
        err_cond: Option<Operand>,
        partial_drops: &[(usize, Vec<Vec<usize>>)],
        span: Span,
    ) -> Result<(), MirLowerError> {
        let top = self.scope_stack.len();
        let mut items: Vec<MirCleanup<'a>> = Vec::new();
        for depth in (from_depth..top).rev() {
            for item in self.scope_stack[depth].cleanups.iter().rev() {
                items.push(item.clone());
            }
        }
        for item in items {
            if self.is_terminated() {
                break;
            }
            match item {
                MirCleanup::DropLocal(hir_id, mir_id) => {
                    if let Some((_, moved_paths)) =
                        partial_drops.iter().find(|(lid, _)| *lid == hir_id)
                    {
                        self.emit_drop_local_if_live(mir_id, moved_paths, span);
                    } else {
                        self.emit_drop_local_if_live(mir_id, &[], span);
                    }
                }
                MirCleanup::DropTemp(tmp_id) => {
                    self.emit_drop_local_if_live(tmp_id, &[], span);
                }
                MirCleanup::Defer(block, relaxed) => {
                    self.lower_deferred_block(block, relaxed)?;
                }
                MirCleanup::ErrDefer(block, relaxed) => {
                    if let Some(ref cond) = err_cond {
                        if matches!(cond, Operand::Const(MirConst::Bool(true))) {
                            self.lower_deferred_block(block, relaxed)?;
                        } else {
                            let run_bb = self.new_block(true);
                            let skip_bb = self.new_block(false);
                            self.terminate(
                                TerminatorKind::SwitchInt {
                                    discr: cond.clone(),
                                    targets: vec![(1, run_bb)],
                                    otherwise: skip_bb,
                                    cold_targets: vec![run_bb],
                                },
                                span,
                            );
                            self.cur_bb = run_bb;
                            self.lower_deferred_block(block, relaxed)?;
                            if !self.is_terminated() {
                                self.terminate(TerminatorKind::Goto { target: skip_bb }, span);
                            }
                            self.cur_bb = skip_bb;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn lower_deferred_block(
        &mut self,
        block: &'a HirBlock,
        relaxed: bool,
    ) -> Result<(), MirLowerError> {
        let prev = std::mem::replace(&mut self.in_relaxed, relaxed);
        let res = self.lower_block_inner(block, false, false, false);
        self.in_relaxed = prev;
        res.map(|_| ())
    }

    fn nearest_loop_scope_depth(&self) -> usize {
        for (i, frame) in self.scope_stack.iter().enumerate().rev() {
            if frame.is_loop_body {
                return i;
            }
        }
        0
    }
}

fn block_has_cold_path(block: &HirBlock) -> bool {
    block.stmts.iter().any(|s| match s {
        HirStmt::Expr(e) | HirStmt::Let { value: e, .. } | HirStmt::Assign { value: e, .. } => {
            expr_has_cold_path(e)
        }
        _ => false,
    }) || block.tail.as_deref().is_some_and(expr_has_cold_path)
}

fn expr_has_cold_path(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::Call {
            callee: HirCallee::Builtin(Builtin::ColdPath),
            ..
        } => true,
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_has_cold_path(b),
        _ => false,
    }
}

