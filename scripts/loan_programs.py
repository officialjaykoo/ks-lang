"""Makes programs about views and the values they borrow from, for `check_proofs.py loans`.

A function is a random list of statements over owners (lists, strings, structs, a list of lists, an
`Rc`) and views of them (slices, `Str`, tuples, structs, closures, iterators, mutable views). The
generator does not know the rules of the compiler. It only remembers which views a change has
probably ended, and mostly leaves them alone, so that many functions are valid. `stale=True` adds
one use of such a view.

What a view shows is hashed when it is made, and every use compares the hash (`assert`). So a view
that shows something else is found even if its memory was not freed.
"""
import random
import re

HEAD = '''use std.rc.Rc
type G { xs: List[i64], ss: List[String], t: String, n: i64 }
type K { s: Str, n: i64 }
enum E { A(Str), B(i64) }
fn dl(xs: Slice[i64]) -> i64 {
    var d = xs.len().wrapping_to_i64()
    for x in xs { d = d.wrapping_mul(31).wrapping_add(x) }
    d
}
fn dt(s: Str) -> i64 {
    var d = s.byte_len().wrapping_to_i64()
    for b in s.as_bytes() { d = d.wrapping_mul(31).wrapping_add(b.to_i64()) }
    d
}
fn dss(xs: Slice[String]) -> i64 {
    var d = xs.len().wrapping_to_i64()
    for x in xs { d = d.wrapping_mul(31).wrapping_add(dt(x.as_str())) }
    d
}
fn dg(g: G) -> i64 { dl(g.xs.as_slice()).wrapping_add(dss(g.ss.as_slice())).wrapping_add(dt(g.t.as_str())).wrapping_add(g.n) }
fn dk(k: K) -> i64 { dt(k.s).wrapping_add(k.n) }
fn de(e: E) -> i64 { match e { E.A(s) => dt(s), E.B(n) => n } }
fn db(b: List[Str]) -> i64 {
    var d = b.len().wrapping_to_i64()
    for s in b { d = d.wrapping_mul(31).wrapping_add(dt(s)) }
    d
}
fn ml(n: usize) -> List[i64] {
    var o = List[i64].new()
    for i in 0usize..n { o.push(i.wrapping_to_i64() + 5) }
    o
}
fn mt(n: usize) -> String {
    var s = "a string that lives on the heap ".to_string()
    for i in 0usize..n { s.push('x') }
    s
}
fn ms(n: usize) -> List[String] {
    var o = List[String].new()
    for i in 0usize..n { o.push(mt(i)) }
    o
}
fn mll(n: usize) -> List[List[i64]] {
    var o = List[List[i64]].new()
    for i in 0usize..n { o.push(ml(i + 1usize)) }
    o
}
fn mg(n: usize) -> G { G(xs: ml(n), ss: ms(n), t: mt(n), n: 3) }
fn half(xs: List[i64]) -> Slice[i64] { xs[..xs.len() / 2usize] }
fn halfs(xs: Slice[i64]) -> Slice[i64] { xs[..xs.len() / 2usize] }
fn pick(a: Slice[i64], b: Slice[i64], c: bool) -> Slice[i64] { if c { a } else { b } }
fn text(g: G) -> Str { g.t.as_str() }
fn both(g: G) -> (Slice[i64], Str) { (g.xs.as_slice(), g.t.as_str()) }
fn named(s: Str) -> K { K(s: s, n: 2) }
fn grow(inout xs: List[i64]) { xs.push(1) }
fn add_all(inout xs: List[i64], v: Slice[i64]) { for x in v { if xs.len() < 40usize { xs.push(x) } } }
fn add_text(inout s: String, v: Str) { if s.byte_len() < 200usize { s.push_str(v) } }
fn refill(inout g: G) { g = mg(2usize) }
fn trade(inout a: List[i64], inout b: List[i64]) -> i64 {
    a.push(3)
    swap(&a, &b)
    b.push(4)
    a.push(5)
    dl(a.as_slice()).wrapping_mul(3).wrapping_add(dl(b.as_slice()))
}
fn mix(inout g: G, xs: List[i64], t: Str) -> i64 {
    for x in xs { g.n = g.n.wrapping_add(x) }
    g.xs.push(g.n)
    g.n.wrapping_add(dt(t))
}
fn eat[T](move x: T) {}
fn wr(m: SliceMut[i64], k: i64) { if m.len() > 0usize { m[0usize] = k } }
fn lx(g: G) -> let List[i64] { g.xs }
fn fx(inout g: G) -> inout List[i64] { g.xs }
fn ft(inout g: G) -> inout String { g.t }
fn keep(inout b: List[Str], s: Str) { b.push(move s) }
fn put(m: SliceMut[Str], s: Str) { if m.len() > 0usize { m[0usize] = s } }
fn call(f: fn() -> i64) -> i64 { f() }
fn call_with(f: fn() -> i64, inout xs: List[i64]) -> i64 {
    xs.push(2)
    f().wrapping_add(dl(xs.as_slice()))
}
fn give(kh: fn(String)) {
    for i in 0..2 {
        let t = mt(4usize)
        kh(t)
    }
}
fn give_all(inout xs: List[String], kh: fn(String)) {
    for x in xs { kh(x) }
    xs.clear()
}
fn give_on(kh: fn(String)) { give(fn(x: String) { kh(x) }) }
fn rnd(inout r: u64) -> bool {
    r = r.wrapping_mul(6364136223846793005u64).wrapping_add(1442695040888963407u64)
    (r >> 33u64) % 2u64 == 0u64
}
'''

PARAMS = 'inout a: List[i64], b: List[i64], inout g: G, h: G, t: String, move o: List[String], p: Slice[i64], q: Str, r0: u64'

HASH = {'slice': 'dl({})', 'str': 'dt({})', 'strs': 'dss({})', 'pair': 'dl({0}.0).wrapping_add({0}.1)', 'two': 'dl({0}.0).wrapping_add(dt({0}.1))',
        'k': 'dk({})', 'e': 'de({})', 'bag': 'db({})', 'fn': '{}()', 'mut': 'dl({}.as_slice())', 'optstr': 'dt({}.unwrap_or(""))'}


def r_any(path, of):
    """True if one of `of` is `path`, a part of it, or holds it."""
    return any(o == path or o.startswith(path + '.') or path.startswith(o + '.') for o in of)


class View:
    def __init__(self, name, kind, of, var=False):
        self.name, self.kind, self.of, self.var = name, kind, set(of), var
        self.stale = False
        self.hashed = None
        # Another name writes through it, so the hash is old.
        self.lent = False


class Owner:
    def __init__(self, path, kind, mutable, whole=True):
        self.path, self.kind, self.mutable, self.whole = path, kind, mutable, whole
        self.gone = False


class Scope:
    def __init__(self, up=None):
        self.owners = list(up.owners) if up else []
        self.views = list(up.views) if up else []
        self.loop = up.loop if up else False
        self.closure = up.closure if up else False


class Gen:
    def __init__(self, seed, name, stale=False):
        self.r = random.Random(seed)
        self.name = name
        self.count = 0
        self.want_stale = stale
        self.kinds = []

    def fresh(self, kind):
        self.count += 1
        return f'{kind}{self.count}'

    # --- the state

    def add_owner(self, sc, path, kind, mutable, whole=True):
        sc.owners.append(Owner(path, kind, mutable, whole))
        if kind == 'g':
            for f, k in (('xs', 'list'), ('ss', 'strs'), ('t', 'string')):
                sc.owners.append(Owner(f'{path}.{f}', k, mutable, False))

    def owner(self, sc, kind, mutable=False):
        found = [o for o in sc.owners if o.kind == kind and not o.gone and (o.mutable or not mutable)]
        return self.r.choice(found) if found else None

    def view(self, sc, *kinds):
        found = [v for v in sc.views if v.kind in kinds and (not v.stale or self.r.random() < 0.04)]
        return self.r.choice(found) if found else None

    def changed(self, sc, path, gone=False):
        """What a change of `path` probably ends."""
        for v in sc.views:
            if r_any(path, v.of):
                v.stale = True
        for o in sc.owners:
            if gone and (o.path == path or o.path.startswith(path + '.') or path.startswith(o.path + '.') and o.kind == 'g'):
                o.gone = True

    def new_view(self, sc, kind, text, of, pad, how=None):
        """The statements that make a view and hash what it shows."""
        name = self.fresh('v')
        var = kind != 'fn' and self.r.random() < 0.3
        v = View(name, kind, of, var)
        out = [f'{pad}{"var" if var or kind == "bag" else "let"} {name} = {text}'] + self.hash(sc, v, pad)
        sc.views.append(v)
        return out

    def hash(self, sc, v, pad):
        v.hashed = self.fresh('d')
        return [f'{pad}{"var" if v.var or v.kind in ("mut", "bag") else "let"} {v.hashed} = {HASH[v.kind].format(v.name)}', f'{pad}assert({v.hashed} != 12345)']

    def use(self, v, pad):
        text = HASH[v.kind].format(v.name)
        if v.lent:
            return [f'{pad}assert({text} != 12345)']
        k = self.r.random()
        if v.kind == 'slice' and k < 0.2:
            return [f'{pad}assert(dl(halfs({v.name})[..]) == dl({v.name}[..{v.name}.len() / 2usize]) && {text} == {v.hashed})']
        if v.kind == 'fn' and k < 0.3:
            return [f'{pad}assert(call({v.name}) == {v.hashed})']
        return [f'{pad}assert({text} == {v.hashed})']

    # --- statements

    def make_owner(self, sc, pad):
        kind = self.r.choice(['list', 'list', 'string', 'strs', 'g', 'll'])
        name = self.fresh('o')
        mutable = self.r.random() < 0.8
        text = self.fill(kind)
        self.add_owner(sc, name, kind, mutable)
        return [f'{pad}{"var" if mutable else "let"} {name} = {text}']

    def fill(self, kind):
        n = f'{self.r.choice([0, 1, 2, 3, 5])}usize'
        return {'list': f'ml({n})', 'string': f'mt({n})', 'strs': f'ms({n})', 'g': f'mg({n})', 'll': f'mll({n})', 'rc': f'Rc[List[i64]].new(ml({n}))'}[kind]

    def source(self, sc):
        """A view expression: its kind, text, and what it borrows from."""
        r = self.r
        k = r.random()
        if k < 0.34:
            o = self.owner(sc, 'list')
            if o:
                p = o.path
                return 'slice', r.choice([f'{p}.as_slice()', f'{p}[..]', f'{p}[0usize..{p}.len()]', f'half({p})', f'{p}[{p}.len() / 2usize..]']), [p]
        if k < 0.46:
            o = self.owner(sc, 'string')
            if o:
                return 'str', f'{o.path}.as_str()', [o.path]
        if k < 0.52:
            o = self.owner(sc, 'strs')
            if o:
                return r.choice([('strs', f'{o.path}.as_slice()', [o.path]), ('strs', f'{o.path}[..]', [o.path]),
                                 ('str', f'(match {o.path}.first() {{ Some(x) => x.as_str(), None => "none" }})', [o.path])])
        if k < 0.62:
            o = self.owner(sc, 'g')
            if o:
                p = o.path
                return r.choice([('slice', f'lx({p}).as_slice()', [p]), ('str', f'text({p})', [p]), ('two', f'both({p})', [p]), ('slice', f'both({p}).0', [p]),
                                 ('slice', f'half(lx({p}))', [p])])
        if k < 0.67:
            o = self.owner(sc, 'll')
            if o:
                return 'slice', f'(match {o.path}.last() {{ Some(x) => x.as_slice(), None => p }})', [o.path]
        if k < 0.82:
            v = self.view(sc, 'slice', 'mut', 'pair', 'two')
            if v:
                n = v.name + {'slice': '', 'mut': '.as_slice()'}.get(v.kind, '.0')
                w = self.view(sc, 'slice')
                texts = [f'halfs({n})'] + ([] if v.kind in ('pair', 'two') else [f'{n}[..]'])
                if w and v.kind == 'slice':
                    return 'slice', r.choice([f'pick({n}, {w.name}, rnd(&r))', f'if rnd(&r) {{ {n} }} else {{ {w.name} }}']), v.of | w.of
                return 'slice', r.choice(texts), v.of
        if k < 0.94:
            v = self.view(sc, 'str')
            if v:
                n = v.name
                return r.choice([('k', f'K(s: {n}, n: 4)', v.of), ('k', f'named({n})', v.of), ('e', f'E.A({n})', v.of), ('optstr', f'Some({n})', v.of)])
        v = self.view(sc, 'slice')
        if v:
            return 'pair', f'({v.name}, 9)', v.of
        return None

    def make_view(self, sc, pad):
        s = self.source(sc)
        return self.new_view(sc, *s, pad) if s else []

    def make_closure(self, sc, pad):
        """A closure that reads, with its captures by reference or by move."""
        r = self.r
        v = self.view(sc, 'slice', 'str', 'k', 'strs', 'pair')
        o = self.owner(sc, r.choice(['list', 'string', 'g']))
        if v and r.random() < 0.5:
            mark = r.choice(['', '', f'[move {v.name}]'])
            return self.new_view(sc, 'fn', f'fn{mark}() -> i64 {{ {HASH[v.kind].format(v.name)} }}', v.of, pad)
        if o:
            text = {'list': f'dl({o.path}.as_slice())', 'string': f'dt({o.path}.as_str())', 'g': f'dg({o.path})'}[o.kind]
            if r.random() < 0.15 and o.whole and o.path not in ('b', 'h', 't', 'a', 'g') and not sc.loop:
                self.changed(sc, o.path, gone=True)
                return self.new_view(sc, 'fn', f'fn[move {o.path}]() -> i64 {{ {text} }}', [], pad)
            return self.new_view(sc, 'fn', f'fn() -> i64 {{ {text} }}', [o.path], pad)
        return []

    def change(self, sc, pad):
        r = self.r
        kind = r.choice(['list', 'list', 'list', 'string', 'strs', 'g', 'll'])
        o = self.owner(sc, kind, mutable=True)
        if not o:
            return []
        p = o.path
        other = self.view(sc, 'slice')
        stext = self.view(sc, 'str')
        if kind == 'list':
            ways = [f'{p}.push(8)', f'let _ = {p}.pop()', f'{p}.clear()', f'grow(&{p})', f'{p} = ml(3usize)', f'{p}.truncate(1usize)', f'{p}.reserve(50usize)',
                    f'if {p}.len() > 0usize {{ {p}[0usize] = 77 }}', f'wr({p}.as_slice_mut(), 66)', f'{p}.extend_from_slice(p)', f'{p}.reverse()']
            if other:
                ways += [f'add_all(&{p}, {other.name})'] * 3
            z = self.owner(sc, 'list', mutable=True)
            if z and (z.path != p or r.random() < 0.1):
                self.changed(sc, z.path)
                ways = [f's = s.wrapping_add(trade(&{p}, &{z.path}))', f'swap(&{p}, &{z.path})']
        elif kind == 'string':
            ways = [f"{p}.push('y')", f'{p}.push_str(" and a longer tail of text")', f'{p}.clear()', f'{p} = mt(1usize)']
            if stext:
                ways += [f'add_text(&{p}, {stext.name})'] * 2
        elif kind == 'strs':
            ways = [f'{p}.push(mt(4usize))', f'let _ = {p}.pop()', f'{p}.clear()', f'{p} = ms(2usize)', f'if {p}.len() > 0usize {{ {p}[0usize].push_str("more text") }}']
        elif kind == 'g':
            z = self.owner(sc, 'list')
            ways = [f'refill(&{p})', f'{p} = mg(1usize)', f'fx(&{p}).push(4)', f"ft(&{p}).push('z')", f'{p}.n += 1', f'fx(&{p}).clear()']
            if z and stext:
                ways += [f's = s.wrapping_add(mix(&{p}, {z.path}, {stext.name}))'] * 3
        else:
            ways = [f'{p}.push(ml(2usize))', f'{p}.clear()', f'{p} = mll(2usize)', f'if {p}.len() > 0usize {{ {p}[0usize].push(5) }}', f'let _ = {p}.pop()']
        self.changed(sc, p)
        return [pad + r.choice(ways)]

    def closure_change(self, sc, pad):
        """A closure that changes what it captured, and maybe a call later."""
        r = self.r
        o = self.owner(sc, 'list', mutable=True)
        if not o or '.' in o.path:
            return []
        f = self.fresh('f')
        out = [f'{pad}let {f} = fn[&{o.path}]() {{ {o.path}.push(6) }}']
        if r.random() < 0.3:
            out += self.make_view(sc, pad)
        self.changed(sc, o.path)
        if r.random() < 0.3:
            out += self.make_view(sc, pad)
        return out + [f'{pad}{f}()'] * r.choice([1, 1, 2])

    def move(self, sc, pad):
        r = self.r
        found = [o for o in sc.owners if not o.gone and o.path not in ('a', 'b', 'g', 'h', 't') and o.path.split('.')[0] not in ('a', 'b', 'g', 'h', 't')]
        if not found or sc.loop or sc.closure:
            return []
        o = r.choice(found)
        k = r.random()
        self.changed(sc, o.path, gone=True)
        if k < 0.35:
            return [f'{pad}eat(move {o.path})']
        if k < 0.85:
            name = self.fresh('o')
            self.add_owner(sc, name, o.kind, True)
            return [f'{pad}var {name} = {r.choice(["", "move "])}{o.path}']
        if o.mutable:
            for x in sc.owners:
                if x.path == o.path or x.path.startswith(o.path + '.'):
                    x.gone = False
            return [f'{pad}eat(move {o.path})', f'{pad}{o.path} = {self.fill(o.kind)}']
        return [f'{pad}if rnd(&r) {{ eat(move {o.path}) }}']

    def rebind(self, sc, pad):
        found = [v for v in sc.views if v.var]
        if not found or sc.closure:
            return []
        v = self.r.choice(found)
        for _ in range(8):
            s = self.source(sc)
            if s and s[0] == v.kind:
                v.of, v.stale = set(s[2]) | (v.of if sc.loop else set()), False
                return [f'{pad}{v.name} = {s[1]}', f'{pad}{v.hashed} = {HASH[v.kind].format(v.name)}', f'{pad}assert({v.hashed} != 12345)']
        return []

    def mutable_view(self, sc, pad):
        r = self.r
        m = self.view(sc, 'mut')
        if m and r.random() < 0.7:
            again = [f'{pad}{m.hashed} = {HASH["mut"].format(m.name)}', f'{pad}assert({m.hashed} != 12345)']
            if r.random() < 0.25:
                n = self.fresh('v')
                v = View(n, 'mut', m.of | {m.name})
                out = [f'{pad}let {n} = {m.name}'] + self.hash(sc, v, pad)
                sc.views.append(v)
                m.stale = r.random() < 0.5
                m.lent = True
                return out
            return [f'{pad}wr({m.name}, {r.randint(10, 90)})'] + again
        o = self.owner(sc, 'list', mutable=True)
        if not o:
            return []
        self.changed(sc, o.path)
        return self.new_view(sc, 'mut', r.choice([f'{o.path}.as_slice_mut()', f'{o.path}.as_slice_mut()', f'fx(&{o.path[:-3]}).as_slice_mut()' if o.path.endswith('.xs') else f'{o.path}.as_slice_mut()']),
                             [o.path], pad)

    def bag(self, sc, pad):
        r = self.r
        b, s = self.view(sc, 'bag'), self.view(sc, 'str')
        if not b or r.random() < 0.3:
            return self.new_view(sc, 'bag', 'List[Str].new()', [], pad)
        if not s:
            return []
        b.of |= s.of
        how = r.choice([f'keep(&{b.name}, {s.name})', f'if rnd(&r) {{ keep(&{b.name}, {s.name}) }}', f'put({b.name}.as_slice_mut(), {s.name})'])
        return [pad + how, f'{pad}{b.hashed} = {HASH["bag"].format(b.name)}', f'{pad}assert({b.hashed} != 12345)']

    def in_place(self, sc, pad):
        """An `Rc` and an access to what is in it."""
        r = self.r
        rc = self.owner(sc, 'rc', mutable=True)
        if not rc or r.random() < 0.3:
            name = self.fresh('o')
            sc.owners.append(Owner(name, 'rc', True))
            return [f'{pad}var {name} = Rc[List[i64]].new(ml(3usize))']
        inner = Scope(sc)
        inner.closure = True
        x = self.fresh('x')
        if r.random() < 0.5:
            inner.owners.append(Owner(x, 'list', False))
            body = self.block(inner, pad + '    ', 2)
            return [f'{pad}s = s.wrapping_add({rc.path}.with_ref(fn({x}) -> i64 {{'] + body + [f'{pad}    dl({x}.as_slice())', f'{pad}}}))']
        inner.owners.append(Owner(x, 'list', True))
        body = self.block(inner, pad + '    ', 2)
        self.changed(sc, rc.path)
        out = [f'{pad}let _ = {rc.path}.get_mut(fn(inout {x}) {{'] + body + [f'{pad}    {x}.push(1)', f'{pad}}})']
        if r.random() < 0.3:
            out.append(f'{pad}{rc.path} = Rc[List[i64]].new(ml(2usize))')
        return out

    def held(self, sc, o, inner, pad, size):
        """A block that `o` is lent to, so it mostly does not change it."""
        same = [x for x in sc.owners if r_any(o.path, [x.path])] if self.r.random() < 0.85 else []
        before = [x.mutable for x in same]
        for x in same:
            x.mutable = False
        out = self.block(inner, pad, size)
        for x, m in zip(same, before):
            x.mutable = m
        return out

    def iterate(self, sc, pad):
        r = self.r
        inner = Scope(sc)
        inner.loop = True
        x = self.fresh('x')
        k = r.random()
        if k < 0.35:
            o = self.owner(sc, 'strs')
            if o:
                inner.owners.append(Owner(x, 'string', False))
                it = r.choice(['', '.iter()', '.as_slice()'])
                return [f'{pad}for {x} in {o.path}{it} {{'] + self.held(sc, o, inner, pad + '    ', 3) + [f'{pad}    s = s.wrapping_add(dt({x}.as_str()))', f'{pad}}}']
        if k < 0.55:
            o = self.owner(sc, 'll')
            if o:
                inner.owners.append(Owner(x, 'list', False))
                return [f'{pad}for {x} in {o.path} {{'] + self.held(sc, o, inner, pad + '    ', 3) + [f'{pad}    s = s.wrapping_add(dl({x}.as_slice()))', f'{pad}}}']
        head = r.choice([f'for {x} in 0..3 {{', f'for {x} in 0..2 {{', 'while s % 3 != 0 && rnd(&r) {'])
        body = self.block(inner, pad + '    ', 4)
        if r.random() < 0.3:
            at = r.randint(0, len(body)) if all(not l.startswith(pad + '     ') and not l.strip().startswith('}') for l in body) else len(body)
            # Not between a write through a view and its new hash, or the old hash is compared later.
            while at < len(body) and re.match(r' *d\d+ = ', body[at]):
                at += 1
            body.insert(at, f'{pad}    if rnd(&r) {{ {r.choice(["break", "continue"])} }}')
        # The next round uses the views from outside again.
        for v in [v for v in sc.views if not v.stale][-2:]:
            if r.random() < 0.5:
                body = self.use(v, pad + '    ') + body
        return [pad + head] + body + [f'{pad}}}']

    def branch(self, sc, pad):
        r = self.r
        k = r.random()
        one, two = Scope(sc), Scope(sc)
        inner = pad + '    '
        end = [f'{inner}return s'] if r.random() < 0.15 and not sc.closure else []
        if k < 0.2:
            return [f'{pad}{{'] + self.block(one, inner, 3) + [f'{pad}}}']
        if k < 0.35:
            o = self.owner(sc, 'strs')
            if o:
                x = self.fresh('x')
                one.owners.append(Owner(x, 'string', False))
                return [f'{pad}match {o.path}.first() {{', f'{pad}    Some({x}) => {{'] + self.held(sc, o, one, inner + '    ', 3) \
                    + [f'{inner}    s = s.wrapping_add(dt({x}.as_str()))', f'{pad}    }},', f'{pad}    None => {{}},', f'{pad}}}']
        return [f'{pad}if rnd(&r) {{'] + self.block(one, inner, 3) + end + ([f'{pad}}} else {{'] + self.block(two, inner, 3) if r.random() < 0.4 else []) + [f'{pad}}}']

    def parallel(self, sc, pad):
        r = self.r
        v = self.view(sc, 'slice')
        o = self.owner(sc, 'list', mutable=True)
        i = self.fresh('i')
        if r.random() < 0.5 and v:
            n = self.fresh('n')
            return [f'{pad}let {n} = par for {i} in 0usize..5usize reduce(+: 0) {{ {HASH[v.kind].format(v.name)} & 255 }}', f'{pad}s = s.wrapping_add({n})']
        if not o or '.' in o.path:
            return []
        w = self.view(sc, 'slice')
        self.changed(sc, o.path)
        value = f'dl({w.name})' if w and r.random() < 0.6 else f'{i}.wrapping_to_i64()'
        return [f'{pad}par for {i} in 0usize..{o.path}.len() {{ {o.path}[{i}] = {value} }}']

    def template(self, sc, pad):
        """Shapes that random statements rarely make. Some are wrong."""
        r = self.r
        o, x, f, g, v = (self.fresh(k) for k in 'oxfgv')
        inner = pad + '    '
        bad = r.random() < 0.4
        k = r.randint(0, 7)
        if k == 0:
            # A view of a value that dies first.
            late, early = ([f'{pad}assert(dl({v}) == {x})'], []) if bad else ([], [f'{inner}assert(dl({v}) == {x})'])
            return [f'{pad}var {v} = p', f'{pad}var {x} = dl({v})', f'{pad}if rnd(&r) {{', f'{inner}let {o} = ml(4usize)', f'{inner}{v} = {o}.as_slice()',
                    f'{inner}{x} = dl({v})'] + early + [f'{pad}}}'] + late + [f'{pad}s = s.wrapping_add({x})']
        if k == 1:
            # Views that a call stores in a list or behind a view, and then their source changes.
            how = r.choice([f'keep(&{v}, {o}.as_str())', f'put({v}.as_slice_mut(), {o}.as_str())', f'{v}[0usize] = {o}.as_str()'])
            use, change = [f'{pad}s = s.wrapping_add(db({v}))'], [f'{pad}{r.choice([f"{o} = mt(5usize)", f"{o}.clear()", f"eat(move {o})"])}']
            return [f'{pad}var {o} = mt(1usize)', f'{pad}var {v} = List[Str].new()', f'{pad}{v}.push("none")', pad + how] + (change + use if bad else use + change)
        if k == 2:
            # An access in place whose closure reaches the container.
            way = r.choice(['with_ref', 'get_mut'])
            to = f'inout {x}' if way == 'get_mut' else x
            change = [f'{inner}{o} = Rc[List[i64]].new(ml(6usize))'] if bad else []
            call = f'let _ = {o}.{way}(fn{f"[&{o}]" if bad else ""}({to}) -> i64 {{'
            return [f'{pad}var {o} = Rc[List[i64]].new(ml(3usize))', pad + call] + change + [f'{inner}dl({x}.as_slice())', f'{pad}}})']
        if k == 3:
            # A closure that changes a value while another one or a view uses it.
            change = r.choice([f'{f}()', f'{o}.push(5)', f'{o} = ml(1usize)'])
            use = f'{g}()'
            middle = r.choice([[f'{pad}let {v} = {o}.as_slice()', f'{pad}{change}', f'{pad}s = s.wrapping_add({f"dl({v})" if bad else "1"})'],
                               [f'{pad}let {g} = fn() -> i64 {{', f'{inner}let {v} = {o}.as_slice()', f'{inner}{f}()' if bad else f'{inner}assert(true)', f'{inner}dl({v})',
                                f'{pad}}}', f'{pad}s = s.wrapping_add({g}())'],
                               [f'{pad}let {g} = fn() -> i64 {{ dl({o}.as_slice()) }}', f'{pad}let {x} = {g}()', f'{pad}{change}', f'{pad}assert({x} == {use})' if bad else f'{pad}s = s.wrapping_add({x})']])
            return [f'{pad}var {o} = ml(4usize)', f'{pad}let {f} = fn[&{o}]() {{ {o}.push(6) }}'] + middle
        if k == 4:
            # A part of a struct moves away.
            part, make, use = r.choice([('xs', '.as_slice()', 'dl'), ('t', '.as_str()', 'dt'), ('ss', '.as_slice()', 'dss')])
            move = r.choice([[f'{pad}eat(move {o}.{part})'], [f'{pad}{{', f'{inner}let {x} = {o}.{part}', f'{inner}assert({x}.is_empty() || true)', f'{pad}}}']])
            other = r.choice([p for p in ('xs', 't', 'ss') if p != part])
            keep = {'xs': ('.as_slice()', 'dl'), 't': ('.as_str()', 'dt'), 'ss': ('.as_slice()', 'dss')}[other]
            seen, made = (use, f'{o}.{part}{make}') if bad else (keep[1], f'{o}.{other}{keep[0]}')
            return [f'{pad}let {o} = mg(3usize)', f'{pad}let {v} = {made}', f'{pad}let {g} = {seen}({v})'] + move + [f'{pad}assert({seen}({v}) == {g})']
        if k == 5:
            # What a closure returns from what it captured.
            source, body = r.choice([('a', 'a.as_slice()'), ('b', 'half(b)'), (o, f'{o}.as_slice()'), (o, f'{o}[..]')])
            if not (sc.closure or source != 'a' or not bad):
                source, body = 'b', 'b.as_slice()'
            own = [f'{inner}let {x} = ml(3usize)', f'{inner}{x}.as_slice()'] if bad and r.random() < 0.5 else [f'{inner}{body}']
            change = [f'{pad}{source}.push(1)'] if bad and source == 'a' else [f'{pad}eat(move {o})'] if bad else []
            return [f'{pad}let {o} = ml(5usize)', f'{pad}let {f} = fn() -> Slice[i64] {{'] + own + [f'{pad}}}', f'{pad}let {v} = {f}()', f'{pad}let {g} = dl({v})'] \
                + change + [f'{pad}assert(dl({v}) == {g})']
        if k == 6:
            # A closure that keeps what a function gives to it, or a copy.
            kind, how = r.choice([('Str', f'{v}.push({x}.as_str())'), ('Str', f'keep(&{v}, {x}.as_str())')]) if bad else ('String', f'{v}.push({x}.clone())')
            call = r.choice(['give(', 'give_on(', f'give_all(&{o}, '])
            return [f'{pad}var {o} = ms(3usize)', f'{pad}var {v} = List[{kind}].new()', f'{pad}{call}fn[&{v}]({x}: String) {{ {how} }})',
                    f'{pad}for {x} in {v} {{ s = s.wrapping_add(dt({x}{"" if bad else ".as_str()"})) }}']
        # A mutable view and a view of the same list, one after the other.
        use = f'assert(dl({x}) == {g})'
        write = f'wr({v}, 91)'
        order = [use, write] if not bad else [write, use]
        return [f'{pad}var {o} = ml(4usize)', f'{pad}let {v} = {o}.as_slice_mut()', f'{pad}let {x} = {v}.as_slice()', f'{pad}let {g} = dl({x})'] + [pad + l for l in order]

    def iterator(self, sc, pad):
        o = self.owner(sc, 'strs')
        if not o:
            return []
        n = self.fresh('v')
        out = [f'{pad}var {n} = {o.path}.iter()']
        out += self.stmt(sc, pad, 1)
        return out + [f'{pad}match {n}.next() {{ Some(x) => {{ s = s.wrapping_add(dt(x.as_str())) }}, None => {{}} }}']

    def closure_and_change(self, sc, pad):
        f, o = self.view(sc, 'fn'), self.owner(sc, 'list', mutable=True)
        if not f or not o or r_any(o.path, f.of) and self.r.random() < 0.8:
            return []
        self.changed(sc, o.path)
        return [f'{pad}s = s.wrapping_add(call_with({f.name}, &{o.path}))']

    def deferred(self, sc, pad):
        v = self.view(sc, 'slice', 'str', 'k')
        return [f'{pad}defer {{ assert({HASH[v.kind].format(v.name)} == {v.hashed}) }}'] if v and not v.var and self.r.random() < 0.3 else []

    def stmt(self, sc, pad, size):
        r = self.r
        fresh = [v for v in sc.views if not v.stale]
        ways = [(self.make_owner, 7), (self.make_view, 22), (self.make_closure, 7), (self.change, 20), (self.closure_change, 4), (self.move, 7), (self.rebind, 6),
                (self.mutable_view, 7), (self.bag, 5), (self.in_place, 3), (self.parallel, 2), (self.iterator, 2), (self.closure_and_change, 2), (self.template, 9), (self.deferred, 1)]
        if fresh:
            ways.append((None, 22))
        if size > 0:
            ways += [(self.iterate, 8), (self.branch, 9)]
        way = r.choices([w for w, _ in ways], [n for _, n in ways])[0]
        if way is None:
            v = r.choice(fresh)
            return self.use(v, pad)
        return way(sc, pad)

    def block(self, sc, pad, size):
        out = []
        outside = set(map(id, sc.owners))
        for _ in range(self.r.randint(1, size)):
            out += self.stmt(sc, pad, size - 1)
        if self.want_stale and self.r.random() < 0.25:
            out += self.use_stale(sc, pad)
        # Owners of this block die, and views from outside may still show them.
        for o in sc.owners:
            if id(o) not in outside:
                self.changed(sc, o.path)
        return out

    def use_stale(self, sc, pad):
        found = [v for v in sc.views if v.stale]
        if not found:
            return []
        self.want_stale = False
        return self.use(self.r.choice(found[-3:]), pad)

    def make(self):
        """The lines of the function."""
        sc = Scope()
        self.add_owner(sc, 'a', 'list', True)
        self.add_owner(sc, 'b', 'list', False)
        self.add_owner(sc, 'g', 'g', True)
        self.add_owner(sc, 'h', 'g', False)
        self.add_owner(sc, 't', 'string', False)
        self.add_owner(sc, 'o', 'strs', False)
        out = ['    var r = r0', '    var s = 1', '    let vp = p', '    let dp = dl(p)', '    let vq = q', '    let dq = dt(q)']
        for name, kind, h in (('vp', 'slice', 'dp'), ('vq', 'str', 'dq')):
            v = View(name, kind, [])
            v.hashed = h
            sc.views.append(v)
        for _ in range(self.r.randint(6, 13)):
            out += self.stmt(sc, '    ', 3)
        if self.want_stale:
            out += self.use_stale(sc, '    ')
        for v in sc.views:
            if not v.stale and self.r.random() < 0.6:
                out += self.use(v, '    ')
        # `@cold` keeps them out of `main`, which would take LLVM long.
        return [f'@cold fn {self.name}({PARAMS}) -> i64 {{'] + out + ['    s.wrapping_add(dl(a.as_slice())).wrapping_add(dg(g))', '}']


def main_of(names, rounds):
    """Runs the functions, or only the one whose number is the argument."""
    calls = ' else '.join(f'{"if k == " + str(i) + " " if i < len(names) - 1 else ""}{{ {n}(&a, b, &g, h, t, move o, p.as_slice(), q.as_str(), seed) }}' for i, n in enumerate(names))
    return f'''fn main() {{
    let io = BlockingIo.new()
    let args = io.args()
    let only = if args.len() > 1usize {{ args[1usize].try_parse_usize().unwrap_or(9999usize) }} else {{ 9999usize }}
    for k in 0..{len(names)} {{
        if only != 9999usize && only != k.wrapping_to_usize() {{ continue }}
        var sum = 0
        for i in 0..{rounds} {{
            let n = (i % 4).wrapping_to_usize()
            var a = ml(n)
            let b = ml(4usize - n)
            var g = mg(n)
            let h = mg(3usize)
            let t = mt(n)
            let o = ms(n)
            let p = ml(n + 2usize)
            let q = mt(1usize)
            let seed = (i * 7919 + k).wrapping_to_u64()
            let one = {calls}
            sum = sum.wrapping_mul(31).wrapping_add(one)
        }}
        io.println(f"{{k}} {{sum}}")
    }}
}}
'''


def program(lines_of, rounds):
    """The text of a program with these functions, by name, and the first line of each."""
    text, starts = HEAD, []
    for name, lines in lines_of.items():
        starts.append((text.count('\n') + 1, name))
        text += '\n'.join(lines) + '\n'
    starts.append((text.count('\n') + 1, None))
    return text + main_of(list(lines_of), rounds), starts
