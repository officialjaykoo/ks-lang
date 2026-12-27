//! `ksc doc`: looks up one piece of `docs/guide`, or one type or method of its reference.
//!
//! A topic is `docs/guide/NAME.md`: a title, a line that says what it is about, the text, and maybe
//! `<!-- also: ... -->` with other words for it. The files in `docs/guide/std` list the types of std in `text`
//! blocks: a line at the margin names a type, or several with the same methods; those below it are the methods.

use std::collections::BTreeSet;

use ks_sema::name_suggestion;

include!(concat!(env!("OUT_DIR"), "/guide.rs"));

struct Topic {
    name: &'static str,
    summary: String,
    body: String,
    also: Vec<String>,
}

/// A line at the margin of a `text` block with what is below it.
struct Entry {
    /// As it is written, without the note.
    head: String,
    note: String,
    /// The names of the types, without type parameters; empty for functions.
    types: Vec<String>,
    /// Signature and note.
    lines: Vec<(String, String)>,
    /// The text of its file.
    about: usize,
}

struct Docs {
    topics: Vec<Topic>,
    entries: Vec<Entry>,
    abouts: Vec<String>,
    /// The lines of each example.
    examples: Vec<Vec<String>>,
}

const NUMBERS: [&str; 14] =
    ["i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64"];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The name a signature starts with, behind `[T: Ord]` and `unsafe`.
fn name_of(sig: &str) -> &str {
    let mut sig = sig;
    if sig.starts_with('[') {
        sig = sig.split_once("] ").map_or(sig, |(_, rest)| rest);
    }
    let sig = sig.strip_prefix("unsafe ").unwrap_or(sig);
    &sig[..sig.find(|c| !is_word(c)).unwrap_or(sig.len())]
}

/// The types that a line at the margin names.
fn types_in(head: &str) -> Vec<String> {
    if head.ends_with("functions") {
        return Vec::new();
    }
    if head == "built in: numbers" {
        return NUMBERS.map(String::from).to_vec();
    }
    if head == "built in: *T" {
        return vec!["*T".into(), "Ptr".into()];
    }
    let mut head = head.strip_prefix("built in: ").unwrap_or(head);
    for word in ["trait ", "enum ", "any "] {
        head = head.strip_prefix(word).unwrap_or(head);
    }
    let head = head.split(": ").next().unwrap().split(" in ").next().unwrap().replace(" and ", ", ");
    let mut out = Vec::new();
    let mut depth = 0;
    let mut name = String::new();
    for c in head.chars().chain([',']) {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => out.push(std::mem::take(&mut name).trim().to_string()),
            _ if depth == 0 => name.push(c),
            _ => {}
        }
    }
    out
}

/// Links to other pieces become the command that shows them, links to error pages the code alone.
/// Other text with `](` stays: `fn f[T: Copy](x: T)` is no link.
fn without_links(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(end) = rest.find("](") {
        let (Some(start), Some(len)) = (rest[..end].rfind('['), rest[end..].find(')')) else { break };
        let (label, target) = (&rest[start + 1..end], &rest[end + 2..end + len]);
        if !target.ends_with(".md") || target.contains(' ') {
            out += &rest[..end + 2];
            rest = &rest[end + 2..];
            continue;
        }
        out += &rest[..start];
        if target.contains("errors/") {
            out += label;
        } else {
            out += &format!("`ksc doc {}`", label.trim_matches('`'));
        }
        rest = &rest[end + len + 1..];
    }
    out + rest
}

/// `to_f32` and the like: the reference lists one conversion of each kind. This is the listed one,
/// and the type to put in place of its own.
fn conversion(name: &str) -> Option<(&'static str, &'static str, &str)> {
    let (kind, to) = name.split_once("to_")?;
    let is_float = matches!(to, "f32" | "f64");
    if !is_float && !types_in("built in: numbers").iter().any(|t| t == to) {
        return None;
    }
    match kind {
        "" => Some(("to_i64", "i64", to)),
        "try_" if !is_float => Some(("try_to_u8", "u8", to)),
        "wrapping_" if !is_float => Some(("wrapping_to_u32", "u32", to)),
        "truncated_" if !is_float => Some(("truncated_to_i32", "i32", to)),
        _ => None,
    }
}

impl Docs {
    fn load() -> Docs {
        let mut docs = Docs { topics: Vec::new(), entries: Vec::new(), abouts: Vec::new(), examples: Vec::new() };
        for (name, text) in TOPICS {
            let text = text.replace('\r', "");
            let (body, also) = match text.split_once("<!-- also: ") {
                Some((body, also)) => (body, also.split("-->").next().unwrap()),
                None => (text.as_str(), ""),
            };
            docs.read_blocks(&text, None);
            docs.topics.push(Topic {
                name,
                summary: body.lines().skip(1).find(|l| !l.is_empty()).unwrap_or("").to_string(),
                body: without_links(body.trim()),
                also: also.split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect(),
            });
        }
        for (_, text) in STD {
            let text = text.replace('\r', "");
            docs.read_blocks(&text, Some(docs.abouts.len()));
            let before = text.split("\n```").next().unwrap();
            docs.abouts.push(without_links(before.split_once('\n').map_or("", |(_, rest)| rest).trim()));
        }
        docs
    }

    fn read_blocks(&mut self, text: &str, about: Option<usize>) {
        let mut fence = "";
        for line in text.lines() {
            if let Some(lang) = line.strip_prefix("```") {
                fence = if fence.is_empty() { if lang.is_empty() { "none" } else { lang } } else { "" };
                if fence.starts_with("ks") {
                    self.examples.push(Vec::new());
                }
                continue;
            }
            if fence.starts_with("ks") {
                self.examples.last_mut().unwrap().push(line.to_string());
            }
            let Some(about) = about.filter(|_| fence == "text" && !line.trim().is_empty()) else { continue };
            let (code, note) = line.split_once("//").unwrap_or((line, ""));
            let (code, note) = (code.trim().to_string(), note.trim().to_string());
            if line.starts_with(' ') {
                self.entries.last_mut().expect("a type before its methods").lines.push((code, note));
                continue;
            }
            let lines = match code.strip_prefix("trait ").and_then(|c| c.split_once(": ")) {
                Some((_, methods)) => methods.split("; ").map(|m| (m.to_string(), String::new())).collect(),
                None => Vec::new(),
            };
            self.entries.push(Entry { types: types_in(&code), head: code, note, lines, about });
        }
    }

    fn of_type<'a>(&'a self, ty: &'a str) -> impl Iterator<Item = &'a Entry> {
        self.entries.iter().filter(move |e| e.types.iter().any(|t| t == ty))
    }

    /// The type as it is written in the docs, for any upper and lower case.
    fn type_name(&self, name: &str) -> Option<&str> {
        let all = || self.entries.iter().flat_map(|e| &e.types);
        all().find(|t| *t == name).or_else(|| all().find(|t| t.eq_ignore_ascii_case(name))).map(String::as_str)
    }

    fn index(&self) -> String {
        let mut out = String::from("ksc doc <name>...  shows a topic, a type, `Type.method`, a function or a method\nRead `ksc doc start` first.\n\nTopics:\n");
        for t in &self.topics {
            out += &format!("  {:<14} {}\n", t.name, t.summary);
        }
        out += "\nTypes:\n";
        let line = |e: &Entry| {
            let path = ks_sema::std_path(&e.types[0]);
            let module = path.as_deref().and_then(|p| p.rsplit_once('.')).map_or(String::new(), |(module, _)| format!(" ({module})"));
            format!("  {:<14} {}{module}\n", e.types.join(", "), e.note)
        };
        let (traits, types): (Vec<&Entry>, Vec<&Entry>) =
            self.entries.iter().filter(|e| !e.types.is_empty() && !e.note.is_empty()).partition(|e| e.head.starts_with("trait "));
        out.extend(types.into_iter().map(line));
        out += "\nTraits:\n";
        out.extend(traits.into_iter().map(line));
        let names: Vec<&str> =
            self.entries.iter().filter(|e| e.types.is_empty()).flat_map(|e| &e.lines).map(|(sig, _)| name_of(sig)).collect();
        out + "\nFunctions:\n  " + &names.join(", ") + "\n"
    }

    /// A method of `ty`, also one that it has from a trait: the type or trait it belongs to, signature and note.
    fn method<'a>(&'a self, ty: &'a str, name: &str) -> Vec<(&'a str, &'a str, &'a str)> {
        let own = |ty: &'a str| -> Vec<(&'a str, &'a str, &'a str)> {
            let lines = self.of_type(ty).flat_map(|e| &e.lines).filter(|(sig, _)| !sig.starts_with("is ") && name_of(sig) == name);
            lines.map(|(sig, note)| (ty, sig.as_str(), note.as_str())).collect()
        };
        let found = own(ty);
        if !found.is_empty() {
            return found;
        }
        let traits = self.of_type(ty).flat_map(|e| &e.lines).filter_map(|(sig, _)| sig.strip_prefix("is "));
        traits.flat_map(|t| t.split(", ")).flat_map(own).collect()
    }

    /// The shortest use of `ty.name` in the examples, with the line that makes the value. `ty` is empty for a function.
    fn example(&self, ty: &str, sig: &str) -> Option<String> {
        let name = name_of(sig);
        let mut best: Option<String> = None;
        for lines in &self.examples {
            let mut start = 0;
            for (i, line) in lines.iter().enumerate() {
                if !line.is_empty() && !line.starts_with([' ', '}']) {
                    start = i;
                }
                let code = line.split(" //").next().unwrap();
                for (at, _) in code.match_indices(name) {
                    let (before, after) = (&code[..at], &code[at + name.len()..]);
                    if before.ends_with(is_word) || !after.starts_with(['(', '[']) || before.ends_with("fn ") {
                        continue;
                    }
                    let mut decl = None;
                    if ty.is_empty() {
                        if before.ends_with('.') {
                            continue;
                        }
                    } else {
                        let Some(receiver) = before.strip_suffix('.').map(receiver) else { continue };
                        let base = receiver.split('[').next().unwrap();
                        if base != ty && literal_type(receiver) != Some(ty) {
                            if receiver.is_empty() || !receiver.chars().all(is_word) {
                                continue;
                            }
                            // The last line above that makes `receiver` or takes it as a parameter.
                            let made = (start..=i).rev().find_map(|k| Some((k, declares(&lines[k], receiver)?)));
                            let Some((made, value)) = made else { continue };
                            let is_named = value.strip_prefix(ty).is_some_and(|rest| !rest.starts_with(is_word));
                            if !is_named && literal_type(value) != Some(ty) {
                                continue;
                            }
                            decl = Some(made).filter(|k| *k != i);
                        }
                    }
                    let Some(text) = statement(lines, i) else { continue };
                    let text = match decl {
                        Some(k) => format!("  {}\n{text}", lines[k].trim()),
                        None => text,
                    };
                    if best.as_ref().is_none_or(|b| text.len() < b.len()) {
                        best = Some(text);
                    }
                }
            }
        }
        best
    }

    /// The line for a conversion that the reference does not list itself.
    fn conversion_line(&self, name: &str) -> Option<String> {
        let (listed, from, to) = conversion(name).filter(|(listed, ..)| *listed != name)?;
        let (sig, note) = self.of_type("i64").flat_map(|e| &e.lines).find(|(sig, _)| name_of(sig) == listed)?;
        Some(with_note(&format!("numbers: {}", sig.replace(from, to)), note) + "See `ksc doc numbers`.\n")
    }

    /// The same for a `char`. It is a number of 21 bits, so some types have no `to_T` for it.
    fn char_conversion(&self, ty: &str, name: &str) -> Option<String> {
        let (_, _, to) = conversion(name).filter(|_| ty == "char")?;
        let listed = match name.strip_suffix(to)? {
            "to_" if !matches!(to, "i8" | "u8" | "i16" | "u16") => "to_u32",
            "wrapping_to_" => "wrapping_to_u8",
            "try_to_" => "try_to_u8",
            _ => return None,
        };
        let (_, _, from) = conversion(listed)?;
        let (_, sig, note) = self.method(ty, listed).into_iter().next()?;
        Some(with_note(&format!("char: {}", sig.replace(from, to)), &note.replace(from, to)))
    }

    /// Every name that `ksc doc` knows.
    fn names(&self) -> BTreeSet<&str> {
        let topics = self.topics.iter().flat_map(|t| t.also.iter().map(String::as_str).chain([t.name]));
        let types = self.entries.iter().flat_map(|e| &e.types).map(String::as_str);
        let lines = self.entries.iter().flat_map(|e| &e.lines).filter(|(sig, _)| !sig.starts_with("is "));
        topics.chain(types).chain(lines.map(|(sig, _)| name_of(sig))).collect()
    }
}

/// The type of a literal, with or without `.to_string()`: a value that does not name its type.
fn literal_type(value: &str) -> Option<&'static str> {
    let value = value.split(" //").next().unwrap().trim();
    let (text, to_string) = value.strip_suffix(".to_string()").map_or((value, false), |v| (v, true));
    let is_quoted = |s: &str, quote: char| {
        s.strip_prefix(quote).and_then(|s| s.strip_suffix(quote)).is_some_and(|s| !s.contains(quote))
    };
    if to_string {
        return is_quoted(text.strip_prefix('f').unwrap_or(text), '"').then_some("String");
    }
    if is_quoted(text, '"') {
        return Some("Str");
    }
    if is_quoted(text, '\'') {
        return Some("char");
    }
    if !text.starts_with(|c: char| c.is_ascii_digit()) || !text.chars().all(|c| is_word(c) || c == '.') {
        return None;
    }
    let digits = text.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '_');
    match digits {
        "" => Some(if text.contains('.') { "f64" } else { "i64" }),
        suffix => NUMBERS.into_iter().find(|t| *t == suffix),
    }
}

/// `xs`, `List[i64]`, `Simd[f64, 4]` or a literal in quotes at the end of `before`.
fn receiver(before: &str) -> &str {
    if let Some(quote) = before.chars().last().filter(|c| matches!(c, '"' | '\'')) {
        return before[..before.len() - 1].rfind(quote).map_or("", |start| &before[start..]);
    }
    let mut depth = 0;
    for (i, c) in before.char_indices().rev() {
        match c {
            ']' => depth += 1,
            '[' if depth > 0 => depth -= 1,
            _ if depth > 0 || is_word(c) => {}
            // A field or the result of a call.
            '.' | ')' => return "",
            _ => return &before[i + c.len_utf8()..],
        }
    }
    before
}

/// What follows `name: ` or `let name = ` in `line`.
fn declares<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.match_indices(name).find_map(|(at, _)| {
        let (before, after) = (&line[..at], &line[at + name.len()..]);
        if before.ends_with(is_word) {
            return None;
        }
        let made = before.ends_with("let ") || before.ends_with("var ");
        after.strip_prefix(": ").or_else(|| after.strip_prefix(" = ").filter(|_| made))
    })
}

/// The lines from `at` on until all brackets are closed, if they are few.
fn statement(lines: &[String], at: usize) -> Option<String> {
    let indent = lines[at].len() - lines[at].trim_start().len();
    let mut depth = 0i32;
    let mut out = String::new();
    for line in lines.iter().skip(at).take(8) {
        depth += line.matches(['(', '{', '[']).count() as i32 - line.matches([')', '}', ']']).count() as i32;
        out += &format!("  {}\n", line.get(indent..).unwrap_or(""));
        if depth <= 0 {
            return (depth == 0).then_some(out);
        }
    }
    None
}

fn with_note(code: &str, note: &str) -> String {
    if note.is_empty() { format!("{code}\n") } else { format!("{code}  // {note}\n") }
}

/// What several names on one command line have in common is printed once.
#[derive(Default)]
struct Printed {
    abouts: BTreeSet<usize>,
    marks: bool,
}

fn look_up(docs: &Docs, arg: &str, printed: &mut Printed) -> Result<String, String> {
    let topic = |name: &str| docs.topics.iter().find(|t| t.name == name);
    if let Some(t) = topic(arg) {
        return Ok(t.body.clone() + "\n");
    }
    if ks_syntax::lookup_error(arg).is_some() {
        return Err(format!("`{arg}` is an error code: `ksc explain {arg}`"));
    }
    let arg = arg.split('(').next().unwrap();
    // `std.sync` is a module, and `std.sync.Mutex` is `Mutex`.
    let arg = match arg.strip_prefix("std.").map(|rest| (rest, rest.split_once('.'))) {
        Some((module, None)) => return ks_sema::std_module_names(module).map(|names| names + "\n").ok_or_else(|| unknown(docs, arg)),
        Some((_, Some((_, name)))) => name,
        None => arg,
    };
    // `List[i64].push` is `List.push`.
    let (ty, method) = match arg.rsplit_once('.') {
        Some((ty, method)) => (ty, Some(method)),
        None => (arg, None),
    };
    let ty = ty.split('[').next().unwrap();

    if let Some(method) = method {
        let Some(ty) = docs.type_name(ty) else {
            return Err(unknown(docs, ty));
        };
        let found = docs.method(ty, method);
        if found.is_empty() && docs.of_type(ty).any(|e| e.head == "built in: numbers")
            && let Some(line) = docs.conversion_line(method)
        {
            return Ok(line);
        }
        if found.is_empty() && let Some(line) = docs.char_conversion(ty, method) {
            return Ok(line);
        }
        if found.is_empty() {
            let lines = docs.of_type(ty).flat_map(|e| &e.lines).filter(|(sig, _)| !sig.starts_with("is "));
            let known: Vec<&str> = lines.map(|(sig, _)| name_of(sig)).collect();
            let mut msg = format!("`{ty}` has no `{method}`");
            if let Some(hint) = name_suggestion(method, ty, &known) {
                msg += &format!(": {hint}");
            }
            let others: Vec<&str> = (docs.entries.iter())
                .filter(|e| e.lines.iter().any(|(sig, _)| name_of(sig) == method))
                .flat_map(|e| e.types.iter().map(String::as_str))
                .collect();
            if !others.is_empty() {
                msg += &format!("; these have it: {}", others.join(", "));
            }
            return Err(msg);
        }
        let mut out = String::new();
        for (owner, sig, note) in found {
            let shown = if owner == ty { format!("{ty}: {sig}") } else { format!("{ty} is {owner}: {sig}") };
            out += &with_note(&shown, note);
            printed.marks |= note.contains("[A]") || note.contains("[G]");
            // Types that are listed together have the same method, so an example of one serves for all.
            let together = docs.of_type(owner).filter(|e| e.lines.iter().any(|(s, _)| s == sig)).flat_map(|e| &e.types);
            let example = docs.example(ty, sig).or_else(|| together.filter(|t| *t != ty).find_map(|t| docs.example(t, sig)));
            out += &example.unwrap_or_default();
        }
        return Ok(out);
    }

    let methods = || {
        let mut out = String::new();
        for e in &docs.entries {
            for (sig, note) in e.lines.iter().filter(|(sig, _)| !sig.starts_with("is ") && name_of(sig) == arg) {
                out += &if e.types.is_empty() { with_note(sig, note) } else { with_note(&format!("{}: {sig}", e.types.join(", ")), note) };
                if e.types.is_empty() {
                    out += &use_line(arg);
                    out += &docs.example("", sig).unwrap_or_default();
                }
            }
        }
        out
    };
    let is_exact = |ty: &str| docs.of_type(ty).next().is_some();
    let also = docs.topics.iter().find(|t| t.also.iter().any(|w| w == arg));
    if !is_exact(ty) {
        let mut found = methods() + &docs.conversion_line(arg).unwrap_or_default();
        if !found.is_empty() {
            printed.marks |= found.contains("[A]") || found.contains("[G]");
            if let Some(t) = also {
                found += &format!("See `ksc doc {}`.\n", t.name);
            }
            return Ok(found);
        }
        if let Some(t) = also.or_else(|| topic(&arg.to_lowercase())) {
            return Ok(t.body.clone() + "\n");
        }
    }
    let Some(ty) = docs.type_name(ty) else { return Err(unknown(docs, arg)) };
    let mut heads = String::new();
    let mut lines = String::new();
    let mut abouts = BTreeSet::new();
    for e in docs.of_type(ty) {
        abouts.insert(e.about);
        if e.head.starts_with("enum ") || e.head.starts_with("trait ") {
            heads += &with_note(&e.head, &e.note);
        }
        if !(e.head.starts_with("trait ") && e.head.contains(": ")) {
            lines.extend(e.lines.iter().map(|(sig, note)| format!("  {}", with_note(sig, note))));
        }
    }
    if heads.is_empty() {
        heads = with_note(ty, docs.of_type(ty).map(|e| e.note.as_str()).find(|n| !n.is_empty()).unwrap_or(""));
    }
    printed.marks |= lines.contains("[A]") || lines.contains("[G]");
    let mut out = heads + &use_line(ty) + &lines;
    for about in abouts {
        if printed.abouts.insert(about) && !docs.abouts[about].is_empty() {
            out += &format!("\n{}\n", docs.abouts[about]);
        }
    }
    Ok(out)
}

/// For a name that is in a module of std.
fn use_line(name: &str) -> String {
    ks_sema::std_path(name).map_or(String::new(), |path| format!("  needs the line `use {path}`\n"))
}

fn unknown(docs: &Docs, name: &str) -> String {
    let known: Vec<&str> = docs.names().into_iter().collect();
    match name_suggestion(name, "", &known) {
        Some(hint) => format!("nothing about `{name}`: {hint}"),
        None => format!("nothing about `{name}`; `ksc doc` lists all topics and types"),
    }
}

pub fn doc_cmd(args: &[String]) -> Result<(), String> {
    let docs = Docs::load();
    if args.is_empty() {
        print!("{}", docs.index());
        return Ok(());
    }
    let mut printed = Printed::default();
    let mut errors = Vec::new();
    let mut found = Vec::new();
    // `par for`, also in quotes, is `par-for`.
    let is_topic = |name: &str| docs.topics.iter().any(|t| t.name == name || t.also.iter().any(|w| w == name));
    let mut names: Vec<String> = Vec::new();
    let mut can_join = false;
    for arg in args {
        let arg = arg.trim().replace(' ', "-");
        let joined = names.last().map(|last| format!("{last}-{arg}")).filter(|n| can_join && is_topic(n));
        can_join = joined.is_none();
        match joined {
            Some(joined) => *names.last_mut().unwrap() = joined,
            None => names.push(arg),
        }
    }
    for arg in &names {
        match look_up(&docs, arg, &mut printed) {
            Ok(text) if !found.contains(&text) => found.push(text),
            Ok(_) => {}
            Err(e) => errors.push(e),
        }
    }
    print!("{}", found.join("\n"));
    if printed.marks {
        println!("\n[A] allocates, [G] only when out of room. More: `ksc doc signatures`.");
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\nerror: ")) }
}
