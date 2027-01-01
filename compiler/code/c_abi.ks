// C ABI classification for Win64, SysV x86-64, and AAPCS64: how `@c` structs/unions and `Option[*T]`
// are passed and returned in LLVM IR for `extern "C" fn`, C function pointers, callbacks, and `@export`.

use base.names
use check.types
use check.types.Kind
use code.target.SystemKind
use code.whole.Whole
use mir.known

@derive(Copy, Eq)
pub enum AbiPass {
    Ignore,
    Direct,
    OptPtr,
    Coerce1,
    Coerce2,
    Indirect,
    ByVal,
    Sret,
}

pub type AbiInfo {
    pub kind: AbiPass,
    pub t0: String,
    pub t1: String,
    pub size: u32,
    pub align: u32,
}

fn info(kind: AbiPass, t0: Str, t1: Str, size: u32, align: u32) -> AbiInfo {
    AbiInfo(kind: kind, t0: t0.to_string(), t1: t1.to_string(), size: size, align: align)
}

// SysV x86-64 eightbyte classes: NO_CLASS = 0, SSE = 1, INT = 2.
fn classify_sysv(w: Whole, ty: u32, base: u32, inout cls: Array[u8, 2], inout has_f64: Array[bool, 2]) {
    let item = w.item(ty)
    if ty < types.FIXED_COUNT {
        let eb = (base / 8).to_usize()
        if eb < 2 {
            if ty == types.F32 || ty == types.F64 {
                if cls[checked eb] < 1 { cls[checked eb] = 1 }
                if ty == types.F64 { has_f64[checked eb] = true }
            } else if ty != types.UNIT {
                cls[checked eb] = 2
            }
        }
        return
    }
    if item.kind == Kind.Ptr || item.kind == Kind.CFnType || w.p.checked_program.heads.is_c_option_ptr(ty) {
        let eb = (base / 8).to_usize()
        if eb < 2 { cls[checked eb] = 2 }
        return
    }
    if item.kind == Kind.Array {
        let elem = item.a
        let esize = w.layouts.size(elem)
        let len = w.layouts.size(ty) / checked (if esize == 0 { 1 } else { esize })
        for i in 0..len { classify_sysv(w, elem, base + i * esize, &cls, &has_f64) }
        return
    }
    if item.kind == Kind.Declared {
        let is_union = w.p.checked_program.heads.has_attribute(w.s, item.row(), names.UNION)
        for (i, field) in w.p.known.fields(ty).iter().enumerate() {
            let off = if is_union { 0u32 } else { w.layouts.offset(w.p, ty, i.wrapping_to_u32()) }
            classify_sysv(w, field, base + off, &cls, &has_f64)
        }
    }
}

fn sysv_eb_type(cls: u8, has_f64: bool, bytes: u32) -> String {
    if cls == 1 {
        if has_f64 { return "double".to_string() }
        if bytes <= 4 { return "float".to_string() }
        return "<2 x float>".to_string()
    }
    let bits = (if bytes > 8 { 8 } else if bytes == 0 { 1 } else { bytes }) * 8
    f"i{bits}".to_string()
}

// AAPCS64 HFA check: returns (is_hfa, elem_ty, count).
fn check_hfa(w: Whole, ty: u32, inout elem: u32, inout count: u32) -> bool {
    if ty == types.F32 || ty == types.F64 {
        if elem == 0 { elem = ty } else if elem != ty { return false }
        count += 1
        return count <= 4
    }
    let item = w.item(ty)
    if item.kind == Kind.Array {
        let esize = w.layouts.size(item.a)
        let len = w.layouts.size(ty) / checked (if esize == 0 { 1 } else { esize })
        for _ in 0..len { if !check_hfa(w, item.a, &elem, &count) { return false } }
        return true
    }
    if item.kind == Kind.Declared && !w.p.checked_program.heads.has_attribute(w.s, item.row(), names.UNION) {
        for field in w.p.known.fields(ty) { if !check_hfa(w, field, &elem, &count) { return false } }
        return true
    }
    false
}

pub fn classify(w: Whole, ty: u32, is_return: bool) -> AbiInfo {
    if ty == types.UNIT { return info(AbiPass.Ignore, "", "", 0, 1) }
    if w.p.checked_program.heads.is_c_option_ptr(ty) { return info(AbiPass.OptPtr, "ptr", "", 8, 8) }
    if !w.p.has(ty, known.IS_AGGREGATE) { return info(AbiPass.Direct, "", "", w.layouts.size(ty), w.layouts.align(ty)) }

    let size = w.layouts.size(ty)
    let align = w.layouts.align(ty)
    if size == 0 { return info(AbiPass.Ignore, "", "", 0, align) }

    let sys = w.options.system
    if sys == SystemKind.Windows {
        // Win64: structs of size 1, 2, 4, or 8 pass/return in a single integer register; all others are indirect / sret.
        if size == 1 || size == 2 || size == 4 || size == 8 {
            return info(AbiPass.Coerce1, f"i{size * 8}".to_string().as_str(), "", size, align)
        }
        return info(if is_return { AbiPass.Sret } else { AbiPass.Indirect }, "", "", size, align)
    }

    if sys == SystemKind.LinuxArm {
        // AAPCS64: HFA of 1..4 f32/f64 passes/returns in FP registers; <= 16 bytes in GPRs; > 16 bytes indirect / sret.
        var elem = 0u32
        var count = 0u32
        if check_hfa(w, ty, &elem, &count) && count >= 1 && count <= 4 && size == count * (if elem == types.F32 { 4 } else { 8 }) {
            let fword = if elem == types.F32 { "float" } else { "double" }
            let t0 = if count == 1 { fword.to_string() } else { f"[{count} x {fword}]".to_string() }
            return info(AbiPass.Coerce1, t0.as_str(), "", size, align)
        }
        if size <= 8 {
            let bits = if size <= 1 { 8u32 } else if size <= 2 { 16 } else if size <= 4 { 32 } else { 64 }
            return info(AbiPass.Coerce1, f"i{bits}".to_string().as_str(), "", size, align)
        }
        if size <= 16 {
            let t0 = if align >= 16 { "i128" } else { "[2 x i64]" }
            return info(AbiPass.Coerce1, t0, "", size, align)
        }
        return info(if is_return { AbiPass.Sret } else { AbiPass.Indirect }, "", "", size, align)
    }

    // SysV x86-64: > 16 bytes -> byval / sret; <= 16 bytes -> 1 or 2 eightbytes.
    if size > 16 {
        return info(if is_return { AbiPass.Sret } else { AbiPass.ByVal }, "", "", size, align)
    }
    var cls: Array[u8, 2] = [0, 0]
    var has_f64: Array[bool, 2] = [false, false]
    classify_sysv(w, ty, 0, &cls, &has_f64)
    if size <= 8 {
        let t0 = sysv_eb_type(cls[0], has_f64[0], size)
        return info(AbiPass.Coerce1, t0.as_str(), "", size, align)
    }
    let t0 = sysv_eb_type(cls[0], has_f64[0], 8)
    let t1 = sysv_eb_type(cls[1], has_f64[1], size - 8)
    info(AbiPass.Coerce2, t0.as_str(), t1.as_str(), size, align)
}

// Whether a C signature with these types (result at index 0, params at 1..) needs a C-ABI wrapper thunk.
pub fn needs_wrapper(w: Whole, sig: Slice[u32]) -> bool {
    for (i, ty) in sig.iter().enumerate() {
        let c = classify(w, ty, i == 0)
        if c.kind != AbiPass.Direct && c.kind != AbiPass.Ignore { return true }
    }
    false
}
