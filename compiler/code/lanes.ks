// `Simd` and `Mask`, and the loads and stores of loops with lanes.

use check.types.Kind
use code.text
use code.text.Value
use code.whole.Whole
use code.writer.Writer
use mir.form.Ins
use mir.form.Op

impl Writer {
    // Whether an instruction works on lanes.
    pub fn is_of_lanes(self, w: Whole, ins: Ins, ty: u32) -> bool {
        let kind = w.item(ty).kind
        ins.op == Op.Simd || ins.op == Op.Load || kind == Kind.Simd || kind == Kind.Mask
    }

    pub fn compute_lanes(inout self, w: Whole, ins: Ins, ty: u32) -> Value {
        self.leave_open("lanes")
        text.POISON
    }
}
