// Shows errors to the user: with their lines of the source, or as one line of JSON each, for programs. Both are the same as in Rust.

use base.errors.Applicability
use base.errors.Code
use base.errors.Fix
use base.errors.Report
use base.errors.Span
use check.diag.hints.Hint
use check.diag.hints.FILE_NAME
use check.diag.hints.LENGTH
use parse.loader.Program

// More errors than this are only counted for a reader. A program gets them all.
comptime let MOST: usize = 50
// The same for hints about a known length, which come behind all others.
comptime let MOST_LENGTHS: usize = 5
comptime let TAB: usize = 4

// The topics of `ksc doc` that help with an error.
comptime let TOPICS: Array[(Code, Str), 18] = [
    (Code.E0002, "start"), (Code.E0011, "parameters"), (Code.E0019, "errors"), (Code.E0020, "modules"), (Code.E0023, "drop"), (Code.E0026, "closures"),
    (Code.E0027, "formatting"), (Code.E0029, "comptime"), (Code.E0031, "unsafe"), (Code.E0032, "c-calls"), (Code.E0033, "threads"), (Code.E0034, "par-for"),
    (Code.E0035, "regions"), (Code.E0036, "vector-for"), (Code.E0039, "habits"), (Code.E0046, "proofs"), (Code.E0047, "proofs"), (Code.E0048, "proofs"),
]

// The numbers of the colors.
comptime let FRAME: Str = "38;5;246"
comptime let SIDE: Str = "38;5;240"
comptime let TEXT: Str = "38;5;249"
comptime let NOTE: Str = "38;5;115"
comptime let RED: Str = "31"

// An error with its file. Without a text it has no place in one.
pub type Shown {
    pub path: String,
    pub src: Option[String],
    pub is_std: bool,
    pub report: Report,
}

fn topic_of(code: Code) -> String {
    for of in TOPICS[..] { if of.0 == code { return of.1.to_string() } }
    String.new()
}

pub fn quote(text: Str, inout to: String) {
    to.push('"')
    for c in text.chars() {
        if c == '"' { to.push_str("\\\"") } else if c == '\\' { to.push_str("\\\\") } else if c == '\n' { to.push_str("\\n") } else if c == '\r' { to.push_str("\\r") } else if c == '\t' { to.push_str("\\t") } else if c.to_u32() < 32 { to.write_format(f"\\u{c.to_u32():04x}") } else { to.push(c) }
    }
    to.push('"')
}

// The line and the column of a byte, both from 1. The columns are characters.
pub fn line_and_column(src: Str, at: u32) -> (usize, usize) {
    var (line, column) = (1usize, 1usize)
    for (i, byte) in src.as_bytes().iter().enumerate() {
        if i >= at.to_usize() { break }
        if byte == 10 {
            line += 1
            column = 1
        } else if byte & 0xC0 != 0x80 { column += 1 }
    }
    (line, column)
}

fn span_json(src: Str, span: Span, inout to: String) {
    let (line, column) = line_and_column(src, span.start)
    let (last, end) = line_and_column(src, span.end)
    to.write_format(f"{{\"start\":{span.start},\"end\":{span.end},\"line_start\":{line},\"col_start\":{column},\"line_end\":{last},\"col_end\":{end}}}")
}

fn fix_json(src: Str, fix: Fix, inout to: String) {
    to.push_str("{\"label\":")
    quote(fix.label.as_str(), &to)
    to.push_str(if fix.applicability == Applicability.MachineApplicable { ",\"applicability\":\"machine-applicable\",\"edits\":[" } else { ",\"applicability\":\"maybe-incorrect\",\"edits\":[" })
    for (i, edit) in fix.edits.iter().enumerate() {
        to.push_str(if i > 0 { ",{\"span\":" } else { "{\"span\":" })
        span_json(src, edit.span, &to)
        to.push_str(",\"replacement\":")
        quote(edit.replacement.as_str(), &to)
        to.push_str(",\"label\":")
        quote(edit.label.as_str(), &to)
        to.push('}')
    }
    // They say in which file. All others are in the one of the error.
    for (i, far) in fix.elsewhere.iter().enumerate() {
        let (span, end) = (far.edit.span, far.column + (far.edit.span.end - far.edit.span.start).to_usize())
        to.push_str(if i + fix.edits.len() > 0 { ",{\"file\":" } else { "{\"file\":" })
        quote(far.path.as_str(), &to)
        to.write_format(f",\"span\":{{\"start\":{span.start},\"end\":{span.end},\"line_start\":{far.line},\"col_start\":{far.column},\"line_end\":{far.line},\"col_end\":{end}}},\"replacement\":")
        quote(far.edit.replacement.as_str(), &to)
        to.push_str(",\"label\":")
        quote(far.edit.label.as_str(), &to)
        to.push('}')
    }
    to.push_str("]}")
}

fn json(of: Shown, inout to: String) {
    to.write_format(f"{{\"severity\":\"error\",\"code\":\"{of.report.code}\",\"message\":")
    quote(of.report.message.as_str(), &to)
    to.push_str(",\"hint\":")
    match of.report.hint {
        Some(hint) => quote(hint.as_str(), &to),
        None => to.push_str("null"),
    }
    to.push_str(",\"topic\":")
    let topic = topic_of(of.report.code)
    if topic.is_empty() { to.push_str("null") } else { quote(topic.as_str(), &to) }
    to.push_str(",\"file\":")
    quote(of.path.as_str(), &to)
    to.push_str(",\"span\":")
    match of.src {
        Some(src) => {
            span_json(src.as_str(), of.report.span, &to)
            to.push_str(",\"fixes\":[")
            for (i, fix) in of.report.fixes.iter().enumerate() {
                if i > 0 { to.push(',') }
                fix_json(src.as_str(), fix, &to)
            }
        }
        None => to.push_str("null,\"fixes\":["),
    }
    to.push_str("]}\n")
}

fn paint(color: Str, text: Str, inout to: String) {
    if text.is_empty() { return }
    let escape = 27u8.to_char()
    to.write_format(f"{escape}[{color}m{text}{escape}[0m")
}

// How many columns of a terminal a character takes, at column `at`.
fn width(c: char, at: usize) -> usize {
    let n = c.to_u32()
    if c == '\t' { return TAB - at % TAB }
    if n < 0x300 { return 1 }
    if n < 0x370 || (n >= 0x200B && n <= 0x200F) || (n >= 0xFE00 && n <= 0xFE0F) { return 0 }
    let is_wide = (n >= 0x1100 && n <= 0x115F) || (n >= 0x2E80 && n <= 0x303E) || (n >= 0x3041 && n <= 0xA4CF) || (n >= 0xAC00 && n <= 0xD7A3) || (n >= 0xF900 && n <= 0xFAFF) || (n >= 0xFE30 && n <= 0xFE6F) || (n >= 0xFF00 && n <= 0xFF60) || (n >= 0xFFE0 && n <= 0xFFE6) || (n >= 0x1F300 && n <= 0x1FAFF) || (n >= 0x20000 && n <= 0x3FFFD)
    if is_wide { 2 } else { 1 }
}

type Line {
    // As it is shown, without the end.
    text: String,
    // The column behind each character, and those behind the line.
    ends: List[usize],
}

impl Line {
    fn of(src: Str) -> Line {
        var made = Line(text: String.new(), ends: List.new())
        var at = 0usize
        for c in src.trim_end().chars() {
            let more = width(c, at)
            if c == '\t' { for _ in 0..more { made.text.push(' ') } } else { made.text.push(c) }
            at += more
            made.ends.push(at)
        }
        made
    }

    fn column(self, character: usize) -> usize {
        if character == 0 { return 0 }
        let count = self.ends.len()
        if character <= count { return self.ends[checked character - 1] }
        (if count == 0 { 0 } else { self.ends[checked count - 1] }) + character - count
    }

    // The part between two columns, where all are in front of a character.
    fn part(self, from: usize, to: usize) -> String {
        var made = String.new()
        var at = 0usize
        for c in self.text.chars() {
            if at >= from && at < to { made.push(c) }
            at += width(c, at)
        }
        made
    }
}

fn blanks(count: usize) -> String {
    " ".to_string().repeated(count)
}

fn dashes(count: usize) -> String {
    "─".to_string().repeated(count)
}

fn side(room: usize, inout to: String) {
    to.push(' ')
    paint(SIDE, f"{blanks(room)} │".to_string().as_str(), &to)
    to.push(' ')
}

fn numbered(number: usize, room: usize, inout to: String) {
    let digits = f"{number}".to_string()
    to.push(' ')
    paint(FRAME, f"{blanks(room - digits.byte_len())}{digits} │".to_string().as_str(), &to)
    to.push(' ')
}

fn human(of: Shown, src: Str, topic: Str, inout to: String) {
    // The characters of the error, at least one if there is any.
    let count = src.count_chars()
    var (start, end) = (0usize, 0usize)
    for (i, byte) in src.as_bytes().iter().enumerate() {
        if byte & 0xC0 == 0x80 { continue }
        if i < of.report.span.start.to_usize() { start += 1 }
        if i < of.report.span.end.to_usize() { end += 1 }
    }
    if start >= count && count > 0 { start = count - 1 }
    if end <= start { end = start + 1 }
    if end > count { end = count }
    // The lines with its first and its last character: their numbers, texts and first characters.
    let last = if end > start { end - 1 } else { start }
    var (number, from) = (0usize, 0usize)
    var (first_line, last_line) = ((0usize, 0usize), (0usize, 0usize))
    var (first_text, last_text) = (Line.of(""), Line.of(""))
    for line in src.split("\n") {
        number += 1
        let behind = from + line.count_chars() + 1
        if start >= from && start < behind {
            first_line = (number, from)
            first_text = Line.of(line)
        }
        if last >= from && last < behind {
            last_line = (number, from)
            last_text = Line.of(line)
        }
        from = behind
    }
    let room = f"{last_line.0}".to_string().byte_len()
    paint(RED, f"[{of.report.code}] Error:".to_string().as_str(), &to)
    to.write_format(f" {of.report.message}\n{blanks(room + 2)}")
    paint(FRAME, "╭─[", &to)
    to.write_format(f" {of.path}:{first_line.0}:{start - first_line.1 + 1} ")
    paint(FRAME, "]", &to)
    to.write_format(f"\n{blanks(room + 2)}")
    paint(FRAME, "│", &to)
    to.push('\n')
    let left = first_text.column(start - first_line.1)
    numbered(first_line.0, room, &to)
    if first_line.0 == last_line.0 {
        let right = first_text.column(end - first_line.1)
        let middle = first_text.column(start - first_line.1 + (end - start) / 2)
        paint(TEXT, first_text.part(0, left).as_str(), &to)
        paint(RED, first_text.part(left, right).as_str(), &to)
        paint(TEXT, first_text.part(right, 1000000).as_str(), &to)
        to.push('\n')
        side(room, &to)
        to.push_str(blanks(left).as_str())
        let behind = if right > middle { right - middle - 1 } else { 0 }
        paint(RED, f"{dashes(middle - left)}┬{dashes(behind)}".to_string().as_str(), &to)
        to.push_str("  \n")
        side(room, &to)
        to.push_str(blanks(middle).as_str())
        paint(RED, f"╰{dashes(behind + 2)}".to_string().as_str(), &to)
    } else {
        paint(RED, "╭─▶ ", &to)
        paint(TEXT, first_text.part(0, left).as_str(), &to)
        paint(RED, first_text.part(left, 1000000).as_str(), &to)
        to.push('\n')
        if last_line.0 > first_line.0 + 1 {
            to.push(' ')
            paint(SIDE, f"{blanks(room)} ┆".to_string().as_str(), &to)
            to.push(' ')
            paint(RED, "┆", &to)
            to.push_str("   \n")
        }
        let right = last_text.column(end - last_line.1)
        numbered(last_line.0, room, &to)
        paint(RED, "├─▶ ", &to)
        paint(RED, last_text.part(0, right).as_str(), &to)
        paint(TEXT, last_text.part(right, 1000000).as_str(), &to)
        to.push('\n')
        side(room, &to)
        paint(RED, "│", &to)
        to.write_format(f"{blanks(right + 6)}\n")
        side(room, &to)
        paint(RED, f"╰{dashes(right + 6)}".to_string().as_str(), &to)
    }
    to.write_format(f" {of.report.message}\n")
    // It stands behind the arrow of several lines.
    let far = if first_line.0 == last_line.0 { 0usize } else { 4 }
    match of.report.hint {
        Some(hint) => more("Help", hint.as_str(), room, far, &to),
        None => {}
    }
    if !topic.is_empty() { more("Note", f"read `ksc doc {topic}`".to_string().as_str(), room, far, &to) }
    paint(FRAME, f"{dashes(room + 2)}╯".to_string().as_str(), &to)
    to.push('\n')
}

fn more(name: Str, text: Str, room: usize, far: usize, inout to: String) {
    side(room, &to)
    to.write_format(f"{blanks(far)}\n")
    for (i, line) in text.split("\n").enumerate() {
        side(room, &to)
        to.push_str(blanks(far).as_str())
        if i == 0 {
            paint(NOTE, name, &to)
            to.push_str(": ")
        } else { to.push_str("      ") }
        to.write_format(f"{line}\n")
    }
}

// The text for all of them.
pub fn all(errors: List[Shown], is_json: bool) -> String {
    var made = String.new()
    var (named, placeless) = (List[String].new(), String.new())
    for (i, of) in errors.iter().enumerate() {
        if is_json {
            json(of, &made)
            continue
        }
        if i >= MOST { break }
        match of.src {
            Some(src) => {
                // A topic is named once.
                let is_named = named.contains(topic_of(of.report.code))
                let topic = if is_named { String.new() } else { topic_of(of.report.code) }
                if !topic.is_empty() { named.push(topic.clone()) }
                human(of, src.as_str(), topic.as_str(), &made)
            }
            None => placeless.write_format(f"error: [{of.report.code}] {of.report.message}\n"),
        }
    }
    if !is_json && errors.len() > MOST {
        let rest = errors.len() - MOST
        let ending = if rest == 1 { "" } else { "s" }
        made.write_format(f"and {rest} more error{ending}\n")
    }
    made.push_str(placeless.as_str())
    made
}

// The hints of `check`: two lines each, without colors. For programs they have the form of an error with the severity `hint`.
pub fn hints(of: List[Hint], program: Program, is_json: bool) -> String {
    var made = String.new()
    var (shown, lengths) = (0usize, 0usize)
    for hint in of {
        let (path, src) = (program.modules[checked hint.module].path.as_str(), program.modules[checked hint.module].file.src.as_str())
        if is_json {
            made.write_format(f"{{\"severity\":\"hint\",\"code\":\"{hint.rule}\",\"message\":")
            quote(hint.message.as_str(), &made)
            made.push_str(",\"hint\":")
            quote(hint.faster.as_str(), &made)
            made.write_format(f",\"topic\":\"{hint.topic}\",\"file\":")
            quote(path, &made)
            made.push_str(",\"span\":")
            span_json(src, hint.span, &made)
            made.push_str(",\"fixes\":[]}\n")
            continue
        }
        let is_length = hint.rule.as_str() == LENGTH
        if is_length { lengths += 1 } else { shown += 1 }
        if (is_length && lengths > MOST_LENGTHS) || shown > MOST { continue }
        let (line, column) = line_and_column(src, hint.span.start)
        let word = if hint.rule.as_str() == FILE_NAME { "better" } else { "faster" }
        made.write_format(f"hint: {path}:{line}:{column}: {hint.message}\n    {word}: {hint.faster}  (`ksc doc {hint.topic}`)\n")
    }
    if !is_json && shown > MOST { made.write_format(f"and {shown - MOST} more hints\n") }
    if !is_json && lengths > MOST_LENGTHS { made.write_format(f"and {lengths - MOST_LENGTHS} more lists with a known length\n") }
    made
}
