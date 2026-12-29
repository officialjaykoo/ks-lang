// Makes types without parameters: with all that their fields need, to find one that contains itself.

use check.decls.STD
use check.abilities.is_view
use check.head_errors.ErrorKind
use check.head_errors.HeadError
use check.head_errors.is_of_copy
use check.head_errors.is_size
use check.heads.Fail
use check.heads.Heads
use check.heads.Place
use check.heads.is_known
use check.heads.Sources
use check.heads.State
use check.heads.state_of
use check.types
use check.types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

// How far the check of a type without parameters is.
@derive(Copy, Eq)
pub enum Size {
    Unknown,
    // Its fields are being looked at.
    Making,
    // It is there, and what it contains is still to be looked at.
    Made,
    Right,
    // It contains itself, or a field is wrong.
    Broken,
}

// The most types that may be in each other, for one that contains itself with larger and larger arguments.
pub comptime let MOST_OPEN: usize = 32

impl Heads {
    // How many fields a type has, of all variants of an `enum`, once they are known. `field` has the type of one.
    pub fn fields_of(inout self, s: Sources, ty: u32) -> Result[usize, Fail] {
        let row = self.pool.item(ty).a
        let is_there = if self.has_param(ty) { is_known(self.ask_row(s, row)) } else { self.check_size(s, ty).is_ok() }
        if is_there { Ok(self.of(row).len()) } else { Err(Fail.Open) }
    }

    pub fn field(inout self, s: Sources, ty: u32, number: usize) -> Result[u32, Fail] {
        let row = self.pool.item(ty).a
        if number >= self.of(row).len() && number >= self.fields_of(s, ty)? { return Err(Fail.Open) }
        let field = self.of(row)[checked number]
        match self.replaced(s, field, ty) {
            Some(made) => Ok(made),
            None => Err(Fail.Open),
        }
    }

    // The number of the fields of a type, or of the parts of a tuple.
    pub fn fields_of_any(inout self, s: Sources, ty: u32) -> Result[usize, Fail] {
        let item = self.pool.item(ty)
        if item.kind == Kind.Tuple { Ok(self.pool.list(item).len()) } else { self.fields_of(s, ty) }
    }

    pub fn field_of_any(inout self, s: Sources, ty: u32, number: usize) -> Result[u32, Fail] {
        let item = self.pool.item(ty)
        if item.kind == Kind.Tuple { Ok(self.pool.list(item)[checked number]) } else { self.field(s, ty, number) }
    }

    // Whether all fields of a type are right with its arguments.
    pub fn has_fields(inout self, s: Sources, ty: u32) -> bool {
        match self.fields_of(s, ty) {
            Ok(count) => {
                for i in 0..count { if self.field(s, ty, i).is_err() { return false } }
                true
            }
            Err(_) => false,
        }
    }

    // Whether the fields of a type in it are being made, so that nothing can be said about them.
    pub fn is_in_progress(self, ty: u32) -> bool {
        if self.open == 0 { return false }
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Array => self.is_in_progress(item.a),
            Kind.Tuple => {
                for part in self.pool.list(item) { if self.is_in_progress(part) { return true } }
                false
            }
            Kind.Declared => {
                if self.size_of(ty) == Size.Making { return true }
                for part in self.pool.list(item) { if self.is_in_progress(part) { return true } }
                false
            }
            _ => false,
        }
    }

    pub fn size_of(self, ty: u32) -> Size {
        let i = ty.to_usize()
        if i < self.sizes.len() { self.sizes[i] } else { Size.Unknown }
    }

    pub fn set_size(inout self, ty: u32, size: Size) {
        while self.sizes.len() < self.pool.len() { self.sizes.push(Size.Unknown) }
        self.sizes[checked ty.to_usize()] = size
    }

    // Makes a type without parameters, and all types that its fields need, if it is new. Then all new ones are checked: a
    // type that contains itself has no size. The order is that of Rust, as it decides which cycle is found first.
    pub fn check_size(inout self, s: Sources, ty: u32) -> Result[(), Fail] {
        match self.size_of(ty) {
            Size.Right => return Ok(()),
            Size.Broken => return Err(Fail.Reported),
            _ => {}
        }
        let (types, enums) = (self.made_types.len(), self.made_enums.len())
        let made = self.make(s, ty)
        if state_of(made) == State.Open {
            // They are new again.
            for i in types..self.made_types.len() { self.set_size(self.made_types[checked i], Size.Unknown) }
            for i in enums..self.made_enums.len() { self.set_size(self.made_enums[checked i], Size.Unknown) }
            self.made_types.truncate(types)
            self.made_enums.truncate(enums)
            return made
        }
        var found = false
        var path = List[u32].new()
        for i in types..self.made_types.len() {
            let start = self.made_types[checked i]
            if self.is_cycle_from(s, start, &path) { found = true }
        }
        for i in enums..self.made_enums.len() {
            let start = self.made_enums[checked i]
            if self.is_cycle_from(s, start, &path) { found = true }
        }
        let row = self.pool.item(ty).a
        if found { self.forget_fields(row) }
        if self.check_lent_fields(s, types, row)? { found = true }
        if !found { return made }
        self.break_type(ty)
        Err(Fail.Reported)
    }

    // Rust forgets another error in the fields of a type that has no size or lends.
    fn forget_fields(inout self, row: u32) {
        self.errors.retain(fn(e) => e.row != row || is_size(e.kind) || is_of_copy(e.kind) || e.is_of_instance)
    }

    fn is_cycle_from(inout self, s: Sources, start: u32, inout path: List[u32]) -> bool {
        path.clear()
        match self.find_cycle(s, start, &path) {
            Some(at) => {
                self.no_size(s, path[checked at..])
                true
            }
            None => false,
        }
    }

    // Nothing can have a value of the type.
    fn break_type(inout self, ty: u32) {
        self.set_size(ty, Size.Broken)
        let item = self.pool.item(ty)
        let is_whole = self.pool.list(item).len() == 0 && self.decls.module(self.decls.rows[checked item.a.to_usize()]) != STD
        if is_whole { self.results[checked item.a.to_usize()].state = State.Wrong }
    }

    // Makes a type and what its fields need. Rust does that when it comes to its name, before it looks at what is behind it.
    pub fn make(inout self, s: Sources, ty: u32) -> Result[(), Fail] {
        let item = self.pool.item(ty)
        let row = self.decls.rows[checked item.a.to_usize()]
        let is_std = self.decls.module(row) == STD
        if !is_std && self.open >= MOST_OPEN && self.count_recent(item.a, self.open + 1) > MOST_OPEN {
            if !self.decls.is_broken(row.name) {
                self.errors.push(HeadError(from: NONE, to: NONE, kind: ErrorKind.Endless, row: item.a, node: NONE, name: row.name, other: NONE, ty: types.ERROR, fix: NONE, is_of_instance: self.by.is_some()))
            }
            return Err(Fail.Reported)
        }
        if row.kind == NodeKind.Enum { self.made_enums.push(ty) } else { self.made_types.push(ty) }
        self.set_size(ty, Size.Making)
        self.open += 1
        let made = self.make_fields(s, ty, is_std)
        self.open -= 1
        self.set_size(ty, Size.Made)
        if state_of(made) == State.Wrong { self.break_type(ty) }
        made
    }

    fn make_fields(inout self, s: Sources, ty: u32, is_std: bool) -> Result[(), Fail] {
        let item = self.pool.item(ty)
        let state = self.ask_row(s, item.a)
        if state == State.Open || state == State.Running { return Err(Fail.Open) }
        if state == State.Needs && !is_std && !self.has_param(ty) { self.check_fields_with(s, item.a, ty)? }
        for i in 0..self.of(item.a).len() {
            let field = self.of(item.a)[checked i]
            match self.replaced(s, field, ty) {
                Some(made) => {
                    self.make_parts(s, made)?
                    // It was not known with the parameter in it.
                    if !is_std && made != field && is_view(self.pool.item(made).kind) { return self.stores_view(s, item.a, i, made) }
                    // Rust says that at the field, as for a type of std that is written so.
                    if !is_std && made != field && self.pool.item(made).kind == Kind.Declared && self.is_std(made) {
                        for arg in self.pool.list(self.pool.item(made)) { if is_view(self.pool.item(arg).kind) { return Err(Fail.Open) } }
                    }
                }
                None => return Err(Fail.Open),
            }
        }
        if state == State.Wrong { Err(self.wrong_for(item.a)) } else { Ok(()) }
    }

    // A generic type whose parameters lack a bound may be right with other types: Rust goes on with these.
    pub fn wrong_for(self, row: u32) -> Fail {
        var is_open = false
        for e in self.errors {
            if e.row != row || e.is_of_instance || is_of_copy(e.kind) { continue }
            if e.kind != ErrorKind.NoTrait { return Fail.Reported }
            is_open = true
        }
        if is_open { Fail.Open } else { Fail.Reported }
    }

    // A `type` of the program that was made since there were `first` cannot have a field that only lends. That is known when all types
    // are there, as they may contain each other. Says it at the types that others with such a field contain.
    fn check_lent_fields(inout self, s: Sources, first: usize, row: u32) -> Result[bool, Fail] {
        var lent = List[u32].new()
        for i in first..self.made_types.len() {
            let ty = self.made_types[checked i]
            if self.is_std(ty) || self.size_of(ty) == Size.Broken { continue }
            if self.lent_field(s, ty, [NONE][..], true)?.is_some() { lent.push(ty) }
        }
        if lent.is_empty() { return Ok(false) }
        self.forget_fields(row)
        var is_said = false
        for i in 0..lent.len() {
            match self.lent_field(s, lent[i], lent[..], false)? {
                Some(at) => {
                    is_said = true
                    // Once for all arguments that a generic type is used with.
                    if self.said_lent.insert(self.pool.item(lent[i]).a * 2 + (if self.has_param(lent[i]) { 1 } else { 0 })) {
                        let count = self.errors.len()
                        let _ = self.stores_view(s, self.pool.item(lent[i]).a, at.0, at.1)
                        if !self.has_param(lent[i]) { for e in count..self.errors.len() { self.errors[e].is_of_instance = true } }
                    }
                }
                None => {}
            }
        }
        // Each one because of the others.
        if !is_said {
            for i in 0..lent.len() {
                if self.contains_one(s, lent[i], NONE, [NONE][..]) { continue }
                let at = self.lent_field(s, lent[i], [NONE][..], true)?.unwrap()
                let _ = self.stores_view(s, self.pool.item(lent[i]).a, at.0, at.1)
                break
            }
        }
        for ty in lent { self.break_type(ty) }
        Ok(true)
    }

    // The first field of a type that only lends, and its type. If not `any`, it has none of the `others` in it and none that is broken.
    fn lent_field(inout self, s: Sources, ty: u32, others: Slice[u32], any: bool) -> Result[Option[(usize, u32)], Fail] {
        let row = self.pool.item(ty).a
        for i in 0..self.of(row).len() {
            let field = self.of(row)[checked i]
            let made = match self.replaced(s, field, ty) {
                Some(made) => made,
                None => return Err(Fail.Open),
            }
            var seen = List[u32].new()
            if self.lends(s, made, &seen)? && (any || !self.contains_one(s, made, ty, others)) { return Ok(Some((i, made))) }
        }
        Ok(None)
    }

    // Whether a value of the type has a broken type of the program in it, or one of `others` that is not `but`: not behind a pointer,
    // or as a type argument.
    fn contains_one(inout self, s: Sources, ty: u32, but: u32, others: Slice[u32]) -> bool {
        var seen = List[u32].new()
        self.contains_in(s, ty, but, others, &seen)
    }

    fn contains_in(inout self, s: Sources, ty: u32, but: u32, others: Slice[u32], inout seen: List[u32]) -> bool {
        let item = self.pool.item(ty)
        if item.kind == Kind.Array { return self.contains_in(s, item.a, but, others, &seen) }
        if item.kind != Kind.Tuple && item.kind != Kind.Declared { return false }
        if item.kind == Kind.Declared {
            for known in seen { if known == ty { return false } }
            seen.push(ty)
        }
        let is_type = item.kind == Kind.Declared && self.decls.rows[checked item.a.to_usize()].kind == NodeKind.Type
        if is_type && (self.size_of(ty) == Size.Broken || (ty != but && others.iter().any(fn(other) => other == ty))) { return true }
        if item.kind == Kind.Tuple || is_type {
            for i in 0..self.pool.list(item).len() {
                let part = self.pool.list(item)[checked i]
                if self.contains_in(s, part, but, others, &seen) { return true }
            }
        }
        if item.kind == Kind.Tuple { return false }
        for i in 0..self.of(item.a).len() {
            let field = self.of(item.a)[checked i]
            match self.replaced(s, field, ty) {
                Some(made) => { if self.contains_in(s, made, but, others, &seen) { return true } }
                None => {}
            }
        }
        false
    }

    // The error for field `number` of a row, all variants one behind the other, whose type lends with the arguments that are used.
    fn stores_view(inout self, s: Sources, id: u32, number: usize, ty: u32) -> Result[(), Fail] {
        let at = self.spot(s, id)
        let place = Place(row: id, module: self.decls.module(self.decls.rows[checked id.to_usize()]), part: at.part, is_shown: true, is_form: false)
        let is_enum = at.decl.kind == NodeKind.Enum
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        var next = 0usize
        for m in 0..count {
            let member = s.file(at.which).tree.number(at.part, from + m)
            let (first, fields) = if is_enum { s.file(at.which).tree.inside(at.part, s.file(at.which).tree.node(at.part, member)) } else { (from + m, 1) }
            if number < next + fields.to_usize() {
                let node = s.file(at.which).tree.number(at.part, first + (number - next).wrapping_to_u32())
                let _ = self.fail(s, place, if is_enum { ErrorKind.InVariant } else { ErrorKind.InField }, node, s.file(at.which).tree.node(at.part, member).a, id, ty)?
            }
            next += fields.to_usize()
        }
        Err(Fail.Open)
    }

    // Whether there is an error about a field of this type that lends.
    pub fn says_lent(self, id: u32) -> bool {
        self.errors.iter().any(fn(e) => e.row == id && (e.kind == ErrorKind.InField || e.kind == ErrorKind.InVariant))
    }

    // Whether an error is about a field that lends only with some arguments, in a type that heads with type parameters use so too.
    // Rust says it for the first use that it finds.
    pub fn is_of_lent(self, e: HeadError) -> bool {
        (e.kind == ErrorKind.InField || e.kind == ErrorKind.InVariant) && self.lent.contains(e.row)
    }

    // Makes what is written in a type, from the inside out.
    fn make_parts(inout self, s: Sources, ty: u32) -> Result[(), Fail] {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Slice => return self.make_parts(s, item.a),
            Kind.SliceMut => return self.make_parts(s, item.a),
            Kind.Ptr => return self.make_parts(s, item.a),
            Kind.Array => return self.make_parts(s, item.a),
            Kind.Tuple => {}
            Kind.CFnType => {}
            Kind.FnType => {}
            Kind.BoxedFn => {}
            Kind.Declared => {
                match self.size_of(ty) {
                    Size.Unknown => {}
                    Size.Broken => return Err(Fail.Reported),
                    _ => return Ok(()),
                }
            }
            _ => return Ok(()),
        }
        let count = self.pool.list(item).len()
        let is_function = item.kind != Kind.Tuple && item.kind != Kind.Declared
        for i in 0..count {
            // The result of a function is in front, but Rust makes it last.
            let at = if is_function { (i + 1) % count } else { i }
            let part = self.pool.list(item)[checked at]
            self.make_parts(s, part)?
        }
        if item.kind == Kind.Declared { self.make(s, ty) } else { Ok(()) }
    }

    // How many of the last `open` types come from the row.
    fn count_recent(self, row: u32, open: usize) -> usize {
        var found = 0usize
        for ty in self.made_types.iter().rev().take(open) { if self.pool.item(ty).a == row { found += 1 } }
        for ty in self.made_enums.iter().rev().take(open) { if self.pool.item(ty).a == row { found += 1 } }
        found
    }

    // Where in `path` the types start that contain each other, if it leads to some. Then it ends with the last one.
    fn find_cycle(inout self, s: Sources, ty: u32, inout path: List[u32]) -> Option[usize] {
        for (i, open) in path.iter().enumerate() { if open == ty { return Some(i) } }
        if self.size_of(ty) != Size.Made { return None }
        self.set_size(ty, Size.Right)
        path.push(ty)
        let row = self.pool.item(ty).a
        for i in 0..self.of(row).len() {
            let field = self.of(row)[checked i]
            match self.replaced(s, field, ty) {
                Some(made) => {
                    let found = self.find_cycle_in(s, made, &path)
                    if found.is_some() { return found }
                }
                None => {}
            }
        }
        let _ = path.pop()
        None
    }

    // In the values that are in a value of the type, and not behind a pointer.
    fn find_cycle_in(inout self, s: Sources, ty: u32, inout path: List[u32]) -> Option[usize] {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Array => self.find_cycle_in(s, item.a, &path),
            Kind.Declared => self.find_cycle(s, ty, &path),
            Kind.Tuple => {
                for i in 0..self.pool.list(item).len() {
                    let part = self.pool.list(item)[checked i]
                    let found = self.find_cycle_in(s, part, &path)
                    if found.is_some() { return found }
                }
                None
            }
            _ => None,
        }
    }

    // The error for types that contain each other, at the one that is declared first; best at one without arguments.
    fn no_size(inout self, s: Sources, cycle: Slice[u32]) {
        let count = cycle.len()
        var (first, best) = (0usize, 1u64 << 63u64)
        var has_end = false
        for (i, ty) in cycle.iter().enumerate() {
            let item = self.pool.item(ty)
            if self.decls.rows[checked item.a.to_usize()].kind == NodeKind.Enum { has_end = true }
            var key = item.a.to_u64()
            if self.pool.list(item).len() > 0 { key |= 1u64 << 32u64 }
            if self.is_std(ty) || key >= best { continue }
            first = i
            best = key
        }
        let from = cycle[checked first]
        let next = cycle[checked (first + 1) % count]
        var other = from
        for i in 1..count {
            let ty = cycle[checked (first + i) % count]
            if other == from && !self.is_std(ty) { other = ty }
        }
        for ty in cycle { self.break_type(ty) }
        if self.names_broken(from) || self.names_broken(other) { return }
        let row = self.pool.item(from).a
        let node = self.field_with(s, from, next)
        let name = self.decls.rows[checked row.to_usize()].name
        self.errors.push(HeadError(from: NONE, to: NONE, kind: if has_end { ErrorKind.NoSize } else { ErrorKind.NoEnd }, row: row, node: node, name: name, other: other, ty: from, fix: NONE, is_of_instance: self.by.is_some()))
    }

    pub fn is_std(self, ty: u32) -> bool {
        self.decls.module(self.decls.rows[checked self.pool.item(ty).a.to_usize()]) == STD
    }

    // The node of the first field of `of` with a value of type `ty` in it.
    fn field_with(inout self, s: Sources, of: u32, ty: u32) -> u32 {
        let id = self.pool.item(of).a
        let row = self.decls.rows[checked id.to_usize()]
        let which = row.file.to_usize()
        let part = s.file(which).tree.parts[checked self.decls.part(id)]
        let (from, count) = s.file(which).tree.inside(part, s.file(which).tree.declaration(part))
        var next = 0usize
        for v in 0..count {
            let member = s.file(which).tree.number(part, from + v)
            let (at, fields) = if row.kind == NodeKind.Enum { s.file(which).tree.inside(part, s.file(which).tree.node(part, member)) } else { (from + v, 1) }
            for f in 0..fields {
                let field = self.of(id)[checked next]
                next += 1
                match self.replaced(s, field, of) {
                    Some(made) => { if self.has_inside(made, ty) { return s.file(which).tree.number(part, at + f) } }
                    None => {}
                }
            }
        }
        NONE
    }

    fn has_inside(self, ty: u32, part: u32) -> bool {
        let item = self.pool.item(ty)
        if ty == part { return true }
        if item.kind == Kind.Array { return self.has_inside(item.a, part) }
        if item.kind == Kind.Tuple { for of in self.pool.list(item) { if self.has_inside(of, part) { return true } } }
        false
    }
}
