//! Splits a large program into parts. Each becomes an LLVM module of its own, so that the parts can
//! be optimized on several cores at once.
//!
//! A small function has no part: each part that calls one gets a copy, so that it is inlined there as
//! in a program that is one module. The other functions have one part each. A closure, or an instance
//! of a generic function of std, is in the part of the function that calls it most, and what is left
//! stays in the order of the source.
//!
//! Where a part ends depends on the names and sizes of the functions around that place, and not on
//! the number of cores or on what comes before: after a change in one function, the other parts are
//! the same as before it.

use std::collections::{BTreeMap, HashMap, HashSet};

use ks_mir::passes::drops::drop_fns;
use ks_mir::{Builtin, MirArg, MirCallee, MirConst, MirFn, MirModule, Operand, RcAccessKind, Rvalue, StatementKind, SuspendCallee, TerminatorKind, Ty};

/// The size of a part, in LLVM instructions before any optimization, that is large enough to end it.
const PART: usize = 16_000;

/// A program up to this size is one module. All benchmarks and examples are smaller.
const ONE_MODULE: usize = 70_000;

/// Each part that calls a function gets a copy if it is up to this size, with what it calls.
const COPIED: usize = 320;

#[derive(Default)]
pub(crate) struct Part {
    /// The functions that are only in this part, or that the others call here.
    pub(crate) functions: Vec<usize>,
    /// The functions without a part that this one gets a copy of.
    pub(crate) copies: Vec<usize>,
    /// Those of the part that may wait, also copies: each after the ones it calls.
    pub(crate) waiting: Vec<usize>,
    size: usize,
}

pub(crate) struct Plan {
    /// The part that a function is in. `None` if each part that needs it gets a copy.
    pub(crate) part_of: Vec<Option<usize>>,
    /// The symbols of the functions that other parts call, but for those with a C name.
    pub(crate) symbols: HashMap<usize, String>,
    pub(crate) parts: Vec<Part>,
    /// The part with the entry point.
    pub(crate) main: usize,
}

impl Plan {
    /// The parts, the largest one first: the last ones to start should be short.
    pub(crate) fn by_size(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.parts.len()).collect();
        order.sort_by_key(|&p| (std::cmp::Reverse(self.parts[p].size), p));
        order
    }
}

/// How to split the program, or `None` if it is small. `KSC_SPLIT=<size>` in the environment of the
/// compiler splits any program into parts of about that size, and `KSC_SPLIT=0` none.
pub(crate) fn plan(mir: &MirModule, test_mode: bool) -> Option<Plan> {
    let forced = std::env::var("KSC_SPLIT").ok().and_then(|v| v.parse::<usize>().ok());
    let sizes: Vec<usize> = mir.functions.iter().map(size).collect();
    match forced {
        Some(0) => None,
        Some(part) => Some(Planner::new(mir, test_mode, sizes).plan(part)),
        None if sizes.iter().sum::<usize>() <= ONE_MODULE => None,
        None => Some(Planner::new(mir, test_mode, sizes).plan(PART)),
    }
}

/// About how many LLVM instructions the function becomes.
fn size(f: &MirFn) -> usize {
    let mut n = 0;
    for b in &f.body.blocks {
        for s in &b.statements {
            n += match &s.kind {
                StatementKind::StorageLive(_) | StatementKind::StorageDead(_) | StatementKind::Nop => 0,
                _ => 3,
            };
        }
        n += match b.terminator.as_ref().map(|t| &t.kind) {
            Some(TerminatorKind::Call { .. }) => 6,
            Some(TerminatorKind::Drop { .. }) => 8,
            _ => 1,
        };
    }
    n
}

/// The functions that the code of each function names, and how often.
type Uses = Vec<(usize, usize)>;

fn uses(mir: &MirModule, f: usize, drops: &mut HashMap<Ty, Vec<usize>>) -> Uses {
    let mut out: BTreeMap<usize, usize> = BTreeMap::new();
    let mut add = |g: usize| *out.entry(g).or_default() += 1;
    let mut ends = |ty: &Ty, add: &mut dyn FnMut(usize)| {
        if !drops.contains_key(ty) {
            // What is in a `Box[fn]` is dropped by code made with the box.
            drops.insert(ty.clone(), drop_fns(mir, ty, &HashSet::new()));
        }
        drops[ty].iter().for_each(|&g| add(g));
    };
    fn of_operand(op: &Operand, add: &mut dyn FnMut(usize)) {
        if let Operand::Const(MirConst::CFnPtr(g)) = op {
            add(*g);
        }
    }
    let call_fn = |closure: usize| mir.closures[closure].call_fn_id;
    let waits = |g: usize| mir.suspends.get(g).is_some();
    let task_fns = mir.task_fns.map(|t| [t.block_on, t.group_new, t.group_wait]);
    let job_fns = mir.job_fns.map(|j| [j.par_for, j.par_reduce, j.group_new, j.task_new, j.task_start]);
    let cell_fns = mir.cell_fns.map(|c| [c.new, c.done, c.give]);
    let memory_fns = mir.memory_fns.map(|m| [m.alloc, m.alloc_zeroed, m.realloc, m.dealloc]);
    if waits(f) {
        task_fns.iter().flatten().take(2).for_each(|&g| add(g));
    }
    for block in &mir.functions[f].body.blocks {
        for s in &block.statements {
            s.kind.each_operand(&mut |op| of_operand(op, &mut add));
            if let StatementKind::Assign(_, Rvalue::BoxClosure { closure_id, .. }) = &s.kind {
                add(call_fn(*closure_id));
                ends(&Ty::Closure(*closure_id), &mut add);
                memory_fns.iter().flatten().for_each(|&g| add(g));
            }
        }
        let Some(t) = &block.terminator else { continue };
        match &t.kind {
            TerminatorKind::Drop { place, .. } => ends(&place.ty, &mut add),
            TerminatorKind::Call { callee, args, .. } => {
                callee.each_operand(&mut |op| of_operand(op, &mut add));
                for a in args {
                    if let MirArg::Operand(op) = a {
                        of_operand(op, &mut add);
                    }
                }
                match callee {
                    MirCallee::Fn(g) => add(*g),
                    MirCallee::Builtin(Builtin::PtrDropInPlace(ty) | Builtin::MemDropInPlace(ty)) => ends(ty, &mut add),
                    MirCallee::Builtin(
                        Builtin::PtrAlloc(_) | Builtin::PtrAllocZeroed(_) | Builtin::PtrRealloc(_) | Builtin::PtrDealloc(_) | Builtin::MemAlloc(_)
                        | Builtin::MemRealloc(_) | Builtin::MemDealloc(_) | Builtin::MemAllocRaw | Builtin::MemDeallocRaw,
                    ) => memory_fns.iter().flatten().for_each(|&g| add(g)),
                    MirCallee::Builtin(_) | MirCallee::ExternFn(_) | MirCallee::BoxedFn(_) => {}
                    MirCallee::MutElemAccess { closure_id, .. } | MirCallee::AddrAccess { closure_id, .. } => add(call_fn(*closure_id)),
                    MirCallee::RcAccess { closure_id, kind, .. } => {
                        add(call_fn(*closure_id));
                        match kind {
                            RcAccessKind::WithRef => {}
                            RcAccessKind::GetMut { is_unique_fn: g, .. } | RcAccessKind::MakeMut { make_unique_fn: g } => add(*g),
                        }
                    }
                    MirCallee::ThreadSpawn { closure_id, .. }
                    | MirCallee::ScopeSpawn { closure_id, .. }
                    | MirCallee::TaskGroupSpawn { closure_id, .. } => {
                        add(call_fn(*closure_id));
                        ends(&Ty::Closure(*closure_id), &mut add);
                        ends(&mir.closures[*closure_id].ret_ty, &mut add);
                        cell_fns.iter().flatten().for_each(|&g| add(g));
                        memory_fns.iter().flatten().for_each(|&g| add(g));
                        match callee {
                            MirCallee::ScopeSpawn { push_fn_id, .. } => add(*push_fn_id),
                            MirCallee::TaskGroupSpawn { .. } => job_fns.iter().flatten().skip(2).for_each(|&g| add(g)),
                            _ => {}
                        }
                    }
                    MirCallee::ParFor { kernel_fn_id, reduce, .. } => {
                        add(*kernel_fn_id);
                        reduce.iter().for_each(|r| add(r.combine_fn_id));
                        job_fns.iter().flatten().take(2).for_each(|&g| add(g));
                    }
                }
            }
            _ => {}
        }
    }
    ties(mir, f).into_iter().for_each(add);
    out.into_iter().collect()
}

/// The functions that must be in the same module as `f`: a function that waits needs to know the frames
/// of those it waits for, and one that starts a task that waits that of the task.
fn ties(mir: &MirModule, f: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for p in mir.suspends.get(f).iter().flat_map(|s| &s.points) {
        match p.callee {
            SuspendCallee::Park => {}
            SuspendCallee::Fn(g) | SuspendCallee::GroupEnd(g) => out.push(g),
        }
    }
    for t in mir.functions[f].body.blocks.iter().filter_map(|b| b.terminator.as_ref()) {
        if let TerminatorKind::Call { callee: MirCallee::TaskGroupSpawn { closure_id, .. }, .. } = &t.kind {
            let g = mir.closures[*closure_id].call_fn_id;
            if mir.suspends.get(g).is_some() {
                out.push(g);
            }
        }
    }
    out
}

/// Functions that stay together, by the one that leads them.
struct Unit {
    functions: Vec<usize>,
    /// Those that the part of the unit gets a copy of.
    copies: Vec<usize>,
}

struct Planner<'a> {
    mir: &'a MirModule,
    sizes: Vec<usize>,
    /// What the program starts with, and what C code may call.
    roots: Vec<usize>,
    main: Option<usize>,
}

/// Part of `set` that `x` belongs to.
fn find(set: &mut [usize], mut x: usize) -> usize {
    while set[x] != x {
        set[x] = set[set[x]];
        x = set[x];
    }
    x
}

/// FNV-1a: the same in every build of the compiler.
fn hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

impl<'a> Planner<'a> {
    fn new(mir: &'a MirModule, test_mode: bool, sizes: Vec<usize>) -> Self {
        let main = mir.functions.iter().rposition(|f| f.name == "main");
        let is_root = |f: &&MirFn| f.export_name.is_some() || if test_mode { f.is_test } else { Some(f.fn_id) == main };
        let mut roots: Vec<usize> = mir.functions.iter().filter(is_root).map(|f| f.fn_id).collect();
        if test_mode {
            roots.extend(mir.reference_checks.iter().flat_map(|c| [c.fast_fn_id, c.ref_fn_id]));
            roots.sort_unstable();
            roots.dedup();
        }
        Self { mir, sizes, roots, main }
    }

    /// Where the function is in the source. Those of std come last.
    fn place(&self, f: usize) -> (usize, usize, &'a str, usize) {
        let f = &self.mir.functions[f];
        (f.mod_idx.unwrap_or(usize::MAX), f.span.start, &f.name, f.fn_id)
    }

    fn plan(&self, part_size: usize) -> Plan {
        let mir = self.mir;
        let n = mir.functions.len();
        let mut drops = HashMap::new();
        let mut uses_of: Vec<Option<Uses>> = vec![None; n];
        let mut todo = self.roots.clone();
        while let Some(f) = todo.pop() {
            if uses_of[f].is_none() {
                let u = uses(mir, f, &mut drops);
                todo.extend(u.iter().map(|(g, _)| *g));
                uses_of[f] = Some(u);
            }
        }

        // Functions that wait, or start tasks that do, are copied if all that they are tied to is in std.
        let mut free: Vec<bool> = mir.functions.iter().map(|f| f.mod_idx.is_none()).collect();
        let ties: Vec<Vec<usize>> = (0..n).map(|f| if uses_of[f].is_some() { ties(mir, f) } else { Vec::new() }).collect();
        loop {
            let stuck: Vec<usize> = (0..n).filter(|&f| free[f] && ties[f].iter().any(|&g| !free[g])).collect();
            if stuck.is_empty() {
                break;
            }
            stuck.into_iter().for_each(|f| free[f] = false);
        }
        let has_versions: HashSet<usize> = mir.multiversion_fns.iter().map(|m| m.fn_id).collect();
        let mut sites = vec![0; n];
        uses_of.iter().flatten().flatten().for_each(|&(g, times)| sites[g] += times);
        let may_copy = |id: usize| {
            let f = &mir.functions[id];
            let is_small = self.sizes[id] <= COPIED && sites[id] > 1 && !f.is_cold && !f.noinline;
            is_small && mir.suspends.get(id).is_none() && ties[id].is_empty() && !has_versions.contains(&id)
        };
        // With the copies that a copy needs itself. Callees first.
        let mut tree: Vec<Option<usize>> = vec![None; n];
        let mut open = vec![false; n];
        for start in (0..n).filter(|&f| uses_of[f].is_some()) {
            let mut stack = vec![start];
            while let Some(&f) = stack.last() {
                let callees = || uses_of[f].iter().flatten().map(|u| u.0).filter(|&g| may_copy(g));
                if tree[f].is_some() {
                    stack.pop();
                } else if !std::mem::replace(&mut open[f], true) {
                    stack.extend(callees().filter(|&g| !open[g]));
                } else {
                    let more = callees().filter_map(|g| tree[g]).filter(|&t| t <= COPIED).sum::<usize>();
                    tree[f] = Some(self.sizes[f] + more);
                    stack.pop();
                }
            }
        }
        let owned: Vec<bool> = (0..n)
            .map(|id| {
                let is_tied = mir.suspends.get(id).is_some() || !ties[id].is_empty();
                let is_copied = if is_tied { free[id] } else { may_copy(id) && tree[id].is_some_and(|t| t <= COPIED) };
                uses_of[id].is_some() && (!is_copied || self.roots.contains(&id))
            })
            .collect();

        // What each function with a part of its own calls, itself or in the copies it needs.
        let mut calls: Vec<Uses> = vec![Vec::new(); n];
        let mut copies: Vec<Vec<usize>> = vec![Vec::new(); n];
        for f in (0..n).filter(|&f| owned[f]) {
            let mut found: BTreeMap<usize, usize> = BTreeMap::new();
            let mut seen = HashSet::new();
            let mut todo = vec![f];
            while let Some(g) = todo.pop() {
                for &(h, times) in uses_of[g].iter().flatten() {
                    if owned[h] {
                        *found.entry(h).or_default() += times;
                    } else if seen.insert(h) {
                        copies[f].push(h);
                        todo.push(h);
                    }
                }
            }
            copies[f].sort_unstable();
            calls[f] = found.into_iter().collect();
        }

        let units = self.units(&owned, &calls, &copies, &ties, part_size);
        let mut parts: Vec<Part> = Vec::new();
        // The copies in each part.
        let mut copied: Vec<HashSet<usize>> = Vec::new();
        let mut last_file = None;
        for unit in units {
            let more = |known: &HashSet<usize>| {
                let copies = unit.copies.iter().filter(|f| !known.contains(f));
                unit.functions.iter().chain(copies).map(|&f| self.sizes[f]).sum::<usize>()
            };
            let lead = &mir.functions[unit.functions[0]];
            let may_end = last_file != Some(lead.mod_idx) || hash(&lead.name).is_multiple_of(4);
            last_file = Some(lead.mod_idx);
            let is_full = |(part, known): (&Part, &HashSet<usize>)| {
                part.size >= part_size && may_end || part.size >= part_size / 4 && part.size + more(known) > 2 * part_size
            };
            if parts.last().zip(copied.last()).is_none_or(is_full) {
                parts.push(Part::default());
                copied.push(HashSet::new());
            }
            let (part, known) = (parts.last_mut().expect("there is one"), copied.last_mut().expect("there is one"));
            part.size += more(known);
            known.extend(&unit.copies);
            part.functions.extend(&unit.functions);
        }
        if parts.is_empty() {
            parts.push(Part::default());
        }

        let mut part_of = vec![None; n];
        for (p, part) in parts.iter_mut().enumerate() {
            part.functions.iter().for_each(|&f| part_of[f] = Some(p));
            let is_here = |f: &usize| part_of[*f] == Some(p) || copied.get(p).is_some_and(|c| c.contains(f));
            part.waiting = mir.suspends.order.iter().copied().filter(is_here).collect();
            part.copies = copied.get(p).into_iter().flatten().copied().collect();
            // Numbers would be in another order after an edit elsewhere.
            part.copies.sort_by_key(|&f| self.place(f));
        }
        let main = self.main.and_then(|f| part_of[f]).unwrap_or(0);
        let mut shared: HashSet<usize> = (0..n).filter(|&f| owned[f] && (mir.suspends.get(f).is_some() || !ties[f].is_empty())).collect();
        for f in 0..n {
            shared.extend(calls[f].iter().map(|(g, _)| *g).filter(|&g| part_of[g] != part_of[f]));
        }
        shared.extend(self.roots.iter().filter(|&&f| part_of[f] != Some(main)));
        shared.retain(|&f| mir.functions[f].export_name.is_none());
        let mut shared: Vec<usize> = shared.into_iter().collect();
        shared.sort_by_key(|&f| self.place(f));
        let mut names: HashMap<&str, usize> = HashMap::new();
        let mut symbol = |f: usize| {
            let name = mir.functions[f].name.as_str();
            let same = names.entry(name).or_default();
            *same += 1;
            // No C function has a dot in its name.
            (f, if *same == 1 { format!("{name}.ks") } else { format!("{name}.ks{same}") })
        };
        let symbols = shared.into_iter().map(&mut symbol).collect();
        Plan { part_of, symbols, parts, main }
    }

    /// Joins the functions that belong together, and sorts them as in the source.
    fn units(&self, owned: &[bool], calls: &[Uses], copies: &[Vec<usize>], ties: &[Vec<usize>], part_size: usize) -> Vec<Unit> {
        let mir = self.mir;
        let n = owned.len();
        let mut group: Vec<usize> = (0..n).collect();
        for f in (0..n).filter(|&f| owned[f]) {
            for &g in ties[f].iter().filter(|&&g| owned[g]) {
                let (a, b) = (find(&mut group, f), find(&mut group, g));
                let (first, other) = if self.place(a) <= self.place(b) { (a, b) } else { (b, a) };
                group[other] = first;
            }
        }
        let mut sizes = vec![0; n];
        let mut callers: Vec<BTreeMap<usize, usize>> = vec![BTreeMap::new(); n];
        for f in (0..n).filter(|&f| owned[f]) {
            let a = find(&mut group, f);
            sizes[a] += self.sizes[f];
            for &(g, times) in &calls[f] {
                let b = find(&mut group, g);
                if a != b {
                    *callers[b].entry(a).or_default() += times;
                }
            }
        }

        let closures: HashSet<usize> = mir.closures.iter().map(|c| c.call_fn_id).collect();
        let mut leader: Vec<usize> = (0..n).collect();
        let mut called_once: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for f in (0..n).filter(|&f| owned[f] && group[f] == f && !self.roots.contains(&f)) {
            if mir.functions[f].mod_idx.is_none() || closures.contains(&f) {
                let most = callers[f].iter().max_by_key(|&(&c, &times)| (times, std::cmp::Reverse(self.place(c))));
                leader[f] = most.map_or(f, |(&c, _)| c);
            } else if let Some((&c, 1)) = callers[f].first_key_value()
                && callers[f].len() == 1
            {
                called_once.entry(c).or_default().push(f);
            }
        }
        // LLVM inlines a function that is called once. All those of a function stay with it, or none.
        for (c, fs) in called_once {
            if sizes[c] + fs.iter().map(|&f| sizes[f]).sum::<usize>() <= part_size / 4 {
                fs.into_iter().for_each(|f| leader[f] = c);
            }
        }

        for f in 0..n {
            let mut way = vec![f];
            while let next = leader[way[way.len() - 1]]
                && next != way[way.len() - 1]
            {
                if let Some(at) = way.iter().position(|&w| w == next) {
                    // They call each other.
                    let first = *way[at..].iter().min_by_key(|&&w| self.place(w)).expect("a cycle");
                    leader[first] = first;
                    break;
                }
                way.push(next);
            }
        }
        // What is large with all that follows it stands for itself. The ones that lead nothing come first.
        let mut followers = vec![0; n];
        (0..n).filter(|&f| leader[f] != f).for_each(|f| followers[leader[f]] += 1);
        let mut todo: Vec<usize> = (0..n).filter(|&f| followers[f] == 0).collect();
        while let Some(f) = todo.pop() {
            let to = leader[f];
            if to == f {
                continue;
            }
            if sizes[f] >= part_size / 4 {
                leader[f] = f;
            } else {
                sizes[to] += sizes[f];
            }
            followers[to] -= 1;
            if followers[to] == 0 {
                todo.push(to);
            }
        }

        let mut units: BTreeMap<_, Vec<usize>> = BTreeMap::new();
        for f in (0..n).filter(|&f| owned[f]) {
            let mut lead = find(&mut group, f);
            while leader[lead] != lead {
                lead = leader[lead];
            }
            units.entry(self.place(lead)).or_default().push(f);
        }
        let unit = |(lead, mut functions): (_, Vec<usize>)| {
            functions.sort_by_key(|&f| (self.place(f) != lead, self.place(f)));
            let mut copies: Vec<usize> = functions.iter().flat_map(|&f| copies[f].iter().copied()).collect();
            copies.sort_unstable();
            copies.dedup();
            Unit { functions, copies }
        };
        units.into_iter().map(unit).collect()
    }
}
