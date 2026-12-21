use std::collections::HashMap;
use std::fmt;

use ks_sema::{
    AssignDrop, Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirFn, HirMatchArm,
    HirModule, HirPattern, HirPlace, HirPlaceKind, HirStmt, RcAccessKind, Ty,
};
use ks_syntax::{AssignOp, BinOp, ParamConv, Span, UnaryOp};

use crate::bounds::{
    collect_block_invalidations, collect_expr_invalidations, collect_nest_version_plan,
    count_block_nodes, BoundsEnv, IndexExpr, Invalidations, NestVersionPlan,
    MAX_VERSION_BODY_NODES,
};
use crate::ir::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirLowerError {
    pub fn_name: String,
    pub reason: String,
}

impl fmt::Display for MirLowerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "MIR lowering `{}`: {}", self.fn_name, self.reason)
    }
}

impl std::error::Error for MirLowerError {}

pub fn lower_module(hir: &HirModule) -> MirModule {
    let mut functions = Vec::with_capacity(hir.functions.len());
    for (fn_id, f) in hir.functions.iter().enumerate() {
        let body = match lower_fn(hir, fn_id) {
            Ok(b) => MirFnBody::Mir(b),
            Err(e) => MirFnBody::Unlowered { reason: e.reason },
        };
        functions.push(MirFn {
            fn_id,
            name: f.name.clone(),
            body,
        });
    }
    MirModule { functions }
}

pub fn lower_fn(hir: &HirModule, fn_id: usize) -> Result<MirBody, MirLowerError> {
    let f = &hir.functions[fn_id];
    let mut builder = MirBuilder::new(hir, fn_id, f);
    builder.lower_body(f)?;
    Ok(builder.finish())
}

struct LoopTarget {
    break_bb: BasicBlockId,
    continue_bb: BasicBlockId,
}

#[derive(Clone)]
enum MirCleanup<'a> {
    /// User local (`hir_local_id`, `mir_local_id`) dropped via its drop flag.
    DropLocal(usize, LocalId),
    /// Compiler temporary dropped via its drop flag if not moved out.
    DropTemp(LocalId),
    Defer(&'a HirBlock),
    ErrDefer(&'a HirBlock),
}

struct MirScopeFrame<'a> {
    is_loop_body: bool,
    cleanups: Vec<MirCleanup<'a>>,
}

struct MirBuilder<'a> {
    hir: &'a HirModule,
    fn_id: usize,
    fn_name: String,
    mod_idx: Option<usize>,
    fn_span: Span,
    relaxed: bool,
    is_cold: bool,
    is_c_abi: bool,
    export_name: Option<String>,
    cur_ret_is_result: bool,
    params: Vec<LocalId>,
    locals: Vec<LocalDecl>,
    /// Maps HIR `local_id` -> MIR `LocalId`.
    hir_to_mir_local: Vec<LocalId>,
    /// Maps MIR local with `needs_drop` -> companion `Ty::Bool` drop-flag `LocalId`.
    drop_flags: HashMap<LocalId, LocalId>,
    blocks: Vec<BasicBlockData>,
    cur_bb: BasicBlockId,
    in_relaxed: bool,
    loop_stack: Vec<LoopTarget>,
    scope_stack: Vec<MirScopeFrame<'a>>,
    /// Pre-order counter of `HirExprKind::VectorFor` nodes in this function.
    vf_counter: usize,
    /// Flow-sensitive proven bounds environment (SPEC §7) and outermost `usize` `for` nest depth.
    bounds_env: BoundsEnv,
    usize_for_depth: usize,
}

impl<'a> MirBuilder<'a> {
    fn new(hir: &'a HirModule, fn_id: usize, f: &HirFn) -> Self {
        let mut locals = Vec::with_capacity(f.locals.len() + 1);
        // _0: return place
        locals.push(LocalDecl {
            ty: f.ret_ty.clone(),
            name: Some("_return".into()),
            mutable: true,
            conv: None,
            is_param_ptr: false,
            needs_drop: hir.ty_needs_drop(&f.ret_ty),
            span: f.span,
        });

        let mut hir_to_mir_local = vec![LocalId(0); f.locals.len()];
        let mut params = Vec::with_capacity(f.params.len());
        let mut is_param = vec![false; f.locals.len()];

        // _1..=_P: parameters in source order
        for p in &f.params {
            is_param[p.local_id] = true;
            let hloc = &f.locals[p.local_id];
            let mid = LocalId(locals.len() as u32);
            locals.push(LocalDecl {
                ty: p.ty.clone(),
                name: Some(p.name.clone()),
                mutable: hloc.mutable,
                conv: Some(p.conv),
                is_param_ptr: hloc.is_param_ptr,
                needs_drop: hloc.needs_drop,
                span: f.span,
            });
            hir_to_mir_local[p.local_id] = mid;
            params.push(mid);
        }

        // Remaining user locals
        for (hid, hloc) in f.locals.iter().enumerate() {
            if is_param[hid] {
                continue;
            }
            let mid = LocalId(locals.len() as u32);
            locals.push(LocalDecl {
                ty: hloc.ty.clone(),
                name: Some(hloc.name.clone()),
                mutable: hloc.mutable,
                conv: None,
                is_param_ptr: hloc.is_param_ptr,
                needs_drop: hloc.needs_drop,
                span: f.span,
            });
            hir_to_mir_local[hid] = mid;
        }

        let cur_ret_is_result = matches!(
            &f.ret_ty,
            Ty::Enum(eid) if hir.enums[*eid].name.starts_with("Result__")
        );

        Self {
            hir,
            fn_id,
            fn_name: f.name.clone(),
            mod_idx: f.mod_idx,
            fn_span: f.span,
            relaxed: f.relaxed,
            is_cold: f.is_cold,
            is_c_abi: f.is_c_abi,
            export_name: f.export_name.clone(),
            cur_ret_is_result,
            params,
            locals,
            hir_to_mir_local,
            drop_flags: HashMap::new(),
            blocks: vec![BasicBlockData::new(false)],
            cur_bb: START_BLOCK,
            in_relaxed: f.relaxed,
            loop_stack: Vec::new(),
            scope_stack: Vec::new(),
            vf_counter: 0,
            bounds_env: BoundsEnv::default(),
            usize_for_depth: 0,
        }
    }

    fn finish(self) -> MirBody {
        MirBody {
            fn_id: self.fn_id,
            name: self.fn_name,
            mod_idx: self.mod_idx,
            span: self.fn_span,
            relaxed: self.relaxed,
            is_cold: self.is_cold,
            is_c_abi: self.is_c_abi,
            export_name: self.export_name,
            params: self.params,
            locals: self.locals,
            blocks: self.blocks,
        }
    }

    fn unsupported(&self, msg: impl Into<String>) -> MirLowerError {
        MirLowerError {
            fn_name: self.fn_name.clone(),
            reason: msg.into(),
        }
    }

    fn new_block(&mut self, is_cleanup: bool) -> BasicBlockId {
        let id = BasicBlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlockData::new(is_cleanup));
        id
    }

    fn new_labeled_block(&mut self, label: &'static str) -> BasicBlockId {
        let id = BasicBlockId(self.blocks.len() as u32);
        let mut bb = BasicBlockData::new(false);
        bb.label = Some(label);
        self.blocks.push(bb);
        id
    }

    fn new_raw_temp(&mut self, ty: Ty, span: Span) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        let needs_drop = self.hir.ty_needs_drop(&ty);
        self.locals.push(LocalDecl {
            ty,
            name: None,
            mutable: true,
            conv: None,
            is_param_ptr: false,
            needs_drop,
            span,
        });
        id
    }

    fn new_temp(&mut self, ty: Ty, span: Span) -> LocalId {
        let id = self.new_raw_temp(ty, span);
        if self.locals[id.0 as usize].needs_drop {
            let flag = self.alloc_drop_flag(id, false, span);
            let _ = flag;
        }
        id
    }

    /// Allocates a `Ty::Bool` drop flag for `owner` and initializes it to `init` in `bb0` (if `init == false`
    /// or at function entry) or in `cur_bb`.
    fn alloc_drop_flag(&mut self, owner: LocalId, init: bool, span: Span) -> LocalId {
        let flag_id = LocalId(self.locals.len() as u32);
        let flag_name = self.locals[owner.0 as usize]
            .name
            .as_deref()
            .map(|n| format!("{n}.live"));
        self.locals.push(LocalDecl {
            ty: Ty::Bool,
            name: flag_name,
            mutable: true,
            conv: None,
            is_param_ptr: false,
            needs_drop: false,
            span,
        });
        self.drop_flags.insert(owner, flag_id);
        // Always initialize drop flags in `bb0` so they are defined along all CFG paths (even loops).
        let init_stmt = Statement {
            kind: StatementKind::Assign(
                Place::from_local(flag_id, Ty::Bool),
                Rvalue::Use(Operand::Const(MirConst::Bool(init))),
            ),
            span,
        };
        if self.cur_bb == START_BLOCK {
            self.blocks[START_BLOCK.0 as usize].statements.push(init_stmt);
        } else {
            self.blocks[START_BLOCK.0 as usize].statements.insert(0, init_stmt);
        }
        flag_id
    }

    fn set_drop_flag(&mut self, local: LocalId, live: bool, span: Span) {
        if let Some(&flag_id) = self.drop_flags.get(&local) {
            self.push_stmt(
                StatementKind::Assign(
                    Place::from_local(flag_id, Ty::Bool),
                    Rvalue::Use(Operand::Const(MirConst::Bool(live))),
                ),
                span,
            );
        }
    }

    /// Marks a temp local as live and schedules it to be dropped at the end of the current scope
    /// unless moved out before then.
    fn mark_temp_live(&mut self, temp_id: LocalId, span: Span) {
        if self.locals[temp_id.0 as usize].needs_drop {
            self.set_drop_flag(temp_id, true, span);
            if let Some(frame) = self.scope_stack.last_mut() {
                frame.cleanups.push(MirCleanup::DropTemp(temp_id));
            }
        }
    }

    /// Consumes an operand into an owning destination, clearing any temp drop flag so ownership
    /// transfers without double-dropping.
    fn consume_operand(&mut self, op: Operand, span: Span) -> Operand {
        if let Operand::Move(ref p) = op
            && p.projection.is_empty()
        {
            self.set_drop_flag(p.local, false, span);
        }
        op
    }

    fn is_terminated(&self) -> bool {
        self.blocks[self.cur_bb.0 as usize].terminator.is_some()
    }

    fn push_stmt(&mut self, kind: StatementKind, span: Span) {
        self.blocks[self.cur_bb.0 as usize]
            .statements
            .push(Statement { kind, span });
    }

    fn terminate(&mut self, kind: TerminatorKind, span: Span) {
        let bb = &mut self.blocks[self.cur_bb.0 as usize];
        debug_assert!(bb.terminator.is_none(), "double terminator on bb{}", self.cur_bb.0);
        bb.terminator = Some(Terminator { kind, span });
    }

    fn mir_local(&self, hir_id: usize) -> LocalId {
        self.hir_to_mir_local[hir_id]
    }

    fn operand_for_temp(&self, place: Place) -> Operand {
        if self.hir.ty_needs_drop(&place.ty) {
            Operand::Move(place)
        } else {
            Operand::Copy(place)
        }
    }

    fn lower_body(&mut self, f: &'a HirFn) -> Result<(), MirLowerError> {

        // Allocate drop flags for Sink params (live = true) and user locals (live = false).
        let mut root_cleanups = Vec::new();
        let param_convs: HashMap<usize, ParamConv> =
            f.params.iter().map(|p| (p.local_id, p.conv)).collect();
        for (hid, hloc) in f.locals.iter().enumerate() {
            if !hloc.needs_drop {
                continue;
            }
            let mid = self.mir_local(hid);
            if let Some(&conv) = param_convs.get(&hid) {
                if conv == ParamConv::Sink {
                    self.alloc_drop_flag(mid, true, f.span);
                    root_cleanups.push(MirCleanup::DropLocal(hid, mid));
                }
            } else if !hloc.is_param_ptr {
                self.alloc_drop_flag(mid, false, f.span);
            }
        }

        self.scope_stack.push(MirScopeFrame {
            is_loop_body: false,
            cleanups: root_cleanups,
        });

        let val = self.lower_block_inner(&f.body, false, true)?;
        if !self.is_terminated() {
            let err_cond = if self.cur_ret_is_result {
                Some(self.emit_return_place_is_err(f.span))
            } else {
                None
            };
            self.emit_cleanups_from(0, err_cond, &f.body.partial_drops, f.span)?;
        }
        self.scope_stack.pop();

        if !self.is_terminated() {
            if let Some(op) = val {
                let consumed = self.consume_operand(op, f.span);
                let ret_place = Place::from_local(RETURN_PLACE, f.ret_ty.clone());
                self.push_stmt(
                    StatementKind::Assign(ret_place, Rvalue::Use(consumed)),
                    f.span,
                );
            } else if f.ret_ty == Ty::Unit {
                let ret_place = Place::from_local(RETURN_PLACE, Ty::Unit);
                self.push_stmt(
                    StatementKind::Assign(ret_place, Rvalue::Use(Operand::Const(MirConst::Unit))),
                    f.span,
                );
            }
            self.terminate(TerminatorKind::Return, f.span);
        }
        Ok(())
    }

    fn emit_return_place_is_err(&mut self, span: Span) -> Operand {
        let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
        let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
        let tag_tmp = self.new_raw_temp(Ty::I32, span);
        let tag_place = Place::from_local(tag_tmp, Ty::I32);
        self.push_stmt(
            StatementKind::Assign(tag_place.clone(), Rvalue::Discriminant(ret_place)),
            span,
        );
        let eq_tmp = self.new_raw_temp(Ty::Bool, span);
        let eq_place = Place::from_local(eq_tmp, Ty::Bool);
        self.push_stmt(
            StatementKind::Assign(
                eq_place.clone(),
                Rvalue::BinaryOp {
                    op: BinOp::Eq,
                    lhs: Operand::Copy(tag_place),
                    rhs: Operand::Const(MirConst::Int { val: 1, ty: Ty::I32 }),
                    relaxed: false,
                },
            ),
            span,
        );
        Operand::Copy(eq_place)
    }

    fn emit_drop_place_uncond(&mut self, place: Place, span: Span) {
        if !self.hir.ty_needs_drop(&place.ty) {
            return;
        }
        let next_bb = self.new_block(false);
        self.terminate(
            TerminatorKind::Drop {
                place,
                target: next_bb,
            },
            span,
        );
        self.cur_bb = next_bb;
    }

    fn emit_drop_place_excluding(
        &mut self,
        place: &Place,
        moved_paths: &[&[usize]],
        span: Span,
    ) {
        if moved_paths.is_empty() {
            self.emit_drop_place_uncond(place.clone(), span);
            return;
        }
        if moved_paths.iter().any(|p| p.is_empty()) {
            return;
        }
        if !self.hir.ty_needs_drop(&place.ty) {
            return;
        }
        if let Ty::Struct(sid) = place.ty {
            let fields: Vec<Ty> = self.hir.structs[sid]
                .fields
                .iter()
                .map(|(_, t)| t.clone())
                .collect();
            for (fi, fty) in fields.into_iter().enumerate() {
                let sub_moved: Vec<&[usize]> = moved_paths
                    .iter()
                    .filter(|p| p[0] == fi)
                    .map(|p| &p[1..])
                    .collect();
                if sub_moved.iter().any(|p| p.is_empty()) || !self.hir.ty_needs_drop(&fty) {
                    continue;
                }
                let mut fplace = place.clone();
                fplace.projection.push(PlaceElem::Field(fi));
                fplace.ty = fty;
                if sub_moved.is_empty() {
                    self.emit_drop_place_uncond(fplace, span);
                } else {
                    self.emit_drop_place_excluding(&fplace, &sub_moved, span);
                }
            }
        } else {
            self.emit_drop_place_uncond(place.clone(), span);
        }
    }

    fn emit_drop_local_if_live(
        &mut self,
        local: LocalId,
        moved_paths: &[Vec<usize>],
        span: Span,
    ) {
        let Some(&flag_id) = self.drop_flags.get(&local) else {
            return;
        };
        let ty = self.locals[local.0 as usize].ty.clone();
        if !self.hir.ty_needs_drop(&ty) {
            return;
        }
        let do_bb = self.new_block(true);
        let done_bb = self.new_block(false);
        self.terminate(
            TerminatorKind::SwitchInt {
                discr: Operand::Copy(Place::from_local(flag_id, Ty::Bool)),
                targets: vec![(1, do_bb)],
                otherwise: done_bb,
                cold_targets: Vec::new(),
            },
            span,
        );

        self.cur_bb = do_bb;
        self.set_drop_flag(local, false, span);
        let place = Place::from_local(local, ty);
        if moved_paths.is_empty() {
            self.emit_drop_place_uncond(place, span);
        } else {
            let refs: Vec<&[usize]> = moved_paths.iter().map(|p| p.as_slice()).collect();
            self.emit_drop_place_excluding(&place, &refs, span);
        }
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Goto { target: done_bb }, span);
        }
        self.cur_bb = done_bb;
    }

    fn emit_cleanups_from(
        &mut self,
        from_depth: usize,
        err_cond: Option<Operand>,
        partial_drops: &[(usize, Vec<Vec<usize>>)],
        span: Span,
    ) -> Result<(), MirLowerError> {
        let top = self.scope_stack.len();
        let mut items: Vec<MirCleanup<'a>> = Vec::new();
        for depth in (from_depth..top).rev() {
            for item in self.scope_stack[depth].cleanups.iter().rev() {
                items.push(item.clone());
            }
        }
        for item in items {
            if self.is_terminated() {
                break;
            }
            match item {
                MirCleanup::DropLocal(hir_id, mir_id) => {
                    if let Some((_, moved_paths)) =
                        partial_drops.iter().find(|(lid, _)| *lid == hir_id)
                    {
                        self.emit_drop_local_if_live(mir_id, moved_paths, span);
                    } else {
                        self.emit_drop_local_if_live(mir_id, &[], span);
                    }
                }
                MirCleanup::DropTemp(tmp_id) => {
                    self.emit_drop_local_if_live(tmp_id, &[], span);
                }
                MirCleanup::Defer(block) => {
                    let _ = self.lower_block_inner(block, false, false)?;
                }
                MirCleanup::ErrDefer(block) => {
                    if let Some(ref cond) = err_cond {
                        if matches!(cond, Operand::Const(MirConst::Bool(true))) {
                            let _ = self.lower_block_inner(block, false, false)?;
                        } else {
                            let run_bb = self.new_block(true);
                            let skip_bb = self.new_block(false);
                            self.terminate(
                                TerminatorKind::SwitchInt {
                                    discr: cond.clone(),
                                    targets: vec![(1, run_bb)],
                                    otherwise: skip_bb,
                                    cold_targets: vec![run_bb],
                                },
                                span,
                            );
                            self.cur_bb = run_bb;
                            let _ = self.lower_block_inner(block, false, false)?;
                            if !self.is_terminated() {
                                self.terminate(TerminatorKind::Goto { target: skip_bb }, span);
                            }
                            self.cur_bb = skip_bb;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn nearest_loop_scope_depth(&self) -> usize {
        for (i, frame) in self.scope_stack.iter().enumerate().rev() {
            if frame.is_loop_body {
                return i;
            }
        }
        0
    }

    fn lower_block(&mut self, block: &'a HirBlock) -> Result<Option<Operand>, MirLowerError> {
        self.lower_block_inner(block, false, false)
    }

    fn lower_block_inner(
        &mut self,
        block: &'a HirBlock,
        is_loop_body: bool,
        is_fn_body: bool,
    ) -> Result<Option<Operand>, MirLowerError> {
        let depth = self.scope_stack.len();
        self.scope_stack.push(MirScopeFrame {
            is_loop_body,
            cleanups: Vec::new(),
        });

        for stmt in &block.stmts {
            if self.is_terminated() {
                break;
            }
            self.lower_stmt(stmt)?;
        }

        let mut val = if self.is_terminated() {
            None
        } else if let Some(ref tail) = block.tail {
            let v = self.lower_expr(tail)?;
            if is_fn_body
                && !self.is_terminated()
                && let Some(op) = v
            {
                let consumed = self.consume_operand(op, tail.span);
                let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
                let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
                self.push_stmt(
                    StatementKind::Assign(ret_place, Rvalue::Use(consumed)),
                    tail.span,
                );
                None
            } else {
                v
            }
        } else {
            None
        };

        // If a non-fn block returns a moved temporary or local (e.g. `move __fstr_buf` from an
        // f-string block) that needs drop, hoist its drop ownership to the parent scope so this
        // block neither prematurely drops nor leaks it when the caller only borrows it.
        if !is_fn_body
            && !self.is_terminated()
            && let Some(Operand::Move(ref p)) = val
            && p.projection.is_empty()
            && self.locals[p.local.0 as usize].needs_drop
        {
            let tmp_id = p.local;
            let frame = &mut self.scope_stack[depth];
            if let Some(pos) = frame
                .cleanups
                .iter()
                .rposition(|c| matches!(c, MirCleanup::DropTemp(id) if *id == tmp_id))
            {
                frame.cleanups.remove(pos);
                if depth > 0 {
                    self.scope_stack[depth - 1]
                        .cleanups
                        .push(MirCleanup::DropTemp(tmp_id));
                }
            } else if let Some(pos) = frame
                .cleanups
                .iter()
                .rposition(|c| matches!(c, MirCleanup::DropLocal(_, id) if *id == tmp_id))
            {
                frame.cleanups.remove(pos);
                // `MoveLocal` cleared the drop flag; re-arm it under the parent scope so an
                // unconsumed borrower (like `f"...".as_str()`) drops it at statement end.
                self.set_drop_flag(tmp_id, true, self.fn_span);
                if depth > 0 {
                    self.scope_stack[depth - 1]
                        .cleanups
                        .push(MirCleanup::DropTemp(tmp_id));
                }
            }
        } else if !is_fn_body
            && !self.is_terminated()
            && let Some(Operand::Copy(ref p)) = val
            && self.hir.ty_needs_drop(&p.ty)
        {
            // Defensive: materialize into outer-owned temp before dropping block locals.
            let ty = p.ty.clone();
            let tmp = self.new_temp(ty.clone(), self.fn_span);
            let dst = Place::from_local(tmp, ty);
            self.push_stmt(
                StatementKind::Assign(dst.clone(), Rvalue::Use(val.take().unwrap())),
                self.fn_span,
            );
            self.set_drop_flag(tmp, true, self.fn_span);
            if depth > 0 {
                self.scope_stack[depth - 1]
                    .cleanups
                    .push(MirCleanup::DropTemp(tmp));
            }
            val = Some(Operand::Move(dst));
        }

        if !self.is_terminated() {
            let err_cond = if is_fn_body && self.cur_ret_is_result {
                Some(self.emit_return_place_is_err(self.fn_span))
            } else {
                None
            };
            self.emit_cleanups_from(depth, err_cond, &block.partial_drops, self.fn_span)?;
        }
        self.scope_stack.pop();
        Ok(val)
    }

    fn lower_stmt(&mut self, stmt: &'a HirStmt) -> Result<(), MirLowerError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                let dst_id = self.mir_local(*local_id);
                let dst_ty = if self.locals[dst_id.0 as usize].is_param_ptr {
                    value.ty.clone()
                } else {
                    self.locals[dst_id.0 as usize].ty.clone()
                };
                let dst = Place::from_local(dst_id, dst_ty);
                let stmt_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let val_opt = self.lower_expr(value)?;
                let mut initialized = false;
                if let Some(op) = val_opt
                    && !self.is_terminated()
                {
                    let consumed = self.consume_operand(op, value.span);
                    self.push_stmt(
                        StatementKind::Assign(dst, Rvalue::Use(consumed)),
                        value.span,
                    );
                    initialized = true;
                }
                if !self.is_terminated() {
                    self.emit_cleanups_from(stmt_depth, None, &[], value.span)?;
                }
                self.scope_stack.pop();
                if initialized && !self.is_terminated() && self.locals[dst_id.0 as usize].needs_drop
                {
                    self.set_drop_flag(dst_id, true, value.span);
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(MirCleanup::DropLocal(*local_id, dst_id));
                    }
                }
                self.bounds_env.record_let_binding(*local_id, value, self.hir);
                Ok(())
            }
            HirStmt::Assign {
                target,
                op,
                value,
                drop_old,
            } => {
                let stmt_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let rhs = self
                    .lower_expr(value)?
                    .unwrap_or(Operand::Const(MirConst::Unit));
                if !self.is_terminated() {
                    let dst = self.lower_place(target)?;
                    if *op == AssignOp::Assign {
                        match drop_old {
                            AssignDrop::Skip => {}
                            AssignDrop::Full => {
                                if dst.projection.is_empty()
                                    && self.drop_flags.contains_key(&dst.local)
                                {
                                    self.emit_drop_local_if_live(dst.local, &[], target.span);
                                } else if self.hir.ty_needs_drop(&dst.ty) {
                                    self.emit_drop_place_uncond(dst.clone(), target.span);
                                }
                            }
                            AssignDrop::Partial(moved_paths) => {
                                if dst.projection.is_empty()
                                    && self.drop_flags.contains_key(&dst.local)
                                {
                                    self.emit_drop_local_if_live(
                                        dst.local,
                                        moved_paths,
                                        target.span,
                                    );
                                } else if self.hir.ty_needs_drop(&dst.ty) {
                                    let refs: Vec<&[usize]> =
                                        moved_paths.iter().map(|p| p.as_slice()).collect();
                                    self.emit_drop_place_excluding(&dst, &refs, target.span);
                                }
                            }
                        }
                        let consumed = self.consume_operand(rhs, value.span);
                        self.push_stmt(
                            StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                            target.span,
                        );
                        if dst.projection.is_empty() && self.drop_flags.contains_key(&dst.local) {
                            self.set_drop_flag(dst.local, true, target.span);
                        }
                    } else {
                        let bin = match op {
                            AssignOp::AddAssign => BinOp::Add,
                            AssignOp::SubAssign => BinOp::Sub,
                            AssignOp::MulAssign => BinOp::Mul,
                            AssignOp::DivAssign => BinOp::Div,
                            AssignOp::RemAssign => BinOp::Rem,
                            AssignOp::BitAndAssign => BinOp::BitAnd,
                            AssignOp::BitOrAssign => BinOp::BitOr,
                            AssignOp::BitXorAssign => BinOp::BitXor,
                            AssignOp::ShlAssign => BinOp::Shl,
                            AssignOp::ShrAssign => BinOp::Shr,
                            AssignOp::Assign => unreachable!(),
                        };
                        let lhs = Operand::Copy(dst.clone());
                        let rv = Rvalue::BinaryOp {
                            op: bin,
                            lhs,
                            rhs,
                            relaxed: self.in_relaxed,
                        };
                        self.push_stmt(StatementKind::Assign(dst, rv), target.span);
                    }
                }
                self.bounds_env.invalidate_place_mutation(target);
                if !self.is_terminated() {
                    self.emit_cleanups_from(stmt_depth, None, &[], value.span)?;
                }
                self.scope_stack.pop();
                Ok(())
            }
            HirStmt::Expr(e) => {
                let stmt_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let val_opt = self.lower_expr(e)?;
                if let Some(Operand::Move(p)) = val_opt
                    && !self.is_terminated()
                    && self.hir.ty_needs_drop(&p.ty)
                {
                    let already_queued = p.projection.is_empty()
                        && self.scope_stack[stmt_depth]
                            .cleanups
                            .iter()
                            .any(|c| matches!(c, MirCleanup::DropTemp(id) if *id == p.local));
                    if !already_queued {
                        self.emit_drop_place_uncond(p, e.span);
                    }
                }
                if !self.is_terminated() {
                    self.emit_cleanups_from(stmt_depth, None, &[], e.span)?;
                }
                self.scope_stack.pop();
                Ok(())
            }
            HirStmt::While { cond, body } => {
                let mut loop_inv = collect_block_invalidations(body);
                collect_expr_invalidations(cond, &mut loop_inv);
                let pre_env = self.bounds_env.clone();
                self.bounds_env.apply_invalidations(&loop_inv);

                let cond_bb = self.new_block(false);
                let body_bb = self.new_block(false);
                let exit_bb = self.new_block(false);

                self.terminate(TerminatorKind::Goto { target: cond_bb }, cond.span);
                self.cur_bb = cond_bb;
                let cond_depth = self.scope_stack.len();
                self.scope_stack.push(MirScopeFrame {
                    is_loop_body: false,
                    cleanups: Vec::new(),
                });
                let cond_op = self
                    .lower_expr(cond)?
                    .unwrap_or(Operand::Const(MirConst::Bool(false)));
                if !self.is_terminated() {
                    self.emit_cleanups_from(cond_depth, None, &[], cond.span)?;
                }
                self.scope_stack.pop();
                if !self.is_terminated() {
                    self.terminate(
                        TerminatorKind::SwitchInt {
                            discr: cond_op,
                            targets: vec![(1, body_bb)],
                            otherwise: exit_bb,
                            cold_targets: Vec::new(),
                        },
                        cond.span,
                    );
                }

                self.cur_bb = body_bb;
                self.bounds_env.apply_cond_facts(cond, true, self.hir);
                self.loop_stack.push(LoopTarget {
                    break_bb: exit_bb,
                    continue_bb: cond_bb,
                });
                let _ = self.lower_block_inner(body, true, false)?;
                self.loop_stack.pop();
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: cond_bb }, cond.span);
                }
                self.cur_bb = exit_bb;
                self.bounds_env = pre_env;
                self.bounds_env.apply_invalidations(&loop_inv);
                Ok(())
            }
            HirStmt::Loop { body } => {
                let body_inv = collect_block_invalidations(body);
                let pre_env = self.bounds_env.clone();
                self.bounds_env.apply_invalidations(&body_inv);

                let body_bb = self.new_block(false);
                let exit_bb = self.new_block(false);
                self.terminate(TerminatorKind::Goto { target: body_bb }, self.fn_span);

                self.cur_bb = body_bb;
                self.loop_stack.push(LoopTarget {
                    break_bb: exit_bb,
                    continue_bb: body_bb,
                });
                let _ = self.lower_block_inner(body, true, false)?;
                self.loop_stack.pop();
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: body_bb }, self.fn_span);
                }
                self.cur_bb = exit_bb;
                self.bounds_env = pre_env;
                self.bounds_env.apply_invalidations(&body_inv);
                Ok(())
            }
            HirStmt::For {
                var_local,
                start,
                end,
                body,
            } => {
                let var_id = self.mir_local(*var_local);
                let var_ty = self.locals[var_id.0 as usize].ty.clone();

                let start_op = self
                    .lower_expr(start)?
                    .ok_or_else(|| self.unsupported("diverging `for` start expression"))?;
                let end_op = self
                    .lower_expr(end)?
                    .ok_or_else(|| self.unsupported("diverging `for` end expression"))?;
                let start_tmp = self.new_raw_temp(var_ty.clone(), start.span);
                let start_place = Place::from_local(start_tmp, var_ty.clone());
                let end_tmp = self.new_raw_temp(var_ty.clone(), end.span);
                let end_place = Place::from_local(end_tmp, var_ty.clone());
                self.push_stmt(
                    StatementKind::Assign(start_place.clone(), Rvalue::Use(start_op)),
                    start.span,
                );
                self.push_stmt(
                    StatementKind::Assign(end_place.clone(), Rvalue::Use(end_op)),
                    end.span,
                );

                let body_inv = collect_block_invalidations(body);
                let pre_env = self.bounds_env.clone();
                self.bounds_env.apply_invalidations(&body_inv);
                self.bounds_env
                    .record_for_bound(*var_local, start, end, &body_inv, self.hir);

                let nest_plan = if start.ty == Ty::Usize
                    && self.usize_for_depth == 0
                    && count_block_nodes(body) <= MAX_VERSION_BODY_NODES
                {
                    collect_nest_version_plan(
                        body,
                        *var_local,
                        &self.bounds_env,
                        &body_inv,
                        self.hir,
                    )
                } else {
                    None
                };

                if start.ty == Ty::Usize {
                    self.usize_for_depth += 1;
                }
                let res = match nest_plan {
                    None => self.emit_for_loop(
                        var_id,
                        &var_ty,
                        Operand::Copy(start_place),
                        Operand::Copy(end_place),
                        body,
                        start.span,
                    ),
                    Some(plan) => (|| -> Result<(), MirLowerError> {
                        let guard_ok = self.emit_nest_versioned_guard(
                            &plan,
                            Operand::Copy(end_place.clone()),
                            start.span,
                        )?;
                        let fast_bb = self.new_labeled_block("for.fast");
                        let slow_bb = self.new_labeled_block("for.slow");
                        let merge_bb = self.new_labeled_block("for.ver.exit");
                        self.terminate(
                            TerminatorKind::SwitchInt {
                                discr: guard_ok,
                                targets: vec![(1, fast_bb)],
                                otherwise: slow_bb,
                                cold_targets: Vec::new(),
                            },
                            start.span,
                        );

                        let loop_base_env = self.bounds_env.clone();
                        let saved_vf = self.vf_counter;

                        // Fast path: all guarded accesses across the entire nest drop bounds checks.
                        self.cur_bb = fast_bb;
                        self.bounds_env = loop_base_env.clone();
                        for vg in &plan.guards {
                            for (ckey, expr_ptr) in &vg.covered_exprs {
                                self.bounds_env.add_versioned_expr(ckey.clone(), *expr_ptr);
                            }
                        }
                        self.emit_for_loop(
                            var_id,
                            &var_ty,
                            Operand::Copy(start_place.clone()),
                            Operand::Copy(end_place.clone()),
                            body,
                            start.span,
                        )?;
                        if !self.is_terminated() {
                            self.terminate(TerminatorKind::Goto { target: merge_bb }, start.span);
                        }

                        // Slow path: original checked nest preserves exact trap point on guard failure.
                        self.cur_bb = slow_bb;
                        self.vf_counter = saved_vf;
                        self.bounds_env = loop_base_env;
                        self.emit_for_loop(
                            var_id,
                            &var_ty,
                            Operand::Copy(start_place),
                            Operand::Copy(end_place),
                            body,
                            start.span,
                        )?;
                        if !self.is_terminated() {
                            self.terminate(TerminatorKind::Goto { target: merge_bb }, start.span);
                        }

                        self.cur_bb = merge_bb;
                        Ok(())
                    })(),
                };
                if start.ty == Ty::Usize {
                    self.usize_for_depth -= 1;
                }
                self.bounds_env = pre_env;
                self.bounds_env.apply_invalidations(&body_inv);
                self.bounds_env.invalidate_local(*var_local);
                res
            }
            HirStmt::BindBorrow { local_id, place } => {
                let local = self.mir_local(*local_id);
                let mp = self.lower_place(place)?;
                self.push_stmt(StatementKind::BindBorrow { local, place: mp }, place.span);
                self.bounds_env.invalidate_local(*local_id);
                Ok(())
            }
            HirStmt::Defer(block) => {
                if let Some(frame) = self.scope_stack.last_mut() {
                    frame.cleanups.push(MirCleanup::Defer(block));
                }
                Ok(())
            }
            HirStmt::ErrDefer(block) => {
                if let Some(frame) = self.scope_stack.last_mut() {
                    frame.cleanups.push(MirCleanup::ErrDefer(block));
                }
                Ok(())
            }
        }
    }

    fn lower_place(&mut self, place: &'a HirPlace) -> Result<Place, MirLowerError> {
        match &place.kind {
            HirPlaceKind::Local(id) => {
                let mid = self.mir_local(*id);
                Ok(Place::from_local(mid, place.ty.clone()))
            }
            HirPlaceKind::Field { base, field_idx } => {
                // Direct `@soa` `List[T]` field projection (`ps[i].f`).
                if let HirPlaceKind::Index {
                    base: list_place,
                    index,
                } = &base.kind
                    && let Ty::Struct(list_sid) = list_place.ty
                    && self.hir.structs[list_sid].soa_elem.is_some()
                {
                    let mut p = self.lower_place(list_place)?;
                    let (idx_local, unchecked) = self.lower_index_local(list_place, index)?;
                    p.projection.push(if unchecked {
                        PlaceElem::IndexUnchecked(idx_local)
                    } else {
                        PlaceElem::Index(idx_local)
                    });
                    p.projection.push(PlaceElem::SoaField(*field_idx));
                    p.ty = place.ty.clone();
                    return Ok(p);
                }
                let mut p = self.lower_place(base)?;
                p.projection.push(PlaceElem::Field(*field_idx));
                p.ty = place.ty.clone();
                Ok(p)
            }
            HirPlaceKind::TupleIndex { base, index } => {
                let mut p = self.lower_place(base)?;
                p.projection.push(PlaceElem::TupleIndex(*index));
                p.ty = place.ty.clone();
                Ok(p)
            }
            HirPlaceKind::Index { base, index } => {
                let is_list_struct = matches!(
                    base.ty,
                    Ty::Struct(sid)
                        if self.hir.structs[sid].soa_elem.is_some()
                            || self.hir.structs[sid].name.starts_with("List__")
                );
                if !is_list_struct
                    && !matches!(base.ty, Ty::Array { .. } | Ty::Slice(_) | Ty::SliceMut(_))
                {
                    return Err(self.unsupported("unsupported indexing base"));
                }
                let mut p = self.lower_place(base)?;
                let (idx_local, unchecked) = self.lower_index_local(base, index)?;
                p.projection.push(if unchecked {
                    PlaceElem::IndexUnchecked(idx_local)
                } else {
                    PlaceElem::Index(idx_local)
                });
                p.ty = place.ty.clone();
                Ok(p)
            }
            HirPlaceKind::DerefCapture(base) => {
                let mut p = self.lower_place(base)?;
                p.projection.push(PlaceElem::DerefCapture);
                p.ty = place.ty.clone();
                Ok(p)
            }
        }
    }

    fn lower_expr(&mut self, expr: &'a HirExpr) -> Result<Option<Operand>, MirLowerError> {
        match &expr.kind {
            HirExprKind::IntLit(v) => Ok(Some(Operand::Const(MirConst::Int {
                val: *v as i128,
                ty: expr.ty.clone(),
            }))),
            HirExprKind::U8Lit(v) => Ok(Some(Operand::Const(MirConst::UInt {
                val: *v as u128,
                ty: Ty::U8,
            }))),
            HirExprKind::UsizeLit(v) => Ok(Some(Operand::Const(MirConst::UInt {
                val: *v as u128,
                ty: Ty::Usize,
            }))),
            HirExprKind::IntVal(v) => {
                if expr.ty.is_signed_int() {
                    Ok(Some(Operand::Const(MirConst::Int {
                        val: *v as i128,
                        ty: expr.ty.clone(),
                    })))
                } else {
                    Ok(Some(Operand::Const(MirConst::UInt {
                        val: *v,
                        ty: expr.ty.clone(),
                    })))
                }
            }
            HirExprKind::FloatLit(f) => {
                let bits = if expr.ty == Ty::F32 {
                    (*f as f32).to_bits() as u64
                } else {
                    f.to_bits()
                };
                Ok(Some(Operand::Const(MirConst::Float {
                    bits,
                    ty: expr.ty.clone(),
                })))
            }
            HirExprKind::BoolLit(b) => Ok(Some(Operand::Const(MirConst::Bool(*b)))),
            HirExprKind::CharLit(c) => Ok(Some(Operand::Const(MirConst::Char(*c)))),
            HirExprKind::StrLit(s) => Ok(Some(Operand::Const(MirConst::Str(s.clone())))),
            HirExprKind::UnitLit => Ok(Some(Operand::Const(MirConst::Unit))),
            HirExprKind::FnItemLit(id) => Ok(Some(Operand::Const(MirConst::FnItem(*id)))),
            HirExprKind::CFnPtr(id) => Ok(Some(Operand::Const(MirConst::CFnPtr(*id)))),
            HirExprKind::Place(p) => {
                let mp = self.lower_place(p)?;
                Ok(Some(Operand::Copy(mp)))
            }
            HirExprKind::MoveLocal(id) => {
                let mid = self.mir_local(*id);
                self.set_drop_flag(mid, false, expr.span);
                Ok(Some(Operand::Move(Place::from_local(mid, expr.ty.clone()))))
            }
            HirExprKind::MoveField(p) => {
                let mp = self.lower_place(p)?;
                Ok(Some(Operand::Move(mp)))
            }
            HirExprKind::Unary { op, expr: inner } => {
                let Some(val) = self.lower_expr(inner)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::UnaryOp {
                            op: *op,
                            operand: val,
                            relaxed: self.in_relaxed,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Binary { op, lhs, rhs } => {
                if matches!(op, BinOp::And | BinOp::Or) {
                    return self.lower_short_circuit(*op, lhs, rhs, expr.span);
                }
                let Some(l) = self.lower_expr(lhs)? else {
                    return Ok(None);
                };
                let Some(r) = self.lower_expr(rhs)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::BinaryOp {
                            op: *op,
                            lhs: l,
                            rhs: r,
                            relaxed: self.in_relaxed,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Cast {
                expr: inner,
                to,
                kind,
            } => {
                let Some(val) = self.lower_expr(inner)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(to.clone(), expr.span);
                let dst = Place::from_local(tmp, to.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Cast {
                            kind: *kind,
                            operand: val,
                            to: to.clone(),
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Block(b) => self.lower_block(b),
            HirExprKind::Relaxed(b) => {
                let prev = self.in_relaxed;
                self.in_relaxed = true;
                let res = self.lower_block(b);
                self.in_relaxed = prev;
                res
            }
            HirExprKind::If {
                cond,
                then_block,
                else_branch,
            } => self.lower_if(cond, then_block, else_branch.as_deref(), &expr.ty, expr.span),
            HirExprKind::Return {
                value,
                partial_drops,
            } => {
                if let Some(v) = value {
                    if let Some(op) = self.lower_expr(v)? {
                        if !self.is_terminated() {
                            let consumed = self.consume_operand(op, v.span);
                            let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
                            let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
                            self.push_stmt(
                                StatementKind::Assign(ret_place, Rvalue::Use(consumed)),
                                expr.span,
                            );
                        }
                    }
                } else {
                    let ret_place = Place::from_local(RETURN_PLACE, Ty::Unit);
                    self.push_stmt(
                        StatementKind::Assign(
                            ret_place,
                            Rvalue::Use(Operand::Const(MirConst::Unit)),
                        ),
                        expr.span,
                    );
                }
                if !self.is_terminated() {
                    let err_cond = if self.cur_ret_is_result {
                        Some(self.emit_return_place_is_err(expr.span))
                    } else {
                        None
                    };
                    self.emit_cleanups_from(0, err_cond, partial_drops, expr.span)?;
                }
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Return, expr.span);
                }
                Ok(None)
            }
            HirExprKind::Break { partial_drops } => {
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| self.unsupported("break outside loop"))?
                    .break_bb;
                let loop_depth = self.nearest_loop_scope_depth();
                self.emit_cleanups_from(loop_depth, None, partial_drops, expr.span)?;
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target }, expr.span);
                }
                Ok(None)
            }
            HirExprKind::Continue { partial_drops } => {
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| self.unsupported("continue outside loop"))?
                    .continue_bb;
                let loop_depth = self.nearest_loop_scope_depth();
                self.emit_cleanups_from(loop_depth, None, partial_drops, expr.span)?;
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target }, expr.span);
                }
                Ok(None)
            }
            HirExprKind::Call { callee, args } => {
                if matches!(callee, HirCallee::Builtin(Builtin::Abort)) {
                    self.terminate(TerminatorKind::Abort, expr.span);
                    return Ok(None);
                }
                let mir_callee = match callee {
                    HirCallee::Fn(id) => MirCallee::Fn(*id),
                    HirCallee::ExternFn(id) => MirCallee::ExternFn(*id),
                    HirCallee::Builtin(b) => MirCallee::Builtin(b.clone()),
                };
                let mut mir_args = Vec::with_capacity(args.len());
                for (i, a) in args.iter().enumerate() {
                    match a {
                        HirArg::Value(e) => {
                            let Some(op) = self.lower_expr(e)? else {
                                return Ok(None);
                            };
                            let is_sink = matches!(callee, HirCallee::Fn(fid) if self.hir.functions[*fid].params[i].conv == ParamConv::Sink)
                                || matches!(
                                    (callee, i),
                                    (HirCallee::Builtin(Builtin::MemForget(_)), 0)
                                        | (HirCallee::Builtin(Builtin::PtrWrite(_)), 1)
                                        | (HirCallee::Builtin(Builtin::MemWrite(_)), 2)
                                        | (HirCallee::Builtin(Builtin::PtrWriteAt(_)), 2)
                                );
                            let final_op = if is_sink {
                                self.consume_operand(op, e.span)
                            } else {
                                op
                            };
                            mir_args.push(MirArg::Operand(final_op));
                        }
                        HirArg::Inout(p) => {
                            mir_args.push(MirArg::Inout(self.lower_place(p)?));
                            self.bounds_env.invalidate_place_mutation(p);
                        }
                    }
                }
                let next_bb = self.new_block(false);
                let (dest, ret_tmp_opt) = if expr.ty == Ty::Unit {
                    (None, None)
                } else {
                    let tmp = self.new_temp(expr.ty.clone(), expr.span);
                    let dst = Place::from_local(tmp, expr.ty.clone());
                    (Some(dst), Some(tmp))
                };
                self.terminate(
                    TerminatorKind::Call {
                        callee: mir_callee,
                        args: mir_args,
                        destination: dest.clone(),
                        target: Some(next_bb),
                    },
                    expr.span,
                );
                self.cur_bb = next_bb;
                if matches!(callee, HirCallee::Builtin(Builtin::Assert))
                    && let Some(HirArg::Value(cond_e)) = args.first()
                {
                    self.bounds_env.apply_cond_facts(cond_e, true, self.hir);
                }
                if let (Some(dst), Some(tmp)) = (dest, ret_tmp_opt) {
                    self.mark_temp_live(tmp, expr.span);
                    Ok(Some(self.operand_for_temp(dst)))
                } else {
                    Ok(Some(Operand::Const(MirConst::Unit)))
                }
            }
            HirExprKind::StructLit { struct_id, fields } => {
                let mut ops = Vec::with_capacity(fields.len());
                for f in fields {
                    let Some(op) = self.lower_expr(f)? else {
                        return Ok(None);
                    };
                    ops.push(self.consume_operand(op, f.span));
                }
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Struct(*struct_id),
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::TupleLit(elems) => {
                let mut ops = Vec::with_capacity(elems.len());
                for e in elems {
                    let Some(op) = self.lower_expr(e)? else {
                        return Ok(None);
                    };
                    ops.push(self.consume_operand(op, e.span));
                }
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Tuple,
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::TupleIndex { base, index } => {
                let mut bp = self.materialize_place(base)?;
                bp.projection.push(PlaceElem::TupleIndex(*index));
                bp.ty = expr.ty.clone();
                Ok(Some(Operand::Copy(bp)))
            }
            HirExprKind::ArrayLit(elems) => {
                let Ty::Array { elem, .. } = &expr.ty else {
                    return Err(self.unsupported("non-Array ArrayLit"));
                };
                let mut ops = Vec::with_capacity(elems.len());
                for e in elems {
                    let Some(op) = self.lower_expr(e)? else {
                        return Ok(None);
                    };
                    ops.push(self.consume_operand(op, e.span));
                }
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Array((**elem).clone()),
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::ArrayFilled { value, len } => {
                let Some(op) = self.lower_expr(value)? else {
                    return Ok(None);
                };
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(dst.clone(), Rvalue::Repeat { operand: op, len: *len }),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::EnumLit {
                enum_id,
                variant_idx,
                fields,
            } => {
                let mut ops = Vec::with_capacity(fields.len());
                for f in fields {
                    let Some(op) = self.lower_expr(f)? else {
                        return Ok(None);
                    };
                    ops.push(self.consume_operand(op, f.span));
                }
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Enum {
                                enum_id: *enum_id,
                                variant_idx: *variant_idx,
                            },
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::TryCast {
                expr: inner,
                to,
                option_enum_id,
            } => {
                let Some(val) = self.lower_expr(inner)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::TryCast {
                            operand: val,
                            to: to.clone(),
                            option_enum_id: *option_enum_id,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Slice { base, start, end } => {
                let mir_base = if matches!(base.ty, Ty::Array { .. }) {
                    MirSliceBase::Place(self.materialize_place(base)?)
                } else if matches!(base.ty, Ty::Slice(_) | Ty::SliceMut(_) | Ty::Str) {
                    let Some(op) = self.lower_expr(base)? else {
                        return Ok(None);
                    };
                    MirSliceBase::Operand(op)
                } else {
                    return Err(self.unsupported("container slice base (scheduled for MIR Chunk 4+)"));
                };
                let s_op = match start {
                    Some(se) => match self.lower_expr(se)? {
                        Some(op) => Some(op),
                        None => return Ok(None),
                    },
                    None => None,
                };
                let e_op = match end {
                    Some(ee) => match self.lower_expr(ee)? {
                        Some(op) => Some(op),
                        None => return Ok(None),
                    },
                    None => None,
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Slice {
                            base: mir_base,
                            start: s_op,
                            end: e_op,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::Match { scrutinee, arms } => {
                self.lower_match(scrutinee, arms, &expr.ty, expr.span)
            }
            HirExprKind::Try {
                expr: inner,
                ok_variant,
                err_variant,
                ret_enum_id,
                is_result,
                partial_drops,
            } => self.lower_try(
                inner,
                *ok_variant,
                *err_variant,
                *ret_enum_id,
                *is_result,
                partial_drops,
                &expr.ty,
                expr.span,
            ),
            HirExprKind::AddrOfLocal(lid) => {
                let mid = self.mir_local(*lid);
                let lty = self.locals[mid.0 as usize].ty.clone();
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                let mutable = matches!(expr.ty, Ty::CapturePtr { mutable: true, .. });
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Ref {
                            place: Place::from_local(mid, lty),
                            mutable,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::ClosureLit { closure_id, fields } => {
                let mut ops = Vec::with_capacity(fields.len());
                for f in fields {
                    let Some(op) = self.lower_expr(f)? else {
                        return Ok(None);
                    };
                    ops.push(self.consume_operand(op, f.span));
                }
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::Aggregate {
                            kind: AggregateKind::Closure(*closure_id),
                            operands: ops,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::BoxClosure {
                closure_id,
                closure_expr,
            } => {
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::BoxClosure {
                            closure_id: *closure_id,
                            env,
                        },
                    ),
                    expr.span,
                );
                self.mark_temp_live(tmp, expr.span);
                Ok(Some(self.operand_for_temp(dst)))
            }
            HirExprKind::CallBoxedFn { callee, args } => {
                let Some(callee_op) = self.lower_expr(callee)? else {
                    return Ok(None);
                };
                let mut mir_args = Vec::with_capacity(args.len());
                for a in args {
                    let Some(op) = self.lower_expr(a)? else {
                        return Ok(None);
                    };
                    mir_args.push(MirArg::Operand(op));
                }
                self.emit_special_call(MirCallee::BoxedFn(callee_op), mir_args, &expr.ty, expr.span)
            }
            HirExprKind::GuardWithMut {
                guard_expr,
                closure_id,
                closure_expr,
            } => {
                let Some(guard) = self.lower_expr(guard_expr)? else {
                    return Ok(None);
                };
                let Some(env) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                self.emit_special_call(
                    MirCallee::GuardWithMut {
                        guard,
                        closure_id: *closure_id,
                        env,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::RcAccess {
                rc_expr,
                kind,
                closure_id,
                closure_expr,
                inner_ty,
            } => {
                let rc = match kind {
                    RcAccessKind::WithRef => {
                        let Some(op) = self.lower_expr(rc_expr)? else {
                            return Ok(None);
                        };
                        MirRcTarget::Operand(op)
                    }
                    RcAccessKind::GetMut { .. } | RcAccessKind::MakeMut { .. } => {
                        MirRcTarget::Place(self.materialize_place(rc_expr)?)
                    }
                };
                let Some(env) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                self.emit_special_call(
                    MirCallee::RcAccess {
                        rc,
                        kind: kind.clone(),
                        closure_id: *closure_id,
                        env,
                        inner_ty: inner_ty.clone(),
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::AddrAccess {
                addr_expr,
                closure_id,
                closure_expr,
                inner_ty,
                option_enum_id,
            } => {
                let Some(addr) = self.lower_expr(addr_expr)? else {
                    return Ok(None);
                };
                let Some(env) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                self.emit_special_call(
                    MirCallee::AddrAccess {
                        addr,
                        closure_id: *closure_id,
                        env,
                        inner_ty: inner_ty.clone(),
                        option_enum_id: *option_enum_id,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::ThreadSpawn {
                closure_id,
                closure_expr,
                handle_struct_id,
                ret_ty,
            } => {
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                self.emit_special_call(
                    MirCallee::ThreadSpawn {
                        closure_id: *closure_id,
                        env,
                        handle_struct_id: *handle_struct_id,
                        ret_ty: ret_ty.clone(),
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::ScopeSpawn {
                scope_expr,
                push_fn_id,
                closure_id,
                closure_expr,
            } => {
                let scope = self.materialize_place(scope_expr)?;
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                self.emit_special_call(
                    MirCallee::ScopeSpawn {
                        scope,
                        push_fn_id: *push_fn_id,
                        closure_id: *closure_id,
                        env,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::TaskGroupSpawn {
                group_expr,
                closure_id,
                closure_expr,
            } => {
                let Some(group) = self.lower_expr(group_expr)? else {
                    return Ok(None);
                };
                let Some(env_op) = self.lower_expr(closure_expr)? else {
                    return Ok(None);
                };
                let env = self.consume_operand(env_op, closure_expr.span);
                self.emit_special_call(
                    MirCallee::TaskGroupSpawn {
                        group,
                        closure_id: *closure_id,
                        env,
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::SimdOp { op, args } => {
                let mut mir_args = Vec::with_capacity(args.len());
                for a in args {
                    let Some(v) = self.lower_expr(a)? else {
                        return Ok(None);
                    };
                    mir_args.push(v);
                }
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::SimdOp {
                            op: op.clone(),
                            args: mir_args,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::SimdLoad {
                src,
                idx,
                unchecked,
                elem,
                len,
            } => {
                let mir_src = if matches!(src.ty, Ty::Slice(_) | Ty::SliceMut(_)) {
                    let Some(op) = self.lower_expr(src)? else {
                        return Ok(None);
                    };
                    MirSliceBase::Operand(op)
                } else {
                    MirSliceBase::Place(self.materialize_place(src)?)
                };
                let Some(idx_op) = self.lower_expr(idx)? else {
                    return Ok(None);
                };
                let tmp = self.new_raw_temp(expr.ty.clone(), expr.span);
                let dst = Place::from_local(tmp, expr.ty.clone());
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::SimdLoad {
                            src: mir_src,
                            idx: idx_op,
                            unchecked: *unchecked,
                            elem: elem.clone(),
                            len: *len,
                        },
                    ),
                    expr.span,
                );
                Ok(Some(Operand::Copy(dst)))
            }
            HirExprKind::SimdStore {
                vec,
                dst_place,
                idx,
                unchecked,
                elem,
                len,
            } => {
                let Some(vec_op) = self.lower_expr(vec)? else {
                    return Ok(None);
                };
                let dst = self.lower_place(dst_place)?;
                let Some(idx_op) = self.lower_expr(idx)? else {
                    return Ok(None);
                };
                self.push_stmt(
                    StatementKind::SimdStore {
                        vec: vec_op,
                        dst,
                        idx: idx_op,
                        unchecked: *unchecked,
                        elem: elem.clone(),
                        len: *len,
                    },
                    expr.span,
                );
                Ok(Some(Operand::Const(MirConst::Unit)))
            }
            HirExprKind::ParFor {
                start,
                end,
                grain,
                env_struct_id,
                env_fields,
                kernel_fn_id,
                reduce_init,
                combine_fn_id,
                acc_ty,
            } => {
                let Some(start_op) = self.lower_expr(start)? else {
                    return Ok(None);
                };
                let Some(end_op) = self.lower_expr(end)? else {
                    return Ok(None);
                };
                let grain_op = match grain {
                    Some(g) => match self.lower_expr(g)? {
                        Some(op) => Some(op),
                        None => return Ok(None),
                    },
                    None => None,
                };
                let mut mir_fields = Vec::with_capacity(env_fields.len());
                for f in env_fields {
                    let Some(op) = self.lower_expr(f)? else {
                        return Ok(None);
                    };
                    mir_fields.push(self.consume_operand(op, f.span));
                }
                let init_op = match reduce_init {
                    Some(ri) => match self.lower_expr(ri)? {
                        Some(op) => Some(self.consume_operand(op, ri.span)),
                        None => return Ok(None),
                    },
                    None => None,
                };
                self.emit_special_call(
                    MirCallee::ParFor {
                        start: start_op,
                        end: end_op,
                        grain: grain_op,
                        env_struct_id: *env_struct_id,
                        env_fields: mir_fields,
                        kernel_fn_id: *kernel_fn_id,
                        reduce_init: init_op,
                        combine_fn_id: *combine_fn_id,
                        acc_ty: acc_ty.clone(),
                    },
                    Vec::new(),
                    &expr.ty,
                    expr.span,
                )
            }
            HirExprKind::VectorFor {
                var_local,
                start,
                end,
                width,
                body,
            } => {
                let vf_index = self.vf_counter;
                self.vf_counter += 1;
                let Some(start_op) = self.lower_expr(start)? else {
                    return Ok(None);
                };
                let Some(end_op) = self.lower_expr(end)? else {
                    return Ok(None);
                };
                let var_mid = self.mir_local(*var_local);
                let Some(vec_end_op) = self.emit_special_call(
                    MirCallee::VectorFor {
                        vf_index,
                        var_local: var_mid,
                        start: start_op,
                        end: end_op.clone(),
                        width: *width,
                    },
                    Vec::new(),
                    &start.ty,
                    expr.span,
                )? else {
                    return Ok(None);
                };
                // Scalar tail loop: `vec_end..end`
                let var_ty = self.locals[var_mid.0 as usize].ty.clone();
                self.bounds_env.invalidate_local(*var_local);
                self.emit_for_loop(var_mid, &var_ty, vec_end_op, end_op, body, expr.span)?;
                self.bounds_env.invalidate_local(*var_local);
                Ok(None)
            }
        }
    }

    fn lower_short_circuit(
        &mut self,
        op: BinOp,
        lhs: &'a HirExpr,
        rhs: &'a HirExpr,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let Some(l) = self.lower_expr(lhs)? else {
            return Ok(None);
        };
        let res_tmp = self.new_raw_temp(Ty::Bool, span);
        let res_place = Place::from_local(res_tmp, Ty::Bool);

        let eval_rhs_bb = self.new_block(false);
        let short_bb = self.new_block(false);
        let merge_bb = self.new_block(false);

        let (short_val, targets, otherwise) = if op == BinOp::And {
            (false, vec![(1u128, eval_rhs_bb)], short_bb)
        } else {
            (true, vec![(1u128, short_bb)], eval_rhs_bb)
        };

        self.terminate(
            TerminatorKind::SwitchInt {
                discr: l,
                targets,
                otherwise,
                cold_targets: Vec::new(),
            },
            span,
        );

        self.cur_bb = short_bb;
        self.push_stmt(
            StatementKind::Assign(
                res_place.clone(),
                Rvalue::Use(Operand::Const(MirConst::Bool(short_val))),
            ),
            span,
        );
        self.terminate(TerminatorKind::Goto { target: merge_bb }, span);

        self.cur_bb = eval_rhs_bb;
        let rhs_depth = self.scope_stack.len();
        self.scope_stack.push(MirScopeFrame {
            is_loop_body: false,
            cleanups: Vec::new(),
        });
        let r_opt = self.lower_expr(rhs)?;
        if !self.is_terminated() {
            if let Some(r) = r_opt {
                self.push_stmt(
                    StatementKind::Assign(res_place.clone(), Rvalue::Use(r)),
                    rhs.span,
                );
            }
            self.emit_cleanups_from(rhs_depth, None, &[], rhs.span)?;
        }
        self.scope_stack.pop();
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Goto { target: merge_bb }, rhs.span);
        }

        self.cur_bb = merge_bb;
        Ok(Some(Operand::Copy(res_place)))
    }

    fn lower_if(
        &mut self,
        cond: &'a HirExpr,
        then_block: &'a HirBlock,
        else_branch: Option<&'a HirExpr>,
        res_ty: &Ty,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let Some(c) = self.lower_expr(cond)? else {
            return Ok(None);
        };
        let then_bb = self.new_block(false);
        let else_bb = self.new_block(false);
        let merge_bb = self.new_block(false);

        let mut cold_targets = Vec::new();
        let then_cold = block_has_cold_path(then_block);
        let else_cold = else_branch.is_some_and(expr_has_cold_path);
        if then_cold && !else_cold {
            cold_targets.push(then_bb);
        } else if else_cold && !then_cold {
            cold_targets.push(else_bb);
        }

        let res_place = if *res_ty != Ty::Unit {
            let tmp = self.new_temp(res_ty.clone(), span);
            Some(Place::from_local(tmp, res_ty.clone()))
        } else {
            None
        };

        self.terminate(
            TerminatorKind::SwitchInt {
                discr: c,
                targets: vec![(1, then_bb)],
                otherwise: else_bb,
                cold_targets,
            },
            span,
        );

        let pre_env = self.bounds_env.clone();
        let mut merge_reachable = false;

        self.cur_bb = then_bb;
        self.bounds_env = pre_env.clone();
        self.bounds_env.apply_cond_facts(cond, true, self.hir);
        let tv = self.lower_block(then_block)?;
        let then_terminated = self.is_terminated();
        if !then_terminated {
            if let (Some(dst), Some(v)) = (&res_place, tv) {
                let consumed = self.consume_operand(v, span);
                self.push_stmt(
                    StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                    span,
                );
                self.set_drop_flag(dst.local, true, span);
            }
            self.terminate(TerminatorKind::Goto { target: merge_bb }, span);
            merge_reachable = true;
        }

        self.cur_bb = else_bb;
        self.bounds_env = pre_env.clone();
        self.bounds_env.apply_cond_facts(cond, false, self.hir);
        let else_terminated = if let Some(eb) = else_branch {
            let ev = self.lower_expr(eb)?;
            let term = self.is_terminated();
            if !term {
                if let (Some(dst), Some(v)) = (&res_place, ev) {
                    let consumed = self.consume_operand(v, eb.span);
                    self.push_stmt(
                        StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                        eb.span,
                    );
                    self.set_drop_flag(dst.local, true, eb.span);
                }
                self.terminate(TerminatorKind::Goto { target: merge_bb }, eb.span);
                merge_reachable = true;
            }
            term
        } else {
            self.terminate(TerminatorKind::Goto { target: merge_bb }, span);
            merge_reachable = true;
            false
        };

        self.cur_bb = merge_bb;
        self.bounds_env = pre_env;
        if !then_terminated {
            let then_inv = collect_block_invalidations(then_block);
            self.bounds_env.apply_invalidations(&then_inv);
        }
        if !else_terminated
            && let Some(eb) = else_branch
        {
            let mut else_inv = Invalidations::default();
            collect_expr_invalidations(eb, &mut else_inv);
            self.bounds_env.apply_invalidations(&else_inv);
        }
        if then_terminated && !else_terminated {
            self.bounds_env.apply_cond_facts(cond, false, self.hir);
        } else if else_terminated && !then_terminated {
            self.bounds_env.apply_cond_facts(cond, true, self.hir);
        }
        if !merge_reachable {
            self.terminate(TerminatorKind::Unreachable, span);
            return Ok(None);
        }
        Ok(match res_place {
            Some(p) => {
                if self.locals[p.local.0 as usize].needs_drop {
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(MirCleanup::DropTemp(p.local));
                    }
                }
                Some(self.operand_for_temp(p))
            }
            None => Some(Operand::Const(MirConst::Unit)),
        })
    }

    fn emit_special_call(
        &mut self,
        callee: MirCallee,
        args: Vec<MirArg>,
        ret_ty: &Ty,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let next_bb = self.new_block(false);
        let (dest, ret_tmp_opt) = if *ret_ty == Ty::Unit {
            (None, None)
        } else {
            let tmp = self.new_temp(ret_ty.clone(), span);
            let dst = Place::from_local(tmp, ret_ty.clone());
            (Some(dst), Some(tmp))
        };
        self.terminate(
            TerminatorKind::Call {
                callee,
                args,
                destination: dest.clone(),
                target: Some(next_bb),
            },
            span,
        );
        self.cur_bb = next_bb;
        if let (Some(dst), Some(tmp)) = (dest, ret_tmp_opt) {
            self.mark_temp_live(tmp, span);
            Ok(Some(self.operand_for_temp(dst)))
        } else {
            Ok(Some(Operand::Const(MirConst::Unit)))
        }
    }

    fn emit_for_loop(
        &mut self,
        var_id: LocalId,
        var_ty: &Ty,
        start_op: Operand,
        end_op: Operand,
        body: &'a HirBlock,
        span: Span,
    ) -> Result<(), MirLowerError> {
        let var_place = Place::from_local(var_id, var_ty.clone());
        self.push_stmt(
            StatementKind::Assign(var_place.clone(), Rvalue::Use(start_op)),
            span,
        );

        let cond_bb = self.new_block(false);
        let body_bb = self.new_block(false);
        let step_bb = self.new_block(false);
        let exit_bb = self.new_block(false);

        self.terminate(TerminatorKind::Goto { target: cond_bb }, span);

        self.cur_bb = cond_bb;
        let cmp_tmp = self.new_raw_temp(Ty::Bool, span);
        let cmp_place = Place::from_local(cmp_tmp, Ty::Bool);
        self.push_stmt(
            StatementKind::Assign(
                cmp_place.clone(),
                Rvalue::BinaryOp {
                    op: BinOp::Lt,
                    lhs: Operand::Copy(var_place.clone()),
                    rhs: end_op,
                    relaxed: false,
                },
            ),
            span,
        );
        self.terminate(
            TerminatorKind::SwitchInt {
                discr: Operand::Copy(cmp_place),
                targets: vec![(1, body_bb)],
                otherwise: exit_bb,
                cold_targets: Vec::new(),
            },
            span,
        );

        self.cur_bb = body_bb;
        self.loop_stack.push(LoopTarget {
            break_bb: exit_bb,
            continue_bb: step_bb,
        });
        let _ = self.lower_block_inner(body, true, false)?;
        self.loop_stack.pop();
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Goto { target: step_bb }, span);
        }

        self.cur_bb = step_bb;
        let one = if var_ty.is_unsigned_int() {
            MirConst::UInt {
                val: 1,
                ty: var_ty.clone(),
            }
        } else {
            MirConst::Int {
                val: 1,
                ty: var_ty.clone(),
            }
        };
        self.push_stmt(
            StatementKind::Assign(
                var_place.clone(),
                Rvalue::BinaryOp {
                    op: BinOp::Add,
                    lhs: Operand::Copy(var_place),
                    rhs: Operand::Const(one),
                    relaxed: false,
                },
            ),
            span,
        );
        self.terminate(TerminatorKind::Goto { target: cond_bb }, span);

        self.cur_bb = exit_bb;
        Ok(())
    }

    fn emit_u64_checked_op(
        &mut self,
        op: CheckedU64Op,
        lhs: Operand,
        rhs: Operand,
        span: Span,
    ) -> (Operand, Operand) {
        let tup_ty = Ty::Tuple(vec![Ty::Usize, Ty::Bool]);
        let tup_local = self.new_raw_temp(tup_ty.clone(), span);
        let tup_place = Place::from_local(tup_local, tup_ty);
        self.push_stmt(
            StatementKind::Assign(tup_place.clone(), Rvalue::CheckedU64Op { op, lhs, rhs }),
            span,
        );
        let mut val_p = tup_place.clone();
        val_p.projection.push(PlaceElem::TupleIndex(0));
        val_p.ty = Ty::Usize;
        let mut ovf_p = tup_place;
        ovf_p.projection.push(PlaceElem::TupleIndex(1));
        ovf_p.ty = Ty::Bool;
        (Operand::Copy(val_p), Operand::Copy(ovf_p))
    }

    fn combine_opt_bool_or(
        &mut self,
        a: Option<Operand>,
        b: Option<Operand>,
        span: Span,
    ) -> Option<Operand> {
        match (a, b) {
            (None, x) | (x, None) => x,
            (Some(x), Some(y)) => {
                let tmp = self.new_raw_temp(Ty::Bool, span);
                let dst = Place::from_local(tmp, Ty::Bool);
                self.push_stmt(
                    StatementKind::Assign(
                        dst.clone(),
                        Rvalue::BinaryOp {
                            op: BinOp::BitOr,
                            lhs: x,
                            rhs: y,
                            relaxed: false,
                        },
                    ),
                    span,
                );
                Some(Operand::Copy(dst))
            }
        }
    }

    fn emit_index_expr_max(
        &mut self,
        expr: &IndexExpr,
        loop_max_vals: &HashMap<usize, Operand>,
        span: Span,
    ) -> (Operand, Option<Operand>) {
        match expr {
            IndexExpr::Const(c) => (
                Operand::Const(MirConst::UInt {
                    val: *c as u128,
                    ty: Ty::Usize,
                }),
                None,
            ),
            IndexExpr::InvariantLocal(id) => {
                let mid = self.mir_local(*id);
                (Operand::Copy(Place::from_local(mid, Ty::Usize)), None)
            }
            IndexExpr::LoopVar(v) => (loop_max_vals[v].clone(), None),
            IndexExpr::Add(l, r) => {
                let (lv, lovf) = self.emit_index_expr_max(l, loop_max_vals, span);
                let (rv, rovf) = self.emit_index_expr_max(r, loop_max_vals, span);
                let (val, op_ovf) = self.emit_u64_checked_op(CheckedU64Op::Add, lv, rv, span);
                let ovf = self.combine_opt_bool_or(lovf, rovf, span);
                let ovf = self.combine_opt_bool_or(ovf, Some(op_ovf), span);
                (val, ovf)
            }
            IndexExpr::Mul(l, r) => {
                let (lv, lovf) = self.emit_index_expr_max(l, loop_max_vals, span);
                let (rv, rovf) = self.emit_index_expr_max(r, loop_max_vals, span);
                let (val, op_ovf) = self.emit_u64_checked_op(CheckedU64Op::Mul, lv, rv, span);
                let ovf = self.combine_opt_bool_or(lovf, rovf, span);
                let ovf = self.combine_opt_bool_or(ovf, Some(op_ovf), span);
                (val, ovf)
            }
        }
    }

    fn emit_nest_versioned_guard(
        &mut self,
        plan: &NestVersionPlan<'a>,
        root_end: Operand,
        span: Span,
    ) -> Result<Operand, MirLowerError> {
        let one = Operand::Const(MirConst::UInt {
            val: 1,
            ty: Ty::Usize,
        });
        let (root_max, root_sub_ovf) = self.emit_u64_checked_op(CheckedU64Op::Sub, root_end, one.clone(), span);
        let mut any_ovf = Some(root_sub_ovf);
        let mut loop_max_vals = HashMap::new();
        loop_max_vals.insert(plan.root_var, root_max);

        for lb in &plan.inner_loops {
            let (end_val, end_ovf) = self.emit_index_expr_max(&lb.end_expr, &loop_max_vals, span);
            let (max_val, sub_ovf) = self.emit_u64_checked_op(CheckedU64Op::Sub, end_val, one.clone(), span);
            any_ovf = self.combine_opt_bool_or(any_ovf, end_ovf, span);
            any_ovf = self.combine_opt_bool_or(any_ovf, Some(sub_ovf), span);
            loop_max_vals.insert(lb.var_local, max_val);
        }

        let guard_tmp = self.new_raw_temp(Ty::Bool, span);
        let guard_place = Place::from_local(guard_tmp, Ty::Bool);
        self.push_stmt(
            StatementKind::Assign(
                guard_place.clone(),
                Rvalue::UnaryOp {
                    op: UnaryOp::Not,
                    operand: any_ovf.unwrap(),
                    relaxed: false,
                },
            ),
            span,
        );
        let mut guard = Operand::Copy(guard_place);

        for vg in &plan.guards {
            let (max_idx, idx_ovf) = self.emit_index_expr_max(&vg.max_index, &loop_max_vals, span);
            let base_mir_place = self.lower_place(vg.base_place)?;
            let len_tmp = self.new_raw_temp(Ty::Usize, span);
            let len_place = Place::from_local(len_tmp, Ty::Usize);
            self.push_stmt(
                StatementKind::Assign(len_place.clone(), Rvalue::ContainerLen(base_mir_place)),
                span,
            );
            let ult_tmp = self.new_raw_temp(Ty::Bool, span);
            let ult_place = Place::from_local(ult_tmp, Ty::Bool);
            self.push_stmt(
                StatementKind::Assign(
                    ult_place.clone(),
                    Rvalue::BinaryOp {
                        op: BinOp::Lt,
                        lhs: max_idx,
                        rhs: Operand::Copy(len_place),
                        relaxed: false,
                    },
                ),
                span,
            );
            let access_ok = if let Some(ovf) = idx_ovf {
                let novf_tmp = self.new_raw_temp(Ty::Bool, span);
                let novf_place = Place::from_local(novf_tmp, Ty::Bool);
                self.push_stmt(
                    StatementKind::Assign(
                        novf_place.clone(),
                        Rvalue::UnaryOp {
                            op: UnaryOp::Not,
                            operand: ovf,
                            relaxed: false,
                        },
                    ),
                    span,
                );
                let aok_tmp = self.new_raw_temp(Ty::Bool, span);
                let aok_place = Place::from_local(aok_tmp, Ty::Bool);
                self.push_stmt(
                    StatementKind::Assign(
                        aok_place.clone(),
                        Rvalue::BinaryOp {
                            op: BinOp::BitAnd,
                            lhs: Operand::Copy(ult_place),
                            rhs: Operand::Copy(novf_place),
                            relaxed: false,
                        },
                    ),
                    span,
                );
                Operand::Copy(aok_place)
            } else {
                Operand::Copy(ult_place)
            };
            let next_guard_tmp = self.new_raw_temp(Ty::Bool, span);
            self.locals[next_guard_tmp.0 as usize].name = Some("lv.guard".into());
            let next_guard_place = Place::from_local(next_guard_tmp, Ty::Bool);
            self.push_stmt(
                StatementKind::Assign(
                    next_guard_place.clone(),
                    Rvalue::BinaryOp {
                        op: BinOp::BitAnd,
                        lhs: guard,
                        rhs: access_ok,
                        relaxed: false,
                    },
                ),
                span,
            );
            guard = Operand::Copy(next_guard_place);
        }
        Ok(guard)
    }

    fn lower_index_local(
        &mut self,
        base: &'a HirPlace,
        index: &'a HirExpr,
    ) -> Result<(LocalId, bool), MirLowerError> {
        let unchecked = match &base.ty {
            Ty::Array { len, .. } => self.bounds_env.is_array_index_proven(base, index, *len),
            Ty::Slice(_) | Ty::SliceMut(_) => {
                self.bounds_env.is_container_index_proven(base, index)
            }
            Ty::Struct(sid)
                if self.hir.structs[*sid].name.starts_with("List__")
                    || self.hir.structs[*sid].soa_elem.is_some() =>
            {
                self.bounds_env.is_container_index_proven(base, index)
            }
            _ => false,
        };
        let idx_op = self
            .lower_expr(index)?
            .ok_or_else(|| self.unsupported("diverging index expression"))?;
        let idx_local = match idx_op {
            Operand::Copy(ip) | Operand::Move(ip) if ip.projection.is_empty() => ip.local,
            other => {
                let tmp = self.new_raw_temp(index.ty.clone(), index.span);
                self.push_stmt(
                    StatementKind::Assign(
                        Place::from_local(tmp, index.ty.clone()),
                        Rvalue::Use(other),
                    ),
                    index.span,
                );
                tmp
            }
        };
        Ok((idx_local, unchecked))
    }

    fn materialize_place(&mut self, expr: &'a HirExpr) -> Result<Place, MirLowerError> {
        if let HirExprKind::Place(p) = &expr.kind {
            return self.lower_place(p);
        }
        let op = self
            .lower_expr(expr)?
            .ok_or_else(|| self.unsupported("diverging expression in place context"))?;
        if let Operand::Move(ref p) | Operand::Copy(ref p) = op
            && p.projection.is_empty()
        {
            return Ok(p.clone());
        }
        let tmp = self.new_temp(expr.ty.clone(), expr.span);
        let dst = Place::from_local(tmp, expr.ty.clone());
        let consumed = self.consume_operand(op, expr.span);
        self.push_stmt(
            StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
            expr.span,
        );
        self.mark_temp_live(tmp, expr.span);
        Ok(dst)
    }

    fn lower_match(
        &mut self,
        scrutinee: &'a HirExpr,
        arms: &'a [HirMatchArm],
        res_ty: &Ty,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let scr_place = self.materialize_place(scrutinee)?;
        let merge_bb = self.new_block(false);
        let res_place = if *res_ty != Ty::Unit {
            let tmp = self.new_temp(res_ty.clone(), span);
            Some(Place::from_local(tmp, res_ty.clone()))
        } else {
            None
        };
        let pre_match_env = self.bounds_env.clone();
        let mut merge_reachable = false;

        for (arm_i, arm) in arms.iter().enumerate() {
            let arm_bb = self.new_block(false);
            let next_bb = self.new_block(false);
            let arm_cold = expr_has_cold_path(&arm.body);
            let rest_all_cold = !arms[arm_i + 1..].is_empty()
                && arms[arm_i + 1..].iter().all(|a| expr_has_cold_path(&a.body));
            let cold_hint = if arm_cold && !rest_all_cold {
                Some(arm_bb)
            } else if !arm_cold && rest_all_cold {
                Some(next_bb)
            } else {
                None
            };

            let arm_depth = self.scope_stack.len();
            self.scope_stack.push(MirScopeFrame {
                is_loop_body: false,
                cleanups: Vec::new(),
            });

            self.lower_pattern_test(&arm.pattern, &scr_place, arm_bb, next_bb, cold_hint, span)?;

            self.cur_bb = arm_bb;
            self.bounds_env = pre_match_env.clone();
            let val = self.lower_expr(&arm.body)?;
            if !self.is_terminated() {
                if let (Some(dst), Some(v)) = (&res_place, val) {
                    let consumed = self.consume_operand(v, arm.body.span);
                    self.push_stmt(
                        StatementKind::Assign(dst.clone(), Rvalue::Use(consumed)),
                        arm.body.span,
                    );
                    self.set_drop_flag(dst.local, true, arm.body.span);
                }
                self.emit_cleanups_from(arm_depth, None, &arm.partial_drops, arm.body.span)?;
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: merge_bb }, arm.body.span);
                    merge_reachable = true;
                }
            }
            self.scope_stack.pop();
            self.cur_bb = next_bb;
        }

        // Exhaustive match fallback
        self.terminate(TerminatorKind::Unreachable, span);

        self.cur_bb = merge_bb;
        let mut all_arm_inv = Invalidations::default();
        for arm in arms {
            collect_expr_invalidations(&arm.body, &mut all_arm_inv);
        }
        self.bounds_env = pre_match_env;
        self.bounds_env.apply_invalidations(&all_arm_inv);
        if !merge_reachable {
            self.terminate(TerminatorKind::Unreachable, span);
            return Ok(None);
        }
        Ok(match res_place {
            Some(p) => {
                if self.locals[p.local.0 as usize].needs_drop {
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(MirCleanup::DropTemp(p.local));
                    }
                }
                Some(self.operand_for_temp(p))
            }
            None => Some(Operand::Const(MirConst::Unit)),
        })
    }

    fn lower_pattern_test(
        &mut self,
        pat: &HirPattern,
        place: &Place,
        match_bb: BasicBlockId,
        fail_bb: BasicBlockId,
        cold_hint: Option<BasicBlockId>,
        span: Span,
    ) -> Result<(), MirLowerError> {
        let mut cold_targets = Vec::new();
        if let Some(cb) = cold_hint {
            cold_targets.push(cb);
        }
        match pat {
            HirPattern::Wildcard => {
                self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                Ok(())
            }
            HirPattern::Bind(local_id) => {
                let mid = self.mir_local(*local_id);
                let dst_ty = self.locals[mid.0 as usize].ty.clone();
                let dst_owns = self.locals[mid.0 as usize].needs_drop;
                let dst = Place::from_local(mid, dst_ty);
                let op = if dst_owns {
                    if place.projection.is_empty() {
                        self.set_drop_flag(place.local, false, span);
                    }
                    Operand::Move(place.clone())
                } else {
                    Operand::Copy(place.clone())
                };
                self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(op)), span);
                if dst_owns {
                    self.set_drop_flag(mid, true, span);
                    if let Some(frame) = self.scope_stack.last_mut() {
                        frame.cleanups.push(MirCleanup::DropLocal(*local_id, mid));
                    }
                }
                self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                Ok(())
            }
            HirPattern::BoolLit(b) => {
                let target_val = u128::from(*b);
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(place.clone()),
                        targets: vec![(target_val, match_bb)],
                        otherwise: fail_bb,
                        cold_targets,
                    },
                    span,
                );
                Ok(())
            }
            HirPattern::IntLit(n) => {
                let val_u128 = match place.ty.int_bits() {
                    Some(8) => (*n as u8) as u128,
                    Some(16) => (*n as u16) as u128,
                    Some(32) => (*n as u32) as u128,
                    Some(128) if place.ty.is_signed_int() => (*n as i128) as u128,
                    _ => (*n as u64) as u128,
                };
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(place.clone()),
                        targets: vec![(val_u128, match_bb)],
                        otherwise: fail_bb,
                        cold_targets,
                    },
                    span,
                );
                Ok(())
            }
            HirPattern::CharLit(ch) => {
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(place.clone()),
                        targets: vec![(*ch as u128, match_bb)],
                        otherwise: fail_bb,
                        cold_targets,
                    },
                    span,
                );
                Ok(())
            }
            HirPattern::Variant {
                enum_id,
                variant_idx,
                bindings,
            } => {
                let tag_tmp = self.new_raw_temp(Ty::I32, span);
                let tag_place = Place::from_local(tag_tmp, Ty::I32);
                self.push_stmt(
                    StatementKind::Assign(tag_place.clone(), Rvalue::Discriminant(place.clone())),
                    span,
                );
                let bind_bb = self.new_block(false);
                let mut v_cold = Vec::new();
                if cold_hint == Some(match_bb) {
                    v_cold.push(bind_bb);
                } else if cold_hint == Some(fail_bb) {
                    v_cold.push(fail_bb);
                }
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(tag_place),
                        targets: vec![(*variant_idx as u128, bind_bb)],
                        otherwise: fail_bb,
                        cold_targets: v_cold,
                    },
                    span,
                );
                self.cur_bb = bind_bb;
                let vfields = &self.hir.enums[*enum_id].variants[*variant_idx].fields;
                let any_drop_moved = bindings.iter().enumerate().any(|(fi, b)| {
                    b.is_some_and(|hid| {
                        let decl = &self.locals[self.mir_local(hid).0 as usize];
                        decl.needs_drop
                            || (decl.name.as_deref() == Some("__for_item")
                                && self.hir.ty_needs_drop(&vfields[fi].1))
                    })
                });
                if any_drop_moved && place.projection.is_empty() {
                    // Scrutinee payload moved into owned bindings: clear scrutinee drop flag so
                    // bound fields are dropped by the arm bindings (and any unbound drop fields below).
                    self.set_drop_flag(place.local, false, span);
                }
                for (fi, bind_opt) in bindings.iter().enumerate() {
                    let fty = vfields[fi].1.clone();
                    let mut src = place.clone();
                    src.projection.push(PlaceElem::Downcast(*variant_idx));
                    src.projection.push(PlaceElem::Field(fi));
                    src.ty = fty.clone();
                    if let Some(hid) = bind_opt {
                        let mid = self.mir_local(*hid);
                        let dst_owns = self.locals[mid.0 as usize].needs_drop;
                        let dst = Place::from_local(mid, fty.clone());
                        let op = if dst_owns {
                            Operand::Move(src)
                        } else {
                            Operand::Copy(src)
                        };
                        self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(op)), span);
                        if dst_owns {
                            self.set_drop_flag(mid, true, span);
                            if let Some(frame) = self.scope_stack.last_mut() {
                                frame.cleanups.push(MirCleanup::DropLocal(*hid, mid));
                            }
                        }
                    } else if any_drop_moved && self.hir.ty_needs_drop(&fty) {
                        // Drop unbound drop-requiring sibling field when scrutinee flag was cleared.
                        self.emit_drop_place_uncond(src, span);
                    }
                }
                self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                Ok(())
            }
            HirPattern::Tuple(sub_pats) => {
                let Ty::Tuple(elem_tys) = &place.ty else {
                    return Err(self.unsupported("Tuple pattern on non-Tuple scrutinee"));
                };
                if sub_pats.is_empty() {
                    self.terminate(TerminatorKind::Goto { target: match_bb }, span);
                    return Ok(());
                }
                let any_drop_moved = sub_pats.iter().any(|sp| self.pattern_moves_drop(sp));
                if any_drop_moved && place.projection.is_empty() {
                    self.set_drop_flag(place.local, false, span);
                }
                for (i, sub) in sub_pats.iter().enumerate() {
                    let is_last = i + 1 == sub_pats.len();
                    let next_step_bb = if is_last { match_bb } else { self.new_block(false) };
                    let mut elem_place = place.clone();
                    elem_place.projection.push(PlaceElem::TupleIndex(i));
                    elem_place.ty = elem_tys[i].clone();
                    if any_drop_moved
                        && matches!(sub, HirPattern::Wildcard)
                        && self.hir.ty_needs_drop(&elem_tys[i])
                    {
                        self.emit_drop_place_uncond(elem_place, span);
                        self.terminate(TerminatorKind::Goto { target: next_step_bb }, span);
                    } else {
                        self.lower_pattern_test(sub, &elem_place, next_step_bb, fail_bb, None, span)?;
                    }
                    if !is_last {
                        self.cur_bb = next_step_bb;
                    }
                }
                Ok(())
            }
        }
    }

    fn pattern_moves_drop(&self, pat: &HirPattern) -> bool {
        match pat {
            HirPattern::Bind(hid) => self.locals[self.mir_local(*hid).0 as usize].needs_drop,
            HirPattern::Variant { bindings, .. } => bindings
                .iter()
                .any(|b| b.is_some_and(|hid| self.locals[self.mir_local(hid).0 as usize].needs_drop)),
            HirPattern::Tuple(sub_pats) => sub_pats.iter().any(|sp| self.pattern_moves_drop(sp)),
            HirPattern::Wildcard
            | HirPattern::BoolLit(_)
            | HirPattern::IntLit(_)
            | HirPattern::CharLit(_) => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn lower_try(
        &mut self,
        inner: &'a HirExpr,
        ok_variant: usize,
        err_variant: usize,
        ret_enum_id: usize,
        is_result: bool,
        partial_drops: &[(usize, Vec<Vec<usize>>)],
        ok_ty: &Ty,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let Ty::Enum(src_enum_id) = inner.ty else {
            return Err(self.unsupported("`?` on non-enum expression"));
        };
        let src_place = self.materialize_place(inner)?;
        let tag_tmp = self.new_raw_temp(Ty::I32, span);
        let tag_place = Place::from_local(tag_tmp, Ty::I32);
        self.push_stmt(
            StatementKind::Assign(tag_place.clone(), Rvalue::Discriminant(src_place.clone())),
            span,
        );

        let ok_bb = self.new_block(false);
        let err_bb = self.new_block(false);
        let cont_bb = self.new_block(false);

        self.terminate(
            TerminatorKind::SwitchInt {
                discr: Operand::Copy(tag_place),
                targets: vec![(ok_variant as u128, ok_bb)],
                otherwise: err_bb,
                cold_targets: vec![err_bb],
            },
            span,
        );

        // Err / None early return
        self.cur_bb = err_bb;
        let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
        let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
        let err_operands = if is_result
            && !self.hir.enums[src_enum_id].variants[err_variant]
                .fields
                .is_empty()
        {
            let err_fty = self.hir.enums[src_enum_id].variants[err_variant].fields[0]
                .1
                .clone();
            if self.hir.ty_needs_drop(&err_fty) && src_place.projection.is_empty() {
                self.set_drop_flag(src_place.local, false, span);
            }
            let mut err_src = src_place.clone();
            err_src.projection.push(PlaceElem::Downcast(err_variant));
            err_src.projection.push(PlaceElem::Field(0));
            err_src.ty = err_fty.clone();
            vec![if self.hir.ty_needs_drop(&err_fty) {
                Operand::Move(err_src)
            } else {
                Operand::Copy(err_src)
            }]
        } else {
            Vec::new()
        };
        self.push_stmt(
            StatementKind::Assign(
                ret_place,
                Rvalue::Aggregate {
                    kind: AggregateKind::Enum {
                        enum_id: ret_enum_id,
                        variant_idx: err_variant,
                    },
                    operands: err_operands,
                },
            ),
            span,
        );
        let err_cond = if self.cur_ret_is_result {
            Some(Operand::Const(MirConst::Bool(true)))
        } else {
            None
        };
        self.emit_cleanups_from(0, err_cond, partial_drops, span)?;
        if !self.is_terminated() {
            self.terminate(TerminatorKind::Return, span);
        }

        // Ok / Some unwrap
        self.cur_bb = ok_bb;
        let out_op = if *ok_ty == Ty::Unit
            || self.hir.enums[src_enum_id].variants[ok_variant]
                .fields
                .is_empty()
        {
            Operand::Const(MirConst::Unit)
        } else {
            if self.hir.ty_needs_drop(ok_ty) && src_place.projection.is_empty() {
                self.set_drop_flag(src_place.local, false, span);
            }
            let mut ok_src = src_place;
            ok_src.projection.push(PlaceElem::Downcast(ok_variant));
            ok_src.projection.push(PlaceElem::Field(0));
            ok_src.ty = ok_ty.clone();
            let out_tmp = self.new_temp(ok_ty.clone(), span);
            let out_place = Place::from_local(out_tmp, ok_ty.clone());
            let op = if self.hir.ty_needs_drop(ok_ty) {
                Operand::Move(ok_src)
            } else {
                Operand::Copy(ok_src)
            };
            self.push_stmt(StatementKind::Assign(out_place.clone(), Rvalue::Use(op)), span);
            self.mark_temp_live(out_tmp, span);
            self.operand_for_temp(out_place)
        };
        self.terminate(TerminatorKind::Goto { target: cont_bb }, span);

        self.cur_bb = cont_bb;
        Ok(Some(out_op))
    }
}

fn block_has_cold_path(block: &HirBlock) -> bool {
    block.stmts.iter().any(|s| match s {
        HirStmt::Expr(e) | HirStmt::Let { value: e, .. } | HirStmt::Assign { value: e, .. } => {
            expr_has_cold_path(e)
        }
        _ => false,
    }) || block.tail.as_deref().is_some_and(expr_has_cold_path)
}

fn expr_has_cold_path(expr: &HirExpr) -> bool {
    match &expr.kind {
        HirExprKind::Call {
            callee: HirCallee::Builtin(Builtin::ColdPath),
            ..
        } => true,
        HirExprKind::Block(b) | HirExprKind::Relaxed(b) => block_has_cold_path(b),
        _ => false,
    }
}


