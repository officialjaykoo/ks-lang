//! Mid-level CFG intermediate representation (`ks_mir`) for KS-Lang.
//!
//! Sits between `ks_sema` (`HirModule`) and `ks_codegen` (LLVM IR) with zero LLVM dependency.

pub mod ir;
pub mod lower;
pub mod passes;
pub mod pretty;
pub mod verify;

pub use ir::*;
pub use lower::{lower_fn, lower_module, MirLowerError};
pub use passes::bounds;
pub use pretty::{format_mir_body, format_mir_module};
pub use verify::{verify_body, verify_module, VerifyError};

#[cfg(test)]
mod tests {
    use super::*;

    fn lower_src(src: &str) -> (ks_sema::HirModule, MirModule) {
        let ast = ks_syntax::parse(src).expect("parse");
        let hir = ks_sema::check_module(&ast).expect("sema check");
        let mir = lower_module(&hir);
        verify_module(&mir).expect("MIR verify");
        (hir, mir)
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
        let (hir, mir) = lower_src(src);
        let dumped = format_mir_module(&mir, &hir);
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
        let (hir, mir) = lower_src(src);
        let dumped = format_mir_module(&mir, &hir);
        assert!(dumped.contains("[cold]"), "expected [cold] marker in MIR:\n{dumped}");
    }
}
