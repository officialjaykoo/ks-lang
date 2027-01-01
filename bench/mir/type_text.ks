// Types and values of the pool as text, and back. A text that is none stops the program.

use check.decl.decls
use base.ids.ModuleId
use base.ids.RowId
use base.names
use check.decl.heads
use check.decl.heads.Heads
use check.decl.heads.Sources
use base.names.Names
use parse.tree
use parse.tree.NodeKind
use parse.tree.NONE
use check.ty.check_types
use check.ty.check_types.Kind
use check.ty.check_types.Pool

// The text of the ids that are fixed.
comptime let FIXED: Array[Str, 23] = [
    "ERROR", "()", "Never", "bool", "char", "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64",
    "Str", "unit", "false", "true",
]

// What stands in front of the `[`. A `box` can have marks behind it, and `variant` its number.
comptime let WORDS: Array[Str, 19] = [
    "Slice", "SliceMut", "Ptr", "let", "inout", "Array", "Simd", "Mask", "type", "item", "closure", "tuple", "fn", "cfn", "box", "values", "array",
    "value", "variant",
]
comptime let KINDS: Array[Kind, 19] = [
    Kind.Slice, Kind.SliceMut, Kind.Ptr, Kind.LetPlace, Kind.InoutPlace, Kind.Array, Kind.Simd, Kind.Mask, Kind.Declared, Kind.FnItem, Kind.Closure,
    Kind.Tuple, Kind.FnType, Kind.CFnType, Kind.BoxedFn, Kind.TupleValue, Kind.ArrayValue, Kind.TypeValue, Kind.EnumValue,
]

// The numbers of words behind which there is one type, or a type and a length, or a name.
comptime let OF_TYPE: usize = 5
comptime let SIZED: usize = 8
comptime let NAMED: usize = 11

// The ids of names that no row has.
comptime let FIRST_NAME: u32 = 1 << 30

comptime let QUOTE: u8 = 34
comptime let OPEN: u8 = 91
comptime let CLOSE: u8 = 93
comptime let COMMA: u8 = 44

// Reads and writes types with the rows of one program, or of std alone. A type is `module::name`, as in Rust. Those of
// modules that are not there, closures and functions get numbers behind the rows.
pub type Reader {
    pub heads: Heads,
    pub all: Names,
    // The number of each module of the program in `Decls`.
    pub modules: Map[String, u32],
    ids: Map[String, u32],
    names: List[String],
    // Where each closure starts: `module@place`.
    pub closures: List[String],
    // By the type of a closure, the function that it is in. Then its name has that, so those of two instances are different.
    pub owners: Map[u32, u32],
    // The parts of the types that are not whole yet.
    parts: List[u32],
    // The rows of the `@soa` types.
    pub columns: Set[u32],
}

impl Reader {
    pub fn new(move heads: Heads, move all: Names) -> Reader {
        Reader(heads: heads, all: all, modules: Map.new(), ids: Map.new(), names: List.new(), closures: List.new(), owners: Map.new(), parts: List.new(), columns: Set.new())
    }

    // Forgets the names of the last program, as `heads` is new.
    pub fn start_program(inout self) {
        self.modules.clear()
        self.ids.clear()
        self.names.clear()
        self.closures.clear()
    }

    // The row of `module::name`, or `NONE`.
    pub fn row(inout self, name: Str) -> u32 {
        let at = match name.find("::") {
            Some(at) => at,
            None => return NONE,
        }
        let module = match self.modules.get(name[checked ..at]) {
            Some(module) => ModuleId(n: module),
            None => if name[checked ..at] == "std" { decls.STD } else { return NONE },
        }
        let (id, end) = self.all.intern(name.as_bytes(), at + 2)
        if end == name.byte_len() { self.heads.decls.item(module, id).n } else { NONE }
    }

    // The same for a trait, whose name can be that of a type of the module as well.
    pub fn trait_row(inout self, name: Str) -> u32 {
        let row = self.row(name)
        if row != NONE && self.heads.decls.rows[checked RowId(n: row)].kind == NodeKind.Trait { row } else { NONE }
    }

    fn id(inout self, name: Str) -> u32 {
        let row = self.row(name)
        if row != NONE { return row }
        // What the compiler makes for a closure is in `std` too.
        assert(!name.starts_with("std::") || name.starts_with("std::__"))
        match self.ids.get(name) {
            Some(id) => return id,
            None => {}
        }
        let id = FIRST_NAME + self.names.len().wrapping_to_u32()
        let _ = self.ids.insert(name.to_string(), id)
        self.names.push(name.to_string())
        id
    }

    fn push_name(self, id: u32, inout buf: String) {
        if id >= FIRST_NAME { return buf.push_str(self.names[checked (id - FIRST_NAME).to_usize()].as_str()) }
        let row = self.heads.decls.rows[checked RowId(n: id)]
        let module = self.heads.decls.module(row)
        for (name, number) in self.modules.iter() { if number == module.n { buf.push_str(name.as_str()) } }
        if module == decls.STD { buf.push_str("std") }
        buf.write_format(f"::{self.all.name(row.name)}")
    }

    pub fn read(inout self, text: Str) -> u32 {
        let (id, end) = self.read_at(text, 0)
        assert(end == text.byte_len())
        id
    }

    fn read_at(inout self, text: Str, start: usize) -> (u32, usize) {
        let bytes = text.as_bytes()
        if bytes[checked start] == QUOTE { return self.read_str(text, start) }
        var at = start
        while at < bytes.len() && bytes[at] != OPEN && bytes[at] != COMMA && bytes[at] != CLOSE { at += 1 }
        let head = text[checked start..at]
        if at == bytes.len() || bytes[at] != OPEN { return (self.read_single(head), at) }
        let base = self.parts.len()
        at += 1
        while bytes[checked at] != CLOSE {
            let (part, end) = self.read_at(text, at)
            self.parts.push(part)
            at = if bytes[checked end] == COMMA { end + 2 } else { end }
        }
        let id = self.listed(head, base)
        self.parts.truncate(base)
        (id, at + 1)
    }

    fn read_str(inout self, text: Str, start: usize) -> (u32, usize) {
        var value = String.new()
        var end = start
        var is_escape = false
        for (at, c) in text[checked start + 1..].char_indices() {
            if is_escape {
                value.push(match c {
                    'n' => '\n',
                    'r' => '\r',
                    '0' => '\0',
                    _ => c,
                })
                is_escape = false
            } else if c == '\\' {
                is_escape = true
            } else if c == '"' {
                end = start + at + 2
                break
            } else {
                value.push(c)
            }
        }
        (self.heads.pool.str_value(value.as_str()), end)
    }

    fn fixed(name: Str) -> u32 {
        var id = check_types.UNIT
        while FIXED[checked id.to_usize()] != name { id += 1 }
        id
    }

    // What has no `[`.
    fn read_single(inout self, text: Str) -> u32 {
        match text.find(":") {
            Some(at) => return self.read_bits(text[checked ..at], text[checked at + 1..]),
            None => {}
        }
        let is_negative = text.starts_with("-")
        let digits = if is_negative { text[checked 1..] } else { text }
        var bits = 0u128
        var end = 0usize
        for b in digits.bytes() {
            if b < 48u8 || b > 57u8 { break }
            bits = bits * 10 + (b - 48u8).to_u128()
            end += 1
        }
        let of = Reader.fixed(digits[checked end..])
        if end == 0 { return of }
        self.heads.pool.int(of, if is_negative { !bits + 1 } else { bits })
    }

    // `char:97`, and an `f32` or `f64` with its bits in hex.
    fn read_bits(inout self, name: Str, digits: Str) -> u32 {
        let of = Reader.fixed(name)
        let base = if of == check_types.CHAR { 10u64 } else { 16u64 }
        var n = 0u64
        for b in digits.bytes() { n = n * base + (if b >= 97u8 { b - 87u8 } else { b - 48u8 }).to_u64() }
        if of == check_types.CHAR { self.heads.pool.char_value(n.wrapping_to_u32().try_to_char().unwrap()) } else { self.heads.pool.float(of, n) }
    }

    // The type with the parts from `base` on.
    fn listed(inout self, head: Str, base: usize) -> u32 {
        let (word, rest) = match head.find(" ") {
            Some(at) => (head[checked ..at], head[checked at + 1..]),
            None => (head, ""),
        }
        if word.starts_with("box") {
            let marks = (if word.contains("+Sendable") { tree.SENDABLE_MARK } else { 0 }) | (if word.contains("+Sync") { tree.SYNC_MARK } else { 0 })
            return self.ended(Kind.BoxedFn, marks, base)
        }
        var at = 0usize
        while WORDS[checked at] != word { at += 1 }
        let kind = KINDS[checked at]
        if at < OF_TYPE { return self.heads.pool.of_type(kind, self.parts[checked base]) }
        if at < SIZED { return self.heads.pool.sized(kind, self.parts[checked base], self.parts[checked base + 1]) }
        if at < NAMED { return self.ended(kind, self.id(rest), base) }
        if kind == Kind.TypeValue { return self.ended(kind, self.parts[checked base], base + 1) }
        if kind == Kind.EnumValue {
            // The number of the variant goes where the type was.
            let of = self.parts[checked base]
            self.parts[checked base] = rest.try_parse_i64().unwrap().wrapping_to_u32()
            return self.ended(kind, of, base)
        }
        self.ended(kind, 0, base)
    }

    fn ended(inout self, kind: Kind, a: u32, from: usize) -> u32 {
        self.heads.pool.start()
        for part in self.parts[checked from..] { self.heads.pool.push(part) }
        self.heads.pool.end(kind, a)
    }

    pub fn push_text(self, id: u32, inout buf: String) {
        let item = self.heads.pool.item(id)
        match item.kind {
            Kind.Fixed => buf.push_str(FIXED[checked id.to_usize()]),
            Kind.CharValue => buf.write_format(f"char:{item.a}"),
            // Only of generic bodies, which Rust does not list.
            Kind.Param => buf.write_format(f"param {item.a} {item.b}"),
            Kind.Member => {
                buf.write_format(f"member {item.b} of ")
                self.push_text(item.a, &buf)
            }
            Kind.SmallInt => self.push_int(item, &buf),
            Kind.BigInt => self.push_int(item, &buf),
            Kind.StrValue => push_quoted(self.heads.pool.str_text(item), &buf),
            Kind.Float => {
                self.push_text(item.a, &buf)
                buf.write_format(f":{self.heads.pool.float_bits(item):016x}")
            }
            Kind.BoxedFn => {
                buf.push_str("box")
                if item.a & tree.SENDABLE_MARK != 0 { buf.push_str("+Sendable") }
                if item.a & tree.SYNC_MARK != 0 { buf.push_str("+Sync") }
                self.push_list("", self.heads.pool.list(item), &buf)
            }
            Kind.TypeValue => self.push_value(item.a, self.heads.pool.list(item), "value", &buf),
            Kind.EnumValue => {
                let parts = self.heads.pool.list(item)
                buf.write_format(f"variant {parts[checked 0]}")
                self.push_value(item.a, parts[checked 1..], "", &buf)
            }
            _ => {
                let at = word_of(item.kind)
                buf.push_str(WORDS[checked at])
                if at < OF_TYPE { return self.push_list("", [item.a][..], &buf) }
                if at < SIZED { return self.push_list("", [item.a, item.b][..], &buf) }
                if item.kind == Kind.Closure && item.a < FIRST_NAME {
                    buf.write_format(f" {self.closures[checked item.a.to_usize()]}")
                    match self.owners.get(id) {
                        Some(owner) => {
                            buf.push_str(" of ")
                            self.push_function(owner, &buf)
                        }
                        None => {}
                    }
                    return buf.push_str("[]")
                }
                if item.kind == Kind.FnItem && item.a < FIRST_NAME {
                    buf.push(' ')
                    self.push_function(id, &buf)
                    return buf.push_str("[]")
                }
                if at < NAMED {
                    buf.push(' ')
                    self.push_name(item.a, &buf)
                }
                self.push_list("", self.heads.pool.list(item), &buf)
            }
        }
    }

    // The name of the function with the id of a `FnItem`, as `methods_of` in `new.ks` has it, and its type arguments. That of a
    // trait has the type in front of them that it is for.
    pub fn push_function(self, id: u32, inout buf: String) {
        let item = self.heads.pool.item(id)
        let args = self.heads.pool.list(item)
        let row = self.heads.decls.rows[checked item.row()]
        if row.kind == NodeKind.ExternFn { return buf.write_format(f"extern {self.all.name(row.name)}") }
        if row.owner.n == NONE {
            self.push_name(item.a, &buf)
            if !args.is_empty() { self.push_list("", args, &buf) }
            return
        }
        let owner = self.heads.decls.rows[checked row.owner]
        if owner.kind == NodeKind.Trait {
            // The part of a derived `eq` that compares the fields.
            if args.len() == 2 && args[checked 1] == check_types.UNIT_VALUE {
                let of = self.heads.pool.item(args[checked 0])
                self.push_type_of_method(self.heads.decls.rows[checked of.row()], &buf)
                buf.push_str("____eq.fields")
                if !self.heads.pool.list(of).is_empty() { self.push_list("", self.heads.pool.list(of), &buf) }
                return
            }
            if (row.name == names.CLONE_METHOD || row.name == names.DROP_METHOD) && self.has_columns(args[checked 0]) {
                buf.write_format(f"std::__soa_List__{self.all.name(self.heads.decls.rows[checked row.owner].name)}__{self.all.name(row.name)}")
                return self.push_list("", self.heads.pool.list(self.heads.pool.item(args[checked 0])), &buf)
            }
            buf.push_str("of ")
            self.push_name(row.owner.n, &buf)
            buf.write_format(f".{self.all.name(row.name)} ")
            self.push_text(args[checked 0], &buf)
            if args.len() > 1 { self.push_list("", args[checked 1..], &buf) }
            return
        }
        // Rust makes the methods of a list of these itself.
        if owner.name == names.LIST && self.heads.decls.module(owner) == decls.STD && !args.is_empty() && self.columns.contains(self.heads.pool.item(args[checked 0]).a) {
            buf.push_str("std::__soa_List")
        } else {
            self.push_type_of_method(owner, &buf)
        }
        buf.write_format(f"__{self.all.name(row.name)}")
        if !args.is_empty() { self.push_list("", args, &buf) }
    }

    fn has_columns(self, ty: u32) -> bool {
        let item = self.heads.pool.item(ty)
        if item.kind != Kind.Declared || item.row() != self.heads.decls.std_item(names.LIST) { return false }
        self.columns.contains(self.heads.pool.item(self.heads.pool.list(item)[checked 0]).a)
    }

    // The type or impl in front of the name of a method.
    fn push_type_of_method(self, owner: decls.Row, inout buf: String) {
        let module = self.heads.decls.module(owner)
        for (name, number) in self.modules.iter() {
            if number != module.n { continue }
            buf.write_format(f"{name}::")
            if module.n > 1 {
                for c in name.chars() { buf.push(if c == '.' { '_' } else { c }) }
                buf.push_str("__")
            }
        }
        if module == decls.STD { buf.push_str("std::") }
        buf.push_str(self.all.name(owner.name))
    }

    fn push_int(self, item: check_types.Item, inout buf: String) {
        let bits = self.heads.pool.int_bits(item)
        if item.a >= check_types.I8 && item.a <= check_types.ISIZE {
            buf.write_format(f"{bits.wrapping_to_i128()}")
        } else {
            buf.write_format(f"{bits}")
        }
        self.push_text(item.a, &buf)
    }

    fn push_list(self, head: Str, parts: Slice[u32], inout buf: String) {
        buf.push_str(head)
        buf.push('[')
        for (i, part) in parts.iter().enumerate() {
            if i > 0 { buf.push_str(", ") }
            self.push_text(part, &buf)
        }
        buf.push(']')
    }

    fn push_value(self, of: u32, fields: Slice[u32], head: Str, inout buf: String) {
        buf.push_str(head)
        buf.push('[')
        self.push_text(of, &buf)
        for field in fields {
            buf.push_str(", ")
            self.push_text(field, &buf)
        }
        buf.push(']')
    }
}

// The text between quotes, with escapes.
pub fn push_quoted(text: Str, inout buf: String) {
    buf.push('"')
    for c in text.chars() {
        match c {
            '\\' => buf.push_str("\\\\"),
            '"' => buf.push_str("\\\""),
            '\n' => buf.push_str("\\n"),
            '\r' => buf.push_str("\\r"),
            '\0' => buf.push_str("\\0"),
            _ => buf.push(c),
        }
    }
    buf.push('"')
}

fn word_of(kind: Kind) -> usize {
    var at = 0usize
    while KINDS[checked at] != kind { at += 1 }
    at
}

// Rust counts the places in std from this number on at its first file, with a line break between two.
pub fn start_of(s: Sources, which: usize) -> u64 {
    if which >= s.std.len() { return 0 }
    var start = 1usize << 40usize
    for i in 0..which { start += s.std[checked i].file.src.byte_len() + 1 }
    start.to_u64()
}

// The names of the closures, as `Reader` has them.
pub fn name_closures(inout reader: Reader, s: Sources) {
    for i in 0..reader.heads.closures.places.len() {
        let (row, id) = reader.heads.closures.places[checked i]
        // It was in an earlier text of the program.
        if !reader.heads.closures.is_there(i.wrapping_to_u32()) {
            reader.closures.push(String.new())
            continue
        }
        let at = reader.heads.spot(s, row)
        let node = s.file(at.which).tree.node(at.part, id)
        let start = start_of(s, at.which.index()) + s.file(at.which).span(at.part, node.first, node.last, reader.all).start.to_u64()
        let module = reader.heads.decls.module(reader.heads.decls.rows[checked row]).index()
        let name = if module == 0 { "std" } else { s.program.modules[checked module - 1].name.as_str() }
        reader.closures.push(f"{name}@{start}".to_string())
    }
}
