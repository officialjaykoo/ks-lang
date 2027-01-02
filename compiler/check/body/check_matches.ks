// `match`, its patterns, and whether its arms cover all values.
//
// A `match` on a variable leaves the value there if no arm moves a part of it away. Rust checks the arms with lent parts first, and
// once more if one moves. Here the arms are checked once: the first move of a part says that the `match` takes the value.

use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.body.check_bodies
use check.ty.abilities.Answer
use check.body.check_bodies.Checker
use check.decl.decls
use check.decl.decls.STD
use check.body.check_exprs
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.diag.mistakes
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files.File
use parse.tree
use parse.tree.NodeKind
use check.body.sym_index.SymKind
use check.body.sym_index.SymTarget
use parse.tree.NONE

// A `match` on `local` whose arms are being checked, and whether one of them moves a part away.
@derive(Copy)
pub type OpenMatch {
    pub local: u32,
    pub takes: bool,
}

// What `Bodies.missing` has for a value that no arm matches. What is behind each comes next in the list, and then its parts.
pub comptime let ANY: u32 = 0
pub comptime let LATER: u32 = 1 // of the `enum` with this name: something that a later std may add
pub comptime let FALSE: u32 = 2
pub comptime let TRUE: u32 = 3
pub comptime let TUPLE: u32 = 4 // the number of parts
pub comptime let STRUCT: u32 = 5 // its name, the number of fields, and their names
pub comptime let VARIANT: u32 = 6 // the name of the `enum` if it has to be there, its own, the number of values

impl Checker {
    pub fn match_value(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, want: u32) -> Result[u32, Fail] {
        let count = f.tree.number(self.part, node.b)
        if count == 0 { return Err(self.wrong(Wrong.NoArms, node)) }
        var value = self.expr(&h, s, f, node.a, NONE)?
        let ty = self.ty(value)
        let is_copy = match h.is_copy(s, ty) {
            Answer.Yes => true,
            Answer.Unknown => return Err(Fail.Open),
            _ => false,
        }
        let is_place = self.is_place(value)
        var binds = false
        for i in 0..count { if self.binds(f, self.node(f, f.tree.number(self.part, node.b + 1 + i)).a) { binds = true } }
        // What the variables for parts that are not `Copy` are.
        var state = check_bodies.BORROWED
        var takes = false
        let matches = self.matches.len()
        if is_place {
            let root = self.body.node(value)
            if binds && !is_copy && root.op == Op.Local && self.states[checked root.a.to_usize()] & check_bodies.BORROWED == 0 {
                self.matches.push(OpenMatch(local: root.a, takes: false))
                state = self.matches.len().wrapping_to_u32() << check_bodies.MATCH
            }
        } else if (binds && !is_copy) || self.needs_drop(&h, s, ty)? {
            takes = true
            state = 0
        }
        let base = self.waiting.len()
        let r = self.arms(&h, s, f, node, ty, want, state)
        if self.matches.len() > matches {
            takes = self.matches[matches].takes
            self.matches.truncate(matches)
        }
        // The errors of arms that move a part of a value that stays whole. Those of the other arms are known.
        let is_trial = r.is_err() && self.flags & check_bodies.IN_PEEK != 0
        let is_whole = !takes || is_trial || self.own_all(&h, s, base)?
        let result = r?
        if !is_whole { return Err(Fail.Reported) }
        if takes {
            if is_place {
                let at = self.body.node(value)
                value = self.add(Op.Move, value, hir.IS_UNMARKED, ty, tree.Node(kind: NodeKind.Move, first: at.first, last: at.last, a: 0, b: 0))
            }
        }
        let arms = self.push_extra(count)
        for id in self.waiting[checked base..] { self.body.extra.push(id) }
        self.waiting.truncate(base)
        self.check_covered(&h, s, node, ty, arms)?
        if ty == check_types.BOOL && count == 2 {
            let (first, second) = (self.body.node(self.body.number(arms + 1)), self.op(self.body.number(arms + 3)))
            if first.op == Op.BoolPattern && (second == Op.BoolPattern || second == Op.AnyPattern) { return Ok(self.if_of(value, first.a != 0, arms, result, node)) }
        }
        Ok(self.add(Op.Match, value, arms, result, node))
    }

    // A `match` on a `bool` is an `if`: `vector for` and the prover know only that. `is_yes` is whether the first arm is the one for `true`.
    fn if_of(inout self, value: u32, is_yes: bool, arms: u32, ty: u32, node: tree.Node) -> u32 {
        let (first, second) = (self.body.number(arms + 2), self.body.number(arms + 4))
        let (yes, no) = if is_yes { (first, second) } else { (second, first) }
        let of = self.body.node(yes)
        let block = self.end_block(self.waiting.len(), yes, of.ty, tree.Node(kind: NodeKind.ValueBlock, first: of.first, last: of.last, a: 0, b: 0))
        let start = self.push_extra(block)
        self.body.extra.push(no)
        self.add(Op.If, value, start, ty, node)
    }

    // The parts of the value belong to the patterns that wait from `base` on, each with the expression of its arm. `false` if one has an
    // error.
    fn own_all(inout self, inout h: Heads, s: Sources, base: usize) -> Result[bool, Fail] {
        let of_arms = self.pending
        var (at, is_right) = (base, true)
        while at < self.waiting.len() {
            let pattern = self.waiting[at]
            at += 2
            self.pending = None
            match self.own(&h, s, pattern) {
                Ok(_) => {}
                Err(Fail.Open) => return Err(Fail.Open),
                Err(_) => {
                    is_right = false
                    let node = self.body.node(pattern)
                    match self.pending {
                        Some(e) => { if self.flags & check_bodies.IN_PEEK == 0 { self.record(e, node.first, node.last) } }
                        None => {}
                    }
                }
            }
        }
        self.pending = of_arms
        Ok(is_right)
    }

    // Whether a pattern of the syntax tree has a variable.
    fn binds(self, f: File, id: u32) -> bool {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.NamePattern => true,
            NodeKind.TuplePattern => {
                for i in 0..node.b { if self.binds(f, f.tree.number(self.part, node.a + i)) { return true } }
                false
            }
            NodeKind.VariantPattern => {
                for i in 0..f.tree.number(self.part, node.b + 3) { if self.binds(f, f.tree.number(self.part, node.b + 5 + 2 * i)) { return true } }
                false
            }
            _ => false,
        }
    }

    // Checks the arms, whose patterns and expressions wait then. Gives the type of all of it.
    fn arms(inout self, inout h: Heads, s: Sources, f: File, node: tree.Node, ty: u32, want: u32, state: u32) -> Result[u32, Fail] {
        var (result, failed) = (want, false)
        let count = f.tree.number(self.part, node.b)
        for i in 0..count {
            let arm = self.node(f, f.tree.number(self.part, node.b + 1 + i))
            // The first arm that has a type says which one the arms in front of it need.
            if result == NONE && self.is_untyped(f, arm.b) {
                for k in i + 1..count {
                    let other = self.node(f, f.tree.number(self.part, node.b + 1 + k))
                    if self.is_untyped(f, other.b) { continue }
                    let found = self.value_type(&h, s, f, other.b, Some((other.a, ty)))?
                    if found == NONE { continue }
                    if self.can_be(h, f, arm.b, found) { result = found }
                    break
                }
            }
            let names_from = self.waiting.len()
            let twice = self.name_twice(f, arm.a, names_from)
            self.waiting.truncate(names_from)
            if twice != NONE {
                let at = self.node(f, twice)
                return Err(self.wrong_name(Wrong.TwiceInPattern, at, at.a))
            }
            let point = self.point(h)
            let scope = self.scope()
            let was_open = self.is_open
            self.is_open = false
            let r = self.arm(&h, s, f, arm, ty, result, state)
            let has_open = self.is_open || is_open(r)
            self.is_open |= was_open
            match self.pending {
                Some(e) => { if failed && want == NONE && mistakes.may_follow(e.kind) { self.pending = None } }
                None => {}
            }
            // Rust stops at some errors that an open arm hides.
            if has_open { return Err(Fail.Open) }
            if self.flags & check_bodies.IN_PEEK != 0 { let _ = r? }
            if !self.settle(&h, point, r, arm) {
                failed = true
                continue
            }
            self.leave(scope)
            let made = self.waiting[checked self.waiting.len() - 1]
            if self.ends[checked made.to_usize()] { continue }
            if result == NONE {
                result = self.ty(made)
            } else if self.ty(made) != result {
                let at = self.node(f, arm.b)
                // Nobody gets the value.
                if want == check_types.UNIT { let _ = self.check_used(&h, s, f, arm.b, made)? }
                var e = BodyError.new(Wrong.Arms, at.first, at.last)
                e.ty = result
                e.ty2 = self.ty(made)
                return Err(self.fail(e))
            }
        }
        if failed { return Err(Fail.Reported) }
        Ok(if result == NONE { check_types.UNIT } else { result })
    }

    fn arm(inout self, inout h: Heads, s: Sources, f: File, arm: tree.Node, ty: u32, want: u32, state: u32) -> Result[u32, Fail] {
        let pattern = self.pattern(&h, s, f, arm.a, ty, state)?
        let made = self.expr(&h, s, f, arm.b, want)?
        var value = self.consume(&h, s, made)?
        if want == check_types.UNIT && self.ty(value) != check_types.UNIT && !self.ends[checked value.to_usize()] && self.may_ignore(&h, s, value)? {
            let base = self.waiting.len()
            let at = self.node(f, arm.b)
            let _ = self.ignore(&h, s, at, value)?
            value = self.end_block(base, NONE, check_types.UNIT, at)
        }
        self.waiting.push(pattern)
        self.waiting.push(value)
        Ok(value)
    }

    // The first variable whose name another one in the pattern has, or `NONE`. The names so far wait from `from` on.
    fn name_twice(inout self, f: File, id: u32, from: usize) -> u32 {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.NamePattern => {
                for name in self.waiting[checked from..] { if name == node.a { return id } }
                self.waiting.push(node.a)
            }
            NodeKind.TuplePattern => {
                for i in 0..node.b {
                    let found = self.name_twice(f, f.tree.number(self.part, node.a + i), from)
                    if found != NONE { return found }
                }
            }
            NodeKind.VariantPattern => {
                for i in 0..f.tree.number(self.part, node.b + 3) {
                    let found = self.name_twice(f, f.tree.number(self.part, node.b + 5 + 2 * i), from)
                    if found != NONE { return found }
                }
            }
            _ => {}
        }
        NONE
    }

    // The pattern `id` for a value of type `ty`. `state` is that of the variables whose types are not `Copy`.
    pub fn pattern(inout self, inout h: Heads, s: Sources, f: File, id: u32, ty: u32, state: u32) -> Result[u32, Fail] {
        let node = self.node(f, id)
        match node.kind {
            NodeKind.AnyPattern => Ok(self.add(Op.AnyPattern, 0, 0, ty, node)),
            NodeKind.NamePattern => {
                let copy = h.is_copy(s, ty)
                if copy == Answer.Unknown { return Err(Fail.Open) }
                let local = self.add_local(node.a, ty, 0)
                if h.code.record_syms { self.note_local_decl(&h, f, local, node.a, node.first, node.last) }
                if copy != Answer.Yes { self.states[checked local.to_usize()] |= state }
                Ok(self.add(Op.Bind, local, 0, ty, node))
            }
            NodeKind.BoolPattern => if ty == check_types.BOOL { Ok(self.add(Op.BoolPattern, node.a, 0, ty, node)) } else { Err(self.wrong(Wrong.NoBoolValue, node)) },
            NodeKind.CharPattern => if ty == check_types.CHAR { Ok(self.add(Op.CharPattern, node.a, 0, ty, node)) } else { Err(self.wrong(Wrong.NoCharValue, node)) },
            NodeKind.IntPattern => {
                if !check_exprs.is_int(ty) { return Err(self.wrong(Wrong.NoIntValue, node)) }
                let suffix = self.int_lit(f, node.last).suffix
                if suffix != names.NO_NAME && check_exprs.int_named(suffix) != ty {
                    var e = BodyError.new(Wrong.PatternSuffix, node.first, node.last)
                    e.name = suffix
                    e.ty = ty
                    e.number = node.a
                    e.node = node.b
                    return Err(self.fail(e))
                }
                let (value, bits) = (tree.join_u64(node.a, node.b).wrapping_to_i64(), check_exprs.int_width(ty))
                let fits = if !check_types.is_signed(ty) {
                    value >= 0 && (bits >= 64 || value >> bits == 0)
                } else {
                    bits >= 64 || (value >= -(1i64 << (bits - 1)) && value < 1i64 << (bits - 1))
                }
                if fits { return Ok(self.add(Op.IntPattern, node.a, node.b, ty, node)) }
                var e = BodyError.new(Wrong.PatternRange, node.first, node.last)
                e.ty = ty
                e.number = node.a
                e.node = node.b
                Err(self.fail(e))
            }
            NodeKind.TuplePattern => {
                let item = h.pool.item(ty)
                if item.kind != Kind.Tuple { return Err(self.wrong_type(Wrong.NoTupleValue, node, ty)) }
                let count = h.pool.list(item).len().wrapping_to_u32()
                if node.b != count {
                    var e = BodyError.new(Wrong.PatternParts, node.first, node.last)
                    e.number = node.b
                    e.other = count
                    return Err(self.fail(e))
                }
                let base = self.waiting.len()
                for i in 0..count {
                    let of = h.pool.list(item)[checked i.to_usize()]
                    let made = self.pattern(&h, s, f, f.tree.number(self.part, node.a + i), of, state)?
                    self.waiting.push(made)
                }
                let start = self.end_list(base)
                Ok(self.add(Op.PartsPattern, start, 0, ty, node))
            }
            _ => self.named_pattern(&h, s, f, id, node, ty, state),
        }
    }

    // A pattern with a name for a value of a type parameter.
    fn no_pattern_of(inout self, h: Heads, s: Sources, node: tree.Node, ty: u32) -> Fail {
        let item = h.pool.item(ty)
        if item.kind == Kind.Member { return Fail.Open }
        self.wrong_names(Wrong.OtherType, node, node.a, h.param_name(s, item))
    }

    // `Some(x)`, `Shape.Circle(r)`, `P(x: 1, ..)`
    fn named_pattern(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, ty: u32, state: u32) -> Result[u32, Fail] {
        let item = h.pool.item(ty)
        // `T` is like a `type` without fields that has no name.
        if check_types.is_param(item.kind) { return Err(self.no_pattern_of(h, s, node, ty)) }
        let kind = if item.kind == Kind.Declared { h.decls.rows[checked item.row()].kind } else { NodeKind.Unit }
        if kind == NodeKind.Type { return self.struct_pattern(&h, s, f, id, node, ty, state) }
        if kind != NodeKind.Enum {
            var e = BodyError.new(Wrong.NoEnumValue, node.first, node.last)
            e.name = node.a
            e.ty = ty
            return Err(self.fail(e))
        }
        let of = h.decls.rows[checked item.row()]
        let (module, written) = (f.tree.number(self.part, node.b), f.tree.number(self.part, node.b + 1))
        if module != names.NO_NAME && self.module_named(&h, s, id, node, module, of.name)? != h.decls.module(of) {
            return Err(self.wrong_names(Wrong.OtherModule, node, module, of.name))
        }
        if written != names.NO_NAME {
            if written != of.name { return Err(self.wrong_names(Wrong.OtherEnum, node, written, of.name)) }
        } else {
            let is_known = (item.row() == self.std.option && (node.a == names.SOME || node.a == names.NONE_VARIANT)) || (item.row() == self.std.result && (node.a == names.OK || node.a == names.ERR))
            if !is_known { return Err(self.wrong_names(Wrong.Unqualified, node, node.a, of.name)) }
        }
        let variant = match h.member_of(s, item.row(), node.a) {
            Some(variant) => variant,
            None => return Err(self.wrong_names(Wrong.NoVariant, node, node.a, of.name)),
        }
        if h.code.record_syms {
            if module != names.NO_NAME {
                match h.decls.used(self.module, module) {
                    decls.Target.Module(tm) => if tm != STD {
                        self.note_sym_span(&h, f, node.first, node.last, module, SymTarget(kind: SymKind.Module, row: NO_ROW, index: tm.place().wrapping_to_u32(), name: module))
                    },
                    _ => {}
                }
            }
            if written != names.NO_NAME {
                self.note_sym_span(&h, f, node.first, node.last, written, SymTarget(kind: SymKind.Decl, row: item.row(), index: 0, name: written))
            }
            self.note_sym_span(&h, f, node.first, node.last, node.a, SymTarget(kind: SymKind.Variant, row: item.row(), index: variant.number, name: node.a))
        }
        let (rest, count) = (f.tree.number(self.part, node.b + 2), f.tree.number(self.part, node.b + 3))
        if rest != NONE {
            var e = BodyError.new(Wrong.RestOfVariant, rest, rest)
            e.name = node.a
            return Err(self.fail(e))
        }
        for i in 0..count {
            if f.tree.number(self.part, node.b + 4 + 2 * i) != names.NO_NAME {
                return Err(self.wrong_name(Wrong.NamedInVariant, self.node(f, f.tree.number(self.part, node.b + 5 + 2 * i)), node.a))
            }
        }
        if count != variant.count {
            var e = BodyError.new(Wrong.VariantParts, node.first, node.last)
            e.name = node.a
            e.number = variant.count
            e.other = count
            return Err(self.fail(e))
        }
        if state == 0 && self.has_own_drop(h, ty) && self.binds(f, id) { return Err(self.splits_drop(node, ty)) }
        let _ = h.fields_of(s, ty)?
        let base = self.waiting.len()
        for i in 0..count {
            let part = h.field(s, ty, (variant.first + i).to_usize())?
            let made = self.pattern(&h, s, f, f.tree.number(self.part, node.b + 5 + 2 * i), part, state)?
            self.waiting.push(made)
        }
        let start = self.end_list(base)
        Ok(self.add(Op.VariantPattern, start, variant.number, ty, node))
    }

    // The module that a pattern names in front of the type `name`.
    fn module_named(inout self, inout h: Heads, s: Sources, id: u32, node: tree.Node, module: u32, name: u32) -> Result[ModuleId, Fail] {
        match h.decls.used(self.module, module) {
            decls.Target.Module(number) => Ok(number),
            decls.Target.StdModule(_) => {
                let _ = h.find_type_or_none(s, self.place(), id, name, module)?
                Ok(STD)
            }
            _ => Err(self.wrong_name(Wrong.NoModule, node, module)),
        }
    }

    fn struct_pattern(inout self, inout h: Heads, s: Sources, f: File, id: u32, node: tree.Node, ty: u32, state: u32) -> Result[u32, Fail] {
        let row = h.pool.item(ty).row()
        let of = h.decls.rows[checked row]
        let module = f.tree.number(self.part, node.b + 1)
        let is_same = f.tree.number(self.part, node.b) == names.NO_NAME && (module == names.NO_NAME || self.module_named(&h, s, id, node, module, node.a)? == h.decls.module(of))
        if node.a != of.name || !is_same { return Err(self.wrong_names(Wrong.OtherType, node, node.a, of.name)) }
        let base = self.waiting.len()
        let fields = h.member_count(s, row)
        for _ in 0..fields { self.waiting.push(NONE) }
        for i in 0..f.tree.number(self.part, node.b + 3) {
            let part = f.tree.number(self.part, node.b + 5 + 2 * i)
            let at = self.node(f, part)
            let written = f.tree.number(self.part, node.b + 4 + 2 * i)
            let name = if written != names.NO_NAME { written } else if at.kind == NodeKind.NamePattern { at.a } else { return Err(self.wrong_name(Wrong.NoPatternName, at, of.name)) }
            let field = match h.member_of(s, row, name) {
                Some(field) => field,
                None => return Err(self.wrong_names(Wrong.NoFieldOn, at, name, of.name)),
            }
            if !field.is_pub && h.decls.module(of) != self.module { return Err(self.private_field(row, name, at)) }
            let slot = base + field.number.to_usize()
            if self.waiting[checked slot] != NONE { return Err(self.wrong_name(Wrong.FieldTwice, at, name)) }
            self.waiting[checked slot] = part
        }
        if f.tree.number(self.part, node.b + 2) == NONE {
            let start = self.missing.len()
            for i in 0..fields { if self.waiting[checked base + i.to_usize()] == NONE { self.missing.push(h.member_at(s, row, i).name) } }
            if self.missing.len() > start {
                var e = BodyError.new(Wrong.LeavesOut, node.first, node.last)
                e.name = of.name
                e.number = start.wrapping_to_u32()
                e.other = (self.missing.len() - start).wrapping_to_u32()
                return Err(self.fail(e))
            }
        }
        if state == 0 && self.has_own_drop(h, ty) && self.binds(f, id) { return Err(self.splits_drop(node, ty)) }
        let _ = h.fields_of(s, ty)?
        for i in 0..fields.to_usize() {
            let part = h.field(s, ty, i)?
            let written = self.waiting[checked base + i]
            let made = if written == NONE { self.add(Op.AnyPattern, 0, 0, part, node) } else { self.pattern(&h, s, f, written, part, state)? }
            self.waiting[checked base + i] = made
        }
        let start = self.end_list(base)
        Ok(self.add(Op.PartsPattern, start, 0, ty, node))
    }

    // The value of a pattern belongs to the `match`: what no variable takes goes away after the arm, if it owns something.
    fn own(inout self, inout h: Heads, s: Sources, id: u32) -> Result[(), Fail] {
        let node = self.body.node(id)
        match node.op {
            Op.AnyPattern => {
                if self.needs_drop(&h, s, node.ty)? {
                    let local = self.add_local(names.UNDERSCORE, node.ty, 0)
                    self.body.nodes[checked id.to_usize()].op = Op.Bind
                    self.body.nodes[checked id.to_usize()].a = local
                }
                return Ok(())
            }
            Op.VariantPattern => {}
            Op.PartsPattern => {}
            _ => return Ok(()),
        }
        if self.has_own_drop(h, node.ty) { return if self.has_variable(id) { Err(self.splits_drop(tree.Node(kind: NodeKind.Move, first: node.first, last: node.last, a: 0, b: 0), node.ty)) } else { Ok(()) } }
        for i in 0..self.body.number(node.a) { self.own(&h, s, self.body.number(node.a + 1 + i))? }
        Ok(())
    }

    // A type with its own `Drop` stays whole.
    fn splits_drop(inout self, at: tree.Node, ty: u32) -> Fail {
        var e = BodyError.new(Wrong.MovesFromDrop, at.first, at.last)
        e.ty = ty
        e.other = 1
        self.fail(e)
    }

    fn has_variable(self, id: u32) -> bool {
        let node = self.body.node(id)
        if node.op == Op.VariantPattern || node.op == Op.PartsPattern {
            for part in self.body.list(node.a) { if self.has_variable(part) { return true } }
        }
        node.op == Op.Bind
    }

    // The parts of a pattern.
    fn parts_of(self, id: u32) -> u32 {
        let node = self.body.node(id)
        if node.op == Op.VariantPattern || node.op == Op.PartsPattern { self.body.number(node.a) } else { 0 }
    }

    // All values must be covered, and each arm must match one that no arm before it does.
    fn check_covered(inout self, inout h: Heads, s: Sources, node: tree.Node, ty: u32, arms: u32) -> Result[(), Fail] {
        let count = self.body.number(arms)
        // Most have arms for variants without a look at their parts.
        var (seen, named, wild, is_flat, repeats) = (0u128, 0u32, NONE, ty == check_types.BOOL || self.enum_of(h, ty) != NO_ROW, NONE)
        let all = if !is_flat { 0u32 } else if ty == check_types.BOOL { 2 } else { h.member_count(s, self.enum_of(h, ty)) }
        if all > 128 { is_flat = false }
        for i in 0..count {
            if !is_flat { break }
            let id = self.body.number(arms + 1 + 2 * i)
            let pattern = self.body.node(id)
            var known = wild != NONE || (named == all && !self.can_grow(h, ty))
            if pattern.op == Op.VariantPattern || pattern.op == Op.BoolPattern {
                let bit = 1u128 << (if pattern.op == Op.BoolPattern { pattern.a } else { pattern.b })
                for k in 0..self.parts_of(id) { if self.pattern_or_none(self.body.number(pattern.a + 1 + k)) != NONE { is_flat = false } }
                if seen & bit == 0 { named += 1 } else { known = true }
                seen |= bit
            }
            if known && repeats == NONE { repeats = i }
            if self.pattern_or_none(id) == NONE && wild == NONE { wild = i }
        }
        if is_flat {
            if wild == NONE && (named != all || self.can_grow(h, ty)) { return Err(self.not_covered(&h, s, node, ty, arms)) }
            return if repeats == NONE { Ok(()) } else { Err(self.never_reached(arms, repeats)) }
        }
        let base = self.rows.len()
        for i in 0..count { self.push_row(self.body.number(arms + 1 + 2 * i)) }
        self.rows.push(NONE)
        let is_missing = self.is_useful(&h, s, base, 1)
        self.rows.truncate(base)
        if is_missing { return Err(self.not_covered(&h, s, node, ty, arms)) }
        for i in 1..count {
            for k in 0..i + 1 { self.push_row(self.body.number(arms + 1 + 2 * k)) }
            let is_useful = self.is_useful(&h, s, base, 1)
            self.rows.truncate(base)
            if !is_useful { return Err(self.never_reached(arms, i)) }
        }
        Ok(())
    }

    fn enum_of(self, h: Heads, ty: u32) -> RowId {
        let item = h.pool.item(ty)
        if item.kind == Kind.Declared && h.decls.rows[checked item.row()].kind == NodeKind.Enum { item.row() } else { NO_ROW }
    }

    // Std can add variants to this `enum`, so a `match` of a program needs a `_` arm: that is so for every error of std.
    fn can_grow(self, h: Heads, ty: u32) -> bool {
        self.module != STD && self.growing.contains(self.enum_of(h, ty))
    }

    // A pattern, or `NONE` for one that matches everything.
    fn pattern_or_none(self, id: u32) -> u32 {
        let op = self.op(id)
        if op == Op.AnyPattern || op == Op.Bind { NONE } else { id }
    }

    fn push_row(inout self, id: u32) {
        self.rows.push(self.pattern_or_none(id))
    }

    fn never_reached(inout self, arms: u32, number: u32) -> Fail {
        var e = BodyError.new(Wrong.ArmNotReached, 0, 0)
        for i in 0..number { if self.pattern_or_none(self.body.number(arms + 1 + 2 * i)) == NONE { e.number = 1 } }
        let at = self.body.node(self.body.number(arms + 1 + 2 * number))
        e.first = at.first
        e.last = at.last
        self.fail(e)
    }

    // Whether two patterns are for the same variant, number and so on.
    fn is_same_head(self, a: u32, b: u32) -> bool {
        let (x, y) = (self.body.node(a), self.body.node(b))
        if x.op != y.op { return false }
        match x.op {
            Op.VariantPattern => x.b == y.b,
            Op.PartsPattern => true,
            _ => x.a == y.a && x.b == y.b,
        }
    }

    // Whether the last row matches something that no other one does (Maranget's algorithm). The rows are at the end of `rows`, from
    // `from` on, each with `width` patterns or `NONE`s.
    fn is_useful(inout self, inout h: Heads, s: Sources, from: usize, width: usize) -> bool {
        if width == 0 { return false }
        let last = (self.rows.len() - from) / checked width - 1
        if last == 0 { return true }
        let first = self.rows[checked from + last * width]
        if first != NONE { return self.is_useful_for(&h, s, from, width, first) }
        // Whether the first column has all variants.
        var (heads, one) = (0u32, NONE)
        for i in 0..last {
            if !self.is_new_head(from, width, i) { continue }
            heads += 1
            one = self.rows[checked from + i * width]
        }
        let is_complete = match if one == NONE { Op.AnyPattern } else { self.op(one) } {
            Op.BoolPattern => heads == 2,
            Op.VariantPattern => heads == h.member_count(s, self.enum_of(h, self.ty(one))) && !self.can_grow(h, self.ty(one)),
            Op.PartsPattern => true,
            _ => false,
        }
        if !is_complete { return self.is_useful_for(&h, s, from, width, NONE) }
        for i in 0..last {
            if self.is_new_head(from, width, i) && self.is_useful_for(&h, s, from, width, self.rows[checked from + i * width]) { return true }
        }
        false
    }

    // Whether row `i` starts with a pattern that no row before it starts with.
    fn is_new_head(self, from: usize, width: usize, i: usize) -> bool {
        let head = self.rows[checked from + i * width]
        if head == NONE { return false }
        for k in 0..i {
            let other = self.rows[checked from + k * width]
            if other != NONE && self.is_same_head(other, head) { return false }
        }
        true
    }

    // The same for values that start with `head`, or with something that no row has if that is `NONE`.
    fn is_useful_for(inout self, inout h: Heads, s: Sources, from: usize, width: usize, head: u32) -> bool {
        let base = self.rows.len()
        let count = if head == NONE { 0u32 } else { self.parts_of(head) }
        let opened = self.open(from, width, head, count)
        let left = width - 1 + count.to_usize()
        // Without columns, a row before the last one matches all that is left.
        let is_useful = if left == 0 { opened == 1 } else { self.is_useful(&h, s, base, left) }
        self.rows.truncate(base)
        is_useful
    }

    // Adds the rows that can match a value that starts with `head`: its `count` parts, and the rest of the row. Gives their number.
    fn open(inout self, from: usize, width: usize, head: u32, count: u32) -> u32 {
        let end = self.rows.len()
        var opened = 0u32
        var at = from
        while at < end {
            let (first, row) = (self.rows[checked at], at)
            at += width
            if first == NONE {
                for _ in 0..count { self.rows.push(NONE) }
            } else if head != NONE && self.is_same_head(first, head) {
                let start = self.body.node(first).a
                for i in 0..count { self.push_row(self.body.number(start + 1 + i)) }
            } else {
                continue
            }
            for i in 1..width { self.rows.push(self.rows[checked row + i]) }
            opened += 1
        }
        opened
    }

    // The error for values that no arm matches: the variants that no arm names, and one value that is left.
    fn not_covered(inout self, inout h: Heads, s: Sources, node: tree.Node, ty: u32, arms: u32) -> Fail {
        var e = BodyError.new(Wrong.NotCovered, node.first, node.last)
        e.ty = ty
        e.number = self.missing.len().wrapping_to_u32()
        self.missing.push(0)
        let row = self.enum_of(h, ty)
        let count = self.body.number(arms)
        if row != NO_ROW {
            e.other = h.decls.rows[checked row].name
            for v in 0..h.member_count(s, row) {
                var is_named = false
                for i in 0..count {
                    let pattern = self.body.node(self.body.number(arms + 1 + 2 * i))
                    if pattern.op == Op.VariantPattern && pattern.b == v { is_named = true }
                }
                if !is_named { self.missing.push(h.member_at(s, row, v).name) }
            }
            self.missing[checked e.number.to_usize()] = self.missing.len().wrapping_to_u32() - e.number - 1
            if self.can_grow(h, ty) { e.name = e.other }
        }
        let base = self.rows.len()
        for i in 0..count { self.push_row(self.body.number(arms + 1 + 2 * i)) }
        var columns = List[u32].new()
        columns.push(ty)
        let r = self.left(&h, s, base, count, &columns)
        self.rows.truncate(base)
        match r {
            Err(open) => open,
            Ok(_) => self.fail(e),
        }
    }

    // Adds a value to `missing` that none of the `count` rows from `from` on matches: one part for each of the types in `columns`,
    // the last one first. `false` if there is none.
    fn left(inout self, inout h: Heads, s: Sources, from: usize, count: u32, inout columns: List[u32]) -> Result[bool, Fail] {
        let width = columns.len()
        let ty = match columns.pop() {
            Some(ty) => ty,
            None => return Ok(count == 0),
        }
        let end = self.missing.len()
        let some = self.row_with(from, width, NONE)
        let kind = if some == NONE { Op.AnyPattern } else { self.op(some) }
        let kept = columns.len()
        var found = false
        match kind {
            Op.BoolPattern => {
                for value in [1u32, 0][..] {
                    if found { break }
                    self.missing.push(FALSE + value)
                    found = self.left_for(&h, s, from, width, self.row_with(from, width, value), 0, &columns)?
                    if !found { self.missing.truncate(end) }
                }
            }
            Op.VariantPattern => {
                let row = self.enum_of(h, ty)
                let name = h.decls.rows[checked row].name
                let is_known = row == self.std.option || row == self.std.result
                for v in 0..h.member_count(s, row) {
                    if found { break }
                    let variant = h.member_at(s, row, v)
                    for number in [VARIANT, if is_known { names.NO_NAME } else { name }, variant.name, variant.count][..] { self.missing.push(number) }
                    for i in 0..variant.count { columns.push(h.field(s, ty, (variant.first + variant.count - 1 - i).to_usize())?) }
                    found = self.left_for(&h, s, from, width, self.row_with(from, width, v), variant.count, &columns)?
                    columns.truncate(kept)
                    if !found { self.missing.truncate(end) }
                }
                if !found && self.can_grow(h, ty) {
                    self.missing.push(LATER)
                    self.missing.push(name)
                    found = self.left_for(&h, s, from, width, NONE, 0, &columns)?
                }
            }
            Op.PartsPattern => {
                let item = h.pool.item(ty)
                let is_tuple = item.kind == Kind.Tuple
                let count = if is_tuple { h.pool.list(item).len().wrapping_to_u32() } else { h.member_count(s, item.row()) }
                self.missing.push(if is_tuple { TUPLE } else { STRUCT })
                if !is_tuple { self.missing.push(h.decls.rows[checked item.row()].name) }
                self.missing.push(count)
                if !is_tuple { for i in 0..count { self.missing.push(h.member_at(s, item.row(), i).name) } }
                for i in 0..count.to_usize() {
                    let k = count.to_usize() - 1 - i
                    columns.push(if is_tuple { h.pool.list(item)[checked k] } else { h.field(s, ty, k)? })
                }
                found = self.left_for(&h, s, from, width, some, count, &columns)?
                columns.truncate(kept)
            }
            _ => {
                self.missing.push(ANY)
                found = self.left_for(&h, s, from, width, NONE, 0, &columns)?
            }
        }
        columns.push(ty)
        if !found { self.missing.truncate(end) }
        Ok(found)
    }

    // The same for values that start with `head`, which has `count` parts, or with something that no row has if that is `NONE`.
    fn left_for(inout self, inout h: Heads, s: Sources, from: usize, width: usize, head: u32, count: u32, inout columns: List[u32]) -> Result[bool, Fail] {
        let base = self.rows.len()
        let opened = self.open(from, width, head, count)
        let r = self.left(&h, s, base, opened, &columns)
        self.rows.truncate(base)
        r
    }

    // The first pattern in the first column for this variant or `bool`, or for anything if `number` is `NONE`. `NONE` if there is none.
    fn row_with(self, from: usize, width: usize, number: u32) -> u32 {
        var at = from
        while at < self.rows.len() {
            let id = self.rows[checked at]
            at += width
            if id == NONE { continue }
            let node = self.body.node(id)
            if number == NONE || (if node.op == Op.BoolPattern { node.a } else { node.b }) == number { return id }
        }
        NONE
    }
}

fn is_open(r: Result[u32, Fail]) -> bool {
    match r {
        Err(Fail.Open) => true,
        _ => false,
    }
}
