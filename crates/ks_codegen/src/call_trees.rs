//! Keeps LLVM from joining a large program into one function.
//!
//! LLVM inlines a function that is called at one place whatever its size. In a large program whole
//! subtrees of the calls from `main` are like that, and several passes take more than linear time in
//! the size of a function: half of a program of 50 000 lines ended up in `main`, which doubled the
//! time of the build.

use std::collections::{HashMap, HashSet};

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::context::Context;
use inkwell::llvm_sys::prelude::LLVMValueRef;
use inkwell::module::{Linkage, Module};
use inkwell::values::{AsValueRef, BasicValue, CallSiteValue, FunctionValue, InstructionOpcode};

/// A function gets no more than this many instructions, counted before any optimization, from
/// functions that only it calls. No benchmark or example is that large.
const MAX_TREE: usize = 30_000;

/// What is smaller than this is inlined anyway: there the cost of a call may count.
const MIN_CALLEE: usize = 1_000;

struct Function<'ctx> {
    value: FunctionValue<'ctx>,
    size: usize,
    /// Functions of the program that it calls.
    calls: Vec<usize>,
}

/// Marks functions `noinline` where a tree of functions with one call each becomes too large.
pub(crate) fn split<'ctx>(ctx: &'ctx Context, module: &Module<'ctx>) {
    let mut all: Vec<Function<'ctx>> = Vec::new();
    let mut ids: HashMap<LLVMValueRef, usize> = HashMap::new();
    for value in module.get_functions().filter(|f| f.count_basic_blocks() > 0) {
        ids.insert(value.as_value_ref(), all.len());
        all.push(Function { value, size: 0, calls: Vec::new() });
    }
    for f in &mut all {
        for block in f.value.get_basic_block_iter() {
            for i in block.get_instructions() {
                f.size += 1;
                if i.get_opcode() == InstructionOpcode::Call
                    && let Ok(call) = CallSiteValue::try_from(i)
                    && let Some(callee) = call.get_called_fn_value()
                    && let Some(id) = ids.get(&callee.as_value_ref())
                {
                    f.calls.push(*id);
                }
            }
        }
    }
    if all.iter().map(|f| f.size).sum::<usize>() <= MAX_TREE {
        return;
    }
    let is_used_once = |f: &Function| {
        let only = f.value.as_global_value().as_pointer_value().get_first_use();
        matches!(f.value.get_linkage(), Linkage::Private | Linkage::Internal)
            && only.is_some_and(|u| u.get_next_use().is_none())
    };
    let once: Vec<bool> = all.iter().map(is_used_once).collect();
    let noinline = ctx.create_enum_attribute(Attribute::get_named_enum_kind_id("noinline"), 0);

    // Callees first. A function that is used once has one caller, so each is seen once.
    let mut tree: Vec<Option<usize>> = vec![None; all.len()];
    let mut open: HashSet<usize> = HashSet::new();
    for root in 0..all.len() {
        let mut stack = vec![root];
        while let Some(&f) = stack.last() {
            if tree[f].is_some() {
                stack.pop();
                continue;
            }
            let joins = |c: &&usize| once[**c] && **c != f;
            if open.insert(f) {
                stack.extend(all[f].calls.iter().filter(joins).filter(|c| tree[**c].is_none() && !open.contains(c)));
                continue;
            }
            let mut size = all[f].size;
            for c in all[f].calls.iter().filter(joins) {
                let more = tree[*c].unwrap_or(0);
                if more >= MIN_CALLEE && size + more > MAX_TREE {
                    all[*c].value.add_attribute(AttributeLoc::Function, noinline);
                } else {
                    size += more;
                }
            }
            tree[f] = Some(size);
            stack.pop();
        }
    }
}
