//! MIR analysis and transformation passes.
//!
//! Hosts flow-sensitive bounds analysis & loop-versioning planning (`bounds`),
//! memory facts for optimizations (`alias`), direct state-machine jump threading (`state_machine`), and serves as the
//! extension point for future CFG/copy/async passes.

pub mod alias;
pub mod bounds;
pub mod state_machine;

use crate::ir::MirBody;

/// Runs all enabled MIR optimization passes on a freshly lowered `MirBody`.
pub fn run_passes(body: &mut MirBody) {
    let _ = state_machine::optimize_state_machines(body);
}
