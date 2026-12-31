// What std promises about lengths, and `min` and `max` about numbers. A summary says that a call may change the length of a list, and this says to what. It is by the name of a
// method, and only for those of std that no trait asks for, and `clone` of a `String`.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.decls
use check.types.Kind
use check.heads.Sources
use mir.form.Op
use mir.program.Program
use parse.files.File
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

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
    // Splits a view into `(a, b)` at `mid`: `a.len() == mid`, `b.len() == self.len() - mid`.
    Split,
    // The result is the smaller of two whole numbers, or the larger.
    Smaller,
    Larger,
}

// A bound that a std function states about the index inside `Some(...)` of its `Option` result.
@derive(Copy, Eq, Show)
pub enum Bound {
    None,
    // `value + bound_arg <= self.len()`
    Const,
    // `value + arg[bound_arg].len() <= self.len()`
    ParamLen,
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
    // Bound on the index inside `Some(...)`, stated by `__some_within` in std.
    pub bound: Bound,
    pub bound_arg: u32,
}

pub comptime let NO_PROMISE: Promise = Promise(effect: Effect.Unknown, measure: Measure.No, is_empty: false, op: Op.Use, bound: Bound.None, bound_arg: 0)

pub type Promises {
    // By the row of the method.
    all: Map[u32, Promise],
    // The method of the trait `Clone`.
    clone: u32,
    // The method `next` of the trait `Iter`, and bounds by implementing type name.
    iter_next: u32,
    next_bounds: Map[u32, (Bound, u32)],
    // Rows of std iterator types whose virtual length tracks the underlying container length.
    pub iter_types: List[RowId],
}

// Whether the list may get longer or shorter by this, and whether it is longer.
pub fn resizes(effect: Effect) -> (bool, bool) {
    let is_longer = effect == Effect.Push || effect == Effect.PushChar || effect == Effect.PushText
    (is_longer || effect == Effect.Remove || effect == Effect.Pop || effect == Effect.Truncate, is_longer)
}

impl Promises {
    pub fn empty() -> Promises {
        Promises(all: Map.new(), clone: NONE, iter_next: NONE, next_bounds: Map.new(), iter_types: List.new())
    }

    pub fn is_iter_type(self, row: RowId) -> bool {
        self.iter_types.contains(row)
    }

    // All of std: one for all programs would do, but the numbers of the rows are those of the program.
    pub fn of(p: Program, s: Sources, all: Names) -> Promises {
        var made = Promises(all: Map.new(), clone: NONE, iter_next: NONE, next_bounds: Map.new(), iter_types: List.new())
        let of_clone = p.checked_program.heads.decls.std_item(names.CLONE)
        let of_iter = p.checked_program.heads.decls.std_item(names.ITER_TRAIT)
        for (id, row) in p.checked_program.heads.decls.rows.iter().enumerate() {
            if p.checked_program.heads.decls.module(row) != decls.STD { continue }
            if row.kind == NodeKind.Type {
                let tname = all.name(row.name)
                if tname == "SliceIter" || tname == "SliceMutIter" || tname == "EnumerateAdapter" || tname == "TableIds" {
                    made.iter_types.push(RowId(n: id.wrapping_to_u32()))
                }
                continue
            }
            if row.kind != NodeKind.Fn || row.owner == NO_ROW { continue }
            if row.owner == of_clone && all.name(row.name) == "clone" { made.clone = id.wrapping_to_u32() }
            if row.owner == of_iter && all.name(row.name) == "next" { made.iter_next = id.wrapping_to_u32() }
            if row.owner == of_iter && all.name(row.name) == "enumerate" {
                let _ = made.all.insert(id.wrapping_to_u32(), Promise(effect: Effect.View, measure: Measure.No, is_empty: false, op: Op.Use, bound: Bound.None, bound_arg: 0))
                continue
            }
            let owner = p.checked_program.heads.decls.rows[checked row.owner]
            if owner.kind != NodeKind.Impl { continue }
            let at = p.checked_program.heads.spot(s, row.owner)
            let is_trait = s.file(at.which).tree.number(at.part, at.decl.b + 1) != names.NO_NAME
            let fn_at = p.checked_program.heads.spot(s, RowId(n: id.wrapping_to_u32()))
            var (bound, bound_arg) = scan_some_within(s.file(fn_at.which), fn_at.part, fn_at.decl, all)
            if is_trait && bound == Bound.None && all.name(owner.name) == "EnumerateAdapter" && all.name(row.name) == "next" {
                bound = Bound.Const
                bound_arg = 1
            }
            if is_trait && bound != Bound.None && all.name(row.name) == "next" {
                let _ = made.next_bounds.insert(owner.name, (bound, bound_arg))
            }
            var found = if is_trait { NO_PROMISE } else { promise(all.name(owner.name), all.name(row.name)).unwrap_or(NO_PROMISE) }
            if bound != Bound.None {
                found.bound = bound
                found.bound_arg = bound_arg
            }
            if found.effect != Effect.Unknown || found.measure != Measure.No || found.op != Op.Use || found.bound != Bound.None {
                let _ = made.all.insert(id.wrapping_to_u32(), move found)
            }
        }
        made
    }

    // For a function with its types.
    pub fn get(self, p: Program, id: u32) -> Promise {
        let item = p.checked_program.heads.pool.item(id)
        if item.a == self.clone {
            let of = p.checked_program.heads.pool.item(p.checked_program.heads.pool.list(item)[checked 0])
            return if of.kind == Kind.Declared && of.row() == p.checked_program.heads.decls.std_item(names.STRING) { Promise(effect: Effect.View, measure: Measure.No, is_empty: false, op: Op.Use, bound: Bound.None, bound_arg: 0) } else { NO_PROMISE }
        }
        if item.a == self.iter_next {
            let of = p.checked_program.heads.pool.item(p.checked_program.heads.pool.list(item)[checked 0])
            if of.kind == Kind.Declared {
                let row = p.checked_program.heads.decls.rows[checked of.row()]
                if p.checked_program.heads.decls.module(row) == decls.STD {
                    match self.next_bounds.get(row.name) {
                        Some(b) => return Promise(effect: Effect.Unknown, measure: Measure.No, is_empty: false, op: Op.Use, bound: b.0, bound_arg: b.1),
                        None => {}
                    }
                }
            }
            return NO_PROMISE
        }
        self.all.get(item.a).unwrap_or(NO_PROMISE)
    }
}

comptime let OF_LIST: Array[(Str, Effect), 24] = [
    ("as_slice", Effect.View), ("as_slice_mut", Effect.View),
    ("iter", Effect.View), ("iter_mut", Effect.View), ("ids", Effect.View),
    ("split_at", Effect.Split), ("split_at_mut", Effect.Split),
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
        return Some(Promise(effect: if name == "min" { Effect.Smaller } else { Effect.Larger }, measure: Measure.No, is_empty: false, op: Op.Use, bound: Bound.None, bound_arg: 0))
    }
    if of == "u64" {
        let op = if name == "shl" { Op.Shl } else if name == "shr" { Op.Shr } else if name == "bit_and" { Op.BitAnd } else { Op.Use }
        return if op == Op.Use { None } else { Some(Promise(effect: Effect.Unknown, measure: Measure.No, is_empty: false, op: op, bound: Bound.None, bound_arg: 0)) }
    }
    let measure = if of == "List" || of == "Slice" || of == "SliceMut" || of == "Str" { Measure.Whole } else if of == "Bytes" || of == "String" || of == "Table" { Measure.Inner } else if of == "Deque" { Measure.Count } else { Measure.No }
    if measure == Measure.No { return None }
    let is_text = of == "Str" || of == "String"
    var effect = if is_text { find(OF_TEXT[..], name) } else if of == "Deque" { find(OF_DEQUE[..], name) } else { find(OF_LIST[..], name) }
    // A method cannot replace the view that it is called on.
    if (of == "Slice" || of == "SliceMut") && effect != Effect.Keep && effect != Effect.View && effect != Effect.Split { effect = Effect.Unknown }
    let is_len = name == "is_empty" || (if is_text { name == "byte_len" } else { name == "len" })
    if !is_len && effect == Effect.Unknown { return None }
    Some(Promise(effect: effect, measure: if is_len { measure } else { Measure.No }, is_empty: name == "is_empty", op: Op.Use, bound: Bound.None, bound_arg: 0))
}

// Inspects a std method for `__some_within(_, extra, bound)` calls, returning the stated bound on `Some(...)`.
fn scan_some_within(file: File, part: Part, decl: Node, all: Names) -> (Bound, u32) {
    let (params_from, params_count) = file.tree.inside(part, decl)
    for id in 0..part.node_count {
        let node = file.tree.node(part, id)
        if node.kind != NodeKind.Call || all.name(node.a) != "__some_within" { continue }
        let n_types = file.tree.number(part, node.b)
        let n_args = file.tree.number(part, node.b + 1)
        if n_args != 3 { continue }
        let extra_id = file.tree.number(part, node.b + 2 + n_types + 1)
        let bound_id = file.tree.number(part, node.b + 2 + n_types + 2)
        if !is_self_bound(file, part, bound_id) { continue }
        let extra = file.tree.node(part, extra_id)
        if extra.kind == NodeKind.Int {
            let tok = file.tokens.list[checked (part.token + extra.first).to_usize()]
            let bytes = file.src.as_bytes()
            var v = 0u32
            var i = tok.start.to_usize()
            while i < bytes.len() && bytes[i] >= 48 && bytes[i] <= 57 {
                v = v * 10 + (bytes[i] - 48).to_u32()
                i += 1
            }
            return (Bound.Const, v)
        }
        if extra.kind == NodeKind.MethodCall {
            let base = file.tree.node(part, extra.a)
            let mname = all.name(file.tree.number(part, extra.b))
            if base.kind == NodeKind.Name && (mname == "len" || mname == "byte_len") {
                for p_idx in 0..params_count {
                    let param = file.tree.node(part, file.tree.number(part, params_from + p_idx))
                    if param.a == base.a { return (Bound.ParamLen, p_idx) }
                }
            }
        }
    }
    (Bound.None, 0)
}

fn is_self_bound(file: File, part: Part, id: u32) -> bool {
    let node = file.tree.node(part, id)
    if node.kind == NodeKind.Field || node.kind == NodeKind.MethodCall {
        let base = file.tree.node(part, node.a)
        return base.kind == NodeKind.Name && base.a == names.SELF
    }
    false
}
