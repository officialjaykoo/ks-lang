"""Makes programs about values and what they own, for `check_proofs.py values`, and knows their output.

A program is a tree that is right by construction: the generator remembers which places are moved.
`Run` interprets the same tree, so the expected output does not depend on the compiler. Every value of
type `D` has a number in `value_oracle.c`, which finds one that is dropped twice, never, or used after
its drop.

What a program has: structs, tuples, generics and nested enums of many sizes, with niches; moves of whole
values and of parts, also on some paths only; copies of which one side changes; `x = f(move x)`,
`x.a = g(x)` and swaps; `?`, early returns, `defer` and loops; `match` that moves what is in a variant;
closures; comparisons of derived types and of text; functions that may wait.
"""
import copy
import random

MOST_STEPS = 60_000
MOST_WORDS = 60
NAMES = 'abcdefghij'

HEAD = '''use std.collections.Table
use std.io.EventedIo
use std.time.Duration
extern "C" fn fz_new(n: i64) -> i64
extern "C" fn fz_use(id: i64, n: i64)
extern "C" fn fz_drop(id: i64, n: i64)
extern "C" fn fz_out(x: i64)
extern "C" fn fz_end(blocks: i64)
type D { id: i64, n: i64 }
fn mk(n: i64) -> D { unsafe { D(id: fz_new(n), n: n) } }
impl Drop for D { fn drop(inout self) { unsafe { fz_drop(self.id, self.n) } } }
impl Clone for D { fn clone(self) -> D { mk(self.n) } }
impl Eq for D { fn eq(self, rhs: D) -> bool { self.n == rhs.n } }
impl Ord for D { fn lt(self, rhs: D) -> bool { self.n < rhs.n } }
fn mix(h: i64, x: i64) -> i64 { h.wrapping_mul(31).wrapping_add(x) }
fn yes(b: bool) -> i64 { if b { 1 } else { 2 } }
fn dg_d(x: D) -> i64 {
    unsafe { fz_use(x.id, x.n) }
    x.n
}
fn dg_s(s: Str) -> i64 {
    var d = s.byte_len().wrapping_to_i64()
    for b in s.as_bytes() { d = mix(d, b.to_i64()) }
    d
}
'''

# Types: ('p', name) a number, bool or char; ('D',); ('s',) a String; ('a', n) an Array[i64, n];
# ('t', parts) a tuple; ('n', name, args) a declared type; ('v', name) its parameter; ('o', t) Option;
# ('r', t) Result[t, String]; ('b', t) Box; ('l', t) List.
I64, I32, U8, BOOL, CHAR = (('p', n) for n in ('i64', 'i32', 'u8', 'bool', 'char'))
D, TEXT = ('D',), ('s',)


def wrap(x):
    x &= (1 << 64) - 1
    return x - (1 << 64) if x >> 63 else x


def mix(h, x):
    return wrap(h * 31 + x)


class TooLong(Exception):
    pass


class Decl:
    def __init__(self, name, params, variants, is_enum):
        self.name, self.params, self.variants, self.is_enum = name, params, variants, is_enum
        self.derives = []


def with_args(t, args):
    if t[0] == 'v':
        return args[t[1]]
    if t[0] == 'n':
        return ('n', t[1], tuple(with_args(a, args) for a in t[2]))
    if t[0] == 't':
        return ('t', tuple(with_args(a, args) for a in t[1]))
    return (t[0], with_args(t[1], args)) if t[0] in 'orbl' else t


class Types:
    def __init__(self):
        self.decls = {}

    def text(self, t):
        k = t[0]
        if k in 'pv':
            return t[1]
        if k == 'n':
            return t[1] + (f'[{", ".join(map(self.text, t[2]))}]' if t[2] else '')
        if k == 't':
            return f'({", ".join(map(self.text, t[1]))})'
        if k == 'a':
            return f'Array[i64, {t[1]}]'
        if k in 'Ds':
            return 'D' if k == 'D' else 'String'
        return {'o': 'Option[%s]', 'r': 'Result[%s, String]', 'b': 'Box[%s]', 'l': 'List[%s]'}[k] % self.text(t[1])

    def fields(self, t, variant=0):
        """The types of the parts of a struct, a tuple, or a variant."""
        if t[0] == 't':
            return list(t[1])
        if t[0] == 'o':
            return [t[1]] if variant else []
        if t[0] == 'r':
            return [TEXT] if variant else [t[1]]
        d = self.decls[t[1]]
        return [with_args(f, dict(zip(d.params, t[2]))) for f in d.variants[variant]]

    def is_enum(self, t):
        return t[0] in 'or' or t[0] == 'n' and self.decls[t[1]].is_enum

    def count(self, t):
        return 2 if t[0] in 'or' else len(self.decls[t[1]].variants)

    def is_record(self, t):
        return t[0] == 't' or t[0] == 'n' and not self.decls[t[1]].is_enum

    def words(self, t):
        """About how many numbers are in the memory of a value."""
        if self.is_record(t):
            return sum(map(self.words, self.fields(t)))
        if self.is_enum(t):
            return 1 + max(sum(map(self.words, self.fields(t, i))) for i in range(self.count(t)))
        if t[0] in 'bl':
            return 3 + self.words(t[1])
        return {'a': t[-1], 's': 3, 'D': 2}.get(t[0], 1)

    def has(self, t, trait):
        """Whether there is `trait` (Eq, Ord, Clone or Copy) for `t`."""
        k = t[0]
        if k in 'pva':
            return True
        if k in 'Ds':
            return trait != 'Copy'
        if k == 't':
            return all(self.has(x, trait) for x in t[1])
        if k == 'l':
            return trait == 'Clone' and self.has(t[1], trait)
        if k == 'n':
            d = self.decls[t[1]]
            return (trait in d.derives or trait == 'Clone' and 'Copy' in d.derives) and all(self.has(x, trait) for x in t[2])
        return False


# The nodes of the tree are lists, [kind, ...], so that `shrink` can change them in place.
#
# Expressions:
#   lit t value | new t variant args | use t var path how | call t fn args | try t call | bin op a b | dg t var path
#   cmp op t a b | text op var path literal | ife t cond a b | matche t of var path [[pattern, e]..] | unbox t e | kc closure e
# `how` a value is used: move, copy (`.clone()`), bits (a `Copy` value), ref (lent to a call) or inout.
# Statements:
#   let mutable name t e | letn names t e | set var path t e | mix e | if cond a b | for name n body
#   each name t var path owned body | match t var path [[pattern, body]..] | swap a path b path | ret e | end e | break | continue
#   defer e | sleep | push var path e | fnk name how var boxed e change
# Patterns: ('_',) | ('is', name) | ('of', t, variant, patterns)

class Fn:
    def __init__(self, name):
        self.name = name
        self.params, self.ret, self.body = [], I64, []
        self.h = self.waits = self.cold = False


class Var:
    def __init__(self, name, t, kind, mutable, depth):
        # `kind`: own, ref (lent), inout, or kept (a `defer` reads it at the end).
        self.name, self.t, self.kind, self.mutable, self.depth = name, t, kind, mutable, depth
        self.moved = set()
        # `lost`: something was moved out of it, maybe on a way that ends.
        self.hidden = self.lost = False


def overlap(p, q):
    n = min(len(p), len(q))
    return p[:n] == q[:n]


def inside(p, q):
    """Whether `p` is a part of `q`, or the same."""
    return p[:len(q)] == q


def nodes(x):
    """All expressions in `x`."""
    if isinstance(x, list):
        if x and isinstance(x[0], str):
            yield x
        for y in x:
            yield from nodes(y)


def reads(x, name):
    """Whether `x`, a part of the tree, reads a variable."""
    if isinstance(x, list) and x and x[0] in ('let', 'set'):
        x = x[4]
    return x == name if isinstance(x, str) else isinstance(x, (list, tuple)) and any(reads(y, name) for y in x)


class Gen:
    def __init__(self, seed):
        r = self.r = random.Random(seed)
        self.types = Types()
        self.fns = []
        self.counter = 0
        base = ''.join(r.choice('abcxyz_') for _ in range(44))
        self.words = ['', 'a', 'ab']
        # Of each length some that differ in one byte, also in the first and the last.
        for n in r.sample([1, 2, 3, 4, 5, 6, 7, 8, 9, 12, 15, 16, 17, 23, 31, 32, 33, 40], 6):
            self.words += [base[:n]] + [base[:at] + '#' + base[at + 1:n] for at in {0, n - 1, r.randrange(n)}]
        self.pool = [I64, I64, I32, U8, BOOL, CHAR, D, D, TEXT, TEXT, ('a', r.randint(2, 12)), ('a', r.randint(9, 20))]
        # Always one that is large, `Copy` and without a destructor.
        fields = [I64, ('a', r.randint(3, 9)), r.choice([I32, BOOL, CHAR]), I64, I64, ('a', r.randint(2, 9)), U8]
        plain = self.types.decls['P'] = Decl('P', [], [fields], False)
        plain.derives = ['Eq', 'Ord', 'Copy']
        for i in range(r.randint(4, 8)):
            self.declare(i)

    # --- types

    def any_type(self, depth=1):
        """A type. The compiler needs minutes for functions with values of some kilobytes."""
        for _ in range(20):
            t = self.maybe_large(depth)
            if self.types.words(t) <= MOST_WORDS:
                return t
        return D

    def maybe_large(self, depth):
        r = self.r
        if depth > 0 and r.random() < 0.3:
            k = r.choice('ttoobl')
            if k == 't':
                return ('t', tuple(self.any_type(depth - 1) for _ in range(r.randint(2, 4))))
            return (k, self.any_type(depth - 1))
        if self.types.decls and r.random() < 0.55:
            d = r.choice(list(self.types.decls.values()))
            return ('n', d.name, tuple(self.any_type(0) for _ in d.params))
        return r.choice(self.pool)

    def declare(self, i):
        r, types = self.r, self.types
        is_enum = r.random() < 0.5
        params = ['T'] if r.random() < 0.25 else []
        small = r.random() < 0.35

        def field():
            if params and r.random() < 0.4:
                return ('v', 'T')
            t = r.choice([BOOL, CHAR, U8, I32, TEXT, D, I64]) if small else self.any_type()
            return t if types.words(t) <= MOST_WORDS // 3 else I64
        if is_enum:
            variants = [[field() for _ in range(r.choice([0, 0, 1, 1, 2, 3, 4]))] for _ in range(r.randint(1, 6))]
        else:
            variants = [[field() for _ in range(r.randint(1, 3 if small else 7))]]
        if params and not any(f == ('v', 'T') for v in variants for f in v):
            r.choice(variants).append(('v', 'T'))
        d = Decl(f'{"E" if is_enum else "S"}{i}', params, variants, is_enum)
        fields = [f for v in variants for f in v]
        for trait in ('Eq', 'Ord', 'Clone'):
            if all(types.has(f, trait) for f in fields) and r.random() < 0.9 and (trait != 'Ord' or 'Eq' in d.derives):
                d.derives.append(trait)
        if 'Clone' in d.derives and not params and all(types.has(f, 'Copy') for f in fields) and r.random() < 0.5:
            d.derives[d.derives.index('Clone')] = 'Copy'
        types.decls[d.name] = d

    # --- places

    def name(self, start='v'):
        self.counter += 1
        return f'{start}{self.counter}'

    def parts(self, t, path=(), depth=3):
        yield path, t
        if depth and self.types.is_record(t):
            for i, f in enumerate(self.types.fields(t)):
                yield from self.parts(f, path + (i,), depth - 1)
        elif depth and t[0] == 'a':
            for i in sorted({0, t[1] - 1, t[1] // 2}):
                yield path + (i,), I64

    def readable(self, v, path):
        return not v.hidden and v.name not in self.lent_out and not any(overlap(path, q) for q in v.moved)

    def movable(self, v, path):
        may = v.depth == self.depth or self.leaving or (v.name, path) == self.target
        # All ways through an `if`, a `match` or a loop must move the same parts of a variable.
        same = not path or self.leaving or v in self.vars[self.outer:]
        return v.kind == 'own' and may and same and self.readable(v, path) and not any(n == v.name and overlap(path, q) for n, q in self.lent)

    def writable(self, v, path):
        """Whether it can be changed in place."""
        return self.fits(v, path) and self.readable(v, path)

    def fits(self, v, path):
        """Whether it can get a value: a part of something that is moved cannot."""
        is_lent = any(n == v.name for n, _ in self.lent)
        if v not in self.vars[self.outer:] and any(q and inside(q, path) for q in v.moved):
            return False
        return v.mutable and not v.hidden and not is_lent and v.name not in self.lent_out and not any(path != q and inside(path, q) for q in v.moved)

    def places(self, want, ok):
        return [(v, p, t) for v in self.vars for p, t in self.parts(v.t) if want(t) and ok(v, p)]

    def some_place(self, want, ok):
        found = self.places(want, ok)
        return self.r.choice(found) if found else None

    def move(self, v, p):
        v.lost = True
        v.moved = {q for q in v.moved if not inside(q, p)} | {p}

    def filled(self, v, p):
        v.moved = {q for q in v.moved if not inside(q, p)}

    # --- expressions

    def lit(self, t):
        r = self.r
        v = {'bool': [False, True], 'char': [0, 65, 66, 122, 0x10FFFF, 0xD7FF, 0xE000], 'u8': [0, 1, 2, 254, 255],
             'i32': [0, 1, -1, 7, 2**31 - 1, -2**31 + 1], 'i64': [0, 1, 1, 2, 3, -1, r.randint(-9, 99), 10**12, -10**15]}[t[1]]
        return ['lit', t, r.choice(v)]

    def expr(self, t, depth=3):
        """An expression that makes a value of type `t`."""
        r = self.r
        if t == I64 and r.random() < 0.5:
            return self.number(depth)
        if t == BOOL and r.random() < 0.5:
            return self.cond(depth)
        x = r.random()
        e = None
        if x < 0.62:
            found = self.some_place(lambda u: u == t, self.readable)
            e = found and self.use(t, *found[:2])
        elif x < 0.76 and depth > 0:
            e = self.pure_call(t, depth - 1)
        elif x < 0.82 and depth > 0:
            c = self.cond(1)
            e = ['ife', t, c, *self.branches([lambda: self.expr(t, depth - 1)] * 2)]
        elif x < 0.90 and depth > 1:
            m = self.match(lambda: self.expr(t, depth - 2))
            e = m and ['matche', t, *m]
        elif x < 0.93 and depth > 0:
            found = self.some_place(lambda u: u == ('b', t), self.movable)
            if found:
                v, p, u = found
                self.move(v, p)
                e = ['unbox', t, ['use', u, v.name, p, 'move']]
        return e or self.make(t, depth)

    def use(self, t, v, p):
        types = self.types
        if types.has(t, 'Copy'):
            return ['use', t, v.name, p, 'copy' if t[0] == 'n' and self.r.random() < 0.2 else 'bits']
        if self.movable(v, p) and (self.r.random() < 0.8 or not types.has(t, 'Clone')):
            self.move(v, p)
            return ['use', t, v.name, p, 'move']
        return ['use', t, v.name, p, 'copy'] if types.has(t, 'Clone') else None

    def make(self, t, depth):
        """A new value."""
        r, types = self.r, self.types
        k = t[0]
        if k == 'p':
            return self.lit(t)
        if k == 'D':
            return ['new', t, 0, [self.number(0) if r.random() < 0.3 else self.lit(I64)]]
        if k == 's':
            if depth > 1 and r.random() < 0.2:
                return ['new', t, 0, [self.number(0), ['lit', TEXT, r.choice(self.words)]]]
            return ['lit', t, r.choice(self.words)]
        if k == 'a':
            return ['new', t, 0, [self.lit(I64) if r.random() < 0.8 else self.number(0) for _ in range(t[1])]]
        if k in 'lb':
            n = 1 if k == 'b' else r.randint(0, 3) if depth > 1 else 0
            return ['new', t, 0, [self.expr(t[1], depth - 1) for _ in range(n)]]
        variant = 0
        if types.is_enum(t):
            variant = r.randrange(types.count(t))
            if depth <= 0:
                variant = min(range(types.count(t)), key=lambda i: len(types.fields(t, i)))
        return ['new', t, variant, [self.expr(f, depth - 1) for f in types.fields(t, variant)]]

    def number(self, depth=2):
        r = self.r
        x = r.random()
        e = None
        if x < 0.35:
            found = self.some_place(lambda u: True, self.readable)
            e = found and (['use', I64, found[0].name, found[1], 'bits'] if found[2] == I64 else ['dg', found[2], found[0].name, found[1]])
        elif x < 0.55 and depth > 0:
            e = ['bin', r.choice(['add', 'sub', 'mul']), self.number(depth - 1), self.number(depth - 1)]
        elif x < 0.65 and depth > 0:
            e = self.pure_call(I64, depth - 1)
        elif x < 0.85:
            found = self.some_place(lambda u: u == I64, self.readable)
            e = found and ['use', I64, found[0].name, found[1], 'bits']
        return e or self.lit(I64)

    def cond(self, depth=1):
        r, types = self.r, self.types
        x = r.random()
        if x < 0.35:
            found = self.places(lambda u: u[0] != 'p' and types.has(u, 'Eq'), self.readable)
            if found:
                v, p, t = r.choice(found)
                op = r.choice(['==', '==', '!=', '<', '>=']) if types.has(t, 'Ord') else r.choice(['==', '!='])
                others = [f for f in found if f[2] == t and f[:2] != (v, p)]
                if others and r.random() < 0.8:
                    w, q, _ = r.choice(others)
                    b = ['use', t, w.name, q, 'ref']
                else:
                    self.lent.append((v.name, p))
                    b = self.make(t, 1)
                    self.lent.pop()
                return ['cmp', op, t, ['use', t, v.name, p, 'ref'], b]
        elif x < 0.55:
            found = self.some_place(lambda u: u == TEXT, self.readable)
            if found:
                return ['text', r.choice(['==', '==', '!=', 'starts_with', 'ends_with']), found[0].name, found[1], r.choice(self.words)]
        elif x < 0.65:
            found = self.some_place(lambda u: u == BOOL, self.readable)
            if found:
                return ['use', BOOL, found[0].name, found[1], 'bits']
        a, b = self.number(depth), self.number(0)
        if a == b or a[0] == 'lit':
            a = ['bin', 'add', a, ['lit', I64, 1]]
        return ['cmp', r.choice(['==', '<', '!=', '>=']), I64, a, b]

    def branches(self, makers):
        """What each of `makers` gives, of which only one runs. What one of them moved is moved after it."""
        count = len(self.vars)
        saved, self.outer, self.leaving = (self.outer, self.leaving), count, False
        before = [set(v.moved) for v in self.vars]
        after = [set() for _ in before]
        ends = 0
        out = []
        for m in makers:
            for v, moved in zip(self.vars, before):
                v.moved = set(moved)
            self.left = False
            out.append(m())
            del self.vars[count:]
            if self.left:
                ends += 1
            else:
                for v, moved in zip(self.vars, after):
                    moved |= v.moved
        self.outer, self.leaving = saved
        self.left = ends == len(out)
        for v, moved, was in zip(self.vars, after, before):
            moved = was if ends == len(out) else moved
            v.moved = {p for p in moved if not any(q != p and inside(p, q) for q in moved)}
        return out

    def pure_call(self, t, depth):
        """A call of a function that can be anywhere in an expression."""
        fns = [f for f in self.fns if f.ret == t and not f.h and not f.waits]
        return self.call(self.r.choice(fns), depth) if fns else None

    def call(self, f, depth, mine=None):
        """A call of `f`, or `None` if there is nothing for an `inout`. `mine`: a place that it gets."""
        r = self.r
        inouts = []
        for _, conv, t in f.params:
            if conv == 'inout':
                found = self.some_place(lambda u: u == t, lambda v, p: self.writable(v, p) and v.name not in [x[0].name for x in inouts])
                if not found or mine and found[0] is mine[0]:
                    return None
                inouts.append(found)
        lent_out, lent = self.lent_out, len(self.lent)
        self.lent_out = lent_out | {v.name for v, _, _ in inouts}
        out = []
        for _, conv, t in f.params:
            e = None
            if conv == 'inout':
                v, p, _ = inouts.pop(0)
                e = ['use', t, v.name, p, 'inout']
            elif mine and mine[2] == t and self.readable(*mine[:2]):
                if conv == 'move':
                    e = self.use(t, *mine[:2])
                else:
                    e = ['use', t, mine[0].name, mine[1], 'ref']
                    self.lent.append((mine[0].name, mine[1]))
                mine = None
            elif conv == 'let' and r.random() < 0.75:
                found = self.some_place(lambda u: u == t, self.readable)
                if found:
                    e = ['use', t, found[0].name, found[1], 'ref']
                    self.lent.append((found[0].name, found[1]))
            e = e or self.expr(t, depth)
            if conv == 'let' and e[0] == 'use' and e[4] == 'bits':
                self.lent.append((e[2], e[3]))
            out.append(e)
        self.lent_out = lent_out
        del self.lent[lent:]
        return ['call', f.ret, f, out]

    def patterns(self, t, depth):
        """Patterns that cover all values of `t`, each with the variables it makes."""
        r, types = self.r, self.types
        out = []
        for i in range(types.count(t)):
            fields = types.fields(t, i)
            inner = [k for k, f in enumerate(fields) if types.is_enum(f)]
            deep = r.choice(inner) if inner and depth and r.random() < 0.5 else None
            for sub, names in self.patterns(fields[deep], depth - 1) if deep is not None else [(None, [])]:
                names, pats = list(names), []
                for k, f in enumerate(fields):
                    if k == deep:
                        pats.append(sub)
                    elif r.random() < 0.15:
                        pats.append(('_',))
                    else:
                        names.append((self.name('m'), f))
                        pats.append(('is', names[-1][0]))
                out.append((('of', t, i, pats), names))
        if len(out) > 2 and r.random() < 0.3:
            del out[r.randint(1, len(out) - 1):]
            out.append((('_',), []))
        return out

    def match(self, body):
        r = self.r
        found = self.places(self.types.is_enum, self.readable)
        if not found:
            return None
        # Payloads that can be moved are the interesting ones.
        mine = [x for x in found if not x[1] and self.movable(*x[:2])]
        v, p, t = r.choice(mine if mine and r.random() < 0.8 else found)
        # A part of something else is only lent to a `match`.
        owned = not p and self.movable(v, p)
        arms = self.patterns(t, 1)
        moved = []

        def arm(names):
            made = [Var(n, f, 'own' if owned else 'ref', False, self.depth) for n, f in names]
            self.vars.extend(made)
            e = body()
            moved.extend(m for m in made if m.lost)
            return e
        was, v.hidden = v.hidden, True
        bodies = self.branches([lambda names=names: arm(names) for _, names in arms])
        v.hidden = was
        if moved:
            self.move(v, p)
        return [t, v.name, p, [[pat, b] for (pat, _), b in zip(arms, bodies)]]

    # --- statements

    def block(self, n, loop):
        """`n` statements. Their variables end with them."""
        out = []
        count = len(self.vars)
        self.inner += 1
        for _ in range(n):
            out.extend(self.statement(loop) or [])
        self.inner -= 1
        self.read_all(count, out)
        del self.vars[count:]
        return out

    def read_all(self, count, out):
        """A variable that nothing reads is an error."""
        for v in self.vars[count:]:
            if v.mutable and self.readable(v, ()) and not reads(out, v.name):
                out.append(['mix', ['dg', v.t, v.name, ()]])

    def let(self, t, e, mutable=None):
        v = Var(self.name(), t, 'own', self.r.random() < 0.7 if mutable is None else mutable, self.depth)
        self.vars.append(v)
        return ['let', v.mutable, v.name, t, e]

    def some_type(self):
        if self.r.random() < 0.12:
            return ('n', 'P', ())
        fns = [f.ret for f in self.fns if f.ret[0] != 'p']
        return self.r.choice(fns) if fns and self.r.random() < 0.5 else self.any_type()

    def statement(self, loop):
        r = self.r
        self.budget -= 1
        kinds = {'let': 20, 'mix': 12, 'assign': 13, 'copied': 7, 'shuffle': 6, 'twins': 7, 'call': 11, 'if': 7, 'for': 6, 'match': 7, 'closure': 4, 'lists': 3,
                 'defer': 2, 'swap': 2, 'take_apart': 2}
        kind = r.choices(list(kinds), kinds.values())[0] if self.budget >= 0 else 'mix'
        if kind == 'let':
            t = self.some_type()
            return [self.let(t, self.expr(t))]
        if kind == 'mix':
            return [['mix', ['ife', I64, self.cond(), ['lit', I64, 5], ['lit', I64, 6]] if r.random() < 0.3 else self.number(2)]]
        return getattr(self, 'do_' + kind)(loop)

    def leave(self, loop):
        """The end of a block that does not go on after it."""
        if loop and self.r.random() < 0.6:
            out = [[self.r.choice(['break', 'continue'])]]
        else:
            out = [['ret', self.result()]]
        self.left = True
        return out

    def result(self):
        """The value of the function, at its end or an early one."""
        r, t = self.r, self.fn.ret
        self.leaving = True
        same = [v for v in self.vars if v.t == t and self.readable(v, ())]
        if same and self.types.is_record(t) and r.random() < 0.5:
            # Made of the parts of a parameter, maybe in another order.
            e = self.changed(r.choice(same), (), t)
        elif t[0] in 'or' and r.random() < 0.85:
            is_bad = r.random() < 0.2
            variant = int(is_bad == (t[0] == 'r'))
            e = ['new', t, variant, [self.expr(f) for f in self.types.fields(t, variant)]]
        else:
            e = self.expr(t)
        self.leaving = False
        return e

    def do_if(self, loop):
        r = self.r
        c = self.cond()

        # One way goes on.
        def body(may_leave):
            out = self.block(r.randint(1, 3), loop)
            return out + self.leave(loop) if may_leave and r.random() < 0.35 else out
        return [['if', c, *self.branches([lambda: body(True), lambda: body(False) if r.random() < 0.5 else []])]]

    def loop(self, name, t, kind, n):
        """The body of a loop with the variable `name`."""
        self.depth += 1
        outer, self.outer = self.outer, len(self.vars)
        before = [set(v.moved) for v in self.vars]
        self.vars.append(Var(name, t, kind, False, self.depth))
        # The parts of what each round owns can be moved, those of a lent element not.
        self.outer += kind != 'own'
        body = self.block(n, True)
        self.vars.pop()
        # What got a value again may not have it, if the loop never ran.
        for v, moved in zip(self.vars, before):
            v.moved |= moved
        self.depth -= 1
        self.outer = outer
        return body

    def do_for(self, loop):
        if self.depth == 2:
            return None
        name = self.name('i')
        return [['for', name, self.r.randint(0, 4), self.loop(name, I64, 'ref', self.r.randint(2, 4))]]

    def do_match(self, loop):
        first = [True]

        def body():
            out = self.block(self.r.randint(1, 2), loop)
            may, first[0] = not first[0], False
            return out + self.leave(loop) if may and self.r.random() < 0.15 else out
        m = self.match(body)
        return m and [['match', *m]]

    def do_swap(self, loop):
        found = self.places(lambda t: t[0] != 'p', self.writable)
        pairs = [(a, b) for a in found for b in found if a[2] == b[2] and a[0] is not b[0]]
        if not pairs:
            return None
        (a, p, _), (b, q, _) = self.r.choice(pairs)
        return [['swap', a.name, p, b.name, q]]

    def do_take_apart(self, loop):
        t = ('t', (self.some_type(), self.some_type()))
        e = self.expr(t)
        lets = [self.let(u, None, False) for u in t[1]]
        return [['letn', [x[2] for x in lets], t, e]]

    def do_assign(self, loop):
        r = self.r
        found = self.places(lambda t: True, self.fits)
        big = [x for x in found if x[2][0] != 'p']
        if not found:
            return None
        v, p, t = r.choice(big if big and r.random() < 0.8 else found)
        # Its old value is often a part of the new one.
        self.target = (v.name, p)
        e = self.changed(v, p, t) if t[0] != 'p' and self.readable(v, p) and r.random() < 0.6 else self.expr(t)
        self.target = None
        self.filled(v, p)
        # An error in Pado.
        if e[0] == 'use' and e[2:4] == [v.name, p]:
            e = self.make(t, 1)
        return [['set', v.name, p, t, e]]

    def changed(self, v, p, t):
        """A value of type `t` from the one in `v` at `p`."""
        r, types = self.r, self.types
        fns = [f for f in self.fns if f.ret == t and not f.h and not f.waits and any(u == t and c != 'inout' for _, c, u in f.params)]
        if fns and r.random() < 0.6:
            e = self.call(r.choice(fns), 1, (v, p, t))
            if e:
                return e
        if not types.is_record(t):
            return self.expr(t)
        # Its parts change places.
        fields = types.fields(t)
        free = list(range(len(fields)))
        r.shuffle(free)
        args = []
        for f in fields:
            same = [i for i in free if fields[i] == f and self.readable(v, p + (i,))]
            e = None
            if same and r.random() < 0.85:
                self.target = (v.name, p + (same[0],))
                e = self.use(f, v, p + (same[0],))
                free.remove(same[0])
            self.target = None
            args.append(e or self.make(f, 1))
        return ['new', t, 0, args]

    def do_copied(self, loop):
        """A copy, a change of one of the two, and a look at both."""
        r, types = self.r, self.types
        found = self.some_place(lambda t: t[0] in 'nt' and types.has(t, 'Clone'), self.readable)
        if not found:
            return None
        v, p, t = found
        out = [self.let(t, ['use', t, v.name, p, 'bits' if types.has(t, 'Copy') and r.random() < 0.7 else 'copy'], True)]
        w = self.vars[-1]
        side, at = (v, p) if self.writable(v, p) and r.random() < 0.5 else (w, ())
        q, u = r.choice(list(self.parts(t)))
        if r.random() < 0.7:
            out.append(['set', side.name, at + q, u, self.make(u, 2)])
        # That may have moved parts of them.
        both = [(w, ()), (v, p)]
        if all(self.readable(*x) for x in both):
            for op, trait in [('==', 'Eq'), ('<', 'Ord')]:
                if types.has(t, trait):
                    c = ['cmp', op, t, *(['use', t, x.name, y, 'ref'] for x, y in both)]
                    out.append(['mix', ['ife', I64, c, ['lit', I64, 1], ['lit', I64, 2]]])
        return out + [['mix', ['dg', t, x.name, y]] for x, y in both if self.readable(x, y)]

    def do_shuffle(self, loop):
        """Some variables of one type that are copied, moved and changed in turn: which of them can share
        memory depends on the order."""
        r, types = self.r, self.types
        wanted = [t for t in [self.some_type() for _ in range(8)] if types.is_record(t) or types.is_enum(t)]
        if not wanted:
            return None
        t = max(wanted[:3], key=types.words)
        out = [self.let(t, self.expr(t), True) for _ in range(r.randint(2, 3))]
        group = self.vars[-len(out):]


        def step():
            v, w = r.sample(group, 2)
            x = r.random()
            if x < 0.4:
                if self.fits(v, ()) and self.readable(w, ()):
                    e = self.use(t, w, ())
                    if e:
                        self.filled(v, ())
                        return ['set', v.name, (), t, e]
            elif x < 0.65:
                p, u = r.choice(list(self.parts(t)))
                if p and self.writable(v, p):
                    e = self.use(u, w, p) if self.readable(w, p) and r.random() < 0.4 else None
                    return ['set', v.name, p, u, e or self.make(u, 1)]
            elif x < 0.85:
                if self.fits(v, ()):
                    self.target = (v.name, ())
                    e = self.changed(v, (), t) if self.readable(v, ()) else self.expr(t)
                    self.target = None
                    self.filled(v, ())
                    return ['set', v.name, (), t, self.make(t, 1) if e[0] == 'use' and e[2] == v.name else e]
            found = [(p, u) for p, u in self.parts(t) if self.readable(v, p)]
            if found:
                p, u = r.choice(found)
                return ['mix', ['dg', u, v.name, p]]
        for _ in range(r.randint(5, 10)):
            if r.random() < 0.2:
                out.append(['if', self.cond(), *self.branches([lambda: [s for s in [step(), step()] if s], lambda: []])])
            else:
                out += filter(None, [step()])
        return out + [['mix', ['dg', t, v.name, ()]] for v in group if self.readable(v, ())]

    def do_twins(self, loop):
        """Compares two values that differ in one place, or in none."""
        r, types = self.r, self.types
        wanted = [t for t in [self.some_type() for _ in range(12)] if t[0] != 'p' and types.has(t, 'Eq')]
        if not wanted:
            return None
        t = r.choice(wanted)
        held, self.vars = self.vars, []
        a = self.make(t, 3)
        self.vars = held
        # The functions in it stay the same ones.
        same = lambda x: [same(y) for y in x] if isinstance(x, list) else x
        b = same(a)
        leaves = [x for x in nodes(b) if x[0] == 'lit']
        if leaves and r.random() < 0.8:
            x = r.choice(leaves)
            others = [w for w in self.words if x[1] == TEXT and w != x[2] and len(w) == len(x[2])]
            x[2] = r.choice(others) if others else r.choice(self.words) if x[1] == TEXT else self.lit(x[1])[2]
        out = [self.let(t, a, False), self.let(t, b, False)]
        v, w = self.vars[-2:]
        for op in ['==', '!='] + ['<', '>='] * types.has(t, 'Ord'):
            c = ['cmp', op, t, ['use', t, v.name, (), 'ref'], ['use', t, w.name, (), 'ref']]
            out.append(['mix', ['ife', I64, c, ['lit', I64, 1], ['lit', I64, 2]]])
        return out

    def do_call(self, loop):
        """A call that may add to `h`, may wait, and may have a `?`."""
        r = self.r
        fns = [f for f in self.fns if (self.fn.h or not f.h) and (self.fn.waits or not f.waits)]
        if not fns:
            return None
        end = self.fn.ret[0]
        failing = [f for f in fns if end in 'or' and f.ret[0] == end]
        f = r.choice(failing if failing and r.random() < 0.7 else fns)
        e = self.call(f, 2)
        if not e:
            return None
        t = f.ret
        if f in failing and r.random() < 0.85:
            t, e = t[1], ['try', t[1], e]
        found = self.some_place(lambda u: u == t, self.fits)
        if not found or r.random() < 0.5:
            return [self.let(t, e)]
        v, p, _ = found
        self.filled(v, p)
        return [['set', v.name, p, t, e]]

    def everything(self, t):
        """`t` and all types in it."""
        yield t
        if self.types.is_enum(t) or self.types.is_record(t):
            for i in range(self.types.count(t) if self.types.is_enum(t) else 1):
                for f in self.types.fields(t, i):
                    yield from self.everything(f)
        elif t[0] in 'bl':
            yield from self.everything(t[1])

    def do_closure(self, loop):
        r = self.r
        how = r.choice(['read', 'move', 'inout'])
        ok = {'read': self.readable, 'move': self.movable, 'inout': self.writable}[how]
        # After a closure that can change a list, nothing is known about its length.
        found = [v for v in self.vars if ok(v, ()) and not (how == 'inout' and "'l'" in repr(list(self.everything(v.t)))) and v.t[0] != 'p' and (how != 'move' or not self.types.has(v.t, 'Copy'))]
        if not found:
            return None
        v = r.choice(found)
        name = self.name('c')
        change = None
        if how == 'inout':
            p, t = r.choice(list(self.parts(v.t)))
            others, self.vars = self.vars, []
            change = [p, t, self.make(t, 1)]
            self.vars = others
        if how == 'move':
            self.move(v, ())
        p, t = r.choice(list(self.parts(v.t)))
        out = [['fnk', name, how, v.name, how == 'move' and r.random() < 0.5, ['dg', t, v.name, p], change]]
        return out + [['mix', ['kc', name, self.lit(I64)]] for _ in range(r.randint(1, 2))]

    def do_lists(self, loop):
        r = self.r
        found = self.some_place(lambda t: t[0] == 'l', self.readable)
        if not found or self.depth == 2:
            return None
        v, p, t = found
        if self.writable(v, p) and r.random() < 0.4:
            lent_out, self.lent_out = self.lent_out, self.lent_out | {v.name}
            e = self.expr(t[1], 2)
            self.lent_out = lent_out
            return [['push', v.name, p, e]]
        owned = self.movable(v, p) and r.random() < 0.6
        if owned:
            self.move(v, p)
        name = self.name('e')
        hidden, v.hidden = v.hidden, True
        body = self.loop(name, t[1], 'own' if owned else 'ref', r.randint(1, 3))
        v.hidden = hidden
        return [['each', name, t[1], v.name, p, owned, body]]

    def do_defer(self, loop):
        found = [v for v in self.vars if self.readable(v, ()) and v.kind == 'own' and v.t[0] != 'p']
        if self.inner or not self.fn.h or not found:
            return None
        v = self.r.choice(found)
        v.kind = 'kept'
        return [['defer', ['dg', v.t, v.name, ()]]]

    # --- functions

    def start(self, f):
        self.fn, self.vars = f, []
        self.depth = self.inner = self.outer = 0
        self.lent, self.lent_out, self.target = [], frozenset(), None
        self.leaving = self.left = False

    def function(self, name):
        r = self.r
        f = Fn(name)
        self.start(f)
        f.waits, f.cold = r.random() < 0.2, r.random() < 0.6
        f.h = f.waits or r.random() < 0.4
        t = self.some_type() if r.random() < 0.3 else self.any_type()
        f.ret = r.choices([I64, ('r', t), ('o', t), t], [15, 25, 15, 45])[0]
        self.budget = r.randint(6, 22)
        for _ in range(r.randint(0, 4)):
            conv = r.choice(['let', 'move', 'move', 'move', 'inout'])
            t = f.ret if r.random() < (0.35 if f.params else 0.6) and f.ret[0] not in 'orp' else self.some_type() if r.random() < 0.8 else I64
            if conv == 'move' and t[0] == 'p':
                conv = 'let'
            p = Var(self.name('p'), t, {'let': 'ref', 'move': 'own', 'inout': 'inout'}[conv], conv != 'let', 0)
            self.vars.append(p)
            f.params.append((p.name, conv, t))
        while self.budget > 0:
            f.body.extend(self.statement(False) or [])
            if f.waits and r.random() < 0.3:
                f.body.append(['sleep'])
        self.read_all(0, f.body)
        f.body.append(['end', self.result()])
        self.fns.append(f)

    def program(self):
        for i in range(self.r.randint(6, 14)):
            self.function(f'f{i}')
        roots = []
        for f in self.fns[-6:] * 2:
            self.start(Fn('main'))
            lets, args = [], []
            for _, conv, t in f.params:
                e = self.make(t, 3)
                if conv == 'inout':
                    name = self.name('g')
                    lets.append(['let', True, name, t, e])
                    e = ['use', t, name, (), 'inout']
                args.append(e)
            shown = [['mix', ['dg', s[3], s[2], ()]] for s in lets]
            roots.append(lets + [['let', False, 'x', f.ret, ['call', f.ret, f, args]], ['mix', ['dg', f.ret, 'x', ()]]] + shown)
        return Program(self.types, roots)


class Program:
    def __init__(self, types, roots):
        self.types, self.roots = types, roots

    def functions(self):
        """Those that are called, each after the ones it calls."""
        out = []

        def walk(x):
            if isinstance(x, Fn):
                if x not in out:
                    walk(x.body)
                    out.append(x)
            elif isinstance(x, (list, tuple)):
                for y in x:
                    walk(y)
        walk(self.roots)
        return out

    def text(self):
        return Text(self).program()

    def expected(self):
        return Run(self).program()


# --- the program as text

class Text:
    def __init__(self, p):
        self.p, self.types = p, p.types
        self.digests, self.lists, self.used, self.vars = {}, {}, [], {}

    def note(self, t):
        """Puts the declared types in `t` into `used`."""
        if t[0] == 'n':
            for f in [f for v in self.types.decls[t[1]].variants for f in v] if t[1] not in self.used else []:
                self.note(f)
            if t[1] not in self.used:
                self.used.append(t[1])
        for a in t[2] if t[0] == 'n' else t[1] if t[0] == 't' else t[1:] if t[0] in 'orbl' else ():
            self.note(a)

    def ty(self, t):
        self.note(t)
        return self.types.text(t)

    def dg(self, t, at):
        if t[0] == 'p':
            return {'i64': '%s', 'i32': '%s.to_i64()', 'u8': '%s.to_i64()', 'bool': 'yes(%s)', 'char': '%s.to_u32().to_i64()'}[t[1]] % at
        if t[0] in 'Ds':
            return f'dg_d({at})' if t == D else f'dg_s({at}.as_str())'
        return f'{self.digests.setdefault(t, f"dg{len(self.digests)}")}({at})'

    def digest_fn(self, t, name):
        types, out = self.types, [f'fn {name}(x: {self.ty(t)}) -> i64 {{']
        if types.is_enum(t):
            out.append('    match x {')
            for i in range(types.count(t)):
                e = str(100 + i)
                fields = types.fields(t, i)
                for n, f in zip(NAMES, fields):
                    e = f'mix({e}, {self.dg(f, n)})'
                out.append(f'        {self.variant(t, i, list(NAMES[:len(fields)]))} => {e},')
            out.append('    }')
        elif t[0] == 'b':
            out.append(f'    mix(7, {self.dg(t[1], "x.value()")})')
        elif t[0] in 'la':
            out.append(f'    var d = 50\n    for e in {"x" if t[0] == "l" else "x[..]"} {{ d = mix(d, {self.dg(t[1] if t[0] == "l" else I64, "e")}) }}\n    d')
        else:
            out.append('    var d = 20')
            out.extend(f'    d = mix(d, {self.dg(f, "x" + self.step(t, i))})' for i, f in enumerate(types.fields(t)))
            out.append('    d')
        return '\n'.join(out + ['}'])

    def step(self, t, i):
        return f'[{i}]' if t[0] == 'a' else f'.{i}' if t[0] == 't' else f'.{NAMES[i]}'

    def place(self, name, path):
        t, out = self.vars[name], name
        for i in path:
            out += self.step(t, i)
            t = I64 if t[0] == 'a' else self.types.fields(t)[i]
        return out

    def variant(self, t, i, args, typed=False):
        name = ['None', 'Some'][i] if t[0] == 'o' else ['Ok', 'Err'][i] if t[0] == 'r' else f'{t[1]}.V{i}'
        if typed and t[0] in 'or':
            name = f'{self.ty(t)}.{name}'
        return name + (f'({", ".join(args)})' if args else '')

    def lit(self, t, v):
        if t in (TEXT, BOOL):
            return f'"{v}".to_string()' if t == TEXT else str(v).lower()
        if t == CHAR:
            return f"'{chr(v)}'" if v else "'\\0'"
        text = str(v) + ('' if t == I64 else t[1])
        return f'({text})' if v < 0 else text

    def new(self, t, variant, args):
        self.note(t)
        if t == D:
            return f'mk({self.e(args[0])})'
        if t == TEXT:
            return f'f"{{{self.e(args[0])}}}{args[1][2]}".to_string()'
        if t[0] == 'l':
            if not args:
                return f'{self.ty(t)}.new()'
            name = self.lists.setdefault((t, len(args)), f'ls{len(self.lists)}')
            return f'{name}({", ".join(self.e(a, True) for a in args)})'
        if t[0] == 'b':
            return f'Box.new({self.e(args[0], True)})'
        args = [self.e(a) for a in args]
        if t[0] in 'at':
            return ('[%s]' if t[0] == 'a' else '(%s)') % ', '.join(args)
        if self.types.is_enum(t):
            # A generic one is written with its types.
            return self.variant(('n', self.ty(t)) if t[0] == 'n' else t, variant, args, True)
        return f'{self.ty(t)}({", ".join(f"{n}: {a}" for n, a in zip(NAMES, args))})'

    def e(self, x, arg=False):
        """`arg`: for a `move` parameter, where a move is marked."""
        k = x[0]
        if k == 'lit':
            return self.lit(*x[1:])
        if k == 'new':
            return self.new(*x[1:])
        if k == 'use':
            _, t, name, path, how = x
            at = self.place(name, path)
            if how == 'copy' or how == 'bits' and arg and t[0] != 'p':
                return at + '.clone()'
            return '&' + at if how == 'inout' else 'move ' + at if how == 'move' and arg else at
        if k == 'call':
            f = x[2]
            args = ['io'] * f.waits + ['&h'] * f.h + [self.e(a, conv == 'move') for a, (_, conv, _) in zip(x[3], f.params)]
            return f'{f.name}({", ".join(args)})'
        if k == 'try':
            return self.e(x[2]) + '?'
        if k == 'bin':
            return f'({self.e(x[2])}).wrapping_{x[1]}({self.e(x[3])})'
        if k == 'dg':
            return self.dg(x[1], self.place(x[2], x[3]))
        if k == 'cmp':
            return f'({self.e(x[3])} {x[1]} {self.e(x[4])})'
        if k == 'text':
            at = self.place(x[2], x[3]) + '.as_str()'
            return f'({at} {x[1]} "{x[4]}")' if '=' in x[1] else f'{at}.{x[1]}("{x[4]}")'
        if k == 'ife':
            return f'if {self.e(x[2])} {{ {self.e(x[3])} }} else {{ {self.e(x[4])} }}'
        if k == 'matche':
            return f'match {self.place(x[3], x[4])} {{ {", ".join(f"{self.pattern(p)} => {{ {self.e(a)} }}" for p, a in x[5])} }}'
        if k == 'unbox':
            return self.e(x[2]) + '.into_inner()'
        assert k == 'kc'
        return f'{x[1]}({self.e(x[2])})'

    def pattern(self, p):
        if p[0] != 'of':
            return p[-1]
        _, t, i, subs = p
        for s, f in zip(subs, self.types.fields(t, i)):
            if s[0] == 'is':
                self.vars[s[1]] = f
        return self.variant(t, i, [self.pattern(s) for s in subs])

    def body(self, body, pad):
        return '{\n' + self.block(body, pad + '    ') + pad + '}'

    def block(self, body, pad):
        return ''.join(f'{pad}{self.statement(s, pad)}\n' for s in body)

    def statement(self, s, pad):
        k = s[0]
        if k == 'let':
            _, mutable, name, t, e = s
            text = self.e(e)
            self.vars[name] = t
            return f'{"var" if mutable else "let"} {name}: {self.ty(t)} = {text}'
        if k == 'letn':
            text = self.e(s[3])
            self.vars.update(zip(s[1], s[2][1]))
            return f'let ({", ".join(s[1])}) = {text}'
        if k == 'set':
            return f'{self.place(s[1], s[2])} = {self.e(s[4])}'
        if k == 'mix':
            return f'h = mix(h, {self.e(s[1])})'
        if k == 'if':
            return f'if {self.e(s[1])} {self.body(s[2], pad)}' + (f' else {self.body(s[3], pad)}' if s[3] else '')
        if k == 'for':
            self.vars[s[1]] = I64
            return f'for {s[1]} in 0..{s[2]} {self.body(s[3], pad)}'
        if k == 'each':
            _, name, t, v, p, owned, inner = s
            self.vars[name] = t
            return f'for {name} in {self.place(v, p)}{".into_iter()" if owned else ""} {self.body(inner, pad)}'
        if k == 'match':
            arms = ''.join(f'{pad}    {self.pattern(p)} => {self.body(b, pad + "    ")}\n' for p, b in s[4])
            return f'match {self.place(s[2], s[3])} {{\n{arms}{pad}}}'
        if k == 'swap':
            return f'swap(&{self.place(s[1], s[2])}, &{self.place(s[3], s[4])})'
        if k in ('ret', 'end'):
            return ('return ' if k == 'ret' else '') + self.e(s[1])
        if k == 'defer':
            return f'defer {{ h = mix(h, {self.e(s[1])}) }}'
        if k == 'sleep':
            return 'let _ = io.sleep(Duration.from_millis(0u64))'
        if k == 'push':
            return f'{self.place(s[1], s[2])}.push({self.e(s[3], True)})'
        if k == 'fnk':
            _, name, how, v, boxed, e, change = s
            first = f'{self.place(v, change[0])} = {self.e(change[2])}\n{pad}    ' if change else ''
            take = {'read': '', 'move': f'[move {v}]', 'inout': f'[&{v}]'}[how]
            f = f'fn{take}(k: i64) -> i64 {{\n{pad}    {first}({self.e(e)}).wrapping_add(k)\n{pad}}}'
            return f'let {name} = ' + (f'Box.new({f})' if boxed else f)
        return k

    def function(self, f):
        self.vars = {n: t for n, _, t in f.params}
        params = ['io: I'] * f.waits + ['inout h: i64'] * f.h
        params += [{'let': '', 'move': 'move ', 'inout': 'inout '}[c] + f'{n}: {self.ty(t)}' for n, c, t in f.params]
        # Without an `h` from its caller, what it finds is lost, but still computed.
        start = '' if f.h else '    var h = 0\n'
        head = f'fn {f.name}{"[I: Io]" * f.waits}({", ".join(params)}) -> {self.ty(f.ret)}'
        return f'{"@cold" if f.cold else "//"}\n{head} {{\n{start}{self.block(f.body, "    ")}}}\n'

    def list_fn(self, t, n, name):
        params = ', '.join(('' if t[1][0] == 'p' else 'move ') + f'a{i}: {self.ty(t[1])}' for i in range(n))
        pushes = ''.join(f'    l.push({"" if t[1][0] == "p" else "move "}a{i})\n' for i in range(n))
        return f'fn {name}({params}) -> {self.ty(t)} {{\n    var l = {self.ty(t)}.new()\n{pushes}    l\n}}'

    def declaration(self, d):
        text = lambda ts, names=False: ', '.join((f'{n}: ' if names else '') + self.types.text(t) for n, t in zip(NAMES, ts))
        derive = f'@derive({", ".join(d.derives)})\n' if d.derives else ''
        params = f'[{", ".join(d.params)}]' if d.params else ''
        inner = ', '.join(f'V{i}' + (f'({text(v)})' if v else '') for i, v in enumerate(d.variants)) if d.is_enum else text(d.variants[0], True)
        return f'{derive}{"enum" if d.is_enum else "type"} {d.name}{params} {{ {inner} }}'

    def program(self):
        fns = [self.function(f) for f in self.p.functions()]
        for i, body in enumerate(self.p.roots):
            self.vars = {}
            fns.append(f'@cold\nfn root{i}[I: Io](io: I, inout h: i64) {{\n{self.block(body, "    ")}}}\n')
        digests = []
        while len(digests) < len(self.digests):
            digests.append(self.digest_fn(*list(self.digests.items())[len(digests)]))
        lists = [self.list_fn(t, n, name) for (t, n), name in self.lists.items()]
        roots = ''.join(f'    h = 0\n    root{i}(io, &h)\n    unsafe {{ fz_out(h) }}\n' for i in range(len(self.p.roots)))
        proof_fn, proof_call = self.proof_patterns()
        blocks = '(alloc_count() - dealloc_count()).wrapping_to_i64()'
        main = f'fn main() {{\n    let io = EventedIo.new()\n    let before = {blocks}\n    var h = 0\n{roots}{proof_call}    unsafe {{ fz_end({blocks} - before) }}\n}}\n'
        return '\n'.join([HEAD, *(self.declaration(self.types.decls[n]) for n in self.used), *digests, *lists, *fns, proof_fn, main])

    def proof_patterns(self):
        """Exercises the 8 prover patterns with seed-derived inputs so PADO_CHECK_PROOFS=1 validates them."""
        n = (len(self.p.roots) + len(self.p.functions())) % 7 + 2
        k = n // 2
        fn_code = f'''@derive(Id, Copy, Eq)
type FzId {{ n: u32 }}
type FzBox {{ xs: List[i64] }}
fn fz_need(xs: Slice[i64], i: usize) -> i64 requires i < xs.len() {{ xs[i] }}
fn fz_proofs() -> i64 {{
    var h = 0i64
    let txt = "ab=cde"
    match txt.as_bytes().find_byte(61u8) {{ Some(i) => {{ h = mix(h, txt.as_bytes()[i].to_i64()) }}, None => {{}} }}
    match txt.find("=") {{ Some(i) => {{ h = mix(h, txt[..i].byte_len().wrapping_to_i64() + txt[i + 1..].byte_len().wrapping_to_i64()) }}, None => {{}} }}
    var a = List[i64].filled({n}usize, 0)
    var b = List[i64].filled({n}usize, 0)
    for i in 0usize..a.len() {{ a[i] = i.wrapping_to_i64() * 2 + 1\n b[i] = i.wrapping_to_i64() + 3 }}
    match a.as_slice().index_of(3) {{ Some(i) => {{ h = mix(h, a.as_slice()[i]) }}, None => {{}} }}
    if a.len() == b.len() {{
        for (i, x) in a.iter().enumerate() {{ h = mix(h, x + b[i]) }}
    }}
    var lo = 0usize
    var hi = a.len()
    while lo < hi {{
        let mid = lo + (hi - lo) / 2
        if a[mid] < 5 {{ lo = mid + 1 }} else {{ hi = mid }}
    }}
    h = mix(h, lo.wrapping_to_i64())
    var out = List[i64].filled({n}usize, 0)
    if out.len() >= a.len() {{
        var cnt = 0usize
        for i in 0usize..a.len() {{
            if a[i] > 1 {{
                out[cnt] = a[i]
                cnt += 1
            }}
        }}
        h = mix(h, cnt.wrapping_to_i64())
    }}
    let sm = out.as_slice_mut()
    let slen = sm.len()
    if {k}usize <= slen {{
        if {k}usize < slen {{ h = mix(h, fz_need(sm.as_slice(), {k}usize)) }}
        let (lpart, rpart) = sm.split_at_mut({k}usize)
        for i in 0usize..{k}usize {{ h = mix(h, lpart[i]) }}
        for i in 0usize..slen - {k}usize {{ h = mix(h, rpart[i]) }}
    }}
    var g = FzBox(xs: List[i64].filled({n}usize, 1))
    par for i in 0usize..g.xs.len() {{ g.xs[i] = 2 }}
    h = mix(h, g.xs[checked 0])
    var tbl = Table[FzId, i64].new()
    for i in 0usize..{n}usize {{ let _ = tbl.push(i.wrapping_to_i64() + 1) }}
    for id in tbl.ids() {{
        h = mix(h, tbl[id])
        tbl[id] = tbl[id] + 1
        let _ = tbl.push(0)
    }}
    h
}}
'''
        return fn_code, '    let _ = fz_proofs()\n'


# --- what the program does

class Return(Exception):
    pass


class Break(Exception):
    pass


class Continue(Exception):
    pass


class Run:
    """Values are numbers and text as in Python, ('D', n), and lists of the parts of the others, with the
    number of the variant first in an enum. Python compares and orders them as the derived code must."""

    def __init__(self, p):
        self.p, self.types = p, p.types
        self.made = self.steps = 0

    def copy(self, v):
        self.made += isinstance(v, tuple)
        return [self.copy(x) for x in v] if isinstance(v, list) else v

    def digest(self, t, v):
        k = t[0]
        if k == 'p':
            return (1 if v else 2) if t == BOOL else v
        if k == 'D':
            return v[1]
        if k == 's':
            d, parts = len(v), [(I64, ord(c)) for c in v]
        elif self.types.is_enum(t):
            d, parts = 100 + v[0], zip(self.types.fields(t, v[0]), v[1:])
        elif k in 'bla':
            d, parts = 7 if k == 'b' else 50, [(I64 if k == 'a' else t[1], x) for x in v]
        else:
            d, parts = 20, zip(self.types.fields(t), v)
        for f, x in parts:
            d = mix(d, self.digest(f, x))
        return d

    def cell(self, name, path):
        """The list that a place is in, and its index there."""
        at, i = self.env[name]
        for p in path:
            at, i = at[i], p
        return at, i

    def get(self, name, path):
        at, i = self.cell(name, path)
        return at[i]

    def put(self, name, path, v):
        at, i = self.cell(name, path)
        at[i] = v

    def tick(self):
        self.steps += 1
        if self.steps > MOST_STEPS:
            raise TooLong

    def e(self, x):
        self.tick()
        k = x[0]
        if k == 'lit':
            return x[2]
        if k == 'new':
            t, variant, args = x[1:]
            vs = [self.e(a) for a in args]
            if t == D:
                self.made += 1
                return ('D', vs[0])
            if t == TEXT:
                return str(vs[0]) + vs[1]
            return [variant, *vs] if self.types.is_enum(t) else vs
        if k == 'use':
            _, _, name, path, how = x
            if how == 'inout':
                return self.cell(name, path)
            v = self.get(name, path)
            return self.copy(v) if how in ('copy', 'bits') else v
        if k == 'call':
            return self.call(x[2], [self.e(a) for a in x[3]])
        if k == 'try':
            v = self.e(x[2])
            is_option = x[2][1][0] == 'o'
            if v[0] == int(is_option):
                return v[1]
            raise Return(v)
        if k == 'bin':
            a, b = self.e(x[2]), self.e(x[3])
            return wrap({'add': a + b, 'sub': a - b, 'mul': a * b}[x[1]])
        if k == 'dg':
            return self.digest(x[1], self.get(x[2], x[3]))
        if k == 'cmp':
            a, b = self.e(x[3]), self.e(x[4])
            return a == b if x[1] == '==' else a != b if x[1] == '!=' else a < b if x[1] == '<' else a >= b
        if k == 'text':
            v, s = self.get(x[2], x[3]), x[4]
            return {'==': v == s, '!=': v != s, 'starts_with': v.startswith(s), 'ends_with': v.endswith(s)}[x[1]]
        if k == 'ife':
            return self.e(x[3] if self.e(x[2]) else x[4])
        if k == 'matche':
            return self.e(self.arm(self.get(x[3], x[4]), x[5]))
        if k == 'unbox':
            return self.e(x[2])[0]
        assert k == 'kc'
        v, e, change = self.env[x[1]]
        arg = self.e(x[2])
        if change:
            self.put(v, change[0], self.e(change[2]))
        return wrap(self.e(e) + arg)

    def arm(self, v, arms):
        return next(body for pattern, body in arms if self.matches(pattern, [v], 0))

    def matches(self, p, at, i):
        if p[0] == 'is':
            self.env[p[1]] = (at, i)
        return p[0] != 'of' or at[i][0] == p[2] and all(self.matches(s, at[i], n + 1) for n, s in enumerate(p[3]))

    def call(self, f, args):
        saved = self.env, self.h, self.defers
        self.env = {n: a if conv == 'inout' else ([a], 0) for (n, conv, _), a in zip(f.params, args)}
        self.defers = []
        self.h = self.h if f.h else 0
        try:
            out = self.block(f.body)
        except Return as r:
            out = r.args[0]
        for e in reversed(self.defers):
            self.h = mix(self.h, self.e(e))
        h = self.h
        self.env, self.h, self.defers = saved
        self.h = h if f.h else self.h
        return out

    def loop(self, name, values, body):
        for v in values:
            self.env[name] = ([v], 0)
            try:
                self.block(body)
            except Break:
                break
            except Continue:
                pass

    def block(self, body):
        """Gives the value of its `end`."""
        out = None
        for s in body:
            self.tick()
            k = s[0]
            if k == 'let':
                self.env[s[2]] = ([self.e(s[4])], 0)
            elif k == 'letn':
                v = self.e(s[3])
                self.env.update((n, (v, i)) for i, n in enumerate(s[1]))
            elif k == 'set':
                self.put(s[1], s[2], self.e(s[4]))
            elif k == 'mix':
                self.h = mix(self.h, self.e(s[1]))
            elif k == 'if':
                self.block(s[2] if self.e(s[1]) else s[3])
            elif k == 'for':
                self.loop(s[1], range(s[2]), s[3])
            elif k == 'each':
                self.loop(s[1], list(self.get(s[3], s[4])), s[6])
            elif k == 'match':
                self.block(self.arm(self.get(s[2], s[3]), s[4]))
            elif k == 'swap':
                a, b = self.get(s[1], s[2]), self.get(s[3], s[4])
                self.put(s[1], s[2], b)
                self.put(s[3], s[4], a)
            elif k == 'ret':
                raise Return(self.e(s[1]))
            elif k == 'end':
                out = self.e(s[1])
            elif k == 'break':
                raise Break
            elif k == 'continue':
                raise Continue
            elif k == 'defer':
                self.defers.append(s[1])
            elif k == 'push':
                self.get(s[1], s[2]).append(self.e(s[3]))
            elif k == 'fnk':
                self.env[s[1]] = (s[3], s[5], s[6])
        return out

    def program(self):
        out = []
        for body in self.p.roots:
            self.env, self.h, self.defers = {}, 0, []
            self.block(body)
            out.append(str(self.h))
        return '\n'.join(out + [f'made {self.made} left 0 blocks 0'])


def program(seed):
    """The program of a seed, and what it prints."""
    for again in range(100):
        p = Gen(seed * 100 + again).program()
        try:
            return p, p.expected()
        except TooLong:
            pass
    raise TooLong


# --- smaller programs that still fail

def simplest(types, t):
    """The smallest value of a type."""
    if t[0] == 'p':
        return ['lit', t, t == BOOL and False or 0]
    if t == TEXT:
        return ['lit', t, '']
    if t == D or t[0] == 'a':
        return ['new', t, 0, [['lit', I64, 0] for _ in range(1 if t == D else t[1])]]
    if t[0] == 'l':
        return ['new', t, 0, []]
    if t[0] == 'b':
        return ['new', t, 0, [simplest(types, t[1])]]
    i = min(range(types.count(t)), key=lambda i: sum(map(types.words, types.fields(t, i)))) if types.is_enum(t) else 0
    return ['new', t, i, [simplest(types, f) for f in types.fields(t, i)]]


BODIES = {'if': [2, 3], 'for': [3], 'each': [6]}


def edits(p):
    """Ways to make the program smaller, the ones that take away most first. Each does it, and gives what undoes it."""
    def replace(at, i, new):
        def do():
            old = at[i]
            at[i] = new
            return lambda: at.__setitem__(i, old)
        return do

    def cut(body, i, n, new=()):
        def do():
            old = list(body)
            body[i:i + n] = new
            return lambda: body.__setitem__(slice(None), old)
        return do
    out = [cut(p.roots, i, 1) for i in range(len(p.roots))] if len(p.roots) > 1 else []
    small = []

    def expr(at, i):
        x = at[i]
        if not (isinstance(x, list) and x):
            return
        k = x[0]
        if k in ('use', 'call', 'ife', 'matche', 'unbox', 'try', 'new') and x[-1] not in ('ref', 'inout'):
            new = simplest(p.types, x[1])
            if x != new:
                small.append(replace(at, i, new))
        if k in ('ife', 'matche'):
            small.extend(replace(at, i, y) for y in (x[3:5] if k == 'ife' else [a[1] for a in x[5]]))
        if k in ('bin', 'dg', 'cmp', 'text'):
            small.append(replace(at, i, ['lit', I64, 0] if k in ('bin', 'dg') else ['lit', BOOL, True]))
        if k == 'matche':
            for a in x[5]:
                expr(a, 1)
        for n, y in enumerate(x):
            if isinstance(y, list) and k in ('new', 'call') and n == 3:
                for j in range(len(y)):
                    expr(y, j)
            elif isinstance(y, list) and k != 'matche':
                expr(x, n)

    def block(body):
        n = len(body)
        while n > 1:
            n //= 2
            out.extend(cut(body, i, n) for i in range(0, len(body), n) if n > 1)
        for i, s in enumerate(body):
            if s[0] != 'end':
                out.append(cut(body, i, 1))
            inner = [s[j] for j in BODIES.get(s[0], [])] + ([a[1] for a in s[4]] if s[0] == 'match' else [])
            for b in inner:
                if s[0] in ('if', 'match'):
                    out.append(cut(body, i, 1, b))
                block(b)
            if not inner or s[0] == 'if':
                for j, y in enumerate(s):
                    if isinstance(y, list) and not (s[0] == 'if' and j > 1) and s[0] not in ('letn', 'fnk'):
                        expr(s, j)
            if s[0] == 'letn':
                expr(s, 3)
    for f in p.functions():
        if f.waits:
            def still(f=f):
                f.waits = False
                old, f.body = f.body, [s for s in f.body if s[0] != 'sleep']

                def undo():
                    f.waits, f.body = True, old
                return undo
            out.append(still)
        block(f.body)
    for b in p.roots:
        block(b)
    return out + small


def shrink(p, fails, tries):
    """Makes `p` smaller as long as `fails(p)`, with at most `tries` calls of it."""
    p = copy.deepcopy(p)
    changed = True
    while changed and tries > 0:
        changed = False
        i = 0
        ways = edits(p)
        while i < len(ways) and tries > 0:
            undo = ways[i]()
            tries -= 1
            if fails(p):
                changed = True
                ways = edits(p)
            else:
                undo()
                i += 1
    return p
