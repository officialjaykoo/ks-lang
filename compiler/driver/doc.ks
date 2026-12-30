// `ksc doc`: looks up one piece of `docs/guide`, or one type or method of its reference.
//
// A topic is `docs/guide/NAME.md`: a title, a line that says what it is about, the text, and maybe `<!-- also: ... -->` with other words
// for it. The files in `docs/guide/std` list the types of std in `text` blocks: a line at the margin names a type, or several with the same
// methods; those below it are the methods.

use base.errors.Code
use base.names
use base.names.Names
use check.decls
use check.decls.Decls
use check.similar
use driver.own_files.OwnFiles
use parse.loader.Program
use parse.std_files
use parse.tree.NONE

type Topic {
    name: String,
    summary: String,
    body: String,
    also: List[String],
}

type Method {
    signature: String,
    note: String,
}

// A line at the margin of a `text` block with what is below it.
type Entry {
    // As it is written, without the note.
    head: String,
    note: String,
    // The names of the types, without type parameters; empty for functions.
    types: List[String],
    methods: List[Method],
    // The text of its file.
    about: usize,
}

type Docs {
    topics: List[Topic],
    entries: List[Entry],
    abouts: List[String],
    // The lines of each example.
    examples: List[List[String]],
    decls: Decls,
    all: Names,
    // Where the names in modules of std are, as `std.sync.Mutex`.
    paths: Map[String, String],
    // The names of the pages about errors.
    pages: List[String],
}

// What several names on one command line have in common is printed once.
type Printed {
    abouts: List[usize],
    marks: bool,
}

type Found {
    owner: String,
    signature: String,
    note: String,
}

comptime let NUMBERS: Array[Str, 14] = ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"]

fn is_word(byte: u8) -> bool {
    (byte >= 48 && byte <= 57) || (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122) || byte == 95
}

fn starts_with_word(text: Str) -> bool { !text.is_empty() && is_word(text.as_bytes()[checked 0]) }

fn ends_with_word(text: Str) -> bool { !text.is_empty() && is_word(text.as_bytes()[checked text.byte_len() - 1]) }

fn is_all_word(text: Str) -> bool { text.as_bytes().iter().all(fn(byte) => is_word(byte)) }

// The part in front of `mark`, or all.
fn before(text: Str, mark: Str) -> String {
    match text.find(mark) {
        Some(at) => text[checked ..at].to_string(),
        None => text.to_string(),
    }
}

fn without_prefix(text: Str, prefix: Str) -> String {
    if text.starts_with(prefix) { text[checked prefix.byte_len()..].to_string() } else { text.to_string() }
}

// The name a signature starts with, behind `[T: Ord]` and `unsafe`.
fn name_of(signature: Str) -> String {
    var at = 0usize
    if signature.starts_with("[") {
        match signature.find("] ") {
            Some(end) => { at = end + 2 }
            None => {}
        }
    }
    let rest = without_prefix(signature[checked at..], "unsafe ")
    var end = 0usize
    while end < rest.byte_len() && is_word(rest.as_bytes()[checked end]) { end += 1 }
    rest.as_str()[checked ..end].to_string()
}

// The types that a line at the margin names.
fn types_in(line: Str) -> List[String] {
    var made = List[String].new()
    if line.ends_with("functions") { return made }
    if line == "built in: numbers" {
        for name in NUMBERS[..] { made.push(name.to_string()) }
        return made
    }
    if line == "built in: *T" {
        made.push("*T".to_string())
        made.push("Ptr".to_string())
        return made
    }
    var head = without_prefix(line, "built in: ")
    for word in ["trait ", "enum ", "any "][..] { head = without_prefix(head.as_str(), word) }
    head = before(head.as_str(), ": ")
    head = before(head.as_str(), " in ").replaced(" and ", ", ")
    head.push(',')
    var depth = 0
    var name = String.new()
    for c in head.chars() {
        if c == '[' { depth += 1 } else if c == ']' { depth -= 1 } else if depth == 0 {
            if c == ',' {
                made.push(name.trim().to_string())
                name.clear()
            } else { name.push(c) }
        }
    }
    made
}

// Links to other pieces become the command that shows them, links to error pages the code alone. Other text with `](` stays: `fn f[T: Copy](x: T)`
// is no link.
fn without_links(text: Str) -> String {
    var made = String.new()
    var from = 0usize
    loop {
        let rest = text[checked from..]
        let end = match rest.find("](") {
            Some(at) => at,
            None => break,
        }
        let len = match rest[checked end..].find(")") {
            Some(at) => at,
            None => break,
        }
        var start = end
        while start > 0 && rest.as_bytes()[checked start] != 91 { start -= 1 }
        if rest.as_bytes()[checked start] != 91 { break }
        let label = rest[checked start + 1..end]
        let link = rest[checked end + 2..end + len]
        if !link.ends_with(".md") || link.contains(" ") {
            made.push_str(rest[checked ..end + 2])
            from += end + 2
            continue
        }
        made.push_str(rest[checked ..start])
        let name = label.replaced("`", "")
        if link.contains("errors/") { made.push_str(label) } else { made.write_format(f"`ksc doc {name}`") }
        from += end + len + 1
    }
    made.push_str(text[checked from..])
    made
}

// `to_f32` and the like: the reference lists one conversion of each kind. This is the listed one, its type, and the type to put in place of that.
fn conversion(name: Str) -> Option[(Str, Str, String)] {
    let at = name.find("to_")?
    let (kind, to) = (name[checked ..at], name[checked at + 3..])
    let is_float = to == "f32" || to == "f64"
    if !NUMBERS[..].iter().any(fn(number) => number == to) { return None }
    if kind == "" { return Some(("to_i64", "i64", to.to_string())) }
    if is_float { return None }
    if kind == "try_" { return Some(("try_to_u8", "u8", to.to_string())) }
    if kind == "wrapping_" { return Some(("wrapping_to_u32", "u32", to.to_string())) }
    if kind == "truncated_" { return Some(("truncated_to_i32", "i32", to.to_string())) }
    None
}

fn is_quoted(text: Str, quote: Str) -> bool {
    text.byte_len() >= 2 && text.starts_with(quote) && text.ends_with(quote) && !text[checked 1..text.byte_len() - 1].contains(quote)
}

// The type of a literal, with or without `.to_string()`: a value that does not name its type. Or an empty text.
fn literal_type(text: Str) -> Str {
    let line = before(text, " //")
    let value = line.trim()
    if value.ends_with(".to_string()") { return if is_quoted(without_prefix(before(value, ".to_string()").as_str(), "f").as_str(), "\"") { "String" } else { "" } }
    if is_quoted(value, "\"") { return "Str" }
    if is_quoted(value, "'") { return "char" }
    if value.is_empty() || value.as_bytes()[checked 0] < 48 || value.as_bytes()[checked 0] > 57 { return "" }
    if !value.as_bytes().iter().all(fn(byte) => is_word(byte) || byte == 46) { return "" }
    var at = 0usize
    while at < value.byte_len() {
        let byte = value.as_bytes()[checked at]
        if !((byte >= 48 && byte <= 57) || byte == 46 || byte == 95) { break }
        at += 1
    }
    let suffix = value[checked at..]
    if suffix.is_empty() { return if value.contains(".") { "f64" } else { "i64" } }
    for i in 0..14usize { if NUMBERS[i] == suffix { return NUMBERS[i] } }
    ""
}

// `xs`, `List[i64]`, `Simd[f64, 4]` or a literal in quotes at the end of `text`.
fn receiver(text: Str) -> String {
    let bytes = text.as_bytes()
    if bytes.is_empty() { return String.new() }
    let last = bytes[checked bytes.len() - 1]
    var at = bytes.len()
    if last == 34 || last == 39 {
        at -= 1
        while at > 0 {
            at -= 1
            if bytes[checked at] == last { return text[checked at..].to_string() }
        }
        return String.new()
    }
    var depth = 0
    while at > 0 {
        let byte = bytes[checked at - 1]
        if byte == 93 { depth += 1 } else if byte == 91 && depth > 0 { depth -= 1 } else if depth == 0 && !is_word(byte) {
            // A field or the result of a call.
            if byte == 46 || byte == 41 { return String.new() }
            break
        }
        at -= 1
    }
    text[checked at..].to_string()
}

// What follows `name: ` or `let name = ` in `line`.
fn declares(line: Str, name: Str) -> Option[String] {
    var from = 0usize
    loop {
        let at = from + line[checked from..].find(name)?
        from = at + name.byte_len()
        let (front, behind) = (line[checked ..at], line[checked from..])
        if ends_with_word(front) { continue }
        if behind.starts_with(": ") { return Some(behind[checked 2..].to_string()) }
        if behind.starts_with(" = ") && (front.ends_with("let ") || front.ends_with("var ")) { return Some(behind[checked 3..].to_string()) }
    }
}

fn indent_of(line: Str) -> usize { line.byte_len() - line.trim_start().byte_len() }

// The lines from `at` on until all brackets are closed, if they are few. Or an empty text.
fn statement(lines: List[String], at: usize) -> String {
    let indent = indent_of(lines[checked at].as_str())
    var depth = 0
    var made = String.new()
    for line in lines.iter().skip(at).take(8) {
        for byte in line.as_bytes() {
            if byte == 40 || byte == 123 || byte == 91 { depth += 1 }
            if byte == 41 || byte == 125 || byte == 93 { depth -= 1 }
        }
        let own = if indent_of(line.as_str()) < indent { indent_of(line.as_str()) } else { indent }
        let rest = if own < indent { "" } else { line.as_str()[checked own..] }
        made.write_format(f"  {rest}\n")
        if depth <= 0 { return if depth == 0 { made } else { String.new() } }
    }
    String.new()
}

fn with_note(code: Str, note: Str) -> String {
    if note.is_empty() { f"{code}\n".to_string() } else { f"{code}  // {note}\n".to_string() }
}

fn has_marks(text: Str) -> bool { text.contains("[A]") || text.contains("[G]") }

impl Entry {
    fn is_of(self, ty: Str) -> bool { self.types.iter().any(fn(own) => own.as_str() == ty) }

    fn is_trait(self) -> bool { self.head.starts_with("trait ") }
}

impl Method {
    // Else it says which traits the type has.
    fn is_method(self) -> bool { !self.signature.starts_with("is ") }

    fn is_named(self, name: Str) -> bool { self.is_method() && name_of(self.signature.as_str()).as_str() == name }
}

impl Docs {
    fn load(own: OwnFiles, system: Str) -> Docs {
        var all = Names.new()
        let std = std_files.parsed(system, &all, fn(name: Str) -> String => own.find(f"std/{name}".to_string().as_str()).unwrap())
        var docs = Docs(topics: List.new(), entries: List.new(), abouts: List.new(), examples: List.new(), decls: decls.enter(std, Program(modules: List.new(), packages: List.new(), errors: List.new())), all: all, paths: Map.new(), pages: List.new())
        for file in own.files { if file.name.starts_with("errors/") { docs.pages.push(file.name.clone()) } }
        for file in own.files {
            let name = match file.name.strip_prefix("guide/") {
                Some(name) => name,
                None => continue,
            }
            if name.starts_with("std/") { continue }
            let text = own.text(file).replaced("\r", "")
            docs.read_blocks(text.as_str(), None)
            let body = before(text.as_str(), "<!-- also: ")
            var also = List[String].new()
            if body.byte_len() < text.byte_len() {
                let words = before(text.as_str()[checked body.byte_len() + 11..], "-->")
                for word in words.as_str().split(",") { if !word.trim().is_empty() { also.push(word.trim().to_string()) } }
            }
            var summary = String.new()
            for line in body.lines().skip(1) {
                if !line.is_empty() {
                    summary = line.to_string()
                    break
                }
            }
            docs.topics.push(Topic(name: before(name, ".md"), summary: summary, body: without_links(body.trim()), also: also))
        }
        for file in own.files {
            if !file.name.starts_with("guide/std/") { continue }
            let text = own.text(file).replaced("\r", "")
            docs.read_blocks(text.as_str(), Some(docs.abouts.len()))
            let front = before(text.as_str(), "\n```")
            docs.abouts.push(match front.split_once("\n") {
                Some((_, rest)) => without_links(rest.trim()).trim().to_string(),
                None => String.new(),
            })
        }
        docs.find_paths()
        docs
    }

    fn read_blocks(inout self, text: Str, about: Option[usize]) {
        // Of the block around the line; empty outside.
        var language = String.new()
        for line in text.lines() {
            if line.starts_with("```") {
                language = if !language.is_empty() { String.new() } else if line.byte_len() == 3 { "none".to_string() } else { line[checked 3..].to_string() }
                if language.starts_with("ks") { self.examples.push(List.new()) }
                continue
            }
            if language.starts_with("ks") { self.examples[checked self.examples.len() - 1].push(line.to_string()) }
            let of = match about {
                Some(of) => of,
                None => continue,
            }
            if language.as_str() != "text" || line.trim().is_empty() { continue }
            let front = before(line, "//")
            let code = front.trim()
            let note = if front.byte_len() < line.byte_len() { line[checked front.byte_len() + 2..].trim() } else { "" }
            if line.starts_with(" ") {
                self.entries[checked self.entries.len() - 1].methods.push(Method(signature: code.to_string(), note: note.to_string()))
                continue
            }
            var methods = List[Method].new()
            if code.starts_with("trait ") {
                match code.split_once(": ") {
                    Some((_, listed)) => { for one in listed.split("; ") { methods.push(Method(signature: one.to_string(), note: String.new())) } }
                    None => {}
                }
            }
            self.entries.push(Entry(types: types_in(code), head: code.to_string(), note: note.to_string(), methods: methods, about: of))
        }
    }

    // The type as it is written in the docs, for any upper and lower case. Or an empty text.
    fn type_name(self, name: Str) -> String {
        let small = name.to_string().lowercased()
        var made = String.new()
        for entry in self.entries {
            for ty in entry.types {
                if ty.as_str() == name { return ty.clone() }
                if made.is_empty() && ty.lowercased() == small { made = ty.clone() }
            }
        }
        made
    }

    fn find_paths(inout self) {
        for (id, row) in self.decls.rows.iter().enumerate() {
            if row.owner != NONE || row.name == NONE || self.decls.std_item(row.name) != id.wrapping_to_u32() { continue }
            let module = self.decls.std_name(id.wrapping_to_u32())
            let name = self.all.name(row.name)
            if module != names.CORE { let _ = self.paths.insert(name.to_string(), f"std.{self.all.name(module)}.{name}".to_string()) }
        }
    }

    // Or an empty text.
    fn path_of(self, name: Str) -> String {
        match self.paths.get(name) {
            Some(path) => path.clone(),
            None => String.new(),
        }
    }

    fn use_line(self, name: Str) -> String {
        let path = self.path_of(name)
        if path.is_empty() { path } else { f"  needs the line `use {path}`\n".to_string() }
    }

    fn index(self) -> String {
        var made = "ksc doc <name>...  shows a topic, a type, `Type.method`, a function or a method\nRead `ksc doc start` first.\n\nTopics:\n".to_string()
        for topic in self.topics { made.write_format(f"  {topic.name:<14} {topic.summary}\n") }
        for traits in [false, true][..] {
            made.push_str(if traits { "\nTraits:\n" } else { "\nTypes:\n" })
            for entry in self.entries {
                if entry.types.is_empty() || entry.note.is_empty() || entry.is_trait() != traits { continue }
                let (first, shown, note) = (entry.types[checked 0].clone(), entry.types.joined(", "), entry.note.clone())
                let path = self.path_of(first.as_str())
                made.write_format(f"  {shown:<14} {note}")
                match path.as_str().rsplit_once(".") {
                    Some((module, _)) => made.write_format(f" ({module})"),
                    None => {}
                }
                made.push('\n')
            }
        }
        var functions = List[String].new()
        for entry in self.entries { if entry.types.is_empty() { for of in entry.methods { functions.push(name_of(of.signature.as_str())) } } }
        let shown = functions.joined(", ")
        made.write_format(f"\nFunctions:\n  {shown}\n")
        made
    }

    fn own_methods(self, ty: Str, name: Str, inout found: List[Found]) {
        for entry in self.entries {
            if !entry.is_of(ty) { continue }
            for of in entry.methods { if of.is_named(name) { found.push(Found(owner: ty.to_string(), signature: of.signature.clone(), note: of.note.clone())) } }
        }
    }

    // A method of `ty`, also one that it has from a trait.
    fn method(self, ty: Str, name: Str) -> List[Found] {
        var found = List[Found].new()
        self.own_methods(ty, name, &found)
        if !found.is_empty() { return found }
        for entry in self.entries {
            if !entry.is_of(ty) { continue }
            for of in entry.methods {
                match of.signature.strip_prefix("is ") {
                    Some(traits) => { for one in traits.split(", ") { self.own_methods(one, name, &found) } }
                    None => {}
                }
            }
        }
        found
    }

    // The shortest use of `ty.name` in the examples, with the line that makes the value. `ty` is empty for a function.
    fn example(self, ty: Str, signature: Str) -> String {
        let name = name_of(signature)
        var best = String.new()
        for lines in self.examples {
            var start = 0usize
            for (i, line) in lines.iter().enumerate() {
                if !line.is_empty() && !line.starts_with(" ") && !line.starts_with("}") { start = i }
                let code = before(line.as_str(), " //")
                var from = 0usize
                loop {
                    let at = match code.as_str()[checked from..].find(name.as_str()) {
                        Some(at) => from + at,
                        None => break,
                    }
                    from = at + name.byte_len()
                    let (front, behind) = (code.as_str()[checked ..at], code.as_str()[checked from..])
                    if name.is_empty() { break }
                    if ends_with_word(front) || !(behind.starts_with("(") || behind.starts_with("[")) || front.ends_with("fn ") { continue }
                    let made = if ty.is_empty() { if front.ends_with(".") { Option[usize].None } else { Some(i) } } else { maker(lines, start, i, front, ty) }
                    let from_line = match made {
                        Some(from_line) => from_line,
                        None => continue,
                    }
                    var text = statement(lines, i)
                    if text.is_empty() { continue }
                    if from_line != i { text = f"  {lines[checked from_line].trim()}\n{text}".to_string() }
                    if best.is_empty() || text.byte_len() < best.byte_len() { best = text }
                }
            }
        }
        best
    }

    // The line for a conversion that the reference does not list itself. Or an empty text.
    fn conversion_line(self, name: Str) -> String {
        let (listed, from, to) = match conversion(name) {
            Some(found) => found,
            None => return String.new(),
        }
        if listed == name { return String.new() }
        var found = List[Found].new()
        self.own_methods("i64", listed, &found)
        if found.is_empty() { return String.new() }
        let shown = f"numbers: {found[checked 0].signature.replaced(from, to.as_str())}".to_string()
        f"{with_note(shown.as_str(), found[checked 0].note.as_str())}See `ksc doc numbers`.\n".to_string()
    }

    // The same for a `char`. It is a number of 21 bits, so some types have no `to_T` for it.
    fn char_conversion(self, ty: Str, name: Str) -> String {
        let (_, _, to) = match conversion(name) {
            Some(found) => found,
            None => return String.new(),
        }
        if ty != "char" { return String.new() }
        let kind = name[checked ..name.byte_len() - to.byte_len()]
        let is_small = to.as_str() == "i8" || to.as_str() == "u8" || to.as_str() == "i16" || to.as_str() == "u16"
        let listed = if kind == "to_" && !is_small { "to_u32" } else if kind == "wrapping_to_" { "wrapping_to_u8" } else if kind == "try_to_" { "try_to_u8" } else { return String.new() }
        let from = if listed == "to_u32" { "u32" } else { "u8" }
        let found = self.method(ty, listed)
        if found.is_empty() { return String.new() }
        let shown = f"char: {found[checked 0].signature.replaced(from, to.as_str())}".to_string()
        with_note(shown.as_str(), found[checked 0].note.replaced(from, to.as_str()).as_str())
    }

    // Every name that `ksc doc` knows.
    fn known(self) -> List[String] {
        var made = List[String].with_capacity(self.topics.len())
        for topic in self.topics {
            made.push(topic.name.clone())
            for word in topic.also { made.push(word.clone()) }
        }
        for entry in self.entries {
            for ty in entry.types { made.push(ty.clone()) }
            for of in entry.methods { if of.is_method() { made.push(name_of(of.signature.as_str())) } }
        }
        made
    }

    fn unknown(self, name: Str) -> String {
        var hint = String.new()
        var known = self.known()
        similar.push_suggestion(name, "", &known, &hint)
        if hint.is_empty() { f"nothing about `{name}`; `ksc doc` lists all topics and types".to_string() } else { f"nothing about `{name}`: {hint}".to_string() }
    }

    // The number of the topic with this name, or with this other word.
    fn topic(self, name: Str, others: bool) -> Option[usize] {
        for (i, topic) in self.topics.iter().enumerate() {
            if if others { topic.also.iter().any(fn(word) => word.as_str() == name) } else { topic.name.as_str() == name } { return Some(i) }
        }
        None
    }

    fn body(self, topic: usize) -> String { f"{self.topics[checked topic].body}\n".to_string() }

    // `std.sync` is a module.
    fn module_names(inout self, module: Str) -> String {
        let (id, _) = self.all.intern(f"{module} ".to_string().as_bytes(), 0)
        var made = String.new()
        if !is_all_word(module) || id == names.CORE || !self.decls.is_std_module(id) { return made }
        self.decls.push_std_names(id, self.all, &made)
        made.push('\n')
        made
    }

    fn look_up_method(self, ty: Str, name: Str, inout printed: Printed) -> Result[String, String] {
        let found = self.method(ty, name)
        if found.is_empty() {
            let is_number = NUMBERS[..].iter().any(fn(number) => number == ty)
            let line = if is_number { self.conversion_line(name) } else { self.char_conversion(ty, name) }
            if !line.is_empty() { return Ok(line) }
            var (known, others) = (List[String].new(), List[String].new())
            for entry in self.entries {
                if entry.is_of(ty) { for of in entry.methods { if of.is_method() { known.push(name_of(of.signature.as_str())) } } }
                if entry.methods.iter().any(fn(of) => name_of(of.signature.as_str()).as_str() == name) { for other in entry.types { others.push(other.clone()) } }
            }
            var (hint, text) = (String.new(), f"`{ty}` has no `{name}`".to_string())
            similar.push_suggestion(name, ty, &known, &hint)
            if !hint.is_empty() { text.write_format(f": {hint}") }
            let shown = others.joined(", ")
            if !others.is_empty() { text.write_format(f"; these have it: {shown}") }
            return Err(text)
        }
        var made = String.new()
        for of in found {
            let shown = if of.owner.as_str() == ty { f"{ty}: {of.signature}".to_string() } else { f"{ty} is {of.owner}: {of.signature}".to_string() }
            made.push_str(with_note(shown.as_str(), of.note.as_str()).as_str())
            if has_marks(of.note.as_str()) { printed.marks = true }
            var example = self.example(ty, of.signature.as_str())
            // Types that are listed together have the same method, so an example of one serves for all.
            for entry in self.entries {
                if !entry.is_of(of.owner.as_str()) || !entry.methods.iter().any(fn(other) => other.signature == of.signature) { continue }
                for other in entry.types { if example.is_empty() && other.as_str() != ty { example = self.example(other.as_str(), of.signature.as_str()) } }
            }
            made.push_str(example.as_str())
        }
        Ok(made)
    }

    // All that has this name and is no type or topic.
    fn methods(self, name: Str) -> String {
        var made = String.new()
        for entry in self.entries {
            let types = entry.types.joined(", ")
            for of in entry.methods {
                if !of.is_named(name) { continue }
                if !types.is_empty() {
                    made.push_str(with_note(f"{types}: {of.signature}".to_string().as_str(), of.note.as_str()).as_str())
                    continue
                }
                made.push_str(with_note(of.signature.as_str(), of.note.as_str()).as_str())
                made.push_str(self.use_line(name).as_str())
                made.push_str(self.example("", of.signature.as_str()).as_str())
            }
        }
        made
    }

    fn look_up(inout self, wanted: Str, inout printed: Printed) -> Result[String, String] {
        match self.topic(wanted, false) {
            Some(topic) => return Ok(self.body(topic)),
            None => {}
        }
        if self.pages.iter().any(fn(page) => page.as_str() == f"errors/{wanted}.md".to_string().as_str()) { return Err(f"`{wanted}` is an error code: `ksc explain {wanted}`".to_string()) }
        var arg = before(wanted, "(")
        if arg.starts_with("std.") {
            let rest = without_prefix(arg.as_str(), "std.")
            // `std.sync.Mutex` is `Mutex`.
            match rest.split_once(".") {
                Some((_, name)) => { arg = name.to_string() }
                None => {
                    let made = self.module_names(rest.as_str())
                    return if made.is_empty() { Err(self.unknown(arg.as_str())) } else { Ok(made) }
                }
            }
        }
        // `List[i64].push` is `List.push`.
        var (written, method) = (arg.clone(), String.new())
        match arg.rsplit_once(".") {
            Some((front, name)) => {
                written = front.to_string()
                method = name.to_string()
            }
            None => {}
        }
        let has_method = written.byte_len() < arg.byte_len()
        written = before(written.as_str(), "[")
        let ty = self.type_name(written.as_str())
        if has_method { return if ty.is_empty() { Err(self.unknown(written.as_str())) } else { self.look_up_method(ty.as_str(), method.as_str(), &printed) } }
        if ty != written || ty.is_empty() {
            let also = self.topic(arg.as_str(), true)
            var found = self.methods(arg.as_str())
            found.push_str(self.conversion_line(arg.as_str()).as_str())
            if !found.is_empty() {
                if has_marks(found.as_str()) { printed.marks = true }
                match also {
                    Some(topic) => found.write_format(f"See `ksc doc {self.topics[checked topic].name}`.\n"),
                    None => {}
                }
                return Ok(found)
            }
            let topic = if also.is_some() { also } else { self.topic(arg.lowercased().as_str(), false) }
            match topic {
                Some(topic) => return Ok(self.body(topic)),
                None => {}
            }
        }
        if ty.is_empty() { return Err(self.unknown(arg.as_str())) }
        self.shown_type(ty.as_str(), &printed)
    }

    fn shown_type(self, ty: Str, inout printed: Printed) -> Result[String, String] {
        var (heads, lines, note) = (String.new(), String.new(), String.new())
        var abouts = List[usize].new()
        for entry in self.entries {
            if !entry.is_of(ty) { continue }
            if !abouts.iter().any(fn(other) => other == entry.about) { abouts.push(entry.about) }
            if note.is_empty() { note = entry.note.clone() }
            if entry.is_trait() || entry.head.starts_with("enum ") { heads.push_str(with_note(entry.head.as_str(), entry.note.as_str()).as_str()) }
            if entry.is_trait() && entry.head.contains(": ") { continue }
            for of in entry.methods { lines.write_format(f"  {with_note(of.signature.as_str(), of.note.as_str())}") }
        }
        if heads.is_empty() { heads = with_note(ty, note.as_str()) }
        if has_marks(lines.as_str()) { printed.marks = true }
        var made = f"{heads}{self.use_line(ty)}{lines}".to_string()
        for about in abouts {
            if printed.abouts.iter().any(fn(other) => other == about) { continue }
            printed.abouts.push(about)
            if !self.abouts[checked about].is_empty() { made.write_format(f"\n{self.abouts[checked about]}\n") }
        }
        Ok(made)
    }
}

// For an example with `front.name(..)` in line `at`: the line that makes the value, or `at` if there is no such line and none is needed. Nothing if
// the value is not known to be a `ty`.
fn maker(lines: List[String], start: usize, at: usize, front: Str, ty: Str) -> Option[usize] {
    if !front.ends_with(".") { return None }
    let value = receiver(front[checked ..front.byte_len() - 1])
    if before(value.as_str(), "[").as_str() == ty || literal_type(value.as_str()) == ty { return Some(at) }
    if value.is_empty() || !is_all_word(value.as_str()) { return None }
    // The last line above that makes it or takes it as a parameter.
    var line = at + 1
    while line > start {
        line -= 1
        match declares(lines[checked line].as_str(), value.as_str()) {
            Some(made) => {
                let is_named = made.starts_with(ty) && !starts_with_word(made.as_str()[checked ty.byte_len()..])
                return if is_named || literal_type(made.as_str()) == ty { Some(line) } else { None }
            }
            None => {}
        }
    }
    None
}

// `system` as `Platform` has it.
pub fn doc(io: BlockingIo, system: Str, args: List[String]) -> Result[(), String] {
    let own = OwnFiles.load()
    var docs = Docs.load(own, system)
    if args.len() <= 2 {
        io.print(docs.index().as_str())
        return Ok(())
    }
    // `par for`, also in quotes, is `par-for`.
    var wanted = List[String].new()
    var can_join = false
    for word in args.iter().skip(2) {
        let arg = word.trim().replaced(" ", "-")
        if can_join {
            let both = f"{wanted[checked wanted.len() - 1]}-{arg}".to_string()
            if docs.topic(both.as_str(), false).is_some() || docs.topic(both.as_str(), true).is_some() {
                let last = wanted.len() - 1
                wanted[checked last] = both
                can_join = false
                continue
            }
        }
        wanted.push(move arg)
        can_join = true
    }
    var printed = Printed(abouts: List.new(), marks: false)
    var (found, errors) = (List[String].new(), List[String].new())
    for name in wanted {
        match docs.look_up(name.as_str(), &printed) {
            Ok(text) => if !found.iter().any(fn(other) => other == text) { found.push(move text) },
            Err(why) => errors.push(move why),
        }
    }
    io.print(found.joined("\n").as_str())
    if printed.marks { io.println("\n[A] allocates, [G] only when out of room. More: `ksc doc signatures`.") }
    if errors.is_empty() { Ok(()) } else { Err(errors.joined("\nerror: ")) }
}

// `ksc explain`: the page of an error, or all of them.
pub fn explain(io: BlockingIo, args: List[String]) -> Result[(), String] {
    if args.len() <= 2 { return Err("missing error code (try `ksc explain E0011` or `ksc explain --list`)".to_string()) }
    let own = OwnFiles.load()
    let code = args[checked 2].as_str()
    if code != "--list" {
        let page = match own.find(f"errors/{code}.md".to_string().as_str()) {
            Some(page) => page,
            None => return Err(f"unknown error code `{code}` (run `ksc explain --list` to see all codes)".to_string()),
        }
        io.println(page.replaced("\r", "").trim_end())
        return Ok(())
    }
    let is_table = args.iter().any(fn(arg) => arg.as_str() == "--markdown")
    if is_table { io.print("# KS-Lang Error Code Index\n\nRun `ksc explain <code>` from the CLI to view any page, or `ksc explain --list` to list all codes.\n\n| Code | Title |\n| --- | --- |\n") }
    for file in own.files {
        if !file.name.starts_with("errors/") { continue }
        // Its first line is `# E0001: Lexical error`.
        for line in own.text(file).lines() {
            match line[checked 2..].split_once(": ") {
                Some((name, title)) => if is_table { io.println(f"| [{name}]({name}.md) | {title} |") } else { io.println(f"{name}: {title}") },
                None => {}
            }
            break
        }
    }
    Ok(())
}
