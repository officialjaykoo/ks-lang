// Writes the units of a program as the text of modules.

use base.ids.NO_ROW
use code.runtime
use code.target
use code.emit_llvm_text
use code.whole.Whole
use code.writer.Writer
use code.function

// One module. Names what has no code yet, and in `shown` what its functions are, if somebody `asks` for that.
pub fn module_text(w: Whole, number: u32, asks: bool, inout open: List[String], inout shown: Map[String, String]) -> String {
    var writer = Writer.new(w.options.system.platform())
    writer.module = number
    writer.debug.level = w.options.debug
    let is_split = w.modules.modules.len() > 1
    let is_main = w.modules.main == number
    writer.text.is_part = is_split
    writer.text.has_all = is_split && is_main
    for unit in w.modules.modules[checked number.to_usize()].units.iter() { writer.text.need(unit) }
    let (counts, tests) = (w.options.counts, w.options.tests)
    let has_trace = w.options.debug != 0 && !w.options.is_lib
    var before = runtime.functions(w.options.system.platform(), tests, has_trace)
    if is_main && tests {
        writer.write_tests(w, &before)
        before.push_str(runtime.start(w.options.system.platform(), true, has_trace).as_str())
    } else if is_main && !w.options.is_lib {
        // The name comes first: it can declare the function.
        let main = writer.named(w, w.main)
        before.write_format(f"define private void @__ks_main() #0 {{\n  call void {main}()\n  ret void\n}}\n")
        before.push_str(runtime.start(w.options.system.platform(), false, has_trace).as_str())
    }
    // Each can ask for more of all of them.
    var (units, later, versions, drops) = (0usize, 0usize, 0usize, 0usize)
    loop {
        if units < writer.text.units.len() {
            let unit = writer.text.units[units]
            writer.function(w, unit)
            units += 1
        } else if later < writer.text.later.len() {
            let of = writer.text.later[later]
            writer.write_later(w, of)
            writer.version = 0
            later += 1
        } else if versions < writer.text.versions.len() {
            let (unit, version) = writer.text.versions[versions]
            writer.version = version
            writer.function(w, unit)
            writer.version = 0
            versions += 1
        } else if drops < writer.text.box_drops.len() {
            let ty = writer.text.box_drops[drops]
            writer.drop_box(w, drops, ty)
            drops += 1
        } else { break }
    }
    for of in writer.open {
        let row = w.head(of.0).row
        let name = if row == NO_ROW { "drop" } else { w.all.name(w.p.checked_program.heads.decls.rows[checked row].name) }
        open.push(f"{name}: {of.1}".to_string())
    }
    if asks {
        for (unit, number) in writer.text.numbers.iter() { let _ = shown.insert(f"f{number}".to_string(), w.shown_name(unit)) }
        for unit in w.modules.modules[checked number.to_usize()].units.iter() {
            let symbol = writer.named(w, unit)
            let _ = shown.insert(f"{symbol}".to_string().replaced("@", ""), w.shown_name(unit))
        }
    }
    // The other modules know those of the one with the start.
    before.push_str(runtime.state(if !is_split { "private" } else if is_main { "hidden" } else { "external hidden" }, counts, tests).as_str())
    if is_split && is_main {
        for of in [("__ks_stdin", emit_llvm_text.STDIN), ("__ks_sched_state", emit_llvm_text.SCHEDULER)][..] { writer.text.define_variable(of.0, of.1) }
    }
    let uw = if w.options.debug != 0 { " uwtable" } else { "" }
    let asan = if w.options.check_memory && w.options.system != target.SystemKind.Windows { " sanitize_address" } else { "" }
    before.write_format(f"attributes #0 = {{{uw}{asan} \"target-cpu\"=\"{w.options.cpu}\" \"target-features\"=\"{w.options.features}\" }}\n")
    if writer.text.asks_cpu {
        before.push_str(target.ASK_CPU)
        for (i, of) in target.VERSIONS[..].iter().enumerate() { before.write_format(f"attributes #{i + 1} = {{{uw}{asan} \"target-cpu\"=\"{w.options.cpu}\" \"target-features\"=\"{of.features}\" }}\n") }
    }
    if is_main && !w.options.is_lib { before.push_str(w.options.system.platform().manifest) }
    before.push_str(writer.debug.text().as_str())
    let made = writer.text.whole(w.options.system.platform(), before.as_str())
    if w.options.is_named { with_names(w, writer, made) } else { made }
}

// Puts the names of the functions of the program and of std for `@f0`, `@f1` and so on. If several have the same, a number stands behind it.
fn with_names(w: Whole, writer: Writer, of: String) -> String {
    var names = List[String].filled(writer.text.numbers.len(), String.new())
    var taken: Map[String, u32] = Map.new()
    for turn in 0..2 {
        for (unit, number) in writer.text.numbers.iter() {
            let row = w.head(unit).row
            if (row == NO_ROW || w.is_in_std(row)) != (turn == 1) { continue }
            let name = w.shown_name(unit)
            let is_there = of.contains(f"@{name}(".to_string().as_str()) || of.contains(f"@\"{name}\" ".to_string().as_str()) || of.contains(f"@\"{name}\"(".to_string().as_str())
            let count = taken.get(name).unwrap_or(if is_there { 1 } else { 0 })
            let _ = taken.insert(name.clone(), count + 1)
            names[checked number.to_usize()] = if count == 0 { name } else { f"{name}.{count}".to_string() }
        }
    }
    var made = String.with_capacity(of.byte_len() + of.byte_len() / 4)
    let bs = of.as_bytes()
    let len = bs.len()
    var i = 0usize
    var start = 0usize
    var in_quote = false
    while i < len {
        let b = bs[i]
        if b == 34 {
            in_quote = !in_quote
            i += 1
            continue
        }
        if b == 10 {
            in_quote = false
            i += 1
            continue
        }
        if !in_quote && b == 59 {
            while i < len && bs[i] != 10 { i += 1 }
            continue
        }
        if !in_quote && b == 64 && i + 2 < len && bs[checked i + 1] == 102 {
            var j = i + 2
            while j < len && bs[j] >= 48 && bs[j] <= 57 { j += 1 }
            if j > i + 2 {
                match of[checked i + 2..j].try_parse_usize() {
                    Some(number) => {
                        if number < names.len() {
                            made.push_str(of[checked start..i])
                            made.write_format(f"@{names[checked number]}")
                            i = j
                            start = j
                            continue
                        }
                    }
                    None => {}
                }
            }
        }
        i += 1
    }
    made.push_str(of[checked start..])
    made
}

// Puts the names of the functions that several modules know for `@g` and their 16 digits. Only for reading: two functions can have the same name.
pub fn with_shared_names(w: Whole, of: String) -> String {
    var names: Map[String, u32] = Map.new()
    for unit in 0..w.modules.symbols.len() {
        if w.modules.symbols[unit] != 0 { let _ = names.insert(f"{w.modules.symbols[unit]:016x}".to_string(), unit.wrapping_to_u32()) }
    }
    var made = String.with_capacity(of.byte_len() + of.byte_len() / 4)
    let bs = of.as_bytes()
    let len = bs.len()
    var i = 0usize
    var start = 0usize
    var in_quote = false
    while i < len {
        let b = bs[i]
        if b == 34 {
            in_quote = !in_quote
            i += 1
            continue
        }
        if b == 10 {
            in_quote = false
            i += 1
            continue
        }
        if !in_quote && b == 59 {
            while i < len && bs[i] != 10 { i += 1 }
            continue
        }
        if !in_quote && b == 64 && i + 18 <= len && bs[checked i + 1] == 103 {
            match names.get(of[checked i + 2..i + 18]) {
                Some(found) => {
                    made.push_str(of[checked start..i])
                    made.write_format(f"@{w.shown_name(found)}")
                    i += 18
                    start = i
                    continue
                }
                None => {}
            }
        }
        i += 1
    }
    made.push_str(of[checked start..])
    made
}
