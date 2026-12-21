use std::fmt;

use ks_sema::{
    Builtin, HirArg, HirBlock, HirCallee, HirExpr, HirExprKind, HirFn, HirModule, HirPlace,
    HirPlaceKind, HirStmt, Ty,
};
use ks_syntax::{AssignOp, BinOp, Span};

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
    params: Vec<LocalId>,
    locals: Vec<LocalDecl>,
    /// Maps HIR `local_id` -> MIR `LocalId`.
    hir_to_mir_local: Vec<LocalId>,
    blocks: Vec<BasicBlockData>,
    cur_bb: BasicBlockId,
    in_relaxed: bool,
    loop_stack: Vec<LoopTarget>,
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
            params,
            locals,
            hir_to_mir_local,
            blocks: vec![BasicBlockData::new(false)],
            cur_bb: START_BLOCK,
            in_relaxed: f.relaxed,
            loop_stack: Vec::new(),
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

    fn new_temp(&mut self, ty: Ty, span: Span) -> LocalId {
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

    fn operand_for_place(&self, place: Place) -> Operand {
        if self.hir.ty_needs_drop(&place.ty) {
            Operand::Move(place)
        } else {
            Operand::Copy(place)
        }
    }

    fn lower_body(&mut self, f: &HirFn) -> Result<(), MirLowerError> {
        // Chunk 1/2 handles scalar/view locals and control flow; aggregates and drops land in Chunks 3+.
        if self.locals.iter().any(|l| l.needs_drop) {
            return Err(self.unsupported("drop-requiring locals (scheduled for MIR Chunk 3)"));
        }
        if self.locals.iter().any(|l| l.ty.is_aggregate() || l.ty.is_simd() || l.ty.is_mask()) {
            return Err(self.unsupported("aggregate/SIMD locals (scheduled for MIR Chunk 3+)"));
        }
        let val = self.lower_block(&f.body)?;
        if !self.is_terminated() {
            if let Some(op) = val {
                let ret_place = Place::from_local(RETURN_PLACE, f.ret_ty.clone());
                self.push_stmt(StatementKind::Assign(ret_place, Rvalue::Use(op)), f.span);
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

    fn lower_block(&mut self, block: &HirBlock) -> Result<Option<Operand>, MirLowerError> {
        if !block.partial_drops.is_empty() {
            return Err(self.unsupported("partial drops (scheduled for MIR Chunk 3)"));
        }
        for stmt in &block.stmts {
            if self.is_terminated() {
                break;
            }
            self.lower_stmt(stmt)?;
        }
        if self.is_terminated() {
            return Ok(None);
        }
        if let Some(ref tail) = block.tail {
            self.lower_expr(tail)
        } else {
            Ok(None)
        }
    }

    fn lower_stmt(&mut self, stmt: &HirStmt) -> Result<(), MirLowerError> {
        match stmt {
            HirStmt::Let { local_id, value } => {
                let dst_id = self.mir_local(*local_id);
                let dst_ty = self.locals[dst_id.0 as usize].ty.clone();
                let dst = Place::from_local(dst_id, dst_ty);
                if let Some(op) = self.lower_expr(value)? {
                    self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(op)), value.span);
                }
                Ok(())
            }
            HirStmt::Assign {
                target,
                op,
                value,
                ..
            } => {
                let dst = self.lower_place(target)?;
                let rhs = self
                    .lower_expr(value)?
                    .unwrap_or(Operand::Const(MirConst::Unit));
                if *op == AssignOp::Assign {
                    self.push_stmt(StatementKind::Assign(dst, Rvalue::Use(rhs)), target.span);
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
                    let lhs = self.operand_for_place(dst.clone());
                    let rv = Rvalue::BinaryOp {
                        op: bin,
                        lhs,
                        rhs,
                        relaxed: self.in_relaxed,
                    };
                    self.push_stmt(StatementKind::Assign(dst, rv), target.span);
                }
                Ok(())
            }
            HirStmt::Expr(e) => {
                let _ = self.lower_expr(e)?;
                Ok(())
            }
            HirStmt::While { cond, body } => {
                let cond_bb = self.new_block(false);
                let body_bb = self.new_block(false);
                let exit_bb = self.new_block(false);

                self.terminate(TerminatorKind::Goto { target: cond_bb }, cond.span);
                self.cur_bb = cond_bb;
                let cond_op = self
                    .lower_expr(cond)?
                    .unwrap_or(Operand::Const(MirConst::Bool(false)));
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
                self.loop_stack.push(LoopTarget {
                    break_bb: exit_bb,
                    continue_bb: cond_bb,
                });
                let _ = self.lower_block(body)?;
                self.loop_stack.pop();
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: cond_bb }, cond.span);
                }
                self.cur_bb = exit_bb;
                Ok(())
            }
            HirStmt::Loop { body } => {
                let body_bb = self.new_block(false);
                let exit_bb = self.new_block(false);
                self.terminate(TerminatorKind::Goto { target: body_bb }, self.fn_span);

                self.cur_bb = body_bb;
                self.loop_stack.push(LoopTarget {
                    break_bb: exit_bb,
                    continue_bb: body_bb,
                });
                let _ = self.lower_block(body)?;
                self.loop_stack.pop();
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: body_bb }, self.fn_span);
                }
                self.cur_bb = exit_bb;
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
                let var_place = Place::from_local(var_id, var_ty.clone());

                let start_op = self
                    .lower_expr(start)?
                    .ok_or_else(|| self.unsupported("diverging `for` start expression"))?;
                let end_op = self
                    .lower_expr(end)?
                    .ok_or_else(|| self.unsupported("diverging `for` end expression"))?;
                let end_tmp = self.new_temp(var_ty.clone(), end.span);
                let end_place = Place::from_local(end_tmp, var_ty.clone());
                self.push_stmt(
                    StatementKind::Assign(var_place.clone(), Rvalue::Use(start_op)),
                    start.span,
                );
                self.push_stmt(
                    StatementKind::Assign(end_place.clone(), Rvalue::Use(end_op)),
                    end.span,
                );

                let cond_bb = self.new_block(false);
                let body_bb = self.new_block(false);
                let step_bb = self.new_block(false);
                let exit_bb = self.new_block(false);

                self.terminate(TerminatorKind::Goto { target: cond_bb }, start.span);

                self.cur_bb = cond_bb;
                let cmp_tmp = self.new_temp(Ty::Bool, start.span);
                let cmp_place = Place::from_local(cmp_tmp, Ty::Bool);
                self.push_stmt(
                    StatementKind::Assign(
                        cmp_place.clone(),
                        Rvalue::BinaryOp {
                            op: BinOp::Lt,
                            lhs: Operand::Copy(var_place.clone()),
                            rhs: Operand::Copy(end_place),
                            relaxed: false,
                        },
                    ),
                    start.span,
                );
                self.terminate(
                    TerminatorKind::SwitchInt {
                        discr: Operand::Copy(cmp_place),
                        targets: vec![(1, body_bb)],
                        otherwise: exit_bb,
                        cold_targets: Vec::new(),
                    },
                    start.span,
                );

                self.cur_bb = body_bb;
                self.loop_stack.push(LoopTarget {
                    break_bb: exit_bb,
                    continue_bb: step_bb,
                });
                let _ = self.lower_block(body)?;
                self.loop_stack.pop();
                if !self.is_terminated() {
                    self.terminate(TerminatorKind::Goto { target: step_bb }, start.span);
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
                    start.span,
                );
                self.terminate(TerminatorKind::Goto { target: cond_bb }, start.span);

                self.cur_bb = exit_bb;
                Ok(())
            }
            HirStmt::BindBorrow { .. } => {
                Err(self.unsupported("BindBorrow (scheduled for MIR Chunk 2/3)"))
            }
            HirStmt::Defer(_) | HirStmt::ErrDefer(_) => {
                Err(self.unsupported("defer/errdefer (scheduled for MIR Chunk 3)"))
            }
        }
    }

    fn lower_place(&mut self, place: &HirPlace) -> Result<Place, MirLowerError> {
        match &place.kind {
            HirPlaceKind::Local(id) => {
                let mid = self.mir_local(*id);
                Ok(Place::from_local(mid, place.ty.clone()))
            }
            HirPlaceKind::Field { base, field_idx } => {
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
                let mut p = self.lower_place(base)?;
                let idx_op = self
                    .lower_expr(index)?
                    .ok_or_else(|| self.unsupported("diverging index expression"))?;
                let idx_local = match idx_op {
                    Operand::Copy(ip) | Operand::Move(ip) if ip.projection.is_empty() => ip.local,
                    other => {
                        let tmp = self.new_temp(index.ty.clone(), index.span);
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
                p.projection.push(PlaceElem::Index(idx_local));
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

    fn lower_expr(&mut self, expr: &HirExpr) -> Result<Option<Operand>, MirLowerError> {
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
                Ok(Some(self.operand_for_place(mp)))
            }
            HirExprKind::MoveLocal(id) => {
                let mid = self.mir_local(*id);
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
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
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
                let tmp = self.new_temp(expr.ty.clone(), expr.span);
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
                let tmp = self.new_temp(to.clone(), expr.span);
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
            HirExprKind::Return { value, partial_drops } => {
                if !partial_drops.is_empty() {
                    return Err(self.unsupported("partial drops on return (MIR Chunk 3)"));
                }
                if let Some(v) = value {
                    if let Some(op) = self.lower_expr(v)? {
                        let ret_ty = self.locals[RETURN_PLACE.0 as usize].ty.clone();
                        let ret_place = Place::from_local(RETURN_PLACE, ret_ty);
                        self.push_stmt(StatementKind::Assign(ret_place, Rvalue::Use(op)), expr.span);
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
                    self.terminate(TerminatorKind::Return, expr.span);
                }
                Ok(None)
            }
            HirExprKind::Break { partial_drops } => {
                if !partial_drops.is_empty() {
                    return Err(self.unsupported("partial drops on break (MIR Chunk 3)"));
                }
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| self.unsupported("break outside loop"))?
                    .break_bb;
                self.terminate(TerminatorKind::Goto { target }, expr.span);
                Ok(None)
            }
            HirExprKind::Continue { partial_drops } => {
                if !partial_drops.is_empty() {
                    return Err(self.unsupported("partial drops on continue (MIR Chunk 3)"));
                }
                let target = self
                    .loop_stack
                    .last()
                    .ok_or_else(|| self.unsupported("continue outside loop"))?
                    .continue_bb;
                self.terminate(TerminatorKind::Goto { target }, expr.span);
                Ok(None)
            }
            HirExprKind::Call { callee, args } => {
                if matches!(callee, HirCallee::Builtin(Builtin::Abort)) {
                    self.terminate(TerminatorKind::Abort, expr.span);
                    return Ok(None);
                }
                let mut mir_args = Vec::with_capacity(args.len());
                for a in args {
                    match a {
                        HirArg::Value(e) => {
                            let Some(op) = self.lower_expr(e)? else {
                                return Ok(None);
                            };
                            mir_args.push(MirArg::Operand(op));
                        }
                        HirArg::Inout(p) => {
                            mir_args.push(MirArg::Inout(self.lower_place(p)?));
                        }
                    }
                }
                let mir_callee = match callee {
                    HirCallee::Fn(id) => {
                        let callee_fn = &self.hir.functions[*id];
                        if callee_fn.ret_ty.is_aggregate()
                            || callee_fn.params.iter().any(|p| p.ty.is_aggregate())
                        {
                            return Err(self.unsupported("aggregate fn call (scheduled for MIR Chunk 3)"));
                        }
                        MirCallee::Fn(*id)
                    }
                    HirCallee::ExternFn(id) => MirCallee::ExternFn(*id),
                    HirCallee::Builtin(b) => {
                        if !matches!(b, Builtin::Sqrt | Builtin::Assert | Builtin::ColdPath | Builtin::Abort) {
                            return Err(self.unsupported(format!("builtin `{b:?}` (scheduled for later MIR chunks)")));
                        }
                        MirCallee::Builtin(b.clone())
                    }
                };
                let next_bb = self.new_block(false);
                let (dest, ret_op) = if expr.ty == Ty::Unit {
                    (None, Some(Operand::Const(MirConst::Unit)))
                } else {
                    let tmp = self.new_temp(expr.ty.clone(), expr.span);
                    let dst = Place::from_local(tmp, expr.ty.clone());
                    let op = self.operand_for_place(dst.clone());
                    (Some(dst), Some(op))
                };
                self.terminate(
                    TerminatorKind::Call {
                        callee: mir_callee,
                        args: mir_args,
                        destination: dest,
                        target: Some(next_bb),
                    },
                    expr.span,
                );
                self.cur_bb = next_bb;
                Ok(ret_op)
            }
            other => Err(self.unsupported(format!(
                "{} (scheduled for later MIR chunks)",
                hir_expr_tag(other)
            ))),
        }
    }

    fn lower_short_circuit(
        &mut self,
        op: BinOp,
        lhs: &HirExpr,
        rhs: &HirExpr,
        span: Span,
    ) -> Result<Option<Operand>, MirLowerError> {
        let Some(l) = self.lower_expr(lhs)? else {
            return Ok(None);
        };
        let res_tmp = self.new_temp(Ty::Bool, span);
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
            StatementKind::Assign(res_place.clone(), Rvalue::Use(Operand::Const(MirConst::Bool(short_val)))),
            span,
        );
        self.terminate(TerminatorKind::Goto { target: merge_bb }, span);

        self.cur_bb = eval_rhs_bb;
        if let Some(r) = self.lower_expr(rhs)? {
            if !self.is_terminated() {
                self.push_stmt(StatementKind::Assign(res_place.clone(), Rvalue::Use(r)), rhs.span);
                self.terminate(TerminatorKind::Goto { target: merge_bb }, rhs.span);
            }
        }

        self.cur_bb = merge_bb;
        Ok(Some(Operand::Copy(res_place)))
    }

    fn lower_if(
        &mut self,
        cond: &HirExpr,
        then_block: &HirBlock,
        else_branch: Option<&HirExpr>,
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

        self.terminate(
            TerminatorKind::SwitchInt {
                discr: c,
                targets: vec![(1, then_bb)],
                otherwise: else_bb,
                cold_targets,
            },
            span,
        );

        let res_place = if *res_ty != Ty::Unit {
            let tmp = self.new_temp(res_ty.clone(), span);
            Some(Place::from_local(tmp, res_ty.clone()))
        } else {
            None
        };

        let mut merge_reachable = false;

        self.cur_bb = then_bb;
        let tv = self.lower_block(then_block)?;
        if !self.is_terminated() {
            if let (Some(dst), Some(v)) = (&res_place, tv) {
                self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(v)), span);
            }
            self.terminate(TerminatorKind::Goto { target: merge_bb }, span);
            merge_reachable = true;
        }

        self.cur_bb = else_bb;
        if let Some(eb) = else_branch {
            let ev = self.lower_expr(eb)?;
            if !self.is_terminated() {
                if let (Some(dst), Some(v)) = (&res_place, ev) {
                    self.push_stmt(StatementKind::Assign(dst.clone(), Rvalue::Use(v)), eb.span);
                }
                self.terminate(TerminatorKind::Goto { target: merge_bb }, eb.span);
                merge_reachable = true;
            }
        } else {
            self.terminate(TerminatorKind::Goto { target: merge_bb }, span);
            merge_reachable = true;
        }

        self.cur_bb = merge_bb;
        if !merge_reachable {
            self.terminate(TerminatorKind::Unreachable, span);
            return Ok(None);
        }
        Ok(match res_place {
            Some(p) => Some(self.operand_for_place(p)),
            None => Some(Operand::Const(MirConst::Unit)),
        })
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

fn hir_expr_tag(kind: &HirExprKind) -> &'static str {
    match kind {
        HirExprKind::StructLit { .. } => "StructLit",
        HirExprKind::EnumLit { .. } => "EnumLit",
        HirExprKind::ArrayLit(_) => "ArrayLit",
        HirExprKind::ArrayFilled { .. } => "ArrayFilled",
        HirExprKind::TupleLit(_) => "TupleLit",
        HirExprKind::TupleIndex { .. } => "TupleIndex",
        HirExprKind::Match { .. } => "Match",
        HirExprKind::Try { .. } => "Try",
        HirExprKind::TryCast { .. } => "TryCast",
        HirExprKind::Slice { .. } => "Slice",
        HirExprKind::ClosureLit { .. } => "ClosureLit",
        HirExprKind::BoxClosure { .. } => "BoxClosure",
        HirExprKind::CallBoxedFn { .. } => "CallBoxedFn",
        HirExprKind::AddrOfLocal(_) => "AddrOfLocal",
        HirExprKind::ParFor { .. } => "ParFor",
        HirExprKind::VectorFor { .. } => "VectorFor",
        HirExprKind::SimdOp { .. } => "SimdOp",
        HirExprKind::SimdLoad { .. } => "SimdLoad",
        HirExprKind::SimdStore { .. } => "SimdStore",
        HirExprKind::ThreadSpawn { .. } => "ThreadSpawn",
        HirExprKind::ScopeSpawn { .. } => "ScopeSpawn",
        HirExprKind::TaskGroupSpawn { .. } => "TaskGroupSpawn",
        HirExprKind::GuardWithMut { .. } => "GuardWithMut",
        HirExprKind::RcAccess { .. } => "RcAccess",
        HirExprKind::AddrAccess { .. } => "AddrAccess",
        _ => "other HirExprKind",
    }
}
