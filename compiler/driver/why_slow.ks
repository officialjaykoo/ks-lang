// `--why-slow`: what keeps a program from being faster, with the place in the source. Half of it is what the passes of LLVM say, without what is of no
// use to somebody who writes KS. The other half is what is left in the loops after them: checks, allocations, calls and large copies.

use code.remarks
use code.remarks.BlockSeen
use code.remarks.FunctionSeen
use code.remarks.Loc
use code.remarks.Module
use code.remarks.Remarks
use code.whole.Whole
use driver.show
use parse.tree.NONE

// A copy of more bytes is a large one.
comptime let LARGE: u64 = 64

@derive(Copy)
pub type Mode {
    pub is_on: bool,
    // Also what is in std.
    pub has_std: bool,
    // Also what went well.
    pub is_verbose: bool,
}

pub type Finding {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub function: String,
    pub kind: String,
    pub pass: String,
    pub reason: String,
    // Or nothing.
    pub hint: String,
}

@derive(Copy, Eq)
enum Sort { Missed, Explains, Informs, Passed }

// Each is a part of what LLVM says, in lower case.
comptime let SUMMARY: Array[Str, 2] = ["instructions in function", "computed dependence info, invoking the transform"]
comptime let MISSED: Array[Str, 18] = [
    "not inlined", "will not be inlined", "not vectorized", "cannot vectorize", "cannot slp vectorize", "not beneficial", "not unrolled", "not interchanged", "not eliminated", "cannot eliminate", "failed to ",
    "cannot hoist", "cannot sink", "cannot promote", "could not ", "unable to ", "missed", "loop not vectorized",
]
comptime let PASSED: Array[Str, 18] = [
    "inlined into", "slp vectorized", "vectorized with cost", "vectorized loop", "interleaved loop", "completely unrolled", "unrolled loop", " hoisted ", " sunk ", "eliminated", "deleted loop", "loop deleted",
    "promoted ", "replaced ", "marked as tail", "converted to tail", "recognized as ", "load eliminated",
]
comptime let PASSED_STARTS: Array[Str, 3] = ["hoisting ", "sinking ", "moving "]
comptime let EXPLAINS: Array[Str, 11] = [
    "unsafe dependent memory", "floating-point recurrence", "safe to reorder", "loop control flow", "identified as reduction", "clobbered by", "too costly", "never be inlined", "cannot ", "dependence", "alias",
]

fn has_any(text: Str, parts: Slice[Str]) -> bool {
    parts.iter().any(fn(part) => text.contains(part))
}

fn sort_of(lower: Str) -> Sort {
    if has_any(lower, SUMMARY[..]) { return Sort.Passed }
    if has_any(lower, MISSED[..]) { return Sort.Missed }
    if has_any(lower, PASSED[..]) || PASSED_STARTS[..].iter().any(fn(part) => lower.starts_with(part)) { return Sort.Passed }
    if has_any(lower, EXPLAINS[..]) { Sort.Explains } else { Sort.Informs }
}

// The pass that says it: LLVM gives only the text.
fn pass_of(lower: Str) -> Str {
    if has_any(lower, ["inline", "too costly"][..]) { return "inline" }
    if lower.contains("unroll") { return "loop-unroll" }
    if lower.contains("interchang") { return "loop-interchange" }
    if has_any(lower, ["deleted loop", "loop deleted"][..]) { return "loop-delete" }
    if has_any(lower, ["loop idiom", "recognized as memset", "recognized as memcpy"][..]) { return "loop-idiom" }
    if has_any(lower, ["slp", "list vectorization", "not beneficial with cost", "vectorized with cost"][..]) { return "slp-vectorizer" }
    if has_any(lower, ["vectoriz", "interleav", "loop not ", "unsafe dependent memory", "cannot identify array bounds", "floating-point recurrence", "safe to reorder memory", "loop control flow", "identified as reduction", "runtime pointer check", "loop contains a switch"][..]) { return "loop-vectorize" }
    if lower.contains("distribut") { return "loop-distribute" }
    if has_any(lower, ["hoist", "sink", "invariant", "promot", "failed to move load", "failed to move store"][..]) || lower.starts_with("moving ") { return "licm" }
    if has_any(lower, ["loop-load-elim", "load in loop"][..]) { return "loop-load-elim" }
    if has_any(lower, ["load of type", "load eliminated", "load not eliminated", "clobber", "gvn"][..]) { return "gvn" }
    if has_any(lower, ["sroa", "scalar replacement"][..]) { return "sroa" }
    if lower.contains("tail call") { return "tailcallelim" }
    if lower.contains("instructions in function") { "asm-printer" } else { "opt" }
}

pub fn base_name(path: Str) -> Str {
    var at = 0usize
    for (i, byte) in path.as_bytes().iter().enumerate() { if byte == 47 || byte == 92 { at = i + 1 } }
    path[checked at..]
}

fn lowered(text: Str) -> String {
    var made = String.with_capacity(text.byte_len())
    for c in text.chars() {
        // One byte in UTF-8, and its number in the alphabet.
        if c >= 'A' && c <= 'Z' {
            let at = (c.to_u32() - 65).to_usize()
            made.push_str("abcdefghijklmnopqrstuvwxyz"[checked at..at + 1])
        } else { made.push(c) }
    }
    made
}

fn is_digit(byte: u8) -> bool {
    byte >= 48 && byte <= 57
}

fn is_word(byte: u8) -> bool {
    is_digit(byte) || byte == 95 || (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122)
}

// The name of a function without the number that stands behind the second one with a name. The start of the program calls `main` in this way.
fn plain_name(name: Str) -> Str {
    var end = name.byte_len()
    while end > 0 && is_digit(name.as_bytes()[checked end - 1]) { end -= 1 }
    let plain = if end > 1 && end < name.byte_len() && name.as_bytes()[checked end - 1] == 46 { name[checked ..end - 1] } else { name }
    if plain == "__ks_main" { "main" } else { plain }
}

// What LLVM says, with the plain names of functions. Most stand between `'`.
fn with_plain_names(text: Str) -> String {
    var made = String.new()
    for (i, word) in text.trim().split(" ").enumerate() {
        if i > 0 { made.push(' ') }
        for (k, part) in word.split("'").enumerate() {
            if k > 0 { made.push('\'') }
            made.push_str(if !part.is_empty() && !is_digit(part.as_bytes()[checked 0]) && is_word(part.as_bytes()[checked 0]) { plain_name(part) } else { part })
        }
    }
    made
}

// The two functions of `'one' .. into 'other'`.
fn called_and_caller(reason: Str) -> Option[(String, String)] {
    if !reason.starts_with("'") { return None }
    var parts = List[String].new()
    for part in reason.split("'") { parts.push(part.to_string()) }
    for i in 3..parts.len() { if i % 2 == 1 && parts[checked i - 1].ends_with("into ") { return Some((parts[checked 1].clone(), parts[i].clone())) } }
    None
}

// All numbers as `#`, so that two that say the same but for their costs are one.
fn without_numbers(text: Str) -> String {
    var made = String.new()
    var is_in = false
    for c in text.chars() {
        let is_number = c >= '0' && c <= '9'
        if is_number && !is_in { made.push('#') }
        if !is_number && !(is_in && c == '.') { made.push(c) }
        is_in = is_number || (is_in && c == '.')
    }
    made.replaced("-#", "#")
}

fn number_of(text: Str) -> u32 {
    text.trim().try_parse_usize().unwrap_or(0).wrapping_to_u32()
}

// `<file>:<line>:<column>: <text>`.
fn parts_of(said: Str) -> Option[(String, u32, u32, String)] {
    let end = said.find(": ")?
    let place = said[checked ..end]
    var (last, before) = (0usize, 0usize)
    for (i, byte) in place.as_bytes().iter().enumerate() {
        if byte == 58 {
            before = last
            last = i
        }
    }
    if before == 0 { return None }
    Some((place[checked ..before].to_string(), number_of(place[checked before + 1..last]), number_of(place[checked last + 1..]), with_plain_names(said[checked end + 2..])))
}

// A function of the program and its lines.
type Lines {
    file: usize,
    first: u32,
    last: u32,
    name: String,
}

// Where there is one answer, or none.
type Answers {
    all: Map[String, Loc],
}

impl Answers {
    fn add(inout self, move key: String, at: Loc) {
        self.all.update(move key, at.clone(), fn(known) => if known != at { remarks.NOWHERE } else { known })
    }

    fn get(self, key: String) -> Option[Loc] {
        let found = self.all.get(key)?
        if found == remarks.NOWHERE { None } else { Some(found) }
    }
}

type Finder {
    mode: Mode,
    lines: List[Lines],
    // The functions that the program wants to stay calls, and those of std. Those with `@cold`. And all of the program.
    apart: Set[String],
    cold: Set[String],
    own: Set[String],
    known: Set[String],
    // The lines that start with an `assert`.
    asserts: Set[String],
    found: List[Finding],
}

fn at_text(at: Loc) -> String {
    f"{at.file}:{at.line}:{at.column}".to_string()
}

impl Finder {
    fn of(w: Whole, mode: Mode) -> Finder {
        var made = Finder(mode: mode, lines: List.new(), apart: Set.new(), cold: Set.new(), own: Set.new(), known: Set.new(), asserts: Set.new(), found: List.new())
        for (file, module) in w.s.program.modules.iter().enumerate() {
            for (i, line) in module.file.src.lines().enumerate() { if line.trim_start().starts_with("assert(") { let _ = made.asserts.insert(f"{file}:{i + 1}".to_string()) } }
        }
        for unit in 0..w.unit_count().wrapping_to_u32() {
            let head = w.head(unit)
            let name = w.shown_name(unit)
            let is_std = head.row == NONE || w.is_in_std(head.row)
            if is_std || head.is_cold || head.is_never_inline { let _ = made.apart.insert(name.clone()) }
            if head.is_cold { let _ = made.cold.insert(name.clone()) }
            if is_std { continue }
            let _ = made.own.insert(name.clone())
            if w.unit(unit).inner != NONE { continue }
            let (file, first, last) = w.stops.range(w, unit)
            made.lines.push(Lines(file: file, first: first.wrapping_to_u32(), last: last.wrapping_to_u32(), name: name))
        }
        made
    }

    // The function around a line.
    fn function_at(self, m: Module, file: Str, line: u32) -> String {
        var (best, least) = (NONE.to_usize(), NONE)
        for (i, of) in self.lines.iter().enumerate() {
            if m.files[checked of.file].as_str() == file && of.first <= line && line <= of.last && of.last - of.first < least {
                best = i
                least = of.last - of.first
            }
        }
        if best < self.lines.len() { return self.lines[best].name.clone() }
        if file == "<prelude>" { "<std>".to_string() } else { "<unknown>".to_string() }
    }

    fn is_apart(self, name: Str) -> bool {
        self.apart.contains(name) || name.starts_with("__ks_") || has_any(name, ["__grow", "__rehash", "__bump_alloc_slow"][..])
    }

    // Looks for the call in the lines of the caller.
    fn call_in(self, w: Whole, caller: usize, callee: Str) -> Option[(u32, u32)] {
        let (file, first, last) = (self.lines[checked caller].file, self.lines[checked caller].first, self.lines[checked caller].last)
        var names = List[String].new()
        names.push(callee.to_string())
        var parts = List[String].new()
        for part in callee.split("__") { if !part.is_empty() { parts.push(part.to_string()) } }
        for part in parts { names.push(part.clone()) }
        for (i, line) in w.s.program.modules[checked file].file.src.lines().enumerate() {
            let number = i.wrapping_to_u32() + 1
            if number < first || number > last || line.trim_start().starts_with("fn ") || line.trim_start().starts_with("pub fn ") { continue }
            for name in names {
                let wanted = f"{name}(".to_string()
                var from = 0usize
                loop {
                    match line[checked from..].find(wanted.as_str()) {
                        Some(found) => {
                            let at = from + found
                            if at == 0 || !is_word(line.as_bytes()[checked at - 1]) { return Some((number, at.wrapping_to_u32() + 1)) }
                            from = at + 1
                        }
                        None => break,
                    }
                }
            }
        }
        None
    }

    fn add(inout self, m: Module, at: Loc, kind: Str, pass: Str, move reason: String, hint: Str) {
        if !self.known.insert(f"{at_text(at)} {kind} {reason}".to_string()) { return }
        let file = m.files[checked at.file.to_usize()].clone()
        let function = self.function_at(m, file.as_str(), at.line)
        self.found.push(Finding(file: file, line: at.line, column: at.column, function: function, kind: kind.to_string(), pass: pass.to_string(), reason: reason, hint: hint.to_string()))
    }

    // What the passes said.
    fn add_said(inout self, w: Whole, m: Module, said: Str) {
        var (by_place, by_function, by_call) = (Answers(all: Map.new()), Answers(all: Map.new()), Answers(all: Map.new()))
        for of in m.functions {
            let name = plain_name(of.name.as_str())
            for (inner, at) in of.inlined.iter() {
                by_place.add(at_text(inner), at)
                by_function.add(f"{name} {at_text(inner)}".to_string(), at)
            }
            for seen in of.seen { if seen.inner != remarks.NOWHERE && !m.is_own(seen.inner) && m.is_own(seen.at) && !seen.callee.is_empty() { by_call.add(f"{name} {plain_name(seen.callee.as_str())}".to_string(), seen.at) } }
        }
        var found = List[(Finding, Sort)].new()
        // The lines at which something was missed, and the places with a reason why a loop has no lanes.
        var (missed, explained) = (Set[String].new(), Set[String].new())
        for text in said.lines() {
            let (path, said_line, said_column, reason) = match parts_of(text) {
                Some(parts) => parts,
                None => continue,
            }
            let small = lowered(reason.as_str())
            let lower = small.as_str()
            let (pass, sort) = (pass_of(lower), sort_of(lower))
            let names = called_and_caller(reason.as_str())
            if !self.mode.is_verbose {
                if sort == Sort.Passed || (pass == "slp-vectorizer" && lower.contains("not beneficial with cost 0 >= 0")) { continue }
                // It is not to be inlined.
                if pass == "inline" && has_any(lower, ["should never be inlined", "noinline", "cost=never"][..]) {
                    let is_meant = match names {
                        Some(both) => self.is_apart(both.0.as_str()),
                        None => false,
                    }
                    if is_meant { continue }
                }
            }
            var file = base_name(path.as_str()).to_string()
            var (line, column) = (said_line, said_column)
            var function = String.new()
            if m.file(file.as_str()) >= m.own {
                let inner = at_text(Loc(file: m.file(file.as_str()), line: line, column: column))
                var at: Option[Loc] = None
                if pass == "inline" {
                    match names {
                        Some((callee, caller)) => {
                            at = by_call.get(f"{caller} {callee}".to_string())
                            if at.is_none() { at = by_function.get(f"{caller} {inner}".to_string()) }
                            if at.is_some() { function = caller.clone() } else {
                                for i in 0..self.lines.len() {
                                    if self.lines[i].name != caller { continue }
                                    match self.call_in(w, i, callee.as_str()) {
                                        Some((call_line, call_column)) => {
                                            at = Some(Loc(file: self.lines[i].file.wrapping_to_u32(), line: call_line, column: call_column))
                                            function = caller.clone()
                                        }
                                        None => {}
                                    }
                                    break
                                }
                            }
                        }
                        None => {}
                    }
                    if at.is_none() && line == 1 && column == 1 && !self.mode.is_verbose { continue }
                } else { at = by_place.get(inner) }
                match at {
                    Some(place) => {
                        file = m.files[checked place.file.to_usize()].clone()
                        line = place.line
                        column = place.column
                    }
                    None => {}
                }
            }
            if file.as_str() == "<unknown>" || line == 0 || (!self.mode.has_std && m.file(file.as_str()) >= m.own) { continue }
            if sort == Sort.Missed { let _ = missed.insert(f"{file}:{line}".to_string()) }
            if pass == "loop-vectorize" && lower.starts_with("loop not vectorized:") { let _ = explained.insert(f"{file}:{line}:{column}".to_string()) }
            if function.is_empty() { function = self.function_at(m, file.as_str(), line) }
            let is_sum = has_any(lowered(reason.as_str()).as_str(), ["floating-point recurrence", "safe to reorder floating-point"][..])
            found.push((Finding(file: file, line: line, column: column, function: function, kind: "llvm-missed".to_string(), pass: pass.to_string(), reason: reason, hint: if is_sum { "add in several parts, or use `@fast_math`: `ksc doc fast-sums`".to_string() } else { String.new() }), sort))
        }
        for (of, sort) in found.into_iter() {
            if !self.mode.is_verbose && sort == Sort.Informs && !missed.contains(f"{of.file}:{of.line}".to_string()) { continue }
            let place = f"{of.file}:{of.line}:{of.column}".to_string()
            if of.pass.as_str() == "loop-vectorize" && lowered(of.reason.as_str()).as_str() == "loop not vectorized" && explained.contains(place) { continue }
            if self.known.insert(f"{place} {of.pass} {without_numbers(of.reason.as_str())}".to_string()) { self.found.push(move of) }
        }
    }

    // What is left in the loops of a function. `copies` has the lines with a large copy before the passes.
    fn add_left(inout self, m: Module, of: FunctionSeen, copies: Map[String, u64], defined: Map[String, bool]) {
        let loops = loops_of(m, of.blocks, self.mode.has_std)
        var (in_loop, is_inner) = (List[bool].filled(of.blocks.len(), false), List[bool].filled(of.blocks.len(), false))
        for (i, inside) in loops.iter().enumerate() {
            var has_other = false
            for (k, other) in loops.iter().enumerate() { if i != k && inside.1.contains(other.0) { has_other = true } }
            for block in inside.1.iter() {
                in_loop[checked block] = true
                if !has_other { is_inner[checked block] = true }
            }
        }
        // The lines whose copy is still one.
        var whole = Set[String].new()
        for (number, block) in of.blocks.iter().enumerate() {
            if !in_loop[checked number] { continue }
            if block.is_check && self.is_shown(m, block.check_at) && !self.is_assert(m, block.check_at) {
                let which = if is_inner[checked number] { "innermost" } else { "outer" }
                self.add(m, block.check_at, "bounds-check", "ks-bounds", f"bounds check survived inside {which} loop".to_string(), "index is not provably < len; iterate the slice or bound the loop by len: `ksc doc proofs`")
            }
            for i in block.first..block.end {
                let (callee, at, bytes) = (of.seen[checked i].callee.as_str(), of.seen[checked i].at, of.seen[checked i].bytes)
                if callee.is_empty() || !self.is_shown(m, at) { continue }
                let gets_memory = GETS_MEMORY[..].iter().any(fn(name) => name == callee)
                if gets_memory { self.add(m, at, "alloc-in-loop", "ks-alloc", f"heap allocation (`{callee}`) inside loop".to_string(), "hoist the allocation out of the loop or reuse a buffer: `ksc doc allocations`") }
                if bytes > LARGE {
                    let _ = whole.insert(f"{at.file}:{at.line}".to_string())
                    self.add(m, at, "copy-in-loop", "ks-copy", f"aggregate copy ({bytes} bytes via memcpy) inside loop".to_string(), COPY_HINT)
                }
                if !is_inner[checked number] || gets_memory || callee.starts_with("llvm.") || callee.starts_with("__ks_") { continue }
                let is_cold = match defined.get(callee) {
                    Some(cold) => cold,
                    None => continue,
                }
                let name = plain_name(callee).to_string()
                if is_cold || self.cold.contains(name) || (!self.own.contains(name) && has_any(callee, ["__grow", "__rehash", "_slow"][..])) { continue }
                self.add(m, at, "call-in-loop", "ks-call", f"non-inlined call to `{name}` inside innermost loop".to_string(), "simplify or split the callee so LLVM can inline it, or hoist work out of the loop")
            }
        }
        // LLVM made several stores of a large copy.
        for inside in loops {
            var sums = Map[String, (u64, Loc)].new()
            for number in inside.1.iter() {
                for i in of.blocks[checked number].first..of.blocks[checked number].end {
                    let (at, bytes) = (of.seen[checked i].at, of.seen[checked i].bytes)
                    let line = f"{at.file}:{at.line}".to_string()
                    if bytes == 0 || !self.is_shown(m, at) || !copies.contains_key(line) || whole.contains(line) { continue }
                    let (sum, first) = sums.get(line).unwrap_or((0u64, at))
                    let _ = sums.insert(move line, (sum.wrapping_add(bytes), if at.column < first.column { at } else { first }))
                }
            }
            for (line, of_line) in sums.iter() {
                let most = copies.get(line).unwrap_or(0)
                if of_line.0 <= LARGE { continue }
                let bytes = if of_line.0 < most { of_line.0 } else { most }
                self.add(m, of_line.1, "copy-in-loop", "ks-copy", f"aggregate copy ({bytes} bytes) inside loop".to_string(), COPY_HINT)
            }
        }
    }

    fn is_shown(self, m: Module, at: Loc) -> bool {
        m.is_own(at) || (self.mode.has_std && at != remarks.NOWHERE)
    }

    fn is_assert(self, m: Module, at: Loc) -> bool {
        m.is_own(at) && self.asserts.contains(f"{at.file}:{at.line}".to_string())
    }
}

comptime let COPY_HINT: Str = "pass by `inout` or slice to avoid copying a large aggregate each iteration"
comptime let GETS_MEMORY: Array[Str, 11] = ["__alloc", "__alloc_aligned", "__alloc_zeroed", "__alloc_zeroed_aligned", "__realloc", "__realloc_aligned", "malloc", "calloc", "realloc", "aligned_alloc", "_aligned_malloc"]

// The loops of a function: the first block, and all blocks. Without `has_std` only those that somebody wrote in the program: the end of the first
// block or of one that goes back is there. LLVM turns loops around, so the first block can be of a call in it.
fn loops_of(m: Module, blocks: List[BlockSeen], has_std: bool) -> List[(usize, Set[usize])] {
    let count = blocks.len()
    // The blocks so that each comes behind one that goes to it, the closest one that is on all ways to it, and those that go to it.
    var order = List[usize].new()
    var (place, over) = (List[usize].filled(count, count), List[usize].filled(count, count))
    var from = List[List[usize]].with_capacity(count)
    for _ in 0..count { from.push(List.new()) }
    var open = List[(usize, usize)].new()
    var is_seen = List[bool].filled(count, false)
    is_seen[checked 0] = true
    open.push((0, 0))
    while !open.is_empty() {
        let last = open.len() - 1
        let (block, next) = open[checked last]
        if next < blocks[checked block].next.len() {
            open[checked last] = (block, next + 1)
            let to = blocks[checked block].next[checked next]
            from[checked to].push(block)
            if !is_seen[checked to] {
                is_seen[checked to] = true
                open.push((to, 0))
            }
        } else {
            order.push(block)
            let _ = open.pop()
        }
    }
    order.reverse()
    for (i, block) in order.iter().enumerate() { place[checked block] = i }
    over[checked 0] = 0
    var is_new = true
    while is_new {
        is_new = false
        for block in order.iter() {
            if block == 0 { continue }
            var made = count
            for before in from[checked block].iter() {
                if over[checked before] == count { continue }
                if made == count {
                    made = before
                    continue
                }
                var (a, b) = (made, before)
                while a != b { if place[checked a] > place[checked b] { a = over[checked a] } else { b = over[checked b] } }
                made = a
            }
            if over[checked block] != made {
                over[checked block] = made
                is_new = true
            }
        }
    }
    var made = List[(usize, Set[usize])].new()
    for first in order.iter() {
        var (inside, todo, ends) = (Set[usize].new(), List[usize].new(), List[usize].new())
        for block in from[checked first].iter() {
            // It goes back if `first` is on all ways to it.
            var at = block
            while at != first && at != 0 { at = over[checked at] }
            if at != first { continue }
            ends.push(block)
            let _ = inside.insert(first)
            if inside.insert(block) { todo.push(block) }
        }
        while !todo.is_empty() {
            let block = todo.pop().unwrap()
            for before in from[checked block].iter() { if inside.insert(before) { todo.push(before) } }
        }
        if ends.is_empty() { continue }
        ends.push(first)
        var (is_own, has_file) = (false, false)
        for block in ends.iter() {
            let file = blocks[checked block].end_file
            if file < m.own { is_own = true }
            if file != remarks.NOWHERE.file { has_file = true }
        }
        if !has_file { is_own = blocks[checked first].file < m.own }
        if has_std || is_own { made.push((first, inside)) }
    }
    made
}

fn is_before(a: Finding, b: Finding) -> bool {
    if a.file != b.file { return a.file < b.file }
    if a.line != b.line { return a.line < b.line }
    if a.column != b.column { return a.column < b.column }
    if a.kind != b.kind { return a.kind < b.kind }
    if a.pass != b.pass { return a.pass < b.pass }
    a.reason < b.reason
}

// All findings, those of a function behind each other.
pub fn find(w: Whole, of: Remarks, mode: Mode) -> List[Finding] {
    var finder = Finder.of(w, mode)
    finder.add_said(w, of.after, of.said.as_str())
    var copies = Map[String, u64].new()
    for function in of.before.functions {
        for seen in function.seen {
            if seen.bytes <= LARGE { continue }
            let line = f"{seen.at.file}:{seen.at.line}".to_string()
            let most = copies.get(line).unwrap_or(0)
            if seen.bytes > most { let _ = copies.insert(move line, seen.bytes) }
        }
    }
    var defined = Map[String, bool].new()
    for function in of.after.functions { let _ = defined.insert(function.name.clone(), function.is_cold) }
    for function in of.after.functions { finder.add_left(of.after, function, copies, defined) }
    finder.found.sort_by(fn(a, b) => is_before(a, b))
    var names = List[String].new()
    for one in finder.found { if !names.iter().any(fn(name) => name == one.function) { names.push(one.function.clone()) } }
    var made = List[Finding].new()
    for name in names { for one in finder.found { if one.function == name { made.push(Finding(file: one.file.clone(), line: one.line, column: one.column, function: name.clone(), kind: one.kind.clone(), pass: one.pass.clone(), reason: one.reason.clone(), hint: one.hint.clone())) } } }
    made
}

pub fn text(path: Str, findings: List[Finding]) -> String {
    var made = f"=== ksc --why-slow ({path}) ===\n".to_string()
    if findings.is_empty() { made.push_str("(no missed/analysis optimization remarks)\n") }
    var function = String.new()
    for (i, of) in findings.iter().enumerate() {
        if i == 0 || of.function != function {
            made.write_format(f"[{of.function}]\n")
            function = of.function.clone()
        }
        made.write_format(f"  {of.file}:{of.line}:{of.column}  {of.function}  {of.pass}  {of.reason}")
        if !of.hint.is_empty() { made.write_format(f"  (hint: {of.hint})") }
        made.push('\n')
    }
    made
}

pub fn json(findings: List[Finding]) -> String {
    var made = "[\n".to_string()
    for (i, of) in findings.iter().enumerate() {
        made.push_str("  {\n    \"file\": ")
        show.quote(of.file.as_str(), &made)
        made.write_format(f",\n    \"line\": {of.line},\n    \"col\": {of.column},\n")
        for (name, value) in [("function", of.function.as_str()), ("kind", of.kind.as_str()), ("pass", of.pass.as_str()), ("reason", of.reason.as_str())][..] {
            made.write_format(f"    \"{name}\": ")
            show.quote(value, &made)
            made.push_str(",\n")
        }
        made.push_str("    \"hint\": ")
        if of.hint.is_empty() { made.push_str("null") } else { show.quote(of.hint.as_str(), &made) }
        made.push_str(if i + 1 < findings.len() { "\n  },\n" } else { "\n  }\n" })
    }
    made.push_str("]\n")
    made
}
