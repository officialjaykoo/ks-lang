// Which impls are right: enters those of std and of a program into `heads.impls`, and compares each impl with the type
// and the trait it is for.
//
//     var heads = Heads.new(decls.enter(std, program))
//     let coherence = coherence.check(&heads, sources)      // before `heads.check`, which looks into the impls
//     heads.reports(sources, all, coherence.reports(heads, sources, all))
//
// As in Rust, an impl ends at its first error and is then in no table, and the later errors that name its type, its
// trait or its methods are hidden. So the order counts: that of the modules, and in a module first the impls as they are
// written and then those of `@derive`.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.names
use base.names.Names
use check.attributes
use check.decls
use check.decls.STD
use check.head_errors
use check.heads
use check.heads.Fail
use check.heads.Heads
use check.heads.Place
use check.heads.Sources
use check.heads.Spot
use check.impls
use check.types
use parse.files.File
use parse.tree
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE

@derive(Copy, Eq, Show)
enum ErrorKind {
    // Of one impl. `name` is that of a method.
    TwoMethods,
    // `unsafe impl` for a trait that is safe.
    Unsafe,
    // The type parameters are not those of the type.
    Covers,
    // A method `copy` or `drop`, whose name only a trait gives.
    Word,
    // A function with the name of a variant, and a method with that of a field that holds a function.
    LikeVariant,
    LikeField,
    TwoBlocks,
    // Of an impl of a trait.
    Orphan,
    BuiltIn,
    Marker, // without `unsafe`
    MarkerCovers,
    AssocBound,
    Place,
    UnsafeMethod,
    Requires,
    Conflict,
    // `name` is that of the associated type.
    NoAssoc,
    MissingAssoc,
    Pub,
    NoMember,
    DropIo,
    Count, // `method` is the one of the trait
    // `method` is the node of the parameter in the trait's.
    Convention,
    MissingMethod,
}

@derive(Copy)
type ImplError {
    kind: ErrorKind,
    // Where it is: a node of the part of this row, or `NONE` for all of it.
    row: u32,
    node: u32,
    name: u32,
    // The row of the trait or `NONE`, and the head of the type.
    of: u32,
    head: u32,
    method: u32,
}

// What an impl is about.
@derive(Copy)
type Impl {
    id: u32,
    // The place of an error about all of it: of a derived one the attribute.
    node: u32,
    of: u32,
    head: u32,
}

pub type Coherence {
    errors: List[ImplError],
    // Names in impls that wait for the checks of attributes: whether they hide something is not known.
    doubtful: Set[u32],
    // The names of the types of these impls.
    targets: Set[u32],
}

pub fn check(inout h: Heads, s: Sources) -> Coherence {
    var all = Coherence(errors: List.new(), doubtful: Set.new(), targets: Set.new())
    for id in 0..h.decls.rows.len().wrapping_to_u32() {
        let row = h.decls.rows[checked id.to_usize()]
        if row.kind != NodeKind.Trait || row.flags & decls.WRONG != 0 { continue }
        for member in id + 1..id + 1 + h.spot(s, id).part.members {
            let m = h.decls.rows[checked member.to_usize()]
            h.impls.add_trait_member(id, m.name, member)
        }
    }
    for i in 0..h.decls.files.len() {
        let first = h.decls.files[checked i].first
        let end = first + s.file(i).tree.parts.len().wrapping_to_u32()
        for id in first..end { if h.decls.rows[checked id.to_usize()].kind == NodeKind.Impl { all.enter(&h, s, id) } }
        for id in first..end { if heads.is_type(h.decls.rows[checked id.to_usize()].kind) { all.enter_derived(&h, s, id) } }
    }
    all
}

fn is_method(file: File, at: Spot) -> bool {
    let (from, count) = file.tree.inside(at.part, at.decl)
    count > 0 && decls.is_self(file.tree.node(at.part, file.tree.number(at.part, from)).kind)
}

// Whether each argument of the target is the type parameter at its place.
fn names_params(file: File, at: Spot) -> bool {
    let (from, count) = file.tree.inside(at.part, at.decl)
    let (generics, all) = file.tree.generics(at.part, at.decl)
    var next = 0u32
    for g in 0..all {
        let generic = file.tree.node(at.part, file.tree.number(at.part, generics + g))
        if generic.kind == NodeKind.AssocBound { continue }
        if next == count { return false }
        let arg = file.tree.node(at.part, file.tree.number(at.part, from + next))
        if arg.kind != NodeKind.NameType || arg.a != generic.a || arg.b != names.NO_NAME { return false }
        next += 1
    }
    next == count
}

fn holds_function(file: File, at: Spot, ty: Node) -> bool {
    if ty.kind == NodeKind.FnType { return true }
    if ty.kind != NodeKind.AppType || ty.a != names.BOX || file.tree.number(at.part, ty.b) != names.NO_NAME || file.tree.number(at.part, ty.b + 1) != 1 { return false }
    file.tree.node(at.part, file.tree.number(at.part, ty.b + 2)).kind == NodeKind.FnType
}

// `Let`, `Inout`, `Sink` and `Comptime`.
fn convention(kind: NodeKind) -> u32 {
    match kind {
        NodeKind.InoutParam => 1,
        NodeKind.InoutSelfParam => 1,
        NodeKind.MoveParam => 2,
        NodeKind.MoveSelfParam => 2,
        NodeKind.ComptimeParam => 3,
        NodeKind.ComptimeSelfParam => 3,
        _ => 0,
    }
}

comptime let CONVENTIONS: Array[Str, 4] = ["Let", "Inout", "Sink", "Comptime"]

fn name_of(param: Node) -> u32 {
    if decls.is_self(param.kind) { names.SELF } else { param.a }
}

impl Coherence {
    // Enters an impl, if it is right.
    fn enter(inout self, inout h: Heads, s: Sources, id: u32) {
        let at = h.spot(s, id)
        let row = h.decls.rows[checked id.to_usize()]
        let module = h.decls.module(row)
        let trait_name = s.file(at.which).tree.number(at.part, at.decl.b + 1)
        // What is wrong with its attributes is not known yet.
        let is_whole = h.has_known_attributes(s, id)
        let place = Place(row: id, module: module, part: at.part, is_shown: module != STD && is_whole, is_form: false)
        var imp = Impl(id: id, node: NONE, of: NONE, head: NONE)
        let found = self.check(&h, s, at, place, &imp)
        let is_open = match found {
            Err(Fail.Open) => true,
            _ => waits(h, s, imp),
        }
        if is_open {
            h.decls.mark(id, decls.OPEN)
            if imp.of != NONE && imp.head != NONE { h.impls.add_open(imp.of, imp.head) }
            for member in id..id + 1 + at.part.members { let _ = self.doubtful.insert(h.decls.rows[checked member.to_usize()].name) }
            let _ = self.doubtful.insert(trait_name)
            if !names.is_primitive(row.name) && row.name != names.STR_TYPE { let _ = self.targets.insert(row.name) }
        }
        if found.is_err() {
            h.decls.mark(id, decls.LEFT_OUT)
            if !names.is_primitive(row.name) && row.name != names.STR_TYPE { h.decls.hide(row.name) }
            if trait_name != names.NO_NAME { h.decls.hide(trait_name) }
        }
        if found.is_ok() && module != STD && !is_open { h.set_self(id, imp.head, h.param_count(s.file(at.which), at.part, at.decl)) }
        if found.is_ok() && imp.of != NONE { h.impls.add_impl(imp.of, imp.head, id) }
        for member in id + 1..id + 1 + at.part.members {
            let m = h.decls.rows[checked member.to_usize()]
            if found.is_ok() {
                // An associated type means nothing without a trait.
                if imp.of != NONE || m.kind == NodeKind.Fn { h.impls.add_member(if imp.of == NONE { imp.head } else { id }, m.name, member) }
            } else if m.kind == NodeKind.Fn {
                h.decls.hide(m.name)
            }
        }
    }

    // Whether the name is in an impl that may be wrong: an error with it may be hidden.
    // Whether the text names something of an impl that may be wrong.
    pub fn may_hide(self, all: Names, text: Str) -> bool {
        for name in self.doubtful.iter() { if head_errors.has_word(text, all.name(name)) { return true } }
        for name in self.targets.iter() { if head_errors.has_word(text, all.name(name)) { return true } }
        false
    }

    pub fn is_doubtful(self, name: u32) -> bool {
        self.doubtful.contains(name)
    }

    // The impls that the attributes of a type stand for.
    fn enter_derived(inout self, inout h: Heads, s: Sources, id: u32) {
        let row = h.decls.rows[checked id.to_usize()]
        // One with the name of another type gives that the same impls again.
        let twin = if row.flags & decls.WRONG == 0 { NONE } else { h.decls.item(h.decls.module(row), row.name) }
        if twin == NONE && row.flags & decls.WRONG != 0 { return }
        let at = h.spot(s, id)
        let root = s.file(at.which).tree.node(at.part, at.part.node_count - 1)
        let count = s.file(at.which).tree.number(at.part, root.b + 1)
        for i in 0..count {
            let node = s.file(at.which).tree.number(at.part, root.b + 2 + i)
            let attr = s.file(at.which).tree.node(at.part, node)
            if attr.a != names.DERIVE { continue }
            for k in 0..s.file(at.which).tree.number(at.part, attr.b) {
                var name = attributes.argument(s.file(at.which), at.part, attr, k)
                if name == names.COPY {
                    if h.derives(s, id, names.COPYABLE) { continue }
                    name = names.COPYABLE
                }
                // The rest of a wrong one is not there.
                if name < names.EQ || name > names.COPYABLE { break }
                let imp = Impl(id: id, node: node, of: h.decls.item(STD, name), head: id)
                if twin != NONE {
                    if h.impls.of_trait(imp.of, twin) == NONE {
                        let _ = self.doubtful.insert(row.name)
                        let _ = h.unsure.insert(name)
                        for member in imp.of + 1..imp.of + 1 + h.spot(s, imp.of).part.members { let _ = h.unsure.insert(h.decls.rows[checked member.to_usize()].name) }
                        continue
                    }
                    h.decls.hide(name)
                    for member in imp.of + 1..imp.of + 1 + h.spot(s, imp.of).part.members { h.decls.hide(h.decls.rows[checked member.to_usize()].name) }
                    continue
                }
                if h.impls.of_trait(imp.of, id) == NONE {
                    h.impls.add_impl(imp.of, id, id)
                    continue
                }
                let _ = self.fail(&h, s, imp, ErrorKind.Conflict, name)
                h.decls.hide(row.name)
                h.decls.hide(name)
                for member in imp.of + 1..imp.of + 1 + h.spot(s, imp.of).part.members { h.decls.hide(h.decls.rows[checked member.to_usize()].name) }
            }
        }
    }

    // An error about all of an impl.
    fn fail(inout self, inout h: Heads, s: Sources, imp: Impl, kind: ErrorKind, name: u32) -> Result[(), Fail] {
        self.fail_at(&h, s, imp, kind, name, imp.id, imp.node, NONE)
    }

    fn fail_at(inout self, inout h: Heads, s: Sources, imp: Impl, kind: ErrorKind, name: u32, row: u32, node: u32, method: u32) -> Result[(), Fail] {
        if waits(h, s, imp) { return Err(Fail.Open) }
        let e = ImplError(kind: kind, row: row, node: node, name: name, of: imp.of, head: imp.head, method: method)
        if !self.doubtful.is_empty() && has_name(h, e, fn(name: u32) -> bool => self.doubtful.contains(name)) { return Err(Fail.Open) }
        if !has_name(h, e, fn(name: u32) -> bool => h.decls.is_broken(name)) { self.errors.push(move e) }
        Err(Fail.Reported)
    }

    fn check(inout self, inout h: Heads, s: Sources, at: Spot, place: Place, inout imp: Impl) -> Result[(), Fail] {
        let end = imp.id + 1 + at.part.members
        let row = h.decls.rows[checked imp.id.to_usize()]
        let trait_name = s.file(at.which).tree.number(at.part, at.decl.b + 1)
        let is_unsafe = s.file(at.which).tree.number(at.part, at.decl.b + 3) != 0
        if place.module != STD {
            var seen = Set[u32].new()
            for member in imp.id + 1..end {
                let m = h.decls.rows[checked member.to_usize()]
                if m.kind != NodeKind.Fn || seen.insert(m.name) { continue }
                imp.head = NONE
                return self.fail_at(&h, s, imp, ErrorKind.TwoMethods, m.name, member, h.spot(s, member).part.node_count - 1, NONE)
            }
        }
        if trait_name != names.NO_NAME {
            imp.of = h.find_trait(s, place, NONE, trait_name, s.file(at.which).tree.number(at.part, at.decl.b))?
        } else if is_unsafe {
            return self.fail(&h, s, imp, ErrorKind.Unsafe, names.SENDABLE)
        }
        imp.head = target(&h, s, place, row.name, s.file(at.which).tree.number(at.part, at.decl.b + 2))?
        if place.module == STD { return Ok(()) }
        if imp.of == NONE {
            if !covers(h, s, s.file(at.which), at, imp.head) { return self.fail(&h, s, imp, ErrorKind.Covers, NONE) }
            return self.check_own(&h, s, imp, end, place.module)
        }
        self.check_of_trait(&h, s, s.file(at.which), at, imp, end, is_unsafe)
    }

    // The methods of `impl Type` that no call could reach, or that are there twice.
    fn check_own(inout self, inout h: Heads, s: Sources, imp: Impl, end: u32, module: u32) -> Result[(), Fail] {
        for member in imp.id + 1..end {
            let m = h.decls.rows[checked member.to_usize()]
            if (m.name == names.COPY_METHOD || m.name == names.DROP_METHOD) && has_self(h, s, member) {
                return self.fail_at(&h, s, imp, ErrorKind.Word, m.name, member, root_of(h, s, member), NONE)
            }
        }
        if impls.is_row(imp.head) {
            let of = h.spot(s, imp.head)
            let is_enum = of.decl.kind == NodeKind.Enum
            for member in imp.id + 1..end {
                let m = h.decls.rows[checked member.to_usize()]
                if m.kind == NodeKind.Fn && has_self(h, s, member) != is_enum && is_like(s.file(of.which), of, m.name) {
                    return self.fail_at(&h, s, imp, if is_enum { ErrorKind.LikeVariant } else { ErrorKind.LikeField }, m.name, member, root_of(h, s, member), NONE)
                }
            }
        }
        for member in imp.id + 1..end {
            let m = h.decls.rows[checked member.to_usize()]
            if m.kind != NodeKind.Fn { continue }
            var link = h.impls.first(imp.head, m.name)
            while link != NONE {
                let other = h.decls.rows[checked h.impls.row(link).to_usize()]
                let of = h.decls.module(other)
                if of == module || (of != STD && other.flags & m.flags & decls.PUB != 0) {
                    return self.fail_at(&h, s, imp, ErrorKind.TwoBlocks, m.name, member, root_of(h, s, member), NONE)
                }
                link = h.impls.next(link)
            }
        }
        Ok(())
    }

    fn check_of_trait(inout self, inout h: Heads, s: Sources, file: File, at: Spot, imp: Impl, end: u32, is_unsafe: bool) -> Result[(), Fail] {
        let of_module = h.decls.module(h.decls.rows[checked imp.of.to_usize()])
        let is_foreign = !impls.is_row(imp.head) || h.decls.module(h.decls.rows[checked imp.head.to_usize()]) == STD
        if of_module == STD && is_foreign { return self.fail(&h, s, imp, ErrorKind.Orphan, NONE) }
        let lang = h.lang(s, imp.of).0
        if lang == names.COPY || lang == names.SIMD_ELEM { return self.fail(&h, s, imp, ErrorKind.BuiltIn, NONE) }
        let is_marker = lang == names.SENDABLE || lang == names.SYNC
        if is_unsafe != is_marker { return self.fail(&h, s, imp, if is_marker { ErrorKind.Marker } else { ErrorKind.Unsafe }, names.SENDABLE) }
        if !covers(h, s, file, at, imp.head) { return self.fail(&h, s, imp, if is_marker { ErrorKind.MarkerCovers } else { ErrorKind.Covers }, NONE) }
        let (generics, count) = file.tree.generics(at.part, at.decl)
        for g in 0..count {
            let node = file.tree.number(at.part, generics + g)
            if file.tree.node(at.part, node).kind == NodeKind.AssocBound { return self.fail_at(&h, s, imp, ErrorKind.AssocBound, NONE, imp.id, node, NONE) }
        }
        for kind in [ErrorKind.Place, ErrorKind.UnsafeMethod, ErrorKind.Requires][..] {
            if kind == ErrorKind.Requires && (of_module != STD || lang == names.INDEX) { continue }
            for member in imp.id + 1..end {
                let m = h.decls.rows[checked member.to_usize()]
                if m.kind != NodeKind.Fn { continue }
                let method = h.spot(s, member)
                let flags = file.tree.number(method.part, method.decl.b)
                let condition = file.tree.number(method.part, method.decl.b + 2)
                let is_wrong = match kind {
                    ErrorKind.Place => flags & (tree.LET_PLACE | tree.INOUT_PLACE) != 0,
                    ErrorKind.UnsafeMethod => flags & tree.UNSAFE != 0,
                    _ => condition != NONE,
                }
                if is_wrong { return self.fail_at(&h, s, imp, kind, m.name, member, if kind == ErrorKind.Requires { condition } else { root_of(h, s, member) }, NONE) }
            }
        }
        if h.impls.of_trait(imp.of, imp.head) != NONE { return self.fail(&h, s, imp, ErrorKind.Conflict, NONE) }
        self.check_members(&h, s, imp, end, lang == names.DROP)
    }

    // The members against those of the trait.
    fn check_members(inout self, inout h: Heads, s: Sources, imp: Impl, end: u32, is_drop: bool) -> Result[(), Fail] {
        let last = imp.of + 1 + h.spot(s, imp.of).part.members
        var found = Set[u32].new()
        for member in imp.id + 1..end {
            let m = h.decls.rows[checked member.to_usize()]
            if m.kind != NodeKind.AssocType { continue }
            let wanted = h.impls.member(imp.of, m.name)
            if wanted == NONE || h.decls.rows[checked wanted.to_usize()].kind != NodeKind.AssocType {
                return self.fail_at(&h, s, imp, ErrorKind.NoAssoc, m.name, member, root_of(h, s, member), NONE)
            }
            let _ = found.insert(wanted)
        }
        for wanted in imp.of + 1..last {
            let m = h.decls.rows[checked wanted.to_usize()]
            if m.kind == NodeKind.AssocType && !found.contains(wanted) { return self.fail(&h, s, imp, ErrorKind.MissingAssoc, m.name) }
        }
        for member in imp.id + 1..end {
            let m = h.decls.rows[checked member.to_usize()]
            if m.kind != NodeKind.Fn { continue }
            let root = root_of(h, s, member)
            if m.flags & decls.PUB != 0 { return self.fail_at(&h, s, imp, ErrorKind.Pub, NONE, member, root, NONE) }
            let wanted = h.method_of(imp.of, m.name)
            if wanted == NONE { return self.fail_at(&h, s, imp, ErrorKind.NoMember, m.name, member, root, NONE) }
            let _ = found.insert(wanted)
            let (ours, theirs) = (h.spot(s, member), h.spot(s, wanted))
            let (from, count) = s.file(ours.which).tree.inside(ours.part, ours.decl)
            let (their_from, their_count) = s.file(theirs.which).tree.inside(theirs.part, theirs.decl)
            if count > their_count && is_drop && takes_io(h, s.file(ours.which), ours, member) { return self.fail_at(&h, s, imp, ErrorKind.DropIo, m.name, member, root, NONE) }
            if count != their_count { return self.fail_at(&h, s, imp, ErrorKind.Count, m.name, member, root, wanted) }
            for p in 0..count {
                let (node, their_node) = (s.file(ours.which).tree.number(ours.part, from + p), s.file(theirs.which).tree.number(theirs.part, their_from + p))
                let (param, their_param) = (s.file(ours.which).tree.node(ours.part, node), s.file(theirs.which).tree.node(theirs.part, their_node))
                if convention(param.kind) != convention(their_param.kind) {
                    return self.fail_at(&h, s, imp, ErrorKind.Convention, m.name, member, node, convention(their_param.kind))
                }
            }
        }
        for wanted in imp.of + 1..last {
            let m = h.decls.rows[checked wanted.to_usize()]
            if m.kind != NodeKind.Fn || found.contains(wanted) { continue }
            let theirs = h.spot(s, wanted)
            if s.file(theirs.which).tree.number(theirs.part, theirs.decl.b + 3) == NONE { return self.fail(&h, s, imp, ErrorKind.MissingMethod, m.name) }
        }
        Ok(())
    }

    // The errors as they are shown, in the order in which they were found, each with its module.
    pub fn reports(self, h: Heads, s: Sources, all: Names) -> List[(usize, Report)] {
        var reports = List[(usize, Report)].with_capacity(self.errors.len())
        for e in self.errors {
            let module = h.decls.module(h.decls.rows[checked e.row.to_usize()])
            reports.push(((module - 1).to_usize(), report(h, e, s, all)))
        }
        reports
    }
}

fn root_of(h: Heads, s: Sources, id: u32) -> u32 {
    h.spot(s, id).part.node_count - 1
}

fn has_self(h: Heads, s: Sources, id: u32) -> bool {
    let at = h.spot(s, id)
    at.decl.kind == NodeKind.Fn && is_method(s.file(at.which), at)
}

// Whether a type parameter of the method has the bound `Io`, also the one that `io: Io` stands for.
fn takes_io(h: Heads, file: File, at: Spot, id: u32) -> bool {
    let (from, count) = file.tree.inside(at.part, at.decl)
    for p in 0..count { if h.is_io(file, at.part, file.tree.node(at.part, file.tree.number(at.part, from + p)), id) { return true } }
    let (generics, all) = file.tree.generics(at.part, at.decl)
    for g in 0..all {
        let generic = file.tree.node(at.part, file.tree.number(at.part, generics + g))
        if generic.kind != NodeKind.Generic { continue }
        for b in 0..file.tree.number(at.part, generic.b) { if file.tree.number(at.part, generic.b + 1 + b) == names.IO { return true } }
    }
    false
}

// Whether a variant has the name, or a field that holds a function.
fn is_like(file: File, of: Spot, name: u32) -> bool {
    let (from, count) = file.tree.inside(of.part, of.decl)
    for i in 0..count {
        let member = file.tree.node(of.part, file.tree.number(of.part, from + i))
        if member.a == name && (of.decl.kind == NodeKind.Enum || holds_function(file, of, file.tree.node(of.part, member.b))) { return true }
    }
    false
}

// The head of the type that an impl names.
fn target(inout h: Heads, s: Sources, place: Place, name: u32, qualifier: u32) -> Result[u32, Fail] {
    if qualifier == names.NO_NAME {
        if name == names.SLICE { return Ok(impls.SLICE) }
        if name == names.SLICE + 1 { return Ok(impls.SLICE_MUT) }
        if name == names.SLICE + 2 && place.module == STD { return Ok(impls.ARRAY) }
        if names.is_primitive(name) { return Ok(impls.head_of_fixed(types.BOOL + name - names.BOOL)) }
        if name == names.STR_TYPE { return Ok(impls.head_of_fixed(types.STR)) }
    }
    h.find_target(s, place, name, qualifier)
}

// Whether the impl has one type parameter for each of the type, and gives them to it in order.
fn covers(h: Heads, s: Sources, file: File, at: Spot, head: u32) -> bool {
    let wanted = if impls.is_row(head) {
        let of = h.spot(s, head)
        h.param_count(s.file(of.which), of.part, of.decl)
    } else if head == impls.SLICE || head == impls.SLICE_MUT { 1 } else { 0 }
    h.param_count(file, at.part, at.decl) == wanted && names_params(file, at)
}

fn head_name(h: Heads, head: u32) -> u32 {
    if impls.is_row(head) { return h.decls.rows[checked head.to_usize()].name }
    if head == impls.SLICE { return names.SLICE }
    if head == impls.SLICE_MUT { return names.SLICE + 1 }
    let ty = impls.fixed_of(head)
    if ty == types.STR { names.STR_TYPE } else { ty - types.BOOL + names.BOOL }
}

// Whether something that an impl is about waits for the checks of its attributes.
fn waits(h: Heads, s: Sources, imp: Impl) -> bool {
    if !h.has_known_attributes(s, imp.id) || (imp.of != NONE && !h.has_known_attributes(s, imp.of)) { return true }
    impls.is_row(imp.head) && !h.has_known_attributes(s, imp.head)
}

// Whether one of the names in the message is one of these. An error that names something wrong comes only from that.
fn has_name(h: Heads, e: ImplError, is_one: fn(u32) -> bool) -> bool {
    let is_broken = fn(name: u32) -> bool => name != names.NO_NAME && name != NONE && is_one(name)
    let trait_name = if e.of == NONE { names.NO_NAME } else { h.decls.rows[checked e.of.to_usize()].name }
    let of_type = if e.head == NONE { names.NO_NAME } else { head_name(h, e.head) }
    match e.kind {
        ErrorKind.TwoMethods => is_broken(e.name) || is_broken(h.decls.rows[checked h.decls.rows[checked e.row.to_usize()].owner.to_usize()].name),
        ErrorKind.Unsafe => is_broken(names.SENDABLE) || is_broken(names.SYNC),
        ErrorKind.Word => is_broken(e.name) || is_broken(if e.name == names.COPY_METHOD { names.COPYABLE } else { names.DROP }),
        ErrorKind.AssocBound => false,
        ErrorKind.Pub => false,
        ErrorKind.Place => is_broken(e.name),
        ErrorKind.UnsafeMethod => is_broken(e.name),
        ErrorKind.Convention => is_broken(e.name),
        ErrorKind.DropIo => is_broken(e.name) || is_broken(names.IO),
        ErrorKind.Covers => is_broken(of_type),
        ErrorKind.LikeVariant => is_broken(of_type) || is_broken(e.name),
        ErrorKind.LikeField => is_broken(of_type) || is_broken(e.name),
        ErrorKind.TwoBlocks => is_broken(of_type) || is_broken(e.name),
        ErrorKind.BuiltIn => is_broken(trait_name),
        ErrorKind.Requires => is_broken(trait_name),
        ErrorKind.NoAssoc => is_broken(trait_name) || is_broken(e.name),
        ErrorKind.NoMember => is_broken(trait_name) || is_broken(e.name),
        ErrorKind.Count => is_broken(trait_name) || is_broken(e.name),
        _ => is_broken(trait_name) || is_broken(of_type) || is_broken(e.name),
    }
}

// How an impl for the type is written: `impl[K, comptime N: usize] Trait for Type[K, N] { ... }`.
fn push_right(h: Heads, s: Sources, head: u32, trait_name: Str, name: Str, all: Names, inout hint: String) {
    let of = if trait_name.is_empty() { "" } else { " for " }
    if !impls.is_row(head) { return hint.write_format(f"write `impl[T] {trait_name}{of}{name}[T] {{ ... }}`") }
    let at = h.spot(s, head)
    let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
    if count == 0 { return hint.write_format(f"`{name}` has no type parameters: write `impl {trait_name}{of}{name} {{ ... }}`") }
    var (params, args) = (String.new(), String.new())
    for g in 0..count {
        let generic = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
        if generic.kind == NodeKind.AssocBound { continue }
        if !args.is_empty() {
            params.push_str(", ")
            args.push_str(", ")
        }
        args.push_str(all.name(generic.a))
        if generic.kind == NodeKind.ComptimeGeneric { params.write_format(f"comptime {all.name(generic.a)}: usize") } else { params.push_str(all.name(generic.a)) }
    }
    hint.write_format(f"write `impl[{params}] {trait_name}{of}{name}[{args}] {{ ... }}`, with bounds if the methods need them")
}

fn report(h: Heads, e: ImplError, s: Sources, all: Names) -> Report {
    let span = h.span(s, e.row, e.node, all)
    let trait_name = if e.of == NONE { "" } else { all.name(h.decls.rows[checked e.of.to_usize()].name) }
    let of_type = if e.head == NONE { "" } else { all.name(head_name(h, e.head)) }
    let name = if e.name == NONE { "" } else { all.name(e.name) }
    let members = "check the trait definition and implement all required methods and associated types"
    var (text, hint) = (String.new(), String.new())
    var code = Code.E0016
    match e.kind {
        ErrorKind.TwoMethods => {
            code = Code.E0007
            text.write_format(f"duplicate method `{name}` on `{all.name(h.decls.rows[checked h.decls.rows[checked e.row.to_usize()].owner.to_usize()].name)}`")
            hint.push_str("rename one of the duplicate definitions")
        }
        ErrorKind.Unsafe => {
            text.push_str("`unsafe impl` is only for `Sendable` and `Sync`")
            hint.push_str("remove `unsafe`; mark the methods that need it `unsafe fn`")
        }
        ErrorKind.Covers => {
            text.write_format(f"an `impl` is for every `{of_type}`, not for one with certain type arguments")
            push_right(h, s, e.head, trait_name, of_type, all, &hint)
        }
        ErrorKind.Word => {
            code = Code.E0007
            let of = if e.name == names.COPY_METHOD { "Copyable" } else { "Drop" }
            text.write_format(f"duplicate name `{name}`: `x.{name}()` always means the `{name}` of the trait `{of}`")
            hint.write_format(f"write `impl {of} for ...`, or choose another name")
        }
        ErrorKind.LikeVariant => {
            code = Code.E0007
            text.write_format(f"duplicate name `{name}`: `{of_type}.{name}(..)` is the variant of the enum")
            hint.push_str("rename the function or the variant")
        }
        ErrorKind.LikeField => {
            code = Code.E0007
            text.write_format(f"duplicate name `{name}`: `x.{name}(..)` calls the function in the field `{name}` of `{of_type}`")
            hint.push_str("rename the method or the field")
        }
        ErrorKind.TwoBlocks => {
            code = Code.E0007
            text.write_format(f"duplicate method `{name}` on `{of_type}`: another `impl` block has it")
            hint.push_str("rename one of the duplicate definitions")
        }
        ErrorKind.Orphan => {
            code = Code.E0018
            text.write_format(f"orphan rule violation: cannot implement foreign trait `{trait_name}` for `{of_type}` (either the trait or the type must be defined in the current package)")
            hint.push_str("define either the trait or a local wrapper `type` in the current package")
        }
        ErrorKind.BuiltIn => {
            text.write_format(f"`{trait_name}` cannot be implemented: the compiler knows which types have it")
            hint.push_str("remove the `impl`; use the trait only as a bound, as in `[T: Copy]`")
        }
        ErrorKind.Marker => {
            code = Code.E0031
            text.write_format(f"unsafe operation: the compiler cannot check `impl {trait_name} for {of_type}`")
            hint.write_format(f"remove it if the fields of `{of_type}` already have the trait; write `unsafe impl` only if `{of_type}` synchronizes every access that threads can make at the same time")
            let start = Span(start: span.start, end: span.start)
            return Report.hinted(code, text.as_str(), hint.as_str(), span).maybe_replacing_at(start, "write `unsafe impl`", "unsafe ")
        }
        ErrorKind.MarkerCovers => {
            text.write_format(f"`unsafe impl {trait_name} for {of_type}` must name the type parameters of `{of_type}` in order")
            hint.write_format(f"write `unsafe impl[T: {trait_name}] {trait_name} for {of_type}[T] {{}}`, with one parameter for each of the type")
        }
        ErrorKind.AssocBound => {
            text.push_str("bounds on associated types cannot decide which types an `impl` of a trait covers")
            hint.push_str("put the bound on the functions that need it, or give the type a parameter for the associated type")
        }
        ErrorKind.Place => {
            code = Code.E0024
            text.write_format(f"`{name}` implements a trait method and cannot return a second-class place")
            hint.push_str("use an owned type such as `List[T]` or `String` when storing in fields or returning")
        }
        ErrorKind.UnsafeMethod => {
            code = Code.E0031
            text.write_format(f"unsafe operation: `{name}` implements a trait method, which is safe to call, so it cannot be `unsafe fn`")
            hint.push_str("wrap the call or raw pointer operation in an `unsafe { ... }` block or mark the enclosing function `unsafe fn`")
        }
        ErrorKind.Requires => {
            code = Code.E0047
            text.write_format(f"a method of `{trait_name}` cannot have `requires`: std calls it too")
            hint.push_str("check the condition in the body with `if` or `assert`")
        }
        ErrorKind.Conflict => {
            code = Code.E0017
            text.write_format(f"conflicting implementations of trait `{trait_name}` for type `{of_type}`")
            hint.push_str("keep at most one `impl Trait for Type` per `(Trait, Type)` pair")
        }
        ErrorKind.NoAssoc => {
            text.write_format(f"trait `{trait_name}` has no associated type `{name}`")
            hint.push_str(members)
        }
        ErrorKind.MissingAssoc => {
            text.write_format(f"missing associated type `{name}` in `impl {trait_name} for {of_type}`")
            hint.push_str(members)
        }
        ErrorKind.Pub => {
            code = Code.E0002
            text.push_str("`pub` has no meaning on a method of a trait: who sees the trait can call it")
            hint.push_str("remove `pub`")
        }
        ErrorKind.NoMember => {
            text.write_format(f"method `{name}` is not a member of trait `{trait_name}`")
            hint.push_str(members)
        }
        ErrorKind.DropIo => {
            code = Code.E0044
            text.push_str("`drop` cannot take an `Io`: it runs without a call in the source, so nobody would see that it may wait")
            hint.push_str("do the work that waits in a method like `fn close(move self, io: Io)` and call it; `drop` only gives back what needs no wait")
        }
        ErrorKind.Count => {
            let (ours, theirs) = (h.spot(s, e.row), h.spot(s, e.method))
            let (has, wants) = (s.file(ours.which).tree.inside(ours.part, ours.decl).1, s.file(theirs.which).tree.inside(theirs.part, theirs.decl).1)
            text.write_format(f"method `{name}` in `impl {trait_name}` has {has} parameter(s), trait expects {wants}")
            return Report.new(Code.E0006, text.as_str(), None, span)
        }
        ErrorKind.Convention => {
            let at = h.spot(s, e.row)
            let param = s.file(at.which).tree.node(at.part, e.node)
            let (has, wants) = (CONVENTIONS[checked convention(param.kind).to_usize()], CONVENTIONS[checked e.method.to_usize()])
            text.write_format(f"parameter `{all.name(name_of(param))}` in method `{name}` has convention `{has}`, trait expects `{wants}`")
            hint.push_str(members)
        }
        ErrorKind.MissingMethod => {
            text.write_format(f"missing required method `{name}` in `impl {trait_name} for {of_type}`")
            hint.push_str(members)
        }
    }
    Report.hinted(code, text.as_str(), hint.as_str(), span)
}
