// `ksc bind FILE.h [-o x.ks] [-I dir] [-D def]`
// Generates a KS binding file from a C header (and its local/`-I` headers, excluding system headers)
// using the embedded Clang AST/macro inspector, verifies all emitted `@c` struct/union layouts
// with KS's own layout engine, demotes incompatible structs to opaque types, and prunes any item
// that fails `ksc check` so binding never fails as a whole.

use base.names
use base.names.Names
use check.decl.casing
use check.decl.heads.Sources
use check.check_program
use check.ty.check_types.Kind
use code.layouts.Layouts
use driver.c_build
use driver.format_code
use driver.format_code.FormatResult
use driver.options
use driver.own_files.OwnFiles
use driver.system.System
use mir.lower_program.Program
use parse.loader
use parse.std_files
use parse.tree.NodeKind

@derive(Clone)
type BindField {
    name: String,
    offset: u32,
    ty: String,
}

@derive(Clone)
type BindRecord {
    name: String,
    is_union: bool,
    size: u32,
    align: u32,
    has_special: bool,
    doc: String,
    fields: List[BindField],
}

@derive(Clone)
type BindOpaque {
    name: String,
    doc: String,
}

@derive(Clone)
type BindEnumVal {
    name: String,
    value: String,
}

@derive(Clone)
type BindEnum {
    name: String,
    int_ty: String,
    doc: String,
    values: List[BindEnumVal],
}

@derive(Clone)
type BindParam {
    name: String,
    ty: String,
}

@derive(Clone)
type BindFn {
    name: String,
    is_variadic: bool,
    ret_nonnull: bool,
    ret: String,
    doc: String,
    params: List[BindParam],
}

@derive(Clone)
type BindGlobal {
    name: String,
    ty: String,
    doc: String,
}

@derive(Clone)
type BindSkip {
    line: String,
    kind: String,
    name: String,
    reason: String,
}

@derive(Clone)
type EmittedItem {
    start: usize,
    end: usize,
    kind: String,
    name: String,
}

type TypeEnv {
    // All declared record names (complete + opaque) usable behind pointers.
    records: Set[String],
    // Records that are opaque (cannot be passed/returned by value or embedded by value).
    opaques: Set[String],
    uses_clong: bool,
    uses_culong: bool,
    uses_cchar: bool,
}

fn escape_ks_str(s: Str) -> String {
    var out = String.new()
    for b in s.as_bytes() {
        if b == 92 { out.push_str("\\\\") } else if b == 34 { out.push_str("\\\"") } else { out.push(b.to_char()) }
    }
    out
}

fn is_power_of_two(n: u32) -> bool { n > 0 && (n & (n - 1)) == 0 }

// Picks a KS integer type that safely holds `val` (matching `hint_c_ty` when it fits).
fn pick_int_type(hint_c_ty: Str, val: Str) -> Str {
    let is_neg = val.starts_with("-")
    if is_neg {
        match val.try_parse_i64() {
            Some(v) => {
                if (hint_c_ty == "i8" || hint_c_ty == "c_char") && v >= -128 && v <= 127 { return "i8" }
                if hint_c_ty == "i16" && v >= -32768 && v <= 32767 { return "i16" }
                if v >= -2147483648 && v <= 2147483647 && hint_c_ty != "i64" && hint_c_ty != "isize" { return "i32" }
                return "i64"
            }
            None => return "i64",
        }
    }
    match val.try_parse_u64() {
        Some(v) => {
            if hint_c_ty == "u8" && v <= 255 { return "u8" }
            if hint_c_ty == "u16" && v <= 65535 { return "u16" }
            if hint_c_ty == "u32" && v <= 4294967295 { return "u32" }
            if hint_c_ty == "u64" || hint_c_ty == "usize" { return "u64" }
            if hint_c_ty == "i64" || hint_c_ty == "isize" {
                return if v <= 9223372036854775807 { "i64" } else { "u64" }
            }
            if v <= 2147483647 { return "i32" }
            if v <= 4294967295 { return "u32" }
            if v <= 9223372036854775807 { return "i64" }
            "u64"
        }
        None => "i64",
    }
}

// Checks against the compiler's own lexer keyword table (`names.LAST_RESERVED`) so nothing is ever missed (e.g. `mod`, `type`, `in`).
fn is_ks_keyword(name: Str) -> bool {
    if name.is_empty() { return true }
    if name == "Self" || name == "self" { return true }
    var all = Names.new()
    let (id, _) = all.intern(name.as_bytes(), 0)
    id <= names.LAST_RESERVED
}

// Also avoid shadowing built-in KS prelude types (`Option`, `List`, `Array`, `Ptr`, `Str`, `String`, `Result`, etc.).
fn is_reserved_type_name(name: Str) -> bool {
    if is_ks_keyword(name) { return true }
    let prelude = [
        "i8", "i16", "i32", "i64", "i128", "isize",
        "u8", "u16", "u32", "u64", "u128", "usize",
        "f32", "f64", "bool", "char", "Str", "String", "Bytes",
        "Option", "Result", "List", "Array", "Slice", "SliceMut", "Ptr", "Box", "Map", "Set",
        "CLong", "CULong", "CChar",
    ]
    prelude[..].contains(name)
}

fn safe_ident(name: Str) -> String {
    if name.is_empty() { return "_arg".to_string() }
    if is_ks_keyword(name) { f"{name}_".to_string() } else { name.to_string() }
}

fn safe_type_ident(name: Str) -> String {
    if name.is_empty() { return "_anon".to_string() }
    if is_reserved_type_name(name) { f"{name}_".to_string() } else { name.to_string() }
}

fn emit_doc(doc: Str, inout out: String) {
    if doc.is_empty() { return }
    let unesc = doc.replaced("\\n", "\n")
    for raw in unesc.lines() {
        var line = raw.trim()
        if line.starts_with("/**") { line = line[checked 3..].trim() }
        if line.starts_with("/*") { line = line[checked 2..].trim() }
        if line.ends_with("*/") { line = line[checked ..line.byte_len() - 2].trim() }
        if line.starts_with("///") { line = line[checked 3..].trim() } else if line.starts_with("//") { line = line[checked 2..].trim() } else if line.starts_with("*") { line = line[checked 1..].trim() }
        if !line.is_empty() {
            out.write_format(f"/// {line}\n")
        }
    }
}

fn split_top_level(s: Str) -> List[String] {
    var out = List[String].new()
    if s.is_empty() { return out }
    var cur = String.new()
    var depth = 0i32
    for b in s.as_bytes() {
        if b == 40 { depth += 1 } else if b == 41 { depth -= 1 }
        if b == 44 && depth == 0 {
            out.push(cur.clone())
            cur.clear()
        } else {
            cur.push(b.to_char())
        }
    }
    if !cur.is_empty() { out.push(move cur) }
    out
}

// Converts a `cc-inspect` type descriptor to KS type syntax.
// Returns `Err(reason)` if the type cannot be translated (e.g. `va_list`, `long double`, opaque by value).
fn map_type(desc: Str, is_return: bool, ret_nonnull: bool, inout env: TypeEnv) -> Result[String, String] {
    if desc.starts_with("unsupported:") {
        return Err(desc[checked 12..].to_string())
    }
    if desc == "void" { return Ok("()".to_string()) }
    if desc == "bool" { return Ok("bool".to_string()) }
    if desc == "i8" || desc == "i16" || desc == "i32" || desc == "i64" || desc == "isize" { return Ok(desc.to_string()) }
    if desc == "u8" || desc == "u16" || desc == "u32" || desc == "u64" || desc == "usize" { return Ok(desc.to_string()) }
    if desc == "f32" || desc == "f64" { return Ok(desc.to_string()) }
    if desc == "c_char" {
        env.uses_cchar = true
        return Ok("CChar".to_string())
    }
    if desc == "long" || desc == "c_long" {
        env.uses_clong = true
        return Ok("CLong".to_string())
    }
    if desc == "ulong" || desc == "c_ulong" {
        env.uses_culong = true
        return Ok("CULong".to_string())
    }
    if desc.starts_with("enum:") {
        let rest = desc[checked 5..]
        match rest.split_once(":") {
            Some((_, int_ty)) => return map_type(int_ty, false, false, &env),
            None => return Ok("i32".to_string()),
        }
    }
    if desc.starts_with("struct:") || desc.starts_with("union:") {
        let name = match desc.split_once(":") {
            Some((_, n)) => n.to_string(),
            None => return Err(f"anonymous record `{desc}`".to_string()),
        }
        if env.opaques.contains(name) {
            return Err(f"opaque type `{name}` used by value".to_string())
        }
        if env.records.contains(name) { return Ok(safe_type_ident(name.as_str())) }
        return Err(f"by-value external type `{name}`".to_string())
    }
    if desc.starts_with("arr:") || desc.starts_with("array:") {
        let rest = if desc.starts_with("arr:") { desc[checked 4..] } else { desc[checked 6..] }
        let (cnt, elem_desc) = match rest.split_once(":") {
            Some(p) => p,
            None => return Err(f"malformed array `{desc}`".to_string()),
        }
        if cnt == "0" { return Err("zero-length array".to_string()) }
        let elem = map_type(elem_desc, false, false, &env)?
        return Ok(f"Array[{elem}, {cnt}]".to_string())
    }
    if desc.starts_with("fn:") || desc.starts_with("fnptr:") {
        var rest = if desc.starts_with("fn:") { desc[checked 3..] } else { desc[checked 6..] }
        if desc.starts_with("fn:") {
            let (is_var, after_var) = match rest.split_once(":") {
                Some(p) => p,
                None => return Err(f"malformed function pointer `{desc}`".to_string()),
            }
            if is_var == "1" { return Err("variadic function pointer".to_string()) }
            rest = after_var
        }
        let bs = rest.as_bytes()
        if bs.is_empty() || bs[checked bs.len() - 1] != 41 {
            return Err(f"malformed function pointer `{desc}`".to_string())
        }
        var depth = 0i32
        var open_at = 0usize
        var found_open = false
        var pos = bs.len()
        while pos > 0 {
            pos -= 1
            let b = bs[checked pos]
            if b == 41 { depth += 1 } else if b == 40 {
                depth -= 1
                if depth == 0 {
                    open_at = pos
                    found_open = true
                    break
                }
            }
        }
        if !found_open { return Err(f"malformed function pointer `{desc}`".to_string()) }
        let ret_part = rest[checked ..open_at]
        let params_part = rest[checked open_at + 1..bs.len() - 1]
        let ks_ret = map_type(ret_part, true, false, &env)?
        var ks_params = String.new()
        let parts = split_top_level(params_part)
        for (i, p) in parts.iter().enumerate() {
            if p.as_str() == "..." { return Err("variadic function pointer".to_string()) }
            if i > 0 { ks_params.push_str(", ") }
            let pt = map_type(p.as_str(), false, false, &env)?
            ks_params.push_str(pt.as_str())
        }
        let fn_ty = f"extern \"C\" fn({ks_params}) -> {ks_ret}".to_string()
        if is_return && ret_nonnull { return Ok(fn_ty) }
        return Ok(f"Option[{fn_ty}]".to_string())
    }
    if desc.starts_with("ptr:") {
        let inner = desc[checked 4..]
        if inner.starts_with("fn:") || inner.starts_with("fnptr:") {
            return map_type(inner, is_return, ret_nonnull, &env)
        }
        let pointee = if inner == "void" || inner == "c_char" {
            "u8".to_string()
        } else if inner.starts_with("struct:") || inner.starts_with("union:") {
            let name = match inner.split_once(":") {
                Some((_, n)) => n.to_string(),
                None => "u8".to_string(),
            }
            if env.records.contains(name) { safe_type_ident(name.as_str()) } else { "u8".to_string() }
        } else {
            match map_type(inner, false, false, &env) {
                Ok(t) => t,
                Err(_) => "u8".to_string(),
            }
        }
        let ptr_ty = f"*{pointee}".to_string()
        if is_return && !ret_nonnull { return Ok(f"Option[{ptr_ty}]".to_string()) }
        return Ok(ptr_ty)
    }
    Err(f"unsupported type `{desc}`".to_string())
}

type RenderResult {
    text: String,
    emitted_records: Set[String],
    items: List[EmittedItem],
    skips: List[BindSkip],
}

fn render_bindings(
    header: Str,
    opaques: List[BindOpaque],
    records: List[BindRecord],
    enums: List[BindEnum],
    fns: List[BindFn],
    globals: List[BindGlobal],
    macro_ints: List[(String, String, String)],
    macro_floats: List[(String, String, String)],
    macro_ptrs: List[(String, String, String)],
    macro_strs: List[(String, String)],
    base_skips: List[BindSkip],
    forced_opaque: Set[String],
    dropped_items: Set[String],
    extra_skips: List[BindSkip],
) -> RenderResult {
    var skips = base_skips.clone()
    for s in extra_skips { skips.push(s.clone()) }

    // Determine which records are complete vs opaque. Every struct that cannot be translated
    // becomes an opaque type so pointers `*T` stay typed instead of becoming `*u8` or unknown.
    var env = TypeEnv(records: Set.new(), opaques: Set.new(), uses_clong: false, uses_culong: false, uses_cchar: false)
    var complete_names = Set[String].new()
    var rec_opaque_reasons = Map[String, String].new()
    for rec in records {
        let _ = env.records.insert(rec.name.clone())
        if rec.has_special || forced_opaque.contains(rec.name) {
            let _ = env.opaques.insert(rec.name.clone())
            if rec.has_special && !forced_opaque.contains(rec.name) {
                let _ = rec_opaque_reasons.insert(rec.name.clone(), "bit fields, packed layout, or flexible array member (emitted as opaque)".to_string())
            }
        } else {
            let _ = complete_names.insert(rec.name.clone())
        }
    }
    for op in opaques {
        let _ = env.records.insert(op.name.clone())
        if !complete_names.contains(op.name) {
            let _ = env.opaques.insert(op.name.clone())
        }
    }
    // Fixed-point check: if a complete struct embeds an opaque/unsupported field by value, demote it to opaque too.
    var changed_opaque = true
    while changed_opaque {
        changed_opaque = false
        for rec in records {
            if env.opaques.contains(rec.name) { continue }
            for f in rec.fields {
                match map_type(f.ty.as_str(), false, false, &env) {
                    Ok(_) => {}
                    Err(why) => {
                        let _ = env.opaques.insert(rec.name.clone())
                        let _ = complete_names.remove(rec.name)
                        let _ = rec_opaque_reasons.insert(rec.name.clone(), f"field `{f.name}`: {why} (emitted as opaque)".to_string())
                        changed_opaque = true
                        break
                    }
                }
            }
        }
    }
    env.uses_clong = false
    env.uses_culong = false
    env.uses_cchar = false

    // Reserve header prefix space; we'll build `body` and then prepend imports so item offsets stay exact.
    var body = String.new()
    var items = List[EmittedItem].new()
    var emitted_records = Set[String].new()
    var emitted_type_names = Set[String].new()
    var seen_consts = Set[String].new()

    // 1. Opaque types (excluding any that have a complete definition).
    for op in opaques {
        if complete_names.contains(op.name) { continue }
        let oname = safe_type_ident(op.name.as_str())
        if emitted_type_names.contains(oname) { continue }
        let _ = emitted_type_names.insert(oname.clone())
        let start = body.byte_len()
        emit_doc(op.doc.as_str(), &body)
        body.write_format(f"@c\npub type {oname} {{\n    _private: u8,\n}}\n\n")
        items.push(EmittedItem(start: start, end: body.byte_len(), kind: "opaque".to_string(), name: op.name.clone()))
    }

    // 2. Complete `@c` structs/unions, and demoted opaque types.
    for rec in records {
        let rname = safe_type_ident(rec.name.as_str())
        if emitted_type_names.contains(rname) { continue }
        let _ = emitted_type_names.insert(rname.clone())
        if env.opaques.contains(rec.name) {
            match rec_opaque_reasons.get(rec.name) {
                Some(why) => skips.push(BindSkip(line: "0".to_string(), kind: "opaque".to_string(), name: rec.name.clone(), reason: why.clone())),
                None => {}
            }
            let start = body.byte_len()
            emit_doc(rec.doc.as_str(), &body)
            body.write_format(f"@c\npub type {rname} {{\n    _private: u8,\n}}\n\n")
            items.push(EmittedItem(start: start, end: body.byte_len(), kind: "opaque".to_string(), name: rec.name.clone()))
            continue
        }
        var rec_text = String.new()
        var field_names = Set[String].new()
        for (fi, f) in rec.fields.iter().enumerate() {
            let kt = map_type(f.ty.as_str(), false, false, &env).unwrap_or("u8".to_string())
            var fname = safe_ident(f.name.as_str())
            if field_names.contains(fname) { fname = f"{fname}_{fi}".to_string() }
            let _ = field_names.insert(fname.clone())
            rec_text.write_format(f"    pub {fname}: {kt},\n")
        }
        let _ = emitted_records.insert(rec.name.clone())
        let start = body.byte_len()
        emit_doc(rec.doc.as_str(), &body)
        body.push_str("@c\n")
        if rec.is_union { body.push_str("@union\n") }
        if rec.align > 8 && rec.align <= 4096 && is_power_of_two(rec.align) {
            body.write_format(f"@align({rec.align})\n")
        }
        body.write_format(f"pub type {rname} {{\n")
        if rec.fields.is_empty() {
            body.push_str("    _empty: u8,\n")
        } else {
            body.push_str(rec_text.as_str())
        }
        body.push_str("}\n\n")
        items.push(EmittedItem(start: start, end: body.byte_len(), kind: "struct".to_string(), name: rec.name.clone()))
    }

    // 3. Enums as `@c` constants.
    for en in enums {
        emit_doc(en.doc.as_str(), &body)
        for v in en.values {
            let cname = safe_ident(v.name.as_str())
            if seen_consts.contains(cname) || dropped_items.contains(f"const:{v.name}".to_string()) { continue }
            let _ = seen_consts.insert(cname.clone())
            let ty = pick_int_type(en.int_ty.as_str(), v.value.as_str())
            let start = body.byte_len()
            body.write_format(f"@c\npub comptime let {cname}: {ty} = {v.value}\n")
            items.push(EmittedItem(start: start, end: body.byte_len(), kind: "const".to_string(), name: v.name.clone()))
        }
        if !en.values.is_empty() { body.push('\n') }
    }

    // 4. Integer, float, string, and pointer-cast macros as `@c` constants / helper functions.
    var had_macro = false
    for m in macro_ints {
        let cname = safe_ident(m.0.as_str())
        if seen_consts.contains(cname) || dropped_items.contains(f"const:{m.0}".to_string()) { continue }
        let _ = seen_consts.insert(cname.clone())
        let ty = pick_int_type(m.1.as_str(), m.2.as_str())
        let start = body.byte_len()
        body.write_format(f"@c\npub comptime let {cname}: {ty} = {m.2}\n")
        items.push(EmittedItem(start: start, end: body.byte_len(), kind: "const".to_string(), name: m.0.clone()))
        had_macro = true
    }
    for m in macro_floats {
        let cname = safe_ident(m.0.as_str())
        if seen_consts.contains(cname) || dropped_items.contains(f"const:{m.0}".to_string()) { continue }
        let _ = seen_consts.insert(cname.clone())
        let ty = if m.1.as_str() == "f32" { "f32" } else { "f64" }
        let start = body.byte_len()
        body.write_format(f"@c\npub comptime let {cname}: {ty} = {m.2}\n")
        items.push(EmittedItem(start: start, end: body.byte_len(), kind: "const".to_string(), name: m.0.clone()))
        had_macro = true
    }
    for m in macro_strs {
        let cname = safe_ident(m.0.as_str())
        if seen_consts.contains(cname) || dropped_items.contains(f"const:{m.0}".to_string()) { continue }
        let _ = seen_consts.insert(cname.clone())
        let esc = escape_ks_str(m.1.as_str())
        let start = body.byte_len()
        body.write_format(f"@c\npub comptime let {cname}: Str = \"{esc}\"\n")
        items.push(EmittedItem(start: start, end: body.byte_len(), kind: "const".to_string(), name: m.0.clone()))
        had_macro = true
    }
    for m in macro_ptrs {
        let fn_name = safe_ident(m.0.lowercased().as_str())
        if seen_consts.contains(fn_name) || dropped_items.contains(f"macro_ptr:{m.0}".to_string()) { continue }
        let _ = seen_consts.insert(fn_name.clone())
        match map_type(m.1.as_str(), true, false, &env) {
            Ok(kt) => {
                let start = body.byte_len()
                body.write_format(f"// C pointer macro `{m.0}`\n")
                if m.2.as_str() == "0" && kt.starts_with("Option[") {
                    body.write_format(f"pub fn {fn_name}() -> {kt} {{ None }}\n")
                } else {
                    body.write_format(f"pub fn {fn_name}() -> {kt} {{\n    var addr: usize = {m.2}usize\n    unsafe {{ ptr_of(&addr).cast[{kt}]().read() }}\n}}\n")
                }
                items.push(EmittedItem(start: start, end: body.byte_len(), kind: "macro_ptr".to_string(), name: m.0.clone()))
                had_macro = true
            }
            Err(why) => {
                skips.push(BindSkip(line: "0".to_string(), kind: "macro_ptr".to_string(), name: m.0.clone(), reason: why))
            }
        }
    }
    if had_macro { body.push('\n') }

    // 5. Global variables (using `@name("...")` if C name is a KS keyword).
    var seen_globals = Set[String].new()
    for g in globals {
        if dropped_items.contains(f"global:{g.name}".to_string()) { continue }
        let gname = safe_ident(g.name.as_str())
        if seen_globals.contains(gname) || seen_consts.contains(gname) { continue }
        let _ = seen_globals.insert(gname.clone())
        match map_type(g.ty.as_str(), false, false, &env) {
            Ok(kt) => {
                let start = body.byte_len()
                emit_doc(g.doc.as_str(), &body)
                if gname != g.name { body.write_format(f"@name(\"{g.name}\")\n") }
                body.write_format(f"pub extern \"C\" let {gname}: {kt}\n")
                items.push(EmittedItem(start: start, end: body.byte_len(), kind: "global".to_string(), name: g.name.clone()))
            }
            Err(why) => {
                skips.push(BindSkip(line: "0".to_string(), kind: "global".to_string(), name: g.name.clone(), reason: why))
            }
        }
    }
    if !globals.is_empty() { body.push('\n') }

    // 6. Functions (using `@name("...")` if C name is a KS keyword).
    var seen_fn_ks = Set[String].new()
    for f in fns {
        if dropped_items.contains(f"fn:{f.name}".to_string()) { continue }
        let fname = safe_ident(f.name.as_str())
        if seen_fn_ks.contains(fname) { continue }
        if seen_consts.contains(fname) || seen_globals.contains(fname) {
            skips.push(BindSkip(line: "0".to_string(), kind: "fn".to_string(), name: f.name.clone(), reason: "a constant or global has the same name".to_string()))
            continue
        }
        var ok = true
        var fail_reason = String.new()
        let ret_ks = match map_type(f.ret.as_str(), true, f.ret_nonnull, &env) {
            Ok(t) => t,
            Err(why) => {
                ok = false
                fail_reason = f"return type: {why}".to_string()
                String.new()
            }
        }
        var params_str = String.new()
        var pnames = Set[String].new()
        if ok {
            for (pi, p) in f.params.iter().enumerate() {
                match map_type(p.ty.as_str(), false, false, &env) {
                    Ok(pt) => {
                        if pi > 0 { params_str.push_str(", ") }
                        var pn = safe_ident(p.name.as_str())
                        if pnames.contains(pn) { pn = f"{pn}_{pi}".to_string() }
                        let _ = pnames.insert(pn.clone())
                        params_str.write_format(f"{pn}: {pt}")
                    }
                    Err(why) => {
                        ok = false
                        fail_reason = f"parameter `{p.name}`: {why}".to_string()
                        break
                    }
                }
            }
        }
        if !ok {
            skips.push(BindSkip(line: "0".to_string(), kind: "fn".to_string(), name: f.name.clone(), reason: fail_reason))
            continue
        }
        let _ = seen_fn_ks.insert(fname.clone())
        if f.is_variadic {
            if !f.params.is_empty() { params_str.push_str(", ") }
            params_str.push_str("...")
        }
        let start = body.byte_len()
        emit_doc(f.doc.as_str(), &body)
        if fname != f.name { body.write_format(f"@name(\"{f.name}\")\n") }
        if ret_ks.as_str() == "()" {
            body.write_format(f"pub extern \"C\" fn {fname}({params_str}) -> ()\n")
        } else {
            body.write_format(f"pub extern \"C\" fn {fname}({params_str}) -> {ret_ks}\n")
        }
        items.push(EmittedItem(start: start, end: body.byte_len(), kind: "fn".to_string(), name: f.name.clone()))
    }

    var prefix = f"// Generated by `ksc bind` from `{header}`.\n".to_string()
    if env.uses_clong { prefix.push_str("use std.ffi.CLong\n") }
    if env.uses_culong { prefix.push_str("use std.ffi.CULong\n") }
    if env.uses_cchar { prefix.push_str("use std.ffi.CChar\n") }
    prefix.push('\n')

    let shift = prefix.byte_len()
    for idx in 0..items.len() {
        items[checked idx].start += shift
        items[checked idx].end += shift
    }
    prefix.push_str(body.as_str())
    RenderResult(text: prefix, emitted_records: emitted_records, items: items, skips: skips)
}

// Runs KS's own parser, type checker, casing check, and `Layouts` check on the rendered bindings.
// Returns `true` if everything compiled and matched layouts; otherwise records offending items in
// `forced_opaque` / `dropped_items` / `extra_skips` so the caller can re-render cleanly.
fn check_and_prune[S: System + Sync](
    os: S,
    io: BlockingIo,
    own: OwnFiles,
    rendered: RenderResult,
    records: List[BindRecord],
    inout forced_opaque: Set[String],
    inout dropped_items: Set[String],
    inout extra_skips: List[BindSkip],
) -> bool {
    var all = Names.new()
    let std = std_files.parsed(own.std(), os.kind().platform().system, &all, fn(name: Str) -> String => own.find(f"std/{name}".to_string().as_str()).unwrap())
    var changed = Map[String, String].new()
    let virtual_path = "__ks_bind_check.ks".to_string()
    let _ = changed.insert(virtual_path.clone(), rendered.text.clone())
    var before = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
    let loaded = loader.load_with(io, virtual_path.as_str(), List.new(), List.new(), changed, &before, &all).0

    var pruned = false
    if !loaded.errors.is_empty() {
        for err in loaded.errors {
            let pos = err.report.span.start.to_usize()
            for it in rendered.items {
                if pos >= it.start && pos < it.end {
                    if it.kind.as_str() == "struct" {
                        if forced_opaque.insert(it.name.clone()) {
                            extra_skips.push(BindSkip(line: "0".to_string(), kind: "opaque".to_string(), name: it.name.clone(), reason: f"parse error: {err.report.message} (emitted as opaque)".to_string()))
                            pruned = true
                        }
                    } else if dropped_items.insert(f"{it.kind}:{it.name}".to_string()) {
                        extra_skips.push(BindSkip(line: "0".to_string(), kind: it.kind.clone(), name: it.name.clone(), reason: f"parse error: {err.report.message}".to_string()))
                        pruned = true
                    }
                    break
                }
            }
        }
        return !pruned
    }

    let s = Sources(std: std, program: loaded)
    let checked_prog = check_program.check_program(s, all)
    let casing_errs = casing.reports(s, all)

    if !checked_prog.reports.is_empty() || !casing_errs.is_empty() {
        for rep in checked_prog.reports {
            let pos = rep.1.span.start.to_usize()
            for it in rendered.items {
                if pos >= it.start && pos < it.end {
                    if it.kind.as_str() == "struct" {
                        if forced_opaque.insert(it.name.clone()) {
                            extra_skips.push(BindSkip(line: "0".to_string(), kind: "opaque".to_string(), name: it.name.clone(), reason: f"check error: {rep.1.message} (emitted as opaque)".to_string()))
                            pruned = true
                        }
                    } else if dropped_items.insert(f"{it.kind}:{it.name}".to_string()) {
                        extra_skips.push(BindSkip(line: "0".to_string(), kind: it.kind.clone(), name: it.name.clone(), reason: f"check error: {rep.1.message}".to_string()))
                        pruned = true
                    }
                    break
                }
            }
        }
        for rep in casing_errs {
            let pos = rep.1.span.start.to_usize()
            for it in rendered.items {
                if pos >= it.start && pos < it.end {
                    if it.kind.as_str() != "struct" && dropped_items.insert(f"{it.kind}:{it.name}".to_string()) {
                        extra_skips.push(BindSkip(line: "0".to_string(), kind: it.kind.clone(), name: it.name.clone(), reason: f"naming error: {rep.1.message}".to_string()))
                        pruned = true
                    }
                    break
                }
            }
        }
        return !pruned
    }

    if rendered.emitted_records.is_empty() { return true }
    let p = Program.of(move checked_prog, s)
    let lays = Layouts.of(p, s)
    var type_by_name = Map[String, u32].new()
    for ti in 0..p.checked_program.heads.pool.len() {
        let item = p.checked_program.heads.pool.item(ti.wrapping_to_u32())
        if item.kind == Kind.Declared {
            let row = item.row()
            let r = p.checked_program.heads.decls.rows[checked row]
            if r.kind == NodeKind.Type {
                let n = all.name(r.name).to_string()
                let _ = type_by_name.insert(move n, ti.wrapping_to_u32())
            }
        }
    }
    for rec in records {
        if !rendered.emitted_records.contains(rec.name) { continue }
        let ks_name = safe_type_ident(rec.name.as_str())
        let ty = match type_by_name.get(ks_name) {
            Some(t) => t,
            None => continue,
        }
        let ksize = lays.size(ty)
        let kalign = lays.align(ty)
        var bad = String.new()
        if ksize != rec.size || kalign != rec.align {
            bad = f"layout mismatch: KS size={ksize} align={kalign}, C size={rec.size} align={rec.align} (emitted as opaque)".to_string()
        } else if !rec.is_union {
            for (fi, f) in rec.fields.iter().enumerate() {
                let koff = lays.offset(p, ty, fi.wrapping_to_u32())
                if koff != f.offset {
                    bad = f"field `{f.name}` offset mismatch: KS={koff}, C={f.offset} (emitted as opaque)".to_string()
                    break
                }
            }
        }
        if !bad.is_empty() && forced_opaque.insert(rec.name.clone()) {
            extra_skips.push(BindSkip(line: "0".to_string(), kind: "opaque".to_string(), name: rec.name.clone(), reason: bad))
            pruned = true
        }
    }
    !pruned
}

// `ksc bind FILE.h [-o x.ks] [-I dir] [-D def]`
pub fn run[S: System + Sync](os: S, io: BlockingIo, args: List[String]) -> Result[(), String] {
    var header = String.new()
    var out_path = String.new()
    var inc_dirs = List[String].new()
    var defines = List[String].new()
    var i = 2usize
    while i < args.len() {
        let arg = args[i].as_str()
        if arg == "-o" {
            i += 1
            if i >= args.len() { return Err("`-o` needs an output path".to_string()) }
            out_path = args[i].clone()
        } else if arg.starts_with("-I") {
            if arg == "-I" {
                i += 1
                if i >= args.len() { return Err("`-I` needs an include directory".to_string()) }
                inc_dirs.push(args[i].clone())
            } else {
                inc_dirs.push(arg[checked 2..].to_string())
            }
        } else if arg.starts_with("-D") {
            if arg == "-D" {
                i += 1
                if i >= args.len() { return Err("`-D` needs a macro definition".to_string()) }
                defines.push(args[i].clone())
            } else {
                defines.push(arg[checked 2..].to_string())
            }
        } else if arg.starts_with("-") {
            return Err(options.unknown_flag_msg(arg, ["-o", "-I", "-D", "--help", "-h"][..]))
        } else if header.is_empty() {
            header = arg.to_string()
        } else {
            return Err(f"unexpected extra input `{arg}`".to_string())
        }
        i += 1
    }
    if header.is_empty() {
        return Err("missing header file: `ksc bind FILE.h [-o x.ks] [-I dir] [-D def]`".to_string())
    }

    let own = os.own_path()
    let triple = os.kind().platform().triple
    let sys_incs = c_build.system_include_args(os)
    let tmp_out = os.inside(os.temporary_folder().as_str(), f"ksc_bind_{os.process()}.txt".to_string().as_str())
    var insp_args = List[String].new()
    insp_args.push("cc-inspect".to_string())
    insp_args.push("--ks-out".to_string())
    insp_args.push(tmp_out.clone())
    insp_args.push("-x".to_string())
    insp_args.push("c".to_string())
    insp_args.push("-target".to_string())
    insp_args.push(triple.to_string())
    for a in sys_incs { insp_args.push(a.clone()) }
    for inc in inc_dirs {
        insp_args.push("-I".to_string())
        insp_args.push(inc.clone())
    }
    for d in defines {
        insp_args.push(f"-D{d}".to_string())
    }
    insp_args.push(header.clone())

    let code = os.run(own.as_str(), insp_args)
    let raw = match io.read_file(tmp_out.as_str()) {
        Ok(t) => t,
        Err(_) => String.new(),
    }
    os.remove(tmp_out.as_str())
    match code {
        Some(0) => {}
        _ => return Err(f"parsing C header `{header}` failed".to_string()),
    }

    var opaques = List[BindOpaque].new()
    var records = List[BindRecord].new()
    var enums = List[BindEnum].new()
    var fns = List[BindFn].new()
    var globals = List[BindGlobal].new()
    var macro_ints = List[(String, String, String)].new()
    var macro_floats = List[(String, String, String)].new()
    var macro_ptrs = List[(String, String, String)].new()
    var macro_strs = List[(String, String)].new()
    var base_skips = List[BindSkip].new()

    var seen_fns = Set[String].new()
    var cur_rec_idx: Option[usize] = None
    var cur_enum_idx: Option[usize] = None
    var cur_fn_idx: Option[usize] = None

    for raw_line in raw.lines() {
        let line = raw_line.strip_suffix("\r").unwrap_or(raw_line)
        if line.is_empty() { continue }
        var cols = List[Str].new()
        for part in line.split("\t") { cols.push(part) }
        if cols.is_empty() { continue }
        let tag = cols[checked 0]
        if tag == "OPAQUE" && cols.len() >= 4 {
            cur_rec_idx = None
            cur_enum_idx = None
            cur_fn_idx = None
            if cols[checked 2] == "1" {
                opaques.push(BindOpaque(name: cols[checked 1].to_string(), doc: cols[checked 3].to_string()))
            }
        } else if tag == "STRUCT" && cols.len() >= 8 {
            cur_enum_idx = None
            cur_fn_idx = None
            if cols[checked 5] == "1" {
                let idx = records.len()
                records.push(BindRecord(
                    name: cols[checked 1].to_string(),
                    is_union: cols[checked 2] == "1",
                    size: cols[checked 3].try_parse_usize().unwrap_or(0).wrapping_to_u32(),
                    align: cols[checked 4].try_parse_usize().unwrap_or(1).wrapping_to_u32(),
                    has_special: cols[checked 6] == "1",
                    doc: cols[checked 7].to_string(),
                    fields: List.new(),
                ))
                cur_rec_idx = Some(idx)
            } else {
                cur_rec_idx = None
            }
        } else if tag == "FIELD" && cols.len() >= 6 {
            match cur_rec_idx {
                Some(idx) => {
                    records[checked idx].fields.push(BindField(
                        name: cols[checked 2].to_string(),
                        offset: cols[checked 3].try_parse_usize().unwrap_or(0).wrapping_to_u32(),
                        ty: cols[checked 5].to_string(),
                    ))
                }
                None => {}
            }
        } else if tag == "ENUM" && cols.len() >= 5 {
            cur_rec_idx = None
            cur_fn_idx = None
            if cols[checked 3] == "1" {
                let idx = enums.len()
                enums.push(BindEnum(
                    name: cols[checked 1].to_string(),
                    int_ty: cols[checked 2].to_string(),
                    doc: cols[checked 4].to_string(),
                    values: List.new(),
                ))
                cur_enum_idx = Some(idx)
            } else {
                cur_enum_idx = None
            }
        } else if tag == "ENUM_VAL" && cols.len() >= 4 {
            match cur_enum_idx {
                Some(idx) => {
                    enums[checked idx].values.push(BindEnumVal(name: cols[checked 2].to_string(), value: cols[checked 3].to_string()))
                }
                None => {}
            }
        } else if tag == "FN" && cols.len() >= 8 {
            cur_rec_idx = None
            cur_enum_idx = None
            let name = cols[checked 1].to_string()
            if cols[checked 4] == "1" && !seen_fns.contains(name) {
                let _ = seen_fns.insert(name.clone())
                let idx = fns.len()
                fns.push(BindFn(
                    name: name,
                    is_variadic: cols[checked 2] == "1",
                    ret_nonnull: cols[checked 5] == "1",
                    ret: cols[checked 6].to_string(),
                    doc: cols[checked 7].to_string(),
                    params: List.new(),
                ))
                cur_fn_idx = Some(idx)
            } else {
                cur_fn_idx = None
            }
        } else if tag == "PARAM" && cols.len() >= 4 {
            match cur_fn_idx {
                Some(idx) => {
                    fns[checked idx].params.push(BindParam(name: cols[checked 2].to_string(), ty: cols[checked 3].to_string()))
                }
                None => {}
            }
        } else if tag == "GLOBAL" && cols.len() >= 5 {
            cur_rec_idx = None
            cur_enum_idx = None
            cur_fn_idx = None
            if cols[checked 2] == "1" {
                globals.push(BindGlobal(name: cols[checked 1].to_string(), ty: cols[checked 3].to_string(), doc: cols[checked 4].to_string()))
            }
        } else if tag == "MACRO_INT" && cols.len() >= 3 {
            macro_ints.push((cols[checked 1].to_string(), "i32".to_string(), cols[checked 2].to_string()))
        } else if tag == "MACRO_TYPED_INT" && cols.len() >= 4 {
            macro_ints.push((cols[checked 1].to_string(), cols[checked 2].to_string(), cols[checked 3].to_string()))
        } else if tag == "MACRO_FLOAT" && cols.len() >= 4 {
            macro_floats.push((cols[checked 1].to_string(), cols[checked 2].to_string(), cols[checked 3].to_string()))
        } else if tag == "MACRO_PTR" && cols.len() >= 4 {
            macro_ptrs.push((cols[checked 1].to_string(), cols[checked 2].to_string(), cols[checked 3].to_string()))
        } else if tag == "MACRO_STR" && cols.len() >= 3 {
            macro_strs.push((cols[checked 1].to_string(), cols[checked 2].to_string()))
        } else if tag == "SKIP" && cols.len() >= 5 {
            base_skips.push(BindSkip(
                line: cols[checked 1].to_string(),
                kind: cols[checked 2].to_string(),
                name: cols[checked 3].to_string(),
                reason: cols[checked 4].to_string(),
            ))
        }
    }

    let own_files = OwnFiles.with_std(os, io)?
    var forced_opaque = Set[String].new()
    var dropped_items = Set[String].new()
    var extra_skips = List[BindSkip].new()
    var rendered = render_bindings(
        header.as_str(), opaques, records, enums, fns, globals,
        macro_ints, macro_floats, macro_ptrs, macro_strs, base_skips,
        forced_opaque, dropped_items, extra_skips,
    )
    // Self-healing verification loop: demote layout-mismatched structs to opaque and prune any
    // uncompilable item, listing everything that was changed/dropped.
    for _ in 0..8 {
        if check_and_prune(os, io, own_files, rendered, records, &forced_opaque, &dropped_items, &extra_skips) {
            break
        }
        rendered = render_bindings(
            header.as_str(), opaques, records, enums, fns, globals,
            macro_ints, macro_floats, macro_ptrs, macro_strs, base_skips,
            forced_opaque, dropped_items, extra_skips,
        )
    }

    var out = rendered.text.clone()
    if !rendered.skips.is_empty() {
        out.write_format(f"\n// Untranslated items from `{header}` ({rendered.skips.len()}):\n")
        io.eprintln(f"ksc bind: {rendered.skips.len()} items in `{header}` could not be translated:")
        for sk in rendered.skips {
            let loc = if sk.line.as_str() != "0" { f"line {sk.line}: ".to_string() } else { String.new() }
            let msg = f"{loc}[{sk.kind}] {sk.name}: {sk.reason}".to_string()
            out.write_format(f"// - {msg}\n")
            io.eprintln(f"  - {msg}")
        }
    }

    let final_out = match format_code.format_source(out.as_str()) {
        FormatResult.Ok(formatted) => formatted,
        _ => out,
    }
    if out_path.is_empty() {
        io.print(final_out.as_str())
    } else {
        var slash = 0usize
        for (idx, b) in out_path.as_bytes().iter().enumerate() { if b == 47 || b == 92 { slash = idx } }
        if slash > 0 { os.make_folder(out_path.as_str()[checked ..slash]) }
        if io.write_file(out_path.as_str(), final_out.as_str()).is_err() {
            return Err(f"cannot write `{out_path}`".to_string())
        }
    }
    Ok(())
}
