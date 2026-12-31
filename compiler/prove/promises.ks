// What std promises about lengths, and `min` and `max` about numbers. A summary says that a call may change the length of a list, and this says to what. It is by the name of a
// method, and only for those of std that no trait asks for, and `clone` of a `String`.

use base.ids.NO_ROW
use base.names
use base.names.Names
use check.decls
use check.types.Kind
use check.heads.Sources
use mir.form.Op
use mir.program.Program
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy, Eq, Show)
pub enum Effect {
    Unknown,
    // The result is as long as the list, which stays as it is.
    View,
    // The result is empty.
    Empty,
    // The result is as long as the first argument says.
    Filled,
    // The list gets one more element.
    Push,
    // The text gets a character: one to four bytes.
    PushChar,
    // It gets as many bytes as the second argument has.
    PushText,
    // It gets as short as the second argument says, or stays as it is.
    Truncate,
    // The list, which is not empty, gets one element less.
    Remove,
    // The list gets one element less, if it has any.
    Pop,
    // The list stays as long as it is.
    Keep,
    // The list is empty afterwards.
    Clear,
    // The result is the smaller of two whole numbers, or the larger.
    Smaller,
    Larger,
}

// Which length the result is.
@derive(Copy, Eq, Show)
pub enum Measure {
    No,
    // That of the argument.
    Whole,
    // That of the list in it: its first field.
    Inner,
    // The number in the field `len` of a `Deque`.
    Count,
}

// The number of that field.
pub comptime let DEQUE_LEN: u32 = 2

@derive(Copy)
pub type Promise {
    pub effect: Effect,
    pub measure: Measure,
    // It only says whether that is zero.
    pub is_empty: bool,
    // The operator that the method is, or `Op.Use`.
    pub op: Op,
}

pub comptime let NO_PROMISE: Promise = Promise(effect: Effect.Unknown, measure: Measure.No, is_empty: false, op: Op.Use)

pub type Promises {
    // By the row of the method.
    all: Map[u32, Promise],
    // The method of the trait `Clone`.
    clone: u32,
}

// Whether the list may get longer or shorter by this, and whether it is longer.
pub fn resizes(effect: Effect) -> (bool, bool) {
    let is_longer = effect == Effect.Push || effect == Effect.PushChar || effect == Effect.PushText
    (is_longer || effect == Effect.Remove || effect == Effect.Pop || effect == Effect.Truncate, is_longer)
}

impl Promises {
    pub fn empty() -> Promises {
        Promises(all: Map.new(), clone: NONE)
    }

    // All of std: one for all programs would do, but the numbers of the rows are those of the program.
    pub fn of(p: Program, s: Sources, all: Names) -> Promises {
        var made = Promises(all: Map.new(), clone: NONE)
        let of_clone = p.checked_program.heads.decls.std_item(names.CLONE)
        for (id, row) in p.checked_program.heads.decls.rows.iter().enumerate() {
            if row.kind != NodeKind.Fn || row.owner == NO_ROW || p.checked_program.heads.decls.module(row) != decls.STD { continue }
            if row.owner == of_clone && all.name(row.name) == "clone" { made.clone = id.wrapping_to_u32() }
            let owner = p.checked_program.heads.decls.rows[checked row.owner]
            if owner.kind != NodeKind.Impl { continue }
            let at = p.checked_program.heads.spot(s, row.owner)
            // Its trait.
            if s.file(at.which).tree.number(at.part, at.decl.b + 1) != names.NO_NAME { continue }
            match promise(all.name(owner.name), all.name(row.name)) {
                Some(promise) => { let _ = made.all.insert(id.wrapping_to_u32(), move promise) }
                None => {}
            }
        }
        made
    }

    // For a function with its types.
    pub fn get(self, p: Program, id: u32) -> Promise {
        let item = p.checked_program.heads.pool.item(id)
        if item.a == self.clone {
            let of = p.checked_program.heads.pool.item(p.checked_program.heads.pool.list(item)[checked 0])
            return if of.kind == Kind.Declared && of.row() == p.checked_program.heads.decls.std_item(names.STRING) { Promise(effect: Effect.View, measure: Measure.No, is_empty: false, op: Op.Use) } else { NO_PROMISE }
        }
        self.all.get(item.a).unwrap_or(NO_PROMISE)
    }
}

comptime let OF_LIST: Array[(Str, Effect), 19] = [
    ("as_slice", Effect.View), ("as_slice_mut", Effect.View),
    ("new", Effect.Empty), ("with_capacity", Effect.Empty),
    ("filled", Effect.Filled),
    ("push", Effect.Push), ("insert", Effect.Push),
    ("remove", Effect.Remove), ("swap_remove", Effect.Remove),
    ("pop", Effect.Pop),
    ("set", Effect.Keep), ("swap", Effect.Keep), ("reverse", Effect.Keep), ("sort", Effect.Keep), ("sort_unstable", Effect.Keep), ("sort_by", Effect.Keep), ("sort_unstable_by", Effect.Keep), ("sort_by_key", Effect.Keep),
    ("clear", Effect.Clear),
]

// About the bytes.
comptime let OF_TEXT: Array[(Str, Effect), 10] = [
    ("as_str", Effect.View), ("as_bytes", Effect.View), ("to_string", Effect.View), ("from_str", Effect.View),
    ("new", Effect.Empty), ("with_capacity", Effect.Empty),
    ("push", Effect.PushChar), ("push_str", Effect.PushText), ("truncate", Effect.Truncate),
    ("clear", Effect.Clear),
]

comptime let OF_DEQUE: Array[(Str, Effect), 8] = [
    ("new", Effect.Empty), ("with_capacity", Effect.Empty),
    ("push_back", Effect.Push), ("push_front", Effect.Push),
    ("pop_back", Effect.Pop), ("pop_front", Effect.Pop),
    ("reserve", Effect.Keep),
    ("clear", Effect.Clear),
]

fn find(all: Slice[(Str, Effect)], name: Str) -> Effect {
    for (known, effect) in all.iter() { if known == name { return effect } }
    Effect.Unknown
}

comptime let INTEGERS: Array[Str, 10] = ["i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize"]

fn promise(of: Str, name: Str) -> Option[Promise] {
    if (name == "min" || name == "max") && INTEGERS[..].contains(of) {
        return Some(Promise(effect: if name == "min" { Effect.Smaller } else { Effect.Larger }, measure: Measure.No, is_empty: false, op: Op.Use))
    }
    if of == "u64" {
        let op = if name == "shl" { Op.Shl } else if name == "shr" { Op.Shr } else if name == "bit_and" { Op.BitAnd } else { Op.Use }
        return if op == Op.Use { None } else { Some(Promise(effect: Effect.Unknown, measure: Measure.No, is_empty: false, op: op)) }
    }
    let measure = if of == "List" || of == "Slice" || of == "SliceMut" || of == "Str" { Measure.Whole } else if of == "Bytes" || of == "String" || of == "Table" { Measure.Inner } else if of == "Deque" { Measure.Count } else { Measure.No }
    if measure == Measure.No { return None }
    let is_text = of == "Str" || of == "String"
    var effect = if is_text { find(OF_TEXT[..], name) } else if of == "Deque" { find(OF_DEQUE[..], name) } else { find(OF_LIST[..], name) }
    // A method cannot replace the view that it is called on.
    if (of == "Slice" || of == "SliceMut") && effect != Effect.Keep { effect = Effect.Unknown }
    let is_len = name == "is_empty" || (if is_text { name == "byte_len" } else { name == "len" })
    if !is_len && effect == Effect.Unknown { return None }
    Some(Promise(effect: effect, measure: if is_len { measure } else { Measure.No }, is_empty: name == "is_empty", op: Op.Use))
}
