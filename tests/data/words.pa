// A small format for the tests of `@derive(Encode, Decode)`: words with a blank between them. It uses all of what a format is asked, and an
// error says the number of its word.
//
//     ( id 5 tags [ "a" "b" ] )      a `type`, and a list
//     { 1 "one" 2 "two" }            a map
//     < Line [ 1 2 ] >               a variant with values, and `< Empty >` without

use std.data.Decode
use std.data.decode
use std.data.Encode
use std.data.Fault
use std.data.Sink
use std.data.Source

pub type Writer {
    pub text: String,
    // What the format cannot write.
    pub wrong: Option[String],
}

impl Writer {
    fn put(inout self, word: Str) {
        if !self.text.is_empty() { self.text.push(' ') }
        self.text.push_str(word)
    }
}

impl Sink for Writer {
    fn put_bool(inout self, value: bool) { self.put(if value { "yes" } else { "no" }) }
    fn put_i64(inout self, value: i64) { self.put(f"{value}".to_string().as_str()) }
    fn put_u64(inout self, value: u64) { self.put(f"{value}".to_string().as_str()) }
    fn put_i128(inout self, value: i128) { self.put(f"{value}".to_string().as_str()) }
    fn put_u128(inout self, value: u128) { self.put(f"{value}".to_string().as_str()) }
    fn put_f32(inout self, value: f32) { self.put(f"{value}".to_string().as_str()) }
    fn put_f64(inout self, value: f64) { self.put(f"{value}".to_string().as_str()) }
    fn put_str(inout self, value: Str) {
        if value.contains(" ") { self.wrong = Some(value.to_string()) }
        self.put(f"\"{value}\"".to_string().as_str())
    }
    fn put_none(inout self) { self.put("-") }
    fn begin_list(inout self, count: usize) { self.put("[") }
    fn begin_item(inout self, i: usize) {}
    fn end_list(inout self, count: usize) { self.put("]") }
    fn begin_map(inout self, count: usize) { self.put("{") }
    fn put_key[K: Encode](inout self, i: usize, key: K) { key.encode(&self) }
    fn end_map(inout self, count: usize) { self.put("}") }
    fn begin_fields(inout self, count: usize) { self.put("(") }
    fn begin_field(inout self, i: usize, name: Str) { self.put(name) }
    fn end_fields(inout self, count: usize) { self.put(")") }
    fn begin_variant(inout self, i: usize, name: Str, count: usize) {
        self.put("<")
        self.put(name)
        if count > 1 { self.put("[") }
    }
    fn end_variant(inout self, count: usize) {
        if count > 1 { self.put("]") }
        self.put(">")
    }
}

pub type Reader {
    words: List[String],
    at: usize,
    // How often a field was not the next one in the order of its type.
    pub searches: usize,
}

impl Reader {
    pub fn new(text: Str) -> Reader {
        var words = List[String].new()
        for word in text.split(" ") { words.push(word.to_string()) }
        Reader(words: words, at: 0, searches: 0)
    }

    pub fn is_at_end(self) -> bool { self.at >= self.words.len() }

    fn next_word(self) -> Str { if self.at < self.words.len() { self.words[self.at].as_str() } else { "" } }

    fn eat(inout self, word: Str) -> bool {
        let is_there = self.next_word() == word
        if is_there { self.at += 1 }
        is_there
    }

    fn need(inout self, word: Str) -> Result[(), String] {
        if self.eat(word) { return Ok(()) }
        self.at += 1
        Err(self.wrong(f"`{word}`".to_string().as_str()))
    }

    fn wrong(self, wanted: Str) -> String { f"word {self.at}: needs {wanted}".to_string() }

    // Passes over one value.
    fn skip(inout self) {
        var depth = 0usize
        loop {
            let word = self.next_word()
            if word == "(" || word == "[" || word == "{" || word == "<" { depth += 1 }
            if (word == ")" || word == "]" || word == "}" || word == ">") && depth > 0 { depth -= 1 }
            self.at += 1
            if depth == 0 || self.is_at_end() { return }
        }
    }
}

fn find(names: Slice[Str], word: Str) -> usize {
    for (k, name) in names.iter().enumerate() { if name == word { return k } }
    names.len()
}

fn number[T](inout from: Reader, parse: fn(Str) -> Option[T]) -> Result[T, String] {
    let made = parse(from.next_word())
    from.at += 1
    match made {
        Some(value) => Ok(value),
        None => Err(from.wrong("a number")),
    }
}

impl Source for Reader {
    type Error = String
    fn fail(inout self, why: Fault) -> String {
        let text = match why {
            Fault.Missing(name) => f"`{name}` is missing".to_string(),
            Fault.Twice(name) => f"`{name}` is there twice".to_string(),
            Fault.Range => "the number does not fit".to_string(),
            Fault.Count(n) => f"needs {n} values".to_string(),
            Fault.Other(text) => f"needs {text}".to_string(),
        }
        f"word {self.at}: {text}".to_string()
    }
    fn take_bool(inout self) -> Result[bool, String] {
        if self.eat("yes") { return Ok(true) }
        self.need("no")?
        Ok(false)
    }
    fn take_i64(inout self) -> Result[i64, String] { number(&self, fn(w: Str) -> Option[i64] => w.try_parse_i64()) }
    fn take_u64(inout self) -> Result[u64, String] { number(&self, fn(w: Str) -> Option[u64] => w.try_parse_i64()?.try_to_u64()) }
    fn take_i128(inout self) -> Result[i128, String] { Ok(self.take_i64()?.to_i128()) }
    fn take_u128(inout self) -> Result[u128, String] { Ok(self.take_u64()?.to_u128()) }
    fn take_f32(inout self) -> Result[f32, String] { Ok(self.take_f64()?.to_f32()) }
    fn take_f64(inout self) -> Result[f64, String] { number(&self, fn(w: Str) -> Option[f64] => w.try_parse_f64()) }
    fn take_string(inout self) -> Result[String, String] {
        let made = match self.next_word().strip_prefix("\"") {
            Some(rest) => rest.strip_suffix("\"").map(fn(text: Str) -> String => text.to_string()),
            None => None,
        }
        self.at += 1
        match made {
            Some(text) => Ok(text),
            None => Err(self.wrong("a text")),
        }
    }
    fn take_none(inout self) -> Result[bool, String] { Ok(self.eat("-")) }
    fn begin_list(inout self) -> Result[usize, String] {
        self.need("[")?
        Ok(0)
    }
    fn next_item(inout self, i: usize, count: usize) -> Result[bool, String] {
        if self.is_at_end() { return Err(self.wrong("`]`")) }
        Ok(!self.eat("]"))
    }
    fn begin_map(inout self) -> Result[usize, String] {
        self.need("{")?
        Ok(0)
    }
    fn take_key[K: Decode](inout self, i: usize, count: usize) -> Result[Option[K], String] {
        if self.eat("}") { return Ok(None) }
        Ok(Some(decode[K, Reader](&self)?))
    }
    fn begin_fields(inout self) -> Result[(), String] { self.need("(") }
    fn next_is(inout self, i: usize, name: Str) -> Result[bool, String] { Ok(self.eat(name)) }
    fn next_field(inout self, i: usize, names: Slice[Str], at: usize) -> Result[usize, String] {
        loop {
            if self.is_at_end() { return Err(self.wrong("`)`")) }
            if self.eat(")") { return Ok(names.len()) }
            self.searches += 1
            let k = find(names, self.next_word())
            self.at += 1
            if k < names.len() { return Ok(k) }
            self.skip()
        }
    }
    fn begin_variant(inout self, names: Slice[Str]) -> Result[usize, String] {
        self.need("<")?
        let k = find(names, self.next_word())
        self.at += 1
        if k < names.len() { Ok(k) } else { Err(self.wrong("another variant")) }
    }
    fn begin_values(inout self, count: usize) -> Result[(), String] { if count > 1 { self.need("[") } else { Ok(()) } }
    fn end_values(inout self, count: usize) -> Result[(), String] { self.need(">") }
}

pub fn written[T: Encode](value: T) -> String {
    var to = Writer(text: String.new(), wrong: None)
    value.encode(&to)
    to.text
}

pub fn read[T: Decode](text: Str) -> Result[T, String] {
    var from = Reader.new(text)
    let made = decode[T, Reader](&from)?
    if from.is_at_end() { Ok(made) } else { Err(from.wrong("the end")) }
}
