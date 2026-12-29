// Writes the units of a program as the text of modules.

use code.runtime.FUNCTIONS
use code.runtime.MAIN
use code.runtime.STATE
use code.runtime.STATE_ELSEWHERE
use code.text
use code.whole.Whole
use code.writer.Writer
use code.function
use parse.tree.NONE

// One module. Names what has no code yet.
pub fn module_text(w: Whole, number: u32, inout open: List[String]) -> String {
    var writer = Writer.new()
    writer.module = number
    let is_split = w.modules.modules.len() > 1
    let is_main = w.modules.main == number
    writer.text.is_part = is_split
    writer.text.has_all = is_split && is_main
    for unit in w.modules.modules[checked number.to_usize()].units.iter() { writer.text.need(unit) }
    var before = FUNCTIONS.to_string()
    if is_main {
        // The name comes first: it can declare the function.
        let main = writer.named(w, w.main)
        before.write_format(f"define private void @__ks_main() #0 {{\n  call void {main}()\n  ret void\n}}\n")
        before.push_str(MAIN)
    }
    // Each can ask for more of all of them.
    var (units, later, drops) = (0usize, 0usize, 0usize)
    loop {
        if units < writer.text.units.len() {
            let unit = writer.text.units[units]
            writer.function(w, unit)
            units += 1
        } else if later < writer.text.later.len() {
            let of = writer.text.later[later]
            writer.write_later(w, of)
            later += 1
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
    if !is_split { before.push_str(STATE) } else if !is_main { before.push_str(STATE_ELSEWHERE) } else {
        // The other modules know these.
        before.push_str(STATE.replaced("private", "hidden").as_str())
        for of in [("__ks_stdin", text.STDIN), ("__ks_sched_state", text.SCHEDULER)][..] { writer.text.define_variable(of.0, of.1) }
    }
    before.write_format(f"attributes #0 = {{ \"target-cpu\"=\"{w.options.cpu}\" \"target-features\"=\"{w.options.features}\" }}\n")
    writer.text.whole(before.as_str())
}
