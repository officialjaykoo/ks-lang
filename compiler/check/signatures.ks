// The methods of an impl have the signatures that the trait gives them.
//
//     let coherence = coherence.check(&heads, sources)
//     let signatures = signatures.check(&heads, sources, coherence)     // before `heads.check`
//
// Both signatures are read as *forms*: types without the checks of a type, for which nothing is made (`Place.is_form`). In
// that of the trait, `Self` is then the type of the impl, `Self.Item` what the impl says, and the type parameters of the
// method are those of the method in the impl. So two types are the same if they have the same id, also in generic
// methods. What cannot be read has an error elsewhere. A method that differs is `WRONG`, and nothing else is said about it.

use base.errors.Code
use base.errors.Report
use base.names
use base.names.Names
use check.coherence.Coherence
use check.decls
use check.heads.Fail
use check.heads.Heads
use check.heads.Place
use check.heads.Sources
use check.heads.Spot
use check.substs.Subst
use check.types
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy, Eq, Show)
enum ErrorKind {
    // `has` and `wants` are the numbers of type parameters.
    Count,
    // The bounds of a type parameter: places in `demands`.
    Demands,
    // `wants` is 1 if the trait has `self` there.
    Place,
    // Types.
    Param,
    Result,
}

@derive(Copy)
type SignatureError {
    kind: ErrorKind,
    // The method, and that of the trait.
    row: u32,
    wanted: u32,
    // `NONE` for all of the method.
    node: u32,
    // Of the parameter.
    name: u32,
    has: u32,
    wants: u32,
}

type AssocDemand {
    name: u32,
    bounds: List[u32],
    // The type for `T.Item = ...`, or `types.ERROR`.
    equals: u32,
}

// What a type parameter says besides its name.
type Demands {
    // The type of a value, or `types.ERROR`.
    value: u32,
    // The rows of the traits, sorted: their order says nothing.
    bounds: List[u32],
    assoc: List[AssocDemand],
}

impl Demands {
    fn is_like(self, other: Demands) -> bool {
        if self.value != other.value || !is_same(self.bounds[..], other.bounds[..]) || self.assoc.len() != other.assoc.len() { return false }
        for (a, b) in self.assoc.iter().zip(other.assoc.iter()) {
            if a.name != b.name || a.equals != b.equals || !is_same(a.bounds[..], b.bounds[..]) { return false }
        }
        true
    }
}

fn is_same(a: Slice[u32], b: Slice[u32]) -> bool {
    if a.len() != b.len() { return false }
    for (x, y) in a.iter().zip(b.iter()) { if x != y { return false } }
    true
}

// One of the two methods.
@derive(Copy)
type Side {
    at: Spot,
    place: Place,
    by: Subst,
}

pub type Signatures {
    errors: List[SignatureError],
    demands: List[Demands],
    // The impls and their methods with a constant in the length of an array, which `check` does not know yet.
    open: List[(u32, u32)],
}

pub fn check(inout h: Heads, s: Sources, of_impls: Coherence) -> Signatures {
    var all = Signatures(errors: List.new(), demands: List.new(), open: List.new())
    let first = if s.std.len() < h.decls.files.len() { h.decls.files[checked s.std.len()].first } else { h.decls.rows.len().wrapping_to_u32() }
    for id in first..h.decls.rows.len().wrapping_to_u32() {
        let row = h.decls.rows[checked id.to_usize()]
        if row.kind != NodeKind.Impl || row.flags & (decls.WRONG | decls.LEFT_OUT | decls.OPEN) != 0 { continue }
        let of = h.trait_of(s, id)
        if of != NONE { all.check_impl(&h, s, of_impls, id, of) }
    }
    all
}

// How many type parameters are written, and how many are behind `io: Io`.
fn param_counts(h: Heads, s: Sources, at: Spot, id: u32) -> (u32, u32) {
    let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
    var hidden = 0u32
    for p in 0..count { if h.is_io(s.file(at.which), at.part, s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + p)), id) { hidden += 1 } }
    (h.param_count(s.file(at.which), at.part, at.decl), hidden)
}

impl Signatures {
    // Looks again at those that `check` could not read, as constants have values now.
    pub fn check_open(inout self, inout h: Heads, s: Sources, of_impls: Coherence) {
        var open = List[(u32, u32)].new()
        swap(&open, &self.open)
        for (id, member) in open.into_iter() {
            h.decls.unmark(member, decls.OPEN)
            self.check_method(&h, s, of_impls, id, h.trait_of(s, id), member)
        }
    }

    fn check_impl(inout self, inout h: Heads, s: Sources, of_impls: Coherence, id: u32, of: u32) {
        let end = id + 1 + h.spot(s, id).part.members
        var readable: Result[u32, Fail] = Ok(0)
        for member in id + 1..end {
            if readable.is_ok() && h.decls.rows[checked member.to_usize()].kind == NodeKind.AssocType { readable = h.value_of(s, member, true) }
        }
        for member in id + 1..end {
            if h.decls.rows[checked member.to_usize()].kind != NodeKind.Fn { continue }
            match readable {
                Ok(_) => self.check_method(&h, s, of_impls, id, of, member),
                Err(Fail.Open) => self.leave_open(&h, id, member),
                Err(Fail.Reported) => {}
            }
        }
    }

    fn check_method(inout self, inout h: Heads, s: Sources, of_impls: Coherence, id: u32, of: u32, member: u32) {
        let wanted = h.method_of(of, h.decls.rows[checked member.to_usize()].name)
        if wanted == NONE { return }
        match self.compare(&h, s, id, of, member, wanted) {
            Ok(None) => {}
            Ok(Some(e)) => self.record(&h, of_impls, e),
            Err(Fail.Open) => self.leave_open(&h, id, member),
            Err(Fail.Reported) => {}
        }
    }

    fn leave_open(inout self, inout h: Heads, id: u32, member: u32) {
        h.decls.mark(member, decls.OPEN)
        self.open.push((id, member))
    }

    fn record(inout self, inout h: Heads, of_impls: Coherence, e: SignatureError) {
        if self.has_name(h, e, fn(name: u32) -> bool => of_impls.is_doubtful(name)) { return h.decls.mark(e.row, decls.OPEN) }
        h.decls.mark(e.row, decls.WRONG)
        let is_type = e.kind == ErrorKind.Param || e.kind == ErrorKind.Result
        let is_hidden = self.has_name(h, e, fn(name: u32) -> bool => h.decls.is_broken(name)) || (is_type && (h.names_broken(e.has) || h.names_broken(e.wants)))
        if !is_hidden { self.errors.push(move e) }
    }

    // Whether one of the names in the message is one of these. Those in types are not looked at.
    fn has_name(self, h: Heads, e: SignatureError, is_one: fn(u32) -> bool) -> bool {
        if is_one(h.decls.rows[checked e.row.to_usize()].name) || (e.name != NONE && is_one(e.name)) { return true }
        let of = h.decls.rows[checked e.wanted.to_usize()].owner
        let has_trait = e.kind != ErrorKind.Param && e.kind != ErrorKind.Place
        if has_trait && is_one(h.decls.rows[checked of.to_usize()].name) { return true }
        if e.kind != ErrorKind.Demands { return false }
        has_trait_name(h, self.demands[checked e.has.to_usize()], is_one) || has_trait_name(h, self.demands[checked e.wants.to_usize()], is_one)
    }

    // The first difference.
    fn compare(inout self, inout h: Heads, s: Sources, id: u32, of: u32, member: u32, wanted: u32) -> Result[Option[SignatureError], Fail] {
        let (here, there) = (h.spot(s, member), h.spot(s, wanted))
        let (written, hidden) = param_counts(h, s, here, member)
        let (their_written, their_hidden) = param_counts(h, s, there, wanted)
        let whole = SignatureError(kind: ErrorKind.Count, row: member, wanted: wanted, node: NONE, name: NONE, has: written, wants: their_written)
        if written + hidden != their_written + their_hidden && written != their_written { return Ok(Some(whole)) }

        let this = h.of(id)[checked 0]
        let (module, of_module) = (h.decls.module(h.decls.rows[checked member.to_usize()]), h.decls.module(h.decls.rows[checked wanted.to_usize()]))
        let none = Subst(module: module, row: NONE, of: NONE, of_trait: NONE, this: NONE, imp: NONE, method: NONE, other: NONE, own: NONE)
        let ours = Side(at: here, place: Place(row: member, module: module, part: here.part, is_shown: false, is_form: true), by: none)
        let theirs = Side(
            at: there,
            place: Place(row: wanted, module: of_module, part: there.part, is_shown: false, is_form: true),
            by: Subst(module: of_module, row: NONE, of: NONE, of_trait: of, this: this, imp: id, method: wanted, other: member, own: NONE),
        )
        let both = if written < their_written { written } else { their_written }
        for i in 0..both {
            let e = self.compare_demands(&h, s, ours, theirs, i, whole)?
            if e.is_some() { return Ok(e) }
        }

        let (from, count) = s.file(here.which).tree.inside(here.part, here.decl)
        let their_from = s.file(there.which).tree.inside(there.part, there.decl).0
        var (next, their_next) = (written, their_written)
        for p in 0..count {
            let node = s.file(here.which).tree.number(here.part, from + p)
            let param = s.file(here.which).tree.node(here.part, node)
            let their_param = s.file(there.which).tree.node(there.part, s.file(there.which).tree.number(there.part, their_from + p))
            let (is_self, is_their_self) = (decls.is_self(param.kind), decls.is_self(their_param.kind))
            if is_self != is_their_self {
                return Ok(Some(SignatureError(kind: ErrorKind.Place, row: member, wanted: wanted, node: node, name: if is_self { names.SELF } else { param.a }, has: 0, wants: if is_their_self { 1 } else { 0 })))
            }
            if is_self { continue }
            let has = read_param(&h, s, ours, param, &next)?
            let wants = read_param(&h, s, theirs, their_param, &their_next)?
            if has != wants { return Ok(Some(SignatureError(kind: ErrorKind.Param, row: member, wanted: wanted, node: param.b, name: param.a, has: has, wants: wants))) }
        }
        // `[I: Io](io: I)` for `io: Io` is the same, but the bound has to be there.
        if written != their_written {
            let all = if written + hidden < their_written + their_hidden { written + hidden } else { their_written + their_hidden }
            for i in both..all {
                let e = self.compare_demands(&h, s, ours, theirs, i, whole)?
                if e.is_some() { return Ok(e) }
            }
        }

        let result = s.file(here.which).tree.number(here.part, here.decl.b + 1)
        let has = read_result(&h, s, ours, result)?
        let wants = read_result(&h, s, theirs, s.file(there.which).tree.number(there.part, there.decl.b + 1))?
        if has == wants { return Ok(None) }
        Ok(Some(SignatureError(kind: ErrorKind.Result, row: member, wanted: wanted, node: result, name: NONE, has: has, wants: wants)))
    }

    // Type parameter `number` of both.
    fn compare_demands(inout self, inout h: Heads, s: Sources, ours: Side, theirs: Side, number: u32, whole: SignatureError) -> Result[Option[SignatureError], Fail] {
        let has = read_demands(&h, s, ours, number)?
        let wants = read_demands(&h, s, theirs, number)?
        if has.is_like(wants) { return Ok(None) }
        let place = self.demands.len().wrapping_to_u32()
        self.demands.push(move has)
        self.demands.push(move wants)
        let node = h.generic(s.file(ours.at.which), ours.at, number)
        var e = whole
        e.kind = ErrorKind.Demands
        e.has = place
        e.wants = place + 1
        e.node = node
        if node != NONE {
            e.name = s.file(ours.at.which).tree.node(ours.at.part, node).a
            return Ok(Some(e))
        }
        // It is behind the type of a parameter.
        e.name = names.IO
        var left = number - h.param_count(s.file(ours.at.which), ours.at.part, ours.at.decl)
        let (from, count) = s.file(ours.at.which).tree.inside(ours.at.part, ours.at.decl)
        for p in 0..count {
            let param = s.file(ours.at.which).tree.node(ours.at.part, s.file(ours.at.which).tree.number(ours.at.part, from + p))
            if !h.is_io(s.file(ours.at.which), ours.at.part, param, ours.place.row) { continue }
            if left == 0 { e.node = param.b }
            left = left.wrapping_sub(1)
        }
        Ok(Some(e))
    }

    // The errors as they are shown, each with its module.
    pub fn push_reports(self, h: Heads, s: Sources, all: Names, inout reports: List[(usize, Report)]) {
        for e in self.errors {
            let module = h.decls.module(h.decls.rows[checked e.row.to_usize()])
            reports.push(((module - 1).to_usize(), self.report(h, e, s, all)))
        }
    }

    fn report(self, h: Heads, e: SignatureError, s: Sources, all: Names) -> Report {
        let root = h.spot(s, e.row).part.node_count - 1
        let span = h.span(s, e.row, if e.node == NONE { root } else { e.node }, all)
        let method = all.name(h.decls.rows[checked e.row.to_usize()].name)
        let of = all.name(h.decls.rows[checked h.decls.rows[checked e.wanted.to_usize()].owner.to_usize()].name)
        let name = if e.name == NONE { "" } else { all.name(e.name) }
        var (text, wants) = (String.new(), String.new())
        match e.kind {
            ErrorKind.Count => text.write_format(f"method `{method}` in `impl {of}` has {e.has} type parameter(s), trait expects {e.wants}"),
            ErrorKind.Demands => {
                text.write_format(f"method `{method}` in `impl {of}` has the type parameter `")
                push_demands(h, s, self.demands[checked e.has.to_usize()], name, e.row, all, &text)
                text.push_str("`, trait expects `")
                push_demands(h, s, self.demands[checked e.wants.to_usize()], name, e.row, all, &text)
                text.push('`')
            }
            ErrorKind.Place => {
                let wanted = if e.wants == 1 { "`self`" } else { "one that is not `self`" }
                text.write_format(f"parameter `{name}` in method `{method}` stands where the trait expects {wanted}")
            }
            _ => {
                if e.kind == ErrorKind.Param {
                    text.write_format(f"parameter `{name}` in method `{method}` has type `")
                } else {
                    text.write_format(f"method `{method}` in `impl {of}` returns `")
                }
                h.push_type(e.has, e.row, s, all, &text)
                h.push_type(e.wants, e.row, s, all, &wants)
                text.write_format(f"`, trait expects `{wants}`")
                let hint = if e.node == NONE { f"write `-> {wants}` after the parameters".to_string() } else { f"write `{wants}`, or change the trait".to_string() }
                let report = Report.hinted(Code.E0016, text.as_str(), hint.as_str(), span)
                // The body may need a change too.
                if e.node == NONE || !h.can_write_type(s, e.wants, e.row) { return report }
                return report.maybe_replacing_at(span, f"write `{wants}`".to_string().as_str(), wants.as_str())
            }
        }
        Report.hinted(Code.E0016, text.as_str(), "a method of an `impl` has the signature that the trait gives it, with this type as `Self`", span)
    }
}

fn has_trait_name(h: Heads, d: Demands, is_one: fn(u32) -> bool) -> bool {
    for bound in d.bounds { if is_one(h.decls.rows[checked bound.to_usize()].name) { return true } }
    for a in d.assoc {
        for bound in a.bounds { if is_one(h.decls.rows[checked bound.to_usize()].name) { return true } }
    }
    false
}

// The form of a type in one of the methods, as the impl sees it.
fn read(inout h: Heads, s: Sources, side: Side, node: u32) -> Result[u32, Fail] {
    let ty = h.resolve(s, s.file(side.at.which), side.place, node)?
    let as_impl = if side.by.method == NONE { ty } else { h.put(s, ty, side.by)? }
    h.summed(s, as_impl)
}

// `next` is the number of the next type parameter behind an `io: Io`.
fn read_param(inout h: Heads, s: Sources, side: Side, param: Node, inout next: u32) -> Result[u32, Fail] {
    if !h.is_io(s.file(side.at.which), side.at.part, param, side.place.row) { return read(&h, s, side, param.b) }
    next += 1
    Ok(h.pool.pair(types.Kind.Param, if side.by.method == NONE { side.place.row } else { side.by.other }, next - 1))
}

fn read_result(inout h: Heads, s: Sources, side: Side, node: u32) -> Result[u32, Fail] {
    if node == NONE { return Ok(types.UNIT) }
    let result = s.file(side.at.which).tree.node(side.at.part, node)
    if result.kind == NodeKind.NameType && result.a == names.NEVER && result.b == names.NO_NAME { return Ok(types.NEVER) }
    read(&h, s, side, node)
}

fn read_bounds(inout h: Heads, s: Sources, side: Side, from: u32, count: u32) -> Result[List[u32], Fail] {
    var found = List[u32].with_capacity(count.to_usize())
    for i in 0..count {
        let name = s.file(side.at.which).tree.number(side.at.part, from + i)
        let row = h.find_trait(s, side.place, NONE, name, names.NO_NAME)?
        if !found.iter().any(fn(other) => other == row) { found.push(row) }
    }
    found.sort()
    Ok(found)
}

fn read_demands(inout h: Heads, s: Sources, side: Side, number: u32) -> Result[Demands, Fail] {
    var found = Demands(value: types.ERROR, bounds: List.new(), assoc: List.new())
    let id = h.generic(s.file(side.at.which), side.at, number)
    if id == NONE {
        found.bounds.push(h.decls.std_item(names.IO))
        return Ok(found)
    }
    let generic = s.file(side.at.which).tree.node(side.at.part, id)
    if generic.kind == NodeKind.ComptimeGeneric {
        found.value = if generic.b == NONE { types.USIZE } else { read(&h, s, side, generic.b)? }
        return Ok(found)
    }
    let (from, count) = s.file(side.at.which).tree.generics(side.at.part, side.at.decl)
    for g in 0..count {
        let bound = s.file(side.at.which).tree.node(side.at.part, s.file(side.at.which).tree.number(side.at.part, from + g))
        if bound.kind != NodeKind.AssocBound || s.file(side.at.which).tree.number(side.at.part, bound.b) != generic.a { continue }
        let ty = s.file(side.at.which).tree.number(side.at.part, bound.b + 1)
        let equals = if ty == NONE { types.ERROR } else { read(&h, s, side, ty)? }
        let bounds = read_bounds(&h, s, side, bound.b + 3, s.file(side.at.which).tree.number(side.at.part, bound.b + 2))?
        found.assoc.push(AssocDemand(name: bound.a, bounds: move bounds, equals: equals))
    }
    found.assoc.sort_by_key(fn(a) => a.name)
    found.bounds = read_bounds(&h, s, side, generic.b + 1, s.file(side.at.which).tree.number(side.at.part, generic.b))?
    Ok(found)
}

// The names of traits, in the order of Rust: by module, then by name.
fn push_bounds(h: Heads, bounds: List[u32], all: Names, inout buf: String) {
    var sorted = List[(u32, Str)].with_capacity(bounds.len())
    for row in bounds {
        let r = h.decls.rows[checked row.to_usize()]
        sorted.push((h.decls.module(r), all.name(r.name)))
    }
    sorted.sort()
    for (i, bound) in sorted.iter().enumerate() {
        if i > 0 { buf.push_str(" + ") }
        buf.push_str(bound.1)
    }
}

fn push_demands(h: Heads, s: Sources, d: Demands, name: Str, from: u32, all: Names, inout buf: String) {
    if d.value != types.ERROR {
        buf.write_format(f"comptime {name}: ")
        return h.push_type(d.value, from, s, all, &buf)
    }
    buf.push_str(name)
    if !d.bounds.is_empty() {
        buf.push_str(": ")
        push_bounds(h, d.bounds, all, &buf)
    }
    var order = List[(Str, usize)].new()
    for (i, a) in d.assoc.iter().enumerate() { order.push((all.name(a.name), i)) }
    order.sort()
    for (of, i) in order.into_iter() {
        buf.write_format(f", {name}.{of}")
        push_assoc(h, s, d.assoc[checked i], from, all, &buf)
    }
}

fn push_assoc(h: Heads, s: Sources, a: AssocDemand, from: u32, all: Names, inout buf: String) {
    if a.equals != types.ERROR {
        buf.push_str(" = ")
        return h.push_type(a.equals, from, s, all, &buf)
    }
    buf.push_str(": ")
    push_bounds(h, a.bounds, all, &buf)
}
