//! Mid-level CFG intermediate representation (`ks_mir`) for KS-Lang.
//!
//! Sits between `ks_sema` (`HirModule`) and `ks_codegen` (LLVM IR) with zero LLVM dependency.
//! `ks_codegen` reads only the `MirModule`: it does not depend on `ks_sema`.

pub mod ir;
pub mod lower;
pub mod passes;
pub mod pretty;
pub mod verify;

pub use ir::*;
/// The types MIR shares with `ks_sema`, so that code generation depends on MIR alone.
pub use ks_sema::{
    Builtin, CastKind, CellFns, HirClosure as MirClosure, HirEnum as MirEnum, HirExternFn as MirExternFn,
    HirMultiversion as MirMultiversion, HirRefTy as MirRefTy, HirRefVal as MirRefVal,
    HirReferenceCheck as MirReferenceCheck, HirStruct as MirStruct, HirVariant as MirVariant, JobFns, LangItem, MemoryFns, MvTarget,
    RcAccessKind, SimdOp, TaskFns, Ty, TyTables,
};
pub use lower::{lower_and_verify, lower_module, check, unproven_accesses, unproven_errors, unproven_in_rest, MirError, MirLowerError};
pub use passes::alias::{list_elems_reach, ty_has_interior_mutability};
pub use passes::suspend::{is_by_pointer, Suspend, SuspendCallee, SuspendPoint};
pub use passes::unproven::UnprovenAccess;
pub use pretty::{format_mir_body, format_mir_module};
pub use verify::{verify_body, verify_module, VerifyError};

#[cfg(test)]
mod tests {
    use super::*;

    fn lower_src(src: &str) -> MirModule {
        let ast = ks_syntax::parse(src).expect("parse");
        let hir = ks_sema::check_module(&ast).expect("sema check");
        lower_and_verify(&hir).expect("MIR verify")
    }

    #[test]
    fn lowers_scalars_short_circuit_loops_and_relaxed_fmf() {
        let src = r#"
@fast_math
fn sum_even(n: i64, scale: f64) -> f64 {
    var acc: f64 = 0.0
    for i in 0..n {
        if i % 2 == 0 && i > 0 {
            acc = acc + (i.to_f64() * scale)
        }
    }
    acc
}

fn loop_ctrl(mut_limit: i64) -> i64 {
    var i: i64 = 0
    var s: i64 = 0
    while i < mut_limit {
        i += 1
        if i == 3 {
            continue
        }
        if i > 10 {
            break
        }
        s += i
    }
    s
}

fn main() {
    let _ = sum_even(10, 1.5)
    let _ = loop_ctrl(20)
}
"#;
        let mir = lower_src(src);
        let dumped = format_mir_module(&mir);
        assert!(dumped.contains("fn sum_even("), "missing sum_even:\n{dumped}");
        assert!(dumped.contains("@fast_math"), "missing @fast_math:\n{dumped}");
        assert!(dumped.contains("fn loop_ctrl("), "missing loop_ctrl:\n{dumped}");
        assert!(dumped.contains("switchInt("), "missing switchInt:\n{dumped}");
    }

    #[test]
    fn preserves_cold_path_branch_target() {
        let src = r#"
fn check_val(x: i64) -> i64 {
    if x < 0 {
        cold_path()
        return -1
    }
    x + 1
}

fn main() {
    let _ = check_val(5)
}
"#;
        let mir = lower_src(src);
        let dumped = format_mir_module(&mir);
        assert!(dumped.contains("[cold]"), "expected [cold] marker in MIR:\n{dumped}");
    }

    /// The parameter lists that MIR says are separate, by name.
    fn separate_lists(src: &str, name: &str) -> Vec<String> {
        let mir = lower_src(src);
        let f = mir.functions.iter().find(|f| f.name == name).expect("function present");
        let body = &f.body;
        let shown = |l: &ExclusiveList| {
            let local = body.locals[l.root.local.0 as usize].name.clone().unwrap_or_default();
            match l.root.part {
                ListPart::Whole => local,
                ListPart::Field(i) | ListPart::SoaField(i) => format!("{local}.{i}"),
            }
        };
        body.exclusive_lists.iter().map(shown).collect()
    }

    #[test]
    fn lists_are_separate_until_their_buffers_can_trade_places() {
        let src = r#"
type Two { cur: List[i64], next: List[i64] }
fn mk() -> List[i64] { List[i64].new() }
fn trade(inout a: List[i64], inout b: List[i64]) -> i64 { swap(&a, &b)
    1 }
fn flip(inout s: Two) { swap(&s.cur, &s.next) }
fn set(inout a: List[i64], move c: List[i64]) { a = move c }
fn grow(inout a: List[i64], inout b: List[i64], c: List[i64]) { a.push(b[checked 0] + c[checked 0]) }
fn by_type(inout a: List[i64], inout b: List[f64]) { let t = (both(&a, &b), 1) }
fn both(inout a: List[i64], inout b: List[f64]) -> i64 { 1 }
fn in_tuple(inout a: List[i64], inout b: List[i64], c: List[i64]) { let t = (trade(&a, &b), 1) }
fn in_closure(inout a: List[i64], inout b: List[i64]) {
    let f = fn[&a, &b]() { swap(&a, &b) }
    f()
}
fn fields(inout s: Two) { s.cur[checked 0] = s.next[checked 0] }
fn whole(inout s: Two) { flip(&s) }
fn through(inout s: Two) { whole(&s) }
fn reads(inout s: Two, n: i64) {
    s.cur[checked 0] = s.next[checked 0]
    s.next = mk()
    if n > 0 { reads(&s, n - 1) }
}
fn passes(inout s: Two) { reads(&s, 3) }
fn moved(inout a: List[i64], move c: List[i64]) { set(&a, move c) }
fn main() {}
"#;
        let empty: [&str; 0] = [];
        assert_eq!(separate_lists(src, "grow"), ["a", "b", "c"]);
        assert_eq!(separate_lists(src, "by_type"), ["a", "b"]);
        assert_eq!(separate_lists(src, "fields"), ["s.0", "s.1"]);
        assert_eq!(separate_lists(src, "passes"), ["s.0", "s.1"]);
        for name in ["trade", "in_tuple", "in_closure", "whole", "through", "moved"] {
            assert_eq!(separate_lists(src, name), empty, "in `{name}`");
        }
    }

    fn dump(mir: &MirModule, prefix: &str) -> String {
        let shown = format_mir_module(mir);
        let from = shown.find(&format!("fn {prefix}")).expect("function present");
        let body = &shown[from..];
        body[..body.find("\n}").expect("end of the function")].to_string()
    }

    #[test]
    fn par_for_states_its_grain_and_kernels_their_constants() {
        let src = r#"
fn work(xs: List[i64], n: i64) -> i64 {
    let bs: i64 = 64
    var step: i64 = 7
    if n > 9 { step = 8 }
    par for i in 0..n reduce(+: 0) { i * bs + step }
}
fn main() { let _ = work(List[i64].new(), 3) }
"#;
        let mir = lower_src(src);
        let work = dump(&mir, "work");
        assert!(work.contains("grain const 1"), "no grain:\n{work}");
        let kernel = dump(&mir, "__par_kernel_");
        assert!(kernel.contains("= const 64"), "`bs` is not a constant:\n{kernel}");
        for changed in ["= const 7", "= const 8"] {
            assert!(!kernel.contains(changed), "`step` changes:\n{kernel}");
        }
    }

    const SOA: &str = r#"
@derive(Copy)
@soa
type P { x: f64, y: f64 }
fn keep(inout ps: List[P], i: usize, xs: Slice[f64]) -> f64 {
    let p = ps[checked i]
    ps[checked 0usize] = p
    Simd[f64, 4].load(xs, checked i).sum()
}
fn main() {}
"#;

    #[test]
    fn soa_elements_and_simd_accesses_are_explicit() {
        let keep = dump(&lower_src(SOA), "keep");
        assert!(keep.contains("align 8)"), "no alignment:\n{keep}");
        // One checked access for each element; the other field follows from it.
        assert_eq!(keep.matches("].@soa.0").count(), 2, "not split:\n{keep}");
        assert_eq!(keep.matches("[unchecked _").count(), 2, "not split:\n{keep}");
    }

    #[test]
    fn verifier_rejects_wrong_access_facts() {
        let mut mir = lower_src(SOA);
        let f = mir.functions.iter_mut().find(|f| f.name == "keep").expect("function present");
        let body = &mut f.body;
        let mut changed = 0;
        for s in body.blocks.iter_mut().flat_map(|b| &mut b.statements) {
            match &mut s.kind {
                StatementKind::Assign(_, Rvalue::SimdLoad { align, .. }) => {
                    *align = 32;
                    changed += 1;
                }
                StatementKind::Assign(dst, _) if matches!(dst.projection.last(), Some(PlaceElem::SoaField(0))) => {
                    dst.projection.pop();
                    changed += 1;
                }
                _ => {}
            }
        }
        assert_eq!(changed, 2);
        let errors = verify_module(&mir).expect_err("two wrong facts");
        let text: Vec<String> = errors.iter().map(|e| e.message.clone()).collect();
        assert!(text.iter().any(|m| m.contains("aligned to 32")), "{text:?}");
        assert!(text.iter().any(|m| m.contains("whole `@soa` element")), "{text:?}");
    }

    const INDICES: &str = r#"
fn in_loop(xs: List[i64]) -> i64 {
    var s: i64 = 0
    for i in 0usize..xs.len() { s += xs[i] }
    s
}
fn both(xs: Slice[i64], ys: Slice[i64], i: usize) -> i64 {
    if i < xs.len() && xs.len() <= ys.len() { xs[i] + ys[i] } else { 0 }
}
fn asserted(xs: Slice[i64], i: usize) -> i64 {
    assert(xs.len() > 3)
    xs[2usize]
}
fn stepped(xs: Slice[i64], start: usize) -> i64 {
    var i = start
    if i >= xs.len() { return 0 }
    let old = i
    i += 1usize
    xs[old] + xs[checked i]
}
fn nest(a: Slice[f64], n: usize) -> f64 {
    var s = 0.0
    for i in 0usize..n { for j in 0usize..n { s += a[checked i * n + j] } }
    s
}
fn replaced(xs: Slice[i64], ys: Slice[i64], i: usize) -> i64 {
    var v = xs
    if i < v.len() {
        v = ys
        return v[checked i]
    }
    0
}
fn off_by_one(xs: Slice[i64], i: usize) -> i64 {
    if i <= xs.len() { xs[checked i] } else { 0 }
}
fn either(xs: Slice[i64], i: usize, c: bool) -> i64 {
    if i < xs.len() || c { xs[checked i] } else { 0 }
}
fn main() {}
"#;

    #[test]
    fn dropped_checks_say_why() {
        let mir = lower_src(INDICES);
        let shown = |name: &str| dump(&mir, &format!("{name}("));
        for (name, dropped, kept, reason) in [
            ("in_loop", 1, 0, "by branch in bb"),
            ("both", 2, 0, "by branch in bb"),
            ("asserted", 1, 0, "by assert in bb"),
            // `old` is known by what `i` was before it changed; the new `i` is not.
            ("stepped", 1, 1, "by [("),
            // The copy behind the guard, and the nest as it was.
            ("nest", 1, 1, "by nest 0"),
            ("replaced", 0, 1, ""),
            ("off_by_one", 0, 1, ""),
            ("either", 0, 1, ""),
        ] {
            let f = shown(name);
            assert_eq!(f.matches("[unchecked _").count(), dropped, "`{name}`:\n{f}");
            assert_eq!(f.matches("[_").count(), kept, "`{name}`:\n{f}");
            assert!(f.contains(reason), "`{name}`:\n{f}");
        }
    }

    /// What the verifier says after `change` to the function `name`.
    fn errors_after(name: &str, change: impl FnOnce(&mut MirBody)) -> String {
        let mut mir = lower_src(INDICES);
        let f = mir.functions.iter_mut().find(|f| f.name == name).expect("function present");
        let body = &mut f.body;
        change(body);
        let errors = verify_module(&mir).err().unwrap_or_default();
        errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn verifier_rejects_wrong_proofs() {
        assert_eq!(errors_after("both", |_| {}), "");
        let drop_step = |b: &mut MirBody| drop(b.proofs[0].steps.pop());
        assert!(errors_after("in_loop", drop_step).contains("do not add up"));
        // Adds up, but is not known there.
        let invent = |b: &mut MirBody| {
            let p = &mut b.proofs[0];
            p.steps = vec![Step { times: 1, fact: p.goal.clone(), source: Source::Assert(START_BLOCK) }];
        };
        assert!(errors_after("in_loop", invent).contains("does not hold here"));
        let swap = |b: &mut MirBody| b.proofs.reverse();
        assert!(errors_after("both", swap).contains("about something else"));
        // A later pass that breaks a fact: the loop variable changes before the access.
        let clobber = |b: &mut MirBody| {
            let var = b.locals.iter().position(|l| l.name.as_deref() == Some("i")).expect("a loop variable");
            let kind = StatementKind::Assign(
                Place::from_local(LocalId(var as u32), Ty::Usize),
                Rvalue::Use(Operand::Const(MirConst::UInt { val: 99, ty: Ty::Usize })),
            );
            let has_access = |b: &&mut BasicBlockData| {
                b.statements.iter().any(|s| {
                    let mut found = false;
                    s.kind.clone().for_each_place(&mut |p| {
                        found |= p.projection.iter().any(|e| matches!(e, PlaceElem::IndexUnchecked(..)));
                    });
                    found
                })
            };
            let block = b.blocks.iter_mut().find(has_access).expect("an access");
            let span = block.statements[0].span;
            block.statements.insert(0, Statement { kind, span });
        };
        assert!(errors_after("in_loop", clobber).contains("does not hold here"));
        assert!(errors_after("nest", |b| b.nests[0].largest.clear()).contains("does not hold here"));
        let same_index = |b: &mut MirBody| {
            for s in b.blocks.iter_mut().flat_map(|b| &mut b.statements) {
                s.kind.for_each_place(&mut |p| {
                    for e in &mut p.projection {
                        if let PlaceElem::Index(i) = *e {
                            *e = PlaceElem::IndexUnchecked(i, Why::SameIndex);
                        }
                    }
                });
            }
        };
        assert!(errors_after("off_by_one", same_index).contains("no access to the same index"));
    }

    #[test]
    fn verifier_rejects_wrong_memory_facts() {
        let src = r#"
type Two { a: i64, b: i64 }
fn read(t: Two, s: Slice[i64]) -> i64 { t.a + s[checked 0usize] }
fn write(inout t: Two) { t.a = 1 }
fn trade(inout a: List[i64], inout b: List[i64]) { swap(&a, &b) }
fn keep(inout a: List[i64], inout b: List[i64]) { a[checked 0usize] = b[checked 0usize] }
fn main() {}
"#;
        let errors_after = |name: &str, change: &dyn Fn(&mut MirFn)| {
            let mut mir = lower_src(src);
            change(mir.functions.iter_mut().find(|f| f.name == name).expect("function present"));
            let errors = verify_module(&mir).err().unwrap_or_default();
            errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("\n")
        };
        assert_eq!(errors_after("read", &|_| {}), "");
        assert!(errors_after("read", &|f| f.params[1].noalias = true).contains("`noalias` parameter `s`"));
        let written = errors_after("write", &|f| f.params[0].readonly = true);
        assert_eq!(written, "`readonly` parameter `t` may change");
        // `write` with the signature of a function that only reads.
        let let_param = errors_after("write", &|f| {
            f.params[0].conv = ks_syntax::ParamConv::Let;
            f.params[0].readonly = true;
            f.params[0].noalias = false;
        });
        assert_eq!(let_param, "`readonly` parameter `t` may change");
        let lists = lower_src(src).functions.iter().find(|f| f.name == "keep").expect("present").body.exclusive_lists.clone();
        assert_eq!(lists.len(), 2);
        assert!(errors_after("trade", &|f| f.body.exclusive_lists = lists.clone()).contains("is not separate"));
        assert_eq!(errors_after("keep", &|f| drop(f.body.exclusive_lists.pop())), "");
        // The claim that `trade` does not trade, on which its callers rely.
        let mut mir = lower_src(src);
        let trade = mir.functions.iter().position(|f| f.name == "trade").expect("present");
        mir.trades[trade].fill(false);
        let errors = verify_module(&mir).expect_err("a wrong claim");
        assert!(errors.iter().any(|e| e.fn_name == "trade" && e.message.contains("may trade its buffer")));
    }

    #[test]
    fn closures_that_change_their_captures_are_not_readonly() {
        let src = r#"
fn twice(f: fn() -> i64) -> i64 { f() + f() }
fn outer(f: fn() -> i64) -> i64 { twice(f) }
fn main() {
    let n: i64 = 5
    let a = outer(fn[move n]() {
        n += 1
        n
    })
    let b = outer(fn[move n]() => n + a)
}
"#;
        let mir = lower_src(src);
        assert!(verify_module(&mir).is_ok());
        let readonly = |name: &str| {
            let fns = mir.functions.iter().filter(|f| f.name.starts_with(name));
            fns.map(|f| f.params[0].readonly).collect::<Vec<_>>()
        };
        for name in ["twice", "outer"] {
            let mut found = readonly(name);
            found.sort();
            assert_eq!(found, [false, true], "{name}");
        }
    }

    #[test]
    fn arithmetic_fields_and_passed_indices_are_facts() {
        let src = r#"
type Ring { buf: List[i64], n: usize, at: usize }
fn next_to(xs: Slice[i64], i: usize) -> i64 {
    if i < xs.len() {
        let j = i + 1
        if j < xs.len() { return xs[j] + xs[j - 1] }
    }
    0
}
fn backwards(xs: Slice[i64]) -> i64 {
    var i = xs.len()
    var s: i64 = 0
    while i > 0 {
        i -= 1
        s += xs[i]
    }
    s
}
fn field(r: Ring) -> i64 {
    if r.at < r.n && r.n <= r.buf.len() { r.buf[r.at] } else { 0 }
}
fn step(inout r: Ring) -> i64 {
    if r.at >= r.buf.len() { return 0 }
    r.at += 1
    r.buf[r.at - 1]
}
fn again(xs: Slice[i64], i: usize) -> i64 { xs[checked i] + xs[i / 2] + xs[i] }
fn rest(xs: Slice[i64], i: usize) -> i64 { xs[i % checked xs.len()] }
fn byte(t: Array[i64, 256], b: u8) -> i64 { t[b.to_usize()] }
fn sum_wraps(xs: Slice[i64], i: usize) -> i64 {
    if i + 1 < xs.len() { xs[checked i] } else { 0 }
}
fn difference_wraps(xs: Slice[i64], i: usize) -> i64 {
    if i <= xs.len() { xs[checked i - 1] } else { 0 }
}
fn moved_on(inout r: Ring) -> i64 {
    if r.at >= r.buf.len() { return 0 }
    r.at += 1
    r.buf[checked r.at]
}
fn bump(inout r: Ring) { r.at += 9 }
fn called(inout r: Ring) -> i64 {
    if r.at >= r.buf.len() { return 0 }
    bump(&r)
    r.buf[checked r.at]
}
fn shorter(inout xs: List[i64], i: usize) -> i64 {
    let a = xs[checked i]
    let _ = xs.pop()
    a + xs[checked i]
}
fn main() {}
"#;
        let mir = lower_src(src);
        for (name, dropped, kept, reason) in [
            ("next_to", 2, 0, "without overflow"),
            ("backwards", 1, 0, "without overflow"),
            ("field", 1, 0, "_1.2"),
            ("step", 1, 0, "without overflow"),
            ("again", 2, 1, "by index in bb"),
            ("rest", 1, 0, "by arithmetic in bb"),
            ("byte", 1, 0, "by arithmetic in bb"),
            ("sum_wraps", 0, 1, ""),
            ("difference_wraps", 0, 1, ""),
            ("moved_on", 0, 1, ""),
            ("called", 0, 1, ""),
            ("shorter", 0, 2, ""),
        ] {
            let f = dump(&mir, &format!("{name}("));
            assert_eq!(f.matches("[unchecked _").count(), dropped, "`{name}`:\n{f}");
            assert_eq!(f.matches("[_").count(), kept, "`{name}`:\n{f}");
            assert!(f.contains(reason), "`{name}`:\n{f}");
        }
        // A later pass that makes the sum another one: `j` is no longer next to `i`.
        let mut mir = lower_src(src);
        let f = mir.functions.iter_mut().find(|f| f.name == "next_to").expect("present");
        for s in f.body.blocks.iter_mut().flat_map(|b| &mut b.statements) {
            if let StatementKind::Assign(_, Rvalue::BinaryOp { op: op @ ks_syntax::BinOp::Sub, .. }) = &mut s.kind {
                *op = ks_syntax::BinOp::Mul;
            }
        }
        let errors = verify_module(&mir).expect_err("a proof without its facts");
        assert!(errors.iter().all(|e| e.message.contains("does not hold here")), "{errors:?}");
    }

    #[test]
    fn verifier_checks_what_calls_have_to_prove() {
        let src = r#"
fn at(xs: Slice[i64], i: usize) -> i64 requires i < xs.len() && xs.len() < 100 { xs[i] }
fn get(xs: Slice[i64], i: usize) -> i64 {
    if i < xs.len() && xs.len() < 50 { at(xs, i) } else { 0 }
}
fn main() {}
"#;
        let mir = lower_src(src);
        assert!(dump(&mir, "at(").contains("by requires"), "{}", dump(&mir, "at("));
        let get = mir.functions.iter().position(|f| f.name == "get").expect("present");
        assert_eq!(mir.functions[get].body.calls.iter().map(|(_, p)| p.len()).collect::<Vec<_>>(), [2]);
        let mut without = mir.clone();
        without.functions[get].body.calls.clear();
        let mut swapped = mir.clone();
        swapped.functions[get].body.calls[0].1.reverse();
        for (wrong, message) in [(without, "does not exist"), (swapped, "is about something else")] {
            let errors = verify_module(&wrong).expect_err("a call without its proof");
            assert!(errors.iter().all(|e| e.message.contains(message)), "{errors:?}");
        }
    }

    #[test]
    fn i64_counters_are_followed_and_may_be_below_zero() {
        let src = r#"
fn count(xs: Slice[i64]) -> i64 {
    var s: i64 = 0
    var i: i64 = 0
    while i < xs.len().wrapping_to_i64() {
        s += xs[i.wrapping_to_usize()]
        i += 1
    }
    s
}
fn both(xs: Slice[i64], i: i64) -> i64 {
    if i >= 0 && i < 4 && xs.len() >= 4 { xs[i.wrapping_to_usize()] } else { 0 }
}
fn below_zero(xs: Slice[i64], i: i64) -> i64 {
    if i < 4 && xs.len() >= 4 { xs[checked i.wrapping_to_usize()] } else { 0 }
}
fn sum_wraps(xs: Slice[i64], i: i64) -> i64 {
    let j = i + 1
    if i >= 0 && j < 4 && xs.len() >= 5 { xs[checked i.wrapping_to_usize()] } else { 0 }
}
fn too_large(xs: Slice[i64], n: usize) -> i64 {
    let i = n.wrapping_to_i64()
    if i < 4 && xs.len() >= 4 { xs[checked n] } else { 0 }
}
fn main() {}
"#;
        let mir = lower_src(src);
        for (name, dropped) in [("count", 1), ("both", 1), ("below_zero", 0), ("sum_wraps", 0), ("too_large", 0)] {
            let f = dump(&mir, &format!("{name}("));
            assert_eq!(f.matches("[unchecked _").count(), dropped, "`{name}`:\n{f}");
            assert_eq!(f.matches("[_").count(), 1 - dropped, "`{name}`:\n{f}");
        }
    }

    #[test]
    fn kernels_know_what_holds_around_the_loop() {
        let src = r#"
fn total(xs: List[i64], ys: List[i64]) -> i64 {
    if ys.len() < xs.len() { return 0 }
    par for i in 0..xs.len() reduce(+: 0) { xs[i] + ys[i] }
}
fn main() {}
"#;
        let mir = lower_src(src);
        let k = mir.functions.iter().position(|f| f.name.starts_with("__par_kernel")).expect("a kernel");
        let text = dump(&mir, &mir.functions[k].name);
        assert_eq!(text.matches("[unchecked _").count(), 2, "{text}");
        assert!(text.contains("by what holds around the loop"), "{text}");
        let errors = |change: &dyn Fn(&mut MirModule)| {
            let mut wrong = mir.clone();
            change(&mut wrong);
            let errors = verify_module(&wrong).err().unwrap_or_default();
            errors.iter().map(|e| e.message.clone()).collect::<Vec<_>>().join("\n")
        };
        assert_eq!(errors(&|_| {}), "");
        let one_less = |m: &mut MirModule| m.functions[k].body.given.iter_mut().for_each(|f| f.max -= 1);
        assert!(errors(&one_less).contains("does not hold around the loop"));
        assert!(errors(&|m| m.functions[k].body.given.clear()).contains("does not hold here"));
        // Nothing compares the lengths any more.
        let no_branch = |m: &mut MirModule| {
            let f = m.functions.iter_mut().find(|f| f.name == "total").expect("present");
            for t in f.body.blocks.iter_mut().filter_map(|b| b.terminator.as_mut()) {
                if let TerminatorKind::SwitchInt { otherwise, .. } = t.kind {
                    t.kind = TerminatorKind::Goto { target: otherwise };
                }
            }
        };
        assert!(errors(&no_branch).contains("does not hold around the loop"));
    }

    #[test]
    fn ranges_vectors_and_lengths_are_proven() {
        let src = r#"
type Grid { n: usize, cells: List[i64] }
fn quads(xs: Slice[i64]) -> i64 {
    var s: i64 = 0
    for i in 0..xs.len() / 4 { s += xs[4 * i] + xs[4 * i + 3] }
    s
}
fn literal(move xs: List[i64], i: usize) -> i64 {
    if i >= xs.len() { return 0 }
    let g = Grid(n: i, cells: move xs)
    g.cells[g.n]
}
fn sliced(xs: Slice[i64], a: usize, b: usize) -> i64 {
    if a >= b || b > xs.len() { return 0 }
    xs[a..b][0]
}
fn grow(n: usize) -> i64 {
    var xs = List[i64].new()
    for i in 0..n { xs.push(1) }
    if n > 0 { xs[n - 1] } else { 0 }
}
fn smaller(xs: Slice[i64], n: usize) -> i64 {
    let end = if n < xs.len() { n } else { xs.len() }
    if end > 0 { xs[end - 1] } else { 0 }
}
fn vecs(xs: Slice[f64]) -> f64 {
    var i: usize = 0
    var s = Simd[f64, 4].splat(0.0)
    while i + 4 <= xs.len() {
        s = s + Simd[f64, 4].load(xs, i)
        i += 4
    }
    s.sum()
}
fn too_far(xs: Slice[f64], i: usize) -> f64 {
    if i + 3 > xs.len() { return 0.0 }
    Simd[f64, 4].load(xs, checked i).sum()
}
fn maybe_backwards(xs: Slice[i64], a: usize, b: usize) -> usize {
    if a > xs.len() || b > xs.len() { return 0 }
    xs[checked a..b].len()
}
fn may_wrap(xs: Slice[i64], i: usize) -> i64 {
    if i * 4 < xs.len() { xs[checked i] } else { 0 }
}
fn main() {}
"#;
        let mir = lower_src(src);
        for (name, indices, ranges, kept) in [
            ("quads", 2, 0, 0),
            ("literal", 1, 0, 0),
            ("sliced", 1, 1, 0),
            ("grow", 1, 0, 0),
            ("smaller", 1, 0, 0),
            ("vecs", 0, 1, 0),
            ("too_far", 0, 0, 0),
            ("maybe_backwards", 0, 0, 0),
            ("may_wrap", 0, 0, 1),
        ] {
            let f = dump(&mir, &format!("{name}("));
            let found = (f.matches("[unchecked _").count(), f.matches("; unchecked: proof").count(), f.matches("[_").count());
            assert_eq!(found, (indices, ranges, kept), "`{name}`:\n{f}");
        }
        // What passes say about the start of a block is not taken for granted, nor is it needed.
        let vecs = mir.functions.iter().position(|f| f.name == "vecs").expect("present");
        let mut wider = mir.clone();
        for s in wider.functions[vecs].body.blocks.iter_mut().flat_map(|b| &mut b.statements) {
            if let StatementKind::Assign(_, Rvalue::SimdLoad { len, .. }) = &mut s.kind {
                *len = 8;
            }
        }
        verify_module(&wider).expect_err("a wider vector");
        let mut stale = mir.clone();
        let other = mir.functions.iter().find(|f| f.name == "quads").expect("present");
        stale.functions[vecs].body.known = other.body.known.clone();
        verify_module(&stale).expect("found again");
        let body = &mut stale.functions[vecs].body;
        body.known = mir.functions[vecs].body.known.clone();
        for s in body.blocks.iter_mut().flat_map(|b| &mut b.statements) {
            if let StatementKind::Assign(_, Rvalue::BinaryOp { rhs: Operand::Const(c), .. }) = &mut s.kind {
                *c = MirConst::UInt { val: 3, ty: Ty::Usize };
            }
        }
        verify_module(&stale).expect_err("a loop that goes on for longer");
    }
}
