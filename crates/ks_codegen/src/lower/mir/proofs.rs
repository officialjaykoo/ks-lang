//! A test mode for the prover: programs check what it proved.
//!
//! With `KSC_CHECK_PROOFS=<file>` in the environment of the compiler, a program keeps every bounds
//! check that a proof made unnecessary. It also checks each fact that the prover relied on or knew
//! at the start of a block, so that a wrong one shows up even if no index is out of bounds because
//! of it. At the start of a function it checks which parameters and list buffers stay apart.
//! What turns out to be false is added to the file, and then the program traps.

use std::cell::RefCell;
use std::ffi::OsStr;

use inkwell::attributes::{Attribute, AttributeLoc};
use inkwell::builder::Builder;
use inkwell::context::Context;
use inkwell::module::{Linkage, Module};
use inkwell::types::BasicType;
use inkwell::values::{BasicValueEnum, FunctionValue, IntValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{Container, Fact, LangItem, ListPart, ListRoot, LocalId, MirBody, MirFn, Part, Place, PlaceElem, Proof, Rvalue, Term, Ty, Why};
use ks_syntax::{ParamConv, Span};

use crate::CodegenError;

use super::super::debug::LineTable;
use super::{b_err, Lowerer};

const FILE: &str = "KSC_CHECK_PROOFS";
/// Facts are about numbers that do not wrap. A product of two `usize` with a factor fits in this.
const WIDTH: std::num::NonZeroU32 = std::num::NonZeroU32::new(256).unwrap();

pub(in crate::lower) struct ProofCheck<'ctx> {
    report: FunctionValue<'ctx>,
    files: Vec<(String, LineTable)>,
    /// What is false if the check that code is made for fails. `None` if it is one that every
    /// program has.
    claim: RefCell<Option<String>>,
}

impl<'ctx> ProofCheck<'ctx> {
    /// `None` in a normal run.
    pub(in crate::lower) fn new(
        ctx: &'ctx Context,
        module: &Module<'ctx>,
        builder: &Builder<'ctx>,
        source_files: &[(String, String)],
    ) -> Result<Option<Self>, CodegenError> {
        let Some(file) = std::env::var_os(FILE).filter(|f| !OsStr::is_empty(f)) else {
            return Ok(None);
        };
        let file = file.into_string().map_err(|_| CodegenError(format!("the path in {FILE} is not valid Unicode")))?;
        let ptr_t = ctx.ptr_type(AddressSpace::default());
        let i32_t = ctx.i32_type();
        let extern_fn = |name: &str, ty| module.get_function(name).unwrap_or_else(|| module.add_function(name, ty, None));
        let fopen = extern_fn("fopen", ptr_t.fn_type(&[ptr_t.into(), ptr_t.into()], false));
        let fputs = extern_fn("fputs", i32_t.fn_type(&[ptr_t.into(), ptr_t.into()], false));
        let fclose = extern_fn("fclose", i32_t.fn_type(&[ptr_t.into()], false));

        let ty = ctx.void_type().fn_type(&[ptr_t.into()], false);
        let report = module.add_function("__ks_false_proof", ty, Some(Linkage::Private));
        for name in ["cold", "noinline", "nounwind"] {
            let attr = ctx.create_enum_attribute(Attribute::get_named_enum_kind_id(name), 0);
            report.add_attribute(AttributeLoc::Function, attr);
        }
        let [entry, write, done] = ["entry", "write", "done"].map(|name| ctx.append_basic_block(report, name));
        builder.position_at_end(entry);
        let text = |s: &str| Ok(builder.build_global_string_ptr(s, "proof.text").map_err(b_err)?.as_pointer_value());
        let args = [text(&file)?.into(), text("a")?.into()];
        let out = result(builder.build_call(fopen, &args, "out").map_err(b_err)?.try_as_basic_value().basic())?.into_pointer_value();
        let failed = builder.build_is_null(out, "failed").map_err(b_err)?;
        builder.build_conditional_branch(failed, done, write).map_err(b_err)?;
        builder.position_at_end(write);
        let what = result(report.get_nth_param(0))?;
        builder.build_call(fputs, &[what.into(), out.into()], "").map_err(b_err)?;
        builder.build_call(fclose, &[out.into()], "").map_err(b_err)?;
        builder.build_unconditional_branch(done).map_err(b_err)?;
        builder.position_at_end(done);
        builder.build_return(None).map_err(b_err)?;

        let files = source_files.iter().map(|(path, src)| (path.clone(), LineTable::new(src))).collect();
        Ok(Some(Self { report, files, claim: RefCell::new(None) }))
    }

    /// Reports what is false, right before a trap in the code at `span` in `f`.
    pub(in crate::lower) fn report(&self, builder: &Builder<'ctx>, f: &MirFn, span: Span) -> Result<(), CodegenError> {
        let Some(claim) = &*self.claim.borrow() else { return Ok(()) };
        let at = match f.mod_idx.and_then(|i| self.files.get(i)) {
            Some((path, lines)) => {
                let (line, col) = lines.line_col(span.start);
                format!("{path}:{line}:{col}")
            }
            None => "std".into(),
        };
        let text = builder.build_global_string_ptr(&format!("{at}: `{}`: {claim}\n", f.name), "false").map_err(b_err)?;
        builder.build_call(self.report, &[text.as_pointer_value().into()], "").map_err(b_err)?;
        Ok(())
    }
}

fn result<'ctx>(v: Option<BasicValueEnum<'ctx>>) -> Result<BasicValueEnum<'ctx>, CodegenError> {
    v.ok_or_else(|| CodegenError("expected a value".into()))
}

/// Memory that a parameter names or points at.
struct Memory<'ctx> {
    name: String,
    param: Option<usize>,
    ptr: PointerValue<'ctx>,
    bytes: IntValue<'ctx>,
    /// LLVM is told that nothing else reaches it.
    alone: bool,
    /// The buffer of a list, so `alone` is about other lists.
    list: bool,
    written: bool,
}

fn part_of(place: &Place, field: usize, ty: &Ty) -> Place {
    let mut part = place.clone();
    part.projection.push(PlaceElem::Field(field));
    part.ty = ty.clone();
    part
}

/// Where the values of a function are.
#[derive(Clone, Copy)]
pub(super) struct Frame<'f, 'ctx> {
    pub(super) mir: &'f MirBody,
    pub(super) locals: &'f [PointerValue<'ctx>],
    pub(super) borrow_ptr_slots: &'f [bool],
    pub(super) fn_val: FunctionValue<'ctx>,
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    /// True if an access that is not checked because of `why` is checked anyway. What the program
    /// itself answers for stays as it is.
    pub(super) fn checks_proof(&self, why: Option<Why>) -> bool {
        self.proof_check.is_some() && matches!(why, Some(Why::Proof(_) | Why::SameIndex))
    }

    /// Makes a check with `emit`. If it fails, the program reports `claim`.
    pub(super) fn claiming<T>(
        &mut self,
        claim: Option<String>,
        emit: impl FnOnce(&mut Self) -> Result<T, CodegenError>,
    ) -> Result<T, CodegenError> {
        let set = |lowerer: &Self, claim| lowerer.proof_check.as_ref().map(|c| c.claim.replace(claim));
        set(self, claim);
        let out = emit(self);
        set(self, None);
        out
    }

    /// The claim that an access is in bounds, if something says so.
    pub(super) fn in_bounds(why: Option<Why>) -> Option<String> {
        match why? {
            Why::Proof(id) => Some(format!("proof {id}: out of bounds")),
            Why::SameIndex => Some("same index: out of bounds".into()),
            Why::Unsafe | Why::Positive => None,
        }
    }

    /// Checks the facts in the proofs of an access that is about to happen.
    pub(super) fn check_proofs(&mut self, why: Option<Why>, count: usize, at: Frame<'_, 'ctx>) -> Result<(), CodegenError> {
        match why {
            Some(Why::Proof(first)) if self.proof_check.is_some() => {
                at.mir.proofs[first..first + count].iter().try_for_each(|p| self.check_steps(p, at))
            }
            _ => Ok(()),
        }
    }

    fn check_steps(&mut self, proof: &Proof, at: Frame<'_, 'ctx>) -> Result<(), CodegenError> {
        proof.steps.iter().try_for_each(|s| self.check_fact(&s.fact, None, "step", at))
    }

    /// Checks what the call at the end of `block` was proven to have.
    pub(super) fn check_call(&mut self, block: usize, at: Frame<'_, 'ctx>) -> Result<(), CodegenError> {
        if self.proof_check.is_none() {
            return Ok(());
        }
        for proof in at.mir.calls.iter().filter(|(b, _)| b.0 as usize == block).flat_map(|(_, proofs)| proofs) {
            self.check_fact(&proof.goal, None, "call", at)?;
            self.check_steps(proof, at)?;
        }
        Ok(())
    }

    /// Checks what the prover knows at the start of `block`.
    pub(super) fn check_known(&mut self, block: usize, at: Frame<'_, 'ctx>) -> Result<(), CodegenError> {
        if self.proof_check.is_none() {
            return Ok(());
        }
        let Some(state) = at.mir.known.as_ref().and_then(|k| k[block].as_ref()) else { return Ok(()) };
        state.facts().try_for_each(|(fact, _)| self.check_fact(&fact, None, "known", at))?;
        state.conditional().try_for_each(|(flag, value, fact)| self.check_fact(&fact, Some((flag, value)), "known", at))
    }

    /// Checks `fact`, if `when` is not about a flag that has another value.
    fn check_fact(
        &mut self,
        fact: &Fact,
        when: Option<(LocalId, bool)>,
        what: &str,
        at: Frame<'_, 'ctx>,
    ) -> Result<(), CodegenError> {
        let wide = self.ctx.custom_width_int_type(WIDTH).map_err(|e| CodegenError(e.to_string()))?;
        let number = |n: i128| {
            let sign = (n >> 127) as u64;
            wide.const_int_arbitrary_precision(&[n as u64, (n >> 64) as u64, sign, sign])
        };
        let mut sum = wide.const_zero();
        for (term, factor) in &fact.terms {
            let value = self.term_value(term, at)?;
            let part = self.builder.build_int_mul(value, number((*factor).into()), "fact.part").map_err(b_err)?;
            sum = self.builder.build_int_add(sum, part, "fact.sum").map_err(b_err)?;
        }
        let mut holds = self.builder.build_int_compare(IntPredicate::SLE, sum, number(fact.max), "fact.ok").map_err(b_err)?;
        let mut only = String::new();
        if let Some((flag, value)) = when {
            let flag_value = self.local_value(flag, at)?;
            let is_other = if value { IntPredicate::EQ } else { IntPredicate::NE };
            let other = self.builder.build_int_compare(is_other, flag_value, flag_value.get_type().const_zero(), "fact.off").map_err(b_err)?;
            holds = self.builder.build_or(holds, other, "fact.ok").map_err(b_err)?;
            only = format!(" if _{} is {value}", flag.0);
        }
        let ok = self.ctx.append_basic_block(at.fn_val, "fact.ok");
        let wrong = self.ctx.append_basic_block(at.fn_val, "fact.false");
        self.builder.build_conditional_branch(holds, ok, wrong).map_err(b_err)?;
        self.builder.position_at_end(wrong);
        self.claiming(Some(format!("{what}: `{fact}`{only}")), |l| l.emit_stop("a proven fact is false", &[]))?;
        self.builder.position_at_end(ok);
        Ok(())
    }

    /// Checks what LLVM is told about the pointers that `f` gets: no memory that a `noalias` parameter
    /// or a list in `exclusive_lists` has for itself overlaps other memory that the parameters reach.
    /// Memory that nobody may write can have two names.
    pub(super) fn check_alias_facts(&mut self, f: &MirFn, has_sret: bool, at: Frame<'_, 'ctx>) -> Result<(), CodegenError> {
        if self.proof_check.is_none() || f.is_c_abi {
            return Ok(());
        }
        let mut parts = Vec::new();
        if has_sret {
            let ptr = result(at.fn_val.get_nth_param(0))?.into_pointer_value();
            let bytes = self.byte_size(&f.ret_ty, None)?;
            parts.push(Memory { name: "the result".into(), param: None, ptr, bytes, alone: f.export_name.is_none(), list: false, written: true });
        }
        for (i, (p, &local)) in f.params.iter().zip(&at.mir.params).enumerate() {
            let value = result(at.fn_val.get_nth_param(i as u32 + u32::from(has_sret)))?;
            let decl = &at.mir.locals[local.0 as usize];
            let name = decl.name.clone().unwrap_or_else(|| format!("parameter {i}"));
            let written = !p.readonly;
            let mut add = |what: String, ptr, bytes, alone, list, written| {
                parts.push(Memory { name: what, param: Some(i), ptr, bytes, alone, list, written });
            };
            if value.is_pointer_value() && (p.conv == ParamConv::Inout || p.ty.is_aggregate()) {
                add(format!("`{name}`"), value.into_pointer_value(), self.byte_size(&p.ty, None)?, p.noalias, false, written);
            }
            let place = Place::from_local(local, p.ty.clone());
            match &p.ty {
                Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => {
                    let elem = if let Ty::Slice(e) | Ty::SliceMut(e) = &p.ty { (**e).clone() } else { Ty::U8 };
                    let fat = self.builder.build_load(self.fat_ptr_type(), at.locals[local.0 as usize], "alias.view").map_err(b_err)?;
                    let part = |n, name| self.builder.build_extract_value(fat.into_struct_value(), n, name).map_err(b_err);
                    let (ptr, len) = (part(0, "alias.ptr")?.into_pointer_value(), part(1, "alias.len")?.into_int_value());
                    let bytes = self.byte_size(&elem, Some(len))?;
                    add(format!("the elements of `{name}`"), ptr, bytes, false, false, matches!(p.ty, Ty::SliceMut(_)));
                }
                Ty::Closure(id) => {
                    let env = self.mir.closures[*id].env_struct_id;
                    for (field, (what, ty)) in self.mir.structs[env].fields.iter().enumerate() {
                        let Ty::CapturePtr { ty: to, mutable } = ty else { continue };
                        let place = part_of(&place, field, ty);
                        let slot = self.mir_place_ptr(&place, at.mir, at.locals, at.borrow_ptr_slots, at.fn_val)?;
                        let ptr = self.builder.build_load(self.ctx.ptr_type(AddressSpace::default()), slot, "alias.ptr").map_err(b_err)?;
                        add(format!("`{what}` in `{name}`"), ptr.into_pointer_value(), self.byte_size(to, None)?, false, false, *mutable);
                    }
                }
                Ty::Struct(sid) => {
                    let def = &self.mir.structs[*sid];
                    let is_list = |t: &Ty| matches!(t, Ty::Struct(s) if self.mir.structs[*s].lang == Some(LangItem::List) && self.mir.structs[*s].soa_elem.is_none());
                    let lists: Vec<(Place, usize, ListPart)> = if let Some(elem) = def.soa_elem {
                        (0..self.mir.structs[elem].fields.len()).map(|n| (place.clone(), n, ListPart::SoaField(n))).collect()
                    } else if is_list(&p.ty) {
                        vec![(place, 0, ListPart::Whole)]
                    } else {
                        let fields = def.fields.iter().enumerate().filter(|(_, (_, t))| is_list(t));
                        fields.map(|(n, (_, t))| (part_of(&place, n, t), 0, ListPart::Field(n))).collect()
                    };
                    for (list, field, part) in lists {
                        let Ty::Struct(id) = &list.ty else { continue };
                        let ty = self.mir.structs[*id].fields[field].1.clone();
                        let Ty::Ptr(elem) = &ty else { continue };
                        let ptr = part_of(&list, field, &ty);
                        let slot = self.mir_place_ptr(&ptr, at.mir, at.locals, at.borrow_ptr_slots, at.fn_val)?;
                        let ptr = self.builder.build_load(self.ctx.ptr_type(AddressSpace::default()), slot, "alias.ptr").map_err(b_err)?;
                        let len = self.lower_mir_rvalue(&Rvalue::ContainerLen(list), &Ty::Usize, at.mir, at.locals, at.borrow_ptr_slots, at.fn_val)?;
                        let bytes = self.byte_size(elem, Some(len.into_int_value()))?;
                        let alone = at.mir.exclusive_lists.iter().any(|l| l.root == ListRoot { local, part });
                        add(format!("the elements of `{name}` ({part:?})"), ptr.into_pointer_value(), bytes, alone, true, written);
                    }
                }
                _ => {}
            }
        }
        for (i, a) in parts.iter().enumerate() {
            for b in &parts[..i] {
                // Alias scopes are about two lists that both have one.
                let told = if a.list && b.list { a.alone && b.alone } else { a.alone && !a.list || b.alone && !b.list };
                if !told || !(a.written || b.written) || a.param == b.param {
                    continue;
                }
                self.check_apart(a, b, at)?;
            }
        }
        Ok(())
    }

    fn check_apart(&mut self, a: &Memory<'ctx>, b: &Memory<'ctx>, at: Frame<'_, 'ctx>) -> Result<(), CodegenError> {
        let i64_t = self.ctx.i64_type();
        let is_before = |a: &Memory<'ctx>, b: &Memory<'ctx>| {
            let [start, other] = [a.ptr, b.ptr].map(|p| self.builder.build_ptr_to_int(p, i64_t, "alias.at").map_err(b_err));
            let end = self.builder.build_int_add(start?, a.bytes, "alias.end").map_err(b_err)?;
            let before = self.builder.build_int_compare(IntPredicate::ULE, end, other?, "alias.before").map_err(b_err)?;
            let empty = self.builder.build_int_compare(IntPredicate::EQ, a.bytes, i64_t.const_zero(), "alias.empty").map_err(b_err)?;
            self.builder.build_or(before, empty, "alias.ok").map_err(b_err)
        };
        let apart = self.builder.build_or(is_before(a, b)?, is_before(b, a)?, "alias.ok").map_err(b_err)?;
        let ok = self.ctx.append_basic_block(at.fn_val, "alias.ok");
        let wrong = self.ctx.append_basic_block(at.fn_val, "alias.false");
        self.builder.build_conditional_branch(apart, ok, wrong).map_err(b_err)?;
        self.builder.position_at_end(wrong);
        let claim = format!("alias: {} overlaps {}", a.name, b.name);
        self.claiming(Some(claim), |l| l.emit_stop("a proven fact is false", &[]))?;
        self.builder.position_at_end(ok);
        Ok(())
    }

    /// The size of `count` values of type `ty`, or of one.
    fn byte_size(&self, ty: &Ty, count: Option<IntValue<'ctx>>) -> Result<IntValue<'ctx>, CodegenError> {
        let size = self.lower_ty(ty).size_of().ok_or_else(|| CodegenError(format!("`{ty:?}` has no size")))?;
        count.map_or(Ok(size), |n| self.builder.build_int_mul(size, n, "alias.bytes").map_err(b_err))
    }

    fn local_value(&mut self, id: LocalId, at: Frame<'_, 'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let place = Place::from_local(id, at.mir.locals[id.0 as usize].ty.clone());
        self.place_value(&place, at)
    }

    fn place_value(&mut self, place: &Place, at: Frame<'_, 'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let ptr = self.mir_place_ptr(place, at.mir, at.locals, at.borrow_ptr_slots, at.fn_val)?;
        let ty = self.lower_ty(&place.ty);
        Ok(self.builder.build_load(ty, ptr, "fact.v").map_err(b_err)?.into_int_value())
    }

    fn term_value(&mut self, term: &Term, at: Frame<'_, 'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let wide = self.ctx.custom_width_int_type(WIDTH).map_err(|e| CodegenError(e.to_string()))?;
        let value = match term {
            Term::Product(a, b) => {
                let [a, b] = [a, b].map(|id| {
                    let is_signed = at.mir.locals[id.0 as usize].ty.is_signed_int();
                    self.term_value(&if is_signed { Term::Signed(*id) } else { Term::Local(*id) }, at)
                });
                return self.builder.build_int_mul(a?, b?, "fact.product").map_err(b_err);
            }
            Term::Signed(id) => {
                let v = self.local_value(*id, at)?;
                return self.builder.build_int_s_extend(v, wide, "fact.wide").map_err(b_err);
            }
            Term::Local(id) => self.local_value(*id, at)?,
            Term::IsZero(id) => {
                let v = self.local_value(*id, at)?;
                self.builder.build_int_compare(IntPredicate::EQ, v, v.get_type().const_zero(), "fact.zero").map_err(b_err)?
            }
            Term::Field(c) => {
                let place = self.container_place(c, at)?;
                self.place_value(&place, at)?
            }
            Term::Len(c) => {
                let place = self.container_place(c, at)?;
                if place.ty == Ty::Str {
                    let ptr = self.mir_place_ptr(&place, at.mir, at.locals, at.borrow_ptr_slots, at.fn_val)?;
                    let fat = self.builder.build_load(self.fat_ptr_type(), ptr, "fact.str").map_err(b_err)?;
                    self.builder.build_extract_value(fat.into_struct_value(), 1, "fact.len").map_err(b_err)?.into_int_value()
                } else {
                    let len = Rvalue::ContainerLen(place);
                    self.lower_mir_rvalue(&len, &Ty::Usize, at.mir, at.locals, at.borrow_ptr_slots, at.fn_val)?.into_int_value()
                }
            }
        };
        self.builder.build_int_z_extend(value, wide, "fact.wide").map_err(b_err)
    }

    /// The opposite of what the prover does to name a place.
    fn container_place(&self, c: &Container, at: Frame<'_, 'ctx>) -> Result<Place, CodegenError> {
        let mut place = Place::from_local(c.local, at.mir.locals[c.local.0 as usize].ty.clone());
        let captured = |place: &mut Place| {
            if let Ty::CapturePtr { ty, .. } = &place.ty {
                place.ty = (**ty).clone();
                place.projection.push(PlaceElem::DerefCapture);
            }
        };
        for f in &c.fields {
            place.ty = match (&place.ty, f) {
                (Ty::Struct(id), Part::Field(f)) => self.mir.structs[*id].fields[*f].1.clone(),
                (Ty::Closure(id), Part::Field(f)) => {
                    self.mir.structs[self.mir.closures[*id].env_struct_id].fields[*f].1.clone()
                }
                (Ty::Tuple(types), Part::Tuple(i)) => types[*i].clone(),
                (other, _) => return Err(CodegenError(format!("a fact about a part of `{other:?}`"))),
            };
            place.projection.push(f.elem());
            captured(&mut place);
        }
        Ok(place)
    }
}
