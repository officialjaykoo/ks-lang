// Which impls there are: for a type and a trait the impl, and for a declaration or type and a name the member. A lookup
// is one step in a hash map, however many impls a type or a trait has.
//
// An impl is for a type with all its arguments, so a type counts here only as its *head*: the row of a `type` or
// `enum`, or a number of its own for each built-in one. What the arguments have to fulfil is in the impl.
//
// `coherence.ks` fills the tables in the order of Rust, and only with impls that are right.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.ty.check_types
use check.ty.check_types.Item
use check.ty.check_types.Kind
use parse.tree.NONE

// The bit of heads that are no row. Behind it is the id of a type of `Pool` with a fixed one, or one of these.
comptime let BUILT_IN: u32 = 0x8000_0000
pub comptime let SLICE: u32 = 0x8000_0020
pub comptime let SLICE_MUT: u32 = 0x8000_0021
pub comptime let ARRAY: u32 = 0x8000_0022
// And the number of its parts.
comptime let TUPLE: u32 = 0x8000_0100

// Up to this number of parts, a tuple has the traits of `@derive` from `Eq` to `Clone`, if its parts have them.
comptime let MOST_PARTS: u32 = 12

// The head of a type, or `NONE` if no impl can be for it.
pub fn head_of(item: Item, count: usize) -> u32 {
    match item.kind {
        Kind.Declared => item.a,
        Kind.Slice => SLICE,
        Kind.SliceMut => SLICE_MUT,
        Kind.Array => ARRAY,
        Kind.Tuple => TUPLE + count.wrapping_to_u32(),
        Kind.Fixed => if item.a == check_types.UNIT || (item.a >= check_types.BOOL && item.a <= check_types.STR) { BUILT_IN | item.a } else { NONE },
        _ => NONE,
    }
}

pub fn head_of_fixed(ty: u32) -> u32 {
    BUILT_IN | ty
}

pub fn is_row(head: u32) -> bool {
    head & BUILT_IN == 0
}

// The id of `bool` to `Str`, for a head that is neither a row nor one of the others.
// The row of a head for which `is_row` holds.
pub fn row_of(head: u32) -> RowId {
    RowId(n: head)
}

pub fn fixed_of(head: u32) -> u32 {
    head ^ BUILT_IN
}

@derive(Copy)
type Link {
    row: RowId,
    next: u32,
}

@derive(Clone)
pub type Impls {
    // By trait and head: the row of the impl, or of the type if it derives the trait.
    of_traits: Map[u64, RowId],
    // The same for impls that may be wrong or not.
    open: Set[u64],
    // By the row of a trait or of an impl of one, or by the head of a type for its own impls, and by name: the first in
    // `links`. Only a type can have two of a name.
    members: Map[u64, u32],
    links: List[Link],
    // By name: the members of traits that have it.
    of_name: Map[u32, u32],
}

pub fn key(a: u32, b: u32) -> u64 {
    a.to_u64() << 32u64 | b.to_u64()
}

impl Impls {
    pub fn new() -> Impls {
        Impls(of_traits: Map.new(), open: Set.new(), members: Map.new(), links: List.new(), of_name: Map.new())
    }

    // Of two for the same trait and type, the first one stays.
    pub fn add_impl(inout self, of: RowId, head: u32, row: RowId) {
        if !self.of_traits.contains_key(key(of.n, head)) { let _ = self.of_traits.insert(key(of.n, head), move row) }
    }

    pub fn add_open(inout self, of: RowId, head: u32) {
        let _ = self.open.insert(key(of.n, head))
    }

    // Whether there may be an impl that `of_trait` does not find.
    pub fn is_open(self, of: RowId, head: u32) -> bool {
        !self.open.is_empty() && self.open.contains(key(of.n, head))
    }

    // The impl of a trait for a type, or `NO_ROW`. It is the row of the type itself if that derives the trait.
    pub fn of_trait(self, of: RowId, head: u32) -> RowId {
        self.of_traits.get(key(of.n, head)).unwrap_or(NO_ROW)
    }

    pub fn add_member(inout self, owner: u32, name: u32, row: RowId) {
        let next = self.members.insert(key(owner, name), self.links.len().wrapping_to_u32()).unwrap_or(NONE)
        self.links.push(Link(row: row, next: next))
    }

    // Also makes the member known by its name alone.
    pub fn add_trait_member(inout self, of: RowId, name: u32, row: RowId) {
        self.add_member(of.n, name, row)
        let next = self.of_name.insert(name, self.links.len().wrapping_to_u32()).unwrap_or(NONE)
        self.links.push(Link(row: row, next: next))
    }

    // The place in `links` of the last member with this name, or `NONE`; `next` has the others.
    pub fn first(self, owner: u32, name: u32) -> u32 {
        self.members.get(key(owner, name)).unwrap_or(NONE)
    }

    // The same for all members of traits with this name.
    pub fn first_of_traits(self, name: u32) -> u32 {
        self.of_name.get(name).unwrap_or(NONE)
    }

    pub fn row(self, link: u32) -> RowId {
        self.links[checked link.to_usize()].row
    }

    pub fn next(self, link: u32) -> u32 {
        self.links[checked link.to_usize()].next
    }

    // The member of a trait or of an impl of one, or `NO_ROW`.
    pub fn member(self, owner: u32, name: u32) -> RowId {
        let link = self.first(owner, name)
        if link == NONE { NO_ROW } else { self.row(link) }
    }
}

// Whether std has an impl of its trait with this name for tuples of so many parts. They have no row.
pub fn is_of_tuples(name: u32, head: u32) -> bool {
    head > TUPLE && head <= TUPLE + MOST_PARTS && ((name >= names.EQ && name < names.COPY) || names.is_data(name))
}

pub fn is_of_unit(name: u32, ty: u32) -> bool {
    ty == check_types.UNIT && names.is_data(name)
}

pub fn is_tuple(head: u32) -> bool {
    head >= TUPLE && head != NONE
}
