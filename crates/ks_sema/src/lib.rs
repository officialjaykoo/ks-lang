//! Semantic analysis and typed HIR for KS-Lang.

pub mod check;
pub mod hir;

pub use check::{check_module, SemaError};
pub use hir::*;
