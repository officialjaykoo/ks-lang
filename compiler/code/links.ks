// How a module names the functions of the program: `@f0`, `@f1` in the order in which it needs them, and those that other modules know by a number
// that no edit elsewhere changes. So the text of a module is the same as before as long as nothing in it is another one.
//
//     self.named(whole, unit)            // the function, which this module gets if it does not have it yet, or declares
//     self.waiting(whole, unit)          // the same for the one that runs until it has to wait: see `waits.ks`

use code.text.Text
use code.text.Value
use code.text.ValueKind
use code.waits
use code.whole.Whole
use code.writer
use code.writer.Writer
use parse.tree.NONE

// What `Value.high` of a function is.
pub comptime let OWN: u64 = 0
pub comptime let SHARED: u64 = 1
pub comptime let OWN_WAITING: u64 = 2
pub comptime let SHARED_WAITING: u64 = 3

impl Text {
    // The number of a unit in this module.
    pub fn number_of(inout self, unit: u32) -> u32 {
        match self.numbers.get(unit) {
            Some(number) => return number,
            None => {}
        }
        let number = self.numbers.len().wrapping_to_u32()
        let _ = self.numbers.insert(unit, number)
        number
    }

    // The module gets the unit.
    pub fn need(inout self, unit: u32) {
        if self.needed.insert(unit) { self.units.push(unit) }
    }
}

impl Writer {
    pub fn named(inout self, w: Whole, unit: u32) -> Value {
        self.link(w, unit, false)
    }

    pub fn waiting(inout self, w: Whole, unit: u32) -> Value {
        self.link(w, unit, true)
    }

    fn link(inout self, w: Whole, unit: u32, waits: bool) -> Value {
        let symbol = w.modules.symbols[checked unit.to_usize()]
        if symbol == 0 {
            self.text.need(unit)
            return Value(kind: ValueKind.Function, low: self.text.number_of(unit).to_u64(), high: if waits { OWN_WAITING } else { OWN })
        }
        let made = Value(kind: ValueKind.Function, low: symbol, high: if waits { SHARED_WAITING } else { SHARED })
        if w.modules.module_of[checked unit.to_usize()] != self.module {
            let line = if waits { f"declare hidden i1 {made}(ptr, ptr)".to_string() } else {
                let word = self.word_given(w, unit)
                f"declare hidden {word} {made}({self.parameters(w, unit)})".to_string()
            }
            self.text.declare(line.as_str())
        }
        made
    }
}

// How a function is defined.
pub fn linkage(w: Whole, unit: u32) -> Str {
    if w.modules.symbols[checked unit.to_usize()] == 0 { "private" } else { "hidden" }
}
