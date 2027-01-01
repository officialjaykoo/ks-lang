// Compiles C sources declared in `[c]` of packages via the embedded Clang (`ksc cc`),
// caches results by content hash (including all included headers), links small C IR into
// KS's LLVM module for inlining, compiles large C IR to cached object files, and checks
// every KS `extern "C" fn` against matching C definitions in the package.

use base.names
use base.sha256
use check.decl.decls.STD
use check.ty.check_types
use check.ty.check_types.Kind
use code.llvm
use code.target.SystemKind
use code.whole.Whole
use driver.options.Options
use driver.system.System
use parse.tree.NodeKind

// C `.ll` files are merged into KS's LLVM module before optimization passes (smallest first)
// up to `INLINE_TOTAL_LIMIT` bytes total so small C functions inline into KS callers without
// making KS rebuilds slow on large multi-file C libraries (e.g. Lua, zstd).
comptime let INLINE_LIMIT: u64 = 512 * 1024
comptime let INLINE_TOTAL_LIMIT: u64 = 512 * 1024

pub type CBuilt {
    pub inline_ir: List[String],
    pub objects: List[String],
}

// System include arguments for the embedded Clang (`ksc cc`, `ksc cc-inspect`, `ksc bind`).
// Uses bundled `include/clang` (and `include/mingw` on Windows) next to a released `ksc`,
// or falls back to MSYS2/MinGW on Windows and `/usr/lib/llvm-<N>/lib/clang/<N>` on Linux.
pub fn system_include_args[S: System + Sync](os: S) -> List[String] {
    var args = List[String].new()
    let own = os.own_path().replaced("\\", "/")
    var slash = 0usize
    for (i, b) in own.as_bytes().iter().enumerate() { if b == 47 { slash = i } }
    let dir = own.as_str()[checked ..slash]
    let bundled_clang = f"{dir}/include/clang".to_string()
    let bundled_mingw = f"{dir}/include/mingw".to_string()
    if !os.files_in(bundled_clang.as_str()).is_empty() {
        if os.kind() == SystemKind.Windows && !os.files_in(bundled_mingw.as_str()).is_empty() {
            args.push("-nobuiltininc".to_string())
            args.push("-nostdinc".to_string())
            args.push("-isystem".to_string())
            args.push(move bundled_clang)
            args.push("-isystem".to_string())
            args.push(move bundled_mingw)
            return args
        }
        if os.kind() != SystemKind.Windows {
            args.push("-nobuiltininc".to_string())
            args.push("-isystem".to_string())
            args.push(move bundled_clang)
            return args
        }
    }
    let ver = llvm.version()
    let major = match ver.as_str().split_once(".") {
        Some((m, _)) => m.to_string(),
        None => "23".to_string(),
    }
    if os.kind() == SystemKind.Windows {
        let mingw = os.variable("KS_MINGW").unwrap_or("C:/msys64/mingw64".to_string()).replaced("\\", "/")
        let res_dir = f"{mingw}/lib/clang/{major}".to_string()
        let sys_inc = f"{mingw}/include".to_string()
        args.push("-resource-dir".to_string())
        args.push(move res_dir)
        args.push("-isystem".to_string())
        args.push(move sys_inc)
    } else {
        // On Linux, `argv[0]` is `"cc"`, so Clang cannot locate its own resource dir without `-resource-dir`.
        let candidates = [
            f"/usr/lib/llvm-{major}/lib/clang/{major}".to_string(),
            f"/usr/lib/clang/{major}".to_string(),
            f"/usr/lib64/clang/{major}".to_string(),
            f"/usr/local/lib/clang/{major}".to_string(),
        ]
        for cand in candidates[..] {
            if !os.files_in(f"{cand}/include".to_string().as_str()).is_empty() {
                args.push("-resource-dir".to_string())
                args.push(cand.clone())
                break
            }
        }
    }
    args
}

fn c_cache_folder[S: System + Sync](os: S) -> String {
    match os.variable("KSC_CACHE") {
        Some(name) => {
            if name.as_str() != "0" && !name.is_empty() {
                let dir = os.inside(name.as_str(), "c_parts")
                os.make_folder(name.as_str())
                os.make_folder(dir.as_str())
                return dir
            }
        }
        None => match os.cache_folder() {
            Some(base) => {
                let first = os.inside(base.as_str(), "ksc")
                os.make_folder(first.as_str())
                let dir = os.inside(first.as_str(), "c_parts")
                os.make_folder(dir.as_str())
                return dir
            }
            None => {}
        },
    }
    let tmp = os.inside(os.temporary_folder().as_str(), f"ksc_c_{os.process()}".to_string().as_str())
    os.make_folder(tmp.as_str())
    tmp
}

// Normalizes a path by resolving `.` and `..` segments and stripping trailing `/`.
fn norm_path(os_is_win: bool, path: Str) -> String {
    let raw = path.replaced("\\", "/")
    let has_leading = raw.starts_with("/")
    var parts = List[String].new()
    for part in raw.split("/") {
        if part == ".." {
            if !parts.is_empty() { let _ = parts.pop() }
        } else if !part.is_empty() && part != "." {
            parts.push(part.to_string())
        }
    }
    var out = String.new()
    if has_leading { out.push('/') }
    for (i, p) in parts.iter().enumerate() {
        if i > 0 { out.push('/') }
        out.push_str(p.as_str())
    }
    if os_is_win { out.lowercased() } else { out }
}

// Whole-segment path containment: `/a/pkg-other` is NOT under `/a/pkg`.
fn is_under(child: Str, root: Str) -> bool {
    if child == root { return true }
    if root.is_empty() || root == "/" { return child.starts_with("/") }
    child.starts_with(root) && child.byte_len() > root.byte_len() && child.as_bytes()[checked root.byte_len()] == 47
}

// Fast compiler identity (version + binary size + mtime) instead of hashing the entire binary each build.
fn fast_compiler_id[S: System + Sync](os: S, own: Str) -> String {
    let norm = own.replaced("\\", "/")
    var slash = 0usize
    for (i, b) in norm.as_bytes().iter().enumerate() { if b == 47 { slash = i } }
    let dir = if slash == 0 { "." } else { norm.as_str()[checked ..slash] }
    let base = if slash == 0 { norm.as_str() } else { norm.as_str()[checked slash + 1..] }
    for f in os.files_in(dir).into_iter() {
        if f.name.as_str() == base {
            return f"{llvm.version()}:{f.size}:{f.written}".to_string()
        }
    }
    llvm.version()
}

fn join_pkg(folder: Str, rel: Str) -> String {
    if folder.is_empty() { rel.replaced("\\", "/") } else { f"{folder}{rel}".to_string().replaced("\\", "/") }
}

// Parses a Make `.d` file generated by `-MD -MF` and returns all dependency file paths.
fn parse_depfile(text: Str) -> List[String] {
    var out = List[String].new()
    let body = match text.split_once(":") {
        Some((_, rest)) => rest,
        None => return out,
    }
    var cur = String.new()
    let bs = body.as_bytes()
    var i = 0usize
    while i < bs.len() {
        let b = bs[checked i]
        if b == 92 && i + 1 < bs.len() {
            let next = bs[checked i + 1]
            if next == 10 {
                // Line continuation `\<LF>`.
                i += 2
                continue
            } else if next == 13 && i + 2 < bs.len() && bs[checked i + 2] == 10 {
                // Line continuation `\<CRLF>`.
                i += 3
                continue
            } else if next == 32 {
                // Escaped space `\ `.
                cur.push(' ')
                i += 2
                continue
            }
        }
        if b == 32 || b == 9 || b == 10 || b == 13 {
            if !cur.is_empty() {
                out.push(cur.clone())
                cur.clear()
            }
        } else {
            cur.push(b.to_char())
        }
        i += 1
    }
    if !cur.is_empty() { out.push(move cur) }
    out
}

fn check_meta_hit[S: System + Sync](os: S, io: BlockingIo, cache: Str, meta_path: Str) -> Option[String] {
    let text = io.read_file(meta_path).ok()?
    var full_key = String.new()
    for (i, raw_line) in text.lines().enumerate() {
        let line = raw_line.strip_suffix("\r").unwrap_or(raw_line)
        if i == 0 {
            if line.is_empty() { return None }
            full_key = line.to_string()
            continue
        }
        if line.is_empty() { continue }
        let (want_hash, dep_path) = line.split_once("\t")?
        let bytes = io.read_file_bytes(dep_path).ok()?
        if sha256.hex(bytes.as_slice()).as_str() != want_hash { return None }
    }
    if full_key.is_empty() { return None }
    let ll = os.inside(cache, f"{full_key}.ll".to_string().as_str())
    let abi = os.inside(cache, f"{full_key}.abi".to_string().as_str())
    if io.read_file_bytes(ll.as_str()).is_err() || io.read_file_bytes(abi.as_str()).is_err() { return None }
    Some(full_key)
}

fn file_size_bytes(io: BlockingIo, path: Str) -> u64 {
    match io.read_file_bytes(path) {
        Ok(b) => b.len().to_u64(),
        Err(_) => 0,
    }
}

// --- C ABI database parsed from `ksc cc-inspect` ---

@derive(Clone)
type CFieldInfo {
    name: String,
    offset: u32,
    ty: String,
}

@derive(Clone)
type CRecordInfo {
    is_union: bool,
    size: u32,
    align: u32,
    fields: List[CFieldInfo],
}

@derive(Clone)
type CFnInfo {
    name: String,
    ret: String,
    is_variadic: bool,
    params: List[String],
    source: String,
}

type CAbiDb {
    fns: Map[String, CFnInfo],
    records: Map[String, CRecordInfo],
}

fn parse_abi_into(text: Str, source: Str, inout db: CAbiDb) {
    var cur_fn = String.new()
    var cur_rec = String.new()
    for raw_line in text.lines() {
        let line = raw_line.strip_suffix("\r").unwrap_or(raw_line)
        if line.is_empty() { continue }
        var cols = List[Str].new()
        for part in line.split("\t") { cols.push(part) }
        if cols.is_empty() { continue }
        let tag = cols[checked 0]
        if tag == "STRUCT" && cols.len() >= 5 {
            let name = cols[checked 1].to_string()
            let is_union = cols[checked 2] == "1"
            let size = cols[checked 3].try_parse_usize().unwrap_or(0).wrapping_to_u32()
            let align = cols[checked 4].try_parse_usize().unwrap_or(1).wrapping_to_u32()
            cur_rec = name.clone()
            cur_fn.clear()
            let _ = db.records.insert(move name, CRecordInfo(is_union: is_union, size: size, align: align, fields: List.new()))
        } else if tag == "FIELD" && cols.len() >= 6 && !cur_rec.is_empty() {
            match db.records.get(cur_rec) {
                Some(rec_val) => {
                    var rec = rec_val.clone()
                    rec.fields.push(CFieldInfo(
                        name: cols[checked 2].to_string(),
                        offset: cols[checked 3].try_parse_usize().unwrap_or(0).wrapping_to_u32(),
                        ty: cols[checked 5].to_string(),
                    ))
                    let _ = db.records.insert(cur_rec.clone(), move rec)
                }
                None => {}
            }
        } else if tag == "FN" && cols.len() >= 7 {
            let name = cols[checked 1].to_string()
            let is_var = cols[checked 2] == "1"
            let is_def = cols[checked 3] == "1"
            let ret = cols[checked 6].to_string()
            if !is_def && db.fns.contains_key(name) {
                cur_fn.clear()
                cur_rec.clear()
                continue
            }
            cur_fn = name.clone()
            cur_rec.clear()
            let _ = db.fns.insert(name.clone(), CFnInfo(name: name, ret: ret, is_variadic: is_var, params: List.new(), source: source.to_string()))
        } else if tag == "PARAM" && cols.len() >= 4 && !cur_fn.is_empty() {
            match db.fns.get(cur_fn) {
                Some(fn_val) => {
                    var f = fn_val.clone()
                    f.params.push(cols[checked 3].to_string())
                    let _ = db.fns.insert(cur_fn.clone(), move f)
                }
                None => {}
            }
        } else if tag != "FIELD" && tag != "PARAM" {
            cur_fn.clear()
            cur_rec.clear()
        }
    }
}

// Describes a KS type in a human-readable way for ABI mismatch diagnostics.
fn ks_type_desc(w: Whole, ty: u32) -> String {
    if ty == check_types.UNIT { return "()".to_string() }
    if ty == check_types.BOOL { return "bool".to_string() }
    if ty == check_types.I8 { return "i8".to_string() }
    if ty == check_types.I16 { return "i16".to_string() }
    if ty == check_types.I32 { return "i32".to_string() }
    if ty == check_types.I64 { return "i64".to_string() }
    if ty == check_types.ISIZE { return "isize".to_string() }
    if ty == check_types.U8 { return "u8".to_string() }
    if ty == check_types.U16 { return "u16".to_string() }
    if ty == check_types.U32 { return "u32".to_string() }
    if ty == check_types.U64 { return "u64".to_string() }
    if ty == check_types.USIZE { return "usize".to_string() }
    if ty == check_types.F32 { return "f32".to_string() }
    if ty == check_types.F64 { return "f64".to_string() }
    let item = w.item(ty)
    if item.kind == Kind.Ptr { return f"*{ks_type_desc(w, item.a)}".to_string() }
    if item.kind == Kind.CFnType { return "extern \"C\" fn(..)".to_string() }
    if w.p.checked_program.heads.is_c_option_ptr(ty) { return "Option[*..]".to_string() }
    if item.kind == Kind.Declared {
        let name = w.all.name(w.p.checked_program.heads.decls.rows[checked item.row()].name)
        let sz = w.layouts.size(ty)
        let al = w.layouts.align(ty)
        return f"{name} (size={sz}, align={al})".to_string()
    }
    f"type#{ty}".to_string()
}

// Normalizes a C type descriptor from `cc-inspect` to a primitive tag:
// ("void"|"bool"|"i8"|"i16"|"i32"|"i64"|"u8"|"u16"|"u32"|"u64"|"f32"|"f64"|"ptr"|"record:<name>").
fn c_type_tag(c_ty: Str) -> Str {
    if c_ty == "void" || c_ty == "bool" || c_ty == "f32" || c_ty == "f64" { return c_ty }
    if c_ty == "i8" || c_ty == "i16" || c_ty == "i32" || c_ty == "i64" { return c_ty }
    if c_ty == "u8" || c_ty == "u16" || c_ty == "u32" || c_ty == "u64" { return c_ty }
    if c_ty == "usize" { return "u64" }
    if c_ty == "isize" { return "i64" }
    if c_ty == "long" || c_ty == "c_long" { return "i32" } // normalized below by platform
    if c_ty == "ulong" || c_ty == "c_ulong" { return "u32" }
    if c_ty.starts_with("enum:") {
        let rest = c_ty[checked 5..]
        match rest.split_once(":") {
            Some((_, underlying)) => return c_type_tag(underlying),
            None => return "i32",
        }
    }
    if c_ty.starts_with("ptr:") || c_ty.starts_with("fn:") || c_ty.starts_with("fnptr:") || c_ty.starts_with("arr:") || c_ty.starts_with("array:") { return "ptr" }
    if c_ty.starts_with("struct:") || c_ty.starts_with("union:") { return c_ty }
    c_ty
}

fn ks_type_tag(w: Whole, ty: u32) -> String {
    if ty == check_types.UNIT { return "void".to_string() }
    if ty == check_types.BOOL { return "bool".to_string() }
    if ty == check_types.I8 { return "i8".to_string() }
    if ty == check_types.I16 { return "i16".to_string() }
    if ty == check_types.I32 { return "i32".to_string() }
    if ty == check_types.I64 || ty == check_types.ISIZE { return "i64".to_string() }
    if ty == check_types.U8 { return "u8".to_string() }
    if ty == check_types.U16 { return "u16".to_string() }
    if ty == check_types.U32 { return "u32".to_string() }
    if ty == check_types.U64 || ty == check_types.USIZE { return "u64".to_string() }
    if ty == check_types.F32 { return "f32".to_string() }
    if ty == check_types.F64 { return "f64".to_string() }
    let item = w.item(ty)
    if item.kind == Kind.Ptr || item.kind == Kind.CFnType || w.p.checked_program.heads.is_c_option_ptr(ty) { return "ptr".to_string() }
    if item.kind == Kind.Declared {
        let name = w.all.name(w.p.checked_program.heads.decls.rows[checked item.row()].name)
        if name == "CLong" { return if w.options.system == SystemKind.Windows { "i32".to_string() } else { "i64".to_string() } }
        if name == "CULong" { return if w.options.system == SystemKind.Windows { "u32".to_string() } else { "u64".to_string() } }
        if name == "CChar" { return "c_char".to_string() }
        return "record".to_string()
    }
    "other".to_string()
}

fn check_type_match(w: Whole, ks_ty: u32, c_ty: Str, db: CAbiDb, depth: usize) -> Option[String] {
    if depth > 8 { return None }
    let kt = ks_type_tag(w, ks_ty)
    var ct = c_type_tag(c_ty).to_string()
    if c_ty == "long" || c_ty == "c_long" { ct = if w.options.system == SystemKind.Windows { "i32".to_string() } else { "i64".to_string() } }
    if c_ty == "ulong" || c_ty == "c_ulong" { ct = if w.options.system == SystemKind.Windows { "u32".to_string() } else { "u64".to_string() } }
    if c_ty == "c_char" && (kt.as_str() == "c_char" || kt.as_str() == "i8" || kt.as_str() == "u8") { return None }
    if kt.as_str() == "record" {
        if !c_ty.starts_with("struct:") && !c_ty.starts_with("union:") {
            return Some(f"KS has {ks_type_desc(w, ks_ty)}, C has `{c_ty}`".to_string())
        }
        let rec_name = match c_ty.split_once(":") {
            Some((_, n)) => n.to_string(),
            None => return None,
        }
        match db.records.get(rec_name) {
            Some(crec) => {
                let ksize = w.layouts.size(ks_ty)
                let kalign = w.layouts.align(ks_ty)
                let item = w.item(ks_ty)
                let kis_union = w.p.checked_program.heads.has_attribute(w.s, item.row(), names.UNION)
                if ksize != crec.size || kalign != crec.align || kis_union != crec.is_union {
                    return Some(f"struct layout mismatch: KS {ks_type_desc(w, ks_ty)}, C `{c_ty}` (size={crec.size}, align={crec.align})".to_string())
                }
                let kfields = w.p.known.fields(ks_ty)
                if kfields.len() != crec.fields.len() {
                    return Some(f"struct field count mismatch: KS has {kfields.len()} fields, C `{c_ty}` has {crec.fields.len()} fields".to_string())
                }
                for (fi, kft) in kfields.iter().enumerate() {
                    let koff = if kis_union { 0u32 } else { w.layouts.offset(w.p, ks_ty, fi.wrapping_to_u32()) }
                    let cf = crec.fields[checked fi].clone()
                    if koff != cf.offset {
                        return Some(f"field {fi} (`{cf.name}`) offset mismatch: KS offset {koff}, C offset {cf.offset}".to_string())
                    }
                    match check_type_match(w, kft, cf.ty.as_str(), db, depth + 1) {
                        Some(why) => return Some(f"field {fi} (`{cf.name}`): {why}".to_string()),
                        None => {}
                    }
                }
                return None
            }
            None => return None,
        }
    }
    if kt == ct { return None }
    // Allow KS `u8`/`i8` to match C `bool`? No, keep strict: kind, width, sign must match.
    Some(f"KS has `{ks_type_desc(w, ks_ty)}`, C has `{c_ty}`".to_string())
}

fn check_extern_abi(w: Whole, db: CAbiDb) -> Result[(), String] {
    if db.fns.is_empty() { return Ok(()) }
    for row in w.p.checked_program.heads.decls.rows.ids() {
        let of = w.p.checked_program.heads.decls.rows[checked row]
        if of.kind != NodeKind.ExternFn { continue }
        let module = w.p.checked_program.heads.decls.module(of)
        if module == STD { continue }
        let name = if w.p.checked_program.heads.has_attribute(w.s, row, names.NAME) {
            w.name_in(row, names.NAME)
        } else {
            w.all.name(of.name).to_string()
        }
        let cfn = match db.fns.get(name) {
            Some(found) => found.clone(),
            None => continue,
        }
        let spot = w.p.checked_program.heads.spot(w.s, row)
        let ks_var = w.s.file(spot.which).tree.number(spot.part, spot.decl.b) & 0x4000_0000 != 0
        let sig = w.p.checked_program.heads.of(row)
        if sig.is_empty() { continue }
        let ks_ret = sig[checked 0]
        let ks_param_count = sig.len() - 1
        var mismatch = String.new()
        if ks_var != cfn.is_variadic {
            let ks_v = if ks_var { "variadic" } else { "not variadic" }
            let c_v = if cfn.is_variadic { "variadic" } else { "not variadic" }
            mismatch = f"variadic mismatch: KS is {ks_v}, C is {c_v}".to_string()
        } else if ks_param_count != cfn.params.len() {
            mismatch = f"argument count mismatch: KS declares {ks_param_count}, C defines {cfn.params.len()}".to_string()
        } else {
            match check_type_match(w, ks_ret, cfn.ret.as_str(), db, 0) {
                Some(why) => { mismatch = f"return type: {why}".to_string() }
                None => {
                    for i in 0..ks_param_count {
                        match check_type_match(w, sig[checked i + 1], cfn.params[checked i].as_str(), db, 0) {
                            Some(why) => {
                                mismatch = f"argument {i + 1}: {why}".to_string()
                                break
                            }
                            None => {}
                        }
                    }
                }
            }
        }
        if !mismatch.is_empty() {
            var ks_sig = f"extern \"C\" fn {name}(".to_string()
            for i in 0..ks_param_count {
                if i > 0 { ks_sig.push_str(", ") }
                ks_sig.push_str(ks_type_desc(w, sig[checked i + 1]).as_str())
            }
            if ks_var {
                if ks_param_count > 0 { ks_sig.push_str(", ") }
                ks_sig.push_str("...")
            }
            ks_sig.write_format(f") -> {ks_type_desc(w, ks_ret)}")
            var c_sig = f"{cfn.ret} {name}(".to_string()
            for i in 0..cfn.params.len() {
                if i > 0 { c_sig.push_str(", ") }
                c_sig.push_str(cfn.params[checked i].as_str())
            }
            if cfn.is_variadic {
                if !cfn.params.is_empty() { c_sig.push_str(", ") }
                c_sig.push_str("...")
            }
            c_sig.push(')')
            return Err(f"C ABI mismatch for `{name}` ({mismatch})\n  KS declaration: {ks_sig}\n  C definition ({cfn.source}): {c_sig}".to_string())
        }
    }
    Ok(())
}

type CJob {
    idx: usize,
    src_path: String,
    base_key: String,
    meta_path: String,
    full_key: String,
    inc_args: List[String],
    def_args: List[String],
    flags: List[String],
    ll_path: String,
    abi_path: String,
    ll_size: u64,
    obj_path: String,
    error: String,
}

fn run_c_job[S: System + Sync](os: S, io: BlockingIo, own: Str, cache: Str, triple: Str, cpu: Str, is_arm: bool, is_host: bool, debug: u32, sys_incs: List[String], inout job: CJob) {
    if job.full_key.is_empty() {
        let pid = os.process()
        let ll_tmp = os.inside(cache, f"{job.base_key}.{pid}.{job.idx}.ll".to_string().as_str())
        let dep_tmp = os.inside(cache, f"{job.base_key}.{pid}.{job.idx}.d".to_string().as_str())
        let abi_tmp = os.inside(cache, f"{job.base_key}.{pid}.{job.idx}.abi".to_string().as_str())

        var cc_args = List[String].new()
        cc_args.push("cc".to_string())
        cc_args.push("-target".to_string())
        cc_args.push(triple.to_string())
        if is_host {
            cc_args.push(if is_arm { "-mcpu=native".to_string() } else { "-march=native".to_string() })
        } else if !cpu.is_empty() && cpu != "generic" {
            cc_args.push(if is_arm { f"-mcpu={cpu}".to_string() } else { f"-march={cpu}".to_string() })
        }
        cc_args.push("-O3".to_string())
        if debug != 0 { cc_args.push("-g".to_string()) }
        for a in sys_incs { cc_args.push(a.clone()) }
        for a in job.inc_args { cc_args.push(a.clone()) }
        for a in job.def_args { cc_args.push(a.clone()) }
        for fl in job.flags { cc_args.push(fl.clone()) }
        cc_args.push("-emit-llvm".to_string())
        cc_args.push("-S".to_string())
        cc_args.push("-MD".to_string())
        cc_args.push("-MF".to_string())
        cc_args.push(dep_tmp.clone())
        cc_args.push("-o".to_string())
        cc_args.push(ll_tmp.clone())
        cc_args.push(job.src_path.clone())

        match os.run(own, cc_args) {
            Some(0) => {}
            _ => {
                os.remove(ll_tmp.as_str())
                os.remove(dep_tmp.as_str())
                job.error = f"compiling C source `{job.src_path}` failed".to_string()
                return
            }
        }

        // Inspect C AST for ABI verification (writes directly via `--ks-out`, safe in parallel).
        var insp_args = List[String].new()
        insp_args.push("cc-inspect".to_string())
        insp_args.push("--ks-out".to_string())
        insp_args.push(abi_tmp.clone())
        insp_args.push("-target".to_string())
        insp_args.push(triple.to_string())
        for a in sys_incs { insp_args.push(a.clone()) }
        for a in job.inc_args { insp_args.push(a.clone()) }
        for a in job.def_args { insp_args.push(a.clone()) }
        for fl in job.flags { insp_args.push(fl.clone()) }
        insp_args.push(job.src_path.clone())
        match os.run(own, insp_args) {
            Some(0) => {}
            _ => {
                os.remove(ll_tmp.as_str())
                os.remove(dep_tmp.as_str())
                os.remove(abi_tmp.as_str())
                job.error = f"inspecting C source `{job.src_path}` for ABI verification failed".to_string()
                return
            }
        }

        // Hash all dependency headers from `.d`.
        var dep_lines = String.new()
        var full_input = f"{job.base_key}\n".to_string()
        match io.read_file(dep_tmp.as_str()) {
            Ok(dtext) => {
                let deps = parse_depfile(dtext.as_str())
                for dp in deps {
                    match io.read_file_bytes(dp.as_str()) {
                        Ok(db_bytes) => {
                            let dh = sha256.hex(db_bytes.as_slice())
                            dep_lines.write_format(f"{dh}\t{dp}\n")
                            full_input.write_format(f"{dh}\n")
                        }
                        Err(_) => {}
                    }
                }
            }
            Err(_) => {}
        }
        os.remove(dep_tmp.as_str())
        job.full_key = sha256.hex(full_input.as_bytes())
        let ll_final = os.inside(cache, f"{job.full_key}.ll".to_string().as_str())
        let abi_final = os.inside(cache, f"{job.full_key}.abi".to_string().as_str())
        let _ = os.rename(ll_tmp.as_str(), ll_final.as_str())
        let _ = os.rename(abi_tmp.as_str(), abi_final.as_str())
        let meta_tmp = f"{job.meta_path}.{pid}.{job.idx}.new".to_string()
        let meta_text = f"{job.full_key}\n{dep_lines}".to_string()
        if io.write_file(meta_tmp.as_str(), meta_text.as_str()).is_ok() {
            let _ = os.rename(meta_tmp.as_str(), job.meta_path.as_str())
        }
    }
    job.ll_path = os.inside(cache, f"{job.full_key}.ll".to_string().as_str())
    job.abi_path = os.inside(cache, f"{job.full_key}.abi".to_string().as_str())
    job.ll_size = file_size_bytes(io, job.ll_path.as_str())
}

fn compile_c_obj[S: System + Sync](os: S, io: BlockingIo, own: Str, triple: Str, cpu: Str, is_arm: bool, is_host: bool, inout job: CJob) {
    if io.read_file_bytes(job.obj_path.as_str()).is_ok() { return }
    let obj_tmp = f"{job.obj_path}.{os.process()}.{job.idx}.new".to_string()
    var obj_args = List[String].new()
    obj_args.push("cc".to_string())
    obj_args.push("-target".to_string())
    obj_args.push(triple.to_string())
    if is_host {
        obj_args.push(if is_arm { "-mcpu=native".to_string() } else { "-march=native".to_string() })
    } else if !cpu.is_empty() && cpu != "generic" {
        obj_args.push(if is_arm { f"-mcpu={cpu}".to_string() } else { f"-march={cpu}".to_string() })
    }
    obj_args.push("-O3".to_string())
    obj_args.push("-c".to_string())
    obj_args.push("-x".to_string())
    obj_args.push("ir".to_string())
    obj_args.push("-o".to_string())
    obj_args.push(obj_tmp.clone())
    obj_args.push(job.ll_path.clone())
    match os.run(own, obj_args) {
        Some(0) => { let _ = os.rename(obj_tmp.as_str(), job.obj_path.as_str()) }
        _ => {
            os.remove(obj_tmp.as_str())
            job.error = f"compiling C IR `{job.src_path}` to object failed".to_string()
        }
    }
}

// Compiles all `[c]` sources across the root package and its dependencies in parallel, caches results,
// merges small C IR up to `INLINE_TOTAL_LIMIT` bytes, compiles the rest to cached objects,
// and checks all KS `extern "C" fn` declarations against C definitions.
pub fn build[S: System + Sync](os: S, io: BlockingIo, w: Whole, o: Options) -> Result[CBuilt, String] {
    var built = CBuilt(inline_ir: List.new(), objects: List.new())
    if o.c_packages.is_empty() { return Ok(built) }
    let cache = c_cache_folder(os)
    let own = os.own_path()
    let comp_id = fast_compiler_id(os, own.as_str())
    let triple_s = w.options.system.platform().triple.to_string()
    let cpu_s = w.options.cpu.clone()
    let is_arm = w.options.system == SystemKind.LinuxArm
    let is_win = os.kind() == SystemKind.Windows
    let env_id = sha256.hex(f"{comp_id} {triple_s} {cpu_s} {w.options.features} {o.debug} {o.check_memory}".to_string().as_bytes())
    let sys_incs = system_include_args(os)

    var jobs = List[CJob].new()
    for pkg in o.c_packages {
        if pkg.c.sources.is_empty() { continue }
        let pkg_root = norm_path(is_win, os.full_path(if pkg.folder.is_empty() { "." } else { pkg.folder.as_str() }).as_str())
        var inc_args = List[String].new()
        var inc_key = String.new()
        for inc_rel in pkg.c.include {
            let inc_path = join_pkg(pkg.folder.as_str(), inc_rel.as_str())
            let inc_full = norm_path(is_win, os.full_path(inc_path.as_str()).as_str())
            if !is_under(inc_full.as_str(), pkg_root.as_str()) {
                return Err(f"C include path `{inc_rel}` in package `{pkg.name}` escapes the package folder".to_string())
            }
            inc_args.push("-I".to_string())
            inc_args.push(inc_path.clone())
            inc_key.write_format(f"{inc_path}\n")
        }
        var def_args = List[String].new()
        var def_key = String.new()
        for d in pkg.c.defines {
            def_args.push(f"-D{d}".to_string())
            def_key.write_format(f"{d}\n")
        }
        var flag_key = String.new()
        var extra_flags = pkg.c.flags.clone()
        if o.check_memory && !is_win {
            extra_flags.push("-O1".to_string())
            extra_flags.push("-fsanitize=address".to_string())
            for name in ["malloc", "calloc", "realloc", "free"][..] { extra_flags.push(f"-fno-builtin-{name}".to_string()) }
            extra_flags.push("-fno-omit-frame-pointer".to_string())
            extra_flags.push("-g".to_string())
        } else if o.check_memory && is_win {
            extra_flags.push("-O1".to_string())
            extra_flags.push("-fno-builtin-malloc".to_string())
            extra_flags.push("-fno-builtin-calloc".to_string())
            extra_flags.push("-fno-builtin-realloc".to_string())
            extra_flags.push("-fno-builtin-free".to_string())
            extra_flags.push("-g".to_string())
        }
        for fl in extra_flags { flag_key.write_format(f"{fl}\n") }

        for src_rel in pkg.c.sources {
            let src_path = join_pkg(pkg.folder.as_str(), src_rel.as_str())
            let src_full = norm_path(is_win, os.full_path(src_path.as_str()).as_str())
            if !is_under(src_full.as_str(), pkg_root.as_str()) {
                return Err(f"C source path `{src_rel}` in package `{pkg.name}` escapes the package folder".to_string())
            }
            let src_bytes = match io.read_file_bytes(src_path.as_str()) {
                Ok(b) => b,
                Err(_) => return Err(f"cannot read C source `{src_path}` in package `{pkg.name}`".to_string()),
            }
            let src_hash = sha256.hex(src_bytes.as_slice())
            let base_key = sha256.hex(f"{env_id}\n{pkg.name}\n{src_rel}\n{inc_key}\n{def_key}\n{flag_key}\n{src_hash}".to_string().as_bytes())
            let meta_path = os.inside(cache.as_str(), f"{base_key}.meta".to_string().as_str())
            let full_key = match check_meta_hit(os, io, cache.as_str(), meta_path.as_str()) {
                Some(k) => k,
                None => String.new(),
            }
            let idx = jobs.len()
            jobs.push(CJob(
                idx: idx, src_path: src_path, base_key: base_key, meta_path: meta_path, full_key: full_key,
                inc_args: inc_args.clone(), def_args: def_args.clone(), flags: extra_flags.clone(),
                ll_path: String.new(), abi_path: String.new(), ll_size: 0, obj_path: String.new(), error: String.new(),
            ))
        }
    }

    if jobs.len() == 1 {
        run_c_job(os, io, own.as_str(), cache.as_str(), triple_s.as_str(), cpu_s.as_str(), is_arm, w.options.is_host, o.debug, sys_incs, &jobs[checked 0])
    } else if jobs.len() > 1 {
        par for (grain: 1) chunk in jobs.chunks_mut(1) {
            run_c_job(os, io, own.as_str(), cache.as_str(), triple_s.as_str(), cpu_s.as_str(), is_arm, w.options.is_host, o.debug, sys_incs, &chunk[checked 0])
        }
    }

    var db = CAbiDb(fns: Map.new(), records: Map.new())
    for job in jobs {
        if !job.error.is_empty() { return Err(job.error.clone()) }
        match io.read_file(job.abi_path.as_str()) {
            Ok(abi_text) => parse_abi_into(abi_text.as_str(), job.src_path.as_str(), &db),
            Err(_) => {}
        }
    }

    // Sort by IR size ascending: merge smallest files into KS module up to `INLINE_TOTAL_LIMIT`, rest as cached objects.
    var order = List[usize].with_capacity(jobs.len())
    for i in 0..jobs.len() { order.push(i) }
    order.sort_by_key(fn(i) => (jobs[checked i].ll_size, i))

    var merged_bytes = 0u64
    var obj_jobs = List[CJob].new()
    for i in order {
        let sz = jobs[checked i].ll_size
        if !o.check_memory && sz > 0 && sz <= INLINE_LIMIT && merged_bytes + sz <= INLINE_TOTAL_LIMIT {
            merged_bytes += sz
            built.inline_ir.push(jobs[checked i].ll_path.clone())
        } else {
            var use_ll = jobs[checked i].ll_path.clone()
            var obj_key = jobs[checked i].full_key.clone()
            if o.check_memory && is_win {
                match io.read_file(use_ll.as_str()) {
                    Ok(ir_txt) => {
                        let rew = rewrite_chk_alloc_ir(ir_txt.as_str())
                        let rew_ll = os.inside(cache.as_str(), f"{obj_key}.chk2.ll".to_string().as_str())
                        if io.write_file(rew_ll.as_str(), rew.as_str()).is_ok() {
                            use_ll = rew_ll
                            obj_key = f"{obj_key}.chk2".to_string()
                        }
                    }
                    Err(_) => {}
                }
            }
            let obj_path = os.inside(cache.as_str(), f"{obj_key}.o".to_string().as_str())
            var oj = CJob(
                idx: jobs[checked i].idx, src_path: jobs[checked i].src_path.clone(),
                base_key: String.new(), meta_path: String.new(), full_key: obj_key,
                inc_args: List.new(), def_args: List.new(), flags: List.new(),
                ll_path: use_ll, abi_path: String.new(), ll_size: sz,
                obj_path: obj_path, error: String.new(),
            )
            obj_jobs.push(move oj)
        }
    }

    if obj_jobs.len() == 1 {
        compile_c_obj(os, io, own.as_str(), triple_s.as_str(), cpu_s.as_str(), is_arm, w.options.is_host, &obj_jobs[checked 0])
    } else if obj_jobs.len() > 1 {
        par for (grain: 1) chunk in obj_jobs.chunks_mut(1) {
            compile_c_obj(os, io, own.as_str(), triple_s.as_str(), cpu_s.as_str(), is_arm, w.options.is_host, &chunk[checked 0])
        }
    }
    for oj in obj_jobs {
        if !oj.error.is_empty() { return Err(oj.error.clone()) }
        built.objects.push(oj.obj_path.clone())
    }

    check_extern_abi(w, db)?
    Ok(built)
}

fn is_llvm_ident_byte(b: u8) -> bool {
    (b >= 97u8 && b <= 122u8) || (b >= 65u8 && b <= 90u8) || (b >= 48u8 && b <= 57u8) || b == 95u8 || b == 46u8 || b == 36u8 || b == 45u8
}

// Rewrites whole LLVM global symbols `@malloc`, `@calloc`, `@realloc`, `@free` to `@__ks_chk_*`
// (and strips `dllimport ` outside strings/comments) without touching longer names or string constants.
fn rewrite_chk_alloc_ir(ir: Str) -> String {
    let bytes = ir.as_bytes()
    let n = bytes.len()
    var out = String.with_capacity(n + 256)
    var i = 0usize
    while i < n {
        let b = bytes[checked i]
        // LLVM string literal `"..."` (handling `\` escapes)
        if b == 34u8 {
            let start = i
            i += 1
            while i < n {
                if bytes[checked i] == 92u8 && i + 1 < n {
                    i += 2
                    continue
                }
                if bytes[checked i] == 34u8 {
                    i += 1
                    break
                }
                i += 1
            }
            out.push_str(ir[checked start..i])
            continue
        }
        // LLVM line comment `; ... \n`
        if b == 59u8 {
            let start = i
            while i < n && bytes[checked i] != 10u8 { i += 1 }
            out.push_str(ir[checked start..i])
            continue
        }
        // Strip `dllimport ` outside strings/comments (must start on a word boundary)
        if b == 100u8 && i + 10 <= n && ir[checked i..i + 10] == "dllimport " {
            let prev_ok = i == 0 || !is_llvm_ident_byte(bytes[checked i - 1])
            if prev_ok {
                i += 10
                continue
            }
        }
        // Whole global symbol `@malloc`, `@calloc`, `@realloc`, `@free`
        if b == 64u8 {
            var j = i + 1
            while j < n && is_llvm_ident_byte(bytes[checked j]) { j += 1 }
            let sym = ir[checked i + 1..j]
            if sym == "malloc" || sym == "calloc" || sym == "realloc" || sym == "free" {
                out.push_str("@__ks_chk_")
                out.push_str(sym)
                i = j
                continue
            }
            out.push_str(ir[checked i..j])
            i = j
            continue
        }
        // Copy plain byte run up to next `"`, `;`, `@`, or `d`
        let start = i
        i += 1
        while i < n {
            let c = bytes[checked i]
            if c == 34u8 || c == 59u8 || c == 64u8 || c == 100u8 { break }
            i += 1
        }
        out.push_str(ir[checked start..i])
    }
    out
}
