// Which method `x.name()` calls, and what its types are for a type.
//
//     lookup.find(heads, sources, module, ty, name)      // for a call that is written in `module`
//     lookup.own(heads, module, head, name)             // the method or function of the type itself, or `NONE`
//     lookup.of_trait(heads, sources, of, ty, name)      // the same in one trait, which operators and `for` use
//     lookup.push_types(&heads, sources, method, ty, &types)
//
// The methods of the type itself come first, and those of the program before those of std, so that a new one in std changes
// no program. Then come the traits that the type has, with those of the program first again, and even before the methods of the type
// that are of std. Std knows only its own. A type parameter has the methods of its bounds.

use check.coherence
use check.decls
use check.decls.STD
use parse.files
use check.heads
use check.heads.Fail
use check.heads.Heads
use check.heads.Sources
use check.heads.State
use check.heads.Subst
use check.impls
use parse.loader
use base.names
use base.names.Names
use parse.std_files.StdFile
use parse.tree.NodeKind
use parse.tree.NONE
use check.types.Kind

@derive(Copy)
pub type Method {
    // In an impl, or in the trait if it is derived or the default one.
    pub row: u32,
    // `NONE` for a method of the type itself.
    pub of: u32,
    // The impl, the type if it derives the trait, or `NONE` for tuples and type parameters.
    pub imp: u32,
}

@derive(Copy)
pub enum Found {
    Nothing,
    One(Method),
    // Several traits have it: this one and others.
    Several(Method),
}

pub fn find(h: Heads, s: Sources, module: u32, ty: u32, name: u32) -> Result[Found, Fail] {
    let item = h.pool.item(ty)
    let head = impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
    let id = if head == NONE { NONE } else { own(h, module, head, name) }
    // Whether a trait of the program would come first.
    var gives_way = false
    if id != NONE {
        let row = h.decls.rows[checked id.to_usize()]
        gives_way = module != STD && (h.decls.module(row) == STD || (h.decls.module(row) != module && row.flags & decls.PUB == 0))
        if !gives_way { return Ok(Found.One(Method(row: id, of: NONE, imp: row.owner))) }
    }
    let is_param = item.kind == Kind.Param || item.kind == Kind.Member
    if head == NONE && !is_param { return Ok(Found.Nothing) }

    var (found, is_std, count) = (NONE, true, 0usize)
    var link = h.impls.first_of_traits(name)
    while link != NONE {
        let member = h.impls.row(link)
        link = h.impls.next(link)
        let row = h.decls.rows[checked member.to_usize()]
        if row.kind != NodeKind.Fn { continue }
        let of_std = h.decls.module(row) == STD
        if of_std && module != STD && h.decls.rows[checked row.owner.to_usize()].flags & decls.PUB == 0 { continue }
        if (!of_std && module == STD) || (of_std && (!is_std || gives_way)) { continue }
        if is_param {
            if !h.any_bound(s, ty, fn(bound: u32) -> bool => bound == row.owner) { continue }
        } else if h.impls.of_trait(row.owner, head) == NONE && !(item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(row.owner), head)) {
            if h.impls.is_open(row.owner, head) { return Err(Fail.Open) }
            continue
        }
        if is_std && !of_std { count = 0 }
        is_std = of_std
        count += 1
        // The first one, whatever the order in the list is.
        if count == 1 || row.owner < found { found = row.owner }
    }
    if count == 0 { return Ok(if gives_way { Found.One(Method(row: id, of: NONE, imp: h.decls.rows[checked id.to_usize()].owner)) } else { Found.Nothing }) }
    let method = if is_param { Some(Method(row: h.method_of(found, name), of: found, imp: NONE)) } else { of_trait(h, s, found, ty, name) }
    match method {
        Some(one) => Ok(if count == 1 { Found.One(one) } else { Found.Several(one) }),
        // It is missing in the impl, which is an error there.
        None => Err(Fail.Open),
    }
}

// The method of an `impl Type`: one of the module, else of the program, else of std; the first that `module` may call.
pub fn own(h: Heads, module: u32, head: u32, name: u32) -> u32 {
    var (found, best) = (NONE, 0u32)
    var link = h.impls.first(head, name)
    while link != NONE {
        let id = h.impls.row(link)
        link = h.impls.next(link)
        let row = h.decls.rows[checked id.to_usize()]
        let of = h.decls.module(row)
        if row.kind != NodeKind.Fn || (module == STD && of != STD) { continue }
        let is_visible = of == module || row.flags & decls.PUB != 0
        let rank = (if is_visible { 0u32 } else { 4u32 }) + (if of == STD { 2u32 } else { 0u32 }) + (if of == module { 0u32 } else { 1u32 })
        if found == NONE || rank < best || (rank == best && id < found) {
            found = id
            best = rank
        }
    }
    found
}

// The method of a trait for a type that has it: that of the impl, or the default one.
pub fn of_trait(h: Heads, s: Sources, of: u32, ty: u32, name: u32) -> Option[Method] {
    let item = h.pool.item(ty)
    let head = impls.head_of(item, if item.kind == Kind.Tuple { h.pool.list(item).len() } else { 0 })
    if head == NONE { return None }
    let wanted = h.method_of(of, name)
    let imp = h.impls.of_trait(of, head)
    if imp == NONE {
        let is_there = item.kind == Kind.Tuple && impls.is_of_tuples(h.std_trait(of), head)
        return if is_there { Some(Method(row: wanted, of: of, imp: NONE)) } else { None }
    }
    if heads.is_type(h.decls.rows[checked imp.to_usize()].kind) { return Some(Method(row: wanted, of: of, imp: imp)) }
    let own = h.method_of(imp, name)
    if own != NONE { return Some(Method(row: own, of: of, imp: imp)) }
    let at = h.spot(s, wanted)
    if s.file(at.which).tree.number(at.part, at.decl.b + 3) == NONE { None } else { Some(Method(row: wanted, of: of, imp: imp)) }
}

// The types of a method for a `Self`: the result, then the parameters. Its own type parameters stay.
pub fn push_types(inout h: Heads, s: Sources, method: Method, ty: u32, inout all: List[u32]) -> Result[(), Fail] {
    let state = h.ask(s, method.row)
    if state == State.Wrong { return Err(Fail.Reported) }
    if state != State.Right && state != State.NoViews && state != State.Needs { return Err(Fail.Open) }
    let by = Subst(
        module: h.decls.module(h.decls.rows[checked method.row.to_usize()]), row: method.imp, of: ty, of_trait: method.of, this: ty,
        imp: NONE, method: NONE, other: NONE,
    )
    for i in 0..h.of(method.row).len() {
        let made = h.put(s, h.of(method.row)[checked i], by)?
        all.push(made)
    }
    Ok(())
}

fn row_of(found: Result[Found, Fail]) -> u32 {
    match found {
        Ok(Found.One(method)) => method.row,
        Ok(Found.Several(method)) => method.of,
        _ => NONE,
    }
}

@test
fn finds_in_order() {
    var all = Names.new()
    var std = List[StdFile].new()
    let core = "pub type Cell[T] { a: T }\nimpl[T] Cell[T] { pub fn get(self) {}\n pub fn set(self) {}\n fn own(self) {} }\npub trait Show { fn show(self)\n fn twice(self) {} }\nimpl[T] Show for Cell[T] { fn show(self) {} }\ntrait Quiet { fn hush(self) }\nimpl[T] Quiet for Cell[T] { fn hush(self) {} }\npub trait Drop { fn drop(inout self) }\n"
    std.push(StdFile(module: names.CORE, file: files.parse_file(core.to_string(), &all)))
    let text = "type P { a: Cell[i64] }\nimpl[T] Cell[T] { fn set(self) {} }\ntrait One { fn one(self)\n fn show(self) }\ntrait Two { fn one(self) }\nimpl One for P { fn one(self) {}\n fn show(self) {} }\nimpl Two for P { fn one(self) {} }\nimpl Show for P { fn show(self) {} }\nimpl[T] Two for Cell[T] { fn one(self) {} }\nfn f[T: Two](a: T) {}\n"
    var modules = List[loader.Module].new()
    modules.push(loader.Module(name: "m".to_string(), path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let program = loader.Program(modules: modules, errors: List.new())
    let found = decls.enter(std, program)
    let s = Sources(std: std, program: program)
    var h = Heads.new(move found)
    let _ = coherence.check(&h, s)
    let row = fn(h: Heads, name: Str, after: u32) -> u32 {
        // The first one with this name behind a row.
        for id in after + 1..h.decls.rows.len().wrapping_to_u32() { if all.name(h.decls.rows[checked id.to_usize()].name) == name { return id } }
        NONE
    }
    let p = row(h, "P", 0)
    assert(h.ask(s, p) == State.Right)
    let cell = h.of(p)[checked 0]
    h.pool.start()
    let p_type = h.pool.end(Kind.Declared, p)
    let id = fn(name: Str) -> u32 => h.decls.rows[checked row(h, name, 0).to_usize()].name
    let (get, set, own, show, twice, hush, one) = (id("get"), id("set"), id("own"), id("show"), id("twice"), id("hush"), id("one"))

    // That of the program, and std only its own.
    assert(row_of(find(h, s, 1, cell, get)) == row(h, "get", 0) && row_of(find(h, s, 1, cell, set)) == row(h, "set", p))
    assert(row_of(find(h, s, STD, cell, set)) == row(h, "set", 0) && row_of(find(h, s, STD, cell, one)) == NONE)
    // A private one is found, for its error, but not a private trait of std.
    assert(row_of(find(h, s, 1, cell, own)) == row(h, "own", 0) && row_of(find(h, s, 1, cell, hush)) == NONE)
    assert(row_of(find(h, s, STD, cell, hush)) != NONE && row_of(find(h, s, 1, cell, twice)) == row(h, "twice", 0))
    // Two traits of the program, and one that comes before that of std.
    let first = row(h, "One", 0)
    assert(row_of(find(h, s, 1, p_type, one)) == first && row_of(find(h, s, 1, p_type, show)) == h.method_of(h.impls.of_trait(first, p), show))
    // A type parameter has only its bounds.
    let f = row(h, "f", 0)
    let param = h.pool.pair(Kind.Param, f, 0)
    assert(row_of(find(h, s, 1, param, one)) == h.method_of(row(h, "Two", 0), one) && row_of(find(h, s, 1, param, show)) == NONE)
}
