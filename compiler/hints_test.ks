// Tests of `check/hints.ks`: each rule where it helps, and next to it where it would not.

use base.names.Names
use check.heads.Sources
use check.hints
use check.program
use parse.files
use parse.loader
use parse.loader.Program
use parse.std_files

// The lines with a hint, as `rule:line`, of a program in a file.
fn found(io: Io, text: Str) -> String {
    var all = Names.new()
    let std = std_files.parsed(true, &all, fn(name: Str) -> String => io.read_file(f"crates/ks_sema/src/std/{name}".to_string().as_str()).unwrap())
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "m".to_string(), path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let s = Sources(std: std, program: Program(modules: modules, errors: List.new()))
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
    while i + 1 < xs.len() { if xs[i] == xs[i + 1] { let _ = xs.remove(i) } else { i += 1 } }
    xs.sort_by(fn(a, b) => a < b)
    xs.sort_by(fn(a, b) => a > b)
    a.len() + b.len()
}
"
    let io = BlockingIo.new()
    let made = found(io, text)
    io.eprintln(f"{made}")
    assert(made.as_str() == "known-length:2 front-of-list:6 front-of-list:7 remove-in-loop:12 sort-by-number:14 ")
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
        let _ = m.insert(w.copy(), m.get(w).unwrap_or(0) + n)
        match m.get(w) {
            Some(old) => { let _ = m.insert(w.copy(), old + 1) }
            None => { let _ = m.insert(w.copy(), 1) }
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
