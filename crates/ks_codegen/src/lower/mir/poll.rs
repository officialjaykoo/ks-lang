//! Functions that may wait: see `ks_mir::passes::suspend`.
//!
//! Each gets a function `F.poll(frame, task) -> bool` that runs until `F` is done (`true`) or has to
//! wait (`false`), and goes on from there the next time. The frame holds, in this order: the number
//! of the point to go on at, the parameters, the result, the locals that something may point to,
//! space for the locals that a wait has to keep, the frame of the callee, and temporaries.
//!
//! The other locals live in registers and on the stack as in any function. They are written to the
//! frame only on the way out of a call that has to wait, so a call that does not wait costs little
//! more than any other.
//!
//! `F` itself, with its usual signature, blocks the thread until the frame is done. Only the start of
//! the program, tests and threads use it.

use std::cell::Cell;
use std::collections::HashMap;

use inkwell::attributes::AttributeLoc;
use inkwell::basic_block::BasicBlock;
use inkwell::module::Linkage;
use inkwell::types::FunctionType;
use inkwell::values::{BasicMetadataValueEnum, BasicValue, BasicValueEnum, FunctionValue, GlobalValue, IntValue, PointerValue};
use inkwell::AddressSpace;

use ks_mir::{
    is_by_pointer, LocalId, MirArg, MirBody, MirFn, MirParam, Operand, Suspend, SuspendCallee, TerminatorKind, Ty, RETURN_PLACE,
};
use ks_syntax::ParamConv;

use crate::CodegenError;

use super::super::types::{fn_uses_sret, ty_abi_size_align};
use super::{b_err, Ending, Lowerer};

/// Where the frame of a closure holds the address of what it captured: behind the state.
const CLOSURE_PARAM: u64 = 8;

/// The frame of a function, for those who call it.
#[derive(Clone)]
pub(in crate::lower) struct FrameLayout<'ctx> {
    poll: FunctionValue<'ctx>,
    size: u64,
    align: u64,
    params: Vec<u64>,
    /// `None` for `()`.
    result: Option<u64>,
}

/// While the code of a `poll` function is made.
pub(in crate::lower) struct Poll<'a, 'ctx> {
    frame: PointerValue<'ctx>,
    pub(in crate::lower) task: PointerValue<'ctx>,
    suspend: &'a Suspend,
    /// Where each local that a wait has to keep is kept.
    kept: HashMap<LocalId, u64>,
    /// The frame of the callee, from the entry block: a wait goes on in the middle of a call.
    callee: PointerValue<'ctx>,
    end: Cell<u64>,
    align: Cell<u64>,
    /// Where to go on after the wait at each point.
    resume: Vec<BasicBlock<'ctx>>,
}

/// Puts one more value of this size and alignment behind the others.
fn place(end: &mut u64, align: &mut u64, (size, a): (u64, u64)) -> u64 {
    let at = end.next_multiple_of(a.max(1));
    *end = at + size;
    *align = (*align).max(a);
    at
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    pub(in crate::lower) fn poll_fn_type(&self) -> FunctionType<'ctx> {
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        self.ctx.bool_type().fn_type(&[ptr_t.into(), ptr_t.into()], false)
    }

    fn size_align(&self, ty: &Ty) -> (u64, u64) {
        let (size, align) = ty_abi_size_align(ty, self.layouts);
        (u64::from(size), u64::from(align).max(self.ty_align(ty)))
    }

    /// Size and alignment of what the slot of a local holds.
    fn slot_shape(&self, mir: &MirBody, l: LocalId) -> (u64, u64) {
        if is_by_pointer(mir, l) { (8, 8) } else { self.size_align(&mir.locals[l.0 as usize].ty) }
    }

    /// `F.poll` and `F` for a function that may wait. Its callees are done.
    pub(in crate::lower) fn lower_waiting_fn(
        &mut self,
        f: &'a MirFn,
        suspend: &'a Suspend,
        fn_val: FunctionValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let mir = &f.body;
        let ptr_t = self.ctx.ptr_type(AddressSpace::default());
        let (mut end, mut align) = (4u64, 8u64);
        let params: Vec<u64> = mir.params.iter().map(|&p| place(&mut end, &mut align, self.slot_shape(mir, p))).collect();
        let result = (*mir.ret_ty() != Ty::Unit).then(|| place(&mut end, &mut align, self.size_align(mir.ret_ty())));
        let ids = || (0..mir.locals.len()).map(|i| LocalId(i as u32)).filter(|&id| id != RETURN_PLACE);
        let is_pinned = |id: LocalId| suspend.pinned[id.0 as usize];
        let mut pinned = HashMap::new();
        for id in ids().filter(|&id| is_pinned(id)) {
            pinned.insert(id, place(&mut end, &mut align, self.slot_shape(mir, id)));
        }
        // The checks of `KSC_CHECK_PROOFS` read locals that the program does not need any more.
        let keeps_all = self.proof_check.is_some();
        let keeps = |id: LocalId| {
            // A parameter that is a pointer is read from its own slot each time.
            let own = !is_pinned(id) && !(mir.params.contains(&id) && is_by_pointer(mir, id));
            own && (keeps_all || suspend.points.iter().any(|p| p.live.contains(&id)))
        };
        let mut kept = HashMap::new();
        for id in ids().filter(|&id| keeps(id)) {
            kept.insert(id, place(&mut end, &mut align, self.slot_shape(mir, id)));
        }
        let callees = suspend.points.iter().filter_map(|p| match p.callee {
            SuspendCallee::Park => None,
            SuspendCallee::Fn(g) | SuspendCallee::GroupEnd(g) => Some(&self.frames[&g]),
        });
        let area = callees.fold((0, 1), |(s, a), l| (s.max(l.size), a.max(l.align)));
        let callee = place(&mut end, &mut align, area);

        let name = format!("{}.poll", f.name);
        let poll = self.module.add_function(&name, self.poll_fn_type(), Some(Linkage::Private));
        for a in fn_val.attributes(AttributeLoc::Function) {
            poll.add_attribute(AttributeLoc::Function, a);
        }
        self.code_fn = Some(f);
        self.in_place = Default::default();
        self.code_at.set(f.span);
        self.code_block.set(0);
        let entry = self.ctx.append_basic_block(poll, "entry");
        self.builder.position_at_end(entry);
        if let Some(ref mut dbg) = self.debug {
            let loc = dbg.begin_function(self.ctx, f, &name, poll);
            self.builder.set_current_debug_location(loc);
        }
        self.in_relaxed = f.relaxed;
        self.populate_list_param_alias_md(mir, &name);
        let frame = poll.get_nth_param(0).expect("the frame").into_pointer_value();
        let task = poll.get_nth_param(1).expect("the task").into_pointer_value();

        let mut locals = Vec::with_capacity(mir.locals.len());
        let mut borrow_ptr_slots = Vec::with_capacity(mir.locals.len());
        // Parameters that are values start as a copy of what the caller put into the frame.
        let mut copied = Vec::new();
        for (i, decl) in mir.locals.iter().enumerate() {
            let id = LocalId(i as u32);
            let param = mir.params.iter().position(|&p| p == id);
            borrow_ptr_slots.push(decl.is_param_ptr && param.is_none());
            let at = if id == RETURN_PLACE && result.is_some() {
                self.in_frame(frame, result.expect("checked"))?
            } else if let Some(p) = param.filter(|_| is_by_pointer(mir, id)) {
                let slot = self.in_frame(frame, params[p])?;
                self.builder.build_load(ptr_t, slot, "param").map_err(b_err)?.into_pointer_value()
            } else if let Some(&at) = pinned.get(&id) {
                self.in_frame(frame, at)?
            } else {
                let ty = if decl.is_param_ptr { ptr_t.into() } else { self.lower_ty(&decl.ty) };
                let at = self.builder.build_alloca(ty, decl.name.as_deref().unwrap_or("tmp")).map_err(b_err)?;
                if let Some(iv) = at.as_instruction() {
                    let _ = iv.set_alignment(self.slot_shape(mir, id).1 as u32);
                }
                at
            };
            if let Some(p) = param.filter(|_| !is_by_pointer(mir, id)) {
                copied.push((at, params[p], self.slot_shape(mir, id)));
            }
            locals.push(at);
        }

        let mir_bbs: Vec<BasicBlock<'ctx>> = (mir.blocks.iter().enumerate())
            .map(|(i, b)| self.ctx.append_basic_block(poll, &b.label.map_or_else(|| format!("mir.bb{i}"), str::to_string)))
            .collect();
        let start = self.ctx.append_basic_block(poll, "start");
        let never = self.ctx.append_basic_block(poll, "never");
        let resume: Vec<_> = suspend.points.iter().map(|_| self.ctx.append_basic_block(poll, "resume")).collect();
        let callee = self.in_frame(frame, callee)?;
        let i32_t = self.ctx.i32_type();
        let state = self.builder.build_load(i32_t, frame, "state").map_err(b_err)?.into_int_value();
        let mut cases = vec![(i32_t.const_zero(), start)];
        cases.extend(resume.iter().enumerate().map(|(i, &b)| (i32_t.const_int(i as u64 + 1, false), b)));
        self.builder.build_switch(state, never, &cases).map_err(b_err)?;
        self.builder.position_at_end(never);
        self.builder.build_unreachable().map_err(b_err)?;
        self.builder.position_at_end(start);
        for (at, from, shape) in copied {
            let from = self.in_frame(frame, from)?;
            self.copy_value(at, from, shape)?;
        }
        self.builder.build_unconditional_branch(mir_bbs[0]).map_err(b_err)?;

        self.poll = Some(Poll { frame, task, suspend, kept, callee, end: Cell::new(end), align: Cell::new(align), resume });
        self.lower_blocks(mir, poll, &locals, &borrow_ptr_slots, &mir_bbs, Ending::Poll)?;
        let done = self.poll.take().expect("set above");
        if let Some(ref mut dbg) = self.debug {
            self.builder.unset_current_debug_location();
            dbg.end_function();
        }
        let align = done.align.get();
        let layout = FrameLayout { poll, size: done.end.get().next_multiple_of(align), align, params, result };
        self.frames.insert(f.fn_id, layout);
        self.emit_blocking(f, fn_val)
    }

    fn in_frame(&self, frame: PointerValue<'ctx>, at: u64) -> Result<PointerValue<'ctx>, CodegenError> {
        let at = self.ctx.i64_type().const_int(at, false);
        unsafe { self.builder.build_in_bounds_gep(self.ctx.i8_type(), frame, &[at], "frame.p").map_err(b_err) }
    }

    fn copy_value(&self, to: PointerValue<'ctx>, from: PointerValue<'ctx>, (size, align): (u64, u64)) -> Result<(), CodegenError> {
        let n = self.ctx.i64_type().const_int(size, false);
        self.builder.build_memcpy(to, align as u32, from, align as u32, n).map_err(b_err)?;
        Ok(())
    }

    /// A temporary that something may still point to after a wait.
    pub(in crate::lower) fn build_lasting_temp(&self, ty: &Ty, name: &str) -> Result<PointerValue<'ctx>, CodegenError> {
        let Some(p) = &self.poll else { return self.build_entry_alloca_for_ty(ty, name) };
        let (mut end, mut align) = (p.end.get(), p.align.get());
        let at = place(&mut end, &mut align, self.size_align(ty));
        p.end.set(end);
        p.align.set(align);
        self.in_frame(p.frame, at)
    }

    /// The end of block `block`, if the function may wait there.
    pub(super) fn lower_suspend_point(
        &mut self,
        block: usize,
        mir: &'a MirBody,
        locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        mir_bbs: &[BasicBlock<'ctx>],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<bool, CodegenError> {
        let Some(p) = &self.poll else { return Ok(false) };
        let Some(number) = p.suspend.points.iter().position(|s| s.block.0 as usize == block) else { return Ok(false) };
        let (frame, task, area, resume, point) = (p.frame, p.task, p.callee, p.resume[number], &p.suspend.points[number]);
        let mut kept: Vec<(LocalId, u64)> = p.kept.iter().map(|(l, at)| (*l, *at)).collect();
        kept.retain(|(l, _)| self.proof_check.is_some() || point.live.contains(l));
        kept.sort_unstable();
        let term = mir.blocks[block].terminator.as_ref().expect("terminated");

        // `run` calls the callee, now and each time after a wait.
        let run = self.ctx.append_basic_block(fn_val, "run");
        let wait = self.ctx.append_basic_block(fn_val, "wait");
        let done = self.ctx.append_basic_block(fn_val, "done");
        let i32_t = self.ctx.i32_type();
        let mut result = None;
        let target = match (&term.kind, point.callee) {
            (TerminatorKind::Call { target, .. }, SuspendCallee::Park) => {
                self.builder.build_unconditional_branch(wait).map_err(b_err)?;
                self.builder.position_at_end(run);
                self.builder.build_unconditional_branch(done).map_err(b_err)?;
                *target
            }
            (TerminatorKind::Call { args, destination, target, .. }, SuspendCallee::Fn(g)) => {
                let layout = self.frames[&g].clone();
                let callee = &self.mir.functions[g];
                for (i, (a, &at)) in args.iter().zip(&layout.params).enumerate() {
                    let v = match a {
                        MirArg::Operand(op) if !is_by_pointer(&callee.body, callee.body.params[i]) => {
                            self.lower_mir_operand(op, mir, locals, borrow_ptr_slots, fn_val)?
                        }
                        a => self.lasting_arg(a, &callee.params[i], mir, locals, borrow_ptr_slots, fn_val)?.into(),
                    };
                    let slot = self.in_frame(area, at)?;
                    self.builder.build_store(slot, v).map_err(b_err)?;
                }
                result = destination.as_ref().zip(layout.result);
                self.run_callee(&layout, area, task, [run, wait, done])?;
                *target
            }
            (TerminatorKind::Drop { place, target }, SuspendCallee::GroupEnd(g)) => {
                let layout = self.frames[&g].clone();
                // The first and only field is the address of the group.
                let group = self.mir_place_ptr(place, mir, locals, borrow_ptr_slots, fn_val)?;
                let group = self.builder.build_load(self.ctx.i64_type(), group, "group").map_err(b_err)?;
                let slot = self.in_frame(area, layout.params[0])?;
                self.builder.build_store(slot, group).map_err(b_err)?;
                self.run_callee(&layout, area, task, [run, wait, done])?;
                Some(*target)
            }
            _ => unreachable!("a point is a call or the end of a group"),
        };

        self.builder.position_at_end(wait);
        for &(l, at) in &kept {
            let to = self.in_frame(frame, at)?;
            self.copy_value(to, locals[l.0 as usize], self.slot_shape(mir, l))?;
        }
        self.builder.build_store(frame, i32_t.const_int(number as u64 + 1, false)).map_err(b_err)?;
        self.builder.build_return(Some(&self.ctx.bool_type().const_zero())).map_err(b_err)?;

        self.builder.position_at_end(resume);
        for &(l, at) in &kept {
            let from = self.in_frame(frame, at)?;
            self.copy_value(locals[l.0 as usize], from, self.slot_shape(mir, l))?;
        }
        self.builder.build_unconditional_branch(run).map_err(b_err)?;

        self.builder.position_at_end(done);
        if let Some((d, at)) = result {
            let from = self.in_frame(area, at)?;
            let to = self.mir_place_ptr(d, mir, locals, borrow_ptr_slots, fn_val)?;
            self.copy_value(to, from, self.size_align(&d.ty))?;
        }
        match target {
            Some(t) => self.builder.build_unconditional_branch(mir_bbs[t.0 as usize]).map_err(b_err)?,
            None => self.builder.build_unreachable().map_err(b_err)?,
        };
        Ok(true)
    }

    fn run_callee(
        &self,
        layout: &FrameLayout<'ctx>,
        area: PointerValue<'ctx>,
        task: PointerValue<'ctx>,
        [run, wait, done]: [BasicBlock<'ctx>; 3],
    ) -> Result<(), CodegenError> {
        self.builder.build_store(area, self.ctx.i32_type().const_zero()).map_err(b_err)?;
        self.builder.build_unconditional_branch(run).map_err(b_err)?;
        self.builder.position_at_end(run);
        let is_done = self.builder.build_call(layout.poll, &[area.into(), task.into()], "done").map_err(b_err)?;
        let is_done = is_done.try_as_basic_value().basic().expect("a bool").into_int_value();
        self.builder.build_conditional_branch(is_done, done, wait).map_err(b_err)?;
        Ok(())
    }

    /// The address of an argument that the callee gets as a pointer. It stays valid during a wait: a
    /// place lies in the frame, as `Suspend::pinned` says, or behind a pointer.
    fn lasting_arg(
        &mut self,
        arg: &MirArg,
        param: &MirParam,
        mir: &'a MirBody,
        locals: &[PointerValue<'ctx>],
        borrow_ptr_slots: &[bool],
        fn_val: FunctionValue<'ctx>,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        let op = match arg {
            MirArg::Inout(p) => return self.mir_place_ptr(p, mir, locals, borrow_ptr_slots, fn_val),
            MirArg::Operand(Operand::Copy(p) | Operand::Move(p)) if param.conv == ParamConv::Let => {
                return self.mir_place_ptr(p, mir, locals, borrow_ptr_slots, fn_val);
            }
            MirArg::Operand(op) => op,
        };
        let slot = self.build_lasting_temp(&param.ty, "arg")?;
        let v = self.lower_mir_operand(op, mir, locals, borrow_ptr_slots, fn_val)?;
        self.builder.build_store(slot, v).map_err(b_err)?;
        Ok(slot)
    }

    /// `F` for the start of a program, a test or a thread: runs a frame on the stack.
    fn emit_blocking(&mut self, f: &'a MirFn, fn_val: FunctionValue<'ctx>) -> Result<(), CodegenError> {
        let layout = self.frames[&f.fn_id].clone();
        self.builder.unset_current_debug_location();
        let entry = self.ctx.append_basic_block(fn_val, "entry");
        self.builder.position_at_end(entry);
        let bytes = self.ctx.i8_type().array_type(layout.size as u32);
        let frame = self.builder.build_alloca(bytes, "frame").map_err(b_err)?;
        if let Some(iv) = frame.as_instruction() {
            let _ = iv.set_alignment(layout.align as u32);
        }
        let has_sret = fn_uses_sret(f, self.layouts);
        self.builder.build_store(frame, self.ctx.i32_type().const_zero()).map_err(b_err)?;
        for (i, &at) in layout.params.iter().enumerate() {
            let slot = self.in_frame(frame, at)?;
            let v = fn_val.get_nth_param(i as u32 + u32::from(has_sret)).expect("a parameter");
            self.builder.build_store(slot, v).map_err(b_err)?;
        }
        let i64_t = self.ctx.i64_type();
        let code = layout.poll.as_global_value().as_pointer_value();
        let code = self.builder.build_ptr_to_int(code, i64_t, "code").map_err(b_err)?;
        let at = self.builder.build_ptr_to_int(frame, i64_t, "frame.a").map_err(b_err)?;
        let block_on = self.mir.task_fns.expect("a function waits").block_on;
        self.call_std_fn(block_on, &[code.into(), at.into()])?;
        let ty = &f.ret_ty;
        let result: Option<BasicValueEnum<'ctx>> = match layout.result {
            None => None,
            Some(at) => {
                let from = self.in_frame(frame, at)?;
                if has_sret {
                    let to = fn_val.get_nth_param(0).expect("the result").into_pointer_value();
                    self.copy_value(to, from, self.size_align(ty))?;
                    None
                } else if ty.is_aggregate() {
                    Some(self.load_scalarized(self.lower_ty(ty), from)?)
                } else {
                    Some(self.builder.build_load(self.lower_ty(ty), from, "ret.v").map_err(b_err)?)
                }
            }
        };
        self.builder.build_return(result.as_ref().map(|v| v as &dyn BasicValue<'ctx>)).map_err(b_err)?;
        Ok(())
    }

    /// Calls one of `TaskFns` or `JobFns`, which take and return numbers.
    pub(in crate::lower) fn call_std_fn(
        &mut self,
        id: usize,
        args: &[BasicMetadataValueEnum<'ctx>],
    ) -> Result<Option<BasicValueEnum<'ctx>>, CodegenError> {
        let mut args = args.to_vec();
        self.push_caller(id, &mut args)?;
        let call = self.builder.build_call(self.fns.get(id), &args, "").map_err(b_err)?;
        Ok(call.try_as_basic_value().basic())
    }

    /// The address of a new group. It is odd if the function that code is made for ends its groups by
    /// waiting as a task: `std/core/tasks.ks` has those groups, and `std/core/jobs.ks` the others.
    pub(in crate::lower) fn new_group(&mut self) -> Result<BasicValueEnum<'ctx>, CodegenError> {
        let ends = |s: &ks_mir::SuspendPoint| matches!(s.callee, SuspendCallee::GroupEnd(_));
        let id = if self.poll.as_ref().is_some_and(|p| p.suspend.points.iter().any(ends)) {
            self.mir.task_fns.expect("a function waits").group_new
        } else {
            self.mir.job_fns.expect("a group").group_new
        };
        Ok(self.call_std_fn(id, &[])?.expect("an address"))
    }

    /// True if the task may wait, so that its group is one of those with an odd address.
    pub(in crate::lower) fn closure_waits(&self, closure_id: usize) -> bool {
        self.mir.suspends.get(self.mir.closures[closure_id].call_fn_id).is_some()
    }

    /// Starts a task. Its memory holds what the closure captured, and its frame if it may wait. The frame
    /// may not be known yet: the task may call the function that starts it. Returns the cell for its
    /// result, unless it returns `()`; its address is also the last word of the header of the task.
    pub(in crate::lower) fn start_task(
        &mut self,
        group: BasicValueEnum<'ctx>,
        closure_id: usize,
        env: BasicValueEnum<'ctx>,
    ) -> Result<Option<IntValue<'ctx>>, CodegenError> {
        let i64_t = self.ctx.i64_type();
        let waits = self.closure_waits(closure_id);
        let run = self.task_run_fn(closure_id)?;
        let fns = self.mir.job_fns.expect("a group");
        let code = self.builder.build_ptr_to_int(run.as_global_value().as_pointer_value(), i64_t, "code").map_err(b_err)?;
        let size = if waits {
            let size = self.task_const(closure_id, "size").as_pointer_value();
            self.builder.build_load(i64_t, size, "size").map_err(b_err)?.into_int_value()
        } else {
            let (size, align) = self.size_align(&Ty::Struct(self.mir.closures[closure_id].env_struct_id));
            assert!(align <= 64, "the memory of a task is aligned to 64 bytes");
            i64_t.const_int(size, false)
        };
        let mem = self.call_std_fn(fns.task_new, &[group.into(), size.into(), code.into()])?;
        let mem = mem.expect("an address").into_int_value();
        let at = self.builder.build_int_to_ptr(mem, self.ctx.ptr_type(AddressSpace::default()), "task.m").map_err(b_err)?;
        self.builder.build_store(at, env).map_err(b_err)?;
        if waits {
            let frame_at = self.task_const(closure_id, "frame").as_pointer_value();
            let frame_at = self.builder.build_load(i64_t, frame_at, "frame.at").map_err(b_err)?.into_int_value();
            let frame = unsafe { self.builder.build_in_bounds_gep(self.ctx.i8_type(), at, &[frame_at], "frame").map_err(b_err)? };
            self.builder.build_store(frame, self.ctx.i32_type().const_zero()).map_err(b_err)?;
            let slot = self.in_frame(frame, CLOSURE_PARAM)?;
            self.builder.build_store(slot, at).map_err(b_err)?;
        }
        let ret_ty = &self.mir.closures[closure_id].ret_ty;
        let cell = if *ret_ty == Ty::Unit {
            None
        } else {
            let (size, align) = self.size_align(ret_ty);
            assert!(align <= 64, "the result of a task is aligned to 64 bytes");
            let new = self.mir.cell_fns.expect("a task with a result").new;
            let cell = self.call_std_fn(new, &[i64_t.const_int(size, false).into(), group.into()])?.expect("an address");
            let slot = self.cell_slot(at)?;
            self.builder.build_store(slot, cell).map_err(b_err)?;
            Some(cell.into_int_value())
        };
        self.call_std_fn(fns.task_start, &[mem.into()])?;
        Ok(cell)
    }

    /// Where the header of a task has the address of the cell for its result.
    fn cell_slot(&self, mem: PointerValue<'ctx>) -> Result<PointerValue<'ctx>, CodegenError> {
        let back = self.ctx.i64_type().const_int(-8i64 as u64, true);
        unsafe { self.builder.build_in_bounds_gep(self.ctx.i8_type(), mem, &[back], "cell.p").map_err(b_err) }
    }

    /// Runs a task: `(memory, task) -> done`. `emit_task_runs` gives it a body if the task may wait.
    fn task_run_fn(&mut self, closure_id: usize) -> Result<FunctionValue<'ctx>, CodegenError> {
        let waits = self.closure_waits(closure_id);
        let name = format!("__ks_task_{closure_id}");
        let name = if waits { name } else { self.mv_trampoline_name(name) };
        if let Some(f) = self.module.get_function(&name) {
            return Ok(f);
        }
        let f = self.module.add_function(&name, self.poll_fn_type(), Some(Linkage::Private));
        if waits {
            self.task_runs.push((closure_id, f));
            return Ok(f);
        }
        self.stamp_mv_attrs_if_active(f);
        let saved = (self.builder.get_insert_block(), self.builder.get_current_debug_location());
        self.emit_task_run(f, closure_id, None)?;
        if let Some(bb) = saved.0 {
            self.builder.position_at_end(bb);
        }
        if let Some(loc) = saved.1 {
            self.builder.set_current_debug_location(loc);
        }
        Ok(f)
    }

    /// A number about the memory of a task, which `emit_task_runs` sets.
    fn task_const(&self, closure_id: usize, what: &str) -> GlobalValue<'ctx> {
        let name = format!("__ks_task_{closure_id}.{what}");
        self.module.get_global(&name).unwrap_or_else(|| {
            let g = self.module.add_global(self.ctx.i64_type(), None, &name);
            g.set_linkage(Linkage::Private);
            g.set_constant(true);
            g
        })
    }

    /// What `start_task` left open, when all frames are known.
    pub(in crate::lower) fn emit_task_runs(&mut self) -> Result<(), CodegenError> {
        while let Some((closure_id, run)) = self.task_runs.pop() {
            let cls = &self.mir.closures[closure_id];
            let (mut end, mut align) = self.size_align(&Ty::Struct(cls.env_struct_id));
            let layout = self.frames[&cls.call_fn_id].clone();
            let frame_at = place(&mut end, &mut align, (layout.size, layout.align));
            assert!(align <= 64, "the memory of a task is aligned to 64 bytes");
            assert!(layout.params == [CLOSURE_PARAM], "a task gets what it captured");
            for (what, v) in [("size", end), ("frame", frame_at)] {
                self.task_const(closure_id, what).set_initializer(&self.ctx.i64_type().const_int(v, false));
            }
            self.emit_task_run(run, closure_id, Some((&layout, frame_at)))?;
        }
        Ok(())
    }

    fn emit_task_run(
        &mut self,
        f: FunctionValue<'ctx>,
        closure_id: usize,
        frame: Option<(&FrameLayout<'ctx>, u64)>,
    ) -> Result<(), CodegenError> {
        let cls = &self.mir.closures[closure_id];
        let env_ty = Ty::Struct(cls.env_struct_id);
        self.builder.unset_current_debug_location();
        let entry = self.ctx.append_basic_block(f, "entry");
        self.builder.position_at_end(entry);
        let mem = f.get_nth_param(0).expect("the memory").into_pointer_value();
        let task = f.get_nth_param(1).expect("the task").into_pointer_value();
        let bool_t = self.ctx.bool_type();
        let ret_ty = &cls.ret_ty;
        let has_result = *ret_ty != Ty::Unit;
        let out = |this: &mut Self| -> Result<(BasicValueEnum<'ctx>, PointerValue<'ctx>), CodegenError> {
            let slot = this.cell_slot(mem)?;
            let cell = this.builder.build_load(this.ctx.i64_type(), slot, "cell").map_err(b_err)?;
            let ptr_t = this.ctx.ptr_type(AddressSpace::default());
            let at = this.builder.build_int_to_ptr(cell.into_int_value(), ptr_t, "cell.at").map_err(b_err)?;
            Ok((cell, this.in_frame(at, 64)?))
        };
        let mut result = None;
        match frame {
            Some((layout, at)) => {
                let frame = self.in_frame(mem, at)?;
                let is_done = self.builder.build_call(layout.poll, &[frame.into(), task.into()], "done").map_err(b_err)?;
                let is_done = is_done.try_as_basic_value().basic().expect("a bool").into_int_value();
                let (done, wait) = (self.ctx.append_basic_block(f, "end"), self.ctx.append_basic_block(f, "wait"));
                self.builder.build_conditional_branch(is_done, done, wait).map_err(b_err)?;
                self.builder.position_at_end(wait);
                self.builder.build_return(Some(&bool_t.const_zero())).map_err(b_err)?;
                self.builder.position_at_end(done);
                if let Some(from) = layout.result {
                    let from = self.in_frame(frame, from)?;
                    let (cell, to) = out(self)?;
                    self.copy_value(to, from, self.size_align(ret_ty))?;
                    result = Some((cell, to));
                }
            }
            None => {
                let mut args = vec![mem.into()];
                if has_result {
                    result = Some(out(self)?);
                }
                let by_pointer = super::super::types::ty_uses_sret(ret_ty, self.layouts);
                if let Some((_, to)) = result.filter(|_| by_pointer) {
                    args.insert(0, to.into());
                }
                self.push_caller(cls.call_fn_id, &mut args)?;
                let call_fn = self.resolve_mv_helper(cls.call_fn_id);
                let call = self.builder.build_call(call_fn, &args, "").map_err(b_err)?;
                if let Some((_, to)) = result.filter(|_| !by_pointer)
                    && let Some(v) = call.try_as_basic_value().basic()
                {
                    self.builder.build_store(to, v).map_err(b_err)?;
                }
            }
        }
        if !cls.once && self.mir.ty_needs_drop(&env_ty) {
            self.emit_drop_in_place(mem, &env_ty)?;
        }
        if let Some((cell, at)) = result {
            let fns = self.mir.cell_fns.expect("a task with a result");
            let unwanted = self.call_std_fn(fns.done, &[cell.into()])?.expect("a bool").into_int_value();
            let (drop, end) = (self.ctx.append_basic_block(f, "unwanted"), self.ctx.append_basic_block(f, "over"));
            self.builder.build_conditional_branch(unwanted, drop, end).map_err(b_err)?;
            self.builder.position_at_end(drop);
            if self.mir.ty_needs_drop(ret_ty) {
                self.emit_drop_in_place(at, ret_ty)?;
            }
            self.call_std_fn(fns.give, &[cell.into()])?;
            self.builder.build_unconditional_branch(end).map_err(b_err)?;
            self.builder.position_at_end(end);
        }
        self.builder.build_return(Some(&bool_t.const_int(1, false))).map_err(b_err)?;
        Ok(())
    }
}
