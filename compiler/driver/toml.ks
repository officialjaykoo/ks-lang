// Reads the part of TOML that `ks.toml` needs: tables with one name, keys of letters, digits, `_` and `-`, strings in one line, lists of strings,
// and comments. All else is an error, also what TOML allows.
//
//     let tables = toml.read(text)?

@derive(Clone)
pub type Entry {
    pub key: String,
    // One string, or those of a list.
    pub values: List[String],
    pub is_list: bool,
    pub line: usize,
}

pub type Table {
    // Empty for what stands in front of the first one.
    pub name: String,
    pub line: usize,
    pub entries: List[Entry],
}

pub type Wrong {
    pub line: usize,
    pub text: String,
}

type Reader {
    at: usize,
    line: usize,
}

fn is_key(byte: u8) -> bool {
    (byte >= 48 && byte <= 57) || (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122) || byte == 95 || byte == 45
}

impl Reader {
    fn wrong[T](self, text: Str) -> Result[T, Wrong] { Err(Wrong(line: self.line, text: text.to_string())) }

    // The next byte, or 0 at the end.
    fn byte(self, text: Str) -> u8 {
        if self.at < text.byte_len() { text.as_bytes()[checked self.at] } else { 0 }
    }

    fn skip_spaces(inout self, text: Str) {
        while self.byte(text) == 32 || self.byte(text) == 9 { self.at += 1 }
        if self.byte(text) == 35 { while self.at < text.byte_len() && self.byte(text) != 10 { self.at += 1 } }
    }

    // Also over the ends of lines.
    fn skip_lines(inout self, text: Str) {
        loop {
            self.skip_spaces(text)
            if self.byte(text) == 13 { self.at += 1 }
            if self.byte(text) != 10 { return }
            self.at += 1
            self.line += 1
        }
    }

    // Nothing more is in the line.
    fn end_line(inout self, text: Str) -> Result[(), Wrong] {
        self.skip_spaces(text)
        let is_end = self.at >= text.byte_len() || self.byte(text) == 10 || text[checked self.at..].starts_with("\r\n")
        if is_end { Ok(()) } else { self.wrong("expected the end of the line") }
    }

    fn key(inout self, text: Str) -> Result[String, Wrong] {
        let start = self.at
        while is_key(self.byte(text)) { self.at += 1 }
        if self.at == start { return self.wrong("expected a name of letters, digits, `_` and `-`") }
        Ok(text[checked start..self.at].to_string())
    }

    fn string(inout self, text: Str) -> Result[String, Wrong] {
        let quote = self.byte(text)
        if quote != 34 && quote != 39 { return self.wrong("expected a string in quotes") }
        var made = String.new()
        self.at += 1
        var start = self.at
        loop {
            let byte = self.byte(text)
            if byte < 32 && byte != 9 { return self.wrong("this string has no end in its line") }
            if byte == quote { break }
            // In `'` it is a character like others.
            if byte == 92 && quote == 34 {
                made.push_str(text[checked start..self.at])
                self.at += 1
                match self.byte(text) {
                    34 => made.push('"'),
                    92 => made.push('\\'),
                    110 => made.push('\n'),
                    116 => made.push('\t'),
                    _ => return self.wrong("only `\\\"`, `\\\\`, `\\n` and `\\t` can follow a `\\`"),
                }
                start = self.at + 1
            }
            self.at += 1
        }
        made.push_str(text[checked start..self.at])
        self.at += 1
        Ok(made)
    }

    fn list(inout self, text: Str) -> Result[List[String], Wrong] {
        var made = List[String].new()
        self.at += 1
        loop {
            self.skip_lines(text)
            if self.byte(text) == 93 { break }
            made.push(self.string(text)?)
            self.skip_lines(text)
            if self.byte(text) == 44 { self.at += 1 } else if self.byte(text) != 93 { return self.wrong("expected `,` or `]`") }
        }
        self.at += 1
        Ok(made)
    }
}

pub fn read(text: Str) -> Result[List[Table], Wrong] {
    var tables = List[Table].new()
    var now = Table(name: String.new(), line: 1, entries: List.new())
    var r = Reader(at: 0, line: 1)
    loop {
        r.skip_lines(text)
        if r.at >= text.byte_len() { break }
        if r.byte(text) == 91 {
            r.at += 1
            r.skip_spaces(text)
            let name = r.key(text)?
            r.skip_spaces(text)
            if r.byte(text) != 93 { return r.wrong("expected `]` behind the name of the table") }
            r.at += 1
            r.end_line(text)?
            if now.name == name || tables.iter().any(fn(other) => other.name == name) { return r.wrong(f"the table `[{name}]` is there twice".to_string().as_str()) }
            var next = Table(name: name, line: r.line, entries: List.new())
            swap(&now, &next)
            tables.push(move next)
            continue
        }
        let line = r.line
        let key = r.key(text)?
        if now.entries.iter().any(fn(other) => other.key == key) { return r.wrong(f"`{key}` is there twice".to_string().as_str()) }
        r.skip_spaces(text)
        if r.byte(text) != 61 { return r.wrong(f"expected `=` behind `{key}`".to_string().as_str()) }
        r.at += 1
        r.skip_spaces(text)
        let is_list = r.byte(text) == 91
        var values = List[String].new()
        if is_list { values = r.list(text)? } else { values.push(r.string(text)?) }
        r.end_line(text)?
        now.entries.push(Entry(key: key, values: values, is_list: is_list, line: line))
    }
    tables.push(move now)
    Ok(tables)
}
