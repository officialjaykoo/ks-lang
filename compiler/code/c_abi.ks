// C ABI classification for Win64, SysV x86-64, and AAPCS64: how `@c` structs/unions and `Option[*T]`
// are passed and returned in LLVM IR for `extern "C" fn`, C function pointers, callbacks, and `@export`.

use base.names
use check.ty.check_types
use check.ty.check_types.Kind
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
    pub coerced_size: u32,
}

fn info(kind: AbiPass, t0: Str, t1: Str, size: u32, align: u32, coerced_size: u32) -> AbiInfo {
    AbiInfo(kind: kind, t0: t0.to_string(), t1: t1.to_string(), size: size, align: align, coerced_size: coerced_size)
}

// Available argument registers on SysV x86-64 (6 integer, 8 SSE).
@derive(Copy)
pub type RegState {
    pub free_int: u32,
    pub free_sse: u32,
}

impl RegState {
    pub fn new() -> RegState { RegState(free_int: 6, free_sse: 8) }
}

fn is_sse_word(t: Str) -> bool {
    t == "float" || t == "double" || t == "<2 x float>"
}

// SysV x86-64 eightbyte classes: NO_CLASS = 0, SSE = 1, INT = 2.
// Also tracks `end_byte` (exclusive end byte inside each eightbyte, 0..8) so trailing padding
// shortens the coerced word to match Clang's GetINTEGERTypeAtOffset (enabling cross-language inlining).
fn record_eb_span(base: u32, fsize: u32, inout end_byte: Array[u32, 2]) {
    let hi = base + fsize
    if base < 8 {
        let e0 = if hi > 8 { 8u32 } else { hi }
        if e0 > end_byte[0] { end_byte[0] = e0 }
    }
    if hi > 8 && base < 16 {
        let e1 = if hi > 16 { 8u32 } else { hi - 8 }
        if e1 > end_byte[1] { end_byte[1] = e1 }
    }
}

fn classify_sysv(w: Whole, ty: u32, base: u32, inout cls: Array[u8, 2], inout has_f64: Array[bool, 2], inout end_byte: Array[u32, 2]) {
    let item = w.item(ty)
    if ty < check_types.FIXED_COUNT {
        let fsize = w.layouts.size(ty)
        let eb = (base / 8).to_usize()
        if eb < 2 {
            if ty == check_types.F32 || ty == check_types.F64 {
                if cls[checked eb] < 1 { cls[checked eb] = 1 }
                if ty == check_types.F64 { has_f64[checked eb] = true }
                record_eb_span(base, fsize, &end_byte)
            } else if ty != check_types.UNIT {
                cls[checked eb] = 2
                record_eb_span(base, fsize, &end_byte)
            }
        }
        return
    }
    if item.kind == Kind.Ptr || item.kind == Kind.CFnType || w.p.checked_program.heads.is_c_option_ptr(ty) {
        let eb = (base / 8).to_usize()
        if eb < 2 {
            cls[checked eb] = 2
            record_eb_span(base, 8, &end_byte)
        }
        return
    }
    if item.kind == Kind.Array {
        let elem = item.a
        let esize = w.layouts.size(elem)
        let len = w.layouts.size(ty) / checked (if esize == 0 { 1 } else { esize })
        for i in 0..len { classify_sysv(w, elem, base + i * esize, &cls, &has_f64, &end_byte) }
        return
    }
    if item.kind == Kind.Declared {
        if w.is_enum(ty) {
            let eb = (base / 8).to_usize()
            if eb < 2 {
                cls[checked eb] = 2
                record_eb_span(base, w.layouts.size(ty), &end_byte)
            }
            return
        }
        let is_union = w.p.checked_program.heads.has_attribute(w.s, item.row(), names.UNION)
        for (i, field) in w.p.known.fields(ty).iter().enumerate() {
            let off = if is_union { 0u32 } else { w.layouts.offset(w.p, ty, i.wrapping_to_u32()) }
            classify_sysv(w, field, base + off, &cls, &has_f64, &end_byte)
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
    if ty == check_types.F32 || ty == check_types.F64 {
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
    if item.kind == Kind.Declared {
        if w.p.checked_program.heads.has_attribute(w.s, item.row(), names.UNION) {
            var max_count = 0u32
            for field in w.p.known.fields(ty) {
                var fcount = 0u32
                if !check_hfa(w, field, &elem, &fcount) { return false }
                if fcount > max_count { max_count = fcount }
            }
            if max_count == 0 { return false }
            count += max_count
            return count <= 4
        }
        for field in w.p.known.fields(ty) { if !check_hfa(w, field, &elem, &count) { return false } }
        return true
    }
    false
}

pub fn classify(w: Whole, ty: u32, is_return: bool) -> AbiInfo {
    if ty == check_types.UNIT { return info(AbiPass.Ignore, "", "", 0, 1, 0) }
    if w.p.checked_program.heads.is_c_option_ptr(ty) { return info(AbiPass.OptPtr, "ptr", "", 8, 8, 8) }
    if !w.p.has(ty, known.IS_AGGREGATE) { return info(AbiPass.Direct, "", "", w.layouts.size(ty), w.layouts.align(ty), 0) }

    let size = w.layouts.size(ty)
    let align = w.layouts.align(ty)
    if size == 0 { return info(AbiPass.Ignore, "", "", 0, align, 0) }

    let sys = w.options.system
    if sys == SystemKind.Windows {
        // Win64: structs of size 1, 2, 4, or 8 pass/return in a single integer register; all others are indirect / sret.
        if size == 1 || size == 2 || size == 4 || size == 8 {
            return info(AbiPass.Coerce1, f"i{size * 8}".to_string().as_str(), "", size, align, size)
        }
        return info(if is_return { AbiPass.Sret } else { AbiPass.Indirect }, "", "", size, align, 0)
    }

    if sys == SystemKind.LinuxArm {
        // AAPCS64: HFA of 1..4 f32/f64 passes/returns in FP registers; <= 16 bytes in GPRs; > 16 bytes indirect / sret.
        var elem = 0u32
        var count = 0u32
        if check_hfa(w, ty, &elem, &count) && count >= 1 && count <= 4 && size == count * (if elem == check_types.F32 { 4 } else { 8 }) {
            let fword = if elem == check_types.F32 { "float" } else { "double" }
            let t0 = if count == 1 { fword.to_string() } else { f"[{count} x {fword}]".to_string() }
            return info(AbiPass.Coerce1, t0.as_str(), "", size, align, size)
        }
        if size <= 8 {
            let bytes = if size <= 1 { 1u32 } else if size <= 2 { 2 } else if size <= 4 { 4 } else { 8 }
            return info(AbiPass.Coerce1, f"i{bytes * 8}".to_string().as_str(), "", size, align, bytes)
        }
        if size <= 16 {
            let t0 = if align >= 16 { "i128" } else { "[2 x i64]" }
            return info(AbiPass.Coerce1, t0, "", size, align, 16)
        }
        return info(if is_return { AbiPass.Sret } else { AbiPass.Indirect }, "", "", size, align, 0)
    }

    // SysV x86-64: > 16 bytes -> byval / sret; <= 16 bytes -> 1 or 2 eightbytes.
    if size > 16 {
        return info(if is_return { AbiPass.Sret } else { AbiPass.ByVal }, "", "", size, align, 0)
    }
    var cls: Array[u8, 2] = [0, 0]
    var has_f64: Array[bool, 2] = [false, false]
    var end_byte: Array[u32, 2] = [0, 0]
    classify_sysv(w, ty, 0, &cls, &has_f64, &end_byte)
    if size <= 8 {
        let b0 = if end_byte[0] > 0 { end_byte[0] } else { size }
        let t0 = sysv_eb_type(cls[0], has_f64[0], b0)
        return info(AbiPass.Coerce1, t0.as_str(), "", size, align, b0)
    }
    let b0 = if end_byte[0] > 0 { end_byte[0] } else { 8 }
    let b1 = if end_byte[1] > 0 { end_byte[1] } else { size - 8 }
    let t0 = sysv_eb_type(cls[0], has_f64[0], b0)
    let t1 = sysv_eb_type(cls[1], has_f64[1], b1)
    info(AbiPass.Coerce2, t0.as_str(), t1.as_str(), size, align, size)
}

// Classifies a return type and accounts for a hidden SysV `sret` pointer in `regs`.
pub fn classify_ret(w: Whole, ty: u32, inout regs: RegState) -> AbiInfo {
    let rc = classify(w, ty, true)
    if w.options.system == SystemKind.Linux && rc.kind == AbiPass.Sret && regs.free_int > 0 {
        regs.free_int -= 1
    }
    rc
}

// Classifies a parameter type and updates SysV register counts (following Clang's X86_64ABIInfo::computeInfo).
// If a Coerce1/Coerce2 aggregate does not fit completely in the remaining registers, all of it goes to `ByVal`
// and no registers are consumed so later arguments may still use them.
pub fn classify_arg(w: Whole, ty: u32, inout regs: RegState) -> AbiInfo {
    let pc = classify(w, ty, false)
    if w.options.system != SystemKind.Linux { return pc }
    match pc.kind {
        AbiPass.Ignore => pc,
        AbiPass.Direct => {
            if ty == check_types.F32 || ty == check_types.F64 {
                if regs.free_sse > 0 { regs.free_sse -= 1 }
            } else {
                if regs.free_int > 0 { regs.free_int -= 1 }
            }
            pc
        }
        AbiPass.OptPtr => {
            if regs.free_int > 0 { regs.free_int -= 1 }
            pc
        }
        AbiPass.Coerce1 => {
            let need_sse = if is_sse_word(pc.t0.as_str()) { 1u32 } else { 0 }
            let need_int = 1 - need_sse
            if regs.free_int >= need_int && regs.free_sse >= need_sse {
                regs.free_int -= need_int
                regs.free_sse -= need_sse
                pc
            } else {
                info(AbiPass.ByVal, "", "", pc.size, pc.align, 0)
            }
        }
        AbiPass.Coerce2 => {
            let sse0 = if is_sse_word(pc.t0.as_str()) { 1u32 } else { 0 }
            let sse1 = if is_sse_word(pc.t1.as_str()) { 1u32 } else { 0 }
            let need_sse = sse0 + sse1
            let need_int = 2 - need_sse
            if regs.free_int >= need_int && regs.free_sse >= need_sse {
                regs.free_int -= need_int
                regs.free_sse -= need_sse
                pc
            } else {
                info(AbiPass.ByVal, "", "", pc.size, pc.align, 0)
            }
        }
        _ => pc,
    }
}

// Whether a C signature with these types (result at index 0, params at 1..) needs a C-ABI wrapper thunk.
pub fn needs_wrapper(w: Whole, sig: Slice[u32]) -> bool {
    if sig.is_empty() { return false }
    var regs = RegState.new()
    let rc = classify_ret(w, sig[checked 0], &regs)
    if rc.kind != AbiPass.Direct && rc.kind != AbiPass.Ignore { return true }
    for i in 1..sig.len() {
        let c = classify_arg(w, sig[checked i], &regs)
        if c.kind != AbiPass.Direct && c.kind != AbiPass.Ignore { return true }
    }
    false
}
