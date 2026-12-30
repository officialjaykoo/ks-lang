// Writes the units of a program as the text of modules.

use code.runtime
use code.target
use code.text
use code.whole.Whole
use code.writer.Writer
use code.function
use parse.tree.NONE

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
    var before = runtime.functions(w.options.system.platform(), tests)
    if is_main && tests {
        writer.write_tests(w, &before)
        before.push_str(runtime.start(w.options.system.platform(), true).as_str())
    } else if is_main {
        // The name comes first: it can declare the function.
        let main = writer.named(w, w.main)
        before.write_format(f"define private void @__ks_main() #0 {{\n  call void {main}()\n  ret void\n}}\n")
        before.push_str(runtime.start(w.options.system.platform(), false).as_str())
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
        let name = if row == NONE { "drop" } else { w.all.name(w.p.checked_program.heads.decls.rows[checked row.to_usize()].name) }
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
        for of in [("__ks_stdin", text.STDIN), ("__ks_sched_state", text.SCHEDULER)][..] { writer.text.define_variable(of.0, of.1) }
    }
    before.write_format(f"attributes #0 = {{ \"target-cpu\"=\"{w.options.cpu}\" \"target-features\"=\"{w.options.features}\" }}\n")
    if writer.text.asks_cpu {
        before.push_str(target.ASK_CPU)
        for (i, of) in target.VERSIONS[..].iter().enumerate() { before.write_format(f"attributes #{i + 1} = {{ \"target-cpu\"=\"{w.options.cpu}\" \"target-features\"=\"{of.features}\" }}\n") }
    }
    if is_main { before.push_str(w.options.system.platform().manifest) }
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
            if (row == NONE || w.is_in_std(row)) != (turn == 1) { continue }
            let name = w.shown_name(unit)
            let is_there = of.contains(f"@{name}(".to_string().as_str()) || of.contains(f"@\"{name}\" ".to_string().as_str())
            let count = taken.get(name).unwrap_or(if is_there { 1 } else { 0 })
            let _ = taken.insert(name.clone(), count + 1)
            names[checked number.to_usize()] = if count == 0 { name } else { f"{name}.{count}".to_string() }
        }
    }
    var made = String.with_capacity(of.byte_len() + of.byte_len() / 4)
    for (i, part) in of.split("@f").enumerate() {
        var digits = 0usize
        while digits < part.byte_len() && part.as_bytes()[digits] >= 48 && part.as_bytes()[digits] <= 57 { digits += 1 }
        if i > 0 {
            match part[checked ..digits].try_parse_usize() {
                Some(number) => made.write_format(f"@{names[checked number]}"),
                None => made.write_format(f"@f{part[checked ..digits]}"),
            }
        }
        made.push_str(part[checked digits..])
    }
    made
}

// Puts the names of the functions that several modules know for `@g` and their 16 digits. Only for reading: two functions can have the same name.
pub fn with_shared_names(w: Whole, of: String) -> String {
    var names: Map[String, u32] = Map.new()
    for unit in 0..w.modules.symbols.len() {
        if w.modules.symbols[unit] != 0 { let _ = names.insert(f"{w.modules.symbols[unit]:016x}".to_string(), unit.wrapping_to_u32()) }
    }
    var made = String.with_capacity(of.byte_len() + of.byte_len() / 4)
    for (i, part) in of.split("@g").enumerate() {
        var rest = part
        if i > 0 {
            let unit = if part.byte_len() >= 16 { names.get(part[checked ..16]) } else { None }
            match unit {
                Some(found) => {
                    made.write_format(f"@{w.shown_name(found)}")
                    rest = part[checked 16..]
                }
                None => made.push_str("@g"),
            }
        }
        made.push_str(rest)
    }
    made
}
