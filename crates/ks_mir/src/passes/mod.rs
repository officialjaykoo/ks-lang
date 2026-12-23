//! MIR analysis and transformation passes.
//!
//! Hosts the bounds checks that are not needed (`bounds`), from what is known about indices and
//! lengths (`facts`) and in copies of loop nests (`versioning`), the list of the others (`unproven`),
//! memory facts for optimizations (`alias`), array accesses of `@soa` elements (`soa`), constant
//! captures of `par for` (`par`), direct state-machine jump threading (`state_machine`), and serves as the
//! extension point for future CFG/copy/async passes.

pub mod alias;
pub mod bounds;
mod cfg;
pub mod facts;
pub mod par;
pub mod soa;
pub mod state_machine;
pub mod unproven;
pub mod versioning;

use std::collections::{HashMap, HashSet};

use ks_sema::{HirModule, HirRequires, LenEffect, TyTables};

use crate::ir::MirBody;

/// What passes know about the rest of the program.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub tables: TyTables<'a>,
    /// See `MirModule::len_fns`.
    pub len_fns: &'a HashSet<usize>,
    /// See `MirModule::len_effects`.
    pub len_effects: &'a HashMap<usize, LenEffect>,
    /// See `MirModule::requires`.
    pub requires: &'a HashMap<usize, Vec<HirRequires>>,
}

impl<'a> Cx<'a> {
    pub fn new(hir: &'a HirModule) -> Self {
        Self { tables: hir.tables(), len_fns: &hir.len_fns, requires: &hir.requires, len_effects: &hir.len_effects }
    }
}

/// Runs the MIR passes that look at one function on a freshly lowered `MirBody`. `loops`: its
/// `for` loops over `usize`.
pub fn run_passes(body: &mut MirBody, loops: &[versioning::ForLoop], cx: Cx<'_>) {
    soa::split_elements(body, cx.tables);
    let _ = state_machine::optimize_state_machines(body);
    versioning::version_loops(body, loops, cx);
}
