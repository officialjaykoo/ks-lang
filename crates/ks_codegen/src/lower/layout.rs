//! Where the parts of an enum are in memory. Only this file knows it: the rest of code generation
//! asks for sizes, for the address of a field, and to write or read which variant a value has.
//!
//! The variant is either in a tag, which is the smallest integer that fits, with the fields packed
//! after it, or in values that a field of the largest variant never has (a niche, as in `rustc_abi`).

use std::cell::{Cell, OnceCell};
use std::cmp::Reverse;

use inkwell::context::Context;
use inkwell::types::{BasicType, BasicTypeEnum, IntType};
use inkwell::values::{IntValue, PointerValue};
use inkwell::{AddressSpace, IntPredicate};

use ks_mir::{LangItem, MirModule, Ty};

use crate::CodegenError;

use super::types::{align_up, llvm_natural_align, ty_abi_size_align};
use super::{b_err, Lowerer};

/// The largest vector that a copy of an enum uses.
const MAX_PIECE: u32 = 64;

/// An enum with more pieces gets the alignment of a word, so that a copy moves words. Only one with
/// arrays or many fields of small numbers has so many.
const MAX_SMALL_PIECES: usize = 8;

/// The layouts of the enums of a program, each made when it is first asked for.
pub(in crate::lower) struct Layouts<'a> {
    pub(in crate::lower) mir: &'a MirModule,
    enums: Vec<OnceCell<EnumLayout>>,
    /// The program has `@multiversion` functions for more than its CPU. Then `Simd` and `Mask` go between functions in memory: one for AVX2
    /// and one for SSE2 do not agree in which registers a large vector is.
    pub(in crate::lower) vectors_by_pointer: Cell<bool>,
}

/// An integer in a value that never has the values `free.0..=free.1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Niche {
    at: u32,
    size: u32,
    /// It is a pointer, whose only free value is null.
    is_ptr: bool,
    free: (u64, u64),
}

impl Niche {
    fn count(&self) -> u64 {
        (self.free.1 - self.free.0).saturating_add(1)
    }

    /// Takes `n` of the free values, and gives the first of them and what is left. From the end if
    /// it has 8 bytes: `-1` fits into an instruction, and `1 << 63` does not.
    fn take(self, n: u64) -> Option<(u64, Option<Niche>)> {
        if n > self.count() {
            return None;
        }
        let (lo, hi) = self.free;
        let from_end = self.size == 8 && !self.is_ptr;
        let first = if from_end { hi - (n - 1) } else { lo };
        let left = (n < self.count()).then(|| Niche { free: if from_end { (lo, hi - n) } else { (lo + n, hi) }, ..self });
        Some((first, left))
    }
}

/// How a value says which variant it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::lower) enum Tag {
    /// The enum has one variant.
    None,
    /// The number of the variant, in this many bytes at the start.
    Number { size: u32 },
    /// Variant `v` of `others.0..=others.1` has the value `first + (v - others.0)` in the integer at
    /// `at`. With any other value there it is `main`.
    Niche { at: u32, size: u32, is_ptr: bool, main: usize, others: (usize, usize), first: u64 },
}

/// A part of a value that a copy moves at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Piece {
    at: u32,
    size: u32,
    is_ptr: bool,
}

#[derive(Debug, Clone)]
pub(in crate::lower) struct EnumLayout {
    pub(in crate::lower) size: u32,
    pub(in crate::lower) align: u32,
    pub(in crate::lower) tag: Tag,
    /// The offset of each field of each variant.
    fields: Vec<Vec<u32>>,
    pieces: Vec<Piece>,
    /// What another enum can take when this one is in it.
    niche: Option<Niche>,
}

impl EnumLayout {
    /// How many scalars a copy moves.
    pub(in crate::lower) fn pieces(&self) -> u32 {
        self.pieces.len() as u32
    }

    /// The fields of the LLVM type, whose own alignment and size are the ones of the enum.
    pub(in crate::lower) fn llvm_body<'ctx>(&self, ctx: &'ctx Context) -> Vec<BasicTypeEnum<'ctx>> {
        let i64_t = ctx.i64_type();
        let llvm = |p: &Piece| -> BasicTypeEnum<'ctx> {
            match p.size {
                8 if p.is_ptr => ctx.ptr_type(AddressSpace::default()).into(),
                1 | 2 | 4 | 8 => int_ty(ctx, p.size).into(),
                n => i64_t.vec_type(n / 8).into(),
            }
        };
        let mut body = Vec::new();
        if self.pieces.iter().all(|p| p.size < self.align) {
            // Only for its alignment.
            body.push(if self.align <= 8 {
                int_ty(ctx, self.align).array_type(0).into()
            } else {
                i64_t.vec_type(self.align / 8).array_type(0).into()
            });
        }
        let mut end = 0;
        let fill = |body: &mut Vec<BasicTypeEnum<'ctx>>, mut from: u32, to: u32| {
            while from < to {
                let size = [8, 4, 2, 1].into_iter().find(|s| from.is_multiple_of(*s) && from + s <= to).expect("1 fits");
                body.push(int_ty(ctx, size).into());
                from += size;
            }
        };
        let mut i = 0;
        while let Some(p) = self.pieces.get(i) {
            if align_up(end, p.size) != p.at {
                fill(&mut body, end, p.at);
            }
            let follows = |(k, q): &(usize, &Piece)| **q == Piece { at: p.at + *k as u32 * p.size, ..*p };
            let run = self.pieces[i..].iter().enumerate().take_while(follows).count();
            if run > 3 {
                body.push(llvm(p).array_type(run as u32).into());
            } else {
                body.extend((0..run).map(|_| llvm(p)));
            }
            end = p.at + run as u32 * p.size;
            i += run;
        }
        if align_up(end, self.align) != self.size {
            fill(&mut body, end, self.size);
        }
        body
    }
}

fn int_ty(ctx: &Context, bytes: u32) -> IntType<'_> {
    match bytes {
        1 => ctx.i8_type(),
        2 => ctx.i16_type(),
        4 => ctx.i32_type(),
        8 => ctx.i64_type(),
        _ => unreachable!("an integer of {bytes} bytes"),
    }
}

/// What the layout of a variant needs to know of a field.
#[derive(Clone, Copy)]
struct Part {
    size: u32,
    align: u32,
}

/// Puts `parts` into the bytes from `start` on, and gives their offsets and the end. The next one is
/// always the one with the least padding, and of those the one with the largest alignment.
fn pack(parts: &[Part], start: u32) -> (Vec<u32>, u32) {
    let mut at = vec![0; parts.len()];
    let mut left: Vec<usize> = (0..parts.len()).collect();
    let mut end = start;
    while !left.is_empty() {
        let pad = |i: usize| align_up(end, parts[i].align) - end;
        let k = (0..left.len()).min_by_key(|&k| (pad(left[k]), Reverse(parts[left[k]].align))).expect("not empty");
        let i = left.remove(k);
        at[i] = align_up(end, parts[i].align);
        end = at[i].saturating_add(parts[i].size);
    }
    (at, end)
}

/// `pack` with field `first` before the others.
fn pack_after(parts: &[Part], first: usize) -> (Vec<u32>, u32) {
    let rest: Vec<usize> = (0..parts.len()).filter(|&i| i != first).collect();
    let (offsets, end) = pack(&rest.iter().map(|&i| parts[i]).collect::<Vec<_>>(), parts[first].size);
    let mut at = vec![0; parts.len()];
    rest.iter().zip(offsets).for_each(|(&i, o)| at[i] = o);
    (at, end)
}

/// `pack` with field `last` after the others.
fn pack_before(parts: &[Part], last: usize) -> (Vec<u32>, u32) {
    let rest: Vec<usize> = (0..parts.len()).filter(|&i| i != last).collect();
    let (offsets, end) = pack(&rest.iter().map(|&i| parts[i]).collect::<Vec<_>>(), 0);
    let mut at = vec![0; parts.len()];
    rest.iter().zip(offsets).for_each(|(&i, o)| at[i] = o);
    at[last] = align_up(end, parts[last].align);
    let end = at[last].saturating_add(parts[last].size);
    (at, end)
}

impl<'a> Layouts<'a> {
    pub(in crate::lower) fn new(mir: &'a MirModule) -> Self {
        Layouts { mir, enums: vec![OnceCell::new(); mir.enums.len()], vectors_by_pointer: Cell::new(false) }
    }

    /// No enum contains itself (E0061), so this ends.
    pub(in crate::lower) fn enum_layout(&self, id: usize) -> &EnumLayout {
        self.enums[id].get_or_init(|| self.lay_out(id))
    }

    fn lay_out(&self, id: usize) -> EnumLayout {
        let variants = &self.mir.enums[id].variants;
        let parts: Vec<Vec<Part>> = variants
            .iter()
            .map(|v| {
                let part = |t: &Ty| {
                    let (size, align) = ty_abi_size_align(t, self);
                    Part { size, align: align.max(llvm_natural_align(t, self)) }
                };
                v.fields.iter().map(|(_, t)| part(t)).collect()
            })
            .collect();
        let align = parts.iter().flatten().map(|p| p.align).max().unwrap_or(1);
        let best = |align| {
            let numbered = self.with_number(id, &parts, align);
            match self.with_niche(id, &parts, align) {
                Some(other) if other.size < numbered.size => other,
                _ => numbered,
            }
        };
        let layout = best(align);
        if align < 8 && layout.pieces.len() > MAX_SMALL_PIECES { best(8) } else { layout }
    }

    fn with_number(&self, id: usize, parts: &[Vec<Part>], align: u32) -> EnumLayout {
        let is_one = parts.len() == 1 && parts[0].iter().any(|p| p.size > 0);
        let tag_size = match parts.len() {
            _ if is_one => 0,
            0..=256 => 1,
            257..=65536 => 2,
            _ => 4,
        };
        let placed: Vec<(Vec<u32>, u32)> = parts.iter().map(|p| pack(p, tag_size)).collect();
        let end = placed.iter().map(|p| p.1).max().unwrap_or(tag_size);
        let fields: Vec<Vec<u32>> = placed.into_iter().map(|p| p.0).collect();
        let align = align.max(tag_size);
        let (tag, tag_piece, niche) = if is_one {
            (Tag::None, None, self.best_niche(id, 0, &fields[0]).map(|n| n.1))
        } else {
            let most = if tag_size == 4 { u64::from(u32::MAX) } else { (1 << (tag_size * 8)) - 1 };
            let count = parts.len().max(1) as u64;
            let niche = (count <= most).then_some(Niche { at: 0, size: tag_size, is_ptr: false, free: (count, most) });
            (Tag::Number { size: tag_size }, Some(Piece { at: 0, size: tag_size, is_ptr: false }), niche)
        };
        self.finish(id, align_up(end, align), align, tag, tag_piece, fields, niche)
    }

    /// The layout with the variants in a niche of the largest one, if there is one and the other
    /// variants fit around it.
    fn with_niche(&self, id: usize, parts: &[Vec<Part>], align: u32) -> Option<EnumLayout> {
        if parts.len() < 2 {
            return None;
        }
        let bytes = |p: &Vec<Part>| p.iter().map(|p| p.size).fold(0, u32::saturating_add);
        let main = (0..parts.len()).max_by_key(|&v| (bytes(&parts[v]), Reverse(v)))?;
        let last = parts.len() - 1;
        let others = (usize::from(main == 0), if main == last { last - 1 } else { last });
        let count = (others.1 - others.0 + 1) as u64;

        let (field, _) = self.best_niche(id, main, &vec![0; parts[main].len()])?;
        let mut best: Option<EnumLayout> = None;
        for (at, end) in [pack_after(&parts[main], field), pack_before(&parts[main], field), pack(&parts[main], 0)] {
            let size = align_up(end, align);
            if best.as_ref().is_some_and(|b| b.size <= size) {
                continue;
            }
            let niche = self.niche_at(&self.mir.enums[id].variants[main].fields[field].1, at[field])?;
            let (first, left) = niche.take(count)?;
            // Before the niche, or after it.
            let around = |p: &Vec<Part>| {
                [(0, niche.at), (niche.at + niche.size, size)].into_iter().find_map(|(from, to)| {
                    let (at, end) = pack(p, from);
                    (p.is_empty() || end <= to).then_some(at)
                })
            };
            let fields: Option<Vec<Vec<u32>>> =
                (0..parts.len()).map(|v| if v == main { Some(at.clone()) } else { around(&parts[v]) }).collect();
            if let Some(fields) = fields {
                let Niche { at, size: tag_size, is_ptr, .. } = niche;
                let tag = Tag::Niche { at, size: tag_size, is_ptr, main, others, first };
                best = Some(self.finish(id, size, align, tag, Some(Piece { at, size: tag_size, is_ptr }), fields, left));
            }
        }
        best
    }

    /// The field of a variant whose niche has the most free values, and the niche.
    fn best_niche(&self, id: usize, variant: usize, at: &[u32]) -> Option<(usize, Niche)> {
        let fields = &self.mir.enums[id].variants[variant].fields;
        let niches = fields.iter().zip(at).enumerate().filter_map(|(i, ((_, t), &at))| Some((i, self.niche_at(t, at)?)));
        niches.max_by_key(|(i, n)| (n.count(), Reverse(*i)))
    }

    /// The values that `ty` never has, for a value of it at `at`. None in memory that others may
    /// write while somebody asks which variant it is.
    fn niche_at(&self, ty: &Ty, at: u32) -> Option<Niche> {
        let not_null = |at| Some(Niche { at, size: 8, is_ptr: true, free: (0, 0) });
        // No memory has more than `i64::MAX` bytes.
        let count = |at| Some(Niche { at, size: 8, is_ptr: false, free: (1 << 63, u64::MAX) });
        let best = |tys: &mut dyn Iterator<Item = &Ty>| {
            let niches = self.offsets(tys).into_iter().enumerate().filter_map(|(i, (t, o))| Some((i, self.niche_at(t, at + o)?)));
            niches.max_by_key(|(i, n)| (n.count(), Reverse(*i))).map(|n| n.1)
        };
        match ty {
            Ty::Bool => Some(Niche { at, size: 1, is_ptr: false, free: (2, 0xff) }),
            Ty::Char => Some(Niche { at, size: 4, is_ptr: false, free: (0x11_0000, 0xffff_ffff) }),
            // The pointer of an empty one may be null.
            Ty::Str => count(at + 8),
            Ty::BoxedFn { .. } => not_null(at),
            // The address of a place. One without bytes can be anywhere.
            Ty::CapturePtr { ty, .. } if self.has_size(ty) => not_null(at),
            Ty::Enum(id) => self.enum_layout(*id).niche.map(|n| Niche { at: at + n.at, ..n }),
            Ty::Closure(cid) => self.niche_at(&Ty::Struct(self.mir.closures[*cid].env_struct_id), at),
            Ty::Tuple(tys) => best(&mut tys.iter()),
            Ty::Struct(id) => {
                let s = &self.mir.structs[*id];
                let field = |name: &str| {
                    let i = s.fields.iter().position(|(n, _)| n == name)?;
                    Some(at + self.offsets(&mut s.fields.iter().map(|(_, t)| t))[i].1)
                };
                match s.lang {
                    _ if s.flags.interior => None,
                    Some(LangItem::Box | LangItem::Rc | LangItem::Arc) => not_null(field("ptr")?),
                    // An empty one has no memory, so its pointer is null. With elements of no size
                    // the capacity can be any number.
                    Some(LangItem::List | LangItem::Deque) => match &s.fields[0].1 {
                        Ty::Ptr(elem) if s.soa_elem.is_none() && self.has_size(elem) => count(field("cap")?),
                        _ => None,
                    },
                    Some(LangItem::Map) => count(field("cap")?),
                    _ => best(&mut s.fields.iter().map(|(_, t)| t)),
                }
            }
            _ => None,
        }
    }

    /// True if values of `ty` have at least one byte. It asks for no layout: `ty` may be behind a
    /// pointer in an enum whose layout is being made.
    fn has_size(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Struct(id) => self.mir.structs[*id].fields.iter().any(|(_, t)| self.has_size(t)),
            Ty::Closure(cid) => self.has_size(&Ty::Struct(self.mir.closures[*cid].env_struct_id)),
            Ty::Tuple(tys) => tys.iter().any(|t| self.has_size(t)),
            Ty::Array { elem, len } => *len > 0 && self.has_size(elem),
            _ => true,
        }
    }

    /// The offsets of the fields of a struct or tuple.
    fn offsets<'t>(&self, tys: &mut dyn Iterator<Item = &'t Ty>) -> Vec<(&'t Ty, u32)> {
        let mut end = 0;
        let place = |t| {
            let (size, align) = ty_abi_size_align(t, self);
            let at = align_up(end, align);
            end = at.saturating_add(size);
            (t, at)
        };
        tys.map(place).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        id: usize,
        size: u32,
        align: u32,
        tag: Tag,
        tag_piece: Option<Piece>,
        fields: Vec<Vec<u32>>,
        niche: Option<Niche>,
    ) -> EnumLayout {
        let mut leaves: Vec<Piece> = tag_piece.into_iter().collect();
        for (v, at) in self.mir.enums[id].variants.iter().zip(&fields) {
            v.fields.iter().zip(at).for_each(|((_, t), &at)| self.leaves(t, at, &mut leaves));
        }
        // A load is as aligned as the enum.
        let leaves = leaves.into_iter().flat_map(|l| {
            let size = l.size.min(align.min(MAX_PIECE));
            (0..l.size / size).map(move |i| Piece { at: l.at + i * size, size, ..l })
        });
        let mut leaves: Vec<Piece> = leaves.collect();
        leaves.sort_unstable();
        leaves.dedup();
        let tag_end = if matches!(tag, Tag::Number { .. }) { tag_piece.map_or(0, |p| p.size) } else { 0 };
        let chunk = align.clamp(8, MAX_PIECE);
        let mut pieces = Vec::new();
        let mut rest = leaves.as_slice();
        while let Some(l) = rest.first() {
            let at = l.at - l.at % chunk;
            let n = rest.partition_point(|l| l.at < at + chunk);
            if chunk > 8 && at > 0 {
                pieces.push(Piece { at, size: chunk, is_ptr: false });
            } else {
                join(&rest[..n], at, chunk, tag_end, align.min(4), &mut pieces);
            }
            rest = &rest[n..];
        }
        EnumLayout { size, align, tag, fields, pieces, niche }
    }

    /// The scalars of a value of `ty` at `at`. An array is made of words, as far as it is aligned.
    fn leaves(&self, ty: &Ty, at: u32, out: &mut Vec<Piece>) {
        let ptr = |at| Piece { at, size: 8, is_ptr: true };
        let int = |at, size| Piece { at, size, is_ptr: false };
        let mut fields_of = |tys: &mut dyn Iterator<Item = &Ty>| {
            self.offsets(tys).into_iter().for_each(|(t, o)| self.leaves(t, at + o, out));
        };
        match ty {
            // Nobody reads it.
            Ty::Unit | Ty::FnItem(_) | Ty::FnSig { .. } | Ty::Comptime(_) => {}
            Ty::Ptr(_) | Ty::CFn { .. } | Ty::CapturePtr { .. } => out.push(ptr(at)),
            Ty::Str | Ty::Slice(_) | Ty::SliceMut(_) => out.extend([ptr(at), int(at + 8, 8)]),
            Ty::BoxedFn { .. } => out.extend([ptr(at), ptr(at + 8), ptr(at + 16)]),
            Ty::Closure(cid) => self.leaves(&Ty::Struct(self.mir.closures[*cid].env_struct_id), at, out),
            Ty::Struct(id) => fields_of(&mut self.mir.structs[*id].fields.iter().map(|(_, t)| t)),
            Ty::Tuple(tys) => fields_of(&mut tys.iter()),
            Ty::Enum(id) => out.extend(self.enum_layout(*id).pieces.iter().map(|p| Piece { at: at + p.at, ..*p })),
            Ty::Array { elem, len: 1 } => self.leaves(elem, at, out),
            _ => {
                let (size, align) = ty_abi_size_align(ty, self);
                let is_array = matches!(ty, Ty::Array { .. });
                let most = if is_array { 8 } else { align.min(MAX_PIECE) };
                let mut from = at;
                while from < at + size {
                    let fits = |s: &u32| *s <= most && from.is_multiple_of(*s) && from + s <= at + size;
                    let piece = [64, 32, 16, 8, 4, 2, 1].into_iter().find(fits).expect("1 fits");
                    out.push(int(from, piece));
                    from += piece;
                }
            }
        }
    }
}

/// The pieces for the `size` bytes at `at`, where the variants have `leaves`. They are as large as the
/// leaves: a load of more than one store wrote waits for the stores. Only ones of at most `small`
/// bytes together become one.
fn join(leaves: &[Piece], at: u32, size: u32, tag_end: u32, small: u32, out: &mut Vec<Piece>) {
    if leaves.is_empty() {
        return;
    }
    let (low, high) = leaves.split_at(leaves.partition_point(|l| l.at < at + size / 2));
    let is_whole = leaves.iter().any(|l| l.size >= size);
    if is_whole || (size <= small && at >= tag_end && !low.is_empty() && !high.is_empty()) {
        let is_ptr = size == 8 && leaves.iter().all(|l| l.is_ptr);
        out.push(Piece { at, size, is_ptr });
        return;
    }
    join(low, at, size / 2, tag_end, small, out);
    join(high, at + size / 2, size / 2, tag_end, small, out);
}

impl<'a, 'ctx> Lowerer<'a, 'ctx> {
    fn byte_ptr(&self, ptr: PointerValue<'ctx>, at: u32, name: &str) -> Result<PointerValue<'ctx>, CodegenError> {
        if at == 0 {
            return Ok(ptr);
        }
        let at = self.ctx.i64_type().const_int(at.into(), false);
        // SAFETY: the offset is inside of the enum that `ptr` points to.
        unsafe { self.builder.build_in_bounds_gep(self.ctx.i8_type(), ptr, &[at], name).map_err(b_err) }
    }

    /// The address of a field of `variant` in the enum at `ptr`.
    pub(in crate::lower) fn enum_field_ptr(
        &self,
        enum_id: usize,
        variant: usize,
        field: usize,
        ptr: PointerValue<'ctx>,
    ) -> Result<PointerValue<'ctx>, CodegenError> {
        self.byte_ptr(ptr, self.layouts.enum_layout(enum_id).fields[variant][field], "vf")
    }

    /// Makes the enum at `ptr` one of `variant`, whose fields are written before or after.
    pub(in crate::lower) fn store_enum_variant(
        &self,
        enum_id: usize,
        variant: usize,
        ptr: PointerValue<'ctx>,
    ) -> Result<(), CodegenError> {
        let (at, size, is_ptr, value) = match self.layouts.enum_layout(enum_id).tag {
            Tag::None => return Ok(()),
            Tag::Number { size } => (0, size, false, variant as u64),
            Tag::Niche { main, .. } if main == variant => return Ok(()),
            Tag::Niche { at, size, is_ptr, others, first, .. } => (at, size, is_ptr, first + (variant - others.0) as u64),
        };
        let p = self.byte_ptr(ptr, at, "tag")?;
        if is_ptr {
            self.builder.build_store(p, self.ctx.ptr_type(AddressSpace::default()).const_null()).map_err(b_err)?;
        } else {
            self.builder.build_store(p, int_ty(self.ctx, size).const_int(value, false)).map_err(b_err)?;
        }
        Ok(())
    }

    /// The number of the variant that the enum at `ptr` has, as an `i32`.
    pub(in crate::lower) fn load_enum_variant(&self, enum_id: usize, ptr: PointerValue<'ctx>) -> Result<IntValue<'ctx>, CodegenError> {
        let b = self.builder;
        let i32_t = self.ctx.i32_type();
        let number = |v: usize| i32_t.const_int(v as u64, false);
        match self.layouts.enum_layout(enum_id).tag {
            Tag::None => Ok(i32_t.const_zero()),
            Tag::Number { size } => {
                let ty = int_ty(self.ctx, size);
                let tag = b.build_load(ty, ptr, "tag").map_err(b_err)?.into_int_value();
                let count = self.mir.enums[enum_id].variants.len() as u64;
                if let Some(load) = tag.as_instruction().filter(|_| count > 0 && count < 1 << (size * 8)) {
                    let range = [ty.const_zero().into(), ty.const_int(count, false).into()];
                    let _ = load.set_metadata(self.ctx.metadata_node(&range), self.ctx.get_kind_id("range"));
                }
                b.build_int_z_extend_or_bit_cast(tag, i32_t, "variant").map_err(b_err)
            }
            Tag::Niche { at, size, is_ptr, main, others, first } => {
                let p = self.byte_ptr(ptr, at, "tagp")?;
                if is_ptr {
                    let v = b.build_load(self.ctx.ptr_type(AddressSpace::default()), p, "tag").map_err(b_err)?;
                    let is_other = b.build_is_null(v.into_pointer_value(), "is.other").map_err(b_err)?;
                    let v = b.build_select(is_other, number(others.0), number(main), "variant").map_err(b_err)?;
                    return Ok(v.into_int_value());
                }
                let ty = int_ty(self.ctx, size);
                let v = b.build_load(ty, p, "tag").map_err(b_err)?.into_int_value();
                let first = ty.const_int(first, false);
                if others.0 == others.1 {
                    let is_other = b.build_int_compare(IntPredicate::EQ, v, first, "is.other").map_err(b_err)?;
                    let v = b.build_select(is_other, number(others.0), number(main), "variant").map_err(b_err)?;
                    return Ok(v.into_int_value());
                }
                let nth = b.build_int_sub(v, first, "nth").map_err(b_err)?;
                let count = ty.const_int((others.1 - others.0 + 1) as u64, false);
                let is_other = b.build_int_compare(IntPredicate::ULT, nth, count, "is.other").map_err(b_err)?;
                let nth = if size > 4 {
                    b.build_int_truncate(nth, i32_t, "nth").map_err(b_err)?
                } else {
                    b.build_int_z_extend_or_bit_cast(nth, i32_t, "nth").map_err(b_err)?
                };
                let other = b.build_int_add(nth, number(others.0), "other").map_err(b_err)?;
                Ok(b.build_select(is_other, other, number(main), "variant").map_err(b_err)?.into_int_value())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    /// The enums of a program, by their names in messages.
    fn layouts_of(src: &str) -> HashMap<String, EnumLayout> {
        let ast = ks_syntax::parse(src).expect("parse");
        let hir = ks_sema::check_module(&ast).expect("sema check");
        let mir = ks_mir::lower_and_verify(&hir).expect("MIR verify");
        let layouts = Layouts::new(&mir);
        (0..mir.enums.len()).map(|id| (mir.enums[id].shown.clone(), layouts.enum_layout(id).clone())).collect()
    }

    fn use_types(types: &str, names: &[&str]) -> HashMap<String, EnumLayout> {
        let params: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("a{i}: {n}")).collect();
        layouts_of(&format!("{types}\nfn f({}) {{}}\nfn main() {{}}\n", params.join(", ")))
    }

    #[allow(dead_code)]
    mod rust {
        pub enum Small { A, B(u8), C(u16) }
        pub enum Gaps { A(u8, u32, u16), B(u64) }
        pub enum Words { A(u32, u64, u8), B(u64, u64), C }
        pub enum Tree { Leaf(i64), Node(Box<Tree>, Box<Tree>), Named(String, Box<Tree>) }
        pub enum Many { Num(f64), Text(String), Pair(u32, u32), Flag(bool), Nothing }
        pub enum Two { A(String, u64), B(u64), C(u32) }
        pub struct Holds { pub on: bool, pub many: Many }
        pub enum Outer { One(Many), Other(u32), None }
        pub enum Wide { A(u128, u8), B }
        pub enum Alone { Only(u32, u8) }
    }

    const TYPES: &str = "
use std.rc.Rc
use std.sync.Arc
enum Small { A, B(u8), C(u16) }
enum Gaps { A(u8, u32, u16), B(u64) }
enum Words { A(u32, u64, u8), B(u64, u64), C }
enum Tree { Leaf(i64), Node(Box[Tree], Box[Tree]), Named(String, Box[Tree]) }
enum Many { Num(f64), Text(String), Pair(u32, u32), Flag(bool), Nothing }
enum Two { A(String, u64), B(u64), C(u32) }
type Holds { on: bool, many: Many }
enum Outer { One(Many), Other(u32), None }
enum Wide { A(u128, u8), B }
enum Alone { Only(u32, u8) }
";

    #[test]
    fn sizes_are_the_ones_of_rust() {
        use std::rc::Rc;
        use std::sync::Arc;
        macro_rules! same {
            ($($ks:literal: $rust:ty,)*) => { vec![$(($ks, size_of::<$rust>())),*] };
        }
        let same = same! {
            "Small": rust::Small, "Gaps": rust::Gaps, "Words": rust::Words, "Tree": rust::Tree, "Many": rust::Many,
            "Two": rust::Two, "Outer": rust::Outer, "Wide": rust::Wide, "Alone": rust::Alone,
            "Option[Holds]": Option<rust::Holds>, "Option[Many]": Option<rust::Many>, "Option[Outer]": Option<rust::Outer>,
            "Option[u8]": Option<u8>, "Option[u32]": Option<u32>, "Option[i64]": Option<i64>,
            "Option[bool]": Option<bool>, "Option[char]": Option<char>, "Option[Str]": Option<&str>,
            "Option[Option[bool]]": Option<Option<bool>>, "Option[Option[u32]]": Option<Option<u32>>,
            "Option[Box[i64]]": Option<Box<i64>>, "Option[Rc[i64]]": Option<Rc<i64>>, "Option[Arc[i64]]": Option<Arc<i64>>,
            "Option[String]": Option<String>, "Option[List[i64]]": Option<Vec<i64>>,
            "Option[(u32, String)]": Option<(u32, String)>, "Option[Option[String]]": Option<Option<String>>,
            "Result[u32, String]": Result<u32, String>, "Result[String, String]": Result<String, String>,
            "Result[bool, char]": Result<bool, char>, "Result[Box[i64], i64]": Result<Box<i64>, i64>,
        };
        let names: Vec<&str> = same.iter().map(|s| s.0).collect();
        let ours = use_types(TYPES, &names);
        let wrong: Vec<String> = (same.iter())
            .filter(|(name, rust)| ours[*name].size as usize != *rust)
            .map(|(name, rust)| format!("{name}: {} and not {rust}, {:?}", ours[*name].size, ours[*name].tag))
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Values that a type can have, or that another thread can write, say nothing about the variant.
    #[test]
    fn no_niche_without_proof() {
        let src = "
use std.cell.UnsafeCell
use std.rc.RcWeak
use std.sync.Mutex
type Empty {}
@soa type Point { x: f64, y: f64 }
";
        let names = [
            "Option[RcWeak[i64]]", "Option[Mutex[bool]]", "Option[UnsafeCell[bool]]", "Option[List[Empty]]", "Option[List[Point]]",
            "Option[u64]", "Option[f64]",
        ];
        let ours = use_types(src, &names);
        for name in names {
            assert_eq!(ours[name].tag, Tag::Number { size: 1 }, "{name}");
        }
    }

    #[test]
    fn llvm_agrees_on_sizes_and_alignments() {
        let names = [
            "Option[Array[u8, 32]]", "Option[Array[u8, 3]]", "Option[Array[u32, 5]]", "Result[Array[u16, 40], u8]", "Option[(u8, u8, u8, u8)]",
            "Option[(bool, bool, bool)]", "Option[Option[Option[bool]]]", "Option[Simd[f32, 8]]", "Result[Simd[f32, 8], (u8, i64)]",
            "Option[Aligned]", "Result[Aligned, (i64, i64, i64, u8)]", "Option[Array[Aligned, 2]]", "Option[i128]", "Many", "Outer",
        ];
        let types = format!("{TYPES}\n@align(64) type Aligned {{ x: f32, y: u8 }}");
        let params: Vec<String> = names.iter().enumerate().map(|(i, n)| format!("a{i}: {n}")).collect();
        let src = format!("{types}\nfn f({}) {{}}\nfn main() {{}}\n", params.join(", "));
        let mir = ks_mir::lower_and_verify(&ks_sema::check_module(&ks_syntax::parse(&src).expect("parse")).expect("check")).expect("MIR");
        // It checks all types.
        super::super::types::build_llvm_types(&Context::create(), &Layouts::new(&mir));
    }

    #[test]
    fn fields_and_tags_do_not_overlap() {
        let names = ["Small", "Gaps", "Words", "Tree", "Many", "Two", "Outer", "Wide", "Option[Outer]", "Result[Many, Two]"];
        let src = format!("{TYPES}\nfn f({}) {{}}\nfn main() {{}}\n", names.iter().enumerate().map(|(i, n)| format!("a{i}: {n}")).collect::<Vec<_>>().join(", "));
        let mir = ks_mir::lower_and_verify(&ks_sema::check_module(&ks_syntax::parse(&src).expect("parse")).expect("check")).expect("MIR");
        let layouts = Layouts::new(&mir);
        for (id, e) in mir.enums.iter().enumerate() {
            let l = layouts.enum_layout(id);
            for (v, variant) in e.variants.iter().enumerate() {
                let mut used = HashSet::new();
                let mut take = |at: u32, size: u32| assert!((at..at + size).all(|b| b < l.size && used.insert(b)), "{} {l:?}", e.shown);
                match l.tag {
                    Tag::Number { size } => take(0, size),
                    Tag::Niche { at, size, main, .. } if v != main => take(at, size),
                    _ => {}
                }
                for ((_, t), &at) in variant.fields.iter().zip(&l.fields[v]) {
                    let (size, align) = ty_abi_size_align(t, &layouts);
                    assert_eq!(at % align, 0, "{}", e.shown);
                    take(at, size);
                }
            }
        }
    }
}
