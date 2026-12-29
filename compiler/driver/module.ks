// Writes the units of a program as the text of modules.

use code.runtime.FUNCTIONS
use code.runtime.MAIN
use code.runtime.STATE
use code.text.Text
use code.whole.Whole
use code.writer.Writer
use code.function
use parse.tree.NONE

// All of the program in one module. Names what has no code yet.
pub fn whole_text(w: Whole, inout open: List[String]) -> String {
    var writer = Writer.new()
    for unit in 0..w.unit_count().wrapping_to_u32() { writer.function(w, unit) }
    var next = 0usize
    while next < writer.text.later.len() {
        let of = writer.text.later[next]
        writer.write_later(w, of)
        next += 1
    }
    var i = 0usize
    while i < writer.text.box_drops.len() {
        let ty = writer.text.box_drops[i]
        writer.drop_box(w, ty)
        i += 1
    }
    for of in writer.open {
        let row = w.head(of.0).row
        let name = if row == NONE { "drop" } else { w.all.name(w.p.checked_program.heads.decls.rows[checked row.to_usize()].name) }
        open.push(f"{name}: {of.1}".to_string())
    }
    var before = FUNCTIONS.to_string()
    before.push_str(STATE)
    before.write_format(f"define private void @__ks_main() #0 {{\n  call void @f{w.main}()\n  ret void\n}}\n")
    before.push_str(MAIN)
    before.write_format(f"attributes #0 = {{ \"target-cpu\"=\"{w.options.cpu}\" \"target-features\"=\"{w.options.features}\" }}\n")
    writer.text.whole(before.as_str())
}
