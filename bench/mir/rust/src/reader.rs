//! Makes a `MirBody` out of the text of `mir_text.ks`. It is thrown away once KS generates code itself. It guesses nothing: a type,
//! function or operation that it does not know is an error.

use std::collections::{HashMap, HashSet};

use ks_mir::*;
use ks_sema::{HirModule, LangItem, RcAccessKind, SimdOp};
use ks_syntax::{BinOp, ParamConv, Span, UnaryOp};

/// The names of a program.
pub struct Names {
    pub types: HashMap<String, Ty>,
    pub functions: HashMap<String, usize>,
    /// By the number of a function for a `par for`, the type of the captures.
    pub captures: HashMap<usize, usize>,
    /// The name of each type. Rust can have two types with one name, which are the same but for a closure that sema looked at twice.
    pub texts: HashMap<Ty, String>,
    /// The names that two closures of one function have, and of what is made with these.
    pub doubles: HashSet<String>,
}

impl Names {
    pub fn is_same(&self, hir: &HirModule, a: &Ty, b: &Ty) -> bool {
        fields_of(hir, a) == fields_of(hir, b) || self.texts.get(a).is_some_and(|text| self.texts.get(b) == Some(text))
    }
}

const NONE: u32 = u32::MAX;
const RELAXED: u32 = 1;
const CHECKED: u32 = 2;
const COLD_TRUE: u32 = 4;
const COLD_FALSE: u32 = 8;
const IS_SURE: u32 = 16;
const SAME_INDEX: u32 = 32;
const IS_POSITIVE: u32 = 32;
const WRAPS: u32 = 64;
const IS_PARAM: u32 = 1;
const IS_INOUT: u32 = 2;
const IS_MOVE: u32 = 4;
const IS_VAR: u32 = 8;
const IS_LENT: u32 = 16;

/// The name of the locals that only this reader makes.
pub const TAG: &str = "__tag";

#[derive(Clone)]
enum Callee {
    Fn(usize),
    Extern(usize),
}

struct Reader<'a> {
    hir: &'a HirModule,
    fn_id: usize,
    names: &'a Names,
    types: Vec<Ty>,
    functions: Vec<Callee>,
    locals: Vec<LocalDecl>,
    places: Vec<Place>,
    constants: Vec<MirConst>,
    extra: Vec<u32>,
    blocks: Vec<BasicBlockData>,
    /// The one that gets the next instruction: a drop ends one for Rust, but not for KS.
    now: usize,
    checked_indices: HashSet<LocalId>,
    checked_ranges: HashSet<Span>,
    call_checks: HashMap<LocalId, CallCheck>,
    wraps: HashSet<LocalId>,
}

type Res<T> = Result<T, String>;

fn number<T: std::str::FromStr>(text: &str) -> Res<T> {
    text.parse().map_err(|_| format!("`{text}` is no number"))
}

/// The text behind `name` in a line that starts with it.
fn fields<'t>(line: Option<&'t str>, name: &str) -> Res<Vec<&'t str>> {
    let mut all = line.unwrap_or("").split('\t');
    if all.next() != Some(name) {
        return Err(format!("no line `{name}`"));
    }
    Ok(all.collect())
}

fn at<T>(all: &[T], number: u32) -> Res<&T> {
    all.get(number as usize).ok_or_else(|| format!("no number {number} in a list of {}", all.len()))
}

/// `is_finished`: checks are gone because of proofs too, and not only where lowering makes the same access again.
pub fn read(hir: &HirModule, names: &Names, fn_id: usize, is_finished: bool, text: &str) -> Res<MirBody> {
    let f = &hir.functions[fn_id];
    let mut lines = text.lines();
    let types = fields(lines.next(), "types")?.iter().map(|t| match *t {
        _ if names.doubles.contains(*t) => Err("two closures with one name".into()),
        _ => names.types.get(*t).cloned().ok_or(format!("unknown type `{t}`")),
    }).collect::<Res<Vec<_>>>()?;
    let functions = fields(lines.next(), "functions")?.iter().map(|name| {
        if let Some(name) = name.strip_prefix("extern ") {
            return hir.extern_fns.iter().position(|e| e.name == name).map(Callee::Extern).ok_or(format!("unknown `extern` function `{name}`"));
        }
        if names.doubles.contains(*name) {
            return Err("two closures with one name".into());
        }
        names.functions.get(*name).map(|id| Callee::Fn(*id)).ok_or(format!("unknown function `{name}`"))
    }).collect::<Res<Vec<_>>>()?;
    let mut locals = Vec::new();
    let mut params = Vec::new();
    for (i, field) in fields(lines.next(), "locals")?.iter().enumerate() {
        let [ty, flags, name] = field.split(' ').collect::<Vec<_>>()[..] else { return Err(format!("the local `{field}`")) };
        let (mut ty, flags) = (at(&types, number(ty)?)?.clone(), number::<u32>(flags)?);
        let conv = if flags & IS_INOUT != 0 { ParamConv::Inout } else if flags & IS_MOVE != 0 { ParamConv::Sink } else { ParamConv::Let };
        let is_param = flags & IS_PARAM != 0;
        if is_param {
            params.push(LocalId(i as u32));
            let of = f.params.get(i - 1).ok_or("more parameters than in Rust")?;
            if names.is_same(hir, &ty, &of.ty) {
                ty = of.ty.clone();
            }
            if of.ty != ty || of.conv != conv {
                return Err(format!("parameter {i} is {conv:?} {ty:?}, and {:?} {:?} in Rust", of.conv, of.ty));
            }
        }
        // Here a pointer to the value stands for it.
        let is_param_ptr = flags & IS_LENT != 0 || is_param && (conv == ParamConv::Inout || ty.is_aggregate());
        if is_param && is_param_ptr != f.locals[f.params[i - 1].local_id].is_param_ptr {
            return Err(format!("parameter {i} is passed in another way"));
        }
        // Rust knows the iterator of a `for` by its name. KS gives a name only to what the program does.
        let is_iterator = matches!(&ty, Ty::Struct(id) if ["ListIntoIter[", "MapIntoIter["].iter().any(|s| hir.structs[*id].shown.starts_with(s)));
        let name = if name != "-" { Some(name.to_string()) } else { (is_iterator && !is_param).then(|| "__for_iter".to_string()) };
        locals.push(LocalDecl { ty, name, mutable: flags & IS_VAR != 0, conv: is_param.then_some(conv), is_param_ptr, needs_drop: false, span: f.span });
    }
    if locals.first().is_none_or(|l| !names.is_same(hir, &l.ty, &f.ret_ty)) || params.len() != f.params.len() {
        return Err("another signature".into());
    }
    let mut paths: Vec<(u32, &str, u32)> = Vec::new();
    for field in fields(lines.next(), "paths")? {
        let [before, step, of] = field.split(' ').collect::<Vec<_>>()[..] else { return Err(format!("the path `{field}`")) };
        paths.push((number(before)?, step, number(of)?));
    }
    let mut checked_indices = HashSet::new();
    let mut places = Vec::new();
    for field in fields(lines.next(), "places")? {
        let [local, path, ty] = field.split(' ').map(number).collect::<Res<Vec<u32>>>()?[..] else { return Err(format!("the place `{field}`")) };
        let mut steps = Vec::new();
        let mut path = *at(&paths, path)?;
        while path.1 != "Start" {
            steps.push(path);
            path = *at(&paths, path.0)?;
        }
        let mut place = Place::from_local(LocalId(local), at(&locals, local)?.ty.clone());
        let mut was_column = false;
        for (_, step, of) in steps.into_iter().rev() {
            let variant = match place.projection.last() {
                Some(PlaceElem::Downcast(variant)) => Some(*variant),
                _ => None,
            };
            // An element of a list with columns has its fields in arrays of their own.
            let in_columns = |ty: &Ty| matches!(ty, Ty::Struct(id) if hir.structs[*id].soa_elem.is_some());
            let (mut elem, ty) = step_to(hir, &place.ty, variant, step, of)?;
            if step == "Field" && was_column {
                elem = PlaceElem::SoaField(of as usize);
            }
            was_column = step.ends_with("Index") && in_columns(&place.ty);
            if step == "CheckedIndex" {
                checked_indices.insert(LocalId(of));
            }
            place.projection.push(if step == "SureIndex" { PlaceElem::IndexUnchecked(LocalId(of), if was_column && !is_finished { Why::SameIndex } else { Why::Unsafe }) } else { elem });
            place.ty = ty;
        }
        if !names.is_same(hir, &place.ty, at(&types, ty)?) {
            return Err(format!("a place of type {:?} and not {:?}", types[ty as usize], place.ty));
        }
        places.push(place);
    }
    let mut r = Reader {
        hir, fn_id, names, types, functions, locals, places, constants: Vec::new(), extra: Vec::new(), blocks: Vec::new(), now: 0, checked_indices,
        checked_ranges: HashSet::new(), call_checks: HashMap::new(), wraps: HashSet::new(),
    };
    for field in fields(lines.next(), "constants")? {
        let mut tokens = tokens(field);
        let ty = at(&r.types, number(tokens.next().unwrap_or(""))?)?.clone();
        let made = r.constant(&ty, &mut tokens)?;
        if tokens.next().is_some() {
            return Err(format!("too much in the constant `{field}`"));
        }
        r.constants.push(made);
    }
    r.extra = fields(lines.next(), "extra")?.iter().map(|n| number(n)).collect::<Res<_>>()?;
    let blocks: Vec<&str> = lines.collect();
    r.blocks = vec![BasicBlockData::new(false); blocks.len()];
    for (i, line) in blocks.iter().enumerate() {
        let all = fields(Some(line), "block")?;
        r.now = i;
        for (k, ins) in all.iter().enumerate() {
            r.instruction(r.now, ins, k + 1 == all.len())?;
        }
    }
    Ok(MirBody {
        fn_id, name: f.name.clone(), params, locals: r.locals, blocks: r.blocks, checked_indices: r.checked_indices, checked_ranges: r.checked_ranges,
        call_checks: r.call_checks, wraps: r.wraps, ..MirBody::default()
    })
}

/// A closure is the value that has its captures.
pub fn fields_of(hir: &HirModule, ty: &Ty) -> Ty {
    if let Ty::Closure(id) = ty { Ty::Struct(hir.closures[*id].env_struct_id) } else { ty.clone() }
}

fn step_to(hir: &HirModule, ty: &Ty, variant: Option<usize>, step: &str, of: u32) -> Res<(PlaceElem, Ty)> {
    let wrong = || format!("a step `{step} {of}` from {ty:?}");
    Ok(match (step, &fields_of(hir, ty)) {
        ("Field", Ty::Struct(id)) => (PlaceElem::Field(of as usize), at(&hir.structs[*id].fields, of)?.1.clone()),
        ("Variant", Ty::Enum(_)) if variant.is_none() => (PlaceElem::Downcast(of as usize), ty.clone()),
        ("Field", Ty::Enum(id)) => {
            let of_variant = hir.enums[*id].variants.get(variant.ok_or("a field of no variant")?).ok_or("no such variant")?;
            (PlaceElem::Field(of as usize), at(&of_variant.fields, of)?.1.clone())
        }
        ("Field", Ty::Tuple(parts)) => (PlaceElem::TupleIndex(of as usize), at(parts, of)?.clone()),
        ("Index" | "CheckedIndex" | "SureIndex", Ty::Array { elem: t, .. } | Ty::Slice(t) | Ty::SliceMut(t)) => (PlaceElem::Index(LocalId(of)), (**t).clone()),
        ("Index" | "CheckedIndex" | "SureIndex", Ty::Struct(id)) if hir.structs[*id].lang == Some(LangItem::List) => {
            (PlaceElem::Index(LocalId(of)), hir.origins.structs[*id].2[0].clone())
        }
        ("Deref", Ty::CapturePtr { ty, .. } | Ty::Ptr(ty)) => (PlaceElem::DerefCapture, (**ty).clone()),
        _ => return Err(wrong()),
    })
}

/// A text has its bytes as numbers with a dot behind each.
fn tokens(field: &str) -> std::str::Split<'_, char> {
    field.split(' ')
}

impl Reader<'_> {
    fn constant(&self, ty: &Ty, tokens: &mut std::str::Split<'_, char>) -> Res<MirConst> {
        let token = tokens.next().unwrap_or("");
        if token.is_empty() {
            return Err("a constant without a value".into());
        }
        let (kind, value) = token.split_at(1);
        Ok(match (kind, ty) {
            ("u", Ty::Unit) => MirConst::Unit,
            ("i", _) if ty.is_signed_int() => MirConst::Int { val: number::<u128>(value)? as i128, ty: ty.clone() },
            ("i", _) if ty.is_unsigned_int() => MirConst::UInt { val: number(value)?, ty: ty.clone() },
            ("f", Ty::F64) => MirConst::Float { bits: number(value)?, ty: Ty::F64 },
            ("f", Ty::F32) => MirConst::Float { bits: (f64::from_bits(number(value)?) as f32).to_bits() as u64, ty: Ty::F32 },
            ("b", Ty::Bool) => MirConst::Bool(number::<u8>(value)? != 0),
            ("c", Ty::Char) => MirConst::Char(number(value)?),
            ("s", Ty::Str) => {
                let bytes = value.split_terminator('.').map(number).collect::<Res<Vec<u8>>>()?;
                MirConst::Str(String::from_utf8(bytes).map_err(|e| e.to_string())?)
            }
            ("F", Ty::CFn { .. }) => MirConst::CFnPtr(self.function(number(value)?)?),
            ("F", Ty::FnItem(_)) => MirConst::FnItem(self.function(number(value)?)?),
            ("m", _) => {
                let (count, variant) = value.split_once(',').ok_or("a constant without a variant")?;
                let (count, variant) = (number::<usize>(count)?, number::<usize>(variant)?);
                let hir = self.hir;
                let (kind, parts): (_, Vec<Ty>) = match ty {
                    Ty::Struct(id) => (AggregateKind::Struct(*id), hir.structs[*id].fields.iter().map(|f| f.1.clone()).collect()),
                    Ty::Tuple(parts) => (AggregateKind::Tuple, parts.clone()),
                    Ty::Array { elem, len } => (AggregateKind::Array((**elem).clone()), vec![(**elem).clone(); *len]),
                    Ty::Enum(id) => {
                        let of = hir.enums[*id].variants.get(variant).ok_or("no such variant")?;
                        (AggregateKind::Enum { enum_id: *id, variant_idx: variant }, of.fields.iter().map(|f| f.1.clone()).collect())
                    }
                    _ => return Err(format!("the constant `{token}` for {ty:?}")),
                };
                if parts.len() != count {
                    return Err(format!("{count} parts in a constant of {ty:?}"));
                }
                MirConst::Aggregate { kind, parts: parts.iter().map(|t| self.constant(t, tokens)).collect::<Res<_>>()?, ty: ty.clone() }
            }
            _ => return Err(format!("the constant `{token}` for {ty:?}")),
        })
    }

    fn function(&self, number: u32) -> Res<usize> {
        match at(&self.functions, number)? {
            Callee::Fn(id) => Ok(*id),
            Callee::Extern(_) => Err("the value of an `extern` function".into()),
        }
    }

    fn operand(&self, bits: u32) -> Res<Operand> {
        let number = bits & 0x3FFF_FFFF;
        Ok(match bits >> 30 {
            0 => Operand::Copy(at(&self.places, number)?.clone()),
            1 => Operand::Move(at(&self.places, number)?.clone()),
            2 => Operand::Const(at(&self.constants, number)?.clone()),
            _ => return Err("an `inout` place that is no argument".into()),
        })
    }

    fn list(&self, from: u32) -> Res<Vec<u32>> {
        let count = *at(&self.extra, from)?;
        (from + 1..from + 1 + count).map(|i| at(&self.extra, i).copied()).collect()
    }

    fn operands(&self, from: u32) -> Res<Vec<Operand>> {
        self.list(from)?.into_iter().map(|o| self.operand(o)).collect()
    }

    fn arguments(&self, from: u32) -> Res<Vec<MirArg>> {
        self.list(from)?.into_iter().map(|o| {
            if o >> 30 == 3 { Ok(MirArg::Inout(at(&self.places, o & 0x3FFF_FFFF)?.clone())) } else { self.operand(o).map(MirArg::Operand) }
        }).collect()
    }

    fn block(&self, number: u32) -> Res<BasicBlockId> {
        at(&self.blocks, number).map(|_| BasicBlockId(number))
    }

    /// The code generator knows no variant with fields inside of a constant, so these get their value piece by piece.
    fn value(&mut self, block: usize, of: MirConst, span: Span) -> Rvalue {
        let MirConst::Aggregate { kind, parts, .. } = of else { return Rvalue::Use(Operand::Const(of)) };
        let operands = parts.into_iter().map(|part| {
            if !has_fields(&part) {
                return Operand::Const(part);
            }
            let ty = Operand::Const(part.clone()).ty().clone();
            let value = self.value(block, part, span);
            let temp = LocalId(self.locals.len() as u32);
            self.locals.push(LocalDecl { ty: ty.clone(), name: None, mutable: true, conv: None, is_param_ptr: false, needs_drop: false, span });
            let place = Place::from_local(temp, ty);
            self.blocks[block].statements.push(Statement { kind: StatementKind::Assign(place.clone(), value), span });
            Operand::Copy(place)
        }).collect();
        Rvalue::Aggregate { kind, operands }
    }

    fn instruction(&mut self, block: usize, text: &str, is_last: bool) -> Res<()> {
        let [op, flags, a, b, c, start, end] = text.split(' ').collect::<Vec<_>>()[..] else { return Err(format!("the instruction `{text}`")) };
        let (flags, a, c) = (number::<u32>(flags)?, number::<u32>(a)?, number::<u32>(c)?);
        let span = Span::new(number(start)?, number(end)?);
        let relaxed = flags & RELAXED != 0;
        if op == "CallBuiltin" {
            let types = [1, 2].into_iter().filter_map(|i| self.types.get(*self.extra.get((c + i) as usize)? as usize).cloned()).collect::<Vec<_>>();
            let builtin = builtin(self.hir, self.fn_id, b, &types)?;
            return self.call(block, MirCallee::Builtin(builtin), a, c, c + 3, relaxed, span);
        }
        // That of a `Simd` is a name.
        let (name, b) = (b, if op == "Simd" { 0 } else { number::<u32>(b)? });
        let end = match op {
            "Goto" => Some(TerminatorKind::Goto { target: self.block(a)? }),
            "Return" => Some(TerminatorKind::Return),
            "Unreachable" => Some(TerminatorKind::Unreachable),
            "Stop" if a == NONE => Some(TerminatorKind::Abort("a call that never returns has returned".into())),
            "Stop" => match self.operand(a)? {
                Operand::Const(MirConst::Str(why)) => Some(TerminatorKind::Abort(why)),
                _ => return Err("a reason to stop that is no text".into()),
            },
            "Switch" => {
                let (yes, no) = (self.block(b)?, self.block(c)?);
                let cold = [(COLD_TRUE, yes), (COLD_FALSE, no)].into_iter().filter(|(flag, _)| flags & flag != 0).map(|(_, to)| to).collect();
                Some(TerminatorKind::SwitchInt { discr: self.operand(a)?, targets: vec![(1, yes)], otherwise: no, cold_targets: cold })
            }
            "Choose" => {
                let place = at(&self.places, a)?.clone();
                let count = *at(&self.extra, c)?;
                let targets = (0..count).map(|i| self.block(*at(&self.extra, c + 1 + i)?)).collect::<Res<Vec<_>>>()?;
                let cold: Vec<_> = targets.iter().enumerate().filter(|(i, _)| self.extra.get(c as usize + 1 + count as usize + i) == Some(&1)).map(|(_, to)| *to).collect();
                let mut values = Vec::new();
                for i in 0..count - 1 {
                    let half = |k| at(&self.extra, c + 1 + 2 * count + 2 * i + k).copied();
                    let value = (u64::from(half(0)?) | u64::from(half(1)?) << 32) as i64;
                    let bits = match &place.ty {
                        Ty::Enum(_) | Ty::Char => value as u128,
                        ty => match ty.int_bits().ok_or("a choice by something that is no number")? {
                            128 => value as i128 as u128,
                            bits => value as u128 & ((1 << bits) - 1),
                        },
                    };
                    values.push((bits, targets[i as usize]));
                }
                let discr = if let Ty::Enum(_) = place.ty {
                    let tag = LocalId(self.locals.len() as u32);
                    self.locals.push(LocalDecl { ty: Ty::I32, name: Some(TAG.into()), mutable: true, conv: None, is_param_ptr: false, needs_drop: false, span });
                    let to = Place::from_local(tag, Ty::I32);
                    self.blocks[block].statements.push(Statement { kind: StatementKind::Assign(to.clone(), Rvalue::Discriminant(place)), span });
                    to
                } else {
                    place
                };
                Some(TerminatorKind::SwitchInt { discr: Operand::Copy(discr), targets: values, otherwise: targets[count as usize - 1], cold_targets: cold })
            }
            "Check" => {
                let callee = self.function(*at(&self.extra, c)?)?;
                let (mut fact, is_meant) = (*at(&self.extra, c + 1)? as usize, *at(&self.extra, c + 2)? != 0);
                // Rust counts the facts of each part of the condition from 0 on.
                let all = self.hir.requires.get(&callee).map_or(&[][..], |r| r);
                let mut requires = 0;
                while all.get(requires).is_some_and(|r| fact >= r.facts.len()) {
                    fact -= all[requires].facts.len();
                    requires += 1;
                }
                let text = &all.get(requires).ok_or("a check of nothing")?.text;
                let discr = self.operand(a)?;
                let Operand::Copy(Place { local, .. }) = &discr else { return Err("a check of a constant".into()) };
                self.call_checks.insert(*local, CallCheck { callee, requires, fact, is_meant });
                let stop = BasicBlockId(self.blocks.len() as u32);
                let next = self.block(b)?;
                let mut aborts = BasicBlockData::new(false);
                aborts.terminator = Some(Terminator { kind: TerminatorKind::Abort(format!("this call requires `{text}`")), span });
                self.blocks.push(aborts);
                Some(TerminatorKind::SwitchInt { discr, targets: vec![(1, next)], otherwise: stop, cold_targets: vec![stop] })
            }
            "Call" => {
                let callee = match at(&self.functions, b)?.clone() {
                    Callee::Fn(id) => MirCallee::Fn(id),
                    Callee::Extern(id) => MirCallee::ExternFn(id),
                };
                return self.call(block, callee, a, c, c + 1, relaxed, span);
            }
            "CallBoxed" => return self.call(block, MirCallee::BoxedFn(self.operand(b)?), a, c, c + 1, relaxed, span),
            "Inside" | "Spawn" => {
                let first = if op == "Inside" { c + 3 } else { c + 1 };
                let id = self.function(*at(&self.extra, first)?)?;
                let closure_id = self.hir.closures.iter().position(|c| c.call_fn_id == id).ok_or("a function that is no closure")?;
                let env = self.operand(*at(&self.extra, first + 1)?)?;
                let to = at(&self.places, a).map(|p| p.ty.clone());
                let callee = if op == "Inside" { self.inside(b, c, closure_id, env, to.unwrap_or(Ty::Unit))? } else { self.spawn(b, closure_id, env, to)? };
                return self.end_call(block, callee, Vec::new(), a, c, relaxed, span);
            }
            "ParFor" => {
                let kernel_fn_id = self.function(b)?;
                let part = |i: u32| -> Res<Option<Operand>> { at(&self.extra, c + i).copied().and_then(|o| if o == NONE { Ok(None) } else { self.operand(o).map(Some) }) };
                let join = *at(&self.extra, c + 1)?;
                let reduce = match part(5)? {
                    Some(init) => Some(ParReduce { ty: init.ty().clone(), init, combine_fn_id: self.function(join)? }),
                    None if join == NONE => None,
                    None => return Err("a function that joins nothing".into()),
                };
                let callee = MirCallee::ParFor {
                    start: part(2)?.ok_or("no start")?,
                    end: part(3)?.ok_or("no end")?,
                    grain: part(4)?.unwrap_or(Operand::Const(MirConst::Int { val: DEFAULT_GRAIN, ty: Ty::I64 })),
                    env_struct_id: *self.names.captures.get(&kernel_fn_id).ok_or("a kernel of no loop")?,
                    env_fields: self.operands(c + 6)?,
                    kernel_fn_id,
                    reduce,
                };
                return self.end_call(block, callee, Vec::new(), a, c, relaxed, span);
            }
            _ => None,
        };
        if let Some(kind) = end {
            if !is_last {
                return Err(format!("`{op}` in the middle of a block"));
            }
            self.blocks[block].terminator = Some(Terminator { kind, span });
            return Ok(());
        }
        if is_last {
            return Err(format!("`{op}` at the end of a block"));
        }
        if op == "Lend" {
            let mut place = at(&self.places, b)?.clone();
            let whole = &self.locals[place.local.0 as usize].ty;
            // What a raw pointer points at: Rust gives the local the pointer.
            let kind = if place.projection == [PlaceElem::DerefCapture] && matches!(whole, Ty::Ptr(_)) {
                place = Place::from_local(place.local, whole.clone());
                StatementKind::Assign(Place::from_local(LocalId(a), place.ty.clone()), Rvalue::Use(Operand::Copy(place)))
            } else {
                StatementKind::BindBorrow { local: LocalId(a), place }
            };
            self.blocks[block].statements.push(Statement { kind, span });
            return Ok(());
        }
        let to = at(&self.places, a)?.clone();
        if op == "Store" {
            if flags & CHECKED != 0 {
                self.checked_ranges.insert(span);
            }
            let Ty::Simd { elem, len } = self.operand(b)?.ty().clone() else { return Err("a store of no lanes".into()) };
            let unchecked = if flags & SAME_INDEX != 0 { Some(Why::SameIndex) } else { (flags & IS_SURE != 0).then_some(Why::Unsafe) };
            let kind = StatementKind::SimdStore { vec: self.operand(b)?, dst: to, idx: self.operand(c)?, unchecked, align: simd_elem_align(&elem), elem: *elem, len };
            self.blocks[block].statements.push(Statement { kind, span });
            return Ok(());
        }
        if op == "Lanes" {
            return self.lanes(block, to, self.operand(b)?, c, relaxed, span);
        }
        if flags & WRAPS != 0 {
            self.wraps.insert(to.local);
        }
        if op == "Drop" || op == "DropIf" {
            self.locals[to.local.0 as usize].needs_drop |= to.projection.is_empty();
            self.now = self.blocks.len();
            let next = BasicBlockId(self.now as u32);
            self.blocks.push(BasicBlockData::new(false));
            let kind = TerminatorKind::Drop { place: to, target: next };
            if op == "Drop" {
                self.blocks[block].terminator = Some(Terminator { kind, span });
                return Ok(());
            }
            let flag = at(&self.places, b)?.clone();
            self.locals[flag.local.0 as usize].name = Some(TAG.into());
            let drops = BasicBlockId(self.blocks.len() as u32);
            let mut made = BasicBlockData::new(true);
            made.terminator = Some(Terminator { kind, span });
            self.blocks.push(made);
            let kind = TerminatorKind::SwitchInt { discr: Operand::Copy(flag), targets: vec![(1, drops)], otherwise: next, cold_targets: Vec::new() };
            self.blocks[block].terminator = Some(Terminator { kind, span });
            return Ok(());
        }
        let nonzero = (flags & IS_SURE != 0).then_some(if flags & IS_POSITIVE != 0 { Why::Positive } else { Why::Unsafe });
        let binary = |op| -> Res<Rvalue> { Ok(Rvalue::BinaryOp { op, lhs: self.operand(b)?, rhs: self.operand(c)?, relaxed, nonzero }) };
        let unary = |op| -> Res<Rvalue> { Ok(Rvalue::UnaryOp { op, operand: self.operand(b)?, relaxed }) };
        let cast = |kind| -> Res<Rvalue> { Ok(Rvalue::Cast { kind, operand: self.operand(b)?, to: to.ty.clone() }) };
        let value = match op {
            "Use" => match self.operand(b)? {
                Operand::Const(of @ MirConst::Aggregate { .. }) => self.value(block, of, span),
                of => Rvalue::Use(of),
            },
            "Neg" => unary(UnaryOp::Neg)?,
            "Not" => unary(UnaryOp::Not)?,
            "Add" => binary(BinOp::Add)?,
            "Sub" => binary(BinOp::Sub)?,
            "Mul" => binary(BinOp::Mul)?,
            "Div" => binary(BinOp::Div)?,
            "Rem" => binary(BinOp::Rem)?,
            "BitAnd" => binary(BinOp::BitAnd)?,
            "BitOr" => binary(BinOp::BitOr)?,
            "BitXor" => binary(BinOp::BitXor)?,
            "Shl" => binary(BinOp::Shl)?,
            "Shr" => binary(BinOp::Shr)?,
            "EqualTo" => binary(BinOp::Eq)?,
            "NotEqual" => binary(BinOp::Ne)?,
            "Less" => binary(BinOp::Lt)?,
            "LessEq" => binary(BinOp::Le)?,
            "Greater" => binary(BinOp::Gt)?,
            "GreaterEq" => binary(BinOp::Ge)?,
            "Cast" => cast(CastKind::Normal)?,
            "WrappingCast" => cast(CastKind::Wrapping)?,
            "TruncatedCast" => cast(CastKind::Truncated)?,
            "TryCast" => {
                let Ty::Enum(id) = to.ty else { return Err("a cast to no `Option`".into()) };
                Rvalue::TryCast { operand: self.operand(b)?, to: self.hir.origins.enums[id].2[0].clone(), option_enum_id: id }
            }
            "Make" | "Array" | "Tuple" | "Variant" => {
                let kind = match (op, &to.ty) {
                    ("Make", Ty::Struct(id)) => AggregateKind::Struct(*id),
                    ("Array", Ty::Array { elem, .. }) => AggregateKind::Array((**elem).clone()),
                    ("Make", Ty::Closure(id)) => {
                        let fields = &self.hir.structs[self.hir.closures[*id].env_struct_id].fields;
                        let mut operands = self.operands(b)?;
                        // Rust has no closure without a field.
                        if operands.is_empty() && fields.len() == 1 && fields[0].0 == "_dummy" {
                            operands.push(Operand::Const(MirConst::UInt { val: 0, ty: Ty::U8 }));
                        }
                        if operands.len() != fields.len() || operands.iter().zip(fields).any(|(o, f)| !self.names.is_same(self.hir, o.ty(), &f.1)) {
                            return Err(format!("a closure with {:?} and not {fields:?}", operands.iter().map(Operand::ty).collect::<Vec<_>>()));
                        }
                        let kind = StatementKind::Assign(to.clone(), Rvalue::Aggregate { kind: AggregateKind::Closure(*id), operands });
                        self.blocks[block].statements.push(Statement { kind, span });
                        return Ok(());
                    }
                    ("Tuple", Ty::Tuple(_)) => AggregateKind::Tuple,
                    ("Variant", Ty::Enum(id)) => AggregateKind::Enum { enum_id: *id, variant_idx: c as usize },
                    _ => return Err(format!("`{op}` for {:?}", to.ty)),
                };
                Rvalue::Aggregate { kind, operands: self.operands(b)? }
            }
            "Filled" => {
                let Ty::Array { len, .. } = to.ty else { return Err("`Filled` for no array".into()) };
                Rvalue::Repeat { operand: self.operand(b)?, len }
            }
            "Slice" => {
                if flags & CHECKED != 0 {
                    self.checked_ranges.insert(span);
                }
                let of = self.operand(b)?;
                let bound = |i: u32| -> Res<Option<Operand>> { at(&self.extra, i).copied().and_then(|o| if o == NONE { Ok(None) } else { self.operand(o).map(Some) }) };
                let (start, end) = (bound(c)?, bound(c + 1)?);
                let base = match of {
                    // Rust gets to all elements of a `List` with a function, which each program with a `par for` over parts of one has.
                    Operand::Copy(p) if matches!(p.ty, Ty::Struct(_)) && start.is_none() && end.is_none() => {
                        let Ty::Struct(id) = p.ty else { unreachable!() };
                        let is_mutable = matches!(to.ty, Ty::SliceMut(_));
                        let elem = &self.names.texts[&self.hir.origins.structs[id].2[0]];
                        let name = format!("std::List__{}[{elem}]", if is_mutable { "as_slice_mut" } else { "as_slice" });
                        let callee = MirCallee::Fn(*self.names.functions.get(&name).ok_or(format!("no function `{name}`"))?);
                        self.now = self.blocks.len();
                        self.blocks.push(BasicBlockData::new(false));
                        let args = vec![if is_mutable { MirArg::Inout(p) } else { MirArg::Operand(Operand::Copy(p)) }];
                        let kind = TerminatorKind::Call { callee, args, destination: Some(to), target: Some(BasicBlockId(self.now as u32)), relaxed: false };
                        self.blocks[block].terminator = Some(Terminator { kind, span });
                        return Ok(());
                    }
                    Operand::Copy(p) if matches!(p.ty, Ty::Array { .. }) => MirSliceBase::Place(p),
                    of => MirSliceBase::Operand(of),
                };
                Rvalue::Slice { base, start, end, unchecked: (flags & IS_SURE != 0).then_some(Why::Unsafe) }
            }
            "Box" => {
                let env = self.operand(b)?;
                let Ty::Closure(closure_id) = *env.ty() else { return Err(format!("a box with {:?}", env.ty())) };
                Rvalue::BoxClosure { closure_id, env }
            }
            "Simd" => {
                let args = self.operands(c)?;
                let lanes = self.list(c + 1 + args.len() as u32)?;
                Rvalue::SimdOp { op: simd_op(name, &lanes)?, args, relaxed }
            }
            "Load" => {
                if flags & CHECKED != 0 {
                    self.checked_ranges.insert(span);
                }
                let Ty::Simd { elem, len } = to.ty.clone() else { return Err("a load of no lanes".into()) };
                let src = match self.operand(b)? {
                    Operand::Copy(p) if !matches!(p.ty, Ty::Slice(_) | Ty::SliceMut(_)) => MirSliceBase::Place(p),
                    of => MirSliceBase::Operand(of),
                };
                Rvalue::SimdLoad { src, idx: self.operand(c)?, unchecked: (flags & IS_SURE != 0).then_some(Why::Unsafe), align: simd_elem_align(&elem), elem: *elem, len }
            }
            "Select" => Rvalue::Select { cond: self.operand(b)?, on_true: self.operand(*at(&self.extra, c)?)?, on_false: self.operand(*at(&self.extra, c + 1)?)? },
            "Len" => Rvalue::ContainerLen(at(&self.places, b)?.clone()),
            "Tag" => Rvalue::Discriminant(at(&self.places, b)?.clone()),
            "Address" => Rvalue::Ref { place: at(&self.places, b)?.clone(), mutable: matches!(to.ty, Ty::CapturePtr { mutable: true, .. }) },
            "AtMost" => {
                let large = |i: u32| -> Res<i128> { Ok((0..4).map(|k| at(&self.extra, c + 4 * i + k).map(|n| u128::from(*n) << (32 * k))).sum::<Res<u128>>()? as i128) };
                let factor = |i: usize| large(i as u32 + 1)?.try_into().map_err(|_| "a factor that is too large".to_string());
                let terms = self.operands(b)?.into_iter().enumerate().map(|(i, o)| Ok((o, factor(i)?))).collect::<Res<_>>()?;
                Rvalue::AtMost { terms, max: large(0)? }
            }
            _ => return Err(format!("unknown operation `{op}`")),
        };
        if matches!(op, "Div" | "Rem") && flags & CHECKED != 0 {
            self.checked_ranges.insert(span);
        }
        self.blocks[block].statements.push(Statement { kind: StatementKind::Assign(to, value), span });
        Ok(())
    }

    /// `start + (max(end - start, 0) & !(count - 1))`, as Rust has it in front of a loop over lanes.
    fn lanes(&mut self, block: usize, to: Place, start: Operand, c: u32, relaxed: bool, span: Span) -> Res<()> {
        let (end, count) = (self.operand(*at(&self.extra, c)?)?, i128::from(*at(&self.extra, c + 1)?));
        let ty = to.ty.clone();
        let number = |n: i128| Operand::Const(if ty.is_unsigned_int() { MirConst::UInt { val: n as u64 as u128, ty: ty.clone() } } else { MirConst::Int { val: n, ty: ty.clone() } });
        let mut make = |ty: &Ty, value: Rvalue| {
            let temp = LocalId(self.locals.len() as u32);
            self.locals.push(LocalDecl { ty: ty.clone(), name: Some(TAG.into()), mutable: true, conv: None, is_param_ptr: false, needs_drop: false, span });
            let place = Place::from_local(temp, ty.clone());
            self.blocks[block].statements.push(Statement { kind: StatementKind::Assign(place.clone(), value), span });
            (temp, Operand::Copy(place))
        };
        let two = |op, lhs, rhs| Rvalue::BinaryOp { op, lhs, rhs, relaxed, nonzero: None };
        let (_, runs) = make(&Ty::Bool, two(BinOp::Lt, start.clone(), end.clone()));
        let (len, all) = make(&ty, two(BinOp::Sub, end, start.clone()));
        let (_, all) = make(&ty, Rvalue::Select { cond: runs, on_true: all, on_false: number(0) });
        let (_, whole) = make(&ty, two(BinOp::BitAnd, all, number(-count)));
        self.wraps.insert(len);
        self.blocks[block].statements.push(Statement { kind: StatementKind::Assign(to, two(BinOp::Add, start, whole)), span });
        Ok(())
    }

    /// What runs a closure on something inside of another value: see `Inside` in `form.ks`.
    fn inside(&self, on: u32, c: u32, closure_id: usize, env: Operand, to: Ty) -> Res<MirCallee> {
        let (how, first) = (*at(&self.extra, c + 1)?, *at(&self.extra, c + 2)?);
        let place = (on >> 30 == 3).then(|| at(&self.places, on & 0x3FFF_FFFF).cloned()).transpose()?;
        let value = if place.is_some() { None } else { Some(self.operand(on)?) };
        let ty = place.as_ref().map(|p| &p.ty).or(value.as_ref().map(|v| v.ty())).expect("one of them");
        let option = || if let Ty::Enum(id) = to { Ok(id) } else { Err("no `Option` for the result".to_string()) };
        if let Ty::Ptr(inner) = ty {
            let option_enum_id = if how == 1 { Some(option()?) } else { None };
            return Ok(MirCallee::AddrAccess { inner_ty: (**inner).clone(), addr: value.ok_or("a place for an address")?, closure_id, env, option_enum_id });
        }
        let Ty::Struct(id) = ty else { return Err(format!("something inside of {ty:?}")) };
        if self.hir.structs[*id].lang == Some(LangItem::MutElem) {
            return Ok(MirCallee::MutElemAccess { guard: value.ok_or("a place for a view")?, closure_id, env });
        }
        if !matches!(self.hir.structs[*id].lang, Some(LangItem::Rc | LangItem::Arc)) {
            return Err(format!("something inside of {ty:?}"));
        }
        let inner_ty = self.hir.origins.structs[*id].2[0].clone();
        let kind = match how {
            0 => RcAccessKind::WithRef,
            1 => RcAccessKind::GetMut { is_unique_fn: self.function(first)?, option_enum_id: option()? },
            _ => RcAccessKind::MakeMut { make_unique_fn: self.function(first)? },
        };
        let rc = match (how, place, value) {
            (0, None, Some(value)) => MirRcTarget::Operand(value),
            (1 | 2, Some(place), None) => MirRcTarget::Place(place),
            _ => return Err("an `Rc` that is passed in another way".into()),
        };
        Ok(MirCallee::RcAccess { rc, kind, closure_id, env, inner_ty })
    }

    fn spawn(&self, on: u32, closure_id: usize, env: Operand, to: Res<Ty>) -> Res<MirCallee> {
        if on == NONE {
            let Ty::Struct(handle_struct_id) = to? else { return Err("no handle of a thread".into()) };
            return Ok(MirCallee::ThreadSpawn { closure_id, env, handle_struct_id, ret_ty: self.hir.closures[closure_id].ret_ty.clone() });
        }
        if on >> 30 != 3 {
            return Ok(MirCallee::TaskGroupSpawn { group: self.operand(on)?, closure_id, env });
        }
        let is_push = |id: &&usize| self.hir.functions.get(**id).is_some_and(|f| f.name.contains("__push_handle"));
        let push_fn_id = *self.hir.origins.functions.values().find(is_push).ok_or("no `__push_handle` in Rust")?;
        Ok(MirCallee::ScopeSpawn { scope: at(&self.places, on & 0x3FFF_FFFF)?.clone(), push_fn_id, closure_id, env })
    }

    #[allow(clippy::too_many_arguments)]
    fn call(&mut self, block: usize, callee: MirCallee, to: u32, next: u32, args: u32, relaxed: bool, span: Span) -> Res<()> {
        let args = self.arguments(args)?;
        self.end_call(block, callee, args, to, next, relaxed, span)
    }

    #[allow(clippy::too_many_arguments)]
    fn end_call(&mut self, block: usize, callee: MirCallee, args: Vec<MirArg>, to: u32, next: u32, relaxed: bool, span: Span) -> Res<()> {
        let destination = if to == NONE { None } else { Some(at(&self.places, to)?.clone()) };
        let target = Some(self.block(*at(&self.extra, next)?)?);
        let kind = TerminatorKind::Call { callee, args, destination, target, relaxed };
        self.blocks[block].terminator = Some(Terminator { kind, span });
        Ok(())
    }
}

macro_rules! find {
    ($name:expr, $of:expr, $($plain:ident)*; $($typed:ident)*) => {
        $(if $name == stringify!($plain).to_lowercase() { return Ok(Builtin::$plain) })*
        $(if $name == stringify!($typed).to_lowercase() { return Ok(Builtin::$typed($of?)) })*
    };
}

/// The function of the compiler that has a name in KS, with its types.
fn builtin(hir: &HirModule, fn_id: usize, name: &str, types: &[Ty]) -> Res<Builtin> {
    let of = || at(types, 0).cloned();
    let plain = match name {
        "null" | "from_addr" | "is_null" | "addr" | "read" | "write" | "offset" => format!("ptr{}", name.replace('_', "")),
        "cast" => return Ok(Builtin::PtrCast(of()?, at(types, 1)?.clone())),
        "__ptr_write" => "ptrwriteat".into(),
        "__uses_cancel" => "coldpath".into(),
        "__ty_is_copy" => return Ok(Builtin::TyIsCopy(of()?, true)),
        // Whether a program has a `copy` of its own for the type is known to sema of Rust.
        "__copies_bits" => {
            let copies = format!("{:?}", Builtin::TyIsCopy(of()?, true));
            return Ok(Builtin::TyIsCopy(of()?, format!("{:?}", hir.functions[fn_id].body).contains(&copies)));
        }
        _ => name.replace('_', ""),
    };
    find!(plain, of(),
        Sqrt Assert ColdPath TaskGroupNew IoPrint IoPrintln SortDispatchEnabled MemAllocRaw MemDeallocRaw AllocCount DeallocCount StrRawPtr StrFromRaw
        StrPtr StrLen StrFromParts BitAndU64 BitOrU64 BitXorU64 BitShlU64 BitShrU64 WrappingMulU64 WrappingAddU64 BitAndU8 BitOrU8 BitShlU8
        BitShrU8 BitAndBool BitOrBool BoolToU8 IoArgc IoArgvAt SimdMatchU8x16 CtzU32 CtzU64 ClzU64 PopcntU32 SimdHasAvx2 SimdLoadU32x8
        SimdStoreU32x8 SimdPermuteU32x8 MemReadU64Unaligned IoStdinBuf IoWriteStderrBytes HashSeed FoldedMulU64 ThreadJoin MutexLock
        MutexTryLock MutexUnlock FutexWait FutexWakeOne SpinHint ThreadYield FutexWakeAll RwLockNew RwLockRead RwLockWrite RwLockUnlockRead
        RwLockUnlockWrite RwLockFree AtomicFence TaskPark TaskCurrent TaskRun CallC SchedState ThreadBlocks;
        MemAlloc MemRealloc MemDealloc MemRead MemWrite MemDropInPlace MemForget MemCopyNonoverlapping MemCopy MemZero MemSizeOf MemAlignOf
        IsZeroBits TyIsInterior TySortKind SortKeyEncode PtrAlloc PtrPrefetch PtrAllocZeroed PtrRealloc PtrDealloc PtrReadAt PtrWriteAt
        PtrDropInPlace PtrCopyNonoverlapping PtrCopy PtrOffsetUsize SliceFromRaw SliceMutFromRaw SliceRawPtr SliceMutRawPtr SliceFromParts
        SliceMutFromParts SlicePtr SliceLen SliceMutPtr SliceMutLen PtrReadUnaligned PtrNull PtrOf PtrFromAddr PtrAddr PtrIsNull PtrRead PtrWrite
        PtrOffset SyncAddrOf AtomicLoad AtomicStore AtomicSwap AtomicFetchAdd AtomicFetchSub AtomicCmpXchg
    );
    Err(format!("unknown function `{name}` of the compiler"))
}

/// Whether there is a variant with fields in it.
fn has_fields(of: &MirConst) -> bool {
    let MirConst::Aggregate { kind, parts, .. } = of else { return false };
    matches!(kind, AggregateKind::Enum { .. }) && !parts.is_empty() || parts.iter().any(has_fields)
}

/// The operation with the name that the program has for it.
fn simd_op(name: &str, lanes: &[u32]) -> Res<SimdOp> {
    let lane = || lanes.first().map(|n| *n as usize).ok_or(format!("`{name}` of no lane"));
    Ok(match name {
        "get" => SimdOp::Get(lane()?),
        "set" => SimdOp::Set(lane()?),
        "shuffle" => SimdOp::Shuffle(lanes.iter().map(|n| *n as usize).collect()),
        "splat" => SimdOp::Splat,
        "from" => SimdOp::From,
        "min" => SimdOp::Min,
        "max" => SimdOp::Max,
        "min_fast" => SimdOp::MinFast,
        "max_fast" => SimdOp::MaxFast,
        "abs" => SimdOp::Abs,
        "sqrt" => SimdOp::Sqrt,
        "approx_recip_sqrt" => SimdOp::ApproxRecipSqrt,
        "approx_recip" => SimdOp::ApproxRecip,
        "mul_add" => SimdOp::MulAdd,
        "floor" => SimdOp::Floor,
        "ceil" => SimdOp::Ceil,
        "round" => SimdOp::Round,
        "sum" => SimdOp::Sum,
        "product" => SimdOp::Product,
        "reduce_min" => SimdOp::ReduceMin,
        "reduce_max" => SimdOp::ReduceMax,
        "table_lookup_16" => SimdOp::TableLookup,
        "table_lookup_16_fast" => SimdOp::TableLookupFast,
        "any" => SimdOp::MaskAny,
        "all" => SimdOp::MaskAll,
        "select" => SimdOp::MaskSelect,
        "to_bitmask" => SimdOp::MaskToBitmask,
        _ => return Err(format!("unknown operation `{name}` of lanes")),
    })
}
