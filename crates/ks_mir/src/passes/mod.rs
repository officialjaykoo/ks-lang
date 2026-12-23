//! MIR analysis and transformation passes.
//!
//! Hosts flow-sensitive bounds analysis & loop-versioning planning (`bounds`),
//! memory facts for optimizations (`alias`), array accesses of `@soa` elements (`soa`), constant
//! captures of `par for` (`par`), direct state-machine jump threading (`state_machine`), and serves as the
//! extension point for future CFG/copy/async passes.

pub mod alias;
pub mod bounds;
pub mod par;
pub mod soa;
pub mod state_machine;

use ks_sema::TyTables;

use crate::ir::MirBody;

/// Runs all enabled MIR optimization passes on a freshly lowered `MirBody`.
pub fn run_passes(body: &mut MirBody, tables: TyTables<'_>) {
    soa::split_elements(body, tables);
    let _ = state_machine::optimize_state_machines(body);
}
