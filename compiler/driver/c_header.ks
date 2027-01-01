// C header generator for `ksc build --lib` and `--lib=static`.
// Emits a C/C++-compatible header next to the built library containing all `@export pub fn`
// declarations and the `@c` structs, `@c @union` unions, fieldless enums, and C function pointers
// they reference, along with `///` doc comments, an include guard, and `extern "C"`.

use base.ids.RowId
use base.names
use check.ty.check_types
use check.ty.check_types.Kind
use code.whole.Whole
use parse.files

fn guard_name(header_path: Str) -> String {
    var start = 0usize
    for (i, b) in header_path.as_bytes().iter().enumerate() {
        if b == 47 || b == 92 { start = i + 1 }
    }
    let base = header_path[checked start..]
    var out = String.new()
    for ch in base.chars() {
        let c = ch.to_u32()
        if (c >= 65 && c <= 90) || (c >= 48 && c <= 57) {
            out.push(ch)
        } else if c >= 97 && c <= 122 {
            out.push((c - 32).try_to_char().unwrap())
        } else {
            out.push('_')
        }
    }
    if out.is_empty() || (out.as_bytes()[checked 0] >= 48 && out.as_bytes()[checked 0] <= 57) {
        out = f"KS_{out}".to_string()
    }
    out
}

// A word of C or C++ gets a `_`: only the name of a parameter, so nothing changes for the caller.
fn c_name(name: Str) -> String {
    let words = " alignas alignof and and_eq asm auto bitand bitor bool break case catch char class compl concept const consteval constexpr constinit const_cast continue co_await co_return co_yield decltype default delete do double dynamic_cast else enum explicit export extern false float for friend goto if inline int long mutable namespace new noexcept not not_eq nullptr operator or or_eq private protected public register reinterpret_cast requires restrict return short signed sizeof static static_assert static_cast struct switch template this thread_local throw true try typedef typeid typename typeof union unsigned using virtual void volatile wchar_t while xor xor_eq "
    if words.contains(f" {name} ".to_string().as_str()) { f"{name}_".to_string() } else { name.to_string() }
}

// Extracts `///` doc comment lines immediately preceding a declaration (skipping `@attr` lines).
fn doc_comments(w: Whole, row: RowId) -> List[String] {
    var out = List[String].new()
    let at = w.p.checked_program.heads.spot(w.s, row)
    let src = w.s.file(at.which).src.as_str()
    let span = w.s.file(at.which).span(at.part, at.decl.first, at.decl.last, w.all)
    let bs = src.as_bytes()
    var pos = span.start.to_usize()
    if pos > bs.len() { pos = bs.len() }
    // Walk to the start of the line containing `decl`.
    while pos > 0 && bs[checked pos - 1] != 10 { pos -= 1 }
    var rev = List[String].new()
    var seen_doc = false
    while pos > 0 {
        var line_end = pos - 1
        if line_end > 0 && bs[checked line_end - 1] == 13 { line_end -= 1 }
        var line_start = line_end
        while line_start > 0 && bs[checked line_start - 1] != 10 { line_start -= 1 }
        let line = src[checked line_start..line_end].trim()
        if line.starts_with("///") {
            seen_doc = true
            rev.push(line[checked 3..].trim().to_string())
        } else if !seen_doc && (line.starts_with("@") || line.is_empty()) {
            // Skip attribute lines directly between `///` and `fn`/`type`/`enum`.
        } else {
            break
        }
        pos = line_start
    }
    var i = rev.len()
    while i > 0 {
        i -= 1
        out.push(rev[checked i].clone())
    }
    out
}

fn write_doc(docs: List[String], inout out: String) {
    for line in docs {
        if line.is_empty() {
            out.push_str("///\n")
        } else {
            out.write_format(f"/// {line}\n")
        }
    }
}

type Collector {
    // Ordered list of type IDs to define (topologically sorted, dependencies first).
    order: List[u32],
    // Types already emitted or queued.
    done: Set[u32],
    // Types currently on the recursion stack (to break pointer cycles via forward decls).
    visiting: Set[u32],
    // Struct/union type IDs that need forward declarations.
    forwards: List[u32],
    fwd_seen: Set[u32],
}

impl Collector {
    fn new() -> Collector {
        Collector(order: List.new(), done: Set.new(), visiting: Set.new(), forwards: List.new(), fwd_seen: Set.new())
    }

    fn record_forward(inout self, ty: u32) {
        if self.fwd_seen.insert(ty) { self.forwards.push(ty) }
    }
}

fn is_std_ffi_name(w: Whole, ty: u32, wanted: Str) -> bool {
    let item = w.item(ty)
    if item.kind != Kind.Declared { return false }
    let row = item.row()
    if !w.is_in_std(row) { return false }
    w.all.name(w.p.checked_program.heads.decls.rows[checked row].name) == wanted
}

// Formats a C declarator (type + optional `name`, supporting arrays and function pointers).
fn format_c_decl(w: Whole, ty: u32, name: Str, context: Str, allow_void: bool, allow_array: bool, behind_ptr: bool, inout col: Collector) -> Result[String, String] {
    if ty == check_types.UNIT {
        if !allow_void { return Err(f"{context}: `()` cannot be used as a C value type".to_string()) }
        return Ok(if name.is_empty() { "void".to_string() } else { f"void {name}".to_string() })
    }
    if ty == check_types.BOOL { return Ok(if name.is_empty() { "bool".to_string() } else { f"bool {name}".to_string() }) }
    if ty == check_types.I8 { return Ok(if name.is_empty() { "int8_t".to_string() } else { f"int8_t {name}".to_string() }) }
    if ty == check_types.U8 { return Ok(if name.is_empty() { "uint8_t".to_string() } else { f"uint8_t {name}".to_string() }) }
    if ty == check_types.I16 { return Ok(if name.is_empty() { "int16_t".to_string() } else { f"int16_t {name}".to_string() }) }
    if ty == check_types.U16 { return Ok(if name.is_empty() { "uint16_t".to_string() } else { f"uint16_t {name}".to_string() }) }
    if ty == check_types.I32 { return Ok(if name.is_empty() { "int32_t".to_string() } else { f"int32_t {name}".to_string() }) }
    if ty == check_types.U32 { return Ok(if name.is_empty() { "uint32_t".to_string() } else { f"uint32_t {name}".to_string() }) }
    if ty == check_types.I64 { return Ok(if name.is_empty() { "int64_t".to_string() } else { f"int64_t {name}".to_string() }) }
    if ty == check_types.U64 { return Ok(if name.is_empty() { "uint64_t".to_string() } else { f"uint64_t {name}".to_string() }) }
    if ty == check_types.ISIZE { return Ok(if name.is_empty() { "ptrdiff_t".to_string() } else { f"ptrdiff_t {name}".to_string() }) }
    if ty == check_types.USIZE { return Ok(if name.is_empty() { "size_t".to_string() } else { f"size_t {name}".to_string() }) }
    if ty == check_types.F32 { return Ok(if name.is_empty() { "float".to_string() } else { f"float {name}".to_string() }) }
    if ty == check_types.F64 { return Ok(if name.is_empty() { "double".to_string() } else { f"double {name}".to_string() }) }

    if is_std_ffi_name(w, ty, "CLong") { return Ok(if name.is_empty() { "long".to_string() } else { f"long {name}".to_string() }) }
    if is_std_ffi_name(w, ty, "CULong") { return Ok(if name.is_empty() { "unsigned long".to_string() } else { f"unsigned long {name}".to_string() }) }
    if is_std_ffi_name(w, ty, "CChar") { return Ok(if name.is_empty() { "char".to_string() } else { f"char {name}".to_string() }) }

    if w.p.checked_program.heads.is_c_option_ptr(ty) {
        let inner = w.p.checked_program.heads.pool.list(w.item(ty))[checked 0]
        return format_c_decl(w, inner, name, context, false, false, true, &col)
    }

    let item = w.item(ty)
    if item.kind == Kind.Ptr {
        let inner = item.a
        let inner_item = w.item(inner)
        if inner_item.kind == Kind.CFnType {
            let ptr_name = if name.is_empty() { "*".to_string() } else { f"*{name}".to_string() }
            return format_c_decl(w, inner, ptr_name.as_str(), context, false, false, true, &col)
        }
        let base = if inner == check_types.UNIT {
            "void".to_string()
        } else {
            format_c_decl(w, inner, "", context, true, false, true, &col)?
        }
        return Ok(if name.is_empty() { f"{base} *".to_string() } else { f"{base} *{name}".to_string() })
    }

    if item.kind == Kind.CFnType {
        let parts = w.p.checked_program.heads.pool.list(item)
        let ret_ty = parts[checked 0]
        let ret_c = format_c_decl(w, ret_ty, "", context, true, false, false, &col)?
        var params_c = String.new()
        if parts.len() <= 1 {
            params_c.push_str("void")
        } else {
            for i in 1..parts.len() {
                if i > 1 { params_c.push_str(", ") }
                let p_c = format_c_decl(w, parts[checked i], "", context, false, false, false, &col)?
                params_c.push_str(p_c.as_str())
            }
        }
        return Ok(f"{ret_c} (*{name})({params_c})".to_string())
    }

    if item.kind == Kind.Array {
        if !allow_array {
            return Err(f"{context}: fixed-size array cannot be passed or returned by value in C; wrap in a `@c` struct or pass a pointer".to_string())
        }
        let elem_ty = item.a
        let esize = w.layouts.size(elem_ty)
        let count = w.layouts.size(ty) / checked (if esize == 0 { 1 } else { esize })
        let arr_name = f"{name}[{count}]".to_string()
        return format_c_decl(w, elem_ty, arr_name.as_str(), context, false, true, false, &col)
    }

    if item.kind == Kind.Declared {
        let row = item.row()
        let rname = w.all.name(w.p.checked_program.heads.decls.rows[checked row].name)
        if w.p.checked_program.heads.is_c_struct(w.s, ty) {
            col.record_forward(ty)
            if !behind_ptr || !col.visiting.contains(ty) {
                visit_type(w, ty, context, &col)?
            }
            return Ok(if name.is_empty() { rname.to_string() } else { f"{rname} {name}".to_string() })
        }
        if w.p.checked_program.heads.is_fieldless_enum(w.s, ty) {
            visit_type(w, ty, context, &col)?
            return Ok(if name.is_empty() { rname.to_string() } else { f"{rname} {name}".to_string() })
        }
        return Err(f"{context}: type `{rname}` cannot be represented in C (add `@c` for structs/unions, or use a fieldless enum or pointer)".to_string())
    }

    Err(f"{context}: type cannot be represented in a C header".to_string())
}

fn visit_type(w: Whole, ty: u32, context: Str, inout col: Collector) -> Result[(), String] {
    if col.done.contains(ty) || col.visiting.contains(ty) { return Ok(()) }
    let _ = col.visiting.insert(ty)
    if w.p.checked_program.heads.is_c_struct(w.s, ty) {
        let row = w.item(ty).row()
        let rname = w.all.name(w.p.checked_program.heads.decls.rows[checked row].name)
        for field in w.p.known.fields(ty) {
            let _ = format_c_decl(w, field, "f", f"field of `{rname}`".to_string().as_str(), false, true, false, &col)?
        }
    }
    let _ = col.visiting.remove(ty)
    if col.done.insert(ty) {
        col.order.push(ty)
    }
    Ok(())
}

pub fn generate(w: Whole, header_path: Str) -> Result[String, String] {
    var exports = List[u32].new()
    for unit in 0..w.unit_count().wrapping_to_u32() {
        if w.head(unit).is_export {
            exports.push(unit)
        }
    }
    if exports.is_empty() {
        return Err("library has no `@export pub fn` functions to export".to_string())
    }

    var col = Collector.new()
    var fn_decls = String.new()
    for unit in exports {
        let row = w.head(unit).row
        let sym = w.export_name(row)
        if c_name(sym.as_str()).as_str() != sym.as_str() { return Err(f"exported function `{sym}`: a word of C or C++ cannot be its name, use `@export(\"...\")`".to_string()) }
        let sig = w.p.checked_program.heads.of(row)
        let ret_ty = sig[checked 0]
        let ctx = f"exported function `{sym}`".to_string()
        let ret_c = format_c_decl(w, ret_ty, "", ctx.as_str(), true, false, false, &col)?

        // Collect parameter names from the AST.
        let at = w.p.checked_program.heads.spot(w.s, row)
        let (pfrom, pcount) = w.s.file(at.which).tree.inside(at.part, at.decl)
        var params_c = String.new()
        if sig.len() <= 1 {
            params_c.push_str("void")
        } else {
            for p in 1..sig.len() {
                if p > 1 { params_c.push_str(", ") }
                let idx = (p - 1).wrapping_to_u32()
                let pname = if idx < pcount {
                    w.all.name(w.s.file(at.which).tree.node(at.part, w.s.file(at.which).tree.number(at.part, pfrom + idx)).a)
                } else { "" }
                let decl = format_c_decl(w, sig[checked p], c_name(pname).as_str(), ctx.as_str(), false, false, false, &col)?
                params_c.push_str(decl.as_str())
            }
        }

        write_doc(doc_comments(w, row), &fn_decls)
        fn_decls.write_format(f"{ret_c} {sym}({params_c});\n\n")
    }

    let guard = guard_name(header_path)
    var out = String.new()
    out.write_format(f"#ifndef {guard}\n#define {guard}\n\n")
    out.push_str("#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\n")
    out.push_str("#ifndef KS_ALIGNAS\n#ifdef __cplusplus\n#define KS_ALIGNAS(n) alignas(n)\n#else\n#define KS_ALIGNAS(n) _Alignas(n)\n#endif\n#endif\n\n")
    out.push_str("#ifdef __cplusplus\nextern \"C\" {\n#endif\n\n")

    // Forward declarations for structs and unions.
    for ty in col.forwards {
        let row = w.item(ty).row()
        let name = w.all.name(w.p.checked_program.heads.decls.rows[checked row].name)
        let kw = if w.p.checked_program.heads.has_attribute(w.s, row, names.UNION) { "union" } else { "struct" }
        out.write_format(f"typedef {kw} {name} {name};\n")
    }
    if !col.forwards.is_empty() { out.push('\n') }

    // Type definitions in dependency order.
    for ty in col.order.clone().into_iter() {
        let row = w.item(ty).row()
        let name = w.all.name(w.p.checked_program.heads.decls.rows[checked row].name)
        write_doc(doc_comments(w, row), &out)
        if w.p.checked_program.heads.is_fieldless_enum(w.s, ty) {
            let sz = w.layouts.size(ty)
            let c_int = if sz == 1 { "uint8_t" } else if sz == 2 { "uint16_t" } else { "uint32_t" }
            out.write_format(f"typedef {c_int} {name};\nenum {{\n")
            let at = w.p.checked_program.heads.spot(w.s, row)
            let (vfrom, vcount) = w.s.file(at.which).tree.inside(at.part, at.decl)
            for v in 0..vcount {
                let vnode = w.s.file(at.which).tree.node(at.part, w.s.file(at.which).tree.number(at.part, vfrom + v))
                let vname = w.all.name(vnode.a)
                out.write_format(f"    {name}_{vname} = {v},\n")
            }
            out.push_str("};\n\n")
        } else {
            let kw = if w.p.checked_program.heads.has_attribute(w.s, row, names.UNION) { "union" } else { "struct" }
            out.write_format(f"{kw} {name} {{\n")
            let at = w.p.checked_program.heads.spot(w.s, row)
            let (ffrom, fcount) = w.s.file(at.which).tree.inside(at.part, at.decl)
            let fields = w.p.known.fields(ty)
            if fields.is_empty() {
                out.push_str("    uint8_t _empty;\n")
            } else {
                for (fi, fty) in fields.iter().enumerate() {
                    let fname = if fi.wrapping_to_u32() < fcount {
                        w.all.name(w.s.file(at.which).tree.node(at.part, w.s.file(at.which).tree.number(at.part, ffrom + fi.wrapping_to_u32())).a)
                    } else { "_f" }
                    let fdecl = format_c_decl(w, fty, c_name(fname).as_str(), f"field `{fname}` of `{name}`".to_string().as_str(), false, true, false, &col)?
                    let wide = if fi == 0 && w.p.checked_program.heads.has_attribute(w.s, row, names.ALIGN) { f"KS_ALIGNAS({w.layouts.align(ty)}) ".to_string() } else { String.new() }
                    out.write_format(f"    {wide}{fdecl};\n")
                }
            }
            out.push_str("};\n\n")
        }
    }

    out.push_str(fn_decls.as_str())
    out.push_str("#ifdef __cplusplus\n}\n#endif\n\n")
    out.write_format(f"#endif /* {guard} */\n")
    Ok(out)
}
