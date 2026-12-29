//! What a program says when it stops: one line on stderr with the place, the reason and the numbers.
//!
//! All of it is in cold blocks. `__ks_stop` has the attributes of `__ks_flush_before_trap`: it touches
//! no memory of the program, so that the loops around a check are optimized as if it was not there.
//!
//! A function of std that may stop gets the place of its caller as its last parameter, so that
//! the line names the code of the user. LLVM drops it where the function is inlined.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::values::{BasicMetadataValueEnum, FunctionValue, GlobalValue, IntValue, PointerValue};
use inkwell::AddressSpace;

use ks_mir::passes::cfg::Cfg;
use ks_mir::{Builtin, MirBody, MirCallee, MirFn, MirModule, Operand, PlaceElem, MirConst, Rvalue, StatementKind, TerminatorKind, Ty};
use ks_syntax::BinOp;

use crate::CodegenError;

use super::debug::LineTable;
use super::{b_err, Lowerer};

/// The most bytes of a reason, and of the whole line.
const REASON_SIZE: u32 = 512;
const LINE_SIZE: u32 = 1024;

/// How an `assert` starts in the source.
const ASSERT: &str = "assert(";

struct SourceFile {
    path: String,
    text: String,
    lines: LineTable,
}

pub(in crate::lower) struct Stops<'a, 'ctx> {
    report: FunctionValue<'ctx>,
    trap: FunctionValue<'ctx>,
    facts: &'a StopFacts,
    /// The strings that are in the module already.
    texts: RefCell<HashMap<String, PointerValue<'ctx>>>,
}

/// What is known about the whole program. All its modules use the same.
pub(crate) struct StopFacts {
    files: Vec<SourceFile>,
    /// For each function, if its last parameter is the place of its caller.
    pub(in crate::lower) has_caller: Vec<bool>,
    /// For each function, and each of its blocks, if it is in a hot loop.
    hot: Vec<Vec<bool>>,
}

impl StopFacts {
    /// With `check_all`, integer overflow stops the program in std too.
    pub(crate) fn new(mir: &MirModule, source_files: &[(String, String)], check_all: bool) -> Self {
        let file = |(path, text): &(String, String)| SourceFile { path: path.clone(), text: text.clone(), lines: LineTable::new(text) };
        StopFacts {
            files: source_files.iter().map(file).collect(),
            has_caller: functions_with_caller(mir, check_all),
            hot: hot_blocks(mir),
        }
    }

    /// Adds to a key what the callers of a function know about it.
    pub(crate) fn call_key(&self, f: usize, to: &mut impl Hasher) {
        self.has_caller[f].hash(to);
    }

    /// Adds what is known about the body of a function to a key.
    pub(crate) fn key(&self, f: usize, to: &mut impl Hasher) {
        self.hot[f].hash(to);
    }

    /// Adds all that a program may say about a place in the source file with this number. That is in
    /// `stop_place`, `assert_reason` and the debug info, and nothing for std.
    pub(crate) fn place_key(&self, file: Option<usize>, span: ks_syntax::Span, to: &mut impl Hasher) {
        let Some(file) = file.and_then(|i| self.files.get(i)) else { return };
        file.lines.line_col(span.start).hash(to);
        let text = file.text.get(span.start..span.end).unwrap_or("");
        text.starts_with(ASSERT).then_some(text).hash(to);
    }
}

/// `__ks_stop` and what comes after it, for the functions of the runtime.
#[derive(Clone, Copy)]
pub(in crate::lower) struct StopFn<'ctx> {
    report: FunctionValue<'ctx>,
    trap: FunctionValue<'ctx>,
}

impl<'ctx> StopFn<'ctx> {
    /// Ends the block, and the program. `reason` is a format for `value`.
    pub(in crate::lower) fn emit(
        self,
        builder: &Builder<'ctx>,
        reason: &str,
        at: PointerValue<'ctx>,
        value: IntValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let reason = builder.build_global_string_ptr(reason, "stop.why").map_err(b_err)?.as_pointer_value();
        builder.build_call(self.report, &[reason.into(), at.into(), value.into(), value.into(), value.into()], "").map_err(b_err)?;
        builder.build_call(self.trap, &[], "").map_err(b_err)?;
        builder.build_unreachable().map_err(b_err)?;
        Ok(())
    }
}

/// The C functions that `__ks_stop` calls.
pub(in crate::lower) struct StopCalls<'ctx> {
    pub(in crate::lower) flush: FunctionValue<'ctx>,
    pub(in crate::lower) trap: FunctionValue<'ctx>,
    pub(in crate::lower) printf: FunctionValue<'ctx>,
    pub(in crate::lower) snprintf: FunctionValue<'ctx>,
    pub(in crate::lower) strlen: FunctionValue<'ctx>,
    pub(in crate::lower) write: FunctionValue<'ctx>,
}

/// Makes `__ks_stop(reason, at, a, b, c)`. `test` has the name of the running test.
pub(in crate::lower) fn emit_stop_fn<'ctx>(
    ctx: &'ctx Context,
    module: &Module<'ctx>,
    builder: &Builder<'ctx>,
    calls: &StopCalls<'ctx>,
    test: Option<GlobalValue<'ctx>>,
) -> Result<StopFn<'ctx>, CodegenError> {
    let (ptr_t, i64_t, i8_t) = (ctx.ptr_type(AddressSpace::default()), ctx.i64_type(), ctx.i8_type());
    let ty = ctx.void_type().fn_type(&[ptr_t.into(), ptr_t.into(), i64_t.into(), i64_t.into(), i64_t.into()], false);
    let report = module.add_function("__ks_stop", ty, Some(Linkage::Private));
    let attribute = |name: &str, value| {
        let id = Attribute::get_named_enum_kind_id(name);
        report.add_attribute(AttributeLoc::Function, ctx.create_enum_attribute(id, value));
    };
    ["cold", "noinline", "nounwind"].into_iter().for_each(|name| attribute(name, 0));
    if test.is_none() {
        // `memory(inaccessiblemem: readwrite)`, see `__ks_flush_before_trap`. A test build reads
        // the name of the test.
        attribute("memory", 12);
    }
    let arg = |i| report.get_nth_param(i).expect("five parameters");
    let text = |s: &str| Ok::<_, CodegenError>(builder.build_global_string_ptr(s, "stop.text").map_err(b_err)?.as_pointer_value());
    builder.position_at_end(ctx.append_basic_block(report, "entry"));
    let reason = builder.build_alloca(i8_t.array_type(REASON_SIZE), "reason").map_err(b_err)?;
    let line = builder.build_alloca(i8_t.array_type(LINE_SIZE), "line").map_err(b_err)?;
    let size = |n: u32| i64_t.const_int(n.into(), false);
    builder
        .build_call(calls.snprintf, &[reason.into(), size(REASON_SIZE).into(), arg(0).into(), arg(2).into(), arg(3).into(), arg(4).into()], "")
        .map_err(b_err)?;
    if let Some(test) = test {
        let [print, done] = ["print", "done"].map(|name| ctx.append_basic_block(report, name));
        let name = builder.build_load(ptr_t, test.as_pointer_value(), "name").map_err(b_err)?.into_pointer_value();
        // `@reference` checks run outside of a test.
        let no_test = builder.build_is_null(name, "no.test").map_err(b_err)?;
        builder.build_conditional_branch(no_test, done, print).map_err(b_err)?;
        builder.position_at_end(print);
        let format = text("test %s ... FAILED at %s: %s\n")?;
        builder.build_call(calls.printf, &[format.into(), name.into(), arg(1).into(), reason.into()], "").map_err(b_err)?;
        builder.build_unconditional_branch(done).map_err(b_err)?;
        builder.position_at_end(done);
    }
    builder.build_call(calls.flush, &[], "").map_err(b_err)?;
    let format = text("%s: stopped: %s\n")?;
    builder
        .build_call(calls.snprintf, &[line.into(), size(LINE_SIZE).into(), format.into(), arg(1).into(), reason.into()], "")
        .map_err(b_err)?;
    let len = builder.build_call(calls.strlen, &[line.into()], "len").map_err(b_err)?;
    let len = len.try_as_basic_value().basic().expect("a length").into_int_value();
    let count = calls.write.get_type().get_param_types()[2].into_int_type();
    let len = builder.build_int_truncate_or_bit_cast(len, count, "count").map_err(b_err)?;
    let stderr = ctx.i32_type().const_int(2, false);
    builder.build_call(calls.write, &[stderr.into(), line.into(), len.into()], "").map_err(b_err)?;
    builder.build_return(None).map_err(b_err)?;
    Ok(StopFn { report, trap: calls.trap })
}

impl<'a, 'ctx> Stops<'a, 'ctx> {
    pub(in crate::lower) fn new(stop: StopFn<'ctx>, facts: &'a StopFacts) -> Self {
        Stops { report: stop.report, trap: stop.trap, facts, texts: RefCell::default() }
    }
}

/// The blocks in the innermost loops, and those of the functions without loops that run in one: they
/// are called there, or through a pointer.
fn hot_blocks(mir: &MirModule) -> Vec<Vec<bool>> {
    let calls = |f: &MirFn, b: usize| match f.body.blocks[b].terminator.as_ref().map(|t| &t.kind) {
        Some(TerminatorKind::Call { callee: MirCallee::Fn(id), .. }) => Some(*id),
        _ => None,
    };
    let loops: Vec<_> = mir.functions.iter().map(|f| if f.body.blocks.is_empty() { Vec::new() } else { Cfg::new(&f.body).loops() }).collect();
    let callees: Vec<Vec<usize>> =
        mir.functions.iter().map(|f| (0..f.body.blocks.len()).filter_map(|b| calls(f, b)).collect()).collect();
    let mut has_loop: Vec<bool> = loops.iter().map(|l| !l.is_empty()).collect();
    loop {
        let more: Vec<usize> = (0..callees.len()).filter(|&f| !has_loop[f] && callees[f].iter().any(|&c| has_loop[c])).collect();
        if more.is_empty() {
            break;
        }
        more.into_iter().for_each(|f| has_loop[f] = true);
    }

    let mut hot: Vec<Vec<bool>> = mir.functions.iter().map(|f| vec![false; f.body.blocks.len()]).collect();
    let mut called = vec![false; hot.len()];
    callees.iter().flatten().for_each(|&c| called[c] = true);
    let mut todo: Vec<usize> =
        (0..hot.len()).filter(|&f| !called[f] && !mir.functions[f].is_test && mir.functions[f].name != "main").collect();
    for (id, f) in mir.functions.iter().enumerate() {
        for (header, blocks) in &loops[id] {
            let has_inner = loops[id].iter().any(|(h, _)| h != header && blocks.contains(h));
            if has_inner || blocks.iter().any(|&b| calls(f, b).is_some_and(|c| has_loop[c])) {
                continue;
            }
            for &b in blocks {
                hot[id][b] = true;
                todo.extend(calls(f, b));
            }
        }
    }
    let mut seen = vec![false; hot.len()];
    while let Some(f) = todo.pop() {
        if !has_loop[f] && !std::mem::replace(&mut seen[f], true) {
            hot[f].fill(true);
            todo.extend(&callees[f]);
        }
    }
    hot
}

/// The functions of std that may stop, or call one that may. Not those that are called through a
/// pointer, or by code that does not know of this. With `all`, any of them may stop.
fn functions_with_caller(mir: &MirModule, all: bool) -> Vec<bool> {
    let mut can_have: Vec<bool> =
        mir.functions.iter().map(|f| f.mod_idx.is_none() && !f.is_test && f.export_name.is_none() && !f.is_c_abi).collect();
    let closures = mir.closures.iter().map(|c| c.call_fn_id);
    let checks = mir.reference_checks.iter().flat_map(|c| [c.fast_fn_id, c.ref_fn_id]);
    let drops = mir.struct_drops.iter().chain(&mir.enum_drops).flatten().copied();
    let versions = mir.multiversion_fns.iter().map(|m| m.fn_id);
    for id in closures.chain(checks).chain(drops).chain(versions) {
        can_have[id] = false;
    }
    let mut callees: Vec<Vec<usize>> = Vec::with_capacity(mir.functions.len());
    let mut stops = Vec::with_capacity(mir.functions.len());
    for f in &mir.functions {
        let mut called = Vec::new();
        let may_stop = scan(&f.body, &mut called, &mut can_have);
        callees.push(called);
        stops.push(all || may_stop);
    }
    // Calls of a function that cannot have it end the chain.
    let mut changed = true;
    while changed {
        changed = false;
        for id in 0..stops.len() {
            if !stops[id] && callees[id].iter().any(|c| stops[*c] && can_have[*c]) {
                stops[id] = true;
                changed = true;
            }
        }
    }
    stops.into_iter().zip(can_have).map(|(stops, can)| stops && can).collect()
}

/// True if `body` itself may stop. Adds what it calls, and forbids what it makes a pointer of.
fn scan(body: &MirBody, called: &mut Vec<usize>, can_have: &mut [bool]) -> bool {
    let mut stops = false;
    let mut operand = |op: &Operand| {
        if let Operand::Const(MirConst::CFnPtr(id)) = op {
            can_have[*id] = false;
        }
    };
    for block in &body.blocks {
        for s in &block.statements {
            if let StatementKind::Assign(_, rv) = &s.kind {
                rv.each_operand(&mut operand);
            }
            s.kind.each_place(&mut |p| stops |= p.projection.iter().any(|e| matches!(e, PlaceElem::Index(_))));
            stops |= match &s.kind {
                StatementKind::Assign(_, rv) => match rv {
                    Rvalue::BinaryOp { op: BinOp::Div | BinOp::Rem, rhs, nonzero: None, .. } => !rhs.ty().is_float(),
                    Rvalue::Slice { base, unchecked, .. } => unchecked.is_none() || is_str(base),
                    Rvalue::SimdLoad { unchecked: None, .. } | Rvalue::BoxClosure { .. } => true,
                    _ => false,
                },
                StatementKind::SimdStore { unchecked: None, .. } => true,
                _ => false,
            };
        }
        let Some(term) = &block.terminator else { continue };
        term.kind.each_place(&mut |p| stops |= p.projection.iter().any(|e| matches!(e, PlaceElem::Index(_))));
        match &term.kind {
            TerminatorKind::Abort(_) => stops = true,
            TerminatorKind::Call { callee, args, .. } => {
                for a in args {
                    if let ks_mir::MirArg::Operand(op) = a {
                        operand(op);
                    }
                }
                match callee {
                    MirCallee::Fn(id) => called.push(*id),
                    MirCallee::Builtin(b) => {
                        stops |= matches!(
                            b,
                            Builtin::Assert
                                | Builtin::CompileError
                                | Builtin::OutOfMemory
                                | Builtin::MemAlloc(_)
                                | Builtin::MemRealloc(_)
                                | Builtin::MemAllocRaw
                                | Builtin::PtrAlloc(_)
                                | Builtin::PtrAllocZeroed(_)
                                | Builtin::PtrRealloc(_)
                        );
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    stops
}

fn is_str(base: &ks_mir::MirSliceBase) -> bool {
    match base {
        ks_mir::MirSliceBase::Place(p) => p.ty == Ty::Str,
        ks_mir::MirSliceBase::Operand(op) => *op.ty() == Ty::Str,
    }
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    fn stop_text(&self, text: String) -> Result<PointerValue<'ctx>, CodegenError> {
        if let Some(p) = self.stops.texts.borrow().get(&text) {
            return Ok(*p);
        }
        let p = self.builder.build_global_string_ptr(&text, "stop.text").map_err(b_err)?.as_pointer_value();
        self.stops.texts.borrow_mut().insert(text, p);
        Ok(p)
    }

    /// The place in the program that code is made for: in std, that of the caller if it is known.
    pub(super) fn stop_place(&self) -> Result<PointerValue<'ctx>, CodegenError> {
        let Some(f) = self.code_fn else { return self.stop_text("the runtime".into()) };
        if self.stops.facts.has_caller[f.fn_id] && self.fns.get(f.fn_id) == self.current_fn() {
            return Ok(self.current_fn().get_last_param().expect("the place of the caller").into_pointer_value());
        }
        let place = match f.mod_idx.and_then(|i| self.stops.facts.files.get(i)) {
            Some(file) => {
                let (line, col) = file.lines.line_col(self.code_at.get().start);
                format!("{}:{line}:{col}", file.path)
            }
            None if f.mod_idx.is_some() => format!("`{}`", f.name),
            None => format!("the standard library, in `{}`", f.name),
        };
        self.stop_text(place)
    }

    /// Adds what a call of this function needs besides the arguments in the program.
    pub(super) fn push_caller(&self, id: usize, args: &mut Vec<BasicMetadataValueEnum<'ctx>>) -> Result<(), CodegenError> {
        if self.stops.facts.has_caller[id] {
            args.push(self.stop_place()?.into());
        }
        Ok(())
    }

    /// Ends the block, and the program, in a cold block. `reason` is a format for the numbers, of
    /// which there are at most three, each with at most 64 bits.
    pub(super) fn emit_stop(&self, reason: &str, numbers: &[IntValue<'ctx>]) -> Result<(), CodegenError> {
        self.emit_stop_and_go_on(reason, numbers)?;
        self.builder.build_unreachable().map_err(b_err)?;
        Ok(())
    }

    /// True if the code is for a hot loop. No index or length must be used after a check there, not
    /// even in a cold block: LLVM then keeps the check in the loop, and unrolls less.
    pub(super) fn in_hot_loop(&self) -> bool {
        let block = self.code_block.get();
        self.code_fn.is_some_and(|f| self.stops.facts.hot[f.fn_id].get(block).copied().unwrap_or(true))
    }

    /// Stops because `idx` is not less than `len`.
    pub(super) fn emit_index_stop(&self, idx: IntValue<'ctx>, len: IntValue<'ctx>) -> Result<(), CodegenError> {
        if self.in_hot_loop() {
            return self.emit_stop("an index is out of bounds", &[]);
        }
        self.emit_stop("index %llu is out of bounds: the length is %llu", &[idx, len])
    }

    /// `emit_stop` without the end of the block.
    pub(super) fn emit_stop_and_go_on(&self, reason: &str, numbers: &[IntValue<'ctx>]) -> Result<(), CodegenError> {
        if let (Some(proofs), Some(f)) = (&self.proof_check, self.code_fn) {
            proofs.report(self.builder, f, self.code_at.get())?;
        }
        let zero = self.ctx.i64_type().const_zero();
        let [a, b, c] = [0, 1, 2].map(|i| numbers.get(i).copied().unwrap_or(zero));
        let args = [self.stop_text(reason.into())?.into(), self.stop_place()?.into(), a.into(), b.into(), c.into()];
        self.builder.build_call(self.stops.report, &args, "").map_err(b_err)?;
        self.builder.build_call(self.stops.trap, &[], "").map_err(b_err)?;
        Ok(())
    }

    /// Why an `assert` at this place fails, with what is in it.
    pub(super) fn assert_reason(&self) -> String {
        const MOST: usize = 120;
        let Some(file) = self.code_fn.and_then(|f| f.mod_idx).and_then(|i| self.stops.facts.files.get(i)) else {
            return "assert failed".into();
        };
        let span = self.code_at.get();
        let text = file.text.get(span.start..span.end).unwrap_or("");
        let Some(condition) = text.strip_prefix(ASSERT).and_then(|t| t.strip_suffix(')')) else {
            // The compiler made it, for the loop there.
            return "what this loop needs does not hold".into();
        };
        let mut condition = condition.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some((end, _)) = condition.char_indices().nth(MOST) {
            condition.truncate(end);
            condition.push_str("...");
        }
        format!("assert failed: {}", as_format(&condition))
    }

    /// Goes on in a new block if `ok`, and stops if not.
    pub(super) fn emit_check(&self, ok: IntValue<'ctx>, name: &str, reason: &str, numbers: &[IntValue<'ctx>]) -> Result<(), CodegenError> {
        let fn_val = self.current_fn();
        let ok_bb = self.ctx.append_basic_block(fn_val, &format!("{name}.ok"));
        let stop_bb = self.ctx.append_basic_block(fn_val, &format!("{name}.stop"));
        let br = self.builder.build_conditional_branch(ok, ok_bb, stop_bb).map_err(b_err)?;
        self.attach_branch_weights(br, &[2000, 1]);
        self.builder.position_at_end(stop_bb);
        self.emit_stop(reason, numbers)?;
        self.builder.position_at_end(ok_bb);
        Ok(())
    }

    /// `l op r`, or a stop if the result does not fit in the type.
    pub(super) fn emit_checked_op(&self, op: BinOp, l: IntValue<'ctx>, r: IntValue<'ctx>, signed: bool) -> Result<IntValue<'ctx>, CodegenError> {
        let (name, sign) = match op {
            BinOp::Add => ("add", '+'),
            BinOp::Sub => ("sub", '-'),
            BinOp::Mul => ("mul", '*'),
            _ => return Err(CodegenError(format!("no check for `{op:?}`"))),
        };
        let ty = l.get_type();
        let bits = ty.get_bit_width();
        let name = format!("llvm.{}{name}.with.overflow.i{bits}", if signed { 's' } else { 'u' });
        let f = self.module.get_function(&name).unwrap_or_else(|| {
            let ret = self.ctx.struct_type(&[ty.into(), self.ctx.bool_type().into()], false);
            self.module.add_function(&name, ret.fn_type(&[ty.into(), ty.into()], false), None)
        });
        let both = self.builder.build_call(f, &[l.into(), r.into()], "ovf").map_err(b_err)?;
        let both = both.try_as_basic_value().basic().expect("a result").into_struct_value();
        let value = self.builder.build_extract_value(both, 0, "ovf.v").map_err(b_err)?.into_int_value();
        let wraps = self.builder.build_extract_value(both, 1, "ovf.o").map_err(b_err)?.into_int_value();
        let fits = self.builder.build_not(wraps, "ovf.fits").map_err(b_err)?;
        if bits > 64 {
            self.emit_check(fits, "ovf", &format!("integer overflow in `{sign}`"), &[])?;
            return Ok(value);
        }
        let i64_t = self.ctx.i64_type();
        let wide = |v| if signed { self.builder.build_int_s_extend_or_bit_cast(v, i64_t, "ovf.n") } else { self.builder.build_int_z_extend_or_bit_cast(v, i64_t, "ovf.n") };
        let numbers = [wide(l).map_err(b_err)?, wide(r).map_err(b_err)?];
        let number = if signed { "%lld" } else { "%llu" };
        self.emit_check(fits, "ovf", &format!("integer overflow in {number} {sign} {number}"), &numbers)?;
        Ok(value)
    }

    /// True if overflow is checked in the function that code is made for.
    pub(super) fn checks_overflow(&self) -> bool {
        if self.code_wraps.get() {
            return false;
        }
        let is_user: fn(&MirFn) -> bool = |f| f.mod_idx.is_some();
        match self.overflow {
            crate::OverflowMode::Wrap => false,
            crate::OverflowMode::Stop => self.code_fn.is_some_and(is_user),
            crate::OverflowMode::StopInStd => self.code_fn.is_some_and(|f| !f.name.contains("wrapping_")),
        }
    }
}

/// `text` as a format that prints it.
pub(super) fn as_format(text: &str) -> String {
    text.replace('%', "%%")
}
