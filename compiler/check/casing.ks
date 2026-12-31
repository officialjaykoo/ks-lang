// The casing of names, SPEC §5: what a program declares in another one is E0065. The edge cases are those of `nonstandard_style.rs` of rustc.
//
// Names that the program does not choose are left out: C functions, what `@export` gives to C, `@c` types with their fields, and methods of an
// impl of a trait, where the trait has the error. A right program is only looked through once, name by name. The rest is for the fix, which
// takes the new name to every place of the old one, if nothing else can have either of them.

use base.errors.Applicability
use base.errors.Code
use base.errors.FarEdit
use base.errors.Fix
use base.errors.Report
use base.errors.Span
use base.errors.TextEdit
use base.names
use base.names.Names
use check.attributes
use check.heads.Sources
use check.hints.FILE_NAME
use check.hints.Hint
use parse.files.File
use parse.lexer.TokenKind
use parse.files
use parse.tree.INNER
use parse.tree.Node
use parse.tree.NodeKind
use parse.tree.NONE
use parse.tree.Part
use parse.tree.PUB

@derive(Copy, Eq)
pub enum Style {
    Pascal,
    Snake,
    Upper,
    // One capital letter.
    Letter,
    // Of a name that is not the program's choice.
    Any,
}

@derive(Copy, Eq)
enum What { Variable, Parameter, TypeParameter, ConstParameter, Field, Variant, Method, Function, Type, Enum, Trait, Constant }

impl What {
    fn text(self) -> Str {
        match self {
            What.Variable => "variable",
            What.Parameter => "parameter",
            What.TypeParameter => "type parameter",
            What.ConstParameter => "constant parameter",
            What.Field => "field",
            What.Variant => "variant",
            What.Method => "method",
            What.Function => "function",
            What.Type => "type",
            What.Enum => "enum",
            What.Trait => "trait",
            What.Constant => "constant",
        }
    }
}

// Something that has a name of its own.
@derive(Copy)
type Decl {
    name: u32,
    style: Style,
    what: What,
    // The number of the module, and of the part with the item that it is in.
    module: usize,
    item: usize,
    part: usize,
    // Of its node.
    first: u32,
    last: u32,
    // Only its item knows it.
    is_local: bool,
    is_pub: bool,
    // `@derive(Show)` or `@derive(Debug)` prints it.
    is_printed: bool,
}

// Where a part is.
@derive(Copy)
type Around {
    module: usize,
    item: usize,
    part: usize,
}

// Where a name stands. The token counts from its part.
@derive(Copy)
type Spot {
    module: usize,
    item: usize,
    part: usize,
    token: u32,
}

fn is_lower(b: u8) -> bool { b >= 97 && b <= 122 }

fn is_upper(b: u8) -> bool { b >= 65 && b <= 90 }

fn is_letter(b: u8) -> bool { is_lower(b) || is_upper(b) }

// The name without `_` in front and behind.
fn inner(name: Str) -> Str {
    let bytes = name.as_bytes()
    var (from, to) = (0usize, bytes.len())
    while from < to && bytes[checked from] == 95 { from += 1 }
    while to > from && bytes[checked to - 1] == 95 { to -= 1 }
    name[checked from..to]
}

pub fn fits(name: Str, style: Style) -> bool {
    match style {
        Style.Pascal => {
            let bytes = inner(name).as_bytes()
            if bytes.is_empty() { return true }
            if is_lower(bytes[checked 0]) { return false }
            // A `_` only between two that are no letters: `X86_64`.
            for i in 1..bytes.len() {
                let (a, b) = (bytes[checked i - 1], bytes[i])
                if (a == 95 && (b == 95 || is_letter(b))) || (b == 95 && is_letter(a)) { return false }
            }
            true
        }
        Style.Snake => {
            for b in name.as_bytes() { if is_upper(b) { return false } }
            !inner(name).contains("__")
        }
        Style.Upper => {
            for b in name.as_bytes() { if is_lower(b) { return false } }
            true
        }
        Style.Letter => name.byte_len() == 1 && is_upper(name.as_bytes()[checked 0]),
        Style.Any => true,
    }
}

// The words of a name: `HTTPServer2_id` has `HTTP`, `Server2` and `id`.
fn words(name: Str) -> List[Str] {
    var made = List[Str].new()
    for text in inner(name).split("_") {
        let bytes = text.as_bytes()
        var from = 0usize
        for i in 1..bytes.len() {
            let is_next = is_upper(bytes[i]) && (!is_upper(bytes[checked i - 1]) || (i + 1 < bytes.len() && is_lower(bytes[checked i + 1])))
            if is_next {
                made.push(text[checked from..i])
                from = i
            }
        }
        if from < bytes.len() { made.push(text[checked from..]) }
    }
    made
}

// The same name in a casing. For `Letter` see `Search.letter`.
pub fn cased(name: Str, style: Style) -> String {
    let bare = inner(name)
    var front = 0usize
    while front < name.byte_len() && name.as_bytes()[front] == 95 { front += 1 }
    var made = "_".to_string().repeated(front)
    for (i, word) in words(name).iter().enumerate() {
        if style == Style.Pascal {
            let ends_in_digit = !made.is_empty() && !is_letter(made.as_bytes()[checked made.byte_len() - 1])
            if i > 0 && ends_in_digit && !is_letter(word.as_bytes()[checked 0]) { made.push('_') }
            made.push_str(word[checked ..1].to_string().uppercased().as_str())
            made.push_str(word[checked 1..].to_string().lowercased().as_str())
        } else {
            if i > 0 { made.push('_') }
            made.push_str((if style == Style.Upper { word.to_string().uppercased() } else { word.to_string().lowercased() }).as_str())
        }
    }
    for _ in 0..name.byte_len() - front - bare.byte_len() { made.push('_') }
    made
}

// Goes through the declarations of files. Without `takes_all` it keeps only the wrong ones.
type Walk {
    takes_all: bool,
    found: List[Decl],
    // By the number of a name, a bit for each `Style` that it is known to have: most names are there many times.
    known: List[u8],
}

impl Walk {
    fn new(takes_all: bool, all: Names) -> Walk { Walk(takes_all: takes_all, found: List.new(), known: List[u8].filled(all.len(), 0)) }

    // Whether there is something to say about a name.
    fn is_new(inout self, all: Names, name: u32, style: Style) -> bool {
        if name == names.NO_NAME || name == names.UNDERSCORE { return false }
        if self.takes_all { return true }
        let bit = match style {
            Style.Pascal => 1u8,
            Style.Snake => 2u8,
            Style.Upper => 4u8,
            Style.Letter => 8u8,
            Style.Any => return false,
        }
        let at = name.to_usize()
        if self.known[checked at] & bit != 0 { return false }
        if !fits(all.name(name), style) { return true }
        self.known[checked at] |= bit
        false
    }

    // What has its name in the item around it, a variable for example.
    fn local(inout self, all: Names, of: Around, node: Node, name: u32, style: Style, what: What) {
        if self.is_new(all, name, style) { self.found.push(Decl(name: name, style: style, what: what, module: of.module, item: of.item, part: of.part, first: node.first, last: node.last, is_local: true, is_pub: false, is_printed: false)) }
    }

    fn open(inout self, all: Names, of: Around, node: Node, style: Style, what: What, is_pub: bool, is_printed: bool) {
        if self.is_new(all, node.a, style) { self.found.push(Decl(name: node.a, style: style, what: what, module: of.module, item: of.item, part: of.part, first: node.first, last: node.last, is_local: false, is_pub: is_pub, is_printed: is_printed)) }
    }

    fn file(inout self, file: File, module: usize, all: Names) {
        var i = 0usize
        while i < file.tree.parts.len() {
            let head = file.tree.parts[i]
            let above = file.tree.declaration(head)
            self.part(file, module, i, i, above, all)
            for k in i + 1..i + 1 + head.members.to_usize() { self.part(file, module, i, k, above, all) }
            i += 1 + head.members.to_usize()
        }
    }

    // `above` is the item that the part is or is a member of.
    fn part(inout self, file: File, module: usize, item: usize, number: usize, above: Node, all: Names) {
        let part = file.tree.parts[checked number]
        let decl = file.tree.declaration(part)
        if decl.kind == NodeKind.Use { return }
        let root = file.tree.node(part, part.node_count - 1)
        let is_pub = root.kind == NodeKind.Item && file.tree.number(part, root.b) == 1
        let is_member = item != number
        let is_c = decl.kind == NodeKind.Type && attributes.find(file, part, names.C) != NONE
        let is_shown = (decl.kind == NodeKind.Type || decl.kind == NodeKind.Enum) && is_printed(file, part, root)
        let field_style = if is_c { Style.Any } else { Style.Snake }
        let at = Around(module: module, item: item, part: number)
        for id in 0..part.node_count {
            let node = file.tree.node(part, id)
            match node.kind {
                NodeKind.NamePattern => self.local(all, at, node, node.a, Style.Snake, What.Variable),
                NodeKind.Let => self.local(all, at, node, node.a, Style.Snake, What.Variable),
                NodeKind.Var => self.local(all, at, node, node.a, Style.Snake, What.Variable),
                NodeKind.TypedLet => self.local(all, at, node, node.a, Style.Snake, What.Variable),
                NodeKind.TypedVar => self.local(all, at, node, node.a, Style.Snake, What.Variable),
                NodeKind.TupleLet => self.several(file, part, all, at, node, node.b + 1),
                NodeKind.TupleVar => self.several(file, part, all, at, node, node.b + 1),
                NodeKind.ForEach => self.several(file, part, all, at, node, node.b + 2),
                NodeKind.ForRange => self.local(all, at, node, file.tree.number(part, node.b), Style.Snake, What.Variable),
                NodeKind.VectorFor => self.local(all, at, node, file.tree.number(part, node.b), Style.Snake, What.Variable),
                NodeKind.ParFor => {
                    self.local(all, at, node, file.tree.number(part, node.b), Style.Snake, What.Variable)
                    self.local(all, at, node, file.tree.number(part, node.b + 1), Style.Snake, What.Variable)
                }
                NodeKind.TaskGroup => self.local(all, at, node, node.a, Style.Snake, What.Variable),
                NodeKind.Region => self.local(all, at, node, node.a, Style.Snake, What.Variable),
                NodeKind.ClosureParam => self.local(all, at, node, node.a, Style.Snake, What.Parameter),
                NodeKind.InoutClosureParam => self.local(all, at, node, node.a, Style.Snake, What.Parameter),
                NodeKind.Param => { if decl.kind != NodeKind.ExternFn { self.local(all, at, node, node.a, Style.Snake, What.Parameter) } }
                NodeKind.InoutParam => self.local(all, at, node, node.a, Style.Snake, What.Parameter),
                NodeKind.MoveParam => self.local(all, at, node, node.a, Style.Snake, What.Parameter),
                NodeKind.ComptimeParam => self.local(all, at, node, node.a, Style.Snake, What.Parameter),
                NodeKind.Generic => self.local(all, at, node, node.a, Style.Letter, What.TypeParameter),
                NodeKind.ComptimeGeneric => self.local(all, at, node, node.a, Style.Upper, What.ConstParameter),
                NodeKind.FieldDef => self.open(all, at, node, field_style, What.Field, false, is_shown),
                NodeKind.PubFieldDef => self.open(all, at, node, field_style, What.Field, is_pub, is_shown),
                NodeKind.Variant => self.open(all, at, node, Style.Pascal, What.Variant, is_pub, is_shown),
                _ => {}
            }
        }
        match decl.kind {
            NodeKind.Fn => {
                // The methods of an impl of a trait have the names of the trait.
                if is_member && above.kind == NodeKind.Impl && file.tree.number(file.tree.parts[checked item], above.b + 1) != names.NO_NAME { return }
                let is_seen = if is_member { file.tree.number(part, decl.b) & PUB != 0 || above.kind == NodeKind.Trait } else { is_pub }
                let is_given = !is_member && attributes.find(file, part, names.EXPORT) != NONE
                self.open(all, at, decl, if is_given { Style.Any } else { Style.Snake }, if is_member { What.Method } else { What.Function }, is_seen, false)
            }
            NodeKind.ExternFn => self.open(all, at, decl, Style.Any, What.Function, is_pub, false),
            NodeKind.Type => self.open(all, at, decl, if is_c { Style.Any } else { Style.Pascal }, What.Type, is_pub, is_shown),
            NodeKind.Enum => self.open(all, at, decl, Style.Pascal, What.Enum, is_pub, is_shown),
            NodeKind.Trait => self.open(all, at, decl, Style.Pascal, What.Trait, is_pub, false),
            NodeKind.AssocType => { if above.kind == NodeKind.Trait { self.open(all, at, decl, Style.Pascal, What.Type, true, false) } }
            NodeKind.ComptimeLet => self.open(all, at, decl, Style.Upper, What.Constant, is_pub, false),
            _ => {}
        }
    }

    // The variables of a `let` or `for` with several, whose number is at `from`.
    fn several(inout self, file: File, part: Part, all: Names, at: Around, node: Node, from: u32) {
        for k in 0..file.tree.number(part, from) { self.local(all, at, node, file.tree.number(part, from + 1 + k), Style.Snake, What.Variable) }
    }
}

fn is_printed(file: File, part: Part, root: Node) -> bool {
    if root.kind != NodeKind.Item { return false }
    for a in 0..file.tree.number(part, root.b + 1) {
        let attr = file.tree.node(part, file.tree.number(part, root.b + 2 + a))
        if attr.a != names.DERIVE { continue }
        for k in 0..file.tree.number(part, attr.b) {
            let name = attributes.argument(file, part, attr, k)
            if name == names.SHOW || name == names.DEBUG { return true }
        }
    }
    false
}

// The name that the token `token` of a part has, or `NO_NAME`.
fn name_at(file: File, part: Part, token: u32) -> u32 {
    let of = if token & INNER != 0 { file.inner.list[checked files.inner_index(part, token)] } else { file.tokens.list[checked (part.token + token).to_usize()] }
    if of.kind == TokenKind.Ident { of.value } else { names.NO_NAME }
}

// Where a declaration has its name: the first place of the name in it.
fn token_of(file: File, of: Decl) -> u32 {
    let part = file.tree.parts[checked of.part]
    if of.first & INNER != of.last & INNER { return of.first }
    for token in of.first..of.last + 1 { if name_at(file, part, token) == of.name { return token } }
    of.first
}

fn is_behind_dot(file: File, at: Spot) -> bool {
    let part = file.tree.parts[checked at.part]
    if at.token & INNER != 0 {
        let i = files.inner_index(part, at.token)
        return i > 0 && file.inner.list[checked i - 1].kind == TokenKind.Dot
    }
    let i = (part.token + at.token).to_usize()
    i > 0 && file.tokens.list[checked i - 1].kind == TokenKind.Dot
}

fn span_of(file: File, part: usize, token: u32, all: Names) -> Span { file.span(file.tree.parts[checked part], token, token, all) }

// What is known about all names of a program once there is an error.
type Search {
    decls: List[Decl],
    // By the number of a name: its places in the program, and whether std or a module has it.
    spots: List[List[Spot]],
    is_taken: List[bool],
    // A field, method, variant or type inside of a trait of std has it: that is only meant behind a `.`.
    is_member: List[bool],
    ids: Map[String, u32],
    // By module: where its lines start.
    lines: List[List[u32]],
    has_main: bool,
    // The letters that type parameters got: module, item, the old name and the new one.
    letters: List[(usize, usize, u32, u8)],
}

impl Search {
    fn new(s: Sources, all: Names) -> Search {
        var walk = Walk.new(true, all)
        var made = Search(
            decls: List.new(), spots: List.new(), is_taken: List[bool].filled(all.len(), false), is_member: List[bool].filled(all.len(), false), ids: Map[String, u32].with_capacity(all.len()),
            lines: List.new(), has_main: false, letters: List.new(),
        )
        for id in 0..all.len() {
            made.spots.push(List.new())
            let _ = made.ids.insert(all.name(id.wrapping_to_u32()).to_string(), id.wrapping_to_u32())
        }
        for of in s.std { walk.file(of.file, 0, all) }
        for of in walk.found {
            if of.is_local { continue }
            let at = of.name.to_usize()
            if of.what == What.Field || of.what == What.Method || of.what == What.Variant || (of.what == What.Type && of.part != of.item) { made.is_member[checked at] = true } else { made.is_taken[checked at] = true }
        }
        walk.found.clear()
        for (m, module) in s.program.modules.iter().enumerate() {
            if m > 0 { for word in module.name.split(".") { made.take(word) } }
            walk.file(module.file, m, all)
            made.places(module.file, m)
            var starts = List[u32].new()
            starts.push(0)
            for (i, b) in module.file.src.as_bytes().iter().enumerate() { if b == 10 { starts.push(i.wrapping_to_u32() + 1) } }
            made.lines.push(move starts)
        }
        for package in s.program.packages { made.take(package.name.as_str()) }
        for of in walk.found { if of.module == 0 && of.name == names.MAIN && of.what == What.Function { made.has_main = true } }
        swap(&made.decls, &walk.found)
        made
    }

    fn take(inout self, word: Str) {
        match self.ids.get(word) {
            Some(id) => { self.is_taken[checked id.to_usize()] = true }
            None => {}
        }
    }

    fn places(inout self, file: File, module: usize) {
        let parts = file.tree.parts.len()
        var (item, left) = (0usize, 0u32)
        for i in 0..parts {
            let part = file.tree.parts[i]
            if left == 0 {
                item = i
                left = part.members
            } else { left -= 1 }
            let end = if i + 1 < parts { file.tree.parts[i + 1].token } else { file.tokens.list.len().wrapping_to_u32() }
            let inner_end = if i + 1 < parts { file.tree.parts[i + 1].inner } else { file.inner.list.len().wrapping_to_u32() }
            for token in part.token..end { self.place(file, part, Spot(module: module, item: item, part: i, token: token - part.token)) }
            for token in part.inner..inner_end { self.place(file, part, Spot(module: module, item: item, part: i, token: (token - part.inner) | INNER)) }
        }
    }

    fn place(inout self, file: File, part: Part, spot: Spot) {
        let name = name_at(file, part, spot.token)
        if name != names.NO_NAME { self.spots[checked name.to_usize()].push(move spot) }
    }

    fn is_in(self, name: u32, module: usize, item: usize) -> bool {
        self.spots[checked name.to_usize()].iter().any(fn(at) => at.module == module && at.item == item)
    }

    // One capital letter for a type parameter: the first one of its name that nothing else in the item has, or another one.
    fn letter(inout self, of: Decl, name: Str) -> String {
        for known in self.letters { if known.0 == of.module && known.1 == of.item && known.2 == of.name { return f"{known.3.to_char()}".to_string() } }
        var wanted = name.to_string().uppercased()
        wanted.push_str("TUVWABCDEFGHIJKLMNOPQRSXYZ")
        for b in wanted.as_bytes() {
            if !is_upper(b) || self.letters.iter().any(fn(known) => known.0 == of.module && known.1 == of.item && known.3 == b) { continue }
            let text = f"{b.to_char()}".to_string()
            let is_used = match self.ids.get(text) {
                Some(id) => self.is_in(id, of.module, of.item),
                None => false,
            }
            if is_used { continue }
            self.letters.push((of.module, of.item, of.name, b))
            return text
        }
        "T".to_string()
    }

    // Why the new name cannot take the place of the old one everywhere, or nothing.
    fn problem(self, of: Decl, new: Str, s: Sources) -> Str {
        let old = of.name.to_usize()
        let id = match self.ids.get(new) {
            Some(id) => id,
            None => names.NO_NAME,
        }
        let is_named = self.is_member[checked old] && (!of.is_local || self.spots[checked old].iter().any(fn(at) => at.module == of.module && at.item == of.item && is_behind_dot(s.program.modules[checked at.module].file, at)))
        if s.program.modules[checked of.module].package != 0 { return "it is in another package, which has to rename it" }
        if self.is_taken[checked old] || is_named { return "std or a module has the same name, so rename it by hand" }
        if of.is_local {
            if self.decls.iter().any(fn(other) => other.name == of.name && (!other.is_local || (other.module == of.module && other.item == of.item && other.style != of.style))) {
                return "something else has the same name, so rename it by hand"
            }
            return if id != names.NO_NAME && self.is_in(id, of.module, of.item) { "that name is in use here already, so take another one" } else { "" }
        }
        if self.decls.iter().any(fn(other) => other.name == of.name && other.style != of.style) { return "something else has the same name, so rename it by hand" }
        if self.spots[checked old].iter().any(fn(at) => s.program.modules[checked at.module].package != 0) { return "another package has the same name, so rename it by hand" }
        if id == names.NO_NAME { return "" }
        if !self.spots[checked id.to_usize()].is_empty() { return "that name is in use already, so take another one or rename it by hand" }
        if of.what != What.Field && (self.is_taken[checked id.to_usize()] || (of.what == What.Method && self.is_member[checked id.to_usize()])) { return "std has that name, so take another one or rename it by hand" }
        ""
    }

    // The new name in all places of the old one.
    fn fix(self, of: Decl, new: Str, s: Sources, all: Names) -> Fix {
        var (edits, elsewhere) = (List[TextEdit].new(), List[FarEdit].new())
        let label = f"rename it to `{new}`".to_string()
        for at in self.spots[checked of.name.to_usize()][..] {
            if of.is_local && (at.module != of.module || at.item != of.item) { continue }
            let span = span_of(s.program.modules[checked at.module].file, at.part, at.token, all)
            let edit = TextEdit(span: span, replacement: new.to_string(), label: label.clone())
            if at.module == of.module { edits.push(move edit) } else {
                let (line, column) = self.line_and_column(s.program.modules[checked at.module].file.src.as_str(), at.module, span.start)
                elsewhere.push(FarEdit(path: s.program.modules[checked at.module].path.clone(), line: line, column: column, edit: edit))
            }
        }
        // Other packages can use what is `pub`, unless this is a program, and a new name in what is printed changes the output.
        let is_sure = !of.is_printed && (!of.is_pub || self.has_main)
        Fix(label: label, applicability: if is_sure { Applicability.MachineApplicable } else { Applicability.MaybeIncorrect }, edits: edits, elsewhere: elsewhere)
    }

    fn line_and_column(self, src: Str, module: usize, at: u32) -> (usize, usize) {
        let starts = self.lines[checked module][..]
        var (low, high) = (0usize, starts.len())
        while high - low > 1 {
            let middle = low + (high - low) / 2
            if starts[checked middle] <= at { low = middle } else { high = middle }
        }
        var column = 1usize
        for b in src.as_bytes()[checked starts[checked low].to_usize()..at.to_usize()] { if b & 0xC0 != 0x80 { column += 1 } }
        (low + 1, column)
    }

    fn report(inout self, of: Decl, s: Sources, all: Names) -> Report {
        let token = token_of(s.program.modules[checked of.module].file, of)
        let span = span_of(s.program.modules[checked of.module].file, of.part, token, all)
        let name = all.name(of.name)
        let form = match of.style {
            Style.Pascal => "in PascalCase",
            Style.Snake => "in snake_case",
            Style.Upper => "in SCREAMING_SNAKE_CASE",
            _ => "one capital letter",
        }
        var new = if of.style == Style.Letter { self.letter(of, name) } else { cased(name, of.style) }
        let is_keyword = match self.ids.get(new) {
            Some(id) => (id > 0 && id <= names.KEYWORD_COUNT) || names.is_reserved(id) || names.is_primitive(id),
            None => false,
        }
        let message = if is_keyword {
            let text = f"{of.what.text()} `{name}` must be {form}, and `{new}` is a word of the language: `{new}_`".to_string()
            new.push('_')
            text
        } else { f"{of.what.text()} `{name}` must be {form}: `{new}`".to_string() }
        let problem = self.problem(of, new.as_str(), s)
        if !problem.is_empty() { return Report.hinted(Code.E0065, message.as_str(), problem, span) }
        let fix = self.fix(of, new.as_str(), s, all)
        let hint = if fix.applicability == Applicability.MachineApplicable { "`ksc fix` renames it in all places" } else if of.is_printed { "`ksc fix --maybe-incorrect` renames it in all places; what the program prints changes too" } else { "`ksc fix --maybe-incorrect` renames it in all places here; other packages that use it have to change too" }
        var made = Report.hinted(Code.E0065, message.as_str(), hint, span)
        made.fixes.push(move fix)
        made
    }
}

// The modules of a program with wrong names, and what to say. Std has a test of its own.
pub fn reports(s: Sources, all: Names) -> List[(usize, Report)] {
    var walk = Walk.new(false, all)
    for (m, module) in s.program.modules.iter().enumerate() { walk.file(module.file, m, all) }
    var made = module_names(s, all)
    if walk.found.is_empty() { return made }
    var search = Search.new(s, all)
    for of in walk.found { made.push((of.module, search.report(of, s, all))) }
    made.sort_by_key(fn(of) => (of.0, of.1.span.start))
    made
}

// A better name for a file that has one no module should have. A `use` can only name letters, digits and `_`, and no word of the language.
pub fn file_name(name: Str, all: Names) -> Option[String] {
    var letters = String.new()
    var is_right = !name.is_empty() && fits(name, Style.Snake)
    for (i, b) in name.as_bytes().iter().enumerate() {
        let is_digit = b >= 48 && b <= 57
        if i == 0 && is_digit {
            letters.push('_')
            is_right = false
        }
        if is_digit || is_letter(b) || b == 95 { letters.push(b.to_char()) } else {
            // Once for a letter of several bytes.
            if b & 0xC0 != 0x80 { letters.push('_') }
            is_right = false
        }
    }
    var new = if is_right { name.to_string() } else { cased(letters.as_str(), Style.Snake) }
    if !is_right && inner(new.as_str()).is_empty() { new = "main".to_string() }
    for id in 1..all.len().wrapping_to_u32() {
        if id > names.KEYWORD_COUNT && !names.is_reserved(id) { break }
        if all.name(id) == new.as_str() {
            new.push('_')
            is_right = false
            break
        }
    }
    if is_right { None } else { Some(new) }
}

// A hint for a first file that could not be a module with its name. Nothing names it, so that is no error.
pub fn file_hint(s: Sources, all: Names) -> Option[Hint] {
    let name = s.program.modules[checked 0].name.as_str()
    // A module that has the name of its folder.
    if name == "mod" { return None }
    let new = match file_name(name, all) {
        Some(new) => new,
        None => return None,
    }
    Some(Hint(module: 0, span: Span(start: 0, end: 0), rule: FILE_NAME.to_string(), message: f"no module could have the name of this file, `{name}`".to_string(), faster: f"rename it to `{new}.ks`".to_string(), topic: "modules".to_string()))
}

// A module has the name of its file, which `ksc fix` leaves as it is. The first file is one if a `use` line names it.
fn module_names(s: Sources, all: Names) -> List[(usize, Report)] {
    var made = List[(usize, Report)].new()
    for (m, module) in s.program.modules.iter().enumerate() {
        if m == 0 && !s.program.modules.iter().any(fn(of) => of.uses.iter().any(fn(at) => at.module == 0)) { continue }
        for word in module.name.split(".") {
            if fits(word, Style.Snake) { continue }
            let new = cased(word, Style.Snake)
            made.push((m, Report.hinted(Code.E0065, f"module `{word}` must be in snake_case: `{new}`".to_string().as_str(), "rename its file or folder, and the `use` lines that name it", Span(start: 0, end: 0))))
            break
        }
    }
    made
}

// The wrong names of std, for a test.
pub fn of_std(s: Sources, all: Names) -> List[String] {
    var walk = Walk.new(false, all)
    for (m, of) in s.std.iter().enumerate() { walk.file(of.file, m, all) }
    walk.found.iter().map(fn(of) => f"{of.what.text()} {all.name(of.name)}".to_string()).collect()
}
