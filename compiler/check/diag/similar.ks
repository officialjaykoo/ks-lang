// What the program may have meant by the name of a method that a type does not have.

use base.errors
use base.ids.ModuleId
use base.ids.NO_ROW
use base.ids.RowId
use base.names
use base.names.Names
use check.decl.decls
use check.decl.decls.STD
use check.decl.heads.Heads
use check.decl.heads.Sources
use check.decl.impls
use check.decl.lookup
use check.body.methods
use check.ty.check_types
use check.ty.check_types.Kind
use parse.tree.NodeKind
use parse.tree.NONE

// Names from other languages, and behind the `=` what they may be called here. The first one that the type has is meant.
comptime let OTHER_NAMES: Array[Str, 81] = [
    "read_to_end read_bytes=read_all_bytes",
    "read_to_string read_stdin read_input stdin read slurp=read_all",
    "readline getline gets input next_line read_until=read_line",
    "lines read_lines=read_line",
    "write write_all write_str puts printf=print write_bytes",
    "reduce_sum reduce_add reduce_plus horizontal_sum horizontal_add hsum hadd add_across sum_across=sum",
    "reduce_mul reduce_product horizontal_product=product",
    "hmin horizontal_min min_across min_element=reduce_min",
    "hmax horizontal_max max_across max_element=reduce_max",
    "movemask move_mask to_bits bitmask=to_bitmask",
    "blend if_then_else=select",
    "fma fmadd=mul_add",
    "reduce_or any_true=any",
    "reduce_and all_true=all",
    "from_slice loadu=load",
    "broadcast set1=splat",
    "append add push_back emplace_back=push push_str push_back insert",
    "copy_from copy_slice memcpy clone_from_slice=copy_from_slice",
    "memmove extend_from_within append_within copy_inside move_within=copy_within",
    "memset fill_with set_all=fill",
    "clz lzcnt nlz=leading_zeros",
    "ctz tzcnt=trailing_zeros",
    "count_ones count_true count_set num_true=count_ones to_bitmask",
    "bswap byteswap byte_swap reverse_bytes from_be_bytes to_be to_be_bytes=swap_bytes",
    "read_u64 load_u64 load_le read_le unaligned from_ne_bytes=from_le_bytes",
    "write_u64 store_u64 put_u64 store_le write_le to_ne_bytes as_bytes_le=to_le_bytes",
    "append_all push_all add_all concat_all=extend extend_from_slice push_slice push_str",
    "shift popleft=pop_front",
    "unshift appendleft=push_front",
    "pop_last=pop pop_back",
    "length size=len byte_len",
    "char_count num_chars=count_chars",
    "empty=is_empty",
    "has_key has containsKey includes=contains_key contains",
    "put set_item=insert set",
    "delete erase del=remove",
    "entry or_insert or_insert_with setdefault=get_or_insert",
    "copy dup=clone",
    "get=value",
    "indexOf position find=index_of position find",
    "parse to_int atoi=try_parse_i64 try_parse",
    "split_ascii_whitespace fields words=split_whitespace",
    "strip=trim",
    "lstrip trim_left=trim_start",
    "rstrip trim_right trim_end_matches=trim_end",
    "upper to_upper to_uppercase toupper=uppercased",
    "lower to_lower to_lowercase tolower=lowercased",
    "repeat=repeated",
    "replace replace_all=replaced",
    "join concat=joined",
    "atof to_float parse_float=try_parse_f64",
    "to_owned=to_string",
    "to_str=as_str",
    "shrink_to_fit=shrink",
    "expect=unwrap",
    "get_or value_or=unwrap_or",
    "is_digit isdigit is_numeric=is_ascii_digit",
    "is_hexdigit is_hex_digit isxdigit=is_ascii_hexdigit",
    "is_alphabetic is_alpha isalpha=is_ascii_alphabetic",
    "is_alphanumeric is_alnum isalnum=is_ascii_alphanumeric",
    "is_uppercase is_upper isupper=is_ascii_uppercase",
    "is_lowercase is_lower islower=is_ascii_lowercase",
    "checked_add saturating_add overflowing_add=try_add",
    "checked_sub saturating_sub overflowing_sub=try_sub",
    "checked_mul saturating_mul overflowing_mul=try_mul",
    "powi powf power=pow",
    "ln=log",
    "create_dir_all make_dirs makedirs mkdir_all mkdir_p=create_dirs",
    "mkdir make_dir=create_dir",
    "rmdir remove_dir_all=remove_dir",
    "unlink delete_file=remove_file",
    "getenv env get_env var read_env=env_var",
    "send_to=udp_send",
    "recv_from receive_from=udp_receive",
    "gen_range random_range randint rand_range=next_between",
    "join_path path_join=joined",
    "metadata file_size=stat",
    "date time datetime today=utc_now",
    "fabs unsigned_abs=abs",
    "unique remove_duplicates uniq=dedup",
    "unwrap_or_default=unwrap_or",
]

// The same for the operators that compare a `Simd`.
comptime let COMPARES: Array[(Str, Str), 6] = [
    ("lt simd_lt cmp_lt cmplt", "<"), ("le simd_le cmp_le cmple", "<="), ("gt simd_gt cmp_gt cmpgt", ">"), ("ge simd_ge cmp_ge cmpge", ">="),
    ("eq simd_eq cmp_eq cmpeq", "=="), ("ne simd_ne cmp_ne cmpne", "!="),
]

fn has_word(words: Str, word: Str) -> bool {
    for w in words.split(" ") { if w == word { return true } }
    false
}

fn is_known(known: Slice[String], name: Str) -> bool {
    for k in known { if k.as_str() == name { return true } }
    false
}

// The names of `known`, which are sorted, as `a`, `b`.
fn push_quoted(known: Slice[String], between: Str, inout hint: String) {
    for (i, name) in known.iter().enumerate() {
        if i > 0 { hint.push_str(between) }
        hint.write_format(f"`{name}`")
    }
}

// The one of `known` that `name` probably means, as a hint, or nothing. It sorts `known`. `ksc doc` uses it too.
pub fn push_suggestion(name: Str, on: Str, inout known: List[String], inout hint: String) {
    known.sort()
    var i = 1usize
    while i < known.len() { if known[checked i] == known[checked i - 1] { let _ = known.remove(i) } else { i += 1 } }
    if on.starts_with("Simd") {
        for (theirs, ours) in COMPARES[..] { if has_word(theirs, name) { return hint.write_format(f"compare with the operator `{ours}`, which gives a `Mask`") } }
    }
    for line in OTHER_NAMES[..] {
        // Whether `name` is in front of the `=`.
        var (is_first, is_meant) = (true, false)
        for half in line.split("=") {
            if is_first {
                is_meant = has_word(half, name)
                is_first = false
                continue
            }
            if !is_meant { break }
            for ours in half.split(" ") {
                if !is_known(known[..], ours) { continue }
                hint.write_format(f"in KS-Lang this is `{ours}`")
                // Those of Rust without `ascii` also take the letters and digits of Unicode.
                if ours.starts_with("is_ascii_") { hint.push_str(", which is false for all that is not ASCII") }
                return
            }
        }
    }
    var close = List[String].new()
    var best = !0usize
    for k in known {
        let d = errors.name_distance(name, k.as_str())
        if d > k.byte_len().max(name.byte_len()) / 3 || d > best { continue }
        if d < best { close.clear() }
        best = d
        close.push(k.clone())
    }
    if !close.is_empty() {
        hint.push_str("did you mean ")
        push_quoted(close[..], " or ", &hint)
        hint.push('?')
    }
}

// The hint for `name`, which `on` does not have. It has `known`.
pub fn push_hint(name: Str, on: Str, inout known: List[String], inout hint: String) {
    // The compiler itself gives these a `clone`, so it is not in `known`.
    let is_built_in = on == "Str" || on.starts_with("Array[") || on.starts_with("(") || (!on.is_empty() && on.as_bytes()[checked 0] >= 97u8)
    if is_built_in && (name == "copy" || name == "dup") { return hint.push_str("in KS-Lang this is `clone`") }
    let before = hint.byte_len()
    push_suggestion(name, on, &known, &hint)
    if hint.byte_len() > before { return }
    if known.is_empty() {
        hint.write_format(f"`{on}` has no methods")
    } else {
        hint.write_format(f"`{on}` has: ")
        push_quoted(known[..], ", ", &hint)
    }
}

// The names of what `module` can call on a value whose type has this head, or, without `on_value`, on the type.
// A type parameter `ty` has no head, but bounds.
fn push_names(h: Heads, s: Sources, module: ModuleId, head: u32, ty: u32, on_value: bool, all: Names, inout known: List[String]) {
    for id in h.decls.rows.ids() {
        let row = h.decls.rows[checked id]
        if row.kind != NodeKind.Fn || row.owner == NO_ROW { continue }
        let name = all.name(row.name)
        if name.starts_with("__") { continue }
        let owner = h.decls.rows[checked row.owner]
        if owner.kind == NodeKind.Trait {
            if head == NONE {
                if !h.any_bound(s, ty, fn(bound: RowId) -> bool => bound == row.owner) { continue }
            } else if h.impls.of_trait(row.owner, head) == NO_ROW && !impls.is_of_tuples(h.std_trait(row.owner), head) {
                continue
            }
            if head != NONE && h.decls.distance(module, h.decls.module(owner)) == decls.FAR { continue }
            if h.std_trait(row.owner) == names.DROP || (h.decls.module(owner) == STD && module != STD && owner.flags & decls.PUB == 0) { continue }
        } else {
            if head == NONE || (h.decls.module(row) != module && row.flags & decls.PUB == 0) || !lookup.is_seen(h, module, h.decls.module(row), head) { continue }
            var link = h.impls.first(head, row.name)
            while link != NONE && h.impls.row(link) != id { link = h.impls.next(link) }
            if link == NONE { continue }
        }
        if methods.has_self(h, s, id) == on_value { known.push(name.to_string()) }
    }
}

pub fn push_head(h: Heads, head: u32, all: Names, inout text: String) {
    if impls.is_row(head) {
        text.push_str(all.name(h.decls.rows[checked impls.row_of(head)].name))
    } else if head == impls.SLICE {
        text.push_str("Slice")
    } else if head == impls.SLICE_MUT {
        text.push_str("SliceMut")
    } else if head == impls.ARRAY {
        text.push_str("Array")
    } else if impls.is_tuple(head) {
        text.push_str("tuple")
    } else {
        let ty = impls.fixed_of(head)
        text.push_str(all.name(if ty == check_types.STR { names.STR_TYPE } else { ty - check_types.BOOL + names.BOOL }))
    }
}

pub fn head_of(h: Heads, ty: u32) -> u32 {
    let item = h.pool.item(ty)
    impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
}

// For `x.name()`, where `x` has the type `ty`, written `on`. `is_iter` is whether it is an iterator.
pub fn push_method_hint(h: Heads, s: Sources, module: ModuleId, ty: u32, on: Str, name: Str, is_iter: bool, all: Names, inout hint: String) {
    let head = head_of(h, ty)
    if ty == check_types.UNIT && (name == "wait" || name == "cancel" || name == "is_done") {
        hint.push_str("only a task with a result has a `Task`: let the closure that `g.start` gets return a value")
        return
    }
    if head == NONE && !check_types.is_param(h.pool.item(ty).kind) {
        hint.push_str("check the name, receiver type, or `use` imports")
        return
    }
    if (name == "get" || name == "set" || name == "read_with" || name == "with_mut") && impls.is_row(head) && h.decls.module(h.decls.rows[checked impls.row_of(head)]) == STD {
        let of = all.name(h.decls.rows[checked impls.row_of(head)].name)
        if of == "RwLockReadGuard" { hint.push_str("a read guard's value is the place `g.value()`") }
        if of == "MutexGuard" || of == "RwLockWriteGuard" { hint.push_str("a guard's value is a place: read `g.value()`, write `g.value_mut() = v`, change it in place with `g.value_mut().push(v)`") }
        if !hint.is_empty() { return }
    }
    var known = List[String].new()
    if head == impls.ARRAY {
        push_names(h, s, module, impls.SLICE, ty, true, all, &known)
        if is_known(known[..], name) { hint.write_format(f"`[..]` makes a view, which has it: `xs[..].{name}(..)`") } else { push_hint(name, on, &known, &hint) }
        return
    }
    push_names(h, s, module, head, ty, false, all, &known)
    if is_known(known[..], name) {
        hint.write_format(f"`{name}` belongs to the type, not to a value: `")
        if head == NONE { hint.push_str(on) } else { push_head(h, head, all, &hint) }
        hint.write_format(f".{name}(..)`")
        return
    }
    known.clear()
    push_names(h, s, module, head, ty, true, all, &known)
    if is_iter { for id in 0..names.FIRST_CAST { if methods.is_iter_method(id) { known.push(all.name(id).to_string()) } } }
    push_hint(name, on, &known, &hint)
}

// For `Type.name()`.
pub fn push_function_hint(h: Heads, s: Sources, module: ModuleId, head: u32, name: Str, all: Names, inout hint: String) {
    var known = List[String].new()
    push_names(h, s, module, head, NONE, true, all, &known)
    if is_known(known[..], name) {
        hint.write_format(f"`{name}` is called on a value, not on the type: `x.{name}(..)`")
        return
    }
    known.clear()
    push_names(h, s, module, head, NONE, false, all, &known)
    if impls.is_row(head) && h.decls.rows[checked impls.row_of(head)].kind == NodeKind.Enum {
        let at = h.spot(s, impls.row_of(head))
        let (from, count) = s.file(at.which).tree.inside(at.part, at.decl)
        for v in 0..count { known.push(all.name(s.file(at.which).tree.node(at.part, s.file(at.which).tree.number(at.part, from + v)).a).to_string()) }
    }
    var on = String.new()
    push_head(h, head, all, &on)
    push_hint(name, on.as_str(), &known, &hint)
}

// The names of the traits that have a method for the type: those of the package, else of those that it needs, else of std.
pub fn traits_with(h: Heads, s: Sources, module: ModuleId, ty: u32, name: u32, all: Names) -> List[String] {
    let is_param = h.pool.item(ty).kind == Kind.Param || h.pool.item(ty).kind == Kind.Member
    let head = if is_param { NONE } else { head_of(h, ty) }
    var (rows, nearest) = (List[RowId].new(), decls.FAR)
    var link = h.impls.first_of_traits(name)
    while link != NONE {
        let row = h.decls.rows[checked h.impls.row(link)]
        link = h.impls.next(link)
        let owner = h.decls.rows[checked row.owner]
        var distance = h.decls.distance(module, h.decls.module(owner))
        if is_param && module != STD && distance == decls.FAR { distance = decls.NEEDED }
        if row.kind != NodeKind.Fn || (distance == decls.OF_STD && owner.flags & decls.PUB == 0) || distance == decls.FAR || distance > nearest { continue }
        if is_param {
            if !h.any_bound(s, ty, fn(bound) => bound == row.owner) { continue }
        } else if h.impls.of_trait(row.owner, head) == NO_ROW && !impls.is_of_tuples(h.std_trait(row.owner), head) { continue }
        if distance < nearest { rows.clear() }
        nearest = distance
        rows.push(row.owner.clone())
    }
    // By module and name.
    var found = List[(ModuleId, String)].with_capacity(rows.len())
    for id in rows { found.push((h.decls.module(h.decls.rows[checked id]), all.name(h.decls.rows[checked id].name).to_string())) }
    found.sort()
    var traits = List[String].new()
    for (_, of) in found.into_iter() { traits.push(move of) }
    traits
}
