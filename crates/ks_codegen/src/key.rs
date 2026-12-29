//! What the object of a part depends on, as a hash. Two parts with the same key have the same object.
//!
//! The key covers all that code generation can reach from the functions with a body in the part: those
//! bodies, the signatures of the functions they name, the types, and the options of the build. Each
//! type of MIR is taken apart here without `..`, so that a new field cannot be forgotten. What code
//! generation asks for and the key does not have is noted in `Cover`, and that object is not kept.
//!
//! Functions and types are numbered in the order in which the key meets them, and what they are follows
//! the first time. Their numbers in the program change when something is added before them. Of a place in
//! the source only the line and column count, as the program names no more of it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::mem::discriminant;

use ks_mir::*;
use ks_syntax::{BinOp, ParamConv, Span, UnaryOp};
use sha2::{Digest, Sha256};

use crate::parts::Plan;
use crate::{Build, Pgo, TargetCpu};

pub(crate) type Id = [u8; 32];

/// The functions that a key covers.
pub(crate) struct Cover {
    /// Those with their signature.
    named: HashSet<usize>,
    /// Those with their body.
    made: HashSet<usize>,
    /// One that code generation asked for and that is in neither.
    missed: Cell<Option<usize>>,
}

impl Cover {
    /// Code generation uses the function, and makes its body here if `made`.
    pub(crate) fn uses(&self, f: usize, made: bool) {
        if !self.named.contains(&f) || made && !self.made.contains(&f) {
            self.missed.set(Some(f));
        }
    }

    pub(crate) fn missed(&self) -> Option<usize> {
        self.missed.get()
    }
}

/// The key of a part, or `None` if its object cannot be kept. `machine` is the CPU and its features,
/// and `compiler` stands for all that the compiler does.
pub(crate) fn key(build: &Build<'_>, machine: &(String, String), compiler: &Id, plan: &Plan, p: usize) -> Option<(Id, Cover)> {
    // `with_ir` and `collect_timings` do not change the object, and `why_slow` has no parts.
    let Build {
        mir, module_name, with_ir: _, test_mode, count_allocs, sort_dispatch, collect_timings: _, debug, why_slow: _, target_cpu, source_files, overflow, pgo, facts: _,
    } = *build;
    let part = &plan.parts[p];
    let made: HashSet<usize> = part.functions.iter().chain(&part.copies).chain(&part.waiting).copied().collect();
    let is_entry = plan.main == p;
    // These reach further than the plan says: clones of closures for other CPUs, and the inputs of `@reference`.
    let has_clones = target_cpu != TargetCpu::Native && mir.multiversion_fns.iter().any(|m| made.contains(&m.fn_id));
    let has_checks = test_mode && is_entry && !mir.reference_checks.is_empty();
    // This makes code from what the prover knows, which is not in the key.
    let checks_proofs = std::env::var_os("KSC_CHECK_PROOFS").is_some_and(|v| !v.is_empty());
    if has_clones || has_checks || checks_proofs {
        return None;
    }

    let mut k = Key { build, plan, part: p, file: None, numbers: HashMap::new(), unread: Vec::with_capacity(BUFFER * 2), sha: Sha256::new() };
    compiler.hash(&mut k);
    machine.hash(&mut k);
    crate::lower::has_versions(mir, target_cpu).hash(&mut k);
    // All variables of the compiler, but for those that are about where objects are kept.
    let mut variables: Vec<_> = std::env::vars_os().filter(|(name, _)| name.to_string_lossy().to_uppercase().starts_with("KSC_")).collect();
    variables.retain(|(name, _)| !crate::store::VARIABLES.contains(&name.to_string_lossy().to_uppercase().as_str()));
    variables.sort();
    variables.hash(&mut k);
    (module_name, test_mode, count_allocs, sort_dispatch, is_entry).hash(&mut k);
    (discriminant(&debug), discriminant(&target_cpu), discriminant(&overflow)).hash(&mut k);
    discriminant(pgo).hash(&mut k);
    match pgo {
        Pgo::Off => {}
        // It is in the object.
        Pgo::Train(name) => name.hash(&mut k),
        Pgo::Use(profile) => profile.id.hash(&mut k),
    }
    if debug != crate::DebugInfoLevel::None {
        source_files.iter().for_each(|(path, _)| path.hash(&mut k));
    }

    // `len_fns`, `len_effects`, `bit_ops`, `requires` and `trades` are for the prover and its check, and `link_libs` for the linker.
    let MirModule {
        functions, structs: _, enums: _, closures: _, struct_drops: _, enum_drops: _, extern_fns, link_libs: _, reference_checks: _,
        multiversion_fns: _, len_fns: _, len_effects: _, bit_ops: _, requires: _, trades: _, suspends: _, task_fns, job_fns, cell_fns, memory_fns,
    } = mir;
    extern_fns.key(&mut k);
    // Every module declares those that C code of the program calls.
    for f in functions.iter().filter(|f| f.export_name.as_ref().is_some_and(|name| extern_fns.iter().any(|e| e.name == *name))) {
        k.function(f.fn_id);
    }
    k.end();
    if let Some(TaskFns { block_on, group_new, group_wait }) = *task_fns {
        [block_on, group_new, group_wait].into_iter().for_each(|f| k.function(f));
    }
    k.end();
    if let Some(JobFns { par_for, par_reduce, group_new, task_new, task_start }) = *job_fns {
        [par_for, par_reduce, group_new, task_new, task_start].into_iter().for_each(|f| k.function(f));
    }
    k.end();
    if let Some(CellFns { new, done, give }) = *cell_fns {
        [new, done, give].into_iter().for_each(|f| k.function(f));
    }
    k.end();
    if let Some(MemoryFns { alloc, alloc_zeroed, realloc, dealloc }) = *memory_fns {
        [alloc, alloc_zeroed, realloc, dealloc].into_iter().for_each(|f| k.function(f));
    }
    k.end();
    if is_entry {
        let main = functions.iter().rposition(|f| f.name == "main").filter(|_| !test_mode);
        let tests = functions.iter().filter(|f| test_mode && f.is_test).map(|f| f.fn_id);
        main.into_iter().chain(tests).for_each(|f| k.function(f));
        k.end();
    }
    for functions in [&part.waiting, &part.functions, &part.copies] {
        for &f in functions {
            k.function(f);
            k.body(f);
        }
        k.end();
    }
    k.flush();
    let named = k.numbers.keys().filter(|(what, _)| *what == What::Function).map(|(_, f)| *f).collect();
    Some((k.sha.finalize().into(), Cover { named, made, missed: Cell::new(None) }))
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum What {
    Function,
    Struct,
    Enum,
    Closure,
}

const BUFFER: usize = 1 << 16;

struct Key<'a> {
    build: &'a Build<'a>,
    plan: &'a Plan,
    part: usize,
    /// The module of the function whose body is read.
    file: Option<usize>,
    /// The functions and types in the key so far.
    numbers: HashMap<(What, usize), usize>,
    unread: Vec<u8>,
    sha: Sha256,
}

/// So that what is only data goes into the key with `#[derive(Hash)]`.
impl Hasher for Key<'_> {
    fn write(&mut self, bytes: &[u8]) {
        self.unread.extend_from_slice(bytes);
        if self.unread.len() >= BUFFER {
            self.flush();
        }
    }

    fn finish(&self) -> u64 {
        unreachable!("the key is longer")
    }
}

impl Key<'_> {
    fn flush(&mut self) {
        self.sha.update(&self.unread);
        self.unread.clear();
    }

    /// Ends a list without a length.
    fn end(&mut self) {
        usize::MAX.hash(self);
    }

    /// Adds the number of a function or type. True if it is new, so that what it is must follow.
    fn is_new(&mut self, what: What, id: usize) -> bool {
        let next = self.numbers.len();
        let number = *self.numbers.entry((what, id)).or_insert(next);
        number.hash(self);
        number == next
    }

    /// A function that the part names: what code generation needs to call it.
    fn function(&mut self, id: usize) {
        if !self.is_new(What::Function, id) {
            return;
        }
        let build = self.build;
        // The span and the module are only of interest with the body.
        let MirFn {
            fn_id: _, name, mod_idx, span: _, is_test, export_name, is_c_abi, has_shared_ref_param, relaxed, is_cold, noinline, params, ret_ty, body: _,
        } = &build.mir.functions[id];
        (name, mod_idx.is_some(), is_test, export_name, is_c_abi, has_shared_ref_param).hash(self);
        (relaxed, is_cold, noinline).hash(self);
        params.key(self);
        ret_ty.key(self);
        build.facts.call_key(id, self);
        build.mir.suspends.get(id).is_some().hash(self);
        (self.plan.symbols.get(&id), self.plan.part_of[id] == Some(self.part), self.plan.part_of[id].is_some()).hash(self);
    }

    fn body(&mut self, id: usize) {
        let build = self.build;
        let f = &build.mir.functions[id];
        self.file = f.mod_idx;
        f.mod_idx.and_then(|i| build.source_files.get(i)).map(|(path, _)| path).hash(self);
        f.span.key(self);
        build.facts.key(id, self);
        // The rest is what the prover needs, and `KSC_CHECK_PROOFS`, which keeps no objects.
        let MirBody {
            fn_id: _, name, params, locals, blocks, exclusive_lists, is_finished: _, proofs, calls: _, known: _, given: _, nests: _, checked_indices: _, wraps, checked_ranges: _,
            call_checks: _,
        } = &f.body;
        name.hash(self);
        params.key(self);
        locals.key(self);
        blocks.key(self);
        exclusive_lists.key(self);
        // All that code generation asks a proof.
        proofs.len().hash(self);
        proofs.iter().for_each(|p| (p.is_deep(), p.is_positive()).hash(self));
        let mut wraps: Vec<LocalId> = wraps.iter().copied().collect();
        wraps.sort_unstable();
        wraps.hash(self);
        build.mir.suspends.get(id).key(self);
    }

    fn struct_(&mut self, id: usize) {
        if self.is_new(What::Struct, id) {
            let mir = self.build.mir;
            // `shown` is for messages, and has the number of a closure in it.
            let MirStruct { name, shown: _, fields, is_repr_c, is_soa, soa_elem, align, lang, flags } = &mir.structs[id];
            (name, is_repr_c, is_soa, align, lang, flags).hash(self);
            fields.key(self);
            soa_elem.is_some().hash(self);
            soa_elem.iter().for_each(|&s| self.struct_(s));
            self.drop_fn(mir.struct_drops.get(id).copied().flatten());
        }
    }

    fn enum_(&mut self, id: usize) {
        if self.is_new(What::Enum, id) {
            let mir = self.build.mir;
            let MirEnum { name, shown: _, lang, variants } = &mir.enums[id];
            (name, lang, variants.len()).hash(self);
            for MirVariant { name, fields } in variants {
                name.hash(self);
                fields.key(self);
            }
            self.drop_fn(mir.enum_drops.get(id).copied().flatten());
        }
    }

    fn drop_fn(&mut self, f: Option<usize>) {
        f.is_some().hash(self);
        f.into_iter().for_each(|f| self.function(f));
    }

    fn closure(&mut self, id: usize) {
        if self.is_new(What::Closure, id) {
            let MirClosure { env_struct_id, call_fn_id, params, ret_ty, is_non_escaping, is_frozen, holds_str, makes_io, copied: _ } = &self.build.mir.closures[id];
            (is_non_escaping, is_frozen, holds_str, makes_io).hash(self);
            self.struct_(*env_struct_id);
            self.function(*call_fn_id);
            params.key(self);
            ret_ty.key(self);
        }
    }
}

trait Keyed {
    fn key(&self, k: &mut Key<'_>);
}

impl<T: Keyed + ?Sized> Keyed for &T {
    fn key(&self, k: &mut Key<'_>) {
        (**self).key(k);
    }
}

impl<T: Keyed> Keyed for Box<T> {
    fn key(&self, k: &mut Key<'_>) {
        (**self).key(k);
    }
}

impl<T: Keyed> Keyed for Vec<T> {
    fn key(&self, k: &mut Key<'_>) {
        self.len().hash(k);
        self.iter().for_each(|x| x.key(k));
    }
}

impl<T: Keyed> Keyed for Option<T> {
    fn key(&self, k: &mut Key<'_>) {
        self.is_some().hash(k);
        self.iter().for_each(|x| x.key(k));
    }
}

impl<A: Keyed, B: Keyed> Keyed for (A, B) {
    fn key(&self, k: &mut Key<'_>) {
        self.0.key(k);
        self.1.key(k);
    }
}

/// Data without the number of a function or type in it, and without a place in the source.
macro_rules! plain {
    ($($t:ty)*) => {
        $(impl Keyed for $t {
            fn key(&self, k: &mut Key<'_>) {
                self.hash(k);
            }
        })*
    };
}

plain!(bool u32 i64 i128 u128 String LocalId BasicBlockId ParamConv BinOp UnaryOp Why PlaceElem SimdOp CastKind CheckedU64Op ListRoot);

macro_rules! keys {
    ($k:expr; $($x:expr),*) => {
        { $($x.key($k);)* }
    };
}

impl Keyed for Span {
    fn key(&self, k: &mut Key<'_>) {
        let (facts, file) = (&k.build.facts, k.file);
        facts.place_key(file, *self, k);
    }
}

impl Keyed for Ty {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            Ty::Unit | Ty::Never | Ty::Bool | Ty::Char | Ty::F32 | Ty::F64 | Ty::Str => {}
            Ty::I8 | Ty::I16 | Ty::I32 | Ty::I64 | Ty::I128 | Ty::Isize => {}
            Ty::U8 | Ty::U16 | Ty::U32 | Ty::U64 | Ty::U128 | Ty::Usize => {}
            Ty::Slice(ty) | Ty::SliceMut(ty) | Ty::Ptr(ty) => ty.key(k),
            Ty::CFn { params, ret } | Ty::FnSig { params, ret } => keys!(k; params, ret),
            Ty::CapturePtr { ty, mutable } => keys!(k; ty, mutable),
            Ty::Closure(id) => k.closure(*id),
            Ty::FnItem(id) => k.function(*id),
            Ty::BoxedFn { params, ret, marks } => {
                keys!(k; params, ret);
                marks.hash(k);
            }
            Ty::Struct(id) => k.struct_(*id),
            Ty::Enum(id) => k.enum_(*id),
            Ty::Tuple(tys) => tys.key(k),
            Ty::Array { elem, len } | Ty::Simd { elem, len } | Ty::Mask { elem, len } => {
                elem.key(k);
                len.hash(k);
            }
            // It has no value at run time, so nobody looks at a type in it.
            Ty::Comptime(value) => value.hash(k),
        }
    }
}

impl Keyed for MirExternFn {
    fn key(&self, k: &mut Key<'_>) {
        let MirExternFn { name, params, ret_ty } = self;
        keys!(k; name, params, ret_ty);
    }
}

impl Keyed for MirParam {
    fn key(&self, k: &mut Key<'_>) {
        let MirParam { conv, name, ty, noalias, readonly } = self;
        keys!(k; conv, name, ty, noalias, readonly);
    }
}

impl Keyed for ExclusiveList {
    fn key(&self, k: &mut Key<'_>) {
        let ExclusiveList { root, ty } = self;
        keys!(k; root, ty);
    }
}

impl Keyed for LocalDecl {
    fn key(&self, k: &mut Key<'_>) {
        let LocalDecl { ty, name, mutable, conv, is_param_ptr, needs_drop, span } = self;
        keys!(k; ty, name, mutable, conv, is_param_ptr, needs_drop, span);
    }
}

impl Keyed for Suspend {
    fn key(&self, k: &mut Key<'_>) {
        let Suspend { points, pinned } = self;
        pinned.key(k);
        points.len().hash(k);
        // The one field left out is private to the pass that makes them.
        for SuspendPoint { block, callee, live, .. } in points {
            keys!(k; block, live);
            discriminant(callee).hash(k);
            match callee {
                SuspendCallee::Park => {}
                SuspendCallee::Fn(f) | SuspendCallee::GroupEnd(f) => k.function(*f),
            }
        }
    }
}

impl Keyed for BasicBlockData {
    fn key(&self, k: &mut Key<'_>) {
        let BasicBlockData { label, statements, terminator, is_cleanup } = self;
        label.hash(k);
        keys!(k; statements, terminator, is_cleanup);
    }
}

impl Keyed for Place {
    fn key(&self, k: &mut Key<'_>) {
        let Place { local, projection, ty } = self;
        keys!(k; local, projection, ty);
    }
}

impl Keyed for Operand {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            Operand::Copy(p) | Operand::Move(p) => p.key(k),
            Operand::Const(c) => c.key(k),
        }
    }
}

impl Keyed for MirConst {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            MirConst::Int { val, ty } => keys!(k; val, ty),
            MirConst::UInt { val, ty } => keys!(k; val, ty),
            MirConst::Float { bits, ty } => {
                bits.hash(k);
                ty.key(k);
            }
            MirConst::Bool(v) => v.key(k),
            MirConst::Char(v) => v.key(k),
            MirConst::Str(v) => v.key(k),
            MirConst::Unit => {}
            MirConst::FnItem(f) | MirConst::CFnPtr(f) => k.function(*f),
            MirConst::Aggregate { kind, parts, ty } => keys!(k; kind, parts, ty),
        }
    }
}

impl Keyed for AggregateKind {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            AggregateKind::Struct(id) => k.struct_(*id),
            AggregateKind::Enum { enum_id, variant_idx } => {
                k.enum_(*enum_id);
                variant_idx.hash(k);
            }
            AggregateKind::Tuple => {}
            AggregateKind::Array(ty) => ty.key(k),
            AggregateKind::Closure(id) => k.closure(*id),
        }
    }
}

impl Keyed for MirSliceBase {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            MirSliceBase::Place(p) => p.key(k),
            MirSliceBase::Operand(op) => op.key(k),
        }
    }
}

impl Keyed for Rvalue {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            Rvalue::Use(op) => op.key(k),
            Rvalue::BinaryOp { op, lhs, rhs, relaxed, nonzero } => keys!(k; op, lhs, rhs, relaxed, nonzero),
            Rvalue::UnaryOp { op, operand, relaxed } => keys!(k; op, operand, relaxed),
            Rvalue::Cast { kind, operand, to } => keys!(k; kind, operand, to),
            Rvalue::TryCast { operand, to, option_enum_id } => {
                keys!(k; operand, to);
                k.enum_(*option_enum_id);
            }
            Rvalue::Ref { place, mutable } => keys!(k; place, mutable),
            Rvalue::Aggregate { kind, operands } => keys!(k; kind, operands),
            Rvalue::Repeat { operand, len } => {
                operand.key(k);
                len.hash(k);
            }
            Rvalue::Slice { base, start, end, unchecked } => keys!(k; base, start, end, unchecked),
            Rvalue::Discriminant(p) | Rvalue::ContainerLen(p) => p.key(k),
            Rvalue::BoxClosure { closure_id, env } => {
                k.closure(*closure_id);
                env.key(k);
            }
            Rvalue::SimdOp { op, args, relaxed } => keys!(k; op, args, relaxed),
            Rvalue::SimdLoad { src, idx, unchecked, elem, len, align } => {
                keys!(k; src, idx, unchecked, elem, align);
                len.hash(k);
            }
            Rvalue::CheckedU64Op { op, lhs, rhs } => keys!(k; op, lhs, rhs),
            Rvalue::AtMost { terms, max } => keys!(k; terms, max),
            Rvalue::Select { cond, on_true, on_false } => keys!(k; cond, on_true, on_false),
        }
    }
}

impl Keyed for Statement {
    fn key(&self, k: &mut Key<'_>) {
        let Statement { kind, span } = self;
        span.key(k);
        discriminant(kind).hash(k);
        match kind {
            StatementKind::Assign(p, rv) => keys!(k; p, rv),
            StatementKind::BindBorrow { local, place } => keys!(k; local, place),
            StatementKind::SimdStore { vec, dst, idx, unchecked, elem, len, align } => {
                keys!(k; vec, dst, idx, unchecked, elem, align);
                len.hash(k);
            }
            StatementKind::StorageLive(l) | StatementKind::StorageDead(l) => l.key(k),
            StatementKind::SetDiscriminant { place, variant_idx } => {
                place.key(k);
                variant_idx.hash(k);
            }
            StatementKind::Nop => {}
        }
    }
}

impl Keyed for MirArg {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            MirArg::Operand(op) => op.key(k),
            MirArg::Inout(p) => p.key(k),
        }
    }
}

impl Keyed for Terminator {
    fn key(&self, k: &mut Key<'_>) {
        let Terminator { kind, span } = self;
        span.key(k);
        discriminant(kind).hash(k);
        match kind {
            TerminatorKind::Goto { target } => target.key(k),
            TerminatorKind::SwitchInt { discr, targets, otherwise, cold_targets } => keys!(k; discr, targets, otherwise, cold_targets),
            TerminatorKind::Call { callee, args, destination, target, relaxed } => keys!(k; callee, args, destination, target, relaxed),
            TerminatorKind::Drop { place, target } => keys!(k; place, target),
            TerminatorKind::Return | TerminatorKind::Unreachable => {}
            TerminatorKind::Abort(why) => why.key(k),
        }
    }
}

impl Keyed for MirCallee {
    fn key(&self, k: &mut Key<'_>) {
        discriminant(self).hash(k);
        match self {
            MirCallee::Fn(f) => k.function(*f),
            // All of them are in the key, in this order.
            MirCallee::ExternFn(f) => f.hash(k),
            MirCallee::Builtin(b) => b.key(k),
            MirCallee::BoxedFn(op) => op.key(k),
            MirCallee::MutElemAccess { guard, closure_id, env } => {
                k.closure(*closure_id);
                keys!(k; guard, env);
            }
            MirCallee::RcAccess { rc, kind, closure_id, env, inner_ty } => {
                k.closure(*closure_id);
                keys!(k; env, inner_ty);
                discriminant(rc).hash(k);
                match rc {
                    MirRcTarget::Operand(op) => op.key(k),
                    MirRcTarget::Place(p) => p.key(k),
                }
                discriminant(kind).hash(k);
                match kind {
                    RcAccessKind::WithRef => {}
                    RcAccessKind::GetMut { is_unique_fn, option_enum_id } => {
                        k.function(*is_unique_fn);
                        k.enum_(*option_enum_id);
                    }
                    RcAccessKind::MakeMut { make_unique_fn } => k.function(*make_unique_fn),
                }
            }
            MirCallee::AddrAccess { addr, closure_id, env, inner_ty, option_enum_id } => {
                k.closure(*closure_id);
                keys!(k; addr, env, inner_ty);
                option_enum_id.is_some().hash(k);
                option_enum_id.iter().for_each(|&e| k.enum_(e));
            }
            MirCallee::ThreadSpawn { closure_id, env, handle_struct_id, ret_ty } => {
                k.closure(*closure_id);
                k.struct_(*handle_struct_id);
                keys!(k; env, ret_ty);
            }
            MirCallee::ScopeSpawn { scope, push_fn_id, closure_id, env } => {
                k.function(*push_fn_id);
                k.closure(*closure_id);
                keys!(k; scope, env);
            }
            MirCallee::TaskGroupSpawn { group, closure_id, env } => {
                k.closure(*closure_id);
                keys!(k; group, env);
            }
            MirCallee::ParFor { start, end, grain, env_struct_id, env_fields, kernel_fn_id, reduce } => {
                k.struct_(*env_struct_id);
                k.function(*kernel_fn_id);
                keys!(k; start, end, grain, env_fields);
                reduce.is_some().hash(k);
                if let Some(ParReduce { init, combine_fn_id, ty }) = reduce {
                    k.function(*combine_fn_id);
                    keys!(k; init, ty);
                }
            }
        }
    }
}

impl Keyed for Builtin {
    fn key(&self, k: &mut Key<'_>) {
        let tys = self.tys();
        discriminant(self).hash(k);
        tys.len().hash(k);
        tys.into_iter().for_each(|ty| ty.key(k));
    }
}
