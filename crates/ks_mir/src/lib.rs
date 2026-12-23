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
    Builtin, CastKind, HirClosure as MirClosure, HirEnum as MirEnum, HirExternFn as MirExternFn,
    HirMultiversion as MirMultiversion, HirRefTy as MirRefTy, HirRefVal as MirRefVal,
    HirReferenceCheck as MirReferenceCheck, HirStruct as MirStruct, LangItem, MvTarget,
    RcAccessKind, SimdOp, Ty, TyTables,
};
pub use lower::{lower_and_verify, lower_fn, lower_module, MirLowerError};
pub use passes::alias::list_elems_reach;
pub use passes::bounds;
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
        for name in ["sum_even", "loop_ctrl", "main"] {
            let f = mir
                .functions
                .iter()
                .find(|f| f.name == name)
                .expect("function present");
            assert!(
                matches!(f.body, MirFnBody::Mir(_)),
                "expected `{name}` to lower to MIR, got {:?}",
                f.body
            );
        }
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
        let MirFnBody::Mir(body) = &f.body else {
            panic!("`{name}` is not lowered");
        };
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
fn grow(inout a: List[i64], inout b: List[i64], c: List[i64]) { a.push(b[0] + c[0]) }
fn by_type(inout a: List[i64], inout b: List[f64]) { let t = (both(&a, &b), 1) }
fn both(inout a: List[i64], inout b: List[f64]) -> i64 { 1 }
fn in_tuple(inout a: List[i64], inout b: List[i64], c: List[i64]) { let t = (trade(&a, &b), 1) }
fn in_closure(inout a: List[i64], inout b: List[i64]) {
    let f = fn[&a, &b]() { swap(&a, &b) }
    f()
}
fn fields(inout s: Two) { s.cur[0] = s.next[0] }
fn whole(inout s: Two) { flip(&s) }
fn through(inout s: Two) { whole(&s) }
fn reads(inout s: Two, n: i64) {
    s.cur[0] = s.next[0]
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
@soa
type P { x: f64, y: f64 }
fn keep(inout ps: List[P], i: usize, xs: Slice[f64]) -> f64 {
    let p = ps[i]
    ps[0usize] = p
    Simd[f64, 4].load(xs, i).sum()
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
        let MirFnBody::Mir(body) = &mut f.body else {
            panic!("`keep` is not lowered");
        };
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
}
