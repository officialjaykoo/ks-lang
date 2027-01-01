// Type expressions: the type that a node of the tree stands for, with the arguments that are written there.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.decl.c_calls
use check.ty.abilities.is_view
use check.decl.attributes.argument
use check.ty.bounds
use check.decl.decls
use check.decl.decls.STD
use check.decl.head_errors.ErrorKind
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.is_type
use check.decl.heads.Place
use check.decl.heads.Sources
use check.decl.heads.State
use check.decl.impls
use check.ty.sizes.MOST_OPEN
use check.ty.sizes.Size
use check.ty.substs.Subst
use check.ty.check_types
use check.ty.check_types.Kind
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use parse.files.File
use parse.tree
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part

comptime let BUILT_IN: Array[Kind, 6] = [Kind.Slice, Kind.SliceMut, Kind.Array, Kind.Simd, Kind.Mask, Kind.Ptr]

impl Heads {
    // The type of a row with these arguments, with all checks, as if it were written at the node `id`.
    pub fn with_types(inout self, s: Sources, at: Place, id: u32, row: RowId, args: Slice[u32]) -> Result[u32, Fail] {
        let base = self.parts.len()
        for arg in args { self.parts.push(move arg) }
        let made = self.declared(s, at, id, row, base)
        self.parts.truncate(base)
        made
    }

    // The same for arguments that are written there: `count` nodes, whose numbers are at `from`.
    pub fn with_nodes(inout self, s: Sources, file: File, at: Place, id: u32, row: RowId, from: u32, count: u32) -> Result[u32, Fail] {
        let base = self.parts.len()
        for i in 0..count {
            match self.argument(s, file, at, file.tree.number(at.part, from + i)) {
                Ok(arg) => self.parts.push(arg),
                Err(fail) => {
                    self.parts.truncate(base)
                    return Err(fail)
                }
            }
        }
        let made = self.declared(s, at, id, row, base)
        self.parts.truncate(base)
        made
    }

    // The name and qualifier of a type at a node, if it is one with a name.
    pub fn name_of(self, file: File, part: Part, id: u32) -> Option[(u32, u32)] {
        let node = file.tree.node(part, id)
        if node.kind == NodeKind.NameType { return Some((node.a, node.b)) }
        if node.kind == NodeKind.AppType { Some((node.a, file.tree.number(part, node.b))) } else { None }
    }

    // What a name stands for in this place without a lookup: a type parameter, `Self`, or an associated type of the trait or
    // of the impl it is in. Else `NONE`.
    fn known(inout self, s: Sources, file: File, at: Place, id: u32, name: u32) -> Result[u32, Fail] {
        let ty = self.known_here(s, file, at, id, name)?
        if ty == NONE { Ok(NONE) } else { self.here(s, ty) }
    }

    // The type for the instance whose body is checked.
    pub fn here(inout self, s: Sources, ty: u32) -> Result[u32, Fail] {
        match self.by {
            Some(by) => self.put(s, ty, by),
            None => Ok(ty),
        }
    }

    fn known_here(inout self, s: Sources, file: File, at: Place, id: u32, name: u32) -> Result[u32, Fail] {
        let param = self.param(s, file, at, name)
        if param != NONE { return Ok(param) }
        let owner = self.decls.rows[checked at.row].owner
        if owner == NO_ROW { return Ok(NONE) }
        if name == names.SELF_TYPE { return self.self_type(s, at) }
        if !self.is_of_trait(s, at.row) { return Ok(NONE) }
        let member = self.assoc_of(owner, name)
        if member == NO_ROW { return Ok(NONE) }
        if self.decls.rows[checked owner].kind == NodeKind.Trait {
            let this = self.pool.param(owner, check_types.SELF)
            return Ok(self.pool.pair(Kind.Member, this, name))
        }
        // One associated type may name only those in front of it.
        if self.decls.rows[checked at.row].kind == NodeKind.AssocType && member >= at.row { return Ok(NONE) }
        if !at.is_form && self.state(member) == State.Running { return self.stands_for_itself(s, at, id, member) }
        self.value_of(s, member, at.is_form)
    }

    fn stands_for_itself(inout self, s: Sources, at: Place, id: u32, member: RowId) -> Result[u32, Fail] {
        let row = self.decls.rows[checked member]
        if self.ask(s, row.owner) != State.Right { return Err(Fail.Open) }
        self.fail(s, at, ErrorKind.MemberCycle, id, row.name, NONE, self.of(row.owner)[checked 0])
    }

    // The type parameter with this name, of the row or the impl or trait it is in, or `NONE`.
    fn param(inout self, s: Sources, file: File, at: Place, name: u32) -> u32 {
        let (row, number) = self.param_of(file, at.row, name)
        if self.any != NONE && row != NO_ROW && self.pool.item(self.any).row() == row { return self.pool.list(self.pool.item(self.any))[checked number.to_usize()] }
        if row == NO_ROW { return NONE }
        let ty = self.pool.param(row, number)
        self.here(s, ty).unwrap_or(ty)
    }

    // The same as its row and number.
    pub fn param_of(self, file: File, id: RowId, name: u32) -> (RowId, u32) {
        var row = id
        while row != NO_ROW {
            let part = file.tree.parts[checked self.decls.part(row)]
            let (from, count) = file.tree.generics(part, file.tree.declaration(part))
            var number = 0u32
            for g in 0..count {
                let generic = file.tree.node(part, file.tree.number(part, from + g))
                if generic.kind == NodeKind.AssocBound { continue }
                if generic.a == name { return (row, number) }
                number += 1
            }
            let kind = self.decls.rows[checked row].kind
            if kind == NodeKind.Fn && name != names.IO {
                let behind = self.value_param(file, part, row, name)
                if behind != NONE { return (row, number + behind) }
            }
            if kind != NodeKind.Fn && kind != NodeKind.AssocType { return (NO_ROW, 0) }
            row = self.decls.rows[checked row].owner
        }
        (NO_ROW, 0)
    }

    // The place of a parameter `comptime name: T` behind the written ones, or `NONE`.
    fn value_param(self, file: File, part: Part, id: RowId, name: u32) -> u32 {
        let (from, count) = file.tree.inside(part, file.tree.declaration(part))
        var (values, found) = (0u32, NONE)
        for p in 0..count {
            let param = file.tree.node(part, file.tree.number(part, from + p))
            if param.kind != NodeKind.ComptimeParam { continue }
            if param.a == name && found == NONE { found = values }
            values += 1
        }
        if found == NONE { return NONE }
        for p in 0..count { if self.is_io(file, part, file.tree.node(part, file.tree.number(part, from + p)), id) { found += 1 } }
        found
    }

    // The type that a node stands for.
    pub fn resolve(inout self, s: Sources, file: File, at: Place, id: u32) -> Result[u32, Fail] {
        let node = file.tree.node(at.part, id)
        let base = self.parts.len()
        match node.kind {
            NodeKind.UnitType => Ok(check_types.UNIT),
            NodeKind.PtrType => {
                let of = self.resolve(s, file, at, node.a)?
                Ok(self.pool.of_type(Kind.Ptr, of))
            }
            NodeKind.TupleType => {
                for i in 0..node.b {
                    let part = self.resolve(s, file, at, file.tree.number(at.part, node.a + i))?
                    self.parts.push(part)
                }
                Ok(self.ended(Kind.Tuple, 0, base))
            }
            NodeKind.FnType => self.function(s, file, at, node, Kind.FnType, base),
            NodeKind.CFnType => self.function(s, file, at, node, Kind.CFnType, base),
            NodeKind.NameType => {
                let of = self.known(s, file, at, id, if node.b == names.NO_NAME { node.a } else { node.b })?
                if of != NONE { return if node.b == names.NO_NAME { Ok(of) } else { self.member(s, at, id, of, node.a) } }
                self.named(s, at, id, node.a, node.b, base)
            }
            NodeKind.AppType => {
                let qualifier = file.tree.number(at.part, node.b)
                let count = file.tree.number(at.part, node.b + 1)
                let first = if qualifier == names.NO_NAME { node.a } else { qualifier }
                if self.known(s, file, at, id, first)? != NONE {
                    return self.fail(s, at, if qualifier == names.NO_NAME { ErrorKind.ParamArgs } else { ErrorKind.MemberArgs }, id, node.a, NONE, check_types.ERROR)
                }
                if qualifier == names.NO_NAME && (names.is_primitive(node.a) || node.a == names.STR_TYPE) {
                    return self.fail(s, at, ErrorKind.BuiltInArgs, id, node.a, NONE, check_types.ERROR)
                }
                if qualifier == names.NO_NAME && node.a == names.NEVER { return self.fail(s, at, ErrorKind.Never, id, node.a, NONE, check_types.ERROR) }
                if qualifier == names.NO_NAME && node.a >= names.SLICE && node.a <= names.STR_TYPE {
                    return self.built_in(s, file, at, id, node.a, node.b + 2, count)
                }
                if node.a == names.LENT && at.module == STD && count == 1 {
                    let of = self.resolve(s, file, at, file.tree.number(at.part, node.b + 2))?
                    return self.lent(s, of)
                }
                for a in 0..count {
                    let arg = self.argument(s, file, at, file.tree.number(at.part, node.b + 2 + a))?
                    self.parts.push(arg)
                }
                let made = self.named(s, at, id, node.a, qualifier, base)
                self.parts.truncate(base)
                made
            }
            _ => Err(Fail.Open),
        }
    }

    // `T.Item`. Of a type parameter it stays, unless a bound says which type it is.
    pub fn member(inout self, s: Sources, at: Place, id: u32, of: u32, name: u32) -> Result[u32, Fail] {
        let item = self.pool.item(of)
        if item.kind == Kind.Param || item.kind == Kind.Member {
            if at.is_form { return Ok(self.pool.pair(Kind.Member, of, name)) }
            let fixed = self.fixed_member(s, item, name)?
            if fixed != NONE { return Ok(fixed) }
            if !at.is_shown { self.needs = State.Needs }
            if at.is_shown && !self.any_bound(s, of, fn(row: RowId) -> bool => self.assoc_of(row, name) != NO_ROW) {
                // Such a body is checked with each type that a `Simd` can hold, and `i64` is the first.
                return self.fail(s, at, ErrorKind.NoMember, id, name, NONE, if self.has_bound(s, of) { check_types.I64 } else { of })
            }
            return Ok(self.pool.pair(Kind.Member, of, name))
        }
        let found = self.assoc_type_of(s, at, id, of, name)?
        if found == NONE { self.fail(s, at, ErrorKind.NoMember, id, name, NONE, of) } else { Ok(found) }
    }

    // The type that a bound like `I.Item = i64` gives to `T.Item`, or `NONE`.
    pub fn fixed_member(inout self, s: Sources, param: check_types.Item, name: u32) -> Result[u32, Fail] {
        if param.kind != Kind.Param || param.b == check_types.SELF { return Ok(NONE) }
        let at = self.spot(s, param.row())
        let id = self.generic(s.file(at.which), at, param.b)
        if id == NONE { return Ok(NONE) }
        let owner = s.file(at.which).tree.node(at.part, id).a
        let (from, count) = s.file(at.which).tree.generics(at.part, at.decl)
        for g in 0..count {
            let bound = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + g))
            if bound.kind != NodeKind.AssocBound || bound.a != name || s.file(at.which).tree.number(at.part, bound.b) != owner { continue }
            let equals = s.file(at.which).tree.number(at.part, bound.b + 1)
            if equals == NONE { continue }
            // It may name itself.
            if self.open_forms > MOST_OPEN { return Err(Fail.Open) }
            self.open_forms += 1
            let place = Place(row: param.row(), module: self.decls.module(self.decls.rows[checked param.row()]), part: at.part, is_shown: false, is_form: false)
            let found = self.resolve(s, s.file(at.which), place, equals)
            self.open_forms -= 1
            // Its error is where it is written.
            return match found {
                Ok(ty) => Ok(ty),
                Err(_) => Err(Fail.Open),
            }
        }
        Ok(NONE)
    }

    // The associated type of a known type, from the impl that gives it, or `NONE`. Traits of the package come first, then
    // those of packages that it needs, of std, and of others, as a head of another package can mean them. Std knows only its own. Of several, it
    // is that of the first impl.
    pub fn assoc_type_of(inout self, s: Sources, at: Place, id: u32, of: u32, name: u32) -> Result[u32, Fail] {
        let (module, is_form) = (at.module, at.is_form)
        let item = self.pool.item(of)
        let head = impls.head_of(item, if item.kind == Kind.Tuple { self.pool.list(item).len() } else { 0 })
        var (found, nearest) = (NO_ROW, decls.FAR)
        var link = if head == NONE { NONE } else { self.impls.first_of_traits(name) }
        while link != NONE {
            let row = self.decls.rows[checked self.impls.row(link)]
            link = self.impls.next(link)
            if row.kind != NodeKind.AssocType { continue }
            let imp = self.impls.of_trait(row.owner, head)
            if imp == NO_ROW { continue }
            let distance = self.decls.distance(module, self.decls.module(row))
            if (module == STD && distance == decls.FAR) || (found != NO_ROW && (distance > nearest || (distance == nearest && imp > found))) { continue }
            found = imp
            nearest = distance
        }
        if found == NO_ROW { return Ok(NONE) }
        let member = self.assoc_of(found, name)
        if member == NO_ROW { return Err(Fail.Open) }
        if !is_form && self.state(member) == State.Running { return self.stands_for_itself(s, at, id, member) }
        let needs = self.needs
        self.needs = State.Right
        let value = self.value_of(s, member, is_form)
        let of_value = self.needs
        self.needs = needs
        let ty = value?
        let made = self.put(s, ty, Subst(module: self.decls.module(self.decls.rows[checked found]), row: found, of: of, of_trait: NO_ROW, this: NONE, imp: NO_ROW, method: NO_ROW, other: NONE, own: NONE))?
        if !self.stores_nothing(ty) && (of_value == State.Needs || (of_value == State.NoViews && !is_form && self.has_view_arg(s, made)?)) { return Err(Fail.Open) }
        Ok(made)
    }

    // Whether it is only a parameter, or a tuple of some: then a view for one of them is stored in nothing.
    fn stores_nothing(self, ty: u32) -> bool {
        let item = self.pool.item(ty)
        if item.kind == Kind.Tuple { return !self.pool.list(item).iter().any(fn(part) => !self.stores_nothing(part)) }
        item.kind == Kind.Param || item.kind == Kind.Member || item.kind == Kind.Fixed
    }

    // The type with the parts from `base` on, which go away.
    pub fn ended(inout self, kind: Kind, a: u32, base: usize) -> u32 {
        self.pool.start()
        for i in base..self.parts.len() { self.pool.push(self.parts[checked i]) }
        self.parts.truncate(base)
        let ty = self.pool.end(kind, a)
        if self.is_naming && kind == Kind.Declared { self.named.push(ty) }
        ty
    }

    fn function(inout self, s: Sources, file: File, at: Place, node: Node, kind: Kind, base: usize) -> Result[u32, Fail] {
        let is_c = kind == Kind.CFnType
        // Otherwise only what takes the function knows if it can have marks.
        let marks = if at.is_form && !is_c { file.tree.number(at.part, node.a) } else { 0 }
        self.parts.push(check_types.UNIT)
        for i in 0..node.b {
            let param = self.resolve(s, file, at, file.tree.number(at.part, node.a + 2 + i))?
            if is_c && !at.is_form { self.check_c_type(s, at, param, file.tree.number(at.part, node.a + 2 + i), names.NO_NAME, c_calls.CALLBACK_PARAM)? }
            self.parts.push(param)
        }
        let result = self.resolve(s, file, at, file.tree.number(at.part, node.a + 1))?
        if is_c && !at.is_form { self.check_c_type(s, at, result, file.tree.number(at.part, node.a + 1), names.NO_NAME, c_calls.CALLBACK_RESULT)? }
        self.parts[checked base] = result
        Ok(self.ended(kind, marks, base))
    }

    // `Slice` to `Ptr`, which are no declarations, with arguments.
    pub fn built_in(inout self, s: Sources, file: File, at: Place, id: u32, name: u32, from: u32, count: u32) -> Result[u32, Fail] {
        let kind = BUILT_IN[checked (name - names.SLICE).to_usize()]
        let is_sized = kind == Kind.Array || kind == Kind.Simd || kind == Kind.Mask
        // `Ptr` is no name for a type: it is written `*T`.
        if kind == Kind.Ptr { return self.fail(s, at, ErrorKind.UnknownType, id, name, names.NO_NAME, check_types.ERROR) }
        let want = if is_sized { 2u32 } else { 1u32 }
        if count != want { return self.fail(s, at, if is_sized { ErrorKind.TwoArgs } else { ErrorKind.OneArg }, id, name, NONE, check_types.ERROR) }
        let first = file.tree.number(at.part, from)
        if at.is_form {
            let of = self.argument(s, file, at, first)?
            if !is_sized { return Ok(self.pool.of_type(kind, of)) }
            let written = self.argument(s, file, at, file.tree.number(at.part, from + 1))?
            let len = if self.is_value_id(written) { self.as_length(written).unwrap_or(written) } else { written }
            return Ok(self.pool.sized(kind, of, len))
        }
        if !is_type_node(file.tree.node(at.part, first).kind) { return self.fail(s, at, ErrorKind.NoType, first, name, NONE, check_types.ERROR) }
        let of = self.resolve(s, file, at, first)?
        let has_view = is_view(self.pool.item(of).kind)
        if !is_sized {
            if has_view { return self.fail(s, at, ErrorKind.ViewInView, id, name, NONE, of) }
            if self.has_param(of) { self.no_views() }
            return Ok(self.pool.of_type(kind, of))
        }
        if kind == Kind.Array && has_view { return self.fail(s, at, ErrorKind.ViewInArray, id, name, NONE, of) }
        let len = self.length(s, file, at, file.tree.number(at.part, from + 1))?
        if self.has_param(of) || self.has_param(len) {
            // The lanes of a type are looked at for each use.
            let is_for_uses = !at.is_shown || is_type(self.decls.rows[checked at.row].kind)
            if kind == Kind.Array { self.no_views() } else if is_for_uses { self.needs = State.Needs }
        }
        if kind != Kind.Array {
            let is_element = of >= check_types.I8 && of <= check_types.F64 && of != check_types.I128 && of != check_types.ISIZE && of != check_types.U128 && of != check_types.USIZE
            // Only a bound makes a type parameter one. Those of other heads are checked with the uses.
            let is_wrong = if self.has_param(of) { at.is_shown && !self.has_bound(s, of) } else { !is_element }
            if is_wrong { return self.fail(s, at, ErrorKind.Element, id, name, NONE, of) }
            if !self.has_param(len) {
                let n = self.pool.int_bits(self.pool.item(len))
                if n < 2 || n > 64 || n & (n - 1) != 0 { return self.fail(s, at, ErrorKind.Lanes, id, name, NONE, len) }
            }
        }
        Ok(self.pool.sized(kind, of, len))
    }

    fn length(inout self, s: Sources, file: File, at: Place, id: u32) -> Result[u32, Fail] {
        let node = file.tree.node(at.part, id)
        if node.kind == NodeKind.ConstInt { return Ok(self.pool.int(check_types.USIZE, tree.join_u64(node.a, node.b).to_u128())) }
        if !is_type_node(node.kind) {
            let later = self.later(s, file, at, id, check_types.USIZE)?
            let value = if later == NONE { self.evaluate(s, at, id, check_types.USIZE)?.1 } else if self.has_param(later) { return Ok(later) } else { later }
            return self.length_of(at, id, node, value, names.NO_NAME)
        }
        if node.kind == NodeKind.NameType {
            if node.b == names.NO_NAME {
                let param = self.param(s, file, at, node.a)
                if param != NONE { return if self.is_value_id(param) { self.length_of(at, id, node, param, node.a) } else { Ok(param) } }
            }
            let row = self.find_constant(s, at, id, node.a, node.b)?
            match self.constant_of(s, row)? {
                Some((_, value)) => return self.length_of(at, id, node, value, node.a),
                None => {}
            }
        }
        self.fail(s, at, ErrorKind.Length, id, node.a, NONE, check_types.ERROR)
    }

    // The value as the length of an array. `name` is what it is called, or `NO_NAME` for an expression.
    pub fn length_of(inout self, at: Place, id: u32, node: Node, value: u32, name: u32) -> Result[u32, Fail] {
        match self.as_length(value) {
            Some(length) => Ok(length),
            None => {
                var e = BodyError.new(Wrong.LengthValue, node.first, node.last)
                e.name = name
                Err(self.fault(at, id, e))
            }
        }
    }

    // An argument of a declaration: a type, or a value.
    pub fn argument(inout self, s: Sources, file: File, at: Place, id: u32) -> Result[u32, Fail] {
        let node = file.tree.node(at.part, id)
        if node.kind == NodeKind.ConstInt { return Ok(self.pool.int(check_types.USIZE, tree.join_u64(node.a, node.b).to_u128())) }
        if !is_type_node(node.kind) {
            let later = self.later(s, file, at, id, NONE)?
            return if later == NONE { Ok(self.evaluate(s, at, id, NONE)?.1) } else { Ok(later) }
        }
        if node.kind == NodeKind.NameType && !(node.b == names.NO_NAME && self.param(s, file, at, node.a) != NONE) {
            let is_member = node.b != names.NO_NAME && (node.b == names.SELF_TYPE || self.param(s, file, at, node.b) != NONE)
            if !is_member {
                let row = self.find_constant(s, at, id, node.a, node.b)?
                match self.constant_of(s, row)? {
                    Some((_, value)) => return Ok(value),
                    None => {}
                }
            }
        }
        let ty = self.resolve(s, file, at, id)?
        let marks = if node.kind == NodeKind.FnType { file.tree.number(at.part, node.a) } else { 0 }
        // Only what takes the argument knows if it can have marks: until then they are in the type.
        if marks == 0 { return Ok(ty) }
        let list = self.parts.len()
        for part in self.pool.list(self.pool.item(ty)) { self.parts.push(part) }
        Ok(self.ended(Kind.FnType, marks, list))
    }

    // The type with this name, with the arguments from `base` on. For a type without a `[..]` there are none.
    pub fn named(inout self, s: Sources, at: Place, id: u32, name: u32, qualifier: u32, base: usize) -> Result[u32, Fail] {
        let count = self.parts.len() - base
        if qualifier == names.NO_NAME {
            if names.is_primitive(name) { return Ok(primitive(name)) }
            if name == names.STR_TYPE { return Ok(check_types.STR) }
            if name == names.NEVER { return self.fail(s, at, ErrorKind.Never, id, name, NONE, check_types.ERROR) }
            if name >= names.SLICE && name <= names.STR_TYPE {
                let kind = BUILT_IN[checked (name - names.SLICE).to_usize()]
                // The target of an impl.
                if count == 2 && (kind == Kind.Array || kind == Kind.Simd || kind == Kind.Mask) {
                    return Ok(self.pool.sized(kind, self.parts[checked base], self.parts[checked base + 1]))
                }
                if count == 1 && is_view(kind) { return Ok(self.pool.of_type(kind, self.parts[checked base])) }
                if kind == Kind.Ptr { return self.fail(s, at, ErrorKind.UnknownType, id, name, names.NO_NAME, check_types.ERROR) }
                if id == NONE { return Err(Fail.Open) }
                return self.fail(s, at, if is_view(kind) { ErrorKind.OneArg } else { ErrorKind.TwoArgs }, id, name, NONE, check_types.ERROR)
            }
        }
        let row = self.find_type(s, at, id, name, qualifier)?
        // The marks of a function type are only for a box.
        var marks = 0u32
        for i in base..self.parts.len() {
            let item = self.pool.item(self.parts[checked i])
            if item.kind == Kind.FnType && item.a != 0 && marks == 0 { marks = item.a }
        }
        let is_box = count == 1 && self.lang(s, row).0 == names.BOX && self.pool.item(self.parts[checked base]).kind == Kind.FnType
        if marks != 0 && !is_box && !at.is_form { return self.fail(s, at, ErrorKind.Marks, id, name, marks, check_types.ERROR) }
        self.declared(s, at, id, row, base)
    }

    // Whether there is a type of the program in it with an argument that only lends.
    fn stores_lent(inout self, s: Sources, ty: u32) -> Result[bool, Fail] {
        let item = self.pool.item(ty)
        if self.is_value_id(ty) { return Ok(false) }
        if item.kind == Kind.Array || item.kind == Kind.Slice { return self.stores_lent(s, item.a) }
        if item.kind != Kind.Declared && item.kind != Kind.Tuple { return Ok(false) }
        let is_own = item.kind == Kind.Declared && self.decls.module(self.decls.rows[checked item.row()]) != STD
        for i in 0..self.pool.list(item).len() {
            let part = self.pool.list(item)[checked i]
            if self.is_value_id(part) { continue }
            if (is_own && !self.has_param(part) && self.is_second_class(s, part)?) || self.stores_lent(s, part)? { return Ok(true) }
        }
        Ok(false)
    }

    // A `type` or `enum` with the arguments from `base` on.
    pub fn declared(inout self, s: Sources, at: Place, id: u32, row: RowId, base: usize) -> Result[u32, Fail] {
        if self.parts.len() == base + 1 && self.lang(s, row).0 == names.BOX && self.pool.item(self.parts[checked base]).kind == Kind.FnType {
            let of = self.pool.item(self.parts[checked base])
            for part in self.pool.list(of) { self.parts.push(part) }
            return Ok(self.ended(Kind.BoxedFn, of.a, base + 1))
        }
        let r = self.decls.rows[checked row]
        let module = self.decls.module(r)
        let count = self.parts.len() - base
        if !at.is_form && !self.is_whole(row) { return Err(Fail.Open) }
        let which = r.file
        let part = s.file(which).tree.parts[checked self.decls.part(row)]
        let decl = s.file(which).tree.declaration(part)
        if count.wrapping_to_u32() != self.param_count(s.file(which), part, decl) {
            return self.fail(s, at, ErrorKind.ArgCount, id, r.name, row.n, self.pool.int(check_types.USIZE, count.to_u128()))
        }
        if at.is_form { return Ok(self.ended(Kind.Declared, row.n, base)) }
        let (from, generics) = s.file(which).tree.generics(part, decl)
        var number = base
        var (has_params, grows, has_second, has_bounds) = (false, false, false, false)
        for g in 0..generics {
            let generic = s.file(which).tree.node(part, s.file(which).tree.number(part, from + g))
            if generic.kind == NodeKind.AssocBound || (generic.kind == NodeKind.Generic && s.file(which).tree.number(part, generic.b) > 0) { has_bounds = true }
            if generic.kind == NodeKind.AssocBound { continue }
            let arg = self.parts[checked number]
            number += 1
            let is_param = self.pool.item(arg).kind == Kind.Param
            if generic.kind == NodeKind.ComptimeGeneric || !self.is_type_arg(s, arg) { has_bounds = true }
            if self.has_param(arg) {
                has_params = true
                if !is_param { grows = true }
                if at.is_shown && self.is_second_class(s, arg)? {
                    has_second = true
                }
            } else if !self.is_value_id(arg) && self.is_second_class(s, arg)? {
                has_second = true
            }
        }
        if has_bounds {
            self.pool.start()
            for i in base..self.parts.len() { self.pool.push(self.parts[checked i]) }
            let ty = self.pool.end_row(Kind.Declared, row)
            if self.is_naming { self.named.push(ty) }
            if self.size_of(ty) == Size.Unknown {
                let count = self.errors.len()
                match self.check_args(s, at, id, row, ty) {
                    Ok(_) => {}
                    Err(fail) => {
                        // Rust makes the arguments first, and says at the field that one stores something that only lends.
                        for i in base..self.parts.len() {
                            if !self.stores_lent(s, self.parts[checked i])? { continue }
                            self.errors.truncate(count)
                            return Err(Fail.Open)
                        }
                        return Err(fail)
                    }
                }
            }
        }
        let lang = self.lang(s, row).0
        if lang == names.MUTEX || lang == names.RW_LOCK {
            let arg = self.parts[checked base]
            self.check_locked(s, at, id, lang, arg)?
        }
        if module == STD && has_second { self.check_std_fields(s, at, id, row, base)? }
        if module != STD && (has_params || self.is_loose) {
            if grows { self.no_views() }
            let state = self.ask_row(s, row)
            if state == State.Wrong {
                let _ = self.ended(Kind.Declared, row.n, base)
                return Err(if has_params { Fail.Reported } else { self.wrong_for(row) })
            }
            if state == State.Open { return Err(Fail.Open) }
            if count > 0 && has_second {
                self.needs = State.Needs
            } else if count > 0 && (state == State.NoViews || state == State.Needs || state == State.Running) {
                // What it needs is found out for each type that is made.
                self.no_views()
            }
        }
        self.pool.start()
        for i in base..self.parts.len() { self.pool.push(self.parts[checked i]) }
        let ty = self.pool.end_row(Kind.Declared, row)
        if self.is_naming { self.named.push(ty) }
        if has_params {
            if module == STD { self.no_views() }
        } else if self.size_of(ty) == Size.Broken {
            return Err(Fail.Reported)
        } else if !self.is_loose {
            if self.open == 0 { self.check_size(s, ty)? } else if self.size_of(ty) == Size.Unknown { self.make(s, ty)? }
        }
        Ok(ty)
    }
}

fn primitive(name: u32) -> u32 {
    check_types.BOOL + name - names.BOOL
}

fn is_type_node(kind: NodeKind) -> bool {
    match kind {
        NodeKind.UnitType => true,
        NodeKind.NameType => true,
        NodeKind.AppType => true,
        NodeKind.TupleType => true,
        NodeKind.PtrType => true,
        NodeKind.FnType => true,
        NodeKind.CFnType => true,
        _ => false,
    }
}
