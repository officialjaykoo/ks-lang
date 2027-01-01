// Types as errors show them.

use base.ids.NO_ROW
use base.ids.ROOT
use base.ids.RowId
use base.names
use base.names.Names
use check.ty.abilities.is_value
use check.body.check_exprs
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.eval.comptime_exprs
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree
use parse.tree.NONE

impl Heads {
    // The type as errors show it. `from` is `NONE`, or the method whose signature has to be another one: then it is as it can
    // be written there.
    pub fn push_type(self, ty: u32, from: RowId, s: Sources, all: Names, inout buf: String) {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => {
                if ty == check_types.UNIT { buf.push_str("()") }
                if ty == check_types.NEVER { buf.push_str("Never") }
                if ty == check_types.STR { buf.push_str("Str") }
                if ty == check_types.UNIT_VALUE { buf.push_str("unit") }
                if ty == check_types.FALSE { buf.push_str("false") }
                if ty == check_types.TRUE { buf.push_str("true") }
                if ty >= check_types.BOOL && ty <= check_types.F64 { buf.push_str(all.name(ty - check_types.BOOL + names.BOOL)) }
            }
            Kind.SmallInt => buf.write_format(f"{item.b}"),
            Kind.BigInt => {
                let bits = self.pool.int_bits(item)
                if check_exprs.is_signed(item.a) && bits.wrapping_to_i128() < 0 { buf.write_format(f"n{0u128 - bits}") } else { buf.write_format(f"{bits}") }
            }
            Kind.Ptr => {
                buf.push('*')
                self.push_type(item.a, from, s, all, &buf)
            }
            // Without the bound `Copy` it stays in its container.
            Kind.Lent => {
                buf.push_str("let ")
                self.push_type(item.a, from, s, all, &buf)
            }
            Kind.LetPlace => {
                buf.push_str("let ")
                self.push_type(item.a, from, s, all, &buf)
            }
            Kind.InoutPlace => {
                buf.push_str("inout ")
                self.push_type(item.a, from, s, all, &buf)
            }
            Kind.Slice => self.push_built_in("Slice", item, from, s, all, &buf),
            Kind.SliceMut => self.push_built_in("SliceMut", item, from, s, all, &buf),
            Kind.Array => self.push_built_in("Array", item, from, s, all, &buf),
            Kind.Simd => self.push_built_in("Simd", item, from, s, all, &buf),
            Kind.Mask => self.push_built_in("Mask", item, from, s, all, &buf),
            Kind.Tuple => {
                buf.push('(')
                self.push_types(self.pool.list(item), from, s, all, &buf)
                buf.push(')')
            }
            Kind.FnType => {
                self.push_function("fn(", item, from, s, all, &buf)
                push_marks(item.a, " + ", &buf)
            }
            Kind.Param => buf.push_str(if self.callable_of(s, ty) == NONE { all.name(self.param_name(s, item)) } else { "fn" }),
            Kind.Member => {
                self.push_type(item.a, from, s, all, &buf)
                buf.write_format(f".{all.name(item.b)}")
            }
            Kind.CFnType => self.push_function("extern \"C\" fn(", item, from, s, all, &buf),
            Kind.BoxedFn => {
                self.push_function("Box[fn(", item, from, s, all, &buf)
                push_marks(item.a, " + ", &buf)
                buf.push(']')
            }
            Kind.Declared => {
                let row = self.decls.rows[checked item.row()]
                let module = self.decls.module(row)
                let is_far = if from == NO_ROW { module > ROOT } else { module != STD && !self.can_write(s, item.row(), from) }
                if is_far { buf.write_format(f"{s.module(module).name}.") }
                buf.push_str(all.name(row.name))
                let args = self.pool.list(item)
                if args.len() > 0 {
                    buf.push('[')
                    self.push_types(args, from, s, all, &buf)
                    buf.push(']')
                }
            }
            // Rust has a number for each. This one only tells them apart.
            Kind.Closure => buf.write_format(f"closure#{item.a}"),
            Kind.FnItem => buf.write_format(f"fn#{item.a}"),
            Kind.CharValue => buf.write_format(f"c{item.a.try_to_char().unwrap_or(' ')}"),
            Kind.Float => buf.write_format(f"f{self.pool.float_bits(item):x}"),
            Kind.StrValue => buf.write_format(f"s{hashed(HASH, self.pool.str_text(item)):x}"),
            Kind.ArrayValue => {
                let parts = self.pool.list(item)
                var hash = HASH
                for part in parts {
                    var text = String.new()
                    self.push_type(part, from, s, all, &text)
                    hash = (hashed(hash, text.as_str()) ^ 0xFFu64).wrapping_mul(PRIME)
                }
                buf.write_format(f"a{parts.len()}_{hash:x}")
            }
            Kind.Later => self.push_later(s, ty, all, &buf),
            Kind.Sum => {
                let sides = self.pool.list(item)
                self.push_type(sides[checked 0], from, s, all, &buf)
                buf.write_format(f" {comptime_exprs.sign(item.a)} ")
                self.push_type(sides[checked 1], from, s, all, &buf)
            }
            Kind.TupleValue => {
                buf.push('t')
                self.push_parts(self.pool.list(item), from, s, all, &buf)
            }
            // Rust has a number for the type too, which nobody else knows.
            _ => {
                buf.push(if item.kind == Kind.EnumValue { 'E' } else { 'S' })
                self.push_parts(self.pool.list(item)[checked (if item.kind == Kind.EnumValue { 1 } else { 0 })..], from, s, all, &buf)
            }
        }
    }

    // The name of a type parameter: `Io` for that behind `io: Io`.
    pub fn param_name(self, s: Sources, item: check_types.Item) -> u32 {
        if item.b == check_types.SELF { return names.SELF_TYPE }
        let at = self.spot(s, item.row())
        let id = self.generic(s.file(at.which), at, item.b)
        if id == NONE { names.IO } else { s.file(at.which).tree.node(at.part, id).a }
    }

    // Whether the name of a type alone means it in the module of the method `from`.
    pub fn can_write(self, s: Sources, row: RowId, from: RowId) -> bool {
        let of = self.decls.rows[checked from]
        let name = self.decls.rows[checked row].name
        for id in [from, of.owner][..] {
            if id == NO_ROW { continue }
            let at = self.spot(s, id)
            let (generics, count) = s.file(at.which).tree.generics(at.part, at.decl)
            for g in 0..count { if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, generics + g)).a == name { return false } }
        }
        self.look_up(self.decls.module(of), name, false) == (row, true)
    }

    // The same for all in a type.
    pub fn can_write_type(self, s: Sources, ty: u32, from: RowId) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => true,
            Kind.Param => true,
            Kind.SmallInt => true,
            Kind.BigInt => true,
            Kind.Later => false,
            Kind.Sum => false,
            Kind.Member => self.can_write_type(s, item.a, from),
            Kind.Slice => self.can_write_type(s, item.a, from),
            Kind.SliceMut => self.can_write_type(s, item.a, from),
            Kind.Ptr => self.can_write_type(s, item.a, from),
            Kind.Array => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            Kind.Simd => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            Kind.Mask => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            _ => {
                if is_value(item.kind) { return false }
                if item.kind == Kind.Declared && !self.can_write(s, item.row(), from) { return false }
                for part in self.pool.list(item) { if !self.can_write_type(s, part, from) { return false } }
                true
            }
        }
    }

    fn push_parts(self, list: Slice[u32], from: RowId, s: Sources, all: Names, inout buf: String) {
        if list.is_empty() { buf.push('_') }
        for part in list {
            buf.push('_')
            self.push_type(part, from, s, all, &buf)
        }
    }

    fn push_types(self, list: Slice[u32], from: RowId, s: Sources, all: Names, inout buf: String) {
        for (i, ty) in list.iter().enumerate() {
            if i > 0 { buf.push_str(", ") }
            self.push_type(ty, from, s, all, &buf)
        }
    }

    fn push_built_in(self, name: Str, item: check_types.Item, from: RowId, s: Sources, all: Names, inout buf: String) {
        buf.push_str(name)
        buf.push('[')
        self.push_type(item.a, from, s, all, &buf)
        if item.kind != Kind.Slice && item.kind != Kind.SliceMut {
            buf.push_str(", ")
            self.push_type(item.b, from, s, all, &buf)
        }
        buf.push(']')
    }

    fn push_function(self, head: Str, item: check_types.Item, from: RowId, s: Sources, all: Names, inout buf: String) {
        let list = self.pool.list(item)
        buf.push_str(head)
        self.push_types(list[checked 1..], from, s, all, &buf)
        buf.push_str(") -> ")
        self.push_type(list[checked 0], from, s, all, &buf)
    }
}

// FNV-1a, as Rust makes the names of values.
comptime let HASH: u64 = 0xCBF2_9CE4_8422_2325
comptime let PRIME: u64 = 0x100_0000_01B3

fn hashed(from: u64, text: Str) -> u64 {
    var hash = from
    for b in text.bytes() { hash = (hash ^ b.to_u64()).wrapping_mul(PRIME) }
    hash
}

pub fn push_marks(marks: u32, before: Str, inout buf: String) {
    if marks & tree.SENDABLE_MARK != 0 { buf.write_format(f"{before}Sendable") }
    if marks & tree.SYNC_MARK != 0 {
        buf.push_str(if marks & tree.SENDABLE_MARK != 0 && before.is_empty() { " + " } else { before })
        buf.push_str("Sync")
    }
}
