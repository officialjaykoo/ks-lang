// The bodies of `@derive(Encode, Decode)`, and those of tuples: what a value consists of, for any format.
//
// The methods are generic: a body is made for a type and a format, when a program uses both. It consists of calls of the functions at the
// end of `std/data.ks`, which know what a format is asked. The type alone says what can be wrong, so that is checked at its attribute.
//
// `encode` hands over the fields one after another. `decode` of a `type` is this, with a variable for each field:
//
//     __decode_fields(&from)?
//     var (id, name, count) = (None, None, 0)
//     count = __decode_next(&from, &id, 0, "id", count)?          // the fields in their order, without a search
//     count = __decode_next(&from, &name, 1, "name", count)?
//     var next = count
//     loop {                                                      // what is left: others, and those in another order
//         let k = __decode_which(&from, count, ["id", "name"][..], next)?
//         match k {
//             0 => __decode_field(&from, &id, "id")?,
//             1 => __decode_field(&from, &name, "name")?,
//             _ => break,
//         }
//         next = k + 1
//         count += 1
//     }
//     Ok(User(id: __field_there(&from, move id, "id")?, name: __field_there(&from, move name, "name")?))
//
// The values of a variant that have names are one value with these fields.

use base.ids.NO_ROW
use base.ids.RowId
use base.names
use check.decl.attributes
use check.ty.bounds
use check.body.check_bodies.Checker
use check.decl.decls.STD
use check.decl.heads.Fail
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.body.hir
use check.body.hir.Op
use check.decl.lookup
use check.decl.lookup.Method
use check.diag.mistakes.BodyError
use check.diag.mistakes.Wrong
use check.ty.check_types
use check.ty.check_types.Kind
use parse.files
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE

// The two parameters of `encode`, and the one of `decode`.
comptime let VALUE: u32 = 0
comptime let SINK: u32 = 1
comptime let SOURCE: u32 = 0

// Whether it is `decode[T, S]` of std, which calls the `decode` of `T`.
pub fn is_decode(h: Heads, item: u32) -> bool {
    let row = h.decls.rows[checked h.pool.item(item).row()]
    row.name == names.DECODE_METHOD && row.owner == NO_ROW && row.kind == NodeKind.Fn && h.decls.module(row) == STD
}

// A field that is written or read: its name for the format, and its type.
type Part {
    name: String,
    ty: u32,
}

impl Checker {
    // Whether each part of the type has the trait.
    pub fn check_data(inout self, inout h: Heads, s: Sources, ty: u32, lang: u32, at: tree.Node) -> Result[(), Fail] {
        let of = h.decls.std_item(lang)
        for i in 0..h.fields_of_any(s, ty)? {
            let part = h.field_of_any(s, ty, i)?
            if bounds.implements(&h, s, of, part)? { continue }
            var e = BodyError.new(Wrong.PartOfData, at.first, at.last)
            e.name = lang
            e.ty = part
            return Err(self.fail(e))
        }
        self.body.result = check_types.UNIT
        let _ = self.end_block(self.waiting.len(), NONE, check_types.UNIT, at)
        Ok(())
    }

    // The body of `item`, a method of `Encode` or `Decode` for the type `ty` and a format, or `decode` itself.
    pub fn data_body(inout self, inout h: Heads, s: Sources, item: u32, ty: u32, lang: u32, at: tree.Node) -> Result[(), Fail] {
        let format = h.pool.list(h.pool.item(item))[checked 1]
        let base = self.waiting.len()
        if lang == names.ENCODE {
            let _ = self.add_local(names.NO_NAME, ty, 0)
            let _ = self.add_local(names.NO_NAME, format, hir.IS_INOUT | hir.IS_VAR)
            self.body.params = 2
            self.body.result = check_types.UNIT
            self.encode_parts(&h, s, ty, at)?
            let _ = self.end_block(base, NONE, check_types.UNIT, at)
            return Ok(())
        }
        let _ = self.add_local(names.NO_NAME, format, hir.IS_INOUT | hir.IS_VAR)
        self.body.params = 1
        self.body.result = self.decode_result(&h, s, ty, format)?
        let made = if is_decode(h, item) {
            let of = h.method_of(h.decls.std_item(names.DECODE), names.DECODE_METHOD)
            h.pool.start()
            h.pool.push(ty)
            h.pool.push(format)
            let callee = h.pool.end_row(Kind.FnItem, of)
            let from = self.waiting.len()
            self.push_format(SOURCE, at)
            self.add(Op.Call, callee, self.end_list(from), self.body.result, at)
        } else if ty == check_types.UNIT {
            let from = self.waiting.len()
            self.push_format(SOURCE, at)
            self.call_std(&h, names.DECODE_UNIT, [format][..], from, self.body.result, at)?
        } else {
            let _ = h.fields_of_any(s, ty)?
            let of = h.pool.item(ty)
            if of.kind == Kind.Tuple {
                self.decode_tuple(&h, s, ty, at)?
            } else if h.decls.rows[checked of.row()].kind == NodeKind.Enum {
                self.decode_enum(&h, s, ty, at)?
            } else {
                let value = self.decode_fields(&h, s, ty, 0, h.fields_of_any(s, ty)?, NONE, at)?
                self.all_right(value, at)
            }
        }
        let _ = self.end_block(base, made, self.body.result, at)
        Ok(())
    }

    // `Result[ty, S.Error]`
    fn decode_result(inout self, inout h: Heads, s: Sources, ty: u32, format: u32) -> Result[u32, Fail] {
        let of = h.decls.std_item(names.DECODE)
        h.pool.start()
        h.pool.push(format)
        let own = h.pool.end(Kind.Tuple, 0)
        let types = self.waiting.len()
        // The error is that of the format, whatever the type is.
        lookup.push_types(&h, s, Method(row: h.method_of(of, names.DECODE_METHOD), of: of, imp: NO_ROW, own: own), ty, &self.waiting)?
        let result = self.waiting[checked types]
        self.waiting.truncate(types)
        Ok(result)
    }

    // Behind the name of the function its type arguments. Its arguments wait from `base` on.
    fn call_std(inout self, inout h: Heads, name: u32, of: Slice[u32], base: usize, result: u32, at: tree.Node) -> Result[u32, Fail] {
        let row = h.decls.std_own(name)
        if row == NO_ROW { return Err(Fail.Open) }
        h.pool.start()
        for ty in of { h.pool.push(ty) }
        let callee = h.pool.end_row(Kind.FnItem, row)
        let start = self.end_list(base)
        Ok(self.add(Op.Call, callee, start, result, at))
    }

    // The same for a function that gives a `Result`, with `?` behind the call. `ty` is what comes out of it.
    fn try_std(inout self, inout h: Heads, name: u32, of: Slice[u32], base: usize, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let result = self.result_of(&h, ty)
        let made = self.call_std(&h, name, of, base, result, at)?
        Ok(self.add(Op.Try, made, 0, ty, at))
    }

    fn result_of(self, inout h: Heads, ty: u32) -> u32 {
        let failure = h.pool.list(h.pool.item(self.body.result))[checked 1]
        h.pool.start()
        h.pool.push(ty)
        h.pool.push(failure)
        h.pool.end_row(Kind.Declared, self.std.result)
    }

    fn push_format(inout self, local: u32, at: tree.Node) {
        let place = self.bound(local, at)
        self.waiting.push(self.add(Op.Inout, place, 0, self.ty(place), at))
    }

    fn push_local(inout self, local: u32, at: tree.Node) {
        self.waiting.push(self.bound(local, at))
    }

    fn push_size(inout self, inout h: Heads, value: usize, at: tree.Node) {
        self.waiting.push(self.size(&h, value, at))
    }

    fn size(inout self, inout h: Heads, value: usize, at: tree.Node) -> u32 {
        let id = h.pool.int(check_types.USIZE, value.to_u128())
        self.add(Op.Value, id, 0, check_types.USIZE, at)
    }

    fn push_name(inout self, inout h: Heads, text: Str, at: tree.Node) {
        let value = h.pool.str_value(text)
        self.waiting.push(self.add(Op.Value, value, 0, check_types.STR, at))
    }

    // `[names][..]`
    fn push_all_names(inout self, inout h: Heads, all: List[String], at: tree.Node) {
        let base = self.waiting.len()
        for name in all { self.push_name(&h, name.as_str(), at) }
        let start = self.end_list(base)
        let list = self.add(Op.Array, start, 0, h.pool.sized(Kind.Array, check_types.STR, h.pool.int(check_types.USIZE, all.len().to_u128())), at)
        let range = self.push_extra(NONE)
        self.body.extra.push(NONE)
        self.waiting.push(self.add(Op.Slice, list, range, h.pool.of_type(Kind.Slice, check_types.STR), at))
    }

    fn all_right(inout self, value: u32, at: tree.Node) -> u32 {
        let base = self.waiting.len()
        self.waiting.push(value)
        self.add(Op.Variant, self.end_list(base), 0, self.body.result, at)
    }

    // Fields `first` to `first + count` of a type, or of the variant `of`.
    fn parts_of(self, inout h: Heads, s: Sources, ty: u32, first: usize, count: usize, of: u32) -> Result[List[Part], Fail] {
        var all = List[Part].with_capacity(count)
        let row = h.pool.item(ty).row()
        let at = h.spot(s, row)
        var (from, _) = s.file(at.which).tree.inside(at.part, at.decl)
        if of != NONE { from = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + of)).b + 1 }
        for i in 0..count {
            let node = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + i.wrapping_to_u32()))
            let given = attributes.outside_name(s.file(at.which), at.part, node)
            let name = if given == NONE { h.tables.names.name(node.a) } else { files.text_at(s.file(at.which), at.part, given) }
            all.push(Part(name: name.to_string(), ty: h.field(s, ty, first + i)?))
        }
        Ok(all)
    }

    // The name outside of the program for variant `i` of an enum.
    fn variant_name(self, h: Heads, s: Sources, row: RowId, i: u32) -> String {
        let at = h.spot(s, row)
        let from = s.file(at.which).tree.inside(at.part, at.decl).0
        let node = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + i))
        let given = attributes.outside_name(s.file(at.which), at.part, node)
        (if given == NONE { h.tables.names.name(node.a) } else { files.text_at(s.file(at.which), at.part, given) }).to_string()
    }

    // Whether the values of a variant have names.
    fn has_names(self, h: Heads, s: Sources, ty: u32, variant: u32) -> bool {
        let at = h.spot(s, h.pool.item(ty).row())
        let list = s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, s.file(at.which).tree.inside(at.part, at.decl).0 + variant)).b
        s.file(at.which).tree.number(at.part, list) > 0 && s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, list + 1)).a != names.NO_NAME
    }

    fn encode_parts(inout self, inout h: Heads, s: Sources, ty: u32, at: tree.Node) -> Result[(), Fail] {
        let format = self.body.locals[checked SINK.to_usize()].ty
        if ty == check_types.UNIT {
            let base = self.waiting.len()
            self.push_format(SINK, at)
            let made = self.call_std(&h, names.ENCODE_UNIT, [format][..], base, check_types.UNIT, at)?
            self.waiting.push(made)
            return Ok(())
        }
        let count = h.fields_of_any(s, ty)?
        let item = h.pool.item(ty)
        if item.kind == Kind.Declared && h.decls.rows[checked item.row()].kind == NodeKind.Enum { return self.encode_enum(&h, s, ty, at) }
        let is_tuple = item.kind == Kind.Tuple
        var values = List[u32].with_capacity(count)
        for i in 0..count { values.push(self.part(&h, s, ty, VALUE, i, at)?) }
        if is_tuple { return self.encode_values(&h, names.ENCODE_LIST, names.ENCODE_LIST_END, format, values, at) }
        let parts = self.parts_of(&h, s, ty, 0, count, NONE)?
        self.encode_fields(&h, format, parts, values, at)
    }

    // A call of a function that only gets the format and a number.
    fn push_step(inout self, inout h: Heads, name: u32, format: u32, count: usize, at: tree.Node) -> Result[(), Fail] {
        let base = self.waiting.len()
        self.push_format(SINK, at)
        self.push_size(&h, count, at)
        let made = self.call_std(&h, name, [format][..], base, check_types.UNIT, at)?
        self.waiting.push(made)
        Ok(())
    }

    fn encode_values(inout self, inout h: Heads, begin: u32, end: u32, format: u32, values: List[u32], at: tree.Node) -> Result[(), Fail] {
        if begin != NONE { self.push_step(&h, begin, format, values.len(), at)? }
        for (i, value) in values.iter().enumerate() {
            let base = self.waiting.len()
            self.waiting.push(value)
            self.push_format(SINK, at)
            self.push_size(&h, i, at)
            let made = self.call_std(&h, names.ENCODE_ITEM, [self.ty(value), format][..], base, check_types.UNIT, at)?
            self.waiting.push(made)
        }
        self.push_step(&h, end, format, values.len(), at)
    }

    fn encode_fields(inout self, inout h: Heads, format: u32, parts: List[Part], values: List[u32], at: tree.Node) -> Result[(), Fail] {
        self.push_step(&h, names.ENCODE_FIELDS, format, parts.len(), at)?
        for (i, value) in values.iter().enumerate() {
            let base = self.waiting.len()
            self.waiting.push(value)
            self.push_format(SINK, at)
            self.push_size(&h, i, at)
            self.push_name(&h, parts[checked i].name.as_str(), at)
            let made = self.call_std(&h, names.ENCODE_FIELD, [self.ty(value), format][..], base, check_types.UNIT, at)?
            self.waiting.push(made)
        }
        self.push_step(&h, names.ENCODE_FIELDS_END, format, parts.len(), at)
    }

    fn encode_enum(inout self, inout h: Heads, s: Sources, ty: u32, at: tree.Node) -> Result[(), Fail] {
        let format = self.body.locals[checked SINK.to_usize()].ty
        let row = h.pool.item(ty).row()
        let value = self.whole(ty, VALUE, at)
        let base = self.waiting.len()
        for i in 0..h.member_count(s, row) {
            let of = h.member_at(s, row, i)
            let (pattern, first) = self.variant_pattern(&h, s, ty, i, true, at)?
            self.waiting.push(pattern)
            let block = self.waiting.len()
            let is_named = self.has_names(h, s, ty, i)
            let count = if is_named { 1 } else { of.count.to_usize() }
            let call = self.waiting.len()
            self.push_format(SINK, at)
            self.push_size(&h, i.to_usize(), at)
            self.push_name(&h, self.variant_name(h, s, row, i).as_str(), at)
            self.push_size(&h, count, at)
            let made = self.call_std(&h, names.ENCODE_VARIANT, [format][..], call, check_types.UNIT, at)?
            self.waiting.push(made)
            var values = List[u32].new()
            for k in 0..of.count { values.push(self.bound(first + k, at)) }
            if is_named {
                let parts = self.parts_of(&h, s, ty, of.first.to_usize(), of.count.to_usize(), i)?
                self.encode_fields(&h, format, parts, values, at)?
                self.push_step(&h, names.ENCODE_VARIANT_END, format, 1, at)?
            } else if of.count == 1 {
                let call = self.waiting.len()
                self.waiting.push(values[checked 0])
                self.push_format(SINK, at)
                let made = self.call_std(&h, names.ENCODE_VALUE, [self.ty(values[checked 0]), format][..], call, check_types.UNIT, at)?
                self.waiting.push(made)
                self.push_step(&h, names.ENCODE_VARIANT_END, format, 1, at)?
            } else {
                self.encode_values(&h, NONE, names.ENCODE_VARIANT_END, format, values, at)?
            }
            let made = self.end_block(block, NONE, check_types.UNIT, at)
            self.waiting.push(made)
        }
        // An `enum` without variants has no values.
        if self.waiting.len() == base { return Ok(()) }
        let made = self.end_match(value, base, check_types.UNIT, at)
        self.waiting.push(made)
        Ok(())
    }

    // A new variable with a value.
    fn put_in_local(inout self, value: u32, flags: u32, at: tree.Node) -> u32 {
        let local = self.add_local(names.NO_NAME, self.ty(value), flags)
        self.waiting.push(self.add(Op.Let, local, value, check_types.UNIT, at))
        local
    }

    fn assign(inout self, local: u32, value: u32, at: tree.Node) {
        let place = self.bound(local, at)
        self.waiting.push(self.add(Op.Assign, place, value, check_types.UNIT, at))
    }

    fn taken(inout self, local: u32, at: tree.Node) -> u32 {
        let place = self.bound(local, at)
        self.add(Op.Move, place, hir.IS_UNMARKED, self.ty(place), at)
    }

    // The value of a `type`, or of the variant `of` whose values have names. The statements before it wait.
    fn decode_fields(inout self, inout h: Heads, s: Sources, ty: u32, first: usize, count: usize, of: u32, at: tree.Node) -> Result[u32, Fail] {
        let format = self.body.locals[checked SOURCE.to_usize()].ty
        let parts = self.parts_of(&h, s, ty, first, count, of)?
        var all = List[String].with_capacity(count)
        for part in parts { all.push(part.name.clone()) }

        let base = self.waiting.len()
        self.push_format(SOURCE, at)
        let begin = self.try_std(&h, names.DECODE_FIELDS, [format][..], base, check_types.UNIT, at)?
        self.waiting.push(begin)

        var slots = List[u32].with_capacity(count)
        for part in parts {
            h.pool.start()
            h.pool.push(part.ty)
            let slot = h.pool.end_row(Kind.Declared, self.std.option)
            let nothing = self.end_list(self.waiting.len())
            let none = self.add(Op.Variant, nothing, 1, slot, at)
            slots.push(self.put_in_local(none, hir.IS_VAR, at))
        }
        let done = self.put_in_local(self.size(&h, 0, at), hir.IS_VAR, at)
        for (i, part) in parts.iter().enumerate() {
            let base = self.waiting.len()
            self.push_format(SOURCE, at)
            self.push_format(slots[checked i], at)
            self.push_size(&h, i, at)
            self.push_name(&h, part.name.as_str(), at)
            self.push_local(done, at)
            let made = self.try_std(&h, names.DECODE_NEXT, [part.ty, format][..], base, check_types.USIZE, at)?
            self.assign(done, made, at)
        }
        let next = self.put_in_local(self.bound(done, at), hir.IS_VAR, at)
        self.decode_rest(&h, format, parts, all, slots, done, next, at)?

        let base = self.waiting.len()
        for (i, part) in parts.iter().enumerate() {
            let call = self.waiting.len()
            let item = h.pool.item(part.ty)
            if item.kind == Kind.Declared && item.row() == self.std.option {
                let inner = h.pool.list(item)[checked 0]
                self.waiting.push(self.taken(slots[checked i], at))
                let made = self.call_std(&h, names.FIELD_OR_NONE, [inner][..], call, part.ty, at)?
                self.waiting.push(made)
                continue
            }
            self.push_format(SOURCE, at)
            self.waiting.push(self.taken(slots[checked i], at))
            self.push_name(&h, part.name.as_str(), at)
            let made = self.try_std(&h, names.FIELD_THERE, [part.ty, format][..], call, part.ty, at)?
            self.waiting.push(made)
        }
        let start = self.end_list(base)
        Ok(if of == NONE { self.add(Op.Make, start, 0, ty, at) } else { self.add(Op.Variant, start, of, ty, at) })
    }

    // The loop for the fields that did not come in their order.
    fn decode_rest(inout self, inout h: Heads, format: u32, parts: List[Part], all: List[String], slots: List[u32], done: u32, next: u32, at: tree.Node) -> Result[(), Fail] {
        let block = self.waiting.len()
        let base = self.waiting.len()
        self.push_format(SOURCE, at)
        self.push_local(done, at)
        self.push_all_names(&h, all, at)
        self.push_local(next, at)
        let which = self.try_std(&h, names.DECODE_WHICH, [format][..], base, check_types.USIZE, at)?
        let k = self.put_in_local(which, 0, at)
        let arms = self.waiting.len()
        for (i, part) in parts.iter().enumerate() {
            self.waiting.push(self.add(Op.IntPattern, i.wrapping_to_u32(), 0, check_types.USIZE, at))
            let base = self.waiting.len()
            self.push_format(SOURCE, at)
            self.push_format(slots[checked i], at)
            self.push_name(&h, part.name.as_str(), at)
            let made = self.try_std(&h, names.DECODE_FIELD, [part.ty, format][..], base, check_types.UNIT, at)?
            self.waiting.push(made)
        }
        self.waiting.push(self.add(Op.AnyPattern, 0, 0, check_types.USIZE, at))
        self.waiting.push(self.add(Op.Break, 0, 0, check_types.UNIT, at))
        let value = self.bound(k, at)
        let made = self.end_match(value, arms, check_types.UNIT, at)
        self.waiting.push(made)
        for (to, from) in [(next, k), (done, done)][..] {
            let (l, r) = (self.bound(from, at), self.size(&h, 1, at))
            let sum = self.add(Op.Add, l, r, check_types.USIZE, at)
            self.assign(to, sum, at)
        }
        let body = self.end_block(block, NONE, check_types.UNIT, at)
        self.waiting.push(self.add(Op.Loop, body, 1, check_types.UNIT, at))
        Ok(())
    }

    fn decode_tuple(inout self, inout h: Heads, s: Sources, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let format = self.body.locals[checked SOURCE.to_usize()].ty
        let count = h.fields_of_any(s, ty)?
        let base = self.waiting.len()
        self.push_format(SOURCE, at)
        let begin = self.try_std(&h, names.DECODE_LIST, [format][..], base, check_types.USIZE, at)?
        let len = self.put_in_local(begin, 0, at)
        var values = List[u32].with_capacity(count)
        for i in 0..count {
            let part = h.field_of_any(s, ty, i)?
            let base = self.waiting.len()
            self.push_format(SOURCE, at)
            self.push_size(&h, i, at)
            self.push_local(len, at)
            self.push_size(&h, count, at)
            let made = self.try_std(&h, names.VALUE_OF_LIST, [part, format][..], base, part, at)?
            values.push(self.put_in_local(made, 0, at))
        }
        let base = self.waiting.len()
        self.push_format(SOURCE, at)
        self.push_local(len, at)
        self.push_size(&h, count, at)
        let end = self.try_std(&h, names.END_OF_LIST, [format][..], base, check_types.UNIT, at)?
        self.waiting.push(end)
        let base = self.waiting.len()
        for value in values { self.waiting.push(self.taken(value, at)) }
        let made = self.add(Op.Tuple, self.end_list(base), 0, ty, at)
        Ok(self.all_right(made, at))
    }

    fn decode_enum(inout self, inout h: Heads, s: Sources, ty: u32, at: tree.Node) -> Result[u32, Fail] {
        let format = self.body.locals[checked SOURCE.to_usize()].ty
        let row = h.pool.item(ty).row()
        let count = h.member_count(s, row)
        var all = List[String].new()
        for i in 0..count {
            all.push(self.variant_name(h, s, row, i))
        }
        let base = self.waiting.len()
        self.push_format(SOURCE, at)
        self.push_all_names(&h, all, at)
        // It is one of them.
        let which = self.try_std(&h, names.DECODE_VARIANT, [format][..], base, check_types.USIZE, at)?
        let arms = self.waiting.len()
        for i in 0..count {
            let of = h.member_at(s, row, i)
            self.waiting.push(if i + 1 == count { self.add(Op.AnyPattern, 0, 0, check_types.USIZE, at) } else { self.add(Op.IntPattern, i, 0, check_types.USIZE, at) })
            let block = self.waiting.len()
            let is_named = self.has_names(h, s, ty, i)
            let several = if is_named { 1 } else { of.count.to_usize() }
            self.values_step(&h, names.DECODE_VALUES, format, several, at)?
            var made = NONE
            if is_named {
                let value = self.decode_fields(&h, s, ty, of.first.to_usize(), of.count.to_usize(), i, at)?
                let kept = self.put_in_local(value, 0, at)
                self.values_step(&h, names.DECODE_VALUES_END, format, several, at)?
                made = self.taken(kept, at)
            } else {
                var values = List[u32].new()
                for k in 0..several {
                    let part = h.field(s, ty, of.first.to_usize() + k)?
                    let base = self.waiting.len()
                    self.push_format(SOURCE, at)
                    self.push_size(&h, k, at)
                    self.push_size(&h, several, at)
                    let value = self.try_std(&h, names.DECODE_VALUE, [part, format][..], base, part, at)?
                    values.push(self.put_in_local(value, 0, at))
                }
                self.values_step(&h, names.DECODE_VALUES_END, format, several, at)?
                let base = self.waiting.len()
                for value in values { self.waiting.push(self.taken(value, at)) }
                made = self.add(Op.Variant, self.end_list(base), i, ty, at)
            }
            let right = self.all_right(made, at)
            let arm = self.end_block(block, right, self.body.result, at)
            self.waiting.push(arm)
        }
        Ok(self.end_match(which, arms, self.body.result, at))
    }

    fn values_step(inout self, inout h: Heads, name: u32, format: u32, count: usize, at: tree.Node) -> Result[(), Fail] {
        let base = self.waiting.len()
        self.push_format(SOURCE, at)
        self.push_size(&h, count, at)
        let made = self.try_std(&h, name, [format][..], base, check_types.UNIT, at)?
        self.waiting.push(made)
        Ok(())
    }
}
