// Types as errors show them.

use base.names
use base.names.Names
use check.decls.STD
use check.heads.Heads
use check.heads.Sources
use check.types
use check.types.Kind
use parse.tree
use parse.tree.NONE

impl Heads {
    // The type as errors show it. `from` is `NONE`, or the method whose signature has to be another one: then it is as it can
    // be written there.
    pub fn push_type(self, ty: u32, from: u32, s: Sources, all: Names, inout buf: String) {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => {
                if ty == types.UNIT { buf.push_str("()") }
                if ty == types.NEVER { buf.push_str("Never") }
                if ty == types.STR { buf.push_str("Str") }
                if ty >= types.BOOL && ty <= types.F64 { buf.push_str(all.name(ty - types.BOOL + names.BOOL)) }
            }
            Kind.SmallInt => buf.write_format(f"{item.b}"),
            Kind.BigInt => buf.write_format(f"{self.pool.int_bits(item)}"),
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
                let row = self.decls.rows[checked item.a.to_usize()]
                let module = self.decls.module(row)
                let is_far = if from == NONE { module > 1 } else { module != STD && !self.can_write(s, item.a, from) }
                if is_far { buf.write_format(f"{s.program.modules[checked module.to_usize() - 1].name}.") }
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
            _ => buf.push('_'),
        }
    }

    // The name of a type parameter: `Io` for that behind `io: Io`.
    pub fn param_name(self, s: Sources, item: types.Item) -> u32 {
        if item.b == types.SELF { return names.SELF_TYPE }
        let at = self.spot(s, item.a)
        let id = self.generic(s.file(at.which), at, item.b)
        if id == NONE { names.IO } else { s.file(at.which).tree.node(at.part, id).a }
    }

    // Whether the name of a type alone means it in the module of the method `from`.
    pub fn can_write(self, s: Sources, row: u32, from: u32) -> bool {
        let of = self.decls.rows[checked from.to_usize()]
        let name = self.decls.rows[checked row.to_usize()].name
        for id in [from, of.owner][..] {
            let at = self.spot(s, id)
            let (generics, count) = s.file(at.which).tree.generics(at.part, at.decl)
            for g in 0..count { if s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, generics + g)).a == name { return false } }
        }
        self.look_up(self.decls.module(of), name, false) == (row, true)
    }

    // The same for all in a type.
    pub fn can_write_type(self, s: Sources, ty: u32, from: u32) -> bool {
        let item = self.pool.item(ty)
        match item.kind {
            Kind.Fixed => true,
            Kind.Param => true,
            Kind.SmallInt => true,
            Kind.BigInt => true,
            Kind.CharValue => false,
            Kind.StrValue => false,
            Kind.Member => self.can_write_type(s, item.a, from),
            Kind.Slice => self.can_write_type(s, item.a, from),
            Kind.SliceMut => self.can_write_type(s, item.a, from),
            Kind.Ptr => self.can_write_type(s, item.a, from),
            Kind.Array => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            Kind.Simd => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            Kind.Mask => self.can_write_type(s, item.a, from) && self.can_write_type(s, item.b, from),
            _ => {
                if item.kind == Kind.Declared && !self.can_write(s, item.a, from) { return false }
                for part in self.pool.list(item) { if !self.can_write_type(s, part, from) { return false } }
                true
            }
        }
    }

    fn push_types(self, list: Slice[u32], from: u32, s: Sources, all: Names, inout buf: String) {
        for (i, ty) in list.iter().enumerate() {
            if i > 0 { buf.push_str(", ") }
            self.push_type(ty, from, s, all, &buf)
        }
    }

    fn push_built_in(self, name: Str, item: types.Item, from: u32, s: Sources, all: Names, inout buf: String) {
        buf.push_str(name)
        buf.push('[')
        self.push_type(item.a, from, s, all, &buf)
        if item.kind != Kind.Slice && item.kind != Kind.SliceMut {
            buf.push_str(", ")
            self.push_type(item.b, from, s, all, &buf)
        }
        buf.push(']')
    }

    fn push_function(self, head: Str, item: types.Item, from: u32, s: Sources, all: Names, inout buf: String) {
        let list = self.pool.list(item)
        buf.push_str(head)
        self.push_types(list[checked 1..], from, s, all, &buf)
        buf.push_str(") -> ")
        self.push_type(list[checked 0], from, s, all, &buf)
    }
}

pub fn push_marks(marks: u32, before: Str, inout buf: String) {
    if marks & tree.SENDABLE_MARK != 0 { buf.write_format(f"{before}Sendable") }
    if marks & tree.SYNC_MARK != 0 {
        buf.push_str(if marks & tree.SENDABLE_MARK != 0 && before.is_empty() { " + " } else { before })
        buf.push_str("Sync")
    }
}
