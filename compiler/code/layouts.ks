// Where the parts of each value are in memory, for all types of a program before the threads start: they only read it.
//
//     let layouts = Layouts.of(p, sources)
//
// Fields stand in the order of the source. Of an `enum`, the variant is either in a tag, which is the smallest integer that fits, with the fields
// packed behind it; or in values that a field of the largest variant never has (a niche, as in Rust).

use base.ids.RowId
use base.names
use check.decl.attributes
use check.decl.heads.Sources
use check.ty.check_types
use check.ty.check_types.Kind
use code.target
use mir.known
use mir.lower_program.Program
use parse.tree.NodeKind
use parse.tree.NONE

// An `enum` with more pieces gets the alignment of a word, so that a copy moves words. Only one with arrays or many fields of small numbers has
// so many.
comptime let MOST_SMALL: usize = 8

// How a value says which variant it has.
@derive(Copy, Eq)
pub enum TagKind {
    // The `enum` has one variant.
    None,
    // Its number, at the start.
    Number,
    // Variant `v` of `low..=high` has the value `first + (v - low)` in the integer at `at`. With any other value there it is `main`.
    Niche,
}

@derive(Copy)
pub type Tag {
    pub kind: TagKind,
    pub at: u32,
    pub size: u32,
    // Then the only value that a niche has is null.
    pub is_ptr: bool,
    pub main: u32,
    pub low: u32,
    pub high: u32,
    pub first: u64,
}

// A part of a value that a copy moves at once.
@derive(Copy, Eq)
pub type Piece {
    pub at: u32,
    pub size: u32,
    pub is_ptr: bool,
}

// An integer in a value that never has the values `low..=high`.
@derive(Copy)
type Niche {
    at: u32,
    size: u32,
    is_ptr: bool,
    low: u64,
    high: u64,
}

// For no field.
comptime let NO_FIELD: usize = 0xFFFF_FFFF_FFFF_FFFF

impl Niche {
    fn count(self) -> u64 {
        if self.high - self.low == 0xFFFF_FFFF_FFFF_FFFF { self.high } else { self.high - self.low + 1 }
    }
}

@derive(Copy)
pub type Layout {
    pub size: u32,
    pub align: u32,
    // The one that LLVM gives to its type, without `@align`.
    pub natural: u32,
    // How many numbers a copy moves, or some number above the most that is asked for.
    pub scalars: u32,
    // Of an `enum`: its number in `tags`, and its part of `pieces`.
    pub tag: u32,
    pub first_piece: u32,
    pub piece_count: u32,
}

pub type Layouts {
    // By type.
    pub all: List[Layout],
    // For each one in `Known.parts` where it is.
    pub offsets: List[u32],
    pub tags: List[Tag],
    // What another `enum` can take when this one is in it.
    niches: List[Option[Niche]],
    pub pieces: List[Piece],
    is_done: List[bool],
    // The program has functions with versions: see `versions.ks`.
    pub has_versions: bool,
}

// What the layout of a variant needs to know of a field.
@derive(Copy)
type Part {
    size: u32,
    align: u32,
}

// One way to lay out an `enum`.
type Try {
    size: u32,
    align: u32,
    tag: Tag,
    niche: Option[Niche],
    offsets: List[u32],
    pieces: List[Piece],
}

pub fn align_up(at: u32, align: u32) -> u32 {
    let rest = at % checked (if align == 0 { 1 } else { align })
    if rest == 0 { at } else { plus(at, align - rest) }
}

// The sum, or the largest number if that is too large: then `has_size` says so.
fn plus(a: u32, b: u32) -> u32 {
    let sum = a.wrapping_add(b)
    if sum < a { 0xFFFF_FFFF } else { sum }
}

// Puts the parts into the bytes from `start` on, but for `without`, and gives the end. The next one is always the one with the least padding, and of
// those the one with the largest alignment.
fn pack(parts: Slice[Part], start: u32, without: usize, inout offsets: List[u32]) -> u32 {
    offsets.clear()
    var is_left = List[bool].with_capacity(parts.len())
    for i in 0..parts.len() {
        offsets.push(0)
        is_left.push(i != without)
    }
    var end = start
    loop {
        var best = parts.len()
        for i in 0..parts.len() {
            if !is_left[checked i] { continue }
            if best == parts.len() {
                best = i
                continue
            }
            let (pad, least_pad) = (align_up(end, parts[i].align) - end, align_up(end, parts[checked best].align) - end)
            if pad < least_pad || (pad == least_pad && parts[i].align > parts[checked best].align) { best = i }
        }
        if best == parts.len() { return end }
        is_left[checked best] = false
        offsets[checked best] = align_up(end, parts[checked best].align)
        end = plus(offsets[checked best], parts[checked best].size)
    }
}

impl Layouts {
    pub fn of(p: Program, s: Sources) -> Layouts {
        let count = p.known.marks.len()
        let none = Layout(size: 0, align: 1, natural: 1, scalars: 0, tag: NONE, first_piece: 0, piece_count: 0)
        var made = Layouts(all: List[Layout].filled(count, none), offsets: List[u32].filled(p.known.parts.len(), 0), tags: List.new(), niches: List.new(), pieces: List.new(), is_done: List[bool].filled(count, false), has_versions: false)
        for ty in 0..count.wrapping_to_u32() {
            if !p.has(ty, known.HAS_PARAM | known.IS_UNKNOWN) && !p.checked_program.heads.is_value_id(ty) { let _ = made.layout(p, s, ty) }
        }
        made
    }

    pub fn size(self, ty: u32) -> u32 {
        self.all[checked ty.to_usize()].size
    }

    pub fn align(self, ty: u32) -> u32 {
        self.all[checked ty.to_usize()].align
    }

    // Where field `number` of a type is.
    pub fn offset(self, p: Program, ty: u32, number: u32) -> u32 {
        self.offsets[checked (p.known.first[checked ty.to_usize()] + number).to_usize()]
    }

    // The same for a field of a variant.
    pub fn offset_in(self, p: Program, ty: u32, variant: u32, number: u32) -> u32 {
        self.offset(p, ty, p.known.variants_of(ty)[checked variant.to_usize()].0 + number)
    }

    pub fn tag(self, ty: u32) -> Tag {
        self.tags[checked self.all[checked ty.to_usize()].tag.to_usize()]
    }

    // Whether a function gets it as a pointer, also without `inout`.
    pub fn goes_by_pointer(self, p: Program, ty: u32) -> bool {
        if p.has(ty, known.IS_AGGREGATE) { return true }
        let kind = p.checked_program.heads.pool.item(ty).kind
        self.has_versions && (kind == Kind.Simd || kind == Kind.Mask)
    }

    // Whether a function gives it by memory of the caller.
    pub fn is_returned_in_memory(self, p: Program, ty: u32) -> bool {
        let of = self.all[checked ty.to_usize()]
        if !p.has(ty, known.IS_AGGREGATE) { return self.goes_by_pointer(p, ty) }
        (of.size > target.MOST_RETURNED || of.scalars > target.MOST_RETURNED_NUMBERS)
    }

    // No value contains itself (E0061), so this ends.
    fn layout(inout self, p: Program, s: Sources, ty: u32) -> Layout {
        let at = ty.to_usize()
        if self.is_done[checked at] { return self.all[checked at] }
        let h = p.checked_program.heads.pool.item(ty)
        let made = match h.kind {
            Kind.Fixed => fixed(ty),
            Kind.Ptr => plain(8, 8),
            Kind.CFnType => plain(8, 8),
            Kind.LetPlace => plain(8, 8),
            Kind.InoutPlace => plain(8, 8),
            Kind.Slice => view(),
            Kind.SliceMut => view(),
            Kind.BoxedFn => Layout(size: 24, align: 8, natural: 8, scalars: 3, tag: NONE, first_piece: 0, piece_count: 0),
            Kind.Array => {
                let of = self.layout(p, s, h.a)
                let count = length_of(p, h.b)
                Layout(size: times(of.size, count), align: of.align, natural: of.natural, scalars: times(of.scalars, count), tag: NONE, first_piece: 0, piece_count: 0)
            }
            Kind.Simd => lanes(times(self.layout(p, s, h.a).size, length_of(p, h.b))),
            Kind.Mask => lanes(length_of(p, h.b)),
            Kind.Declared => {
                if p.checked_program.heads.decls.rows[checked h.row()].kind == NodeKind.Enum {
                    self.lay_out(p, s, ty)
                } else if p.checked_program.heads.has_attribute(s, h.row(), names.UNION) {
                    self.of_union(p, s, ty, declared_align(p, s, h.row()))
                } else {
                    self.of_fields(p, s, ty, declared_align(p, s, h.row()))
                }
            }
            Kind.Tuple => self.of_fields(p, s, ty, 1),
            Kind.Closure => self.of_fields(p, s, ty, 1),
            _ => plain(1, 1),
        }
        self.all[checked at] = made
        self.is_done[checked at] = true
        made
    }

    fn of_fields(inout self, p: Program, s: Sources, ty: u32, least_align: u32) -> Layout {
        var made = Layout(size: 0, align: least_align, natural: 1, scalars: 0, tag: NONE, first_piece: 0, piece_count: 0)
        let first = p.known.first[checked ty.to_usize()].to_usize()
        for (i, part) in p.known.fields(ty).iter().enumerate() {
            let of = self.layout(p, s, part)
            made.align = made.align.max(of.align)
            made.natural = made.natural.max(of.natural)
            made.scalars = plus(made.scalars, of.scalars)
            let at = align_up(made.size, of.align)
            self.offsets[checked first + i] = at
            made.size = plus(at, of.size)
        }
        made.size = align_up(made.size, made.align)
        made
    }

    fn of_union(inout self, p: Program, s: Sources, ty: u32, least_align: u32) -> Layout {
        var made = Layout(size: 0, align: least_align, natural: 1, scalars: 1, tag: NONE, first_piece: 0, piece_count: 0)
        let first = p.known.first[checked ty.to_usize()].to_usize()
        for (i, part) in p.known.fields(ty).iter().enumerate() {
            let of = self.layout(p, s, part)
            made.align = made.align.max(of.align)
            made.natural = made.natural.max(of.natural)
            made.size = made.size.max(of.size)
            made.scalars = made.scalars.max(of.scalars)
            self.offsets[checked first + i] = 0
        }
        made.size = align_up(made.size, made.align)
        made
    }

    fn lay_out(inout self, p: Program, s: Sources, ty: u32) -> Layout {
        var parts = List[Part].new()
        var align = 1u32
        for field in p.known.fields(ty) {
            let of = self.layout(p, s, field)
            parts.push(Part(size: of.size, align: of.align.max(of.natural)))
            align = align.max(of.align.max(of.natural))
        }
        var best = self.best(p, ty, parts[..], align)
        if align < 8 && best.pieces.len() > MOST_SMALL { best = self.best(p, ty, parts[..], 8) }
        let first = p.known.first[checked ty.to_usize()].to_usize()
        for (i, at) in best.offsets.iter().enumerate() { self.offsets[checked first + i] = at }
        let count = best.pieces.len().wrapping_to_u32()
        let made = Layout(size: best.size, align: best.align, natural: best.align, scalars: count, tag: self.tags.len().wrapping_to_u32(), first_piece: self.pieces.len().wrapping_to_u32(), piece_count: count)
        self.pieces.extend_from_slice(best.pieces[..])
        self.tags.push(move best.tag)
        self.niches.push(move best.niche)
        made
    }

    fn best(self, p: Program, ty: u32, parts: Slice[Part], align: u32) -> Try {
        let numbered = self.with_number(p, ty, parts, align)
        match self.with_niche(p, ty, parts, align) {
            Some(other) => if other.size < numbered.size { other } else { numbered },
            None => numbered,
        }
    }

    fn with_number(self, p: Program, ty: u32, parts: Slice[Part], least_align: u32) -> Try {
        let variants = p.known.variants_of(ty)
        let is_one = variants.len() == 1 && parts.iter().any(fn(part) => part.size > 0)
        let size = if is_one { 0u32 } else if variants.len() <= 256 { 1 } else if variants.len() <= 65536 { 2 } else { 4 }
        var offsets = List[u32].filled(parts.len(), 0)
        var end = size
        var at = List[u32].new()
        for of in variants {
            let first = of.0.to_usize()
            end = end.max(pack(parts[checked first..first + of.1.to_usize()], size, NO_FIELD, &at))
            for (i, offset) in at.iter().enumerate() { offsets[checked first + i] = offset }
        }
        let align = least_align.max(size)
        var made = Try(size: align_up(end, align), align: align, tag: Tag(kind: TagKind.None, at: 0, size: 0, is_ptr: false, main: 0, low: 0, high: 0, first: 0), niche: None, offsets: move offsets, pieces: List.new())
        if is_one {
            match self.best_niche(p, ty, 0, made.offsets[..]) {
                Some(found) => { made.niche = Some(found.1) }
                None => {}
            }
        } else {
            made.tag.kind = TagKind.Number
            made.tag.size = size
            let most = if size == 4 { 0xFFFF_FFFFu64 } else { (1u64 << (size * 8).to_u64()) - 1 }
            let count = if variants.is_empty() { 1u64 } else { variants.len().to_u64() }
            if count <= most { made.niche = Some(Niche(at: 0, size: size, is_ptr: false, low: count, high: most)) }
        }
        self.finish(p, ty, &made)
        made
    }

    // The layout with the variants in a niche of the largest one, if there is one and the other variants fit around it.
    fn with_niche(self, p: Program, ty: u32, parts: Slice[Part], align: u32) -> Option[Try] {
        let variants = p.known.variants_of(ty)
        if variants.len() < 2 { return None }
        var (main, most) = (0usize, 0u32)
        for (v, of) in variants.iter().enumerate() {
            var bytes = 0u32
            for i in of.0..of.0 + of.1 { bytes = plus(bytes, parts[checked i.to_usize()].size) }
            if bytes > most {
                most = bytes
                main = v
            }
        }
        let last = variants.len() - 1
        let low = if main == 0 { 1usize } else { 0 }
        let high = if main == last { last - 1 } else { last }
        let count = (high - low + 1).to_u64()
        let first = variants[checked main].0.to_usize()
        let mine = parts[checked first..first + variants[checked main].1.to_usize()]
        let nowhere = List[u32].filled(parts.len(), 0)
        let is_opt_ptr = p.checked_program.heads.is_c_option_ptr(ty)
        let field = if is_opt_ptr {
            0usize
        } else {
            match self.best_niche(p, ty, main, nowhere[..]) {
                Some(found) => found.0,
                None => return None,
            }
        }
        var best: Option[Try] = None
        var at = List[u32].new()
        for way in 0..3 {
            var end = 0u32
            if way == 0 { end = pack(mine, mine[checked field].size, field, &at) }
            if way == 1 {
                end = pack(mine, 0, field, &at)
                at[checked field] = align_up(end, mine[checked field].align)
                end = plus(at[checked field], mine[checked field].size)
            }
            if way == 2 { end = pack(mine, 0, NO_FIELD, &at) }
            let size = align_up(end, align)
            let is_better = match best {
                Some(known) => size < known.size,
                None => true,
            }
            if !is_better { continue }
            let niche = if is_opt_ptr {
                Niche(at: at[checked field], size: 8, is_ptr: true, low: 0, high: 0)
            } else {
                match self.niche_at(p, p.known.fields(ty)[checked first + field], at[checked field]) {
                    Some(found) => found,
                    None => return None,
                }
            }
            if count > niche.count() { return None }
            // From the end if it has 8 bytes: `-1` fits into an instruction, and `1 << 63` does not.
            let from_end = niche.size == 8 && !niche.is_ptr
            let taken = if from_end { niche.high - (count - 1) } else { niche.low }
            var left: Option[Niche] = None
            if count < niche.count() {
                left = Some(if from_end { Niche(at: niche.at, size: niche.size, is_ptr: false, low: niche.low, high: niche.high - count) } else { Niche(at: niche.at, size: niche.size, is_ptr: niche.is_ptr, low: niche.low + count, high: niche.high) })
            }
            var offsets = List[u32].filled(parts.len(), 0)
            for (i, offset) in at.iter().enumerate() { offsets[checked first + i] = offset }
            var fits = true
            var other = List[u32].new()
            for (v, of) in variants.iter().enumerate() {
                if v == main { continue }
                let its = parts[checked of.0.to_usize()..(of.0 + of.1).to_usize()]
                // Before the niche, or after it.
                if pack(its, 0, NO_FIELD, &other) > niche.at && !its.is_empty() && pack(its, niche.at + niche.size, NO_FIELD, &other) > size { fits = false }
                for (i, offset) in other.iter().enumerate() { offsets[checked of.0.to_usize() + i] = offset }
            }
            if !fits { continue }
            var made = Try(size: size, align: align, tag: Tag(kind: TagKind.Niche, at: niche.at, size: niche.size, is_ptr: niche.is_ptr, main: main.wrapping_to_u32(), low: low.wrapping_to_u32(), high: high.wrapping_to_u32(), first: taken), niche: left, offsets: move offsets, pieces: List.new())
            self.finish(p, ty, &made)
            best = Some(move made)
        }
        best
    }

    // The field of a variant whose niche has the most free values, and the niche. `offsets` has those of all fields of the type.
    fn best_niche(self, p: Program, ty: u32, variant: usize, offsets: Slice[u32]) -> Option[(usize, Niche)] {
        let of = p.known.variants_of(ty)[checked variant]
        var best: Option[(usize, Niche)] = None
        for i in 0..of.1.to_usize() {
            let at = of.0.to_usize() + i
            match self.niche_at(p, p.known.fields(ty)[checked at], offsets[checked at]) {
                Some(found) => {
                    let is_better = match best {
                        Some(known) => found.count() > known.1.count(),
                        None => true,
                    }
                    if is_better { best = Some((i, found)) }
                }
                None => {}
            }
        }
        best
    }

    // The values that a type never has, for a value of it at `at`. None in memory that others may write while somebody asks which variant it is.
    fn niche_at(self, p: Program, ty: u32, at: u32) -> Option[Niche] {
        let h = p.checked_program.heads.pool.item(ty)
        if ty == check_types.BOOL { return Some(Niche(at: at, size: 1, is_ptr: false, low: 2, high: 0xFF)) }
        if ty == check_types.CHAR { return Some(Niche(at: at, size: 4, is_ptr: false, low: 0x11_0000, high: 0xFFFF_FFFF)) }
        // The pointer of an empty one may be null.
        if ty == check_types.STR { return a_count(at + 8) }
        if h.kind == Kind.BoxedFn || h.kind == Kind.CFnType { return not_null(at) }
        // The address of a place. One without bytes can be anywhere.
        if h.kind == Kind.LetPlace || h.kind == Kind.InoutPlace { return if has_size(p, h.a) { not_null(at) } else { None } }
        if h.kind != Kind.Declared && h.kind != Kind.Closure && h.kind != Kind.Tuple { return None }
        let of = self.all[checked ty.to_usize()]
        if of.tag != NONE {
            return match self.niches[checked of.tag.to_usize()] {
                Some(found) => Some(Niche(at: at + found.at, size: found.size, is_ptr: found.is_ptr, low: found.low, high: found.high)),
                None => None,
            }
        }
        if h.kind == Kind.Declared {
            let is_list = h.row() == p.checked_program.heads.decls.std_item(names.LIST)
            if h.row() == p.checked_program.heads.decls.std_item(names.UNSAFE_CELL) { return None }
            if h.row() == p.checked_program.heads.decls.std_item(names.BOX) || h.row() == p.checked_program.heads.decls.std_item(names.RC) || h.row() == p.checked_program.heads.decls.std_item(names.ARC) { return not_null(at) }
            // An empty one has no memory, so its pointer is null. With elements of no size the capacity can be any number. It is the last field of all.
            if is_list || h.row() == p.checked_program.heads.decls.std_item(names.DEQUE) {
                if p.has(ty, known.HAS_COLUMNS) || !has_size(p, p.checked_program.heads.pool.item(p.known.fields(ty)[checked 0]).a) { return None }
                return a_count(at + of.size - 8)
            }
            if h.row() == p.checked_program.heads.decls.std_item(names.MAP) { return a_count(at + of.size - 8) }
        }
        var best: Option[Niche] = None
        for (i, part) in p.known.fields(ty).iter().enumerate() {
            match self.niche_at(p, part, at + self.offset(p, ty, i.wrapping_to_u32())) {
                Some(found) => {
                    let is_better = match best {
                        Some(known) => found.count() > known.count(),
                        None => true,
                    }
                    if is_better { best = Some(found) }
                }
                None => {}
            }
        }
        best
    }

    // Finds the pieces.
    fn finish(self, p: Program, ty: u32, inout made: Try) {
        var leaves = List[Piece].new()
        if made.tag.kind != TagKind.None { leaves.push(Piece(at: made.tag.at, size: made.tag.size, is_ptr: made.tag.is_ptr)) }
        for (i, part) in p.known.fields(ty).iter().enumerate() { self.find_leaves(p, part, made.offsets[checked i], &leaves) }
        // A load is as aligned as the `enum`.
        let most = made.align.min(target.MOST_COPIED)
        var all = List[Piece].new()
        for leaf in leaves {
            let size = leaf.size.min(most)
            for i in 0..leaf.size / checked size { all.push(Piece(at: leaf.at + i * size, size: size, is_ptr: leaf.is_ptr)) }
        }
        all.sort_by(fn(a, b) => if a.at != b.at { a.at < b.at } else if a.size != b.size { a.size < b.size } else { !a.is_ptr && b.is_ptr })
        var sorted = List[Piece].new()
        for leaf in all { if sorted.is_empty() || sorted[checked sorted.len() - 1] != leaf { sorted.push(move leaf) } }
        let tag_end = if made.tag.kind == TagKind.Number { made.tag.size } else { 0 }
        let chunk = most.max(8)
        var i = 0usize
        while i < sorted.len() {
            let at = sorted[i].at - sorted[i].at % checked chunk
            var end = i
            while end < sorted.len() && sorted[end].at < at + chunk { end += 1 }
            if chunk > 8 && at > 0 { made.pieces.push(Piece(at: at, size: chunk, is_ptr: false)) } else { join(sorted[checked i..end], at, chunk, tag_end, made.align.min(4), &made.pieces) }
            i = end
        }
    }

    // The numbers of a value. An array is made of words, as far as it is aligned.
    pub fn find_leaves(self, p: Program, ty: u32, at: u32, inout to: List[Piece]) {
        let h = p.checked_program.heads.pool.item(ty)
        let of = self.all[checked ty.to_usize()]
        // Nobody reads it.
        if ty == check_types.UNIT || h.kind == Kind.FnItem || h.kind == Kind.FnType { return }
        if h.kind == Kind.Ptr || h.kind == Kind.CFnType || h.kind == Kind.LetPlace || h.kind == Kind.InoutPlace {
            to.push(Piece(at: at, size: 8, is_ptr: true))
            return
        }
        if ty == check_types.STR || h.kind == Kind.Slice || h.kind == Kind.SliceMut || h.kind == Kind.BoxedFn {
            for i in 0..of.size / 8 { to.push(Piece(at: at + i * 8, size: 8, is_ptr: i == 0 || h.kind == Kind.BoxedFn)) }
            return
        }
        if of.tag != NONE {
            for i in of.first_piece..of.first_piece + of.piece_count {
                let piece = self.pieces[checked i.to_usize()]
                to.push(Piece(at: at + piece.at, size: piece.size, is_ptr: piece.is_ptr))
            }
            return
        }
        if h.kind == Kind.Closure || h.kind == Kind.Tuple || h.kind == Kind.Declared {
            for (i, part) in p.known.fields(ty).iter().enumerate() { self.find_leaves(p, part, at + self.offset(p, ty, i.wrapping_to_u32()), &to) }
            return
        }
        if h.kind == Kind.Array && length_of(p, h.b) == 1 {
            self.find_leaves(p, h.a, at, &to)
            return
        }
        let most = if h.kind == Kind.Array { 8u32 } else { of.align.min(target.MOST_COPIED) }
        var from = at
        while from < at + of.size {
            var piece = 64u32
            while piece > 1 && (piece > most || from % checked piece != 0 || from + piece > at + of.size) { piece /= 2 }
            to.push(Piece(at: from, size: piece, is_ptr: false))
            from += piece
        }
    }
}

// The pieces for the `size` bytes at `at`, where the variants have `leaves`. They are as large as the leaves: a load of more than one store wrote
// waits for the stores. Only ones of at most `small` bytes together become one.
fn join(leaves: Slice[Piece], at: u32, size: u32, tag_end: u32, small: u32, inout to: List[Piece]) {
    if leaves.is_empty() { return }
    var half = 0usize
    while half < leaves.len() && leaves[half].at < at + size / 2 { half += 1 }
    let is_whole = leaves.iter().any(fn(leaf) => leaf.size >= size)
    if is_whole || (size <= small && at >= tag_end && half > 0 && half < leaves.len()) {
        to.push(Piece(at: at, size: size, is_ptr: size == 8 && leaves.iter().all(fn(leaf) => leaf.is_ptr)))
        return
    }
    join(leaves[checked 0..half], at, size / 2, tag_end, small, &to)
    join(leaves[checked half..], at + size / 2, size / 2, tag_end, small, &to)
}

fn not_null(at: u32) -> Option[Niche] {
    Some(Niche(at: at, size: 8, is_ptr: true, low: 0, high: 0))
}

// No memory has more than `i64::MAX` bytes.
fn a_count(at: u32) -> Option[Niche] {
    Some(Niche(at: at, size: 8, is_ptr: false, low: 0x8000_0000_0000_0000, high: 0xFFFF_FFFF_FFFF_FFFF))
}

// Whether values of the type have at least one byte. It asks for no layout: the type may be behind a pointer in an `enum` whose layout is made now.
pub fn has_size(p: Program, ty: u32) -> bool {
    let h = p.checked_program.heads.pool.item(ty)
    if h.kind == Kind.Array { return length_of(p, h.b) > 0 && has_size(p, h.a) }
    if h.kind != Kind.Declared && h.kind != Kind.Closure && h.kind != Kind.Tuple { return true }
    if h.kind == Kind.Declared && p.checked_program.heads.decls.rows[checked h.row()].kind == NodeKind.Enum { return true }
    p.known.fields(ty).iter().any(fn(part) => has_size(p, part))
}

// The number of elements of an array, or of lanes.
pub fn length_of(p: Program, value: u32) -> u32 {
    p.checked_program.heads.pool.int_bits(p.checked_program.heads.pool.item(value)).wrapping_to_u32()
}

fn times(size: u32, count: u32) -> u32 {
    let all = size.to_u64() * count.to_u64()
    if all > 0xFFFF_FFFF { 0xFFFF_FFFF } else { all.wrapping_to_u32() }
}

fn plain(size: u32, align: u32) -> Layout {
    Layout(size: size, align: align, natural: align, scalars: 1, tag: NONE, first_piece: 0, piece_count: 0)
}

fn view() -> Layout {
    Layout(size: 16, align: 8, natural: 8, scalars: 2, tag: NONE, first_piece: 0, piece_count: 0)
}

fn lanes(size: u32) -> Layout {
    plain(size, size.min(64))
}

// Of `bool`, `char`, the integers with and without a sign, `f32` and `f64`.
comptime let SIZES: Array[u32, 16] = [1, 4, 1, 2, 4, 8, 16, 8, 1, 2, 4, 8, 16, 8, 4, 8]

fn fixed(ty: u32) -> Layout {
    if ty == check_types.STR { return view() }
    // From `bool` on, in the order of the numbers.
    let size = if ty < check_types.BOOL || ty > check_types.F64 { 1u32 } else { SIZES[checked (ty - check_types.BOOL).to_usize()] }
    plain(size, size)
}

fn declared_align(p: Program, s: Sources, row: RowId) -> u32 {
    let attr = p.checked_program.heads.attribute(s, row, names.ALIGN)
    if attr == NONE { return 1 }
    let at = p.checked_program.heads.spot(s, row)
    attributes.align_of(s.file(at.which), at.part, s.file(at.which).tree.node(at.part, attr)).unwrap_or(1).wrapping_to_u32()
}
