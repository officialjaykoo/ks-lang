//! MIR analysis and transformation passes.
//!
//! Hosts the bounds checks that are not needed (`bounds`), from what is known about indices and
//! lengths (`facts`, `lengths`) and in copies of loop nests (`versioning`), the list of the others (`unproven`),
//! memory facts for optimizations (`alias`), array accesses of `@soa` elements (`soa`), constant
//! captures of `par for` (`par`), the memory of regions in loops (`regions`), direct state-machine jump threading
//! (`state_machine`), the functions that may wait (`suspend`), and what the ends of values
//! call (`drops`).

pub mod alias;
pub mod bounds;
pub mod cfg;
pub mod drops;
pub mod facts;
pub mod in_place;
pub mod lengths;
pub mod par;
pub mod regions;
pub mod soa;
pub mod state_machine;
pub mod suspend;
pub mod switches;
pub mod unproven;
pub mod versioning;

use std::collections::{HashMap, HashSet};

use ks_sema::{HirModule, HirRequires, LenEffect, LenFn, TyTables};
use ks_syntax::BinOp;

use crate::ir::MirBody;

/// What passes know about the rest of the program.
#[derive(Clone, Copy)]
pub struct Cx<'a> {
    pub tables: TyTables<'a>,
    /// Whether there are lists of `@soa` types.
    pub has_soa: bool,
    /// See `MirModule::len_fns`.
    pub len_fns: &'a HashMap<usize, LenFn>,
    /// See `MirModule::len_effects`.
    pub len_effects: &'a HashMap<usize, LenEffect>,
    /// See `MirModule::requires`.
    pub requires: &'a HashMap<usize, Vec<HirRequires>>,
    /// See `MirModule::bit_ops`.
    pub bit_ops: &'a HashMap<usize, BinOp>,
    /// See `lengths::kept`. `None` before all functions are there.
    pub kept: Option<&'a HashSet<(usize, usize)>>,
    /// How much the prover may do: what the jobs up to this one of `docs/design/ks-mir.md` have. For `bench/mir`, until the KS prover has
    /// all of it.
    pub level: u8,
}

impl<'a> Cx<'a> {
    pub fn new(hir: &'a HirModule) -> Self {
        Self {
            tables: hir.tables(),
            has_soa: hir.structs.iter().any(|s| s.soa_elem.is_some()),
            len_fns: &hir.len_fns,
            requires: &hir.requires,
            len_effects: &hir.len_effects,
            bit_ops: &hir.bit_ops,
            kept: None,
            level: u8::MAX,
        }
    }
}

/// Runs the MIR passes that look at one function on a freshly lowered `MirBody`.
pub fn run_passes(body: &mut MirBody, cx: Cx<'_>) {
    if cx.has_soa {
        soa::split_elements(body, cx.tables);
    }
    // See `level`: the KS compiler does not do this yet.
    if cx.level > 16 {
        let _ = state_machine::optimize_state_machines(body);
    }
}
