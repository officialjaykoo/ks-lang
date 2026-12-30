// Tests of `check/hints.ks`: each rule where it helps, and next to it where it would not.

use base.errors.Report
use base.names.Names
use check.heads.Sources
use check.hints
use check.program
use parse.files
use parse.loader
use parse.loader.Program
use parse.std_files

// A program in one file, with std.
fn read(io: Io, text: Str) -> (Names, Sources) {
    var all = Names.new()
    let std = std_files.parsed("windows", &all, fn(name: Str) -> String => io.read_file(f"crates/ks_sema/src/std/{name}".to_string().as_str()).unwrap())
    var modules = List[loader.Module].with_capacity(1)
    modules.push(loader.Module(name: "m".to_string(), package: 0, path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    (all, Sources(std: std, program: Program(modules: modules, packages: List.new(), errors: List.new())))
}

// The lines with a hint, as `rule:line`.
fn found(io: Io, text: Str) -> String {
    let (all, s) = read(io, text)
    let checked_program = program.check_program(s, all)
    for of in checked_program.reports.iter() { io.eprintln(f"{of.1.message}") }
    assert(checked_program.reports.is_empty())
    var made = String.new()
    for hint in hints.find(checked_program.heads, checked_program.bodies, s, all).into_iter() {
        var line = 1usize
        for byte in text[checked ..hint.span.start.to_usize()].as_bytes() { if byte == 10 { line += 1 } }
        made.write_format(f"{hint.rule}:{line} ")
    }
    made
}

@test
fn lists() {
    let text = "fn f(n: usize, ys: List[i64], inout xs: List[i64]) -> usize {
    var a = List[usize].new()
    for i in 0..n { a.push(i) }
    var b = List[i64].new()
    for y in ys { if y > 1 { b.push(y) } }
    for y in ys { let _ = xs.remove(checked 0)
        xs.insert(0, y) }
    for y in ys { if y > 1 { xs.insert(0, y)
        break } }
    let _ = xs.remove(checked 0)
    var i = 0usize
    while i < xs.len() { if xs[i] > 1 { let _ = xs.remove(i) } else { i += 1 } }
    var j = 0usize
    while j + 1 < xs.len() { if xs[j] == xs[j + 1] { let _ = xs.remove(j) } else { j += 1 } }
    xs.sort_by(fn(a, b) => a < b)
    xs.sort_by(fn(a, b) => a > b)
    a.len() + b.len()
}
"
    let io = BlockingIo.new()
    let made = found(io, text)
    io.eprintln(f"{made}")
    assert(made.as_str() == "front-of-list:6 front-of-list:7 remove-in-loop:12 sort-by-number:15 known-length:2 ")
}

@test
fn texts_and_maps() {
    let text = "fn f(io: Io, words: List[String], inout m: Map[String, i64]) -> Result[List[String], IoError] {
    var kept = List[String].new()
    for w in words {
        var line = String.new()
        line.push_str(f\"{w}!\".to_string().as_str())
        io.println(f\"{line}\".to_string().as_str())
        var own = String.new()
        own.push_str(w.as_str())
        if own.byte_len() > 3 { kept.push(move own) }
        let n = m.get(w.to_string()).unwrap_or(0)
        let _ = m.insert(w.clone(), m.get(w).unwrap_or(0) + n)
        match m.get(w) {
            Some(old) => { let _ = m.insert(w.clone(), old + 1) }
            None => { let _ = m.insert(w.clone(), 1) }
        }
    }
    while let_go(io)? {}
    Ok(kept)
}
fn let_go(io: Io) -> Result[bool, IoError] {
    loop {
        match io.read_line()? {
            Some(line) => if line.is_empty() { return Ok(false) },
            None => return Ok(false),
        }
    }
}
fn all(io: Io) -> Result[List[String], IoError] {
    var made = List[String].new()
    loop {
        match io.read_line()? {
            Some(line) => made.push(move line),
            None => return Ok(made),
        }
    }
}
"
    let io = BlockingIo.new()
    let made = found(io, text)
    io.eprintln(f"{made}")
    assert(made.as_str() == "new-in-loop:4 text-copy:5 text-copy:6 key-copy:10 map-twice:11 map-twice:13 read-line:22 ")
}

// What a hint suggests does the same as before: for a range that is empty or the wrong way around, and for lists with nothing to go through.
fn suggested(io: Io, text: Str) -> String {
    let (all, s) = read(io, text)
    let checked_program = program.check_program(s, all)
    assert(checked_program.reports.is_empty())
    var made = String.new()
    for hint in hints.find(checked_program.heads, checked_program.bodies, s, all).into_iter() { made.write_format(f"{hint.faster}|") }
    made
}

@test
fn lengths_never_wrap() {
    let text = "fn give(n: usize) -> usize { n }
fn f(a: usize, b: usize, k: i64, ys: List[i64]) -> usize {
    var one = List[usize].new()
    for i in a..b { one.push(i) }
    var two = List[usize].new()
    for i in 1..b { two.push(i) }
    var three = List[usize].new()
    for i in 0..b { three.push(i) }
    var four = List[i64].new()
    for i in 0..k { four.push(i) }
    var five = List[i64].new()
    for y in ys { five.push(y) }
    var six = List[usize].new()
    for i in 0..give(b) { six.push(i) }
    var seven = List[usize].new()
    if b > 1000 { return 0 }
    for i in 0..b { seven.push(i) }
    one.len() + two.len() + three.len() + four.len() + five.len() + six.len() + seven.len()
}
"
    let io = BlockingIo.new()
    let made = suggested(io, text)
    io.eprintln(f"{made}")
    let n = "`List.with_capacity(n)`, where `n` is how often the loop runs, or 0|"
    assert(made.as_str() == f"{n}{n}`List.with_capacity(b)`|{n}`List.with_capacity(ys.len())`|{n}{n}".to_string().as_str())
}

@test
fn others_do_the_same() {
    let text = "fn f(inout xs: List[i64], inout m: Map[String, i64], w: String) {
    var i = 1usize
    while i < xs.len() { if xs[i] > 1 { let _ = xs.remove(i) } else { i += 1 } }
    var k = 0usize
    while k < xs.len() { if xs[k] > 1 { let _ = xs.remove(k) }
        k += 1 }
    if m.insert(w.clone(), m.get(w).unwrap_or(0) + 1).is_some() { return }
    let _ = m.insert(w.clone(), m.get(w).unwrap_or(0) + m.len().wrapping_to_i64())
    var s = \"a\".to_string()
    s.push_str(f\"{s}{s}\".to_string().as_str())
    s.push_str(s.to_string().as_str())
}
"
    let io = BlockingIo.new()
    let made = found(io, text)
    io.eprintln(f"{made}")
    assert(made.is_empty())
}

fn push_hint(e: Report, inout text: String) {
    match e.hint {
        Some(hint) => text.push_str(hint.as_str())
        None => {}
    }
}

fn push_hints(errors: Slice[Report], inout text: String) {
    for e in errors { push_hint(e, &text) }
}

// What other languages allow: the hint of the error says what to write here.
@test
fn errors_name_the_fix() {
    let io = BlockingIo.new()
    let wrong = [
        ("fn f(b: bool) -> usize { b.to_usize() }\n", "write `if b { 1 } else { 0 }`"),
        ("fn f(n: i64) -> i64 { while true { if n > 1 { return n } } }\n", "write `loop` instead of `while true`"),
        ("fn f(m: Map[String, String]) -> usize { m.iter().filter(fn(p) => { p.0.push_str(\"x\")\n true }).count() }\n", "write to the container by its index or key"),
        ("fn f(move a: Array[String, 2]) -> usize {\n    let b = a\n    a.len()\n}\n", "clone"),
        ("comptime fn f() -> i64 { 1 }\n", "write a plain `fn`"),
        ("fn f(o: Option[i64]) -> i64 {\n    var a = 0\n    match o {\n        Some(x) => a += x\n        None => {}\n    }\n    a\n}\n", "the arm needs braces"),
    ]
    for (text, want) in wrong[..] {
        let (all, s) = read(io, text)
        var hints_of = String.new()
        push_hints(s.program.modules[checked 0].file.errors[..], &hints_of)
        if hints_of.is_empty() {
            let checked_program = program.check_program(s, all)
            for of in checked_program.reports.iter() { push_hint(of.1, &hints_of) }
        }
        io.eprintln(f"{hints_of}")
        assert(hints_of.contains(want))
    }
}
