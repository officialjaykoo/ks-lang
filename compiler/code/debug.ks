// The lines and variables of the program, for debuggers and for `--why-slow`: `-g1` has the lines, and `-g` the variables and types too.
//
// The writer only marks from which byte of its text on another line is meant. When a function is done, each of its instructions gets the place that
// it has. All of std is one place, `<prelude>`.

use base.ids.NO_ROW
use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.layouts
use code.layouts.TagKind
use code.whole.Whole
use code.writer.Writer
use mir.mir_types
use mir.known
use parse.tree.NONE

pub comptime let LINES: u32 = 1
pub comptime let ALL: u32 = 2

// The numbers of its nodes start here, behind those of `Text.node`.
comptime let FIRST: u32 = 1_000_000

pub type Debug {
    // 0 without it, `LINES` or `ALL`.
    pub level: u32,
    nodes: String,
    count: u32,
    known: Map[String, u32],
    types: Map[u32, u32],
    unit: u32,
    // Of the function that is written: its node or `NONE`, and its file.
    pub scope: u32,
    file: u32,
    first: u32,
    // From which byte on another place is meant, in the blocks and in those that stop the program.
    body: List[(usize, u32)],
    tail: List[(usize, u32)],
}

impl Debug {
    pub fn new() -> Debug {
        Debug(level: 0, nodes: String.new(), count: FIRST, known: Map.new(), types: Map.new(), unit: NONE, scope: NONE, file: NONE, first: NONE, body: List.new(), tail: List.new())
    }

    pub fn clear(inout self) {
        self.scope = NONE
        self.body.clear()
        self.tail.clear()
    }

    fn new_number(inout self) -> u32 {
        self.count += 1
        self.count - 1
    }

    fn node(inout self, inside: Str) -> u32 {
        match self.known.get(inside) {
            Some(number) => return number,
            None => {}
        }
        let number = self.new_number()
        self.nodes.write_format(f"!{number} = {inside}\n")
        let _ = self.known.insert(inside.to_string(), number)
        number
    }

    fn distinct(inout self, inside: Str) -> u32 {
        let number = self.new_number()
        self.nodes.write_format(f"!{number} = distinct {inside}\n")
        number
    }

    fn file_of(inout self, path: Str) -> u32 {
        var at = 0usize
        for (i, byte) in path.as_bytes().iter().enumerate() { if byte == 47 || byte == 92 { at = i + 1 } }
        let folder = if at == 0 { "." } else { path[checked ..at - 1] }
        self.node(f"!DIFile(filename: \"{escaped(path[checked at..])}\", directory: \"{escaped(folder)}\")".to_string().as_str())
    }

    // The nodes, for the end of the module.
    pub fn text(inout self) -> String {
        if self.unit == NONE { return String.new() }
        let version = self.node("!{i32 2, !\"Debug Info Version\", i32 3}")
        let dwarf = self.node("!{i32 2, !\"Dwarf Version\", i32 4}")
        f"!llvm.module.flags = !{{!{version}, !{dwarf}}}\n!llvm.dbg.cu = !{{!{self.unit}}}\n{self.nodes}".to_string()
    }

    // The text with a place for each instruction. They stand behind two spaces; the ways of a `switch` have more, and its last line has the place.
    fn placed(self, code: Str, marks: List[(usize, u32)]) -> String {
        var made = String.with_capacity(code.byte_len() + code.byte_len() / 2)
        var (at, mark, place) = (0usize, 0usize, self.first)
        for line in code.split("\n") {
            while mark < marks.len() && marks[mark].0 <= at {
                place = marks[mark].1
                mark += 1
            }
            made.push_str(line)
            if line.starts_with("  ") && !line.starts_with("   ") && !line.ends_with("[") { made.write_format(f", !dbg !{place}") }
            at += line.byte_len() + 1
            if at <= code.byte_len() { made.push('\n') }
        }
        made
    }
}

fn escaped(text: Str) -> String {
    text.replaced("\\", "\\5C").replaced("\"", "\\22")
}

fn encoding(ty: u32) -> Str {
    if ty == check_types.BOOL { return "boolean" }
    if ty == check_types.CHAR { return "UTF" }
    if ty == check_types.F32 || ty == check_types.F64 { return "float" }
    if ty == check_types.I8 || ty == check_types.I16 || ty == check_types.I32 || ty == check_types.I64 || ty == check_types.I128 || ty == check_types.ISIZE { "signed" } else { "unsigned" }
}

impl Writer {
    // The function gets a node of its own if somebody wrote it.
    pub fn begin_debug(inout self, w: Whole) {
        if self.debug.level == 0 || self.u.body == NONE { return }
        let (path, line, column) = w.stops.position(w, self.unit, NONE)
        if self.debug.unit == NONE {
            let root = self.debug.file_of(w.s.program.modules[checked 0].path.as_str())
            let kind = if self.debug.level == ALL { "FullDebug" } else { "LineTablesOnly" }
            self.debug.unit = self.debug.distinct(f"!DICompileUnit(language: DW_LANG_C, file: !{root}, producer: \"ksc\", isOptimized: true, runtimeVersion: 0, emissionKind: {kind}, splitDebugInlining: false)".to_string().as_str())
        }
        let file = self.debug.file_of(path.as_str())
        let name = w.shown_name(self.unit)
        let list = self.debug.node("!{null}")
        let ty = self.debug.node(f"!DISubroutineType(types: !{list})".to_string().as_str())
        self.debug.file = file
        self.debug.scope = self.debug.distinct(f"!DISubprogram(name: \"{name}\", scope: !{file}, file: !{file}, line: {line}, type: !{ty}, scopeLine: {line}, spFlags: DISPFlagLocalToUnit | DISPFlagDefinition | DISPFlagOptimized, unit: !{self.debug.unit})".to_string().as_str())
        self.debug.first = self.place_node(line, column)
    }

    fn place_node(inout self, line: usize, column: usize) -> u32 {
        // LLVM has 16 bits for a column.
        self.debug.node(f"!DILocation(line: {line}, column: {if column > 65535 { 0usize } else { column }}, scope: !{self.debug.scope})".to_string().as_str())
    }

    // What comes next in the blocks belongs to `node`.
    pub fn mark_debug(inout self, w: Whole) {
        if self.debug.scope == NONE { return }
        let (_, line, column) = w.stops.position(w, self.unit, self.node)
        let place = self.place_node(line, column)
        if !self.debug.body.is_empty() && self.debug.body[checked self.debug.body.len() - 1].1 == place { return }
        self.debug.body.push((self.body.byte_len(), place))
    }

    // The same for a block in which the program stops.
    pub fn mark_stop(inout self) {
        if self.debug.scope == NONE { return }
        let place = if self.debug.body.is_empty() { self.debug.first } else { self.debug.body[checked self.debug.body.len() - 1].1 }
        self.debug.tail.push((self.tail.byte_len(), place))
    }

    // Puts the places into the text of a function that is done, and gives what stands behind its head.
    pub fn end_debug(inout self) -> String {
        if self.debug.scope == NONE { return String.new() }
        let none = List[(usize, u32)].new()
        self.entry = self.debug.placed(self.entry.as_str(), none)
        self.body = self.debug.placed(self.body.as_str(), self.debug.body)
        self.tail = self.debug.placed(self.tail.as_str(), self.debug.tail)
        f" !dbg !{self.debug.scope}".to_string()
    }

    // Says where the variables are. Those that the compiler made have no name.
    pub fn declare_variables(inout self, w: Whole) {
        if self.debug.scope == NONE || self.debug.level != ALL { return }
        for local in 1..self.u.locals.count {
            let of = w.lists(self.unit).local(self.u, local)
            if of.from == NONE { continue }
            let its = w.p.nodes_of(self.u.body, self.u.inner).locals[checked of.from.to_usize()]
            if its.name == names.NO_NAME || w.all.name(its.name).starts_with("__") { continue }
            let is_param = of.flags & mir_types.IS_PARAM != 0
            if !is_param { self.node = self.first_use(w, local) }
            let (_, line, column) = w.stops.position(w, self.unit, if is_param { NONE } else { self.node })
            let ty = self.debug_type(w, self.type_of_local(w, local))
            let number = if is_param { f"arg: {local}, ".to_string() } else { String.new() }
            let variable = self.debug.node(f"!DILocalVariable(name: \"{w.all.name(its.name)}\", {number}scope: !{self.debug.scope}, file: !{self.debug.file}, line: {line}, type: !{ty})".to_string().as_str())
            let home = self.homes[checked local.to_usize()]
            let place = self.place_node(line, column)
            let way = if home.is_lent { "DW_OP_deref" } else { "" }
            self.entry.write_format(f"    #dbg_declare(ptr {home.at}, !{variable}, !DIExpression({way}), !{place})\n")
        }
        self.node = NONE
    }

    // The node of the first instruction that writes it.
    fn first_use(self, w: Whole, local: u32) -> u32 {
        for i in 0..self.u.ins.count {
            let ins = w.lists(self.unit).instruction(self.u, i)
            if ins.op == mir_types.Op.Lend { if ins.a == local { return ins.node } else { continue } }
            if ins.op == mir_types.Op.Goto || ins.op == mir_types.Op.Switch || ins.op == mir_types.Op.Check || ins.op == mir_types.Op.Stop || ins.a >= self.u.places.count { continue }
            if w.lists(self.unit).place(self.u, ins.a).local == local { return ins.node }
        }
        NONE
    }

    fn basic(inout self, name: Str, bits: u32, encoding: Str) -> u32 {
        self.debug.node(f"!DIBasicType(name: \"{name}\", size: {bits}, encoding: DW_ATE_{encoding})".to_string().as_str())
    }

    fn pointer(inout self, to: u32) -> u32 {
        self.debug.node(f"!DIDerivedType(tag: DW_TAG_pointer_type, baseType: !{to}, size: 64)".to_string().as_str())
    }

    fn lanes(inout self, of: u32, count: u32, bytes: u32, flags: Str) -> u32 {
        let range = self.debug.node(f"!DISubrange(count: {count}, lowerBound: 0)".to_string().as_str())
        let list = self.debug.node(f"!{{!{range}}}".to_string().as_str())
        self.debug.node(f"!DICompositeType(tag: DW_TAG_array_type, baseType: !{of}, size: {bytes.to_u64() * 8}{flags}, elements: !{list})".to_string().as_str())
    }

    fn member(inout self, name: Str, ty: u32, bytes: u32, at: u32, inout list: String) {
        let made = self.debug.node(f"!DIDerivedType(tag: DW_TAG_member, name: \"{name}\", file: !{self.debug.file}, line: 1, baseType: !{ty}, size: {bytes.to_u64() * 8}, offset: {at.to_u64() * 8})".to_string().as_str())
        if !list.is_empty() { list.push_str(", ") }
        list.write_format(f"!{made}")
    }

    fn debug_type(inout self, w: Whole, ty: u32) -> u32 {
        match self.debug.types.get(ty) {
            Some(number) => return number,
            None => {}
        }
        let of = w.item(ty)
        let bytes = w.layouts.size(ty)
        var shown = String.new()
        w.p.checked_program.heads.push_type(ty, NO_ROW, w.s, w.all, &shown)
        let name = escaped(shown.as_str())
        if ty < check_types.FIXED_COUNT && ty != check_types.STR {
            if ty == check_types.UNIT || ty == check_types.NEVER { return self.basic("unit", 8, "unsigned") }
            return self.basic(name.as_str(), bytes * 8, encoding(ty))
        }
        if of.kind == Kind.Simd || of.kind == Kind.Mask {
            let one = if of.kind == Kind.Mask { self.basic("bool", 8, "boolean") } else { self.debug_type(w, of.a) }
            return self.lanes(one, layouts.length_of(w.p, of.b), bytes, ", flags: DIFlagVector")
        }
        let is_view = ty == check_types.STR || of.kind == Kind.Slice || of.kind == Kind.SliceMut
        if !is_view && !w.p.has(ty, known.IS_AGGREGATE) && of.kind != Kind.Ptr && of.kind != Kind.LetPlace && of.kind != Kind.InoutPlace {
            let byte = self.basic("u8", 8, "unsigned")
            return self.pointer(byte)
        }
        // A type can have a pointer to itself, so it has its number before its parts are written.
        let number = self.debug.new_number()
        let _ = self.debug.types.insert(ty, number)
        if of.kind == Kind.Ptr || of.kind == Kind.LetPlace || of.kind == Kind.InoutPlace {
            let to = self.debug_type(w, of.a)
            self.debug.nodes.write_format(f"!{number} = !DIDerivedType(tag: DW_TAG_pointer_type, baseType: !{to}, size: 64)\n")
            return number
        }
        if of.kind == Kind.Array {
            let one = self.debug_type(w, of.a)
            let range = self.debug.node(f"!DISubrange(count: {layouts.length_of(w.p, of.b)}, lowerBound: 0)".to_string().as_str())
            let list = self.debug.node(f"!{{!{range}}}".to_string().as_str())
            self.debug.nodes.write_format(f"!{number} = !DICompositeType(tag: DW_TAG_array_type, baseType: !{one}, size: {bytes.to_u64() * 8}, elements: !{list})\n")
            return number
        }
        var list = String.new()
        if is_view {
            let one = if ty == check_types.STR { self.basic("u8", 8, "unsigned") } else { self.debug_type(w, of.a) }
            let (at, len) = (self.pointer(one), self.basic("usize", 64, "unsigned"))
            self.member("ptr", at, 8, 0, &list)
            self.member("len", len, 8, 8, &list)
        } else if w.is_enum(ty) {
            let tag = w.layouts.tag(ty)
            if tag.kind != TagKind.None {
                let word = self.basic(f"u{tag.size * 8}".to_string().as_str(), tag.size * 8, "unsigned")
                self.member("tag", word, tag.size, tag.at, &list)
            }
            let from = if tag.kind == TagKind.Number { tag.size } else { 0 }
            if bytes > from {
                let byte = self.basic("u8", 8, "unsigned")
                let rest = self.lanes(byte, bytes - from, bytes - from, "")
                self.member("payload", rest, bytes - from, from, &list)
            }
        } else {
            for i in 0..w.p.known.fields(ty).len() {
                let field = w.p.known.fields(ty)[checked i]
                let its = self.debug_type(w, field)
                let called = w.field_name(ty, i)
                self.member(called.as_str(), its, w.layouts.size(field), w.layouts.offset(w.p, ty, i.wrapping_to_u32()), &list)
            }
        }
        let parts = self.debug.node(f"!{{{list}}}".to_string().as_str())
        self.debug.nodes.write_format(f"!{number} = !DICompositeType(tag: DW_TAG_structure_type, name: \"{name}\", file: !{self.debug.file}, line: 1, size: {bytes.to_u64() * 8}, elements: !{parts})\n")
        number
    }
}
