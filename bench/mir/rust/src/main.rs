//! The Rust side of `bench/mir/run.py`. TEXT is what `new.ks` writes about the programs in PACK.
//!
//!     mir-rust compare PACK TEXT      puts the functions of KS in the place of those of Rust, runs the Rust prover on both, and writes what is
//!                                     not the same
//!     mir-rust build PACK TEXT DIR    makes a program out of each of them, with the functions of KS
//!     mir-rust time FILE              milliseconds of seven times the Rust lowering of all functions, on one thread, and then of the prover
//!                                     for the body of KS of each function

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

#[path = "../../../../crates/ksc/src/link.rs"]
#[allow(dead_code)]
mod link;
mod reader;
#[path = "../../../sema/rust/src/types.rs"]
mod types;

use ks_mir::*;
use ks_sema::HirModule;
use reader::Names;

/// What KS says about one program.
#[derive(Default)]
struct Texts<'t> {
    functions: HashMap<&'t str, &'t str>,
    open: Vec<(&'t str, &'t str)>,
    /// The summary of each function: what it does itself, and what it does to each parameter.
    does: Vec<(&'t str, &'t str, &'t str)>,
    wrong: Vec<&'t str>,
    /// What the prover of KS says about each goal of a function.
    goals: Vec<(&'t str, BTreeMap<Goal, bool>)>,
    is_unchecked: bool,
}

fn parts_of(text: &str) -> HashMap<&str, Texts<'_>> {
    let mut all: HashMap<&str, Texts> = HashMap::new();
    let mut last: HashMap<&str, &str> = HashMap::new();
    let mut program = "";
    let mut rest = text;
    while let Some((line, behind)) = rest.split_once('\n') {
        rest = behind;
        if let Some(path) = line.strip_prefix("== ") {
            program = path;
            all.insert(path, Texts::default());
            continue;
        }
        let of = all.get_mut(program).expect("a program first");
        if let Some(name) = line.strip_prefix("fn ") {
            // Up to the next line that starts with none of the words of a function.
            let is_inside = |l: &str| ["types", "functions", "locals", "paths", "places", "constants", "extra", "block"].contains(&l.split(['\t', '\n']).next().unwrap());
            let mut end = 0;
            while is_inside(&rest[end..]) {
                end += rest[end..].find('\n').expect("a whole line") + 1;
            }
            last.insert(name, &rest[..end]);
            of.functions.insert(name, &rest[..end]);
            rest = &rest[end..];
        } else if let Some(name) = line.strip_prefix("same ") {
            of.functions.insert(name, last[name]);
        } else if let Some(line) = line.strip_prefix("does ") {
            let mut parts = line.split('\t');
            let mut part = || parts.next().expect("three parts");
            of.does.push((part(), part(), part()));
        } else if let Some(line) = line.strip_prefix("goals ") {
            let mut parts = line.split('\t');
            let name = parts.next().expect("a name");
            let mut found = BTreeMap::new();
            for part in parts {
                let words: Vec<&str> = part.split(' ').collect();
                let number = |i: usize| words[i].parse::<usize>().expect("a number");
                let kind = ["Index", "Range", "Lanes", "Divisor", "Check", "Call"].iter().position(|k| *k == words[2]).expect("a kind");
                // A call counts as one: Rust proves each part of the condition as a whole.
                let which = if words[2] == "Call" { 0 } else { number(3) };
                *found.entry((number(0), number(1), ["index", "slice", "lanes", "divide", "check", "call"][kind], which)).or_insert(true) &= number(4) == 1;
            }
            of.goals.push((name, found));
        } else if let Some(line) = line.strip_prefix("open ") {
            of.open.push(line.split_once('\t').expect("a reason"));
        } else if line == "unchecked" {
            of.is_unchecked = true;
        } else if !line.starts_with("shared ") {
            of.wrong.push(line);
        }
    }
    assert!(rest.is_empty(), "the text of KS has no end");
    all
}

fn checked(path: &str, src: &str) -> Option<(HirModule, Vec<String>, Vec<(String, String)>)> {
    let texts = HashMap::from([(PathBuf::from(path), src.to_string())]);
    let loaded = ks_sema::load_program_with_overrides(Path::new(path), &texts).ok()?;
    let (modules, sources) = ks_sema::into_source_modules(loaded);
    let hir = ks_sema::check_modules(&modules).ok()?;
    Some((hir, modules.into_iter().map(|m| m.name).collect(), sources))
}

fn names_of(hir: &HirModule, modules: &[String]) -> Names {
    let modules: Vec<&str> = modules.iter().map(String::as_str).collect();
    let mut types = types::Types::of(hir, &modules).by_place();
    let loops = types.with_owners();
    let mut names = Names { functions: HashMap::new(), captures: HashMap::new(), types: HashMap::new(), texts: HashMap::new(), doubles: HashSet::new() };
    for (id, c) in hir.closures.iter().enumerate().filter(|(id, _)| !types.unused.contains(id)) {
        let name = types.text(&Ty::Closure(id));
        if names.functions.insert(name.clone(), c.call_fn_id).is_some() {
            names.doubles.insert(name);
        }
        names.types.insert(types.text(&Ty::Closure(id)), Ty::Closure(id));
    }
    let closures = names.doubles.clone();
    // Two others with one name have a closure that sema looked at twice, and are the same.
    let add = |names: &mut Names, text: &String| {
        if closures.iter().any(|name| text.contains(name)) {
            names.doubles.insert(text.clone());
        }
    };
    for id in hir.origins.functions.values().filter(|id| **id < hir.functions.len()) {
        let name = types.function(*id);
        add(&mut names, &name);
        names.functions.insert(name, *id);
    }
    for (name, id, env) in loops {
        names.captures.insert(id, env);
        if names.functions.insert(name.clone(), id).is_some() {
            names.doubles.insert(name);
        }
    }
    for (text, ty) in types.by_text() {
        add(&mut names, &text);
        names.texts.insert(ty.clone(), text.clone());
        names.types.entry(text).or_insert(ty);
    }
    // A program can use one of these only where the HIR of Rust has no type.
    let plain = [Ty::Unit, Ty::Bool, Ty::Char, Ty::Str, Ty::I8, Ty::I16, Ty::I32, Ty::I64, Ty::U8, Ty::U16, Ty::U32, Ty::U64, Ty::Usize, Ty::F32, Ty::F64];
    plain.into_iter().for_each(|t| drop(names.types.entry(types.text(&t)).or_insert(t)));
    // Those of a `vector for` are in no HIR.
    for elem in [Ty::F64, Ty::F32, Ty::I64, Ty::I32, Ty::U64, Ty::U32, Ty::U8, Ty::Usize, Ty::Isize, Ty::Bool] {
        for len in [2, 4, 8, 16] {
            let ty = Ty::Simd { elem: Box::new(elem.clone()), len };
            names.types.entry(types.text(&ty)).or_insert(ty);
        }
    }
    names
}

/// An access, a division or a call that needs something: where it is, what it is, and which of its kind there.
type Goal = (usize, usize, &'static str, usize);

/// Whether each goal of a body is proven, checked when it runs, or missing.
fn goals(body: &MirBody) -> BTreeMap<Goal, &'static str> {
    let mut all: BTreeMap<Goal, &'static str> = BTreeMap::new();
    let mut add = |span: ks_syntax::Span, kind, number, state| {
        // A place can be in several blocks: the worst counts.
        let of = all.entry((span.start, span.end, kind, number)).or_insert(state);
        if state != "proven" {
            *of = state;
        }
    };
    let state = |is_proven: bool, is_checked: bool| if is_proven { "proven" } else if is_checked { "checked" } else { "missing" };
    let reached = reached(body);
    for (b, block) in body.blocks.iter().enumerate().filter(|(b, _)| reached.contains(b)) {
        let mut place = |span: ks_syntax::Span, p: &Place, number: &mut usize| {
            for e in &p.projection {
                match e {
                    PlaceElem::Index(i) => add(span, "index", *number, state(false, body.checked_indices.contains(i))),
                    PlaceElem::IndexUnchecked(..) => add(span, "index", *number, "proven"),
                    _ => continue,
                }
                *number += 1;
            }
        };
        for s in &block.statements {
            let mut number = 0;
            s.kind.each_place(&mut |p| place(s.span, p, &mut number));
        }
        if let Some(t) = &block.terminator {
            let mut number = 0;
            t.kind.each_place(&mut |p| place(t.span, p, &mut number));
        }
        for s in &block.statements {
            let is_checked = body.checked_ranges.contains(&s.span);
            match &s.kind {
                StatementKind::Assign(_, Rvalue::BinaryOp { op: ks_syntax::BinOp::Div | ks_syntax::BinOp::Rem, nonzero, rhs, .. }) if rhs.ty().is_int() => {
                    add(s.span, "divide", 0, state(nonzero.is_some(), is_checked));
                }
                StatementKind::Assign(_, Rvalue::Slice { unchecked, .. }) => add(s.span, "slice", 0, state(unchecked.is_some(), is_checked)),
                _ => {}
            }
        }
        let Some(t) = &block.terminator else { continue };
        if let TerminatorKind::SwitchInt { discr: Operand::Copy(p), .. } = &t.kind
            && let Some(check) = body.call_checks.get(&p.local)
        {
            add(t.span, "requires", check.requires * 100 + check.fact, state(false, true));
        }
        if let TerminatorKind::Call { .. } = &t.kind {
            let proofs = body.calls.iter().find(|(at, _)| at.0 as usize == b).map_or(0, |(_, all)| all.len());
            if proofs > 0 {
                add(t.span, "proofs", proofs, "proven");
            }
        }
    }
    all
}

/// Whether the prover finds each of its goals in a body, where `calls` are those that miss something. The worst counts if one is in
/// several blocks. A check in front of a call is gone if it is proven.
fn proven(hir: &HirModule, body: &MirBody, calls: &[ks_syntax::Span]) -> BTreeMap<Goal, bool> {
    let mut all: BTreeMap<Goal, bool> = BTreeMap::new();
    let mut add = |span: ks_syntax::Span, kind, number, why: Option<Why>| {
        if matches!(why, None | Some(Why::Proof(_))) {
            *all.entry((span.start, span.end, kind, number)).or_insert(true) &= why.is_some();
        }
    };
    for b in reached(body) {
        let mut place = |span: ks_syntax::Span, p: &Place, number: &mut usize| {
            for e in &p.projection {
                match e {
                    PlaceElem::Index(_) => add(span, "index", *number, None),
                    PlaceElem::IndexUnchecked(_, why) => add(span, "index", *number, Some(*why)),
                    _ => continue,
                }
                *number += 1;
            }
        };
        for s in &body.blocks[b].statements {
            let mut number = 0;
            s.kind.each_place(&mut |p| place(s.span, p, &mut number));
        }
        if let Some(t) = &body.blocks[b].terminator {
            let mut number = 0;
            t.kind.each_place(&mut |p| place(t.span, p, &mut number));
        }
        for s in &body.blocks[b].statements {
            match &s.kind {
                StatementKind::Assign(_, Rvalue::BinaryOp { op: ks_syntax::BinOp::Div | ks_syntax::BinOp::Rem, nonzero, rhs, .. })
                    if rhs.ty().is_int() && !matches!(rhs, Operand::Const(MirConst::Int { val: 1.. | ..0, .. } | MirConst::UInt { val: 1.., .. })) =>
                {
                    add(s.span, "divide", 0, *nonzero);
                }
                StatementKind::Assign(p, _) if body.call_checks.contains_key(&p.local) => {
                    let check = body.call_checks[&p.local];
                    let before: usize = hir.requires[&check.callee][..check.requires].iter().map(|r| r.facts.len()).sum();
                    let is_gone = matches!(body.blocks[b].terminator.as_ref().map(|t| &t.kind), Some(TerminatorKind::Goto { .. }));
                    add(s.span, "check", before + check.fact, is_gone.then_some(Why::Proof(0)));
                }
                StatementKind::Assign(_, Rvalue::Slice { unchecked, .. }) => add(s.span, "slice", 0, *unchecked),
                StatementKind::Assign(_, Rvalue::SimdLoad { unchecked, .. }) | StatementKind::SimdStore { unchecked, .. } => add(s.span, "lanes", 0, *unchecked),
                _ => {}
            }
        }
        if let Some(t) = &body.blocks[b].terminator
            && let TerminatorKind::Call { callee: MirCallee::Fn(f), .. } = &t.kind
            && hir.requires.contains_key(f)
        {
            add(t.span, "call", 0, (!calls.contains(&t.span)).then_some(Why::Proof(0)));
        }
    }
    all
}

/// What the KS prover says, against the Rust one on the same bodies: with what the jobs up to LEVEL have, that has to be the same. `later N` is a
/// goal that only a later job proves, `early` one that KS has before that, `more` one that Rust does not prove at all, and `missing` one
/// that KS should have.
const LEVEL: u8 = 16;

fn compare_provers(hir: &HirModule, names: &Names, of: &Texts, made: &HashMap<usize, MirBody>, full: &ks_mir::lower::Proven, out: &mut String) -> Result<(), String> {
    let at = |level: u8| lower_module_bodies(hir, &|id| made.get(&id).cloned(), level);
    let now = at(LEVEL)?;
    let mut later: Vec<(u8, ks_mir::lower::Proven)> = Vec::new();
    for (name, ks) in &of.goals {
        let Some(id) = names.functions.get(*name).filter(|id| made.contains_key(id)) else { continue };
        let (rust, all) = (proven(hir, &now.0[*id], &now.1[*id]), proven(hir, &full.0[*id], &full.1[*id]));
        writeln!(out, "prover\t{name}\t{} {}", ks.values().filter(|is| **is).count(), ks.len()).expect("a string takes all");
        for goal in ks.keys().chain(rust.keys()).collect::<std::collections::BTreeSet<_>>() {
            let what = match (ks.get(goal), rust.get(goal), all.get(goal)) {
                (Some(a), Some(b), Some(full)) => match (a, b, full) {
                    (true, false, true) => "early".to_string(),
                    (true, false, false) => "extra".to_string(),
                    (false, true, _) => "missing".to_string(),
                    (false, false, true) => {
                        if later.is_empty() {
                            later = (LEVEL + 1..=17).map(|l| at(l).map(|b| (l, b))).collect::<Result<_, _>>()?;
                        }
                        let job = later.iter().find(|(_, b)| proven(hir, &b.0[*id], &b.1[*id]).get(goal) == Some(&true)).map_or(17, |l| l.0);
                        format!("later {job}")
                    }
                    _ => continue,
                },
                // All of it is checked in front of the call.
                (None, Some(true), _) if goal.2 == "call" => continue,
                (a, b, _) => format!("alone {a:?} {b:?}"),
            };
            writeln!(out, "{}\t{name}\t{} {} at {}..{}", what.replacen(' ', "-", 1), goal.2, goal.3, goal.0, goal.1).expect("a string takes all");
        }
    }
    Ok(())
}

fn reached(body: &MirBody) -> HashSet<usize> {
    let mut all = HashSet::from([0]);
    let mut todo = vec![0];
    while let Some(b) = todo.pop() {
        let mut to = |t: BasicBlockId| {
            if all.insert(t.0 as usize) {
                todo.push(t.0 as usize);
            }
        };
        match body.blocks[b].terminator.as_ref().map(|t| &t.kind) {
            Some(TerminatorKind::Goto { target } | TerminatorKind::Drop { target, .. }) => to(*target),
            Some(TerminatorKind::SwitchInt { targets, otherwise, .. }) => {
                targets.iter().for_each(|t| to(t.1));
                to(*otherwise);
            }
            Some(TerminatorKind::Call { target: Some(target), .. }) => to(*target),
            _ => {}
        }
    }
    all
}

/// The first local of KS that Rust does not have at that place in its order. Rust can have others in between. In a kernel, only those with a
/// name count: each compiler finds the elements of a chunk in its way.
fn wrong_order(hir: &HirModule, names: &Names, is_kernel: bool, ks: &MirBody, rust: &MirBody) -> Option<String> {
    let mut rest = rust.locals.iter().enumerate();
    for (i, l) in ks.locals.iter().enumerate().filter(|(_, l)| l.name.as_deref() != Some(reader::TAG) && !(is_kernel && l.name.is_none())) {
        let is_same = |of: &LocalDecl| {
            // Rust keeps the pointer of a held place in a local of its own.
            let is_held = matches!(&of.ty, Ty::CapturePtr { ty, .. } if l.is_param_ptr && l.name.is_none() && **ty == l.ty);
            (names.is_same(hir, &of.ty, &l.ty) || is_held) && (l.name.is_none() || l.name == of.name || i == 0)
        };
        if !rest.any(|(_, of)| is_same(of)) {
            return Some(format!("local {i} {}: {:?}", l.name.as_deref().unwrap_or("-"), l.ty));
        }
    }
    None
}

/// Gives Rust a function for each `drop TYPE` of KS, and all drops in the bodies of KS call it: Rust itself has none in its MIR.
fn call_drops(hir: &mut HirModule, names: &mut Names, of: &Texts) -> HashMap<ks_mir::Ty, usize> {
    let mut all = HashMap::new();
    for name in of.functions.keys().filter(|n| n.starts_with("drop ")) {
        let Some(ty) = names.types.get(&name[5..]).cloned() else { continue };
        let id = hir.functions.len();
        let mut f = hir.functions[0].clone();
        f.name = format!("__ks_drops_{id}");
        (f.mod_idx, f.is_test, f.export_name, f.is_c_abi, f.has_shared_ref_param, f.relaxed, f.is_cold) = (None, false, None, false, false, false, false);
        f.params = vec![ks_sema::HirParam { conv: ks_syntax::ParamConv::Inout, name: "self".into(), ty: ty.clone(), local_id: 0 }];
        f.locals = vec![ks_sema::HirLocal { name: "self".into(), ty: ty.clone(), mutable: true, is_param_ptr: true, needs_drop: false }];
        f.ret_ty = Ty::Unit;
        f.body = ks_sema::HirBlock { stmts: Vec::new(), tail: None, ty: Ty::Unit, partial_drops: Vec::new() };
        hir.functions.push(f);
        names.functions.insert(name.to_string(), id);
        all.insert(ty, id);
    }
    all
}

fn read_all(hir: &HirModule, names: &Names, of: &Texts, out: &mut String) -> HashMap<usize, MirBody> {
    let mut made = HashMap::new();
    for (name, text) in &of.functions {
        // Rust drops what nothing uses, and has no functions that drop a value.
        let Some(id) = names.functions.get(*name) else { continue };
        match reader::read(hir, names, *id, text) {
            Ok(body) => drop(made.insert(*id, body)),
            // The names are only for this comparison.
            Err(why) if why.starts_with("two closures") => writeln!(out, "open\t{name}\t{why}").expect("a string takes all"),
            Err(why) => writeln!(out, "wrong\t{name}\t{why}").expect("a string takes all"),
        }
    }
    made
}

fn compare(path: &str, src: &str, texts: &HashMap<&str, Texts>) -> String {
    let mut out = format!("== {path}\n");
    let (hir, of) = match (checked(path, src), texts.get(path)) {
        (None, None) => return String::new(),
        (Some(hir), Some(of)) => (hir, of),
        (None, Some(of)) if of.is_unchecked => return out + "open\t-\tan error that sema leaves open\n",
        (None, Some(_)) => return out + "wrong\t-\tan error in Rust and none in KS\n",
        (Some(_), None) => return out + "wrong\t-\tan error in KS and none in Rust\n",
    };
    let (hir, modules, _) = hir;
    let names = names_of(&hir, &modules);
    for line in &of.wrong {
        writeln!(out, "wrong\t{line}").expect("a string takes all");
    }
    let made = read_all(&hir, &names, of, &mut out);
    let known: HashSet<&str> = of.functions.keys().copied().chain(of.open.iter().map(|o| o.0)).collect();
    // Sema does not reach what the code for threads and drops calls in std.
    for (name, _) in names.functions.iter().filter(|(n, id)| !known.contains(n.as_str()) && hir.functions[**id].mod_idx.is_some()) {
        writeln!(out, "none\t{name}").expect("a string takes all");
    }
    for (name, why) in of.open.iter().filter(|o| names.functions.contains_key(o.0)) {
        writeln!(out, "open\t{name}\t{why}").expect("a string takes all");
    }
    let plain = lower_module_bodies(&hir, &|_| None, u8::MAX);
    let ours = lower_module_bodies(&hir, &|id| made.get(&id).cloned(), u8::MAX);
    let (plain, ours) = match (plain, ours) {
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => return out + &format!("wrong\t-\t{:?} {:?}\n", a.err(), b.err()),
    };
    let by_id: HashMap<usize, &String> = names.functions.iter().map(|(name, id)| (*id, name)).collect();
    for id in made.keys() {
        let name = by_id[id];
        if let Some(why) = wrong_order(&hir, &names, name.starts_with("kernel "), &made[id], &plain.0[*id]) {
            writeln!(out, "order\t{name}\t{why}").expect("a string takes all");
        }
        let (a, b) = (goals(&ours.0[*id]), goals(&plain.0[*id]));
        writeln!(out, "fn\t{name}\t{}", b.len()).expect("a string takes all");
        for goal in a.keys().chain(b.keys()).collect::<std::collections::BTreeSet<_>>() {
            let (x, y) = (a.get(goal).unwrap_or(&"none"), b.get(goal).unwrap_or(&"none"));
            // In front of a `par for` and in its kernel, the compiler makes accesses that are right, and each compiler does this in its way.
            let is_own = (*x, *y) == ("none", "proven") || (*x, *y) == ("proven", "none");
            if x != y && !(is_own && has_loop(&ours.0[*id], name)) {
                writeln!(out, "goal\t{name}\t{} {} at {}..{}: {x}, and in Rust {y}", goal.2, goal.3, goal.0, goal.1).expect("a string takes all");
            }
        }
    }
    if let Err(why) = compare_provers(&hir, &names, of, &made, &ours, &mut out) {
        writeln!(out, "wrong\t-\t{why}").expect("a string takes all");
    }
    compare_summaries(&hir, &names, of, plain.0, &mut out);
    out
}

/// Where a summary of KS says less than Rust knows: `less`, and where it says more: `more`.
fn compare_summaries(hir: &HirModule, names: &Names, of: &Texts, bodies: Vec<MirBody>, out: &mut String) {
    let params: Vec<Vec<bool>> = bodies.iter().map(|b| b.params.iter().map(|p| {
        let of = &b.locals[p.0 as usize];
        of.conv == Some(ks_syntax::ParamConv::Inout) && !of.ty.is_int()
    }).collect()).collect();
    let taken: Vec<Vec<bool>> = bodies.iter().map(|b| b.params.iter().map(|p| b.locals[p.0 as usize].conv == Some(ks_syntax::ParamConv::Sink)).collect()).collect();
    let facts = ks_mir::lower::caller_facts(hir, bodies);
    for (name, own, marks) in &of.does {
        let Some(&id) = names.functions.get(*name) else { continue };
        let mut say = |what: &str, ks: bool, rust: bool| {
            if ks != rust {
                writeln!(out, "{}\t{name}\t{what}", if ks { "less" } else { "more" }).expect("a string takes all");
            }
        };
        say("waits", own.contains('w'), facts.waits[id]);
        say("comes back", own.contains('r'), facts.comes_back[id]);
        for (i, mark) in marks.bytes().map(|b| b - b'0').enumerate() {
            if params[id].get(i) == Some(&true) {
                say(&format!("lengths of {i}"), mark & 1 != 0, !facts.kept.contains(&(id, i)));
            }
            let how = if taken[id].get(i) == Some(&true) { " of a `move`" } else { "" };
            say(&format!("writes {i}{how}"), mark & 2 != 0, facts.written[id][i]);
            // Of all others, no caller asks for it.
            if facts.has_lists[id][i] {
                say(&format!("trades {i}"), mark & 4 != 0, facts.trades[id][i]);
            }
        }
        writeln!(out, "facts\t{name}\t{}", 2 + marks.len() * 3).expect("a string takes all");
    }
}

fn has_loop(body: &MirBody, name: &str) -> bool {
    let is_loop = |b: &BasicBlockData| matches!(&b.terminator, Some(Terminator { kind: TerminatorKind::Call { callee: MirCallee::ParFor { .. }, .. }, .. }));
    name.starts_with("kernel ") || body.blocks.iter().any(is_loop)
}

fn lower_module_bodies(hir: &HirModule, made: ks_mir::lower::Made<'_>, level: u8) -> Result<ks_mir::lower::Proven, String> {
    let run = || ks_mir::lower::proven_bodies(hir, made, level).map_err(|e| e.to_string());
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).unwrap_or_else(|_| Err("the Rust prover stopped".into()))
}

/// Makes `DIR/NAME.exe`. Gives how many functions come from KS and which of the program itself do not, or what is wrong.
fn build(path: &str, src: &str, of: &Texts, folder: &Path) -> Result<String, String> {
    let (mut hir, modules, sources) = checked(path, src).ok_or("an error in Rust")?;
    let mut names = names_of(&hir, &modules);
    let drops = call_drops(&mut hir, &mut names, of);
    let mut out = String::new();
    let mut made = read_all(&hir, &names, of, &mut out);
    for kind in made.values_mut().flat_map(|b| &mut b.blocks).filter_map(|b| b.terminator.as_mut()).map(|t| &mut t.kind) {
        if let TerminatorKind::Drop { place, target } = kind
            // The code generation waits at the end of a group.
            && !matches!(place.ty, Ty::Struct(s) if hir.structs[s].lang == Some(ks_sema::LangItem::TaskGroup))
            && let Some(id) = drops.get(&place.ty)
        {
            *kind = TerminatorKind::Call { callee: MirCallee::Fn(*id), args: vec![MirArg::Inout(place.clone())], destination: None, target: Some(*target), relaxed: false };
        }
    }
    if !out.is_empty() {
        return Err(out);
    }
    let of_program = |id: &usize| hir.functions[*id].mod_idx.is_some();
    let all = names.functions.values().filter(|id| of_program(id)).count();
    let mut counts = format!("{} of {all} functions, {} that drop, and {} of std", made.keys().filter(|id| of_program(id)).count(), drops.len(), made.keys().filter(|id| !of_program(id)).count() - drops.len());
    for (name, why) in of.open.iter().filter(|o| names.functions.get(o.0).is_some_and(of_program)) {
        write!(counts, "; open: {} ({why})", name.split_once("::").map_or(*name, |n| n.1)).expect("a string takes all");
    }
    let mir = ks_mir::lower::lower_module_with(&hir, &|id| made.get(&id).cloned()).map_err(|e| format!("{e:?}"))?;
    ks_mir::verify_module(&mir).map_err(|all| all.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("\n"))?;
    let name = path.replace(['/', '.'], "-");
    let (obj, exe) = (folder.join(format!("{name}.o")), folder.join(format!("{name}.exe")));
    let output = ks_codegen::emit_module(
        &mir, "main", &obj, false, false, false, true, false, ks_codegen::DebugInfoLevel::None, ks_codegen::WhySlowMode::OFF, ks_codegen::TargetCpu::Native, &sources,
        ks_codegen::OverflowMode::Wrap, &ks_codegen::Pgo::Off,
    ).map_err(|e| e.to_string())?;
    link::link(&output.objects, &exe, &link::LinkOpts { libs: mir.link_libs.clone(), ..Default::default() })?;
    Ok(counts)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let read = |i: usize| std::fs::read_to_string(&args[i]).expect("a file");
    match (args.get(1).map(String::as_str), args.len()) {
        (Some("time"), 4) => {
            let (mut hir, modules, _) = checked(&args[2], &read(2)).expect("a right program");
            let (mut names, text) = (names_of(&hir, &modules), read(3).replace("\r\n", "\n"));
            let of = &parts_of(&text)[args[2].as_str()];
            let functions: Vec<usize> = of.functions.keys().filter_map(|n| names.functions.get(*n).copied()).collect();
            for _ in 0..7 {
                println!("{}", ks_mir::lower::time_to_lower(&hir, &functions).as_secs_f64() * 1e3);
            }
            println!("{} functions", functions.len());
            call_drops(&mut hir, &mut names, of);
            let made = read_all(&hir, &names, of, &mut String::new());
            let times = ks_mir::lower::time_to_prove(&hir, &|id| made.get(&id).cloned(), LEVEL).expect("bodies");
            for (name, id) in names.functions.iter().filter(|(_, id)| made.contains_key(id)) {
                println!("{name}\t{}", times[*id].as_secs_f64() * 1e3);
            }
        }
        (Some(command @ ("compare" | "build")), 4 | 5) => {
            let (pack, text) = (read(2), read(3).replace("\r\n", "\n"));
            let fields: Vec<&str> = pack.split('\0').collect();
            let programs: Vec<(&str, &str)> = fields.chunks_exact(2).map(|p| (p[0], p[1])).collect();
            let texts = parts_of(&text);
            if command == "compare" {
                ks_sema::parallel::map(programs.len(), 1, |i| compare(programs[i].0, programs[i].1, &texts)).iter().for_each(|t| print!("{t}"));
                return;
            }
            for (path, src) in programs {
                let made = texts.get(path).ok_or("an error in KS".to_string()).and_then(|of| build(path, src, of, Path::new(&args[4])));
                println!("{path}\t{}", made.unwrap_or_else(|why| format!("wrong: {}", why.replace('\n', "; "))));
            }
        }
        _ => panic!("mir-rust compare PACK TEXT, build PACK TEXT DIR or time FILE TEXT"),
    }
}
