"""The type checker of `compiler/` (KS) against `crates/ks_sema` (Rust).

    python bench/sema/run.py compare [MUTANTS]   the errors of both must be the same, but for what KS says is open
    python bench/sema/run.py types [MUTANTS]     all types and values in the HIR of Rust, put into `compiler/check/types.ks` and
                                                 written back: the same text, and one id for each text
    python bench/sema/run.py heads [MUTANTS]     the signature of each function without type arguments and the fields of
                                                 each type in the HIR of Rust, and whether it needs a drop:
                                                 `compiler/check/heads.ks` has the same
    python bench/sema/run.py hir [MUTANTS]       the body of each function without type arguments in the HIR of Rust:
                                                 `compiler/check/hir.ks` has the same, or says that it is open
    python bench/sema/run.py access [MUTANTS]    their access lists
    python bench/sema/run.py threads [PROGRAMS]  1 and 6 threads find the same in these programs of each kind, with all bodies
    python bench/sema/run.py race                the time to check 52,000 generated lines and `new.ks` with all of `compiler/`: Rust, and KS with 1 and 6 threads
    python bench/sema/run.py edits [PROGRAMS]    after a change, KS checks a program again and from the start: both must say the same

Inputs and helpers are those of `bench/parser/run.py`: each .ks file as the root of a program, with the modules it
uses, and programs of one file. All output goes to `bench/parser/build`. What the two sides write is in
`rust/src/main.rs` and `new.ks`. Errors of the prover, which needs MIR, are in neither.

An *area* is a part of a file: a `use`, the head of a declaration, the body of a function; std is one too. An error
of Rust that KS does not have must be in an open area, and one that only KS has must repeat one with the same code and
text in an open area, since Rust says the same mistake once. All else is *different*, and the exit code is 1.
"""
import glob
import os
import random
import re
import shutil
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), 'parser'))
import run as parser  # noqa: E402


def check_std_list():
    """`compiler/parse/std_files.ks` has the files of std, which a KS program cannot list, in the order of Rust."""
    folder = os.path.join(parser.ROOT, 'crates', 'ks_sema', 'src', 'std')
    found = sorted(os.path.relpath(p, folder)[:-3].replace(os.sep, '/') for p in glob.glob(os.path.join(folder, '**', '*.ks'), recursive=True))
    listed = re.findall(r'"([\w/]+)"', parser.read(os.path.join(parser.ROOT, 'compiler', 'parse', 'std_files.ks')).split('= [')[1].split(']')[0])
    if sorted(listed) != found:
        sys.exit(f'compiler/parse/std_files.ks is not the list of std: {sorted(set(listed) ^ set(found))}')


def build():
    check_std_list()
    os.makedirs(parser.OUT, exist_ok=True)
    texts = [os.path.join(parser.HERE, 'lex', p) for p in ['inputs.ks', *parser.TEXTS]]
    folder = parser.gather('sema-new', os.path.join(parser.ROOT, 'compiler'), [os.path.join(HERE, 'new.ks'), os.path.join(HERE, 'type_text.ks'), os.path.join(HERE, 'hir_text.ks'), os.path.join(HERE, 'access_text.ks'), *texts])
    bench = os.path.join(parser.ROOT, 'bench')
    with ThreadPoolExecutor() as pool:
        ks = pool.submit(parser.build_ks, 'sema-ks', os.path.join(folder, 'new.ks'), False)
        parser.run(['cargo', 'build', '--release', '-p', 'sema-rust'], cwd=bench)
        ks.result()
    shutil.copy(os.path.join(bench, 'target', 'release', 'sema-rust.exe'), parser.exe('sema-rust'))


class Program:
    def __init__(self):
        self.modules, self.errors, self.areas = [], [], []


def read_dump(path):
    """The programs by name. An error is (file, place, text)."""
    programs = {}
    with open(path, encoding='utf-8', newline='\n') as f:
        for line in f:
            if line.startswith('== '):
                program = programs[line[3:-1]] = Program()
                continue
            kind, *rest = line[:-1].split('\t', 3 if line.startswith('error') else -1)
            if kind == 'module':
                program.modules.append(rest[0])
            elif kind == 'error':
                # The types of closures and functions have numbers, which are others in KS. Rust leaves them out in generic bodies.
                program.errors.append((rest[0], int(rest[1]), re.sub(r'\b(closure|fn)#\d+', r'\1', rest[2])))
            else:
                state, what, file, start, end = rest
                program.areas.append((state, what, file, int(start), int(end)))
    return programs


def code_of(error):
    return re.match(r'ParseError \{ code: "(\w+)"', error[2])[1]


def mistake(error):
    """The code and the text of an error, without its place."""
    return re.match(r'ParseError \{ code: "\w+", message: "(?:[^"\\]|\\.)*"', error[2])[0]


def is_flow(error):
    """Whether it is about what happened to a value before. Rust looks for these in each statement, and KS once a body has no other error."""
    return is_loan(error) or bool(re.search(r'code: "E0011", message: "(use of |cannot partially |cannot assign to |`\w+` is moved here)', error[2]))


def is_loan(error):
    """Whether it is about a view and what it borrows from. Rust finds only the first one of a function."""
    return code_of(error) in {'E0010', 'E0040', 'E0041'} or bool(re.search(
        r'message: "(region escape: (a value|a temporary value|`\w+`) |cannot (return|leave) a second-class view of|a closure passed to another function cannot store a view|.*closure cannot (return a view of a value it captured with|borrow outer variables: it captured a `Str`))', error[2]))


def difference(ks, rust):
    """What is different, or None, and how many errors of Rust are open.

    An error of `is_flow` is open if KS has one of another kind in that body. Rust stops a statement there: KS may have more errors in it."""
    if ks.modules != rust.modules:
        return f'modules: KS {ks.modules}, Rust {rust.modules}', 0
    size = {f: max(b for _, _, g, _, b in ks.areas if g == f) for _, _, f, _, _ in ks.areas}
    is_open, moved = {}, set()
    area_of = lambda file, at: [x for x in ks.areas if x[2] == file and (x[3] <= at < x[4] or at == x[4] == size[file])]
    other = {x for e in ks.errors if not is_flow(e) for x in area_of(e[0], e[1])}
    for e in rust.errors:
        file, at, text = e
        # The places of the fixes too: each has to be one in the file of the error.
        if any(int(end) > size.get(file, int(end)) for end in re.findall(r'span: Span \{ start: \d+, end: (\d+)', text)):
            return f'a place that is not in its file: {e}', 0
        areas = area_of(file, at)
        is_later = is_flow(e) and any(x in other for x in areas)
        # Rust looks for moves behind a `defer` and for loans in one pass, and KS for all moves first.
        is_later |= is_loan(e) and any('is moved here, but' in k[2] and set(areas) & set(area_of(k[0], k[1])) for k in ks.errors)
        is_open[e] = is_later or any(x[0] == 'open' for x in areas)
        if is_later:
            moved |= {x for x in areas if x[0] != 'done'}
    known = set(ks.errors)
    if len(known) != len(ks.errors):
        return 'KS has an error twice', 0
    missing = [e for e in rust.errors if e not in known]
    # Of two errors in one place the first counts: it can be one of a statement that Rust stopped earlier.
    extra = {e[:2] for e in ks.errors if e not in is_open and moved.intersection(area_of(e[0], e[1]))}
    # That a variable cannot change is said once: in KS at the first place, which Rust may not reach behind an error of `is_flow`.
    immutable = lambda e: re.findall(r'"cannot (?:pass immutable|mutate immutable(?: binding)?|call mutating method `\w+` on immutable) `(\w+)`', e[2])
    stops = [(e[1], area) for e in rust.errors if is_flow(e) for area in area_of(e[0], e[1])]
    told = [(name, area, e[1]) for e in ks.errors if e[:2] in extra for name in immutable(e) for area in area_of(e[0], e[1]) if any(at <= e[1] and area == a for at, a in stops)]
    # So is any other mistake that a body says once.
    said = [(mistake(e), area, e[1]) for e in ks.errors if e[:2] in extra for area in area_of(e[0], e[1]) if any(at <= e[1] and area == a for at, a in stops)]
    is_told = lambda e: any(name in immutable(e) and area in area_of(e[0], e[1]) and at < e[1] for name, area, at in told) or any(text == mistake(e) and area in area_of(e[0], e[1]) and at < e[1] for text, area, at in said)
    # The type of an arm in which Rust stopped at a moved value: KS stops at it or at the next arm, and Rust goes on behind it.
    end_of = lambda e: int(re.search(rf'span: Span \{{ start: {e[1]}, end: (\d+)', e[2])[1])
    around = [(end_of(e), area) for e in ks.errors if e[:2] in extra and '"`match` arm type mismatch' in e[2] for area in area_of(e[0], e[1]) if any(at < end_of(e) and area == a for at, a in stops)]
    is_behind = lambda e: any(area in area_of(e[0], e[1]) and end <= e[1] for end, area in around)
    for e in missing:
        if not is_open[e] and e[:2] not in extra and not is_told(e) and not is_behind(e):
            return f'only in Rust: {e}', 0
    later = {mistake(e) for e in missing}
    # Not hidden, but the same one with another place or hint.
    at = {(e[0], e[1], mistake(e)): e for e in missing}
    # Rust drops errors about missing types if any type is unknown.
    has_unknown = any('code: "E0005"' in e for e in later)
    # Of a body that is open KS may not know the first place where a variable that cannot change is changed.
    unknown = [(name, area, e[1]) for e in missing if is_open[e] for name in immutable(e) for area in area_of(e[0], e[1]) if area[0] == 'open']
    for e in ks.errors:
        if e not in is_open and any(name in immutable(e) and area in area_of(e[0], e[1]) and at < e[1] for name, area, at in unknown):
            continue
        if e not in is_open and has_unknown and 'code: "E0014"' in e[2]:
            continue
        if e not in is_open and (e[0], e[1], mistake(e)) in at:
            return f'KS has {e}, Rust {at[e[0], e[1], mistake(e)]}', 0
        # Rust stops at the error about a move, and KS goes on in the same statement.
        if e not in is_open and moved.intersection(area_of(e[0], e[1])):
            continue
        if e not in is_open and mistake(e) not in later:
            return f'only in KS: {e}', 0
    if [e for e in ks.errors if e in is_open] != [e for e in rust.errors if e in known]:
        return 'the errors are in another order', 0
    return None, len(missing)


def read_types(path):
    """For each program its lines, in order."""
    programs = {}
    with open(path, encoding='utf-8', newline='\n') as f:
        for line in f:
            if line.startswith('== '):
                lines = programs[line[3:-1]] = []
            else:
                lines.append(line[:-1])
    return programs


FIXED = {'()', 'Never', 'Str', 'unit', 'true', 'false', 'bool', 'char', 'f32', 'f64', 'isize', 'usize',
         *(f'{sign}{bits}' for sign in 'iu' for bits in (8, 16, 32, 64, 128))}
FIXED_COUNT = 23


def types(mutants):
    build()
    os.chdir(parser.ROOT)
    failed = False
    for name, texts in inputs_of(mutants).items():
        listed = parser.dump('sema-rust', parser.pack_file('sema', texts), 'types')
        rust = read_types(listed)
        if not rust:
            print(f'{name}: no program without errors')
            continue
        ks = read_types(parser.dump('sema-ks', listed, 'types'))
        different = []
        if not ks or list(ks) != list(rust):
            different.append('KS stopped, or has other programs')
        else:
            size = int(ks[list(ks)[-1]].pop())
            ids, texts_of = {}, {}
            for at, lines in rust.items():
                back = [line.split('\t', 1) for line in ks[at]]
                if [text for _, text in back] != lines:
                    different.append(f'{at}: {next(((a, b) for a, (_, b) in zip(lines, back) if a != b), "a line is missing")}')
                    continue
                for number, text in back:
                    if ids.setdefault(text, number) != number or texts_of.setdefault(number, text) != text:
                        different.append(f'{at}: id {number} for {text}, but {ids[text]}, and {texts_of[number]} has it')
            # What is inside of a type is a line too, so the pool has nothing else.
            if not different and size != FIXED_COUNT + len(set(ids) - FIXED):
                different.append(f'{size} ids for {len(set(ids) - FIXED)} texts besides the fixed ones')
        lines = [t for ts in rust.values() for t in ts]
        values = sum(bool(re.match(r'unit$|true$|false$|-?\d|char:|f32:|f64:|"|values?\[|array\[|variant ', t)) for t in set(lines))
        print(f'{name}: {len(rust):,} of {len(texts):,} programs have no error; {len(lines):,} lines, {len(set(lines)) - values:,} types and '
              f'{values:,} values, {len(different):,} different', flush=True)
        for d in different[:5]:
            print(f'  {d[:600]}')
        failed |= bool(different)
    sys.exit(1 if failed else 0)


USES = """use shapes|use shapes.Point|use shapes.Hidden|use shapes.Tone|use shapes.HiddenTone|use shapes.Area|use shapes.HiddenArea|use shapes.area
use shapes.secret|use shapes.LIMIT|use shapes.INNER|use shapes.nothing|use shapes.inner|use shapes.color|use shapes.color.red|use deep.inner
use deep.inner.area|use deep.inner.Tone|use deep.inner.Point|use std|use std.core|use std.core.List|use std.sync|use std.sync.Arc|use std.sync.List
use std.sync.Rc|use std.sync.nothing|use std.sync.Arc.new|use std.rc.Rc.Arc|use std.rc|use std.time.Some|use std.nothing|use std.nothing.Arc
use std.nothing.List|use std.collections.Deque|pub use shapes|pub use std.sync.Arc""".replace('\n', '|').split('|')
ITEMS = """type Point { x: i64 }|enum Point { A }|trait Point {}|fn Point() {}|comptime let Point: i64 = 1|extern "C" fn Point()|fn area() {}
extern "C" fn area()|fn shapes() {}|type Arc { x: i64 }|enum Tone { A }|type Some { x: i64 }|fn Err() {}|extern "C" fn Ok()|comptime let None: i64 = 1
type f16 { x: i64 }|fn u256() {}|type Slice { x: i64 }|enum i64 { A }|trait Str {}|type Never { x: i64 }|pub comptime {}
pub impl Point {}|pub type Tone { x: i64 }""".replace('\n', '|').split('|')


def use_programs():
    """Each two lines of `USES` and `ITEMS`, and some of more, in a folder with modules."""
    lines, r = USES + ITEMS, random.Random(1)
    several = [[a, b] for a in lines for b in lines] + [r.choices(lines, k=r.randint(3, 6)) for _ in range(1000)]
    return {f'bench/sema/modules/{i:05}.ks': '\n'.join(p) + '\n\nfn main() {}\n' for i, p in enumerate(several)}


TYPES = """i64|Str|()|Never|Nope|Point|shapes.Point|shapes.Hidden|shapes.Nope|shapes.area|shapes.LIMIT|nope.Point|sync.Arc[i64]|sync.List[i64]
sync.Rc[i64]|sync.nothing|sync.channel|Arc[i64]|Rc[i64]|Deque[i64]|List[i64]|List|List[i64, i64]|List[Nope]|List[4]|Map[Str, Hidden]|Option[Never]
Local|Local[i64]|One|One[i64]|One[Slice[i64]]|One[Nope]|One[4]|Wrong|List[Wrong]|Odd|Sized[3]|Sized[i64]|Tree|Endless|Choice|Alias|main|LEN
Slice|Slice[i64]|Slice[i64, i64]|Slice[4]|Slice[Slice[i64]]|Slice[Local]|SliceMut[Str]|List[Slice[i64]]|Option[Slice[i64]]|Box[Slice[u8]]
Array[i64, 4]|Array[i64]|Array|Array[4, i64]|Array[i64, Nope]|Array[i64, i64]|Array[i64, LEN]|Array[Slice[i64], 2]|Array[i64, shapes.LIMIT]
Simd[f32, 8]|Simd[f32, 3]|Simd[bool, 4]|Simd[Local, 4]|Simd[usize, 128]|Mask[i32, 4]|Mask[Str, 4]|Simd[Box[fn()], 4]|Simd[f32]|i64[i64]|Str[i64]|i64[Nope]|Str[Nope]|List[bool[4]]|Never[i64]
(i64, Str)|(i64, Nope)|(Slice[i64], i64)|((i64, Point), Hidden)|*i64|*Nope|*Slice[i64]|fn(i64) -> Str|fn(Nope)|fn() -> Nope|Box[fn(i64) -> i64]
Box[fn() + Sendable]|List[fn() + Sync]|List[fn() + Sendable + Sync]|Option[fn()]|extern "C" fn(i64) -> i64|extern "C" fn(Str)|Self|Self.Item|T|Local.Item|Self[i64]|Self.Item[i64]|T[i64]|T.Item[Nope]|Local.Item[i64]
MutexGuard[i64]|sync.MutexGuard[i64]|Chars|Option[Chars]|List[List[Option[(i64, Array[Point, 2])]]]|Result[Nope, Never]|Region""".replace('\n', '|').split('|')
PLACES = ['fn f(a: {}) {{}}', 'fn f(a: i64, b: {}, c: Nope) {{}}', 'fn f() -> {} {{ loop {{}} }}', 'type P {{ a: i64, pub b: {} }}', 'enum E {{ A, B(i64, {}) }}', 'enum E {{ A(b: {}) }}',
          'impl Local {{\n    fn m(self, a: {}) {{}}\n}}', 'impl Local {{\n    pub fn m() -> {} {{ loop {{}} }}\n}}', 'extern "C" fn f(a: {})', 'extern "C" fn f() -> {}',
          'fn f[T](a: {}, b: T) {{}}', 'type P[T] {{ a: {}, b: T }}', 'fn f(io: Io, a: {}) {{}}', 'comptime let C: {} = 1', 'fn f(a: One[{}]) {{}}', 'fn f(a: {}) requires a > 0 {{}}']
# Names in heads.
HEADS = """fn f[T, T](a: T) {}|fn f[i64](a: i64) {}|fn f[Slice](a: i64) {}|fn f[Some](a: Some) {}|fn f(a: i64, a: i64) {}|fn f(_: i64, _: i64) {}|fn f[comptime n: usize](n: i64) {}
fn f(Some: i64) {}|type P[T, U, T] { a: T }|type P[Self] { a: i64 }|enum E[f16] { A }|enum E { A, B, A }|enum E[T, T] { A, A }|type P { a: i64, a: i64 }
trait R[T] {}|trait R { type A; type A }|trait R {\\n    type i64\\n}|trait R {\\n    fn m(self)\\n    fn m(self)\\n}|trait R {\\n    type A\\n    fn m[A](self)\\n}
trait R {\\n    fn m[T, T](self)\\n}|trait R {\\n    fn m(self, a: i64, a: i64)\\n}|impl Local {\\n    fn m[T, T](self) {}\\n}|impl[T] One[T] {\\n    fn m[T](self) {}\\n}
impl[T, T] One[T] {\\n    fn m(self) {}\\n}|impl[u8] One[u8] {}|impl Local {\\n    fn m(self, a: i64, a: i64) {}\\n}|impl Local {\\n    fn m[Str](self) {}\\n}|fn f[T: Nope](a: T) {}""".replace('\n', '|').replace('\\n', '\n').split('|')
MAINS = ['fn main() {}'] * 5 + ['fn main() -> i64 { 1 }', 'fn main(a: Nope) {}', 'fn main[T]() {}', 'fn main() -> () {}', 'fn main() -> Never { loop {} }', 'fn main() -> Never[i64] { loop {} }']
FIXTURE = """use shapes
use shapes.Point
use shapes.area
use std.sync

type Local { a: i64 }
type Hidden { a: i64 }
type One[T] { a: T }
type Sized[comptime N: usize] { a: Array[i64, N] }
enum Choice { A(Local), B(List[Choice]) }
"""
WRONG = """type Wrong { a: Gone }
type Odd { a: Slice[i64] }
enum Tree { Leaf, Node(Box[Tree]) }
type Endless { a: Option[Endless] }
comptime let LEN: usize = 4
"""


def type_programs():
    """Each type of `TYPES` at each place, and some programs of more."""
    r = random.Random(2)
    one = [[p.format(t)] for t in TYPES for p in PLACES] + [[h] for h in HEADS]
    # In one program, a function has another name each time, so that only the types are wrong.
    head = lambda i: re.sub(r'\b([fmPEC])\b(?=[\[({: ])', rf'\g<1>{i}', r.choice(PLACES).format(r.choice(TYPES)) if r.random() < 0.8 else r.choice(HEADS), count=1)
    several = [[head(i) for i in range(r.randint(2, 7))] for _ in range(2000)]
    return {f'bench/sema/modules/type{i:05}.ks': FIXTURE + (WRONG if i % 3 else '') + '\n'.join(p) + '\n' + r.choice(MAINS) + '\n' for i, p in enumerate(one + several)}


SIZED = """i64|A|B|C|D|A|B|C|D|W[A]|W[B]|W[D]|W[i64]|Option[A]|Option[B]|Option[C]|Option[W[C]]|Box[A]|Box[D]|List[B]|List[W[A]]|(i64, B)|(D, A)|Array[C, 2]
Loop[i64]|Loop[A]|Two[A, B]|Two[i64, i64]|Even[i64]|Even[C]|Grow[i64]|Grow[B]|Option[Grow[i64]]|Slow[i64]|Gone|Slice[i64]|Box[fn(A) -> B]|fn(A)|*A|Self""".replace('\n', '|').split('|')

BOXED = """i64|Str|bool|Box[A]|List[B]|Option[Box[C]]|Option[Box[D]]|Box[fn(A) -> B]|(i64, Box[fn() -> i64])|Array[Box[fn()], 0]|Array[Box[fn()], 2]|Array[i64, 3]
W[i64]|W[Box[fn()]]|W[Box[A]]|W[(i64, bool)]|Two[A, i64]|Two[i64, Box[fn()]]|Option[Box[fn()]]|Option[i64]|*A|(i64, (bool, *B))|String|Simd[i32, 4]""".replace('\n', '|').split('|')


def size_programs():
    """Types that contain each other, with and without arguments, and with larger ones each time; and right ones."""
    r = random.Random(3)
    generic = ['type W[T] { a: T }', 'type Loop[T] { a: T, b: Option[Loop[T]] }', 'type Two[T, U] { a: List[T], b: U }', 'type Even[T] { a: Odd[T] }', 'enum Odd[T] { E, O(Even[T], T) }',
               'type Grow[T] { a: Option[Box[Grow[List[T]]]] }', 'enum Slow[T] { E, S(Box[Slow[(T, i64)]]) }']
    texts = {}
    for i in range(2000):
        fields = lambda: [r.choice(SIZED) for _ in range(r.randint(1, 3))]
        items = [f'type {n} {{ ' + ', '.join(f'{x}: {t}' for x, t in zip('xyz', fields())) + ' }' for n in 'ABC']
        items += ['enum D { N, ' + ', '.join(f'{x}({t})' for x, t in zip('XYZ', fields())) + ' }', *generic]
        items += [f'fn f{k}(a: {r.choice(SIZED)}) {{}}' for k in range(2)]
        r.shuffle(items)
        # Most of them are right by themselves.
        if i % 2:
            items = [s for s in items if not re.search(r'\bGone\b|Slice|: fn|\(fn|Self', s)]
        texts[f'bench/sema/modules/size{i:05}.ks'] = '\n'.join(items) + '\nfn main() {}\n'
    for i in range(300):
        fields = lambda: [r.choice(BOXED) for _ in range(r.randint(1, 3))]
        items = [f'type {n} {{ ' + ', '.join(f'{x}: {t}' for x, t in zip('xyz', fields())) + ' }' for n in 'ABC']
        items += ['enum D { N, ' + ', '.join(f'{x}({t})' for x, t in zip('XYZ', fields())) + ' }', 'type W[T] { a: T }', 'type Two[T, U] { a: List[T], b: U }']
        texts[f'bench/sema/modules/drop{i:05}.ks'] = '\n'.join(items) + '\nfn main() {}\n'
    return texts


TRAITS = 'Own|Two|Give|Half|Hidden|Nope|shapes.Area|shapes.HiddenArea|shapes.Nope|nope.Area|Area|HiddenArea|Eq|Show|Clone|Copy|Drop|Index|Sendable|Sync|SimdElem|Add|Iter|sync.Arc|Hash'.split('|')
TARGETS = """Local|One[T]|Pair[T, U]|Sized[N]|Choice|i64|Str|Slice[T]|SliceMut[T]|List[T]|Option[T]|Map[K, V]|Nope|shapes.Point|shapes.Hidden|shapes.Nope|nope.Point|Point|Array[T, N]
One[i64]|One|Pair[U, T]|Pair[T, T]|Slice[i64]|Slice|List|i64[T]|Local[T]|Arc[T]|sync.Arc[T]|bool|Never|Self|Simd[T, N]|Other|Fns""".replace('\n', '|').split('|')
GENERICS = ['', '', '[T]', '[T]', '[T, U]', '[U, T]', '[K, V]', '[comptime N: usize]', '[T: Eq]', '[T: Nope]', '[T, T.Item: Eq]', '[T, comptime N: usize]']
METHODS = """fn own(self) -> i64 { 1 }|fn own(inout self) -> i64 { 1 }|fn own(move self) -> i64 { 1 }|fn own() -> i64 { 1 }|fn own(self, a: i64) -> i64 { 1 }|pub fn own(self) -> i64 { 1 }|unsafe fn own(self) -> i64 { 1 }
fn first(self, a: i64) {}|fn first(self, inout a: i64) {}|fn first(self, move a: i64) {}|fn first(self, comptime a: i64) {}|fn first(inout self, b: i64) {}|fn twice(self) {}|fn third(self) {}|type Item = i64|type Item = Nope|type Other = i64
fn give(self) -> Item { 1 }|fn give(self) -> i64 { 1 }|fn give(self) -> let i64 { self.a }|fn eq(self, rhs: Self) -> bool { true }|fn eq(self, rhs: Self) -> bool requires true { true }|fn show(self, inout buf: String) {}|fn clone(self) -> Self { self }
fn drop(inout self) {}|fn drop(inout self, io: Io) {}|fn drop[I: Io](inout self, io: I) {}|fn drop(self) {}|fn area(self) -> i64 { 1 }|pub fn area(self) -> i64 { 1 }|fn hash(self) -> u64 { 1u64 }|fn add(self, rhs: Self) -> Self { self }
type Idx = i64|type Output = i64|fn index(self, idx: Idx) -> Output { 1 }|fn index(self, idx: Idx) -> Output requires idx > 0 { 1 }|fn A(b: Local) {}|fn A(self) {}|fn run(self) {}|fn run() {}|fn boxed(self) {}|fn number(self) {}|fn next(inout self) -> Option[Item] { None }""".replace('\n', '|').split('|')
IMPL_FIXTURE = """use shapes
use shapes.Point
use std.sync

trait Own {
    fn own(self) -> i64
}
trait Two {
    fn first(self, a: i64)
    fn twice(self) {}
}
trait Give {
    type Item
    fn give(self) -> Item
}
trait Half {
    fn half(self) {}
}
type Local { a: i64 }
type One[T] { a: T }
type Pair[A, B] { a: A, b: B }
type Sized[comptime N: usize] { a: Array[i64, N] }
enum Choice { A(Local), B }
type Fns { boxed: Box[fn(i64) -> i64], number: i64 }
"""


def impl_programs():
    """Impls of each trait for each type, right and wrong ones, with methods of the right and of other traits."""
    r = random.Random(4)
    fits = {'Own': ['own'], 'Two': ['first', 'twice'], 'Give': ['Item', 'give'], 'Eq': ['eq'], 'Show': ['show'], 'Clone': ['clone'], 'Drop': ['drop'], 'Index': ['Idx', 'Output', 'index'],
            'shapes.Area': ['area'], 'Hash': ['hash'], 'Add': ['add'], 'Iter': ['Item', 'next']}
    name = lambda m: re.search(r'(?:fn|type) (\w+)', m)[1]
    right = {'Local': '', 'Choice': '', 'Fns': '', 'One[T]': '[T]', 'Pair[T, U]': '[T, U]', 'Sized[N]': '[comptime N: usize]', 'Slice[T]': '[T]', 'List[T]': '[T]', 'i64': ''}

    def block(of, target):
        members = [r.choice([m for m in METHODS if name(m) == n]) for n in fits.get(of, []) if r.random() < 0.93]
        if of is None or r.random() < 0.15:
            members += r.choices(METHODS, k=r.randint(1, 2))
        generics = right[target] if target in right and r.random() < 0.8 else r.choice(GENERICS)
        unsafe = 'unsafe ' if r.random() < (0.7 if of in ('Sendable', 'Sync') else 0.04) else ''
        head = f'{"pub " if r.random() < 0.02 else ""}{unsafe}impl{generics} {f"{of} for " if of else ""}{target} {{'
        return '\n    '.join([head, *members]) + '\n}'

    def type_of(i):
        derives = r.sample(['Eq', 'Ord', 'Hash', 'Show', 'Debug', 'Clone', 'Copy', 'Eq'], k=r.randint(1, 3))
        return f'@derive({", ".join(derives)})\n' + r.choice([f'type Own{i} {{ a: i64 }}', f'type Own{i}[T] {{ a: T }}', f'enum Own{i} {{ A, B }}'])

    texts = [[block(of, t)] for of in [None, *TRAITS] for t in TARGETS]
    for _ in range(3000):
        few = r.sample(list(right), k=2) + r.choices(TARGETS, k=1)
        traits = r.sample(list(fits), k=2) + [None, None] + r.choices(TRAITS, k=1)
        items = [block(r.choice(traits), r.choice(few)) for _ in range(r.randint(2, 6))]
        if r.random() < 0.4:
            items += [type_of(0), block(r.choice(['Eq', 'Hash', 'Show', 'Clone', None]), 'Own0')]
        if r.random() < 0.1:
            items.append(r.choice(['type Local { b: i64 }', 'trait Own {}', 'type Sendable {}', 'type Eq { a: i64 }', 'trait Drop {}', 'fn own() {}', 'type drop { a: Nope }',
                                   'type Odd { run: fn(i64) -> i64 }\nimpl Odd {\n    fn run(self) {}\n}']))
        r.shuffle(items)
        texts.append(items)
    return {f'bench/sema/modules/impl{i:05}.ks': IMPL_FIXTURE + '\n'.join(p) + '\nfn main() {}\n' for i, p in enumerate(texts)}


SIGNATURE_FIXTURE = """use shapes
type Local { a: i64 }
type One[T] { a: T }
type Holder { a: Local }
trait Shape {
    type Item
    type Other
    fn plain(self, a: i64) -> bool
    fn mine(self, a: Self, b: Local) -> One[Self]
    fn parts(self, a: Self.Item, b: Item) -> List[Item]
    fn pick[T](self, a: T, b: Self) -> T
    fn limited[T: Eq + Show, I: Iter](self, a: T, b: I) -> T where_
    fn waits(self, io: Io, a: Local) -> Option[Item]
    fn quiet[I: Io](self, io: I)
    fn away(a: shapes.Point, b: Slice[Item]) -> (Local, Other)
    fn apply(f: fn(i64, Item) -> Local, g: Box[fn(Self) -> i64 + Sendable])
    fn many[comptime N: usize](self, a: Array[Item, N])
    fn flag[comptime B: bool](self)
    fn stop(self) -> Never
    fn aim(self, a: *Item, b: Array[Local, 4]) -> Slice[u8]
}
"""


def signature_programs():
    """Impls whose methods have, or nearly have, the signatures of a trait, and traits with wrong types in theirs."""
    r = random.Random(5)
    methods = [m.strip().replace(' where_', '') for m in SIGNATURE_FIXTURE.split('type Other\n')[1].splitlines() if m.strip().startswith('fn')]
    fixture = SIGNATURE_FIXTURE.replace(' where_', '')
    some = ['i64', 'Local', 'Self', 'Item', 'Self.Item', 'One[Self]', 'One[Local]', 'shapes.Point', 'Slice[Item]', 'List[Self]', 'T', 'Nope', '()', '(i64, Item)', 'Str', 'Array[Item, 3]', 'fn(Self) -> i64',
            'Io', '*Self', 'Holder', 'Option[Local]', 'Self.Nope', 'Self.Other', 'Slice[Other]', 'Box[fn(Item) -> i64]', 'Never', 'Slice[Slice[Item]]', 'One', 'i64[Self]', 'Simd[Self, 4]', 'Simd[f32, 3]', 'List[Slice[Self]]',
            'Array[Str, 2]', 'shapes.Nope', 'Map[Str, Item]', 'Mutex[Self]', 'One[Slice[Item]]', 'Array[Self, LEN]', 'Arc[Item]']
    generics = ['', '', '[T]', '[T: Eq]', '[T: Show + Eq]', '[T: Eq + Show, I: Iter]', '[T: Eq, I: Iter, I.Item: Show]', '[T: Eq + Show, I: Iter, I.Item = i64]', '[I: Io]', '[comptime N: usize]', '[comptime N]',
                '[comptime N: Local]', '[comptime B: bool]', '[comptime B: Nope]', '[T: Nope]', '[T: Eq, T.Item: Show]', '[T: shape]', '[T: Eq, I: Iter, I.Item: Nope]', '[comptime N: usize, T: Eq]', '[T: SimdElem]']
    targets = [('Local', '', 'Local'), ('One[T]', '[T]', 'One[T]'), ('Holder', '', 'Holder'), ('One[U]', '[U]', 'One[U]')]

    def change(m):
        """One change of a signature."""
        kind = r.random()
        if kind < 0.45:
            places = [x.span(1) for x in re.finditer(r': ([^,()]+|\([^()]*\)|fn\([^()]*\) -> \w+)(?=[,)])', m)]
            if '->' in m:
                places += [(m.rindex('-> ') + 3, len(m))] * 2
            if not places:
                return m + ' -> ' + r.choice(some)
            a, b = r.choice(places)
            return m[:a] + r.choice(some) + m[b:]
        if kind < 0.6:
            return re.sub(r'^(fn \w+)(\[[^(]*\])?\(', lambda x: x[1] + r.choice(generics) + '(', m)
        if kind < 0.7:
            return m[:m.index(') ->') + 1] if ') ->' in m else m + ' -> ' + r.choice(some)
        if kind < 0.8:
            return re.sub(r'(?<=[(\s])[ab](?=: )', lambda x: r.choice(['c', 'item', 'self_']), m)
        if kind < 0.9:
            return m.replace('(self, ', '(a: Self, ').replace('(self)', '(a: Self)')
        return m.replace('[T', '[V').replace(': T', ': V').replace('-> T', '-> V')

    def of_impl(m, item, target):
        """The signature as an impl can write it."""
        for a, b in [(r'(Self\.)?\bItem\b(?! [=:])', item), (r'\bSelf\b', target)]:
            if r.random() < 0.5:
                m = re.sub(a, lambda _: b, m)
        return m

    texts = []
    for i in range(3000):
        parts = [fixture] if i % 3 else []
        if i % 3 == 0:
            own = [m if r.random() < 0.4 else change(m) for m in r.sample(methods, k=r.randint(1, 6))]
            unlike = [f'    {m}' + (' { loop {} }' if r.random() < 0.1 else '') for m in own]
            parts.append(fixture.split('trait')[0] + 'trait Shape {\n' + ('    type Item\n    type Other\n' if r.random() < 0.85 else '') + '\n'.join(unlike) + '\n}')
        else:
            own = methods
        for name, params, target in r.sample(targets[:3] if r.random() < 0.7 else targets[2:], k=r.randint(1, 2)):
            item = r.choice(['i64', 'Local', 'One[Local]', target, 'List[Self]', 'Self', 'Nope', 'shapes.Point', 'Str', 'Slice[i64]'] if r.random() < 0.5 else ['i64', 'Local'])
            lines = [f'type Item = {item}', f'type Other = {r.choice(["i64", "Item", "Self.Item", "List[Item]", "Self.Other", "Other", "Nope"] if r.random() < 0.4 else ["i64", "List[Item]"])}']
            if r.random() < 0.06:
                lines[0] = f'type Item = {r.choice(["Self.Other", "Item", "List[Self.Item]", "Other"])}'
            for m in own:
                m = of_impl(m, item, target)
                lines.append((change(m) if r.random() < 0.2 else m) + ' { loop {} }')
            if r.random() < 0.2:
                r.shuffle(lines)
            parts.append(f'impl{params} Shape for {name} {{\n    ' + '\n    '.join(lines) + '\n}')
        if r.random() < 0.1:
            parts.append(r.choice(['type Nope { a: i64 }', 'type plain { a: i64 }', 'type Holder {}', 'type Io { a: i64 }', 'trait Eq {}', 'comptime let LEN: usize = 3', 'impl Show for Local {}']))
        texts.append('\n'.join(parts) + '\nfn main() {}\n')
    return {f'bench/sema/modules/signature{i:05}.ks': t for i, t in enumerate(texts)}


BOUND_FIXTURE = """use shapes
use std.sync.Mutex
use std.sync.RwLock
use std.rc.Rc
trait Mark { fn mark(self) -> i64 }
trait Gives { type Thing
    type Rest
    fn give(self) -> Thing }
type Plain { a: i64 }
@derive(Copy, Eq, Ord)
type Small { a: i64 }
type Held { a: String }
type Closes { a: i64 }
type Raw { a: *i64 }
@derive(Eq, Show)
type Own[T] { a: T }
type Wants[T: Eq] { a: T }
type Copies[T: Copy] { a: T }
type Sends[T: Sendable] { a: T }
type Shares[T: Sync] { a: T }
type Marked[T: Mark, U: Mark + Eq] { a: T, b: U }
type Runs[I: Iter, I.Item: Eq] { a: I }
type Fixed[I: Iter, I.Item = i64] { a: I }
type Given[G: Gives, G.Thing: Mark, G.Rest = G.Thing] { a: G }
type Lanes[T: SimdElem] { a: Simd[T, 4] }
type Sized[comptime N: usize, T: Show] { a: Array[T, N] }
enum Maybe[T: Mark] { One(T), Two }
type Sorts[T: Ord] { a: T }
type Prints[T: Show, U: Debug] { a: T, b: U }
type Keys[T: Hash + Eq] { a: T }
type Dupes[T: Clone] { a: T }
type Math[T: Add + Neg] { a: T }
type Bits[T: BitAnd + Not] { a: T }
type Shifts[T: Shl] { a: T }
type Drops[T: Drop] { a: T }
@derive(Clone, Ord, Eq, Hash, Debug)
type Full[T] { a: T, b: T }
@derive(Copy)
type Slim[T] { a: T }
type Same[T] { a: T }
impl[T: Mark + Show] Mark for Same[T] { fn mark(self) -> i64 { 1 } }
impl[T: Mark] Show for Same[T] { fn show(self, inout buf: String) {} }
type Ranks { a: i64 }
impl Ord for Ranks { fn lt(self, rhs: Self) -> bool { true } }
impl Hash for Small { fn hash(self) -> u64 { 1 } }
impl Add for Small { fn add(self, other: Small) -> Small { self } }
impl Drop for Closes { fn drop(inout self) {} }
impl Mark for Plain { fn mark(self) -> i64 { 1 } }
impl Mark for Small { fn mark(self) -> i64 { 1 } }
impl[T: Mark] Mark for Own[T] { fn mark(self) -> i64 { 1 } }
impl[T] Mark for List[T] { fn mark(self) -> i64 { 1 } }
impl[T: Eq] Mark for Option[T] { fn mark(self) -> i64 { 1 } }
impl Mark for i64 { fn mark(self) -> i64 { 1 } }
impl Iter for Plain { type Item = i64
    fn next(inout self) -> Option[i64] { None } }
impl Iter for Small { type Item = Held
    fn next(inout self) -> Option[Held] { None } }
impl Gives for Plain { type Thing = Small
    type Rest = Small
    fn give(self) -> Small { loop {} } }
impl Gives for Held { type Thing = i64
    type Rest = bool
    fn give(self) -> i64 { 1 } }
impl[T] Gives for Own[T] { type Thing = T
    type Rest = Self.Thing
    fn give(self) -> T { loop {} } }
unsafe impl Sendable for Raw {}
unsafe impl[T: Sendable] Sync for Own[T] {}
"""


def bound_programs():
    """Types with type arguments that have, or do not have, what the bounds ask for."""
    r = random.Random(6)
    plain = ['i64', 'u8', 'f32', 'bool', 'char', 'usize', 'String', 'Plain', 'Small', 'Held', 'Closes', 'Raw', 'Ranks', 'shapes.Point', '*i64', 'Str', 'Nope', '()', 'Box[fn(i64) -> i64]', 'Box[fn(i64) -> i64 + Sendable]',
             'fn(i64) -> i64', 'Simd[f32, 4]', 'Sorts[Full[Ranks]]', 'Dupes[Full[Closes]]', 'Sorts[(Ranks, i64)]']
    one = ['Own', 'Own', 'Wants', 'Copies', 'Sends', 'Shares', 'Runs', 'Fixed', 'Given', 'Lanes', 'Maybe', 'List', 'Option', 'Box', 'Mutex', 'RwLock', 'Rc', 'Arc', 'Slice', 'Set', 'Sorts', 'Keys',
           'Dupes', 'Math', 'Bits', 'Shifts', 'Drops', 'Full', 'Slim', 'Same', 'MutElem', 'SliceMut', 'UnsafeCell', 'AtomicU64']
    generics = ['T', 'T: Eq', 'T: Copy', 'T: Mark', 'T: Sendable', 'T: Mark + Eq', 'T: SimdElem', 'T: Iter', 'T: Iter, T.Item: Eq', 'T: Iter, T.Item = i64', 'T: Gives', 'T: Gives, T.Thing: Mark',
                'T: Gives, T.Thing: Mark, T.Rest = T.Thing', 'T: Gives, T.Thing = Small', 'T: Gives, T.Item: Eq', 'T: Ord', 'T: Nope', 'T: Sync + Show']

    def ty(depth, params):
        kind = r.random()
        if depth == 0 or kind < 0.35:
            if params and r.random() < 0.6:
                return r.choice(['T', 'T', 'T', 'T.Item', 'T.Thing', 'T.Rest'])
            return r.choice(plain)
        if kind < 0.8:
            return f'{r.choice(one)}[{ty(depth - 1, params)}]'
        if kind < 0.86:
            return f'({ty(depth - 1, params)}, {ty(depth - 1, params)})'
        if kind < 0.92:
            return f'{r.choice(["Marked", "Prints"])}[{ty(depth - 1, params)}, {ty(depth - 1, params)}]'
        if kind < 0.96:
            return f'Sized[{r.choice(["3", "3", "i64", "LEN"])}, {ty(depth - 1, params)}]'
        return f'Array[{ty(depth - 1, params)}, 3]'

    texts = []
    for i in range(3000):
        # Every third program is small, so that some have no errors.
        is_small = i % 3 == 0
        deep = 1 if is_small else 3
        parts = [BOUND_FIXTURE]
        for n in range(1 if is_small else r.randint(2, 7)):
            kind, params = r.random(), r.choice(generics)
            if kind < 0.4:
                derive = '@derive(Copy)\n' if r.random() < 0.1 else ''
                parts.append(f'{derive}type A{n} {{ a: {ty(deep, False)}, b: {r.choice(["i64", f"A{r.randint(0, 0 if is_small else 6)}", f"Option[Box[A{n}]]"])} }}')
            elif kind < 0.5:
                parts.append(f'type G{n}[{params}] {{ a: {ty(2, True)} }}\ntype H{n} {{ a: G{n}[{ty(1, False)}] }}')
            elif kind < 0.6:
                parts.append(f'fn f{n}(a: {ty(2, False)}) -> {ty(2, False)} {{ loop {{}} }}')
            elif kind < 0.7:
                parts.append(f'fn g{n}[{params}](a: {ty(2, True)}) -> {ty(2, True)} {{ loop {{}} }}')
            elif kind < 0.85:
                parts.append(f'trait Q{n} {{ fn q[{params}](self, a: {ty(2, True)}) -> {ty(1, True)} }}')
            else:
                parts.append(f'trait R{n} {{ fn r(self) }}\nimpl[{params}] R{n} for {r.choice(one)}[T] {{ fn r(self) {{}} }}')
        texts.append('\n'.join(parts) + '\nfn main() {}\n')
    return {f'bench/sema/modules/bound{i:05}.ks': t for i, t in enumerate(texts)}


BODY_FIXTURE = """use shapes
type Plain { a: i64, name: String }
@derive(Copy)
type Small { a: i64 }
type Slot[T] { value: T }
type Closes { a: i64 }
impl Drop for Closes { fn drop(inout self) {} }
enum Tone { Low, High, Other(i64) }
comptime let LIMIT: i64 = 3
fn nothing() {}
"""
INTS = ['i64', 'i64', 'i32', 'u8', 'usize', 'i8', 'u128', 'i128', 'u32']


class Bodies:
    """Functions with statements that mostly fit together. `wrong` is how often one part does not."""

    # How often a parameter that is no integer is `move`: nothing can move out of the others.
    owns = 0

    def __init__(self, r, wrong):
        self.r, self.wrong, self.scopes, self.count = r, wrong, [], 0

    def ty(self):
        r = self.r
        return r.choice(INTS + ['bool', 'bool', 'f64', 'f32', 'char', 'Str', '()']) if r.random() < 0.8 else r.choice(
            ['String', 'Plain', 'Small', 'Closes', 'Tone', 'shapes.Point', 'List[i64]', 'Option[i64]', 'Result[i64, Str]', '(i64, bool)', '(String, u8)', 'Slot[i32]', 'Slice[u8]', 'fn(i64) -> bool'])

    def names(self, ty):
        return [n for scope in self.scopes for n, t in scope if t == ty]

    def operand(self, ty, depth):
        """A value next to an operator, where an `if` or a block needs parentheses."""
        value = self.value(ty, depth)
        return f'({value})' if value.startswith(('if ', 'match ', '{', 'unsafe ', '@fast_math ', 'checked ', 'move ')) else value

    def value(self, ty, depth):
        r = self.r
        if r.random() < self.wrong:
            kind = r.random()
            if kind < 0.15:
                return r.choice(['gone', 'nothing', 'Low', 'Other', 'red', 'LIMIT', '3q8', '1.5f16', '300u8', '-1u8', '129i8', '-128i8', '-129i8', 'f"{1}"', 'Some', 'None', 'Arc', 'shapes'])
            if kind < 0.7:
                ty = self.ty()
        names = self.names(ty)
        if names and r.random() < 0.45:
            return r.choice(names)
        if depth and r.random() < 0.18 and ty != '()':
            return f'if {self.value("bool", depth - 1)} {{ {self.value(ty, depth - 1)} }} else {{ {self.value(ty, depth - 1)} }}'
        if depth and r.random() < 0.05:
            return r.choice(['', '', 'unsafe ', '@fast_math ']) + self.block(ty, depth - 1, 1)
        if depth and r.random() < 0.002:
            return f'checked {self.operand(ty, 0)}'
        if ty in INTS:
            if depth and r.random() < 0.55:
                op = r.choice(['+', '-', '*', '/', '%', '&', '|', '^', '<<', '>>'])
                right = self.operand(r.choice(INTS) if op in ('<<', '>>') and r.random() < 0.4 else ty, depth - 1)
                if op in ('<<', '>>') and r.random() < 0.6:
                    right = str(r.choice([0, 1, 3, 7, 8, 31, 32, 64, 127, 128]))
                return f'({self.operand(ty, depth - 1)} {op} {right})'
            if depth and r.random() < 0.15 and ty != 'u8':
                return r.choice('-!' if ty[0] == 'i' or self.wrong else '!') + self.operand(ty, depth - 1)
            return r.choice(['0', '1', '2', '7', '100', '127', '128', '255', '256', '65_536', '0xFF', '1' + ty, '3' + ty, '9223372036854775808'][:r.choice([4, 6, 8, 14])])
        if ty == 'bool':
            if depth and r.random() < 0.7:
                if r.random() < 0.35:
                    return f'({self.operand("bool", depth - 1)} {r.choice(["&&", "||", "==", "!=", "&", "|", "^", "<"])} {self.operand("bool", depth - 1)})'
                of = r.choice(INTS + ['f64', 'char', 'f32']) if r.random() < 0.97 else 'Str'
                left = self.operand(of, depth - 1)
                right = left if r.random() < 0.08 else self.operand(of, depth - 1)
                return f'({left} {r.choice(["==", "!=", "<", "<=", ">", ">="])} {right})'
            return '!' + self.operand('bool', depth - 1) if depth and r.random() < 0.3 else r.choice(['true', 'false'])
        if ty in ('f64', 'f32'):
            if depth and r.random() < 0.5:
                return f'({self.operand(ty, depth - 1)} {r.choice("+-*/%")} {self.operand(ty, depth - 1)})'
            return '-' + self.operand(ty, depth - 1) if depth and r.random() < 0.1 else r.choice(['0.0', '1.5', '2.25e3', '0.1', '1.0f64', '3.5f32'][:r.choice([4, 4, 6])])
        if ty == 'char':
            return r.choice(["'a'", "'b'", "'\\n'", "'\u00e9'"])
        if ty == 'Str':
            return r.choice(['"a"', '"some text"', '""', '"\\n"'])
        if ty == '()':
            return '()'
        return r.choice(names) if names else self.value(r.choice(INTS), 0)

    def block(self, ty, depth, most):
        """A block. `ty` is that of its last expression, or `None`."""
        self.scopes.append([])
        lines = [self.stmt(depth) for _ in range(self.r.randint(0, most))]
        if ty is not None:
            lines.append(self.value(ty, depth))
        self.scopes.pop()
        return '{ ' + '\n'.join(lines) + ' }'

    def stmt(self, depth):
        r = self.r
        kind = r.random()
        if kind < 0.6:
            ty = self.ty()
            while ty not in INTS + ['bool', 'f64', 'f32', 'char', 'Str', '()'] and not self.names(ty):
                ty = self.ty()
            value = self.value(ty, depth)
            known = [n for scope in self.scopes for n, _ in scope]
            self.count += 1
            name = r.choice(known) if known and r.random() < 0.06 else '_' if r.random() < 0.12 else 'Some' if r.random() < self.wrong / 8 else f'{"_" if r.random() < 0.05 else ""}v{self.count}'
            written = f': {ty}' if ty in INTS[2:] + ['f32'] or r.random() < 0.4 else ''
            self.scopes[-1].append((name, ty)) if name != '_' else None
            return f'{r.choice(["let", "let", "let", "var"])} {name}{written} = {value}'
        if kind < 0.66:
            pair = self.names('(i64, bool)') + self.names('(String, u8)')
            if pair or r.random() < self.wrong:
                names = r.choice([['x', 'y'], ['x', 'y'], ['_', 'y'], ['x', '_'], ['x', 'x'], ['x', 'y', 'z']] if r.random() < 2 * self.wrong else [['p', 'q'], ['_', 'q']])
                of = r.choice(pair) if pair else self.value('i64', 1)
                return f'{r.choice(["let", "var"])} ({", ".join(names)}) = {of}'
        if kind < 0.7 + self.wrong / 4:
            return self.value(self.ty(), depth)
        if kind < 0.74:
            return f'return {self.value(self.result, depth)}' if self.result != '()' or r.random() < 0.1 else 'return'
        if not depth:
            return 'let _ = 1'
        if kind < 0.9:
            tail = f' else {self.block(None, depth - 1, 2)}' if r.random() < 0.4 else ''
            if r.random() < 0.25:
                tail = f' else if {self.value("bool", 1)} {self.block(None, depth - 1, 2)}{tail}'
            return f'if {self.value("bool", depth)} {self.block(None, depth - 1, 2)}{tail}'
        return r.choice(['', 'unsafe ', '@fast_math ']) + self.block(None, depth - 1, 2) if r.random() < 0.8 else 'let _ = 2'

    def function(self, number, most):
        r = self.r
        self.scopes, self.result = [[]], self.ty() if r.random() < 0.7 else '()'
        if r.random() < 0.02:
            self.result = 'Never'
        given = [self.ty() for _ in range(r.randint(0, 5))] + ([self.result] if r.random() < 0.7 and self.result != 'Never' else [])
        params, self.given = [], given
        for i, ty in enumerate(given):
            self.scopes[0].append((f'a{i}', ty))
            is_owned = self.owns and ty not in INTS and r.random() < self.owns
            params.append(f'{"move " if is_owned else r.choice(["", "", "", "move ", "inout "])}a{i}: {ty}')
        lines = [self.stmt(r.randint(0, 3)) for _ in range(r.randint(0, most))]
        if self.result != '()':
            lines.append(self.value(self.result, r.randint(0, 2)))
        head = f'{"unsafe " if r.random() < 0.05 else ""}fn f{number}({", ".join(params)}) -> {self.result} {{'
        return '\n    '.join([head, *lines]) + '\n}'


def hir_programs():
    """Functions with literals, variables, operators, blocks, `if` and `return`."""
    r = random.Random(7)
    texts = []
    for i in range(6000):
        bodies = Bodies(r, 0 if i % 3 == 0 else 0.02 if i % 3 == 1 else 0.08)
        texts.append(BODY_FIXTURE + '\n'.join(bodies.function(n, r.choice([1, 2, 6])) for n in range(r.randint(1, 4))) + '\nfn main() {}\n')
    return {f'bench/sema/modules/body{i:05}.ks': t for i, t in enumerate(texts)}


CALL_FIXTURE = BODY_FIXTURE.replace('use shapes\n', 'use shapes\nuse parts\n') + """type Deep { small: Small, slot: Slot[i64], pair: (i64, bool), xs: List[i64], n: usize }
type Two[A, B] { a: A, b: B }
enum Tree[T] { Leaf, Node(T), Two(left: T, right: i64) }
type Row { xs: List[i64], n: usize, small: Small }
fn sum(a: i64, b: i64) -> i64 { a + b }
fn total(a: usize, b: usize) -> usize { a.wrapping_add(b) }
fn is_low(tone: Tone) -> bool { true }
fn grow(inout a: i64, by: i64) { a += by }
fn swap_in(inout s: Small, move p: Plain) -> bool { true }
fn take(move p: Plain, a: i64) -> i64 { a }
fn small(a: i64) -> Small { Small(a: a) }
fn plain(move name: String) -> Plain { Plain(a: 1, name: move name) }
fn deep(d: Deep) -> i64 { d.small.a }
fn half(x: f64) -> f64 { x / 2.0 }
fn words(s: Str, c: char) -> Str { s }
fn stop() -> Never { stop() }
fn below(i: usize, n: usize) -> usize requires i < n { i }
fn parted(a: i64, by: i64) -> i64 requires by != 0 { a / by }
fn in_row(r: Row, i: usize) -> i64 requires i < r.xs.len() && r.n <= r.xs.len() { 1 }
unsafe fn raw(a: i64) -> i64 { a }
extern "C" fn labs(a: i64) -> i64
"""
# Name, marks and types of the parameters, by result.
FNS = {
    'i64': [('sum', [' i64', ' i64']), ('parts.sum', [' i64', ' i64']), ('take', ['move Plain', ' i64']), ('deep', [' Deep']), ('parted', [' i64', 'checked i64']),
            ('in_row', [' Row', 'checked usize']), ('raw', [' i64']), ('labs', [' i64']), ('parts.take', ['move String'])],
    'usize': [('total', [' usize', ' usize']), ('below', [' usize', ' usize']), ('below', ['checked usize', ' usize']), ('parts.at_most', ['checked usize', ' usize'])],
    'bool': [('is_low', [' Tone']), ('swap_in', ['&Small', 'move Plain'])],
    '()': [('grow', ['&i64', ' i64']), ('parts.grow', ['&i64', ' i64']), ('nothing', []), ('assert', [' bool'])],
    'f64': [('half', [' f64']), ('sqrt', [' f64'])],
    'Str': [('words', [' Str', ' char'])],
    'Small': [('small', [' i64'])],
    'Plain': [('plain', ['move String'])],
    'parts.Shut': [('parts.shut', [' i64'])],
}
# The literal, and names and types of its parts, by type.
MADE = {
    'Small': [('Small', [('a', 'i64')])],
    'Plain': [('Plain', [('a', 'i64'), ('name', 'String')])],
    'Closes': [('Closes', [('a', 'i64')])],
    'Row': [('Row', [('xs', 'List[i64]'), ('n', 'usize'), ('small', 'Small')])],
    'Deep': [('Deep', [('small', 'Small'), ('slot', 'Slot[i64]'), ('pair', '(i64, bool)'), ('xs', 'List[i64]'), ('n', 'usize')])],
    'Slot[i64]': [('Slot', [('value', 'i64')]), ('Slot[i64]', [('value', 'i64')])],
    'Slot[i32]': [('Slot', [('value', 'i32')]), ('Slot[i32]', [('value', 'i32')])],
    'Two[i64, bool]': [('Two', [('a', 'i64'), ('b', 'bool')])],
    'Tone': [('Tone.Low', []), ('Tone.High', []), ('Tone.Other', [('', 'i64')])],
    'Tree[i64]': [('Tree.Leaf', []), ('Tree.Node', [('', 'i64')]), ('Tree.Two', [('left', 'i64'), ('right', 'i64')]), ('Tree[i64].Leaf', [])],
    'Option[i64]': [('Some', [('', 'i64')]), ('None', []), ('Option.Some', [('', 'i64')])],
    'Result[i64, Str]': [('Ok', [('', 'i64')]), ('Err', [('', 'Str')])],
    'shapes.Point': [('shapes.Point', [('x', 'i64')])],
    'parts.Open': [('parts.Open', [('x', 'i64'), ('name', 'String')])],
    'parts.Part': [('parts.Part.Empty', []), ('parts.Part.One', [('', 'i64')]), ('parts.Part.Both', [('at', 'i64'), ('by', 'u8')])],
}
# The path to a part, by its type.
PARTS = {
    'i64': [('Small', 'a'), ('Plain', 'a'), ('Deep', 'small.a'), ('Deep', 'slot.value'), ('Deep', 'pair.0'), ('(i64, bool)', '0'), ('shapes.Point', 'x'), ('parts.Shut', 'x'), ('Two[i64, bool]', 'a'), ('Slot[i64]', 'value')],
    'i32': [('Slot[i32]', 'value')],
    'u8': [('(String, u8)', '1')],
    'usize': [('Deep', 'n'), ('Row', 'n')],
    'bool': [('(i64, bool)', '1'), ('Deep', 'pair.1'), ('Two[i64, bool]', 'b')],
    'Small': [('Deep', 'small'), ('Row', 'small')],
    'String': [('Plain', 'name'), ('(String, u8)', '0'), ('parts.Open', 'name')],
    '(i64, bool)': [('Deep', 'pair')],
}


class Calls(Bodies):
    """With calls, fields, tuples, and literals of types and variants."""

    owns = 0.8

    def ty(self):
        return self.r.choice([*MADE, *PARTS, 'parts.Shut', 'String', '(i64, bool)', '(String, u8)', 'Array[i64, 3]']) if self.r.random() < 0.5 else super().ty()

    def value(self, ty, depth):
        r, wrong = self.r, self.r.random() < self.wrong
        if wrong and r.random() < 0.3:
            v = self.value('i64', 0)
            return r.choice([f'summ({v}, 1)', f'parts.summ({v})', f'parts.hidden({v})', f'parts.Shut(x: {v}, y: 1)', f'parts.Shut(x: {v})', f'parts.shut({v}).y', f'({v}).a', f'({v}).0', f'Tone.Lowe({v})',
                             'Tone.Lowe', 'Tone.Other', f'Tone.Low({v})', f'Smal(a: {v})', f'sum(a: {v}, b: 2)', f'Small({v})', 'Small', f'gone.sum({v})', f'({v}, 1).2', '[]', f'[{v}, true]', f'Tree.Node(x: {v})',
                             f'parts.Part.Both({v}, 1)', f'Tree.Two(left: {v}, right: 2, up: 3)', 'Tree.Leaf', 'None', f'ptr_of({v})', f'ptr_of(&{v})', 'sqrt(1)', f'sqrt({v}, 2.0)', 'assert(1)', 'assert()', f'sum[i64]({v}, 1)',
                             f'v1({v})', 'main()', 'Slot(value: gone)', f'Slot[bool](value: {v})', f'Two[i64](a: {v}, b: 1)', f'move {v}', 'stop()', f'shapes.secret()', f'parts({v})'])
        if self.r.random() < 0.55 or ty not in INTS + ['bool', 'f64', 'f32', 'char', 'Str', '()']:
            kinds = []
            if ty in FNS and depth:
                kinds += ['call'] * 2
            if ty in MADE:
                kinds += ['made'] * (2 if depth else 1)
            of = [(n, path) for t, path in PARTS.get(ty, []) for n in self.names(t)]
            if of:
                kinds += ['part'] * 2
            if ty.startswith('(') and ty != '()':
                kinds.append('tuple')
            if ty.startswith('Array'):
                kinds.append('array')
            if self.names(ty):
                kinds.append('name')
            kind = r.choice(kinds or [''])
            if kind == 'call':
                name, params = r.choice(FNS[ty])
                if self.wrong or all(p[0] != '&' or self.names(p[1:]) for p in params):
                    return self.call(name, params, depth - 1, wrong)
            if kind == 'made':
                name, parts = r.choice(MADE[ty])
                given = [(n, self.moved(t, max(depth - 1, 0))) for n, t in parts]
                if r.random() < 0.2:
                    r.shuffle(given)
                if wrong and given:
                    given = r.choice([given[1:], given + given[:1], [('zz', given[0][1])] + given[1:], [('', given[0][1])] + given[1:], [(given[0][0], '&' + given[0][1])] + given[1:]])
                return name + (f'({", ".join(f"{n}: {v}" if n else v for n, v in given)})' if given or wrong else '')
            if kind == 'part':
                n, path = r.choice(of)
                return f'{n}.{path}' + (r.choice(['.a', '.0', '.name', '.zz']) if wrong else '')
            if kind == 'tuple':
                parts = [self.moved(t, max(depth - 1, 0)) for t in ty[1:-1].split(', ')]
                return f'({", ".join(parts[:1] + parts if wrong else parts)})'
            if kind == 'array':
                return f'[{", ".join(self.value("i64", max(depth - 1, 0)) for _ in range(3 if not wrong else r.choice([0, 2, 4])))}]'
            if kind == 'name':
                return r.choice(self.names(ty))
            if ty == 'String':
                return 'String.new()' if r.random() < 0.05 else 'gone'  if r.random() < 0.02 else '"s"'
        return super().value(ty, depth)

    def moved(self, ty, depth):
        """A value that may say that it moves."""
        value = self.value(ty, depth)
        return 'move ' + value if ty in ('String', 'Plain', 'Closes', 'Deep', 'Row') and self.r.random() < 0.5 and (value.isalnum() or '.' in value) else value

    def call(self, name, params, depth, wrong):
        r, args = self.r, []
        for p in params:
            mark, ty = ('&', p[1:]) if p[0] == '&' else p.split(' ', 1)
            names = self.names(ty) + [f'{n}.{path}' for t, path in PARTS.get(ty, []) for n in self.names(t)]
            value = r.choice(names) if names and mark in ('&', 'move') and r.random() < 0.9 else self.value(ty, depth)
            if mark == 'move' and value not in names:
                mark = ''
            if r.random() < (0.3 if wrong else 0.005):
                mark = r.choice(['', '&', 'move', 'checked'])
            args.append(mark + (' ' if mark not in ('', '&') else '') + value)
        if wrong and r.random() < 0.4:
            args = r.choice([args[1:], args + ['1'], args[::-1]])
        text = f'{name}({", ".join(args)})'
        return f'unsafe {{ {text} }}' if name in ('raw', 'labs') and r.random() < 0.9 else text

    def condition(self, given):
        """What follows `requires`."""
        r = self.r
        terms = [f'a{i}' for i, t in enumerate(given) if t == 'usize'] + [f'a{i}.n' for i, t in enumerate(given) if t in ('Row', 'Deep')] + [f'a{i}.xs.len()' for i, t in enumerate(given) if t in ('Row', 'Deep')]
        terms += [f'a{i}.len()' for i, t in enumerate(given) if t in ('Str', 'List[i64]', 'Slice[u8]')]
        whole = [f'a{i}' for i, t in enumerate(given) if t in INTS]

        def side():
            if r.random() < 2 * self.wrong or not terms:
                return r.choice(['a0', 'a1', '1', 'gone', 'a0 / 2', 'nothing()', 'true', '-1', 'total(1, 2)', '0x1_0000_0000_0000', 'a0 * a1', '2 - 1'])
            return r.choice(['{0}', '{0}', '{0} + {1}', '{0} + 1', '{0} - 1', '2 * {0}', '{0} * 3 - {1}', '7', '(1 + {0}) * 2']).format(r.choice(terms), r.choice(terms))
        parts = []
        for _ in range(r.choice([1, 1, 2, 3])):
            parts.append(f'{r.choice(whole)} != 0' if whole and r.random() < 0.3 else f'{side()} {r.choice(["<", "<=", ">", ">=", "==", "<", "<=", "!=" if r.random() < 0.3 else "<"])} {side()}')
        return (' && ' if r.random() > self.wrong else ' || ').join(parts)

    def function(self, number, most):
        text = super().function(number, most)
        if self.r.random() < 0.25 and (self.given if self.wrong else 'usize' in self.given):
            head, rest = text.split(' {', 1)
            text = f'{head} requires {self.condition(self.given)} {{{rest}'
        return text


def call_programs():
    """Functions with calls, fields, tuples, literals of types and variants, and `requires`."""
    r = random.Random(8)
    texts = []
    for i in range(6000):
        calls = Calls(r, 0 if i % 3 == 0 else 0.02 if i % 3 == 1 else 0.08)
        texts.append(CALL_FIXTURE + '\n'.join(calls.function(n, r.choice([1, 2, 6])) for n in range(r.randint(1, 4))) + '\nfn main() {}\n')
    return {f'bench/sema/modules/call{i:05}.ks': t for i, t in enumerate(texts)}


PLACE_FIXTURE = CALL_FIXTURE + """@derive(Copy)
@soa
type Col { a: i64, b: u8 }
type Grid { cells: Array[Array[u8, 4], 2], rows: List[Row], names: List[String], n: usize }
type Board { a: i64 }
impl Index for Board { type Idx = usize
type Output = i64
fn index(self, i: usize) -> i64 { 1 } }
fn first(xs: Slice[i64]) -> let i64 { xs[checked 0] }
fn first_in(xs: SliceMut[i64]) -> inout i64 { xs[checked 0] }
fn part(xs: Slice[i64]) -> Slice[i64] { xs }
fn fill(xs: SliceMut[i64]) {}
fn list() -> List[i64] { List.new() }
"""
# The types of what has elements, by that of an element.
ELEMENTS = {
    'i64': ['List[i64]', 'Slice[i64]', 'SliceMut[i64]', 'Array[i64, 4]'],
    'u8': ['Slice[u8]', 'Array[u8, 4]'],
    'Small': ['List[Small]', 'SliceMut[Small]'],
    'Plain': ['List[Plain]', 'Slice[Plain]'],
    'Row': ['List[Row]'],
    'String': ['List[String]'],
    'Col': ['List[Col]'],
    'List[i64]': ['List[List[i64]]'],
    'Array[u8, 4]': ['Array[Array[u8, 4], 2]'],
    '(i64, bool)': ['List[(i64, bool)]', 'SliceMut[(i64, bool)]'],
}
# What a range of a type is.
RANGES = {
    'Slice[i64]': ['List[i64]', 'Slice[i64]', 'Array[i64, 4]'], 'SliceMut[i64]': ['SliceMut[i64]'], 'Slice[u8]': ['Bytes', 'Slice[u8]', 'Array[u8, 4]'],
    'SliceMut[Small]': ['SliceMut[Small]'], 'Slice[Plain]': ['List[Plain]', 'Slice[Plain]'], 'Str': ['String', 'Str'],
}
PLACE_PATHS = {**PARTS, 'i64': PARTS['i64'] + [('Col', 'a'), ('Board', 'a')], 'u8': PARTS['u8'] + [('Col', 'b')], 'usize': PARTS['usize'] + [('Grid', 'n')],
          'List[i64]': [('Row', 'xs'), ('Deep', 'xs')], 'List[Row]': [('Grid', 'rows')], 'List[String]': [('Grid', 'names')], 'Array[Array[u8, 4], 2]': [('Grid', 'cells')]}
OTHERS = ['Bytes', 'Deque[i64]', 'Grid', 'Board', 'Small', 'Deep', 'Row', 'String', 'Plain', '(i64, bool)', 'Tone', 'Slot[i64]']


class Places(Calls):
    """With elements, ranges, assignments and casts."""

    is_result = is_head = False

    def ty(self):
        r = self.r
        # Most values that move somewhere are errors here, so programs without mistakes have only others.
        if not self.wrong and (self.is_result or not self.is_head):
            is_result, self.is_result = self.is_result, False
            return r.choice(INTS + ['bool', 'f64', 'f32', 'char', 'Str', 'Small', 'Col', '(i64, bool)'] + ['Slice[i64]', 'SliceMut[i64]', 'Slice[u8]'] * (not is_result))
        ty = r.choice([*r.choice([*ELEMENTS.values(), [*RANGES], OTHERS])]) if r.random() < 0.6 else r.choice(INTS + ['bool', 'f64', 'f32', 'char', 'Str'])
        if self.is_result and 'SliceMut' in ty:
            return self.ty()
        self.is_result = False
        return ty

    def function(self, number, most):
        # The first type is that of the result, which cannot be a view to write in.
        self.is_result = self.is_head = True
        text = super().function(number, most)
        if self.wrong:
            return text
        # All can change.
        head, rest = text.split('\n', 1)
        return re.sub(r'([(] ?|, )(a\d+: )', r'\1move \2', head) + '\n' + re.sub(r'\blet (v\d)', r'var \1', rest)

    def place(self, ty, depth):
        """A variable of this type or a part of one, or `None`."""
        r = self.r
        ways = [('name', n) for n in self.names(ty)] * 2
        if depth:
            ways += [('part', way) for way in PLACE_PATHS.get(ty, [])] + [('element', of) for of in ELEMENTS.get(ty, [])] * 2
            ways += [('call', 'first(')] * (ty == 'i64') + [('call', 'first_in(')] * (ty == 'i64')
        r.shuffle(ways)
        for kind, way in ways:
            if kind == 'name':
                return way
            if kind == 'call':
                if r.random() < 0.2:
                    return f'{way}{self.value("Slice[i64]" if way == "first(" else "SliceMut[i64]", 1)})'
                continue
            of = self.place(way if kind == 'element' else way[0], depth - 1)
            if of:
                return f'{of}[{self.index(depth - 1)}]' if kind == 'element' else f'{of}.{way[1]}'
        return None

    def index(self, depth):
        r = self.r
        value = self.value('usize' if r.random() > self.wrong else r.choice(INTS), depth) if r.random() < 0.5 else r.choice(['0', '1', '2'])
        return value if value.startswith(('checked', 'if ', '{', 'unsafe', '@')) or r.random() < 0.5 else 'checked ' + value

    def value(self, ty, depth):
        r = self.r
        if r.random() < self.wrong / 2:
            v = self.value(r.choice(INTS), 0)
            some = self.place(self.ty(), 1) or 'a0'
            return r.choice([f'{some}[{v}]', f'{some}[{v}..]', f'{some}[..{v}]', f'i64[{v}]', f'gone[{v}]', f'LIMIT[{v}]', f'{some}.to_i64(1)', f'{some}.to_i64()', f'{some}.try_to_char()', f'{some}.wrapping_to_char()',
                             f'{some}.to_u8()', f'gone[{v}..{v}]', f'gone.to_i64()', 'list()[0]', f'fill({some}[..])', f'(1, {v})[0]', f'nothing()[0]', f'[{v}, 2][checked 5..{v}]', f'sum[{v}]', f'"a"[{v}]'])
        if r.random() < 0.3:
            of = self.place(ty, 2)
            if of:
                return of
        if ty in RANGES and r.random() < 0.6:
            of = self.place(r.choice(RANGES[ty]), 1)
            if ty == 'SliceMut[i64]' and r.random() < self.wrong * 2:
                of = self.place('List[i64]', 2)
            if of is None and ty in ('Slice[i64]', 'SliceMut[i64]'):
                inner = self.names(ty)
                of = f'part({r.choice(inner)})' if inner and ty == 'Slice[i64]' else None
            if of:
                low, high = (r.choice(['', self.index(0)]) for _ in range(2))
                return f'{of}[{low}..{high.removeprefix("checked ")}]' if low or not high.startswith('checked ') else f'{of}[checked ..{high.removeprefix("checked ")}]'
        if ty in INTS + ['f64', 'f32', 'char'] and depth and r.random() < 0.3:
            of = r.choice(INTS + ['f64', 'f32', 'char'])
            how = r.choice(['to_', 'wrapping_to_', 'truncated_to_'] + ['try_to_'] * (r.random() < self.wrong))
            fits = of == ty or ty in ('f64', 'f32') or (of in ('f64', 'f32') and ty != 'char') or (of, ty) in (('u8', 'char'), ('char', 'u32'), ('i32', 'i64'), ('u8', 'i64'), ('u8', 'usize'), ('u32', 'i64'))
            if r.random() > self.wrong * 2:
                how = 'to_' if fits and 'f' not in of else 'truncated_to_' if 'f' in of else 'wrapping_to_'
                if ty == 'char' and of != 'u8':
                    of, how = 'u8', 'to_'
            given = r.choice(self.names(of) or [{'char': "'c'", 'f64': '1.5', 'f32': '2.5f32'}.get(of, '3' + of)]) if r.random() < 0.8 or not self.wrong else self.operand(of, depth - 1)
            return f'{given}.{how}{ty}()' if not self.r.random() < 0.02 else f'(-{self.operand("i32", 0)}).{how}{ty}()'
        if ty in ('Slice[i64]', 'Slice[u8]', 'List[i64]') and not self.names(ty):
            return {'Slice[i64]': '[1, 2, 3][..]', 'Slice[u8]': '[1u8, 2][..]', 'List[i64]': 'list()'}[ty]
        return super().value(ty, depth)

    def stmt(self, depth):
        r, self.is_head = self.r, False
        if r.random() < 0.5:
            ty = r.choice([*INTS, 'bool', 'f64', *ELEMENTS, 'Str', 'Tone', 'char'])
            of = self.place(ty, 3)
            if of:
                op = '='
                if r.random() < 0.5 and (ty in INTS + ['f64', 'bool'] or r.random() < self.wrong):
                    op = r.choice(['+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '<<=', '>>='][:5 if ty == 'f64' and r.random() > self.wrong else 10][5 if ty == 'bool' and r.random() > self.wrong else 0:])
                value = of if r.random() < 0.02 else self.value(r.choice(INTS) if op in ('<<=', '>>=') and r.random() < 0.5 else ty, depth)
                if r.random() < self.wrong / 2:
                    of = r.choice([of + '.a', of + '[0]', of + '[0..1]', 'gone', 'LIMIT', f'{of}[checked 1].a', 'list()[0]', 'small(1).a', f'sum(1, 2)', f'part(a0)[0]', '(a0, 1).1'])
                return f'{of} {op} {value}'
        return super().stmt(depth)


def place_programs():
    """Functions with elements, ranges, assignments and casts."""
    r = random.Random(9)
    texts = []
    for i in range(6000):
        places = Places(r, 0 if i % 3 == 0 else 0.02 if i % 3 == 1 else 0.08)
        texts.append(PLACE_FIXTURE + '\n'.join(places.function(n, r.choice([1, 2, 6])) for n in range(r.randint(1, 4))) + '\nfn main() {}\n')
    return {f'bench/sema/modules/place{i:05}.ks': t for i, t in enumerate(texts)}


LOOP_FIXTURE = PLACE_FIXTURE + """@soa
type Wide { a: i64, name: String }
type Up { n: i64 }
impl Iter for Up { type Item = i64
fn next(inout self) -> Option[i64] { None } }
type Pairs { n: i64 }
impl Iter for Pairs { type Item = (i64, String)
fn next(inout self) -> Option[(i64, String)] { None } }
type Holds { io: BlockingIo, n: i64 }
fn up() -> Up { Up(n: 1) }
fn maybe(a: i64) -> Option[i64] { Some(a) }
fn fails(a: i64) -> Result[i64, Str] { Ok(a) }
fn ends(a: i64) -> Result[(), Str] { Ok(()) }
fn other(a: i64) -> Result[i64, bool] { Ok(a) }
fn log(io: BlockingIo, a: i64) {}
fn names() -> List[String] { List.new() }
fn cols() -> List[Col] { List.new() }
"""
# What a loop goes through, by the type of its variable.
LOOPED = {**ELEMENTS, 'Wide': ['List[Wide]'], '(i64, String)': ['Pairs', 'List[(i64, String)]'], '(i64, bool)': ['List[(i64, bool)]', 'SliceMut[(i64, bool)]', 'Slice[(i64, bool)]'], 'String': ['List[String]', 'Slice[String]']}
LOOPED['i64'] = LOOPED['i64'][:3] + ['Up']
LOOPED_VALUES = {'i64': ['up()', 'Up(n: 2)', '[1, 2][..]', 'list()', 'list()[..]', 'Up'], '(i64, String)': ['Pairs(n: 1)'], 'String': ['names()'], 'Col': ['cols()'], '(i64, bool)': ['[(1, true)][..]']}


class Loops(Places):
    """With loops, what leaves them, `defer` and `?`."""

    loops = 0
    in_defer = False

    def ty(self):
        r = self.r
        if self.is_result:
            if r.random() < 0.5:
                self.is_result = False
                return r.choice(['Option[i64]', 'Result[i64, Str]', 'Result[(), Str]'])
        elif self.is_head and r.random() < 0.5:
            return r.choice([*r.choice(list(LOOPED.values())), 'Option[i64]', 'Result[i64, Str]', 'BlockingIo', 'Holds'])
        return super().ty()

    def function(self, number, most):
        self.loops, self.in_defer, self.result = 0, False, '()'
        return super().function(number, most)

    def value(self, ty, depth):
        r = self.r
        if ty == 'Result[(), Str]':
            return r.choice(['Ok(())', 'ends(1)', 'Err("a")'])
        if ty in ('i64', '()') and r.random() < 0.12 and (not self.in_defer or r.random() < self.wrong):
            of = [('maybe', 'Option[i64]')] * (ty == 'i64' and (self.result == 'Option[i64]' or r.random() < self.wrong))
            of += [('fails' if ty == 'i64' else 'ends', 'Result[i64, Str]' if ty == 'i64' else 'Result[(), Str]')] * (self.result.startswith('Result') or r.random() < self.wrong)
            of += [('other', 'Result[i64, bool]'), ('sum', 'i64'), ('deep', 'Deep'), ('small', 'Small')] * (r.random() < self.wrong / 2)
            if of:
                name, given = r.choice(of)
                return f'{r.choice(self.names(given) or [f"{name}({self.value(chr(105) + str(64), 0)})"])}?'
        return super().value(ty, depth)

    def body(self, given, depth, most=3):
        """The block of a loop with these variables."""
        self.scopes.append([(n, t) for n, t in given if n != '_'])
        self.loops += 1
        text = self.block(None, depth, most)
        self.loops -= 1
        self.scopes.pop()
        return text

    def deferred(self, depth):
        before, self.loops, self.in_defer = (self.loops, self.in_defer), 0, True
        text = self.block(None, depth, 2)
        self.loops, self.in_defer = before
        return text

    def looped(self, ty):
        """Something to go through, with elements of this type."""
        r = self.r
        of = self.place(r.choice(LOOPED[ty]), 2) if r.random() < 0.85 else None
        if of is None:
            return r.choice(LOOPED_VALUES[ty]) if ty in LOOPED_VALUES else None
        kind = r.random()
        return f'{of}.iter()' if kind < 0.25 else f'{of}[{r.choice(["", "1"])}..]' if kind < 0.35 else of

    def stmt(self, depth):
        r, self.is_head = self.r, False
        wrong = r.random() < self.wrong
        kind = r.random()
        self.count += 1
        name = f'x{self.count}' if not wrong or r.random() < 0.7 else r.choice(['Some', '_', 'a0', 'Up'])
        if kind < 0.12 and (self.loops and not self.in_defer or wrong):
            jump = r.choice(['break', 'continue'])
            return jump if r.random() < 0.2 else f'if {self.value("bool", 1)} {{ {jump} }}'
        if kind < 0.2:
            ios = [f'log({n}, 1)' for n in self.names('BlockingIo')] + [f'log({n}.io, 1)' for n in self.names('Holds')]
            if ios:
                return f'defer {{ {r.choice(ios)} }}' if r.random() < 0.5 and not self.in_defer else r.choice(ios)
        if not depth or kind > 0.62:
            text = super().stmt(depth)
            return 'let _ = 3' if text.startswith('return') and self.in_defer and not wrong else text
        if kind < 0.3:
            ty = r.choice(INTS)
            if wrong and r.random() < 0.5:
                low, high = r.choice([('5', '2'), ('3', '-2'), ("'a'", "'b'"), ('1.5', '2.5'), ('a0', '1'), ('0', 'true'), ('1u8', '2i8'), ('gone', '1'), ('0', 'gone')])
            else:
                low, high = r.choice(['0', '1', '0' + ty, self.operand(ty, 0)]), self.operand(ty, 1)
            return f'for {name} in {low}..{high} {self.body([(name, ty)], depth - 1)}'
        if kind < 0.48:
            ty = r.choice([*LOOPED])
            of = self.looped(ty) if not wrong or r.random() < 0.5 else self.value(r.choice([self.ty(), 'Str', 'String', 'Array[i64, 3]', 'i64']), 1)
            if of:
                if ty.startswith('(') and r.random() < 0.6 or wrong and r.random() < 0.3:
                    names = [r.choice(['_', f'{p}{self.count}']) for p in ('pqr' if wrong and r.random() < 0.5 else 'pq')]
                    return f'for ({", ".join(names)}) in {of} {self.body(list(zip(names, ty[1:-1].split(", "))), depth - 1)}'
                return f'for {name} in {of} {self.body([(name, ty)], depth - 1)}'
        if kind < 0.53:
            return f'while {self.value("bool" if not wrong else self.ty(), 1)} {self.body([], depth - 1)}'
        if kind < 0.56:
            return f'loop {self.body([], depth - 1)}'
        if kind < 0.6 and (not self.in_defer or wrong):
            word = 'errdefer' if self.result.startswith('Result') and r.random() < 0.5 or wrong else 'defer'
            return f'{word} {self.deferred(depth - 1)}'
        return super().stmt(depth)


def loop_programs():
    """Functions with loops, `defer` and `?`."""
    r = random.Random(10)
    texts = []
    for i in range(6000):
        loops = Loops(r, 0 if i % 3 == 0 else 0.02 if i % 3 == 1 else 0.08)
        texts.append(LOOP_FIXTURE + '\n'.join(loops.function(n, r.choice([1, 2, 5])) for n in range(r.randint(1, 4))) + '\nfn main() {}\n')
    return {f'bench/sema/modules/loop{i:05}.ks': t for i, t in enumerate(texts)}


MOVE_FIXTURE = """type Name { text: String, n: i64 }
type Pair { left: Name, right: String, n: i64 }
type Shut { name: String }
impl Drop for Shut { fn drop(inout self) {} }
@derive(Clone)
type Copied { text: String }
type Bare { n: i64 }
enum Kind { Nothing, One(String), Two(Name, String) }
fn text() -> String { String.new() }
fn name() -> Name { Name(text: text(), n: 1) }
fn pair() -> Pair { Pair(left: name(), right: text(), n: 1) }
fn shut() -> Shut { Shut(name: text()) }
fn copied() -> Copied { Copied(text: text()) }
fn bare() -> Bare { Bare(n: 1) }
fn kind() -> Kind { Kind.Nothing }
fn both() -> (String, Name) { (text(), name()) }
fn maybe() -> Option[String] { None }
fn texts() -> List[String] { List.new() }
fn bares() -> List[Bare] { List.new() }
fn is_so() -> bool { true }
fn fails() -> Result[(), Str] { Ok(()) }
fn drop_it[T](move x: T) {}
fn swallow[T](move x: T) -> bool { true }
fn back[T](move x: T) -> T { move x }
fn look[T](x: T) -> bool { true }
fn change[T](inout x: T) {}
fn first(xs: List[Bare]) -> let Bare { xs[checked 0] }
fn run(f: fn() -> bool) -> bool { f() }
"""
# The fields of each type.
MOVE_FIELDS = {
    'Name': [('text', 'String'), ('n', 'i64')], 'Pair': [('left', 'Name'), ('right', 'String'), ('n', 'i64')], 'Shut': [('name', 'String')],
    'Copied': [('text', 'String')], '(String, Name)': [('0', 'String'), ('1', 'Name')], 'Bare': [('n', 'i64')],
}
MOVE_VALUES = {
    'String': 'text()', 'Name': 'name()', 'Pair': 'pair()', 'Shut': 'shut()', 'Copied': 'copied()', 'Bare': 'bare()', 'Kind': 'kind()',
    '(String, Name)': 'both()', 'Option[String]': 'maybe()', 'List[String]': 'texts()', 'List[Bare]': 'bares()', 'i64': '1',
}


class Moves:
    """Functions without type errors that move variables and parts of them on some of their ways."""

    def __init__(self, r, most=7):
        self.most = most
        self.r, self.scopes, self.count, self.loops, self.deferred, self.in_closure = r, [], 0, 0, False, False

    def place(self, changes=False):
        """A place, its type, and whether it is a whole variable."""
        r = self.r
        known = [v for scope in self.scopes for v in scope if v[2] or not changes]
        if not known:
            return None
        text, ty, _ = r.choice(known[-5:])
        whole = True
        while ty in MOVE_FIELDS and r.random() < 0.45:
            field, ty = r.choice(MOVE_FIELDS[ty])
            text, whole = f'{text}.{field}', False
        if ty.startswith('List') and r.random() < 0.3:
            text, ty, whole = f'{text}[checked 0]', ty[5:-1], False
        return text, ty, whole

    def value(self, ty):
        r = self.r
        of = [p for p in (self.place() for _ in range(6)) if p and p[1] == ty]
        if of and r.random() < 0.7:
            text = r.choice(of)[0]
            return r.choice([f'move {text}', f'back(move {text})', text, f'move {text}'])
        if ty == 'Name' and r.random() < 0.4:
            return f'Name(text: {self.value("String")}, n: 2)'
        if ty == 'Kind' and r.random() < 0.6:
            return f'Kind.One({self.value("String")})'
        if ty == '(String, Name)' and r.random() < 0.6:
            return f'({self.value("String")}, {self.value("Name")})'
        return MOVE_VALUES[ty]

    def test(self, depth=2):
        r, of = self.r, self.place()
        if of is None or r.random() < 0.3:
            return 'is_so()'
        if depth and r.random() < 0.3:
            return f'{self.test(depth - 1)} {r.choice(["&&", "||"])} {self.test(depth - 1)}'
        return f'swallow(move {of[0]})' if r.random() < 0.4 else f'look({of[0]})'

    def new(self, ty, value):
        self.count += 1
        is_var = self.r.random() < 0.6
        self.scopes[-1].append((f'v{self.count}', ty, is_var))
        return f'{"var" if is_var else "let"} v{self.count} = {value}'

    def block(self, depth, given=()):
        self.scopes.append(list(given))
        text = ' '.join(self.stmt(depth) + '\n' for _ in range(self.r.randint(1, 3)))
        self.scopes.pop()
        return f'{{ {text} }}'

    def stmt(self, depth):
        r = self.r
        kind = r.random()
        if kind < 0.14:
            ty = r.choice(list(MOVE_VALUES))
            return self.new(ty, self.value(ty))
        if kind < 0.3 or not depth and kind > 0.6:
            of = self.place()
            return f'drop_it(move {of[0]})' if of else 'let _ = 1'
        if kind < 0.42:
            of = self.place()
            return f'let _ = look({of[0]})' if of else 'let _ = 1'
        if kind < 0.56:
            of = self.place(True)
            if of is None:
                return 'let _ = 1'
            return f'{of[0]} = {self.value(of[1])}' if r.random() < 0.85 else f'change(&{of[0]})'
        if kind < 0.6:
            jumps = ['break', 'continue'] * (self.loops > 0) + ['return Ok(())', 'fails()?', 'return Err("a")'] * (not self.in_closure)
            return f'if {self.test(1)} {{ {r.choice(jumps)} }}' if jumps and not self.deferred else 'let _ = 2'
        if not depth:
            return 'let _ = 3'
        if kind < 0.72:
            text = f'if {self.test()} {self.block(depth - 1)}'
            return text + (f' else {self.block(depth - 1)}' if r.random() < 0.6 else '')
        if kind < 0.84:
            self.loops += 1
            head = r.choice(['for _ in 0..3', 'loop', f'while {self.test(1)}', 'for v0 in texts().into_iter()'])
            text = f'{head} {self.block(depth - 1, [("v0", "String", False)] if "v0" in head else [])}'
            self.loops -= 1
            return text[:-1] + 'break }' if head == 'loop' else text
        if kind < 0.89 and not self.deferred:
            before, self.loops, self.deferred = self.loops, 0, True
            text = f'{r.choice(["defer", "defer", "errdefer"])} {self.block(depth - 1)}'
            self.loops, self.deferred = before, False
            return text
        if kind < 0.96:
            of = next((p for p in (self.place() for _ in range(8)) if p and p[1] in ('Kind', 'Option[String]', 'Name')), None)
            if of:
                arms = {
                    'Kind': [('Kind.Nothing', []), ('Kind.One(m)', ['m String']), ('Kind.Two(m, k)', ['m Name', 'k String'])],
                    'Option[String]': [('Some(m)', ['m String']), ('None', [])],
                    'Name': [('Name(text: m, n: _)', ['m String'])],
                }[of[1]]
                texts = [f'{p} => {self.block(depth - 1, [(*v.split(" "), False) for v in vs])}\n' for p, vs in arms]
                return f'match {of[0]} {{ {"".join(texts)} }}'
        before, self.in_closure, loops, self.loops = self.in_closure, True, self.loops, 0
        body = self.test(1)
        self.in_closure, self.loops = before, loops
        return f'let _ = run(fn() => {body})'

    def function(self, number):
        r = self.r
        params = []
        self.scopes, text = [[]], []
        for i in range(r.randint(1, 4)):
            ty, how = r.choice(list(MOVE_VALUES)), r.choice(['', 'move ', 'move ', 'inout '])
            params.append(f'{how}p{i}: {ty}')
            self.scopes[0].append((f'p{i}', ty, how == 'inout '))
        lines = '\n    '.join(self.stmt(3 if self.most > 3 else 1) for _ in range(r.randint(2, self.most)))
        return f'fn f{number}({", ".join(params)}) -> Result[(), Str] {{\n    {lines}\n    Ok(())\n}}'


def move_programs():
    """Half of them are so short that many have no error: what is dropped in these is compared as a part of the access list."""
    r = random.Random(19)
    return {f'bench/sema/modules/move{i:05}.ks': MOVE_FIXTURE + '\n'.join(Moves(r, 3 if i % 2 else 7).function(n) for n in range(r.randint(1, 2))) + '\nfn main() {}\n' for i in range(2000)}


LOAN_FIXTURE = """type Named { name: Str, n: i64 }
type Row { text: String, xs: List[i64], n: i64 }
type Watch { on: Str }
impl Drop for Watch { fn drop(inout self) {} }
type Holds[T] { item: T, n: i64 }
trait Lends {
    fn shown(self) -> Str
    fn add(inout self, s: Str)
}
impl Lends for Row {
    fn shown(self) -> Str { self.text.as_str() }
    fn add(inout self, s: Str) { self.text.push_str(s) }
}
impl Row {
    fn cells(self) -> Slice[i64] { self.xs[..] }
}
fn text() -> String { String.new() }
fn texts() -> List[String] { List.new() }
fn list() -> List[i64] { List.new() }
fn row() -> Row { Row(text: text(), xs: list(), n: 1) }
fn rows() -> List[Row] { List.new() }
fn is_so() -> bool { true }
fn same(s: Str) -> Str { s }
fn one_of(a: Str, b: Str) -> Str { if is_so() { a } else { b } }
fn first_of(xs: List[String]) -> Str { xs[checked 0].as_str() }
fn cut(xs: Slice[i64]) -> Slice[i64] { xs }
fn maybe(s: Str) -> Option[Str] { Some(s) }
fn named(s: Str) -> Named { Named(name: s, n: 1) }
fn grow(inout xs: List[i64]) { xs.push(1) }
fn save(inout names: List[Str], s: Str) { names.push(move s) }
fn put(inout to: Str, s: Str) { to = s }
fn fill(xs: SliceMut[i64], from: Slice[i64]) {}
fn copy_to(inout t: String, s: Str) {}
fn at(xs: List[Row]) -> let Row { xs[checked 0] }
fn at_mut(inout xs: List[Row]) -> inout Row { xs[checked 0] }
fn look[T](x: T) -> bool { true }
fn look_two[A, B](a: A, b: B) -> bool { true }
fn change[T](inout x: T) {}
fn change_with[A, B](inout a: A, b: B) {}
fn wrap[T](move x: T) -> Holds[T] { Holds(item: move x, n: 1) }
fn back[T](move x: T) -> T { move x }
fn drop_it[T](move x: T) {}
fn run(f: fn() -> bool) -> bool { f() }
fn run_two(f: fn() -> bool, g: fn() -> bool) -> bool { f() && g() }
fn once(f: fn(String) -> bool) -> bool { f(text()) }
fn each(xs: List[String], f: fn(String) -> bool) {}
fn pick(xs: List[String], f: fn(String) -> Str) -> Str { f(xs[checked 0]) }
fn edit(inout xs: List[i64], f: fn(i64) -> bool) {}
"""


class Loaned:
    """Functions without type errors that make views, change what they borrow from, and use them again."""

    # The value of a new variable of each type that owns something.
    OWN = {'String': 'text()', 'List[String]': 'texts()', 'List[i64]': 'list()', 'Row': 'row()', 'List[Row]': 'rows()'}
    GIVEN = []
    VIEWS = ['Str', 'Str', 'Str', 'Slice[i64]', 'Slice[i64]', 'SliceMut[i64]', 'Named', 'Option[Str]', '(Str, i64)', 'List[Str]', 'Watch', 'Holds[Str]', 'Slice[String]']

    def __init__(self, r, most):
        self.r, self.most, self.scopes, self.count, self.loops, self.closed, self.ret = r, most, [], 0, 0, False, ''

    def of(self, ty, changes=False):
        """A variable of the type."""
        known = [v[0] for scope in self.scopes for v in scope if v[1] == ty and (v[2] or not changes)]
        return self.r.choice(known[-4:]) if known else None

    def pick(self, *options):
        return self.r.choice([o for o in options if o] or [''])

    def place(self, ty, changes=False):
        """A place of a type that owns something, also as a part of another one."""
        r, options = self.r, [self.of(ty, changes)] * 4
        rows = self.of('List[Row]', changes)
        row = self.of('Row', changes)
        if rows:
            row = self.pick(row, row, f'{rows}[checked 0]', f'at_mut(&{rows})' if changes else f'at({rows})')
        options.append({'String': row and f'{row}.text', 'List[i64]': row and f'{row}.xs', 'Row': row}.get(ty))
        texts = self.of('List[String]', changes)
        if ty == 'String' and texts:
            options.append(f'{texts}[checked {r.randint(0, 1)}]')
        return self.pick(*options)

    def value(self, ty, depth=2):
        r = self.r
        again = lambda t=ty: self.value(t, depth - 1)
        known = self.of(ty)
        if ty in self.OWN:
            return self.OWN[ty]
        if known and (r.random() < 0.4 or not depth):
            return known if ty not in ('List[Str]', 'Watch') else f'back(move {known})' if r.random() < 0.3 else self.fresh(ty)
        if not depth:
            return self.fresh(ty)
        if ty == 'Str':
            any_row = self.of('T')
            t, xs, n, o, p, names, h, w, row, ts = self.place('String'), self.of('List[String]'), self.of('Named'), self.of('Option[Str]'), self.of('(Str, i64)'), self.of('List[Str]'), self.of('Holds[Str]'), self.of('Watch'), self.place('Row'), self.of('Slice[String]')
            return self.pick(*[any_row and f'{any_row}.shown()'] * 4, *[t and f'{t}.as_str()'] * 5, f'same({again()})', f'one_of({again()}, {again()})', f'{again()}.trim()', xs and f'first_of({xs})', n and f'{n}.name', o and f'{o}.unwrap_or({self.moved(depth - 1)})',
                             p and f'{p}.0', names and f'{names}[checked 0]', h and f'{h}.item', w and f'{w}.on', row and f'{row}.shown()', ts and f'{ts}[checked 0].as_str()', 'text().as_str()' if r.random() < 0.2 else '',
                             f'(if is_so() {{ {again()} }} else {{ {again()} }})', xs and f'pick({xs}, fn(x: String) => {r.choice(["x.as_str()", again()])})')
        if ty == 'Slice[i64]':
            xs, row, m = self.place('List[i64]'), self.place('Row'), self.of('SliceMut[i64]')
            return self.pick(*[xs and f'{xs}[..]'] * 3, xs and f'{xs}.as_slice()', f'cut({again()})', row and f'{row}.cells()', known and f'{known}[..]', m and f'{m}[..]', self.fresh(ty))
        if ty == 'SliceMut[i64]':
            xs = self.place('List[i64]', True)
            return f'{xs}.as_slice_mut()' if xs else self.fresh(ty)
        if ty == 'Slice[String]':
            xs = self.of('List[String]')
            return self.pick(xs and f'{xs}[..]', known) or self.fresh(ty)
        if ty == 'Named':
            return self.pick(f'Named(name: {again("Str")}, n: 2)', f'named({again("Str")})')
        if ty == 'Option[Str]':
            return self.pick(f'Some({again("Str")})', f'maybe({again("Str")})', 'None')
        if ty == '(Str, i64)':
            return f'({again("Str")}, 1)'
        if ty == 'Holds[Str]':
            return self.pick(f'wrap({self.moved(depth - 1)})', f'Holds(item: {again("Str")}, n: 3)')
        if ty == 'Watch':
            return f'Watch(on: {again("Str")})'
        return self.fresh(ty)

    def moved(self, depth=2):
        text = self.value('Str', depth)
        return f'move {text}' if re.fullmatch(r'[a-z][\w.]*', text) else text

    def other(self, name, ty):
        text = self.value(ty)
        return text if text != name else self.fresh(ty)

    def fresh(self, ty):
        return {'Str': '"k"', 'Slice[i64]': 'list()[..]', 'SliceMut[i64]': 'list().as_slice_mut()', 'Slice[String]': 'texts()[..]', 'Named': 'named("k")', 'Option[Str]': 'maybe("k")', '(Str, i64)': '("k", 1)',
                'List[Str]': 'List[Str].new()', 'Watch': 'Watch(on: "k")', 'Holds[Str]': 'wrap("k")'}[ty]

    def new(self, ty, value):
        self.count += 1
        is_var = self.r.random() < 0.65
        self.scopes[-1].append((f'v{self.count}', ty, is_var))
        return f'{"var" if is_var else "let"} v{self.count}: {ty} = {value}'

    def block(self, depth, given=(), most=3):
        self.scopes.append(list(given))
        text = ''.join(self.stmt(depth) + '\n' for _ in range(self.r.randint(1, most)))
        self.scopes.pop()
        return f'{{ {text} }}'

    def use(self):
        r = self.r
        ty = r.choice(self.VIEWS)
        known = self.of(ty) or self.of('Str')
        f = self.of('fn')
        if f and r.random() < 0.35:
            return f'let _ = {f}()'
        return f'let _ = look({known or self.value("Str")})' if r.random() < 0.75 else f'let _ = look_two({known or self.value("Str")}, {self.value(r.choice(self.VIEWS[:6]))})'

    def change(self):
        r = self.r
        t, xs, names, row, rows, n, s, m = self.place('String', True), self.place('List[i64]', True), self.of('List[Str]', True), self.place('Row', True), self.of('List[Row]', True), self.of('Named', True), self.of('Str', True), self.of('SliceMut[i64]')
        texts, h, o = self.of('List[String]', True), self.of('Holds[Str]', True), self.of('Option[Str]', True)
        c, any_row = self.of('fn'), self.of('T', True)
        v = lambda ty: self.value(ty)
        return self.pick(*[any_row and f'{any_row}.add({v("Str")})'] * 3, *[t and f'{t}.push_str({v("Str")})'] * 2, t and f'{t} = text()', t and f'copy_to(&{t}, {v("Str")})', t and f'{t}.clear()', xs and f'{xs}.push(1)', xs and f'{xs}[checked 0] = 2', xs and f'grow(&{xs})',
                         xs and f'change_with(&{xs}, {v("Slice[i64]")})', xs and f'edit(&{xs}, fn(x: i64) => {self.test()})', names and f'{names}.push({self.moved()})', names and f'save(&{names}, {v("Str")})', names and f'{names}.clear()',
                         names and f'{names}[checked 0] = {v("Str")}', row and f'{row}.add({v("Str")})', row and f'{row}.n = 3', rows and f'{rows}.push(row())', rows and f'at_mut(&{rows}).n = 4', n and f'{n}.name = {v("Str")}', *[s and f'{s} = {self.other(s, "Str")}'] * 2,
                         s and f'put(&{s}, {v("Str")})', m and f'{m}[checked 0] = 3', m and f'fill({m}, {v("Slice[i64]")})', texts and f'{texts}.push(text())', texts and f'{texts}[checked 0] = text()', h and f'{h}.item = {v("Str")}', o and f'{o} = {self.other(o, "Option[Str]")}',
                         o and f'let _ = {o}.take()', texts and f'let _ = {texts}.pop()', c and f'change_with(&{t}, {c})' if t else '') or 'let _ = 1'

    def test(self, depth=1):
        r, f = self.r, self.of('fn')
        if depth and r.random() < 0.2:
            return f'{self.test(0)} {r.choice(["&&", "||"])} {self.test(0)}'
        view = self.of(r.choice(self.VIEWS)) or self.of('Str')
        return self.pick('is_so()', view and f'look({view})', view and f'look({view})', f and f'{f}()', f and f'run({f})')

    def closure(self, params=''):
        """One that gives a `bool`, and changes at most one variable."""
        r = self.r
        before, self.closed, loops, self.loops = self.closed, True, self.loops, 0
        given = [('x', 'String', False)] if 'x: String' in params else []
        changed = self.r.choice([v for scope in self.scopes for v in scope if v[2] and v[1] != 'fn'] or [None])
        frozen = [[(n, t, w and (n, t, w) == changed) for n, t, w in scope] for scope in self.scopes]
        scopes, self.scopes = self.scopes, frozen
        # A variable that a closure may change is written in front.
        if changed and r.random() < 0.55:
            capture = f'[&{changed[0]}]'
        else:
            capture, self.scopes = '', [[(n, t, False) for n, t, _ in scope] for scope in scopes]
        self.scopes.append(given)
        lines = ' '.join((self.change() if capture and r.random() < 0.7 else self.use()) + '\n' for _ in range(r.randint(1, 2)))
        text = f'fn{capture}({params}) -> bool {{ {lines} {self.test()} }}'
        self.scopes, self.closed, self.loops = scopes, before, loops
        return text

    def stmt(self, depth):
        r, kind = self.r, self.r.random()
        if kind < 0.05:
            ty = r.choice(list(self.OWN))
            return self.new(ty, self.value(ty))
        if kind < 0.27:
            ty = r.choice(self.VIEWS)
            return self.new(ty, self.value(ty))
        if kind < 0.46:
            return self.use()
        if kind < 0.68 or not depth:
            return self.change()
        if kind < 0.72:
            of = self.of(r.choice([*self.OWN, 'Str', 'Watch']))
            jumps = ['break', 'continue'] * 2 * (self.loops > 0) + ([self.leave()] if not self.closed else [])
            return self.pick(of and f'drop_it(move {of})' if r.random() < 0.3 else '', *[f'if {self.test()} {{ {j} }}' for j in jumps]) or self.use()
        if kind < 0.79:
            return f'if {self.test()} {self.block(depth - 1)}' + (f' else {self.block(depth - 1)}' if r.random() < 0.5 else '')
        if kind < 0.9:
            texts, names, xs, m, rows = self.of('List[String]'), self.of('List[Str]'), self.place('List[i64]'), self.of('List[i64]', True), self.of('List[Row]', True)
            heads = [('for _ in 0..3', []), (f'while {self.test()}', []), (texts and f'for x in {texts}', [('x', 'String', False)]), (names and f'for x in {names}', [('x', 'Str', False)]), (xs and f'for x in {xs}[..]', []), (f'for x in {self.value("Slice[i64]")}', []),
                     (texts and f'for (i, x) in {texts}.iter().enumerate()', [('x', 'String', False)]), (rows and f'for x in {rows}.iter_mut()', []), (f'for x in {self.value("Str")}.split(" ")', [('x', 'Str', False)]), (texts and f'for x in {texts}.iter().map(fn(t: String) => t.as_str())', [('x', 'Str', False)])]
            head, given = r.choice([h for h in heads if h[0]])
            self.loops += 1
            text = f'{head} {self.block(depth - 1, given)}'
            self.loops -= 1
            return text
        if kind < 0.92:
            o = self.of('Option[Str]')
            text = o or self.value("Option[Str]")
            return f'match {text if text != "None" else self.fresh("Option[Str]")} {{ Some(q) => {self.block(depth - 1, [("q", "Str", False)])}\nNone => {self.block(depth - 1)}\n}}'
        if kind < 0.93 and not self.closed:
            loops, self.loops, self.closed = self.loops, 0, True
            text = f'defer {self.block(0, most=2)}'
            self.loops, self.closed = loops, False
            return text
        texts = self.of('List[String]')
        if r.random() < 0.5:
            made = self.closure()
            self.count += 1
            self.scopes[-1].append((f'f{self.count}', 'fn', False))
            return f'let f{self.count} = {made}'
        return self.pick(f'let _ = run({self.closure()})', f'let _ = run_two({self.closure()}, {self.closure()})', f'let _ = once({self.closure("x: String")})', texts and f'each({texts}, {self.closure("x: String")})')

    def leave(self):
        return f'return {self.value(self.ret)}' if self.ret != 'bool' else 'return false'

    def function(self, number, is_generic=False):
        """The function, and a call of it if it is generic, as its instances get errors of their own."""
        r = self.r
        self.scopes, self.closed, self.ret, params = [list(self.GIVEN)], False, r.choice(['bool', 'bool', 'bool', 'Str', 'Slice[i64]', 'Named', 'Option[Str]']), []
        given = []
        for i in range(r.randint(2, 5)):
            ty = r.choice([*self.OWN, *self.OWN, 'Str', 'Slice[i64]', 'SliceMut[i64]', 'Named', 'List[Str]', 'Option[Str]'])
            how = r.choice(['', 'inout ', 'inout ', 'move '])
            if is_generic and i < 2:
                ty = 'T'
            if how == 'move ' and ty in ('Str', 'Slice[i64]', 'SliceMut[i64]'):
                how = ''
            params.append(f'{how}p{i}: {ty}')
            given.append((how, ty))
            self.scopes[0].append((f'p{i}', ty, how == 'inout '))
        lines = [self.new(ty, self.value(ty)) for ty in r.sample(list(self.OWN), 2)]
        lines += [self.stmt(2 if self.most > 5 else 1) for _ in range(r.randint(2, self.most))]
        if r.random() < 0.7:
            lines.append(self.use())
        lines.append('true' if self.ret == 'bool' else self.value(self.ret))
        body = '\n    '.join(lines)
        made = [f'var a{i} = {self.OWN[ty] if ty in self.OWN else "row()" if ty == "T" else self.fresh(ty)}\n' for i, (_, ty) in enumerate(given)]
        call = f'let _ = f{number}({", ".join({"inout ": "&", "move ": "move "}.get(how, "") + f"a{i}" for i, (how, _) in enumerate(given))})\n'
        return f'fn f{number}{"[T: Lends]" * is_generic}({", ".join(params)}) -> {self.ret} {{\n    {body}\n}}', '    if is_so() {\n' + ''.join(made) + call + '}\n' if is_generic else ''


INSIDE_FIXTURE = """use std.mem.Handle
use std.mem.Pool
use std.mem.RegionBox
use std.rc.Rc
use std.sync.Arc
""" + LOAN_FIXTURE + """fn any_row() -> Handle[Row] { Handle[Row].invalid() }
fn any_str() -> Handle[Str] { Handle[Str].invalid() }
type Kept { rc: Rc[Row], pool: Pool[Row], n: i64 }
fn kept() -> Kept { Kept(rc: Rc.new(row()), pool: Pool.new(), n: 1) }
fn rc_of(k: Kept) -> let Rc[Row] { k.rc }
fn pool_of(inout k: Kept) -> inout Pool[Row] { k.pool }
fn count[T](x: T) -> usize { 1 }
"""


class Inside(Loaned):
    """The same with `Rc`, `Arc`, `Pool` and views of single elements, whose methods run a closure on what is in them."""

    OWN = {**Loaned.OWN, 'Rc[Row]': 'Rc.new(row())', 'Arc[String]': 'Arc.new(text())', 'Rc[Str]': 'Rc.new("k")', 'Pool[Row]': 'Pool[Row].new()', 'Pool[Str]': 'Pool[Str].new()', 'Kept': 'kept()'}
    GIVEN = [('b', 'RegionBox[Row]', True)]
    HOLDERS = ['Rc[Row]', 'Rc[Row]', 'Arc[String]', 'Rc[Str]', 'Pool[Row]', 'Pool[Row]', 'Pool[Str]', 'RegionBox[Row]', 'MutElem[Row]']

    def holder(self, ty, changes):
        kept = self.of('Kept', changes)
        parts = {'Rc[Row]': [f'{kept}.rc', '' if changes else f'rc_of({kept})'], 'Pool[Row]': [f'{kept}.pool', f'pool_of(&{kept})' if self.of('Kept', True) == kept else '']}
        return self.pick(*[self.of(ty, changes and ty != 'MutElem[Row]')] * 2, *(parts.get(ty, []) if kept else []), '' if changes or ty == 'RegionBox[Row]' else self.OWN.get(ty) if self.r.random() < 0.1 else '')

    def inside(self):
        """A call of such a method, and the type of its result."""
        r, ty = self.r, self.r.choice(self.HOLDERS)
        what = ty[ty.index('[') + 1:-1]
        name = r.choice(['with_ref', 'get_mut', 'make_mut'] if ty[:2] in ('Rc', 'Ar') else ['with_ref', 'with_mut'])
        if name == 'make_mut' and what == 'Row' and r.random() < 0.9:
            name = 'get_mut'
        on = self.holder(ty, name != 'with_ref')
        if not on:
            return None
        changes = name != 'with_ref'
        before, self.closed, loops, self.loops, scopes = self.closed, True, self.loops, 0, self.scopes
        changed = r.choice([v for scope in scopes for v in scope if v[2] and v[1] not in ('fn', 'MutElem[Row]')] or [None])
        capture = changed and r.random() < 0.45
        self.scopes = [[(n, t, w and bool(capture) and (n, t, w) == changed) for n, t, w in scope] for scope in scopes] + [[('x', what, changes)]]
        lines = [self.stmt(1) if r.random() < 0.7 else self.change() if capture or changes else self.use() for _ in range(r.randint(0, 2))]
        out = r.choice(['bool', 'bool', 'Str', 'Str', '()'])
        x = {'Row': 'x.text.as_str()', 'String': 'x.as_str()', 'Str': 'x'}[what]
        tail = {'bool': self.test(), 'Str': x if r.random() < 0.6 else self.value('Str'), '()': ''}[out]
        self.scopes, self.closed, self.loops = scopes, before, loops
        text = f'fn{f"[&{changed[0]}]" if capture else ""}({"inout " * (changes != (r.random() < 0.02))}x{f": {what}" * (r.random() < 0.2)}){f" -> {out}" * (r.random() < 0.3)} {{ ' + ''.join(line + '\n' for line in lines) + tail + ' }'
        handle = ('any_row(), ' if what == 'Row' else 'any_str(), ') if ty.startswith('Pool') else ''
        if r.random() < 0.02:
            handle, text = r.choice([('', text), (handle, '1'), ('1, ', text), (handle, 'fn() => 1')])
        return f'{on}.{name}({handle}{text})', f'Option[{out}]' if handle or name == 'get_mut' else out

    def stmt(self, depth):
        r = self.r
        if r.random() < 0.4:
            made = self.inside()
            if made:
                text, ty = made
                return self.new(ty, text) if ty in ('Str', 'Option[Str]') and r.random() < 0.8 else f'let _ = {text}'
        if r.random() < 0.15:
            pool, rows, rc, names, k = self.of('Pool[Row]', True), self.of('List[Row]', True), self.of('Rc[Row]'), self.of('Pool[Str]', True), self.of('Kept', True)
            return self.pick(pool and f'let _ = {pool}.remove(any_row())', pool and f'let _ = {pool}.insert(row())', names and f'let _ = {names}.insert({self.value("Str")})', names and f'{names}.clear()', rc and f'let _ = count({rc}.clone())', pool and f'let _ = {pool}.len()', k and f'{k} = kept()',
                             rows and f'for m in {rows}.iter_mut() {self.block(depth - 1, [("m", "MutElem[Row]", False)])}') or self.use()
        return super().stmt(depth)


def inside_programs():
    r = random.Random(21)
    texts = {}
    for i in range(1400):
        made = []
        for n in range(4):
            of = Inside(r, 4 if i % 3 else 7)
            text = of.function(n)[0]
            made.append(text.replace('(', '(inout b: RegionBox[Row], ', 1))
        texts[f'bench/sema/modules/inside{i:05}.ks'] = INSIDE_FIXTURE + '\n'.join(made) + '\nfn main() {}\n'
    return texts


SPAWN_FIXTURE = """use std.rc.Rc
use std.sync.Mutex
use std.sync.MutexGuard
use std.sync.RwLock
use std.task.Task
use std.task.TaskGroup
use std.thread.thread_scope
use std.thread.thread_spawn
""" + LOAN_FIXTURE + """type Locks { m: Mutex[i64], rw: RwLock[i64], n: i64 }
fn send[I: Io](io: I) {}
fn send_all[I: Io](io: I, s: Str) {}
fn take(move s: String) {}
fn length(s: String) -> usize { s.byte_len() }
fn address(xs: List[i64]) -> usize { 1 }
"""


class Spawned(Loaned):
    """The same with threads, tasks and locks."""

    OWN = {**Loaned.OWN, 'Locks': 'Locks(m: Mutex.new(1), rw: RwLock.new(1), n: 1)'}
    GIVEN = [('b', 'BlockingIo', False), ('tasks', 'group', False)]

    def started(self, depth, scope):
        """A call that starts a thread or a task, and the type of its result."""
        r = self.r
        scopes, before, loops = self.scopes, self.closed, self.loops
        self.closed, self.loops = True, 0
        known = [v for s in scopes for v in s if v[1] not in ('fn', 'scope', 'group', 'BlockingIo', 'guard', 'handle')]
        owned = [v for v in known if v[1] in self.OWN]
        moved = r.sample(owned, min(len(owned), r.randint(0, 2))) if r.random() < (0.9 if not scope else 0.35) else []
        writable = [v for v in known if v[2] and v not in moved]
        changed = r.choice(writable) if writable and r.random() < 0.05 else None
        see = lambda v: v in moved or (r.random() < 0.8 if scope else r.random() < 0.05)
        self.scopes = [[(n, t, (n, t, w) in moved or (n, t, w) == changed) for n, t, w in s if t in ('scope', 'group') or see((n, t, w))] for s in scopes] + [[]]
        lines = [self.stmt(depth - 1) for _ in range(r.randint(0, 2))]
        lines += [self.pick(f'take(move {n})' if t == 'String' else f'drop_it(move {n})', f'if is_so() {{ drop_it(move {n}) }}' if r.random() < 0.3 else '', t == 'Row' and f'take(move {n}.text)') for n, t, _ in moved if r.random() < 0.4]
        out = r.choice(['()', 'bool', 'String', 'String', 'Str', 'List[i64]', 'List[i64]', 'Rc[i64]'] if r.random() < 0.4 else ['()', 'bool'])
        given = [n for n, t, _ in moved if t == out]
        tail = {'()': '', 'bool': 'true', 'String': f'move {given[0]}' if given else 'text()', 'Str': '"k"' if r.random() < 0.6 else self.value('Str'), 'List[i64]': f'move {given[0]}' if given else 'list()', 'Rc[i64]': 'Rc.new(1)'}[out]
        self.scopes, self.closed, self.loops = scopes, before, loops
        captures = [f'move {n}' for n, _, _ in moved] + ([f'&{changed[0]}'] if changed else [])
        what = 'fn' + (f'[{", ".join(captures)}]' if captures else '') + f'(){f" -> {out}" * (out != "()" or r.random() < 0.1)} {{ ' + ''.join(line + '\n' for line in lines) + tail + ' }'
        return f'{scope + ".spawn" if scope and scope != "tasks" else scope + ".start" if scope else "thread_spawn"}({what})', out

    def locked(self):
        """A lock, or a call that may wait."""
        r = self.r
        k = self.of('Locks')
        guard = self.of('guard')
        calls = ['send(b)', 'send_all(b, "k")', 'b.println("k")', guard and f'drop_it(move {guard})', guard and f'let _ = look({guard})', f'let _ = run(fn() -> bool {{ send(b)\ntrue }})']
        if k and r.random() < 0.6:
            made = r.choice([f'{k}.m.lock()', f'{k}.rw.read()', f'{k}.rw.write()'])
            if r.random() < 0.1:
                return f'let _ = {made}'
            self.count += 1
            self.scopes[-1].append((f'g{self.count}', 'guard', False))
            return f'let g{self.count} = {made}'
        return self.pick(*calls)

    def stmt(self, depth):
        r, kind = self.r, self.r.random()
        if kind < 0.14:
            return self.locked() or self.use()
        if kind < 0.42 and depth:
            scope, group = self.of('scope'), self.of('group')
            where = self.pick(scope, group, scope, group, '' if r.random() < 0.9 else None) if scope or group else ''
            if not where and r.random() < 0.6 and not self.closed:
                self.count += 1
                name = f's{self.count}'
                scopes, loops, self.loops, closed, self.closed = self.scopes, self.loops, 0, self.closed, True
                changed = [v[0] for s in scopes for v in s if v[2]]
                capture = r.choice(changed) if changed and r.random() < 0.6 else ''
                self.scopes = [[(n, t, w and n == capture) for n, t, w in s] for s in scopes]
                text = f'thread_scope(fn{f"[&{capture}]" if capture else ""}({name}) {self.block(depth, [(name, "scope", False)], 4)})'
                self.scopes, self.loops, self.closed = scopes, loops, closed
                return text
            text, out = self.started(depth, where)
            if out == '()' or r.random() < 0.3:
                return f'let _ = {text}' if out != '()' or not where else text
            self.count += 1
            self.scopes[-1].append((f'h{self.count}', 'handle', False))
            return f'let h{self.count} = {text}'
        if kind < 0.47:
            handle = self.of('handle')
            return f'let _ = {handle}.{r.choice(["join", "wait"])}()' if handle else self.use()
        return super().stmt(depth)


def spawn_programs():
    r = random.Random(22)
    texts = {}
    for i in range(600):
        made = [Spawned(r, 3 if i % 3 else 6).function(n)[0].replace('(', '(b: BlockingIo, tasks: TaskGroup, ', 1) for n in range(3)]
        texts[f'bench/sema/modules/spawn{i:05}.ks'] = SPAWN_FIXTURE + '\n'.join(made) + '\nfn main() {}\n'
    return texts


REGION_FIXTURE = """use std.mem.Region
use std.mem.RegionBox
use std.mem.RegionId
use std.rc.Rc
type Kept { p: *i64, n: i64 }
type Pair[T] { a: T, b: i64 }
type Node { next: Option[RegionId[i64]], n: i64 }
fn is_so() -> bool { true }
fn look[T](x: T) -> bool { true }
fn put_ptr(inout to: *i64, p: *i64) { to = p }
fn put_kept(inout to: Kept, p: *i64) { to.p = p }
fn put_id(inout to: List[RegionId[i64]], move id: RegionId[i64]) { to.push(move id) }
fn put[T: Copy](inout to: T, x: T) { to = x }
fn both[T](inout x: T, inout y: T) { swap(&x, &y) }
fn make(inout r: Region, n: i64) -> RegionId[i64] { r.alloc_id(n) }
fn one[T](move x: T) -> List[T] { var made = List[T].new()
made.push(move x)
made }
fn sum(xs: Slice[i64]) -> i64 { 1 }
fn fill(xs: SliceMut[i64], x: i64) {}
fn keep_region(move r: Region) {}
fn first(p: *i64, q: *i64) -> *i64 { p }
fn run(f: fn() -> bool) -> bool { f() }
fn with(p: *i64, f: fn(*i64) -> bool) -> bool { f(p) }
fn made[T: Copy](x: T, inout r: Region) -> T { let id = r.alloc_id(move x)
r.get(id) }
"""


class InRegion:
    """Functions with `region` blocks, what points into them, and ways out."""

    # The value of a new variable of each type, without a region.
    EMPTY = {'i64': '1', '*i64': 'Ptr[i64].null()', 'RegionId[i64]': 'RegionId[i64].invalid()', 'List[RegionId[i64]]': 'List[RegionId[i64]].new()', 'List[*i64]': 'List[*i64].new()',
             'Kept': 'Kept(p: Ptr[i64].null(), n: 1)', 'Option[*i64]': 'None', 'Slice[i64]': '[1, 2][..]', 'Node': 'Node(next: None, n: 1)', 'Pair[*i64]': 'Pair(a: Ptr[i64].null(), b: 1)',
             '(*i64, i64)': '(Ptr[i64].null(), 1)', 'List[i64]': 'one(1)', 'usize': '1usize', 'List[usize]': 'List[usize].new()'}

    def __init__(self, r):
        self.r, self.scopes, self.count, self.closed, self.loops = r, [], 0, False, 0

    def of(self, ty, changes=False):
        known = [v[0] for scope in self.scopes for v in scope if v[1] == ty and (v[2] or not changes)]
        return self.r.choice(known) if known else None

    def pick(self, *options):
        return self.r.choice([o for o in options if o] or [''])

    def value(self, ty, depth=2):
        r, again = self.r, lambda t=ty: self.value(t, depth - 1)
        known, reg, box, ids = self.of(ty), self.of('Region', True), self.of('RegionBox[i64]'), self.of('RegionId[i64]')
        copied = f'{known}.clone()' if known and (ty == 'RegionId[i64]' or ty.startswith('List')) else known if ty not in ('Kept', 'Node') else f'move {known}' if known and not self.closed and r.random() < 0.2 else None
        if not depth:
            return copied or self.EMPTY[ty]
        kept, ps, cells, some, pair, nested = self.of('Kept'), self.of('List[*i64]'), self.of('SliceMut[i64]', True), self.of('Option[*i64]'), self.of('(*i64, i64)'), self.of('Pair[*i64]')
        if ty == '*i64':
            return self.pick(copied, copied, *[box and f'{box}.as_ptr()'] * 3, kept and f'{kept}.p', ps and f'{ps}[checked 0]', reg and f'{reg}.alloc({again("i64")}).as_ptr()', cells and f'ptr_of(&{cells}[checked 0])', pair and f'{pair}.0',
                             nested and f'{nested}.a', known and f'first({again()}, {again()})', f'(if is_so() {{ {again()} }} else {{ {again()} }})', some and f'{some}.unwrap()') or self.EMPTY[ty]
        if ty == 'RegionId[i64]':
            node = self.of('Node')
            return self.pick(copied, copied, *[reg and f'{reg}.alloc_id({again("i64")})'] * 2, reg and f'make(&{reg}, 2)', self.of('List[RegionId[i64]]') and f'{self.of("List[RegionId[i64]]")}[checked 0].clone()', node and f'{node}.next.clone().unwrap()') or self.EMPTY[ty]
        if ty == 'i64':
            xs = self.of('Slice[i64]')
            return self.pick('2', copied, box and f'{box}.get()', box and f'{box}.value() + 1', reg and ids and f'{reg}.get({ids})', cells and f'{cells}[checked 1]', xs and f'sum({xs})', reg and f'made(3, &{reg})', kept and f'{kept}.n')
        if ty == 'Slice[i64]':
            return self.pick(copied, cells and f'{cells}[..]', cells and f'{cells}.as_slice()', reg and f'{reg}.alloc_slice(3usize, 1).as_slice()') or self.EMPTY[ty]
        if ty == 'usize':
            ptr = self.of('*i64')
            return self.pick(copied, ptr and f'{ptr}.addr()') or self.EMPTY[ty]
        return self.pick(copied, {'Kept': f'Kept(p: {again("*i64")}, n: {again("i64")})', 'Option[*i64]': f'Some({again("*i64")})', 'Node': f'Node(next: Some({again("RegionId[i64]")}), n: 1)',
                                  'Pair[*i64]': f'Pair(a: {again("*i64")}, b: 2)', '(*i64, i64)': f'({again("*i64")}, {again("i64")})', 'List[*i64]': f'one({again("*i64")})',
                                  'List[RegionId[i64]]': f'one({again("RegionId[i64]")})'}.get(ty)) or self.EMPTY[ty]

    def new(self, ty, value, is_var=None):
        self.count += 1
        is_var = self.r.random() < 0.6 if is_var is None else is_var
        self.scopes[-1].append((f'v{self.count}', ty, is_var))
        return f'{"var" if is_var else "let"} v{self.count}{f": {ty}" if value in self.EMPTY.values() or self.r.random() < 0.5 else ""} = {value}'

    def change(self):
        ty = self.r.choice(list(self.EMPTY))
        to, other, ids, ps = self.of(ty, True), self.of(ty, True), self.of('List[RegionId[i64]]', True), self.of('List[*i64]', True)
        ptr, kept, node, box, reg, cells = self.of('*i64', True), self.of('Kept', True), self.of('Node', True), self.of('RegionBox[i64]', True), self.of('Region', True), self.of('SliceMut[i64]', True)
        id = self.of('RegionId[i64]')

        def v(ty):
            text = self.value(ty)
            return text if text != to else self.EMPTY[ty]
        return self.pick(*[to and f'{to} = {v(ty)}'] * 3, ids and f'{ids}.push({v("RegionId[i64]")})', ids and f'put_id(&{ids}, {v("RegionId[i64]")})', ps and f'{ps}.push({v("*i64")})', ptr and f'put_ptr(&{ptr}, {v("*i64")})',
                         kept and f'{kept}.p = {v("*i64")}', kept and f'put_kept(&{kept}, {v("*i64")})', node and f'{node}.next = Some({v("RegionId[i64]")})', box and f'{box}.set({v("i64")})', box and f'{box}.value_mut() = 3',
                         reg and id and f'{reg}.set({id}, {v("i64")})', cells and f'fill({cells}, {v("i64")})', cells and f'{cells}[checked 0] = {v("i64")}', ptr and f'put(&{ptr}, {v("*i64")})',
                         to and other and to != other and f'both(&{to}, &{other})', reg and self.r.random() < 0.03 and f'keep_region(move {reg})') or 'let _ = is_so()'

    def closure(self, params='', given=()):
        """One that gives a `bool`, and changes at most one variable."""
        r, scopes, closed, loops = self.r, self.scopes, self.closed, self.loops
        changed = r.choice([v for s in scopes for v in s if v[2]] or [None])
        self.scopes = [[(n, t, bool(changed) and n == changed[0]) for n, t, _ in s if t != 'fn'] for s in scopes] + [list(given)]
        self.closed, self.loops = True, 0
        lines = ''.join((self.change() if r.random() < 0.8 else self.stmt(0)) + '\n' for _ in range(r.randint(1, 2)))
        self.scopes, self.closed, self.loops = scopes, closed, loops
        return f'fn{f"[&{changed[0]}]" if changed else ""}({params}) -> bool {{ {lines}is_so() }}'

    def block(self, depth, given=(), most=4, tail=None):
        self.scopes.append(list(given))
        text = ''.join(self.stmt(depth) + '\n' for _ in range(self.r.randint(1, most)))
        if tail:
            text += self.value(tail) + '\n'
        self.scopes.pop()
        return f'{{ {text} }}'

    def in_region(self, depth, tail=None):
        self.count += 1
        return f'region r{self.count} {self.block(depth, [(f"r{self.count}", "Region", True)], 5, tail)}'

    def stmt(self, depth):
        r, kind = self.r, self.r.random()
        reg = self.of('Region', True)
        if reg and kind < 0.2:
            made = r.choice([('RegionBox[i64]', f'{reg}.alloc({self.value("i64")})'), ('SliceMut[i64]', f'{reg}.alloc_slice(4usize, {self.value("i64")})'), ('RegionId[i64]', f'{reg}.alloc_id({self.value("i64")})')])
            return self.new(*made)
        if kind < 0.36:
            ty = r.choice(list(self.EMPTY))
            return self.new(ty, self.value(ty))
        if kind < 0.6 or not depth:
            return self.change()
        if kind < 0.72:
            return self.in_region(depth - 1)
        if kind < 0.8:
            ty = r.choice(['i64', 'i64', 'i64', '*i64', 'RegionId[i64]', 'Kept', 'usize', 'List[RegionId[i64]]'])
            return self.new(ty, self.in_region(depth - 1, ty))
        if kind < 0.85:
            return f'if is_so() {self.block(depth - 1)}' + (f' else {self.block(depth - 1)}' if r.random() < 0.4 else '')
        if kind < 0.9:
            self.loops += 1
            text = f'while is_so() {self.block(depth - 1)}'
            self.loops -= 1
            return text
        if kind < 0.93 and self.loops:
            return f'if is_so() {{ {r.choice(["break", "continue"])} }}'
        fn = self.of('fn')
        if fn and r.random() < 0.5:
            return f'let _ = {fn}()'
        if r.random() < 0.4:
            return f'let _ = with({self.value("*i64")}, {self.closure("p: *i64", [("p", "*i64", False)])})'
        if r.random() < 0.4:
            return f'let _ = run({self.closure()})'
        text = self.closure()
        self.count += 1
        self.scopes[-1].append((f'f{self.count}', 'fn', False))
        return f'let f{self.count} = {text}'

    def function(self, number):
        self.scopes, self.count = [[]], 0
        params = ', '.join(f'inout {name}: {ty}' for name, ty in [('a', 'Kept'), ('b', '*i64'), ('c', 'List[RegionId[i64]]'), ('q', 'Region')] if self.r.random() < 0.3 and not self.scopes[0].append((name, ty, True)))
        lines = [self.new(ty, self.EMPTY[ty], True) for ty in self.r.sample(list(self.EMPTY), 2)]
        lines += [self.in_region(2) if i == 0 else self.stmt(2) for i in range(self.r.randint(1, 3))]
        return f'fn f{number}({params}) {{ ' + '\n'.join(lines) + '\n}'


def region_programs():
    r = random.Random(23)
    texts = {}
    for i in range(1200):
        texts[f'bench/sema/modules/region{i:05}.ks'] = REGION_FIXTURE + '\n'.join(InRegion(r).function(n) for n in range(4)) + '\nfn main() {}\n'
    return texts


def capture_programs():
    """Closures that callees may skip or never leave, and variables that change while a closure that uses them may still run."""
    r = random.Random(24)
    head = """use std.thread.thread_scope
fn maybe(f: fn()) {}
fn run(f: fn() -> i64) -> i64 { f() }
fn both(inout x: i64, f: fn() -> i64) -> i64 { f() }
fn text() -> String { String.new() }
fn look(s: Str) -> i64 { 1 }
fn is_so() -> bool { true }
"""

    def function(n):
        kinds = r.sample(['i64', 'i64', '(i64, i64)', 'Str', 'String', 'bool'], 2)
        value = {'i64': '1', '(i64, i64)': '(1, 2)', 'Str': 't.as_str()', 'String': 'text()', 'bool': 'is_so()'}
        use = {'i64': '{}', '(i64, i64)': '{}.0', 'Str': 'look({})', 'String': 'look({}.as_str())', 'bool': 'if {} {{ 1 }} else {{ 2 }}'}
        lines = ['var t = text()'] + [f'var v{i}: {ty} = {value[ty]}' for i, ty in enumerate(kinds)]
        closures = 0
        for _ in range(r.randint(3, 7)):
            i = r.randrange(2)
            v, ty = f'v{i}', kinds[i]
            it = use[ty].format(v)
            mark = r.choice(['', '', '', f'[&{v}]', f'[move {v}]' if ty != 'String' else ''])
            change = f'{v} = {value[ty]}'
            kind = r.random()
            if kind < 0.3:
                closures += 1
                lines.append(f'let f{closures} = fn{mark}() -> i64 {{ ' + (change + '\n' if '&' in mark else '') + it + ' }')
            elif kind < 0.55:
                lines.append(r.choice([change, change, 't.push_str("m")', f'if is_so() {{ {change} }}']))
            elif kind < 0.75:
                body = r.choice([change, change, f'{change}\nloop {{}}', 'loop {}', f'if is_so() {{ return }}\n{change}'])
                lines.append(f'maybe(fn{f"[&{v}]" if v in body else ""}() {{ {body} }})')
            elif kind < 0.8 and ty == 'i64':
                lines.append(f'let _ = both(&{v}, fn() => {v})')
            elif kind < 0.86:
                lines.append(f'thread_scope(fn[&{v}](s) {{ s.spawn(fn() {{ let _ = {it} }})\n{r.choice([change, "let _ = is_so()"])} }})')
            elif closures and kind < 0.96:
                lines.append(f'let _ = {r.choice([f"f{closures}()", f"run(f{closures})", "f1()"])}')
            else:
                lines.append(f'let _ = run(fn() => {it})')
        lines += [f'let _ = {use[ty].format(f"v{i}")}' for i, ty in enumerate(kinds)] + (['let _ = f1()'] if closures else [])
        return f'fn f{n}() {{ ' + '\n'.join(lines) + '\n}'

    return {f'bench/sema/modules/capture{i:05}.ks': head + '\n'.join(function(n) for n in range(8)) + '\nfn main() {}\n' for i in range(30)}


def thread_programs():
    """`par for` over all that it can go over, with races and without, and task groups."""
    r = random.Random(25)
    head = """use std.sync.AtomicI64
use std.sync.Ordering
use std.sync.Mutex
@derive(Copy)
type Pair { a: i64, b: i64 }
type Own { a: i64, s: String }
@soa
type Row { x: i64, s: String }
@soa
@derive(Copy)
type Flat { x: i64, y: i64 }
fn add(a: i64, b: i64) -> i64 { a + b }
fn join(a: Pair, b: Pair) -> Pair { Pair(a: a.a + b.a, b: b.b) }
fn all(xs: List[i64]) -> Slice[i64] { xs[..] }
fn put(inout x: i64) { x = 1 }
fn fails() -> Result[i64, IoError] { Ok(1) }
"""
    args = 'io: Io, n: i64, m: usize, k: usize, inout out: List[i64], inout xs: List[i64], inout part: SliceMut[i64], inout grid: Array[i64, 8], texts: List[String], owned: List[Own], rows: List[Row], flat: List[Flat], sum: AtomicI64, lock: Mutex[i64], pair: Pair'

    def function(n):
        index = r.choice(['i', 'i', 'i', '_'])
        over, item = r.choice([('i in 0..m', None), ('i in 0..m', None), ('i in 0..out.len()', None), ('i in 0..n', None), ('i in 3..n', None), ('i in 0i64..m', None),
                               (f'({index}, v) in xs', 'v'), ('v in xs', 'v'), (f'({index}, v) in all(xs)', 'v'), ('(i, v) in part', 'v'), ('(i, v) in grid', 'v'),
                               ('(i, v) in xs[1..]', 'v'), ('(i, v) in owned', 'v.a'), ('(i, v) in rows', 'v.x'), ('(i, v) in flat', 'v.y'), ('v in texts', 'v.byte_len().wrapping_to_i64()'),
                               (f'({index}, c) in out.chunks_mut({r.choice(["k", "4", "4usize", "n"])})', 'c[checked 0]'), ('c in part.chunks_mut(k)', 'c[checked 0]'), ('c in grid.chunks_mut(2)', 'c[checked 1]'),
                               ('(i, c) in out.split_at_offsets_mut(offsets)', 'c[checked 0]'), ('c in xs.split_at_offsets_mut(offsets[..])', 'c[checked 0]'), ('(i, a) in 0..n', None), ('v in [1, 2]', 'v'), ('v in n', 'v')])
        named = 'i' if over.startswith(('i ', '(i')) else None
        i = 'i' if over in ('i in 0..m', 'i in 0..out.len()') or over.startswith('(i') else 'i.wrapping_to_usize()'
        value = lambda: r.choice(['n', 'n + 1', 'pair.a', 'xs[checked 0]', 'texts.len().wrapping_to_i64()', 'late', 'made'] + [item or 'n'] * 4 + ([f'{i}.wrapping_to_i64()'] if named else []))
        lines, before = [], ['var late = n', 'let made = fn[move n]() => n' if False else 'let made = n * 2', 'let offsets = [0usize, 2, 4]']
        for _ in range(r.randint(1, 4)):
            kind = r.random()
            if kind < 0.35 and named:
                at = r.choice([i, i, i, f'{i} * 4 + 1', f'{i} * k + 1', f'{i} * k', f'{i} * 4 + j', f'{i} * k + j', f'{i} + 1', 'j', '0'])
                line = f'{r.choice(["out", "out", "xs", "part", "grid"])}[checked {at}] {r.choice(["=", "+="])} {value()}'
                lines.append(f'for j in 0..{r.choice(["4usize", "4", "3", "k", "5"])} {{ {line} }}' if 'j' in at else line)
            elif kind < 0.42 and 'c' in (item or ''):
                lines.append(f'c[checked {r.choice(["0", "1"])}] = {value()}')
            elif kind < 0.5:
                lines.append(r.choice(['let _ = sum.fetch_add(n, Ordering.SeqCst)', 'late = 1', 'late += n', 'put(&late)', 'out.push(1)', 'let g = lock.lock()\nlet _ = g.value().clone()', 'put(&out[checked 0])']))
            elif kind < 0.62:
                lines.append(r.choice([f'let f = fn() => {value()}\nlet _ = f()', 'let w = pair\nlet _ = w.b', 'let moved = move owned\nlet _ = moved.len()', 'let y = [1, 2, 3]\nlet _ = y[0]', 'let _ = fails()?']))
            elif kind < 0.78:
                lines.append(r.choice([f'if {value()} > 3 {{ continue }}', f'if {value()} > 3 {{ continue }}', f'if {value()} > 3 {{ return }}', 'break', 'while late > 5 { break }', 'for q in 0..3 { if q == 1 { continue } }', 'defer { let _ = sum.fetch_add(1, Ordering.SeqCst) }']))
            else:
                lines.append(f'let _ = {value()}')
        grain = r.choice(['', '', '', '(grain: 4)', '(grain: k)', '(grain: 4i32)'])
        reduce = r.choice([None, None, '+: 0', '+: 0', 'min: n', 'max: 0i64', '*: 1.5', 'add: 0', 'fn(a: i64, b: i64) => if a > b { a } else { b }: 0', 'fn(a, b) => a + b: 1', 'join: pair', 'fn(a: i64, b: i64) => a + late: 0', 'join: 0', '+: pair', '+: "a".to_string()'])
        if reduce:
            tail = {'*: 1.5': '1.5', 'join: pair': 'Pair(a: 1, b: 2)'}.get(reduce, value())
            loop = f'let got = par for{grain} {over} reduce({reduce}) {{ ' + '\n'.join(lines + [tail]) + ' }\nlet _ = got'
        else:
            loop = f'par for{grain} {over} {{ ' + '\n'.join(lines) + ' }'
        shape = r.random()
        if shape < 0.1:
            loop = f'let run = fn[&out]() {{ {loop} }}\nrun()'
        elif shape < 0.16:
            loop = f'let view = xs[..]\n{loop}\nlet _ = view.len()'
        elif shape < 0.22:
            loop = f'par for z in 0..4 {{ {loop} }}'
        return f'fn f{n}({args}) {{ ' + '\n'.join([*before, loop, 'let _ = (late, made, offsets)']) + '\n}'

    def group(n):
        lines = []
        for i in range(r.randint(1, 4)):
            lines.append(r.choice(['g.start(fn() { let _ = sum.fetch_add(1, Ordering.SeqCst) })', f'let t{i} = g.start(fn[move n]() => n)\nlet _ = t{i}.wait(io)', 'let _ = fails()?', 'if n > 3 { return Ok(2) }', 'g.cancel_all()', 'for i in 0..3 { if i == 2 { break } }',
                                   'g.start(fn() { let _ = text.byte_len() })', 'text = "b".to_string()', 'let f = fn() -> Result[i64, IoError] { fails() }\nlet _ = f()', 'defer { let _ = sum.fetch_add(1, Ordering.SeqCst) }', 'cancel_shield { let _ = sum.fetch_add(1, Ordering.SeqCst) }', 'let _ = cancel_shield { n + 1 }', 'let _ = BlockingIo.new().args().len()']))
        body = '\n'.join(lines)
        ret = r.choice(['Result[i64, IoError]'] * 4 + ['Option[i64]'])
        inner = r.choice([f'task_group g {{ {body} }}', f'let got = task_group g {{ {body}\nn }}\nlet _ = got', f'cancel_shield {{ task_group g {{ {body} }} }}'])
        return f'fn g{n}(io: Io, n: i64, sum: AtomicI64) -> {ret} {{ var text = "a".to_string()\n{inner}\nlet _ = text\n{"Ok(n)" if "Result" in ret else "Some(n)"} }}'

    # Only a program without errors has HIR to compare.
    wrong = re.compile(r'0i64|\(i, a\)|in n[ )]|chunks_mut\((4|n)\)|4i32|out\.push|late [+]?=|&late|&out\[|move owned|\?\s|return|break|add: 0i|late: 0|join: 0|\+: pair|to_string\(\):|\+: "|\+ 1\]|\[checked (0|j)\] [+]?=|\* \w+ \+ j|in \[1, 2\]|1\.5|xs\[..\]\n|in xs\.split')

    def right(make, n):
        for _ in range(5000):
            text = make(n)
            body = text.split('\n', 1)[1]
            writes = len(set(re.findall(r'(out|xs|part|grid)\[checked [^\n]* [+]?= ', body)))
            if not wrong.search(body) and writes < 2 and not (writes and ' * ' in body.split('n * 2', 1)[-1]):
                return text
        raise ValueError('no program is right')

    return {f'bench/sema/modules/thread{i:05}.ks': head + '\n'.join([*(function(n) for n in range(12)), *(group(n) for n in range(4))] if i < 12 else [right(function, 0)] if i < 24 else [group(0)]) + '\nfn main() {}\n' for i in range(30)}


def lane_programs():
    """`Simd` and `Mask`, `vector for`, and lists of `@soa` types."""
    r = random.Random(26)
    head = """@soa
@derive(Copy)
type Flat { x: f64, y: i64 }
@soa
type Row { x: f64, name: String, y: i64 }
type Box2 { flat: List[Flat], n: i64 }
fn made() -> List[Flat] { List.new() }
fn eat(move s: String) {}
fn twice[T: SimdElem](v: Simd[T, 4]) -> Simd[T, 4] { v + v }
fn largest[T: SimdElem](v: Simd[T, 4]) -> T { v.reduce_max() }
fn count[T](xs: List[T]) -> usize { xs.len() }
"""
    args = 'v: Simd[f64, 4], w: Simd[f64, 4], q: Simd[i32, 4], m: Mask[f64, 4], xs: List[f64], ns: List[i64], inout out: List[f64], inout ints: List[i64], n: usize, k: f64, late: i64, inout flat: List[Flat], inout rows: List[Row], frozen: List[Flat], inout both: Box2, move text: String'

    def lanes():
        f = lambda: r.choice(['v', 'w', 'v', 'w', 'q', 'v + w', 'v * w', 'twice(v)', 'Simd[f64, 4].splat(k)', 'Simd[f64, 4].load(xs, 0)', 'v.abs()', 'm.select(v, w)', 'v.mul_add(w, v)', '-v', 'v.sqrt()', 'k'])
        g = lambda: r.choice(['m', 'v < w', 'v >= w', '!m', 'm & (v == w)', 'm | m', 'v'])
        return r.choice([lambda: f'let a = {f()}\nlet _ = a.{r.choice(["sum()", "reduce_max()", "product()", "min(w)", "max_fast(w)", "floor()", "shuffle[0, 1, 2, 3]()", "add(w)", "sum(1)"])}',
                         lambda: f'let b = {g()}\nlet _ = b.{r.choice(["any()", "all()", "to_bitmask()", "select(v, w)", "select(q, q)", "count()"])}',
                         lambda: f'{f()}.store(&out, {r.choice(["0", "n", "k"])})', lambda: f'v.store({r.choice(["out", "&xs", "&out", "&ints"])}, 0)', lambda: f'let _ = {f()} {r.choice(["+", "/", "<", "&", "%", "=="])} {f()}',
                         lambda: f'let _ = largest({f()})'])()

    def vectors():
        at = lambda: r.choice(['i', 'i', 'i', 'i + 1', 'i * 2', '2 * i', 'n - i', 'i + n', '0', 'j'])
        value = lambda: r.choice([f'xs[checked {at()}]', f'xs[checked {at()}] * k', 'k', '1.0', f'out[checked {at()}]', 'sqrt(k)', 'a', 'made()[checked i].x', f'if xs[checked i] > k {{ 1.0 }} else {{ xs[checked i] }}', 'late.to_f64()', 'i.to_f64()'])
        lines = [f'let a = {value()}'] if r.random() < 0.6 else []
        lines += r.choices([f'out[checked {at()}] = {value()}', f'out[checked {at()}] += {value()}', 'if k > 1.0 { out[checked i] = k }', f'for j in 0..4usize {{ out[checked {at()}] = {value()} }}', 'ints[checked i] = ns[checked i] * 2', 'break', 'flat[checked i].x = k', 'let _ = count(xs)'], k=r.randint(1, 3))
        return f'vector for{r.choice(["", "", " (width: 8)", " (width: 3)"])} i in 0..{r.choice(["n", "n", "out.len()", "8", "k"])} {{\n' + '\n'.join(lines) + '\n}'

    def columns():
        of, item = r.choice([('flat', 'f'), ('flat', 'f'), ('rows', 'r'), ('rows', 'r'), ('frozen', 'f'), ('both.flat', 'f')])
        key = lambda: r.choice(['x.x', 'x.y', 'x.y + late', 'x', 'x.name.byte_len()' if item == 'r' else 'x.y * 2', 'x.name.as_str()' if item == 'r' else '(x.y, late)', '{ let z = move text\nx.y }'])
        change = lambda: r.choice(['x.y += 1', 'x.x = k', 'x.y = late', 'late += 1', 'ints.push(x.y)', 'x.name.push_str("a")' if item == 'r' else 'x = Flat(x: k, y: 1)', 'return', 'break', f'{of}.clear()', 'eat(move text)', 'let _ = x.y'])
        return r.choice([lambda: f'{of}.sort_by_key(fn{r.choice(["", "", "[move text]", f"[&{of}]" if "." not in of else "[&both]"])}(x) => {key()})',
                         lambda: f'for e in {of}.iter_mut() {{\n' + '\n'.join(r.choices([f'e.with_mut(fn{r.choice(["", "", "[&ints]", "[move text]"])}(inout x) {{ {change()} }})', f'let _ = e.with_ref(fn(x) => {key()})', 'let _ = e', 'if n > 2 { continue }', f'let _ = {of}.len()', f'{of}.clear()'], k=r.randint(1, 2))) + '\n}',
                         lambda: f'for e in {of} {{ ints.push(e.y) }}', lambda: f'for e in {of} {{ {r.choice(["e.x = k", "let g = fn() => e.x", "let _ = e.x", "eat(e.name)"])} }}',
                         lambda: f'let _ = {of}.{r.choice(["get(n)", "first()", "iter()", "as_slice()", "len()", "pop()", "swap_remove(0)", "clone()", "sort()", "capacity()", "index(0)", "reverse()"])}',
                         lambda: f'let _ = {of}[checked n].y', lambda: f'let _ = count({of})', lambda: 'let _ = made()[checked n].x'])()

    texts = {}
    for i in range(30):
        body = '\n'.join(r.choice([lanes, vectors, columns])() for _ in range(r.randint(1, 3)))
        texts[f'bench/sema/modules/lane{i:05}.ks'] = head + f'fn f({args}) {{\n{body}\n}}\n'
    return texts


def mark_programs():
    """Attributes, functions of C, raw pointers, and what only std may call."""
    r = random.Random(27)
    head = """use std.mem
extern "C" fn abs(x: i32) -> i32
extern "C" fn each(p: *i32, f: extern "C" fn(*i32, i32) -> i32) -> i32
type Own { s: String, n: i64 }
@derive(Copy)
type Pair { a: i64, b: i64 }
comptime let N: i64 = 4
fn plain(x: i64) -> i64 { x + 1 }
fn total(xs: Slice[f64]) -> f64 { 1.0 }
fn needs(x: i64) -> i64 requires x != 0 { x }
fn other[T](x: T) {}
fn step(p: *i32, n: i32) -> i32 { n }
unsafe fn danger(p: *i64) -> i64 { p.read() }
"""
    marks = ['@inline', '@cold', '@test', '@fast_math', '@c', '@soa', '@soa', '@align(16)', '@align(3)', '@align', '@align(N)', '@export("made")', '@export', '@multiversion(avx2)', '@multiversion(avx2, avx512)', '@multiversion(sse)', '@multiversion(avx2, avx2)', '@derive(Copy)',
             '@reference(plain)', '@reference(plain, tol = 1e-9)', '@reference(total, tol = 0.5)', '@reference(needs)', '@reference(other)', '@reference(nobody)', '@reference(plain)\n@reference_case(3)', '@reference(plain)\n@reference_case(N * 2)', '@reference(plain)\n@reference_case(true)', '@reference_case(1)', '@reference(total)\n@reference_case([1.0, 2.5])', '@noinline', '@fast']
    types = ['i64', 'i32', 'f64', 'bool', '*i64', '*Pair', 'Pair', 'Str', 'String', 'Own', 'usize', 'u128', 'Slice[f64]', 'Array[i32, 4]', 'Simd[f32, 4]', 'fn(i64) -> i64', 'extern "C" fn(i32) -> i32', 'extern "C" fn(Str) -> i32', '()']

    def declared(i):
        mark = lambda: r.choice(marks) + '\n'
        attributes = ''.join(mark() for _ in range(r.choice([1, 1, 1, 2])))
        return attributes + r.choice([lambda: f'fn d{i}(x: i64) -> i64 {{ x }}', lambda: f'fn d{i}(x: i64) -> i64 {{ x }}', lambda: f'fn d{i}(xs: Slice[f64]) -> f64 {{ 1.0 }}', lambda: f'fn d{i}({r.choice(["", "", "inout ", "move ", "comptime "])}x: {r.choice(types)}) -> {r.choice(types)} {{ abort("") }}', lambda: f'fn d{i}[T](x: T) {{}}',
                                      lambda: f'type D{i} {{ x: {r.choice(types)}, y: {r.choice(types)} }}', lambda: f'type D{i} {{ x: i64, y: f64 }}', lambda: f'type D{i} {{}}', lambda: f'enum D{i} {{ A{i}, B{i}(i64) }}', lambda: f'impl Pair {{ fn d{i}(self) -> i64 {{ self.a }} }}'])()

    def of_c(i):
        return f'extern "C" fn {r.choice([f"c{i}", f"c{i}", "abs", "malloc", "strlen", "printf"])}({", ".join(f"a{k}: {r.choice(types)}" for k in range(r.randint(0, 3)))}) -> {r.choice(types)}'

    def pointers():
        p = lambda: r.choice(['p', 'p', 'q', 's', 'a', 'x', 'Ptr[i64].null()', 'p.offset(1)', 'p.cast[Pair]()', 'xs.as_ptr()', 'Ptr[i64].from_addr(n)'])
        v = lambda: r.choice(['x', '1', 'n', 'move own.s', 'move text', 'text', '&x', 'a.read()', 'danger(p)', 'abs(1)', 'each(c, step)', 'each(c, plain)'])
        line = lambda: r.choice([lambda: f'let _ = {p()}.{r.choice(["read()", "read(1)", "is_null()", "addr()", "cast[u8]()", "cast()", "len()", "offset(n)", "offset(1)", "offset(x: 1)"])}', lambda: f'{p()}.write({v()})', lambda: f'let _ = {v()}', lambda: f'let _ = {p()} {r.choice(["==", "<", "+"])} {p()}',
                                 lambda: f'let _: *{r.choice(["i64", "u8", "Pair"])} = {p()}', lambda: r.choice(['let _ = Ptr[i64].make()', 'let _: Ptr[i64] = p', '__abort()', '__ptr_read(p, 0)', '__io_print("a")', 'let _ = mem.size_of[Own]()', 'let _ = step.addr()', 'par_set_threads(n)', 'let _ = par_num_threads()', 'x = p.read()'])])()
        lines = [line() for _ in range(r.randint(1, 2))]
        return '\n'.join(lines) if r.random() < 0.3 else 'unsafe {\n' + '\n'.join(lines) + '\n}'

    args = 'p: *i64, q: *Own, s: *String, a: *Pair, c: *i32, xs: Slice[i64], inout x: i64, inout own: Own, move text: String, n: usize'
    texts = {}
    for i in range(30):
        parts = [declared(k) for k in range(r.randint(2, 5))] + [of_c(k) for k in range(r.choice([0, 0, 1, 2]))] + [f'fn f{k}({args}) {{\n{pointers()}\n}}' for k in range(r.randint(2, 5))]
        texts[f'bench/sema/modules/mark{i:05}.ks'] = head + '\n'.join(parts) + '\nfn main() {}\n'
    return texts


def loan_programs():
    """Short functions, as Rust shows only the first error about loans in each."""
    r = random.Random(20)
    texts = {}
    for i in range(2000):
        made = [Loaned(r, 4 if i % 3 else 9).function(n, n == 3 and i % 2 == 0) for n in range(4)]
        texts[f'bench/sema/modules/loan{i:05}.ks'] = LOAN_FIXTURE + '\n'.join(text for text, _ in made) + '\nfn main() {\n' + ''.join(call for _, call in made) + '}\n'
    return texts


MATCH_FIXTURE = LOOP_FIXTURE + """enum Kept { Nothing, One(String), Two(Plain, i64), Shut(Closes) }
type Nest { kept: Kept, tone: Tone }
fn kept() -> Kept { Kept.Nothing }
fn some(a: i64) -> Option[Plain] { None }
fn read() -> Result[String, IoError] { Ok(String.new()) }
"""
# The patterns of each type, and the types of their parts. Those of a `type` have names.
SHAPES = {
    'Tone': [('Tone.Low', []), ('Tone.High', []), ('Tone.Other', ['i64'])],
    'Tree[i64]': [('Tree.Leaf', []), ('Tree.Node', ['i64']), ('Tree.Two', ['i64', 'i64'])],
    'parts.Part': [('Part.Empty', []), ('parts.Part.One', ['i64']), ('Part.Both', ['i64', 'u8'])],
    'Option[i64]': [('Some', ['i64']), ('None', [])],
    'Option[Plain]': [('Some', ['Plain']), ('None', [])],
    'Option[Option[String]]': [('Some', ['Option[String]']), ('None', [])],
    'Option[String]': [('Some', ['String']), ('None', [])],
    'Option[Kept]': [('Some', ['Kept']), ('None', [])],
    'Result[i64, Str]': [('Ok', ['i64']), ('Err', ['Str'])],
    'Result[String, IoError]': [('Ok', ['String']), ('Err', ['IoError'])],
    'Kept': [('Kept.Nothing', []), ('Kept.One', ['String']), ('Kept.Two', ['Plain', 'i64']), ('Kept.Shut', ['Closes'])],
    'bool': [('true', []), ('false', [])],
    '(i64, bool)': [('', ['i64', 'bool'])],
    '(Tone, bool)': [('', ['Tone', 'bool'])],
    '(String, u8)': [('', ['String', 'u8'])],
    '(Kept, Option[i64])': [('', ['Kept', 'Option[i64]'])],
    'Small': [('Small', [('a', 'i64')])],
    'Plain': [('Plain', [('a', 'i64'), ('name', 'String')])],
    'Closes': [('Closes', [('a', 'i64')])],
    'Row': [('Row', [('xs', 'List[i64]'), ('n', 'usize'), ('small', 'Small')])],
    'Nest': [('Nest', [('kept', 'Kept'), ('tone', 'Tone')])],
    'shapes.Point': [('shapes.Point', [('x', 'i64')])],
    'parts.Open': [('parts.Open', [('x', 'i64'), ('name', 'String')])],
}
LITERALS = {**{t: ['0', '1', '7', '100', '127'] for t in INTS}, 'i64': ['0', '-1', '9_223_372_036_854_775_807', '1', '3'], 'i8': ['-128', '127', '0'], 'char': ["'a'", "'b'", "'\\n'"]}


class Matches(Loops):
    """With `match`."""

    def ty(self):
        return self.r.choice([*SHAPES]) if self.is_head and not self.is_result and self.r.random() < 0.5 else super().ty()

    def pattern(self, ty, depth):
        """A pattern, its variables, and whether it matches all values."""
        r = self.r
        self.count += 1
        kind = r.random()
        if r.random() < self.wrong / 3:
            ty = r.choice([*SHAPES, *LITERALS])
        if kind < 0.35 or ty not in SHAPES and ty not in LITERALS:
            return '_', [], True
        if kind < 0.7 or not depth:
            name = f'm{self.count}' if r.random() > self.wrong / 4 else r.choice(['m', 'a0', 'Low'])
            return name, [(name, ty)], True
        if ty in LITERALS:
            return r.choice(LITERALS[ty] + ['300', '-129'] * (r.random() < self.wrong and ty != 'char')), [], False
        name, parts = r.choice(SHAPES[ty])
        text, given, is_all = self.shape(name, parts, depth)
        return text, given, is_all and len(SHAPES[ty]) == 1

    def shape(self, name, parts, depth):
        r, made, given, is_all = self.r, [], [], True
        wrong = r.random() < self.wrong / 2
        rest = False
        for part in parts:
            of = part[1] if isinstance(part, tuple) else part
            text, more, whole = self.pattern(of, depth - 1)
            if isinstance(part, tuple):
                kind = r.random()
                if kind < 0.3:
                    rest = True
                    continue
                if kind < 0.6:
                    self.count += 1
                    text, more, whole = part[0], [(part[0], of)], True
                else:
                    text = f'{part[0]}: {text}'
            made.append(text)
            given += more
            is_all &= whole
        if parts and isinstance(parts[0], tuple):
            r.shuffle(made)
        if rest:
            made.append('..')
        if wrong:
            kind = r.randrange(6)
            if kind < 2 and made:
                made = [made[1:], made + made[:1]][kind]
            elif kind == 2:
                made.append('..')
            elif kind == 3:
                name = r.choice(['Low', 'Tone.Lo', 'Ton.Low', 'gone.Tone.Low', 'shapes.Tone.Low', 'Plain', 'Some', 'shapes.Plain', 'std.Some', 'parts.Shut', 'a.b.Plain', 'Kept.One', 'Option.Some'])
            elif kind == 4 and made:
                made[0] = 'zz: ' + made[0]
        return name + (f'({", ".join(made)})' if made or not name else ''), given, is_all

    def matched(self, ty, depth):
        """A `match` that gives a value of type `ty`, or nothing if that is `None`."""
        r = self.r
        known = [t for scope in self.scopes for _, t in scope if t in SHAPES or t in LITERALS]
        of = r.choice(known) if known and r.random() < 0.8 else r.choice([*SHAPES, 'i64', 'char'])
        # What an outer `match` just gave a name.
        inner = [(n, t) for n, t in self.scopes[-1] if n.startswith('m') and t in SHAPES]
        names = self.names(of)
        if inner and r.random() < 0.7:
            name, of = r.choice(inner)
            names = [name]
        value = r.choice(names) if names and r.random() < 0.85 else {'Kept': 'kept()', 'Option[Plain]': 'some(1)', 'Result[String, IoError]': 'read()'}.get(of) or (self.value(of, 1) if of in MADE or of in INTS + ['bool', 'char'] else None)
        if value is None:
            return None
        arms, needs_rest = [], True
        if of in SHAPES and r.random() < 0.85:
            needs_rest = False
            for name, parts in SHAPES[of]:
                if r.random() < 0.12 + self.wrong / 2:
                    needs_rest = True
                    continue
                text, given, is_all = self.shape(name, parts, 0 if r.random() < 0.6 else 2)
                needs_rest |= not is_all
                arms.append((text, given))
            r.shuffle(arms)
        else:
            seen = set()
            for _ in range(r.randint(1, 4)):
                text, given, is_all = self.pattern(of, 2)
                if is_all and of in SHAPES and len(SHAPES[of]) > 1 or text in seen and r.random() > self.wrong:
                    continue
                seen.add(text)
                arms.append((text, given))
                if is_all:
                    needs_rest = False
                    break
        if needs_rest and r.random() > 2 * self.wrong or not needs_rest and r.random() < self.wrong / 3 or not arms and r.random() > self.wrong / 4:
            self.count += 1
            arms.append(r.choice([('_', []), (f'm{self.count}', [(f'm{self.count}', of)])]))
        lines = []
        for text, given in arms:
            self.scopes.append(given)
            owned = [n for n, t in given if t in ('String', 'Plain', 'Kept', 'Closes', 'Option[String]', 'Row')]
            if ty is None:
                body = self.block(None, max(depth - 1, 0), 2)
                nested = self.matched(None, depth - 1) if depth > 0 and r.random() < 0.5 and any(t in SHAPES for _, t in given) else None
                if nested:
                    body = f'{{ {nested} }}'
                elif owned and r.random() < 0.4:
                    self.count += 1
                    body = f'{{ let v{self.count} = {r.choice(["", "move "])}{r.choice(owned)}\n{body[2:]}'
            elif r.random() < 0.05:
                body = f'return {self.value(self.result, 0)}' if self.result != '()' else 'return'
            else:
                body = self.value(ty if r.random() > self.wrong / 3 else self.ty(), max(depth - 1, 0))
            self.scopes.pop()
            lines.append(f'{text} => {body}')
        return f'match {value} {{ ' + '\n'.join(lines) + ' }'

    def value(self, ty, depth):
        if depth and ty != '()' and self.r.random() < 0.12:
            text = self.matched(ty, depth)
            if text:
                return text
        return super().value(ty, depth)

    def stmt(self, depth):
        if depth and self.r.random() < 0.3:
            text = self.matched(None, depth)
            if text:
                return text
        return super().stmt(depth)

    def covering(self, ty, depth, name):
        """Patterns that match all values of `ty` between them, one of them with the variable `name` for a part that owns something, and the type of it."""
        r = self.r
        if ty in ('String', 'IoError') or ty in SHAPES and depth and r.random() < 0.2:
            return [name], ty
        if ty not in SHAPES or not depth:
            return ['_'], None
        shapes = list(SHAPES[ty])
        at = r.choice([i for i, (_, parts) in enumerate(shapes) if parts] or [0])
        made, found = [], None
        for i, (of, parts) in enumerate(shapes):
            rows = [[]]
            for part in parts:
                field, part = part if isinstance(part, tuple) else ('', part)
                texts, more = self.covering(part, depth - 1, name) if i == at and not found else (['true', 'false'], None) if part == 'bool' else (['_'], None)
                found = found or more
                rows = [row + [f'{field}: {t}' if field else t] for row in rows for t in texts]
            made += [of + (f'({", ".join(row)})' if row or not of else '') for row in rows]
        return made, found

    def nest(self, n):
        """A function with a `match` on a variable that a pattern around it made, and so on. The last may move away."""
        r = self.r
        of = r.choice(['Kept', 'Nest', 'Option[Plain]', 'Option[Kept]', 'Option[Option[String]]', 'Result[String, IoError]', '(String, u8)', '(Kept, Option[i64])', '(Tone, bool)', 'bool', 'Plain'])
        head = f'fn n{n}({"move " if r.random() > self.wrong * 5 else ""}p: {of}) {{\n'
        lines, name, tail = [], 'p', ''
        for level in range(r.randint(1, 4)):
            texts, more = self.covering(of, 2, f'q{level}')
            if r.random() < self.wrong * 4:
                texts.pop(r.randrange(len(texts)))
            at = next((i for i, t in enumerate(texts) if f'q{level}' in t), None)
            others = [f'{t} => {{ }}' for i, t in enumerate(texts) if i != at]
            if at is None:
                lines.append(f'match {name} {{ ' + '\n'.join(others) + ' }' if others else '')
                break
            before = r.randrange(len(others) + 1)
            lines.append(f'match {name} {{ ' + '\n'.join(others[:before] + [f'{texts[at]} => {{ ']))
            tail = ' }' + ''.join('\n' + t for t in others[before:]) + ' }' + tail
            of, name = more, f'q{level}'
            if r.random() < 0.3 or of not in SHAPES:
                lines.append(r.choice(['', f'let v = {name}', f'let v = move {name}', f'let v = {name}\nlet w = 1', 'let v: bool = 1' if r.random() < self.wrong * 5 else 'let w = 1']))
                break
        return head + ''.join(lines) + tail + '\n}\n'


def match_programs():
    """Functions with `match` and patterns."""
    r = random.Random(11)
    texts = []
    for i in range(6000):
        matches = Matches(r, 0 if i % 3 == 0 else 0.02 if i % 3 == 1 else 0.08)
        texts.append(MATCH_FIXTURE + '\n'.join(matches.function(n, r.choice([1, 2, 4])) for n in range(r.randint(1, 4))) + '\n' + ''.join(matches.nest(n) for n in range(4)) + 'fn main() {}\n')
    return {f'bench/sema/modules/match{i:05}.ks': t for i, t in enumerate(texts)}


METHOD_FIXTURE = MATCH_FIXTURE.replace('use parts\n', 'use parts\nuse acts\nuse std.collections.Deque\n') + """@derive(Copy, Clone, Eq, Ord, Show)
type Vec2 { a: i64, b: i64 }
impl Add for Vec2 { fn add(self, other: Vec2) -> Vec2 { Vec2(a: self.a + other.a, b: self.b + other.b) } }
impl Mul for Vec2 { fn mul(self, other: Vec2) -> Vec2 { self } }
impl Shl for Vec2 { fn shl(self, other: Vec2) -> Vec2 { other } }
impl Neg for Vec2 { fn neg(self) -> Vec2 { Vec2(a: -self.a, b: -self.b) } }
type Acc { n: i64, name: String, vs: List[Vec2], at: Vec2 }
impl Acc {
fn new(n: i64) -> Acc { Acc(n: n, name: String.new(), vs: List.new(), at: Vec2(a: n, b: n)) }
fn named(move name: String, n: i64) -> Self { Acc(n: n, name: move name, vs: List.new(), at: Vec2(a: n, b: n)) }
fn get(self) -> i64 { self.n }
fn more(inout self, by: i64) { self.n += by }
fn put(inout self, v: Vec2) -> bool {
self.vs.push(move v)
true }
fn take(move self) -> String { self.name }
fn place(self) -> let i64 { self.n }
fn spot(inout self) -> inout i64 { self.n }
fn vec(self, i: usize) -> let Vec2 { self.vs[checked i] }
fn vec_in(inout self, i: usize) -> inout Vec2 { self.vs[checked i] }
fn view(self) -> Slice[Vec2] { self.vs[..] }
unsafe fn raw(self) -> i64 { self.n }
fn below(self, i: usize, n: usize) -> usize requires i < n { i }
fn mixed(self, inout v: Vec2, move s: String) -> i64 { v.a }
}
trait Shape {
fn area(self) -> i64
fn scale(inout self, by: i64)
fn twice(self) -> i64 { self.area() * 2 }
fn into(move self) -> i64
}
trait Label { fn area(self) -> Str }
impl Shape for Vec2 {
fn area(self) -> i64 { self.a * self.b }
fn scale(inout self, by: i64) { self.a *= by }
fn into(move self) -> i64 { self.a } }
impl Shape for Acc {
fn area(self) -> i64 { self.get() + self.at.twice() }
fn scale(inout self, by: i64) { self.at.scale(by) }
fn into(move self) -> i64 { self.n } }
impl Shape for i64 {
fn area(self) -> i64 { self }
fn scale(inout self, by: i64) { self *= by }
fn into(move self) -> i64 { self } }
impl Label for Vec2 { fn area(self) -> Str { "a" } }
type Bag[T] { v: T, n: i64 }
impl[T: Copy] Bag[T] {
fn of(v: T, n: i64) -> Bag[T] { Bag(v: v, n: n) }
fn value(self) -> T { self.v }
fn set(inout self, v: T) { self.v = v }
fn empty() -> i64 { 1 }
fn same(self) -> Bag[T] { Bag(v: self.v, n: 1) }
}
impl[T: Show] Shape for Bag[T] {
fn area(self) -> i64 { self.n }
fn scale(inout self, by: i64) { self.n *= by }
fn into(move self) -> i64 { self.n } }
enum Step { One, Many(i64) }
impl Step {
fn make(n: i64) -> Step { Step.Many(n) }
fn size(self) -> i64 { match self { Step.One => 1
Step.Many(n) => n } }
}
type Table { rows: List[String] }
impl Index for Table { type Idx = Vec2
type Output = i64
fn index(self, i: Vec2) -> i64 { i.a } }
"""
# How `self` is taken, the type of the value, the method, and its parameters as in `FNS`, by result.
METHODS_OF = {
    'i64': [('', 'Acc', 'get', []), ('', 'Acc', 'area', []), ('', 'Vec2', 'twice', []), ('', 'Acc', 'twice', []), ('', 'i64', 'area', []), ('', 'i64', 'twice', []), ('move', 'Acc', 'into', []), ('move', 'Vec2', 'into', []),
            ('', 'Acc', 'place', []), ('&', 'Acc', 'spot', []), ('', 'Acc', 'raw', []), ('', 'Acc', 'mixed', ['&Vec2', 'move String']), ('', 'Bag[i64]', 'value', []), ('', 'Bag[i64]', 'area', []), ('', 'Bag[u8]', 'twice', []),
            ('', 'Step', 'size', []), ('', 'acts.Door', 'width', []), ('', 'acts.Door', 'opened', []), ('', 'Option[i64]', 'unwrap_or', [' i64']), ('', 'i64', 'wrapping_add', [' i64']), ('', 'Bag[Tone]', 'area', []),
            ('', 'i64', 'clone', []), ('', 'Map[String, i64]', 'len', [])],
    'u8': [('', 'Bag[u8]', 'value', []), ('', 'bool', 'to_u8', [])],
    'usize': [('', 'List[i64]', 'len', []), ('', 'Slice[i64]', 'len', []), ('', 'Array[i64, 4]', 'len', []), ('', 'String', 'byte_len', []), ('', 'Str', 'byte_len', []), ('', 'Deque[String]', 'len', []), ('', 'List[Col]', 'len', []),
              ('', 'Acc', 'below', ['checked usize', ' usize']), ('', 'Acc', 'below', [' usize', ' usize']), ('', 'SliceMut[i64]', 'len', [])],
    'bool': [('', 'List[i64]', 'is_empty', []), ('', 'Str', 'starts_with', [' Str']), ('&', 'Acc', 'put', [' Vec2']), ('', 'Option[i64]', 'is_some', []), ('', 'Vec2', 'eq', [' Vec2']), ('', 'Array[i64, 4]', 'is_empty', []),
             ('', 'Map[String, i64]', 'contains_key', [' Str']), ('', 'Map[String, i64]', 'contains_key', [' String']), ('', '(i64, bool)', 'eq', [' (i64, bool)'])],
    '()': [('&', 'Acc', 'more', [' i64']), ('&', 'Vec2', 'scale', [' i64']), ('&', 'i64', 'scale', [' i64']), ('&', 'List[i64]', 'push', ['move i64']), ('&', 'String', 'push_str', [' Str']), ('&', 'Bag[i64]', 'set', [' i64']),
           ('&', 'Bag[u8]', 'scale', [' i64']), ('&', 'acts.Door', 'widen', [' i64']), ('&', 'acts.Door', 'open', [' i64']), ('&', 'List[Vec2]', 'clear', []), ('&', 'SliceMut[i64]', 'swap', [' usize', ' usize']), ('&', 'SliceMut[Vec2]', 'sort', []), ('&', 'Deque[i64]', 'push_back', ['move i64'])],
    'String': [('move', 'Acc', 'take', []), ('', 'Str', 'to_string', []), ('', 'String', 'clone', []), ('', 'i64', 'to_string', []), ('', 'Vec2', 'show', []), ('move', 'acts.Door', 'named', []), ('move', 'Plain', 'copy', [])],
    'Str': [('', 'String', 'as_str', []), ('', 'Str', 'trim', []), ('', 'Str', 'clone', [])],
    'Vec2': [('', 'Vec2', 'clone', []), ('', 'Acc', 'vec', [' usize']), ('&', 'Acc', 'vec_in', [' usize']), ('', 'Vec2', 'add', [' Vec2'])],
    'Option[i64]': [('', 'List[i64]', 'get', [' usize']), ('&', 'List[i64]', 'pop', []), ('', 'Map[String, i64]', 'get', [' Str']), ('', 'Option[i64]', 'clone', [])],
    'Bag[i64]': [('', 'Bag[i64]', 'same', [])],
    'Slice[Vec2]': [('', 'Acc', 'view', [])],
}
# Functions of types.
OF_TYPES = {
    'i64': [('Bag[u8].empty', [])],
    'Acc': [('Acc.new', [' i64']), ('Acc.named', ['move String', ' i64'])],
    'Bag[i64]': [('Bag.of', [' i64', ' i64']), ('Bag[i64].of', [' i64', ' i64'])],
    'Bag[u8]': [('Bag[u8].of', [' u8', ' i64']), ('Bag.of', [' u8', ' i64'])],
    'Bag[Tone]': [],
    'Step': [('Step.make', [' i64'])],
    'acts.Door': [('acts.Door.new', [' i64'])],
    'String': [('String.new', [])],
    'List[i64]': [('List.new', []), ('List[i64].new', []), ('List[i64].with_capacity', [' usize']), ('List.filled', [' usize', ' i64'])],
    'List[String]': [('List.new', []), ('names', [])],
    'Array[i64, 4]': [('Array.filled', [' i64'])],
}
NEW_VALUES = {'Vec2': 'Vec2(a: 1, b: 2)', 'Step': 'Step.One', 'Option[i64]': 'Some(3)', 'String': '"s".to_string()', 'Bag[Tone]': 'Bag(v: Tone.Low, n: 1)', 'Slice[Vec2]': '[Vec2(a: 1, b: 2)][..]'}
METHOD_TYPES = ['Acc', 'Vec2', 'Bag[i64]', 'Bag[u8]', 'Step', 'acts.Door', 'List[Vec2]', 'List[i64]', 'Array[i64, 4]', 'String', 'Str', 'Map[String, i64]', 'Deque[i64]', 'Deque[String]', 'Deque[Vec2]', 'List[String]', 'List[Col]',
                'Table', 'List[Acc]', 'i64', 'SliceMut[Vec2]', 'Option[i64]', 'Slice[i64]', 'SliceMut[i64]', 'Bag[Tone]']


class Methods(Matches):
    """With methods, functions of types, operators of traits, and functions that return places."""

    me = ''

    def names(self, ty):
        return super().names(ty) + (['self', 'self'] if self.me and ty == 'Acc' else [])

    def ty(self):
        r = self.r
        if r.random() < 0.7 and not self.is_result:
            return r.choice(METHOD_TYPES if self.is_head or self.wrong else ['Vec2', 'i64', 'Bag[i64]', 'Bag[u8]', 'Str', 'Option[i64]', 'Step', 'usize', 'bool'])
        if self.is_result and r.random() < 0.5:
            self.is_result = False
            return r.choice(['Vec2', 'i64', 'String', 'Bag[i64]', 'Acc', 'Option[i64]'])
        return super().ty()

    def place(self, ty, depth):
        r = self.r
        if depth and r.random() < 0.5:
            ways = {'i64': [('Acc', 'n'), ('Vec2', 'a'), ('Bag[i64]', 'v'), ('acts.Door', 'n')], 'String': [('Acc', 'name')], 'Vec2': [('Acc', 'at')], 'List[Vec2]': [('Acc', 'vs')], 'u8': [('Bag[u8]', 'v')]}.get(ty, [])
            ways = ways + {'i64': [('Deque[i64]', ''), ('Table', '')], 'Vec2': [('List[Vec2]', ''), ('Deque[Vec2]', ''), ('SliceMut[Vec2]', '')], 'String': [('Deque[String]', ''), ('List[String]', '')], 'Acc': [('List[Acc]', '')]}.get(ty, [])
            r.shuffle(ways)
            for of, part in ways:
                base = self.place(of, depth - 1)
                if base:
                    return f'{base}.{part}' if part else f'{base}[{self.value("Vec2", 0) if of == "Table" else self.index(depth - 1)}]'
        return super().place(ty, depth)

    def receiver(self, mark, ty, depth):
        """What a method is called on."""
        r = self.r
        if mark == 'move':
            names = self.names(ty)
            return r.choice(names) if names and r.random() < 0.5 else self.new(ty, depth)
        of = self.place(ty, 2) if r.random() < 0.8 or mark == '&' else None
        if of or mark == '&' and not self.wrong and r.random() < 0.7:
            return of
        return self.new(ty, depth)

    def new(self, ty, depth):
        """A new value, or `None`."""
        r = self.r
        if OF_TYPES.get(ty) and (depth or not any(p for _, p in OF_TYPES[ty])):
            name, params = r.choice(OF_TYPES[ty])
            return self.call(name, params, depth - 1, r.random() < self.wrong)
        if ty in NEW_VALUES:
            return NEW_VALUES[ty]
        return {'i64': '3', 'Str': '"ab"', 'bool': 'true', 'Array[i64, 4]': '[1, 2, 3, 4]', 'Slice[i64]': '[1, 2][..]', 'Deque[i64]': 'Deque[i64].new()', 'List[Vec2]': 'List[Vec2].new()', '(i64, bool)': '(1, true)'}.get(ty)

    def method(self, ty, depth):
        r = self.r
        mark, of, name, params = r.choice(METHODS_OF[ty])
        base = self.receiver(mark, of, depth - 1)
        if base is None:
            return None
        if base[0] in '-0123456789"[':
            base = f'({base})' if base[0] == '-' else base
        wrong = r.random() < self.wrong
        if wrong and r.random() < 0.5:
            name = r.choice(['len', 'gett', 'ge', 'size', 'copy', 'secret', 'drop', 'append', 'area', 'nothing', 'map', 'count', 'clone', 'filter', 'length', 'empty', 'to_str', 'contains_key', 'wait', 'is_done', 'new', 'of', 'value', 'show', 'show[i64]', 'copy[i64]', 'get[i64, u8]',
                             'twice', 'has', 'summ', 'to_i32', 'to_u8', 'unwrap', 'lines', 'position', 'add', 'neg', 'index', 'raw', 'set', 'with_mut', 'width', 'hash', 'iter', 'widenn'])
        text = self.call(f'{base}.{name}', params, depth - 1, wrong)
        if wrong and r.random() < 0.15 and params:
            text = re.sub(r'\((?=[a-z0-9"])', r.choice(['(by: ', '(i: ', '(v: ', '(zz: ']), text[text.rindex(name):], count=1) if text.startswith(base) else text
            text = f'{base}.{text}' if not text.startswith(base) else text
        return f'unsafe {{ {text} }}' if name == 'raw' and r.random() < 0.9 else text

    def value(self, ty, depth):
        r = self.r
        if r.random() < self.wrong / 2:
            v = r.choice(self.names(self.r.choice(METHOD_TYPES)) or ['1'])
            return r.choice(['Acc.nw(1)', 'Acc.get()', 'Acc.new()', f'Acc.new({v})', 'Bag.empty()', 'Bag.off(1, 2)', 'Bag[bool].of(1, 2)', 'Bag[String].of("a".to_string(), 1)', 'Step.Man(1)', 'Step.mak(1)', 'acts.Door.hidden()', 'acts.Door.nothing()',
                             'i64.foo(1)', 'Str.from_utf8([1u8][..])', 'Array.filled(1)', 'Array.filled(1, 2)', f'{v} + {v}', f'-{v}', f'!{v}', f'{v} < {v}', f'{v} == {v}', f'{v}[0]', f'{v}[1u8]', f'{v} & {v}', f'{v}.copy(1)', f'{v}.drop()', f'{v}.clone()',
                             'List.new()', 'List.nw()', 'Table.index(1)', f'{v}.iter().summ()', f'{v}.map(1)', 'BlockingIo.new()', 'Acc.named(name: "a".to_string(), n: 1)', 'Acc.new[i64](1)', 'names()[0]', 'cols()[1]', 'Shape.area(1)', f'{v} - {v}', '().wait()',
                             'Acc.new(1).more(2)', 'Vec2(a: 1, b: 2).scale(1)', 'list().push(2)', '3.scale(2)', '"a".len()', f'{v}.len()', f'{v}.len(1)', 'Acc.drop()', 'Vec2.clone()', f'{v}.eq(1)', 'Acc.put(1)', f'{v}.wrapping_to_i64[u8]()', f'{v}.clone().scale(1)', f'Acc.new(1).mixed(&{v}.clone(), String.new())', f'Acc.new(1).mixed(&{v}.at.clone(), String.new())', 'match 1 { 1u8 => 1\n_ => 2 }', 'match 1u8 { -1i8 => 1\n1u8 => 3\n_ => 2 }'])
        if depth and r.random() < 0.45:
            kinds = ['method'] * 3 * (ty in METHODS_OF) + ['new'] * (ty in OF_TYPES or ty in NEW_VALUES) + ['op'] * 2 * (ty in ('Vec2', 'bool'))
            kind = r.choice(kinds or [''])
            text = None
            if kind == 'method':
                text = self.method(ty, depth)
            elif kind == 'new':
                text = self.new(ty, depth)
            elif kind == 'op' and ty == 'Vec2':
                text = '-' + self.value(ty, 0) if r.random() < 0.2 else f'({self.value(ty, depth - 1)} {r.choice(["+", "+", "*", "<<", "-" if self.wrong else "+"])} {self.value(ty, depth - 1)})'
            elif kind == 'op':
                of = r.choice(['Vec2', 'Str', '(i64, bool)', 'Vec2', 'Option[i64]'] + ['Acc', 'Tone', 'Bag[i64]', 'Slice[i64]'] * (r.random() < self.wrong * 2))
                sides = [self.value(of, 0) if self.names(of) or of in NEW_VALUES or of == 'Str' else None for _ in range(2)]
                if None not in sides:
                    text = f'({sides[0]} {r.choice(["==", "!=", "<", "<=", ">", ">="][:2 if of in ("Option[i64]", "Tone", "Slice[i64]") else 6])} {sides[1]})'
            if text:
                return text
        if ty not in self.known():
            names = self.names(ty)
            return r.choice(names) if names and r.random() < 0.8 else self.new(ty, depth) or (r.choice(names) if names else 'gone' if r.random() < 0.1 and self.wrong else self.method(ty, 1) if ty in METHODS_OF and depth else None) or super().value(ty, depth)
        value = super().value(ty, depth)
        return NEW_VALUES[ty] if value == '"s"' and r.random() > self.wrong else value

    def known(self):
        return [*MADE, *PARTS, *RANGES, *INTS, *LOOPED_VALUES, 'bool', 'f64', 'f32', 'char', '()', 'Option[i64]', 'Result[i64, Str]', 'Result[(), Str]']

    def stmt(self, depth):
        r, self.is_head = self.r, False
        kind = r.random()
        if kind < 0.18:
            text = self.method('()' if r.random() < 0.8 else r.choice([*METHODS_OF]), max(depth, 1))
            if text:
                return text if '.push' in text or r.random() < 0.9 else f'let _ = {text}'
        elif kind < 0.3:
            of = self.place('Vec2' if r.random() > self.wrong * 2 else r.choice(METHOD_TYPES), 3)
            if of:
                return f'{of} {r.choice(["+=", "*=", "<<=", "+=", "-=" if self.wrong else "+="])} {self.value("Vec2", depth)}'
        elif kind < 0.36:
            base = self.place('Acc', 1)
            if base:
                return r.choice([f'{base}.spot() = {self.value("i64", 1)}', f'{base}.vec_in({self.value("usize", 0)}).a += 1', f'{base}.vec_in(1) += {self.value("Vec2", 0)}'] + [f'{base}.place() = 2', f'{base}.vec(0).a = 1', f'{base}.vec(1).scale(2)', f'{base}.at.clone().scale(2)', f'{base}.at.clone().a = 1', f'{base}.at.clone() = Vec2(a: 1, b: 2)'] * (r.random() < self.wrong * 2))
        elif kind < 0.36 + self.wrong / 3:
            # The same condition twice, if nothing in it has an effect.
            text, items, acc = [r.choice(self.names(t) or [other]) for t, other in (('Str', '"ab"'), ('List[i64]', '[1, 2]'), ('Acc', 'Acc.new(1)'))]
            tests = [f'{text} == "a"', f'"a" < {text}', f'{text}.trim() != "a"', f'{text}.byte_len() == 1', f'{text}.starts_with("a")', f'{items}.len() > 1', f'{items}.is_empty()', f'{items}.len().to_i64() == 2', f'{acc}.get() == 1', f'{acc}.n == 1']
            first = r.choice(tests)
            return f'if {first} {{}} else if {r.choice(tests)} {{}} else if {first} {{}}'
        return super().stmt(depth)

    def placed(self, n):
        """A function that returns a place."""
        r = self.r
        kind = r.choice(['let', 'inout'])
        ty = r.choice(['i64', 'Vec2', 'String', 'u8', 'Acc'])
        of = None
        while not of:
            given = [r.choice(METHOD_TYPES + ['Grid', 'Row']) for _ in range(r.randint(1, 3))]
            self.scopes = [[(f'a{i}', t) for i, t in enumerate(given)]]
            of = self.place(ty, 3)
        if r.random() < self.wrong * 3:
            of = r.choice([self.value(ty, 1), 'a0', self.place(r.choice(METHOD_TYPES), 2) or 'a0'])
        if r.random() < 0.25:
            other = self.place(ty, 2) or of
            of = f'if {self.value("bool", 1)} {{ {of} }} else {{ {other} }}' if r.random() < 0.7 else f'{{ let k = 1\nreturn {of} }}' if r.random() < self.wrong else f'match k {{ 0 => {of}\n_ => {other} }}'
        params = [f'{"inout " if (kind == "inout" or t in ("i64", "Vec2")) and r.random() > self.wrong else r.choice(["", "move "] if self.wrong else [""])}a{i}: {t}' for i, t in enumerate(given)]
        return f'fn p{n}({", ".join(params)}, k: i64) -> {kind} {ty} {{ {of} }}\n'

    def function(self, number, most):
        self.me = self.r.choice(['', '', 'self', 'inout self', 'inout self'])
        text = super().function(number, most)
        if self.me:
            text = text.replace(f'fn f{number}(', f'fn f{number}({self.me}, ', 1).replace(', )', ')', 1)
            text = f'impl Acc {{\n{text}\n}}'
        self.me = ''
        return text


def method_programs():
    """Functions with methods, functions of types, operators of traits, and returned places."""
    r = random.Random(12)
    texts = []
    for i in range(6000):
        methods = Methods(r, 0 if i % 3 == 0 else 0.02 if i % 3 == 1 else 0.08)
        texts.append(METHOD_FIXTURE + '\n'.join(methods.function(n, r.choice([1, 2, 4])) for n in range(r.randint(1, 4))) + '\n' + ''.join(methods.placed(n) for n in range(2)) + 'fn main() {}\n')
    return {f'bench/sema/modules/method{i:05}.ks': t for i, t in enumerate(texts)}


GENERIC_FIXTURE = """trait Shape {
    fn area(self) -> i64
    fn twice(self) -> i64 { self.area() + self.area() }
    fn grow(inout self, by: i64)
    fn eat(move self) -> i64
    fn make(x: i64) -> Self
    fn with[U: Show](self, u: U) -> i64
}
trait Holds {
    type Item
    fn first(self) -> Self.Item
}
@derive(Copy, Eq, Ord)
type Small { a: i64 }
type Owner { name: String }
impl Shape for Small {
    fn area(self) -> i64 { self.a }
    fn grow(inout self, by: i64) { self.a += by }
    fn eat(move self) -> i64 { 1 }
    fn make(x: i64) -> Small { Small(a: x) }
    fn with[U: Show](self, u: U) -> i64 { 2 }
}
impl Holds for Small {
    type Item = i64
    fn first(self) -> i64 { self.a }
}
type P[T] { v: T, n: i64 }
type Q[T: Shape] { v: T }
enum E[T] { One(T), Two(T, i64), Non }
impl[T] P[T] {
    fn new(move v: T) -> P[T] { P(v: move v, n: 1) }
    fn num(self) -> i64 { self.n }
    fn set(inout self, n: i64) { self.n = n }
    fn pair[U: Copy](self, u: U) -> (U, i64) { (u, self.n) }
}
impl[T: Copy] P[T] { fn val(self) -> T { self.v } }
impl[T: Shape] Shape for P[T] {
    fn area(self) -> i64 { self.v.area() }
    fn grow(inout self, by: i64) { self.v.grow(by) }
    fn eat(move self) -> i64 { 3 }
    fn make(x: i64) -> P[T] { loop {} }
    fn with[U: Show](self, u: U) -> i64 { self.v.with(u) }
}
fn same[T: Copy](x: T) -> T { x }
fn area_of[T: Shape](x: T) -> i64 { x.area() }
fn less[T: Ord](x: T, y: T) -> bool { x < y }
fn first_of[T: Copy](x: T, y: i64) -> T { x }
fn count[I: Iter](move it: I) -> i64 {
    var n = 0
    for _ in it { n += 1 }
    n
}
fn say(io: Io, n: i64) { io.println(f"{n}") }
fn say_all[T: Show](io: Io, x: T) { io.println(f"{x}") }
"""


class Generics:
    """Functions with type parameters. Each type of `types` can be a local; `ty` and `value` go by the text of a type."""

    def __init__(self, r, wrong):
        self.r, self.wrong = r, wrong

    def function(self, number):
        r = self.r
        bounds = ['', '', ': Copy', ': Shape', ': Ord', ': Eq', ': Copy + Shape', ': Clone', ': Show', ': Copy + Ord', ': Holds', ': Hash + Eq', ': Add', ': Iter']
        self.params = {'T': r.choice(bounds)}
        if r.random() < 0.35:
            self.params['U'] = r.choice(bounds)
        self.base = list(self.params) + ['i64', 'Str', 'bool', 'Small']
        generics = [k + b for k, b in self.params.items()]
        for k, b in self.params.items():
            if b in (': Holds', ': Iter'):
                extra = r.random()
                self.base.append(k + '.Item')
                if extra < 0.3:
                    generics.append(f'{k}.Item = i64')
                elif extra < 0.6:
                    generics.append(f'{k}.Item: {r.choice(["Copy", "Show", "Shape"])}')
        self.io = r.random() < 0.2
        self.locals = []
        args = ['io: Io'] if self.io else []
        for i in range(r.randint(1, 4)):
            ty = self.ty(2) if i else r.choice(list(self.params))
            mark = r.choice(['', '', '', 'inout ', 'move '])
            self.locals.append((f'a{i}', ty, mark == 'inout '))
            args.append(f'{mark}a{i}: {ty}')
        result = self.ty(1)
        body = [self.stmt() for _ in range(r.randint(0, 3))]
        return f'fn f{number}[{", ".join(generics)}]({", ".join(args)}) -> {result} {{\n' + ''.join(f'    {line}\n' for line in [*body, self.value(result, 2)]) + '}'

    def ty(self, depth):
        r = self.r
        if depth == 0 or r.random() < 0.6:
            return r.choice(self.base)
        inner = self.ty(depth - 1)
        return r.choice([f'P[{inner}]', f'P[{inner}]', f'E[{inner}]', f'Option[{inner}]', f'List[{inner}]', f'({inner}, i64)', f'Slice[{inner}]', f'Q[{inner}]', f'Array[{inner}, 2]'])

    def value(self, ty, depth):
        r = self.r
        if r.random() < self.wrong:
            ty = self.ty(1)
        known = [n for n, t, _ in self.locals if t == ty]
        choices = [f'{n}' for n in known] * 2 + [f'{n}.clone()' for n in known] + [f'move {n}' for n in known[:1] if depth < 2]
        for n, t, _ in self.locals:
            if t in (f'P[{ty}]', f'Q[{ty}]'):
                choices += [f'{n}.v', f'{n}.val()']
            if t in (f'List[{ty}]', f'Slice[{ty}]', f'Array[{ty}, 2]'):
                choices += [f'{n}[0]']
            if t == f'({ty}, i64)':
                choices += [f'{n}.0']
            if t == f'Option[{ty}]':
                choices += [f'{n}.unwrap()', f'{n}.unwrap_or({self.simple(ty)})', f'match {n} {{ Some(x) => x, None => {self.simple(ty)} }}']
            if t == f'E[{ty}]':
                choices += [f'match {n} {{ E.One(x) => x, E.Two(x, _) => x, E.Non => {self.simple(ty)} }}']
            if ty == 'i64':
                choices += [f'{n}.area()', f'{n}.twice()', f'area_of({n})', f'{n}.with({self.simple("i64")})'] if self.has(t, 'Shape') or r.random() < 0.1 else []
                choices += [f'{n}.num()'] if t.startswith('P[') else []
                choices += [f'{n}.eat()'] if r.random() < 0.1 else []
                choices += [f'count({n})', f'count(move {n})'] if self.has(t, 'Iter') else []
            if ty == 'bool' and (self.has(t, 'Ord') or self.has(t, 'Eq') or r.random() < 0.1):
                other = r.choice([x for x, y, _ in self.locals if y == t])
                choices += [f'{n} < {other}', f'{n} == {other}', f'less({n}, {other})', f'!({n} != {other})']
            if ty == t + '.Item':
                choices += [f'{n}.first()']
        if depth > 0:
            v = lambda t: self.value(t, depth - 1)
            choices += [f'if {v("bool")} {{ {v(ty)} }} else {{ {v(ty)} }}', f'same({v(ty)})', f'first_of({v(ty)}, {v("i64")})', f'P(v: {v(ty)}, n: 1).v', f'P.new({v(ty)}).val()', f'same[{ty}]({v(ty)})']
            inner = ty[ty.index('[') + 1:-1] if '[' in ty else None
            if ty.startswith('P['):
                choices += [f'P(v: {v(inner)}, n: {v("i64")})', f'P.new({v(inner)})', f'P[{inner}].new({v(inner)})', f'P[{inner}](v: {v(inner)}, n: 2)'] * 2
            if ty.startswith('Q['):
                choices += [f'Q(v: {v(inner)})'] * 3
            if ty.startswith('E['):
                choices += [f'E.One({v(inner)})', f'E.Two({v(inner)}, 1)', 'E.Non', f'E[{inner}].Non'] * 2
            if ty.startswith('Option['):
                choices += [f'Some({v(inner)})', 'None'] * 2
            if ty.startswith('List['):
                choices += ['List.new()', f'List[{inner}].new()'] * 2
            if ty.startswith('('):
                choices += [f'({v(ty[1:-6])}, {v("i64")})'] * 3
            if ty.startswith('Array['):
                choices += [f'[{v(inner[:-3])}, {v(inner[:-3])}]'] * 3
            if ty in self.params:
                choices += [f'{ty}.make({v("i64")})'] if r.random() < 0.3 else []
                choices += [f'{v(ty)} + {v(ty)}'] if self.params[ty] == ': Add' else []
        return r.choice(choices) if choices and (depth > 0 or r.random() < 0.7) else self.simple(ty)

    def has(self, ty, bound):
        return bound in self.params.get(ty, '') or (ty == 'Small' and bound in ('Shape', 'Ord', 'Eq')) or (ty == 'i64' and bound in ('Ord', 'Eq'))

    def simple(self, ty):
        fixed = {'i64': '7', 'Str': '"s"', 'bool': 'true', 'Small': 'Small(a: 1)'}
        return fixed.get(ty) or next((n for n, t, _ in self.locals if t == ty), 'loop {}')

    def stmt(self):
        r = self.r
        kind, name = r.random(), f'l{len(self.locals)}'
        if kind < 0.4:
            ty, is_var = self.ty(1), r.random() < 0.4
            made = f'{"var" if is_var else "let"} {name}{f": {ty}" if r.random() < 0.5 else ""} = {self.value(ty, 2)}'
            self.locals.append((name, ty, is_var))
            return made
        n, ty, _ = r.choice(self.locals)
        if kind < 0.5:
            return f'{n} = {self.value(ty, 1)}'
        if kind < 0.6:
            return r.choice([f'{n}.grow({self.value("i64", 1)})', f'{n}.set(3)', f'{n}.push({self.value("T", 1)})', f'{n}.n = 4', f'let _ = {n}.pair({self.value("i64", 1)})', f'let _ = {n}.pair[bool](true)', f'let _ = {n}.foo()'])
        if kind < 0.7:
            return f'for x in {n}{r.choice(["", "", ".iter()", "[..]"])} {{ let _ = x{r.choice(["", ".area()", ".v", " + 1", ".clone()"])} }}'
        if kind < 0.8:
            return f'let _ = f{r.randint(0, 3)}({", ".join(self.value(self.ty(1), 1) for _ in range(r.randint(1, 3)))})'
        if kind < 0.9:
            io = 'io, ' if self.io or r.random() < 0.1 else ''
            return r.choice([f'say({io}{self.value("i64", 1)})', f'say_all({io}{n})', f'io.println(f"{{{n}}}")'])
        return f'if {self.value("bool", 1)} {{ return {self.value("i64", 1)} }}'


def generic_programs():
    """Functions with type parameters, and calls of them. In every third program there are few mistakes."""
    r = random.Random(12)
    texts = {}
    for i in range(1500):
        g = Generics(r, 0.01 if i % 3 == 0 else 0.08)
        parts = [g.function(n) for n in range(r.randint(1, 4))]
        calls = [f'    let _ = f{n}({", ".join(r.choice(["1", "Small(a: 2)", "true", chr(34) + "t" + chr(34), "P(v: 1, n: 2)", "Some(3)", "[1, 2][..]", "(1, 2)", "E.One(4)"]) for _ in range(r.randint(1, 3)))})'
                 for n in range(len(parts)) if r.random() < 0.6]
        texts[f'bench/sema/modules/generic{i:05}.ks'] = GENERIC_FIXTURE + '\n'.join(parts) + '\nfn main() {\n' + '\n'.join(calls) + '\n}\n'
    return texts


INSTANCE_FIXTURE = """type P[T] { a: T, n: i64 }
trait Area {
    fn area(self) -> i64
    fn twice(self) -> i64 { self.area() + self.area() }
}
@derive(Copy)
type Flat { x: i64 }
type Owner { x: String }
impl Area for Flat { fn area(self) -> i64 { self.x } }
impl Area for Owner { fn area(self) -> i64 { 3 } }
impl[T: Area] Area for P[T] { fn area(self) -> i64 { self.a.area() + self.n } }
impl[T] P[T] {
    fn get(move self) -> T { self.a }
    fn count(self) -> i64 { self.n }
    fn with[U](self, move u: U) -> P[U] { P(a: move u, n: self.n) }
}
fn id[T](move x: T) -> T { x }
fn one[T](move x: T) -> List[T] {
    var xs = List[T].new()
    xs.push(move x)
    xs
}
fn pair[T, U](move x: T, move y: U) -> (T, U) { (id(move x), id(move y)) }
fn sum[T: Area](x: T) -> i64 { x.area() + x.twice() }
fn sum_all[T: Area](xs: List[T]) -> i64 {
    var n = 0
    for x in xs { n += sum(x) }
    n
}
fn copies[T: Clone](xs: List[T]) -> List[T] {
    var ys = List[T].new()
    for x in xs { ys.push(x.clone()) }
    ys
}
fn or_else[T](move x: Option[T], move d: T) -> T {
    match x {
        Some(v) => v,
        None => d,
    }
}
fn is_less[T: Ord](a: T, b: T) -> bool { a < b }
fn wrap[T](move x: T, some: bool) -> Option[P[T]] { if some { Some(P(a: move x, n: 1)) } else { None } }
"""


def instance_programs():
    """Correct programs whose generic functions and methods are used with many types."""
    r = random.Random(13)

    def value(depth=0):
        """A value, and what can be done with its type."""
        kind = r.randint(0, 9 if depth < 2 else 5)
        if kind < 6:
            return [('1', 'ord copy'), ('2.5', 'copy'), ('true', 'ord copy'), ('"t".to_string()', 'ord copy'),
                    ('Flat(x: 1)', 'area'), ('Owner(x: "o".to_string())', 'area')][kind]
        inner, can = value(depth + 1)
        if kind == 6:
            return f'P(a: {inner}, n: 2)', 'area p' if 'area' in can else 'p'
        if kind == 7:
            return f'({inner}, 1)', ''
        return (f'Some({inner})', '') if kind == 8 else (f'one({inner})', '')

    texts = {}
    for i in range(500):
        lines = []
        for n in range(r.randint(3, 8)):
            v, can = value()
            uses = [f'id({v})', f'pair({v}, {value()[0]})', f'or_else(Some({v}), {v})', f'wrap({v}, true)']
            if 'area' in can:
                uses += [f'sum({v})', f'sum_all(one({v}))'] * 2
            if 'ord' in can:
                uses += [f'is_less({v}, {v})', f'copies(one({v}))'] * 2
            if can.endswith('p'):
                lines.append(f'let p{n} = {v}')
                uses = [f'p{n}.count()', f'p{n}.with({value()[0]})', f'p{n}.with({value()[0]}).get()']
            lines.append(f'let _ = {r.choice(uses)}')
        texts[f'bench/sema/modules/instance{i:05}.ks'] = INSTANCE_FIXTURE + 'fn main() {\n' + ''.join(f'    {line}\n' for line in lines) + '}\n'
    return texts


CLOSURE_FIXTURE = """type P { s: String, n: i64 }
type Holds { f: Box[fn(i64) -> i64], all: List[Box[fn(i64) -> i64]], n: i64 }
type With[F] { f: F, n: i64 }
extern "C" fn sort(n: i32, f: extern "C" fn(i32) -> i32)
fn dbl(x: i64) -> i64 { x * 2 }
fn is_big(x: i64) -> bool { x > 2 }
fn bump(inout x: i64) { x += 1 }
fn len_of(s: String) -> i64 { s.byte_len().wrapping_to_i64() }
fn small(x: i32) -> i32 { x }
fn above(x: usize) -> usize requires x > 0 { x }
unsafe fn raw(x: i64) -> i64 { x }
fn same[T](move x: T) -> T { x }
fn apply(f: fn(i64) -> i64, x: i64) -> i64 { f(x) }
fn twice(f: fn(i64) -> i64, g: fn(i64) -> i64) -> i64 { f(g(1)) }
fn turn[T, U](f: fn(T) -> U, x: T) -> U { f(x) }
fn each[T](xs: Slice[T], f: fn(T)) { for x in xs { f(x) } }
fn fold[T, U](xs: Slice[T], move first: U, f: fn(U, T) -> U) -> U { var a = first
    for x in xs { a = f(a, x) }
    a }
fn run(f: fn()) { f() }
fn later(n: i64) -> Box[fn(i64) -> i64] { Box.new(fn[move n](x) => x + n) }
impl P {
    fn on(self, f: fn(i64) -> i64) -> i64 { f(self.n) }
    fn map_n[U](self, f: fn(i64) -> U) -> U { f(self.n) }
    fn change(inout self, f: fn(i64) -> i64) { self.n = f(self.n) }
}
"""
# What a closure can use, by its type.
OUTSIDE = {'i64': ['n', 'k', 'p.n', 'h.n', 'xs[0]', '1', '20'], 'String': ['s', 'p.s', 'names[0]'], 'bool': ['b', 'true'], 'Str': ['t', '"a"'], 'usize': ['xs.len()', 's.byte_len()', '3usize']}


def closure_programs():
    """Closures, functions as values and what takes them, right and wrong ones."""
    r = random.Random(14)

    def value(ty, scope, depth=0):
        """An expression; `scope` has the names of the closures around it with their types."""
        if r.random() < 0.02:
            ty = r.choice(list(OUTSIDE))
        inner = [n for n, t in scope if t == ty]
        if inner and r.random() < 0.6:
            return r.choice(inner)
        if depth > 2 or r.random() < 0.3 or ty not in ('i64', 'bool', 'usize', 'String'):
            return r.choice(OUTSIDE.get(ty, ['1']))
        v = lambda t: value(t, scope, depth + 1)
        return r.choice({
            'i64': [lambda: f'{v("i64")} + {v("i64")}', lambda: f'{v("i64")} * 2', lambda: f'{r.choice(CALLS)}({v("i64")})', lambda: f'apply({closure(["i64"], "i64", scope, depth + 1)}, {v("i64")})',
                    lambda: f'(if {v("bool")} {{ {v("i64")} }} else {{ {v("i64")} }})', lambda: f'len_of({v("String")})', lambda: f'h.all[{r.choice(["0", "k", "n0", "1usize"])}]({v("i64")})', lambda: f'later({v("i64")})({v("i64")})'],
            'bool': [lambda: f'{v("i64")} > {v("i64")}', lambda: f'is_big({v("i64")})', lambda: f'!{v("bool")}'],
            'usize': [lambda: f'{v("String")}.byte_len()', lambda: f'{v("usize")} + 1'],
            'String': [lambda: f'{v("String")}.clone()', lambda: f'{v("Str")}.to_string()'],
        }[ty])()

    CALLS = ['f', 'g', 'h.f', 'dbl', 'w.f', 'f', 'dbl', 'b']

    def closure(params, ret, scope, depth=0, typed=0.4):
        names = r.sample(['x', 'y', 'z', 'x1', 'y1', 'k', 's'] if r.random() < 0.1 else ['x', 'y', 'z', 'x1', 'y1'], k=len(params))
        if r.random() < 0.02:
            names = names[1:] or ['x', 'y']
        takes = ''
        if r.random() < 0.25:
            takes = '[' + ', '.join(f'{r.choice(["&", "move ", "move ", "&"])}{c}' for c in r.sample(['n', 'k', 's', 'p', 'xs', 't', 'f', 'h', 'nope', 'v', 'names'], k=r.randint(1, 2))) + ']'
        shown = [f'{"inout " if r.random() < 0.02 else ""}{c}' + (f': {t if r.random() < 0.97 else "Str"}' if r.random() < typed else '') for c, t in zip(names, params + ['i64'])]
        of = f' -> {ret if r.random() < 0.95 else "bool"}' if ret and ret != '()' and r.random() < 0.2 else ''
        inside = scope + list(zip(names, params))
        if ret is None:
            ret = r.choice(['i64', 'i64', 'bool', 'usize', 'String'])
        if ret == '()':
            return f'fn{takes}({", ".join(shown)}) {{ {r.choice(["n += " + value("i64", inside, depth + 1), "let y = " + value("i64", inside, depth + 1), "k += 1", "bump(&n)", "names.push(" + value("String", inside, depth + 1) + ")", ""])} }}'
        body = value(ret, inside, depth + 1)
        if r.random() < 0.7:
            return f'fn{takes}({", ".join(shown)}){of} => {body}'
        first = r.choice([f'let q = {value("i64", inside, depth + 1)}', f'if {value("bool", inside, depth + 1)} {{ return {value(ret, inside, depth + 1)} }}', 'n += 1', f'let c = {closure(["i64"], "i64", inside, depth + 1, 1)}'])
        return f'fn{takes}({", ".join(shown)}){of} {{ {first}\n        {body} }}'

    def statement(i):
        c = lambda params, ret, typed=0.3: closure(params, ret, [], 0, typed)
        ns = lambda: r.choice(['xs.iter()', 'xs[..].iter()', 'xs.iter()'])
        chain = lambda: ''.join(r.choice([lambda: f'.map({c(["i64"], "i64")})', lambda: f'.filter({r.choice([c(["i64"], "bool"), "is_big"])})', lambda: '.map(dbl)', lambda: f'.take({r.choice(["2", "k", "1usize"])})', lambda: '.skip(1)',
                                          lambda: '.chain(xs.iter())', lambda: f'.chain({r.choice(["ps", "xs"])}.iter())'])() for _ in range(r.randint(0, 2)))
        end = lambda: r.choice([lambda: '.count()', lambda: '.sum()', lambda: f'.fold({r.choice(["0", "0", "t"])}, {c(["i64", "i64"], "i64")})', lambda: f'.any({r.choice([c(["i64"], "bool"), "is_big"])})', lambda: f'.all({c(["i64"], "bool")})',
                                lambda: f'.find({c(["i64"], "bool")})', lambda: f'.map({c(["i64"], None)}).count()', lambda: '.enumerate().map(fn(e) => e.1).sum()', lambda: '.zip(xs.iter()).map(fn(e) => e.0 + e.1).sum()', lambda: '.collect()'])()
        return r.choice([
            lambda: f'let c{i} = {c(["i64"], "i64", 0.95)}\n    let d{i} = c{i}({value("i64", [])})',
            lambda: f'let c{i} = {c([], None)}\n    let d{i} = c{i}()',
            lambda: f'let c{i} = {c(["i64", "String"], None, 0.95)}\n    let d{i} = c{i}({value("i64", [])}, {value("String", [])})',
            lambda: f'let c{i} = apply({r.choice([c(["i64"], "i64"), "dbl", "f", "g", "is_big", "above", "raw", "bump", "h.f", "w.f", "same", "len_of", "3"])}, {value("i64", [])})',
            lambda: f'let c{i} = turn({r.choice([c(["i64"], None), "dbl", "is_big", "f"])}, {value("i64", [])})',
            lambda: f'let c{i} = turn({c(["String"], None)}, {value("String", [])})',
            lambda: f'let c{i} = turn[i64, {r.choice(["i64", "bool", "Str"])}]({c(["i64"], "i64")}, 2)',
            lambda: f'let c{i} = twice({c(["i64"], "i64")}, {r.choice(["dbl", c(["i64"], "i64")])})',
            lambda: f'each(xs[..], {r.choice([c(["i64"], "()"), c(["i64"], "()"), "dbl"])})',
            lambda: f'each(names[..], {c(["String"], "()")})',
            lambda: f'let c{i} = fold(xs[..], {r.choice(["0", "0", "String.new()", "true"])}, {c(["i64", "i64"], "i64")})',
            lambda: f'run({c([], "()")})',
            lambda: f'let c{i} = p.on({r.choice([c(["i64"], "i64"), "dbl", "f"])})',
            lambda: f'let c{i} = p.map_n({c(["i64"], None)})',
            lambda: f'{r.choice(["v", "p"])}.change({c(["i64"], "i64")})',
            lambda: f'let c{i} = {ns()}{chain()}{end()}', lambda: f'let c{i} = {ns()}{chain()}{end()}', lambda: f'let c{i} = {ns()}{chain()}{end()}',
            lambda: f'let c{i}: {r.choice(["List[i64]", "List[i64]", "Set[i64]", "Array[i64, 2]", "String", "Map[i64, bool]"])} = {ns()}{chain()}.collect()',
            lambda: f'let c{i}: List[String] = ps.iter().map(fn(p) => {r.choice(["p.s.clone()", "p.s", "p.n", "s.clone()"])}).collect()',
            lambda: f'let c{i} = ps.iter().filter({c(["P"], "bool")}).map(fn(q) => q.n).sum()',
            lambda: f'for e in {ns()}{chain()} {{ n += e }}',
            lambda: f'let c{i}: Box[fn(i64) -> i64{r.choice(["", "", " + Sendable", " + Sync", " + Sendable + Sync"])}] = Box.new({c(["i64"], "i64")})\n    let d{i} = c{i}(1)',
            lambda: f'let c{i} = Box.new({r.choice([c(["i64"], "i64", 0.95), "dbl", "f", "3"])})',
            lambda: f'let c{i} = {r.choice(["dbl", "same", "above", "raw", "main", "is_big", "sort"])}',
            lambda: f'let c{i} = [{r.choice(["dbl", "f", "later(1)"])}, {r.choice(["dbl", "f", "later(2)"])}]\n    let d{i} = c{i}[0](1)',
            lambda: f'unsafe {{ sort(1i32, {r.choice(["small", "small", "dbl", "fn(x: i32) => x", "bump"])}) }}',
            lambda: f'let c{i} = With(f: {r.choice(["dbl", c(["i64"], "i64", 0.95), "later(1)"])}, n: 1).f(2)',
            lambda: f'let c{i} = {r.choice(["h.f(1)", "(h.f)(1)", "h.all[0](2)", "h.n(1)", "h.f(t)", "w.f(3)", "h.f()", "w.f(1, 2)"])}',
            lambda: f'let c{i} = same({c(["i64"], "i64", 0.95)})',
            lambda: f'let c{i} = {r.choice(["Some(n)", "Some(s.clone())"])}.map({c(["i64"], None)})',
        ])()

    texts = {}
    for i in range(1800):
        lines = ['let k = 3', 'var n = 1', 'let n0 = 0usize', 'let b = true', 'let t = "t"', 'let s = "s".to_string()', 'var xs = List[i64].new()', 'xs.push(4)', 'var names = List[String].new()', 'var ps = List[P].new()',
                 'let p = P(s: "p".to_string(), n: 1)', 'var v = P(s: "v".to_string(), n: 1)', 'let h = Holds(f: later(1), all: List.new(), n: 2)', 'let w = With(f: dbl, n: 1)', 'let g = later(3)',
                 'let f = fn(x: i64) => x + 1']

        lines += [statement(n) for n in range(r.randint(1, 4))]
        texts[f'bench/sema/modules/closure{i:05}.ks'] = CLOSURE_FIXTURE + 'fn main() {\n' + ''.join(f'    {line}\n' for line in lines) + '}\n'
    return texts


EARLY_FIXTURE = """@derive(Copy)
type P { a: i64, b: (bool, char) }
@derive(Copy)
enum E { A, B(i64), C(i64, bool) }
type Buf[T, comptime N: usize] { a: Array[T, N], n: i64 }
type Flag[comptime ON: bool] { n: i64 }
comptime let ONE = 1
comptime let SIZE: usize = 4
comptime let NAME = "abc"
comptime let ON = true
comptime let PRIMES: Array[i64, 5] = [2, 3, 5, 7, 11]
comptime let PAIRS: Array[(i64, Str), 2] = [(1, "one"), (2, "two")]
comptime let POINTS = [P(a: 1, b: (true, 'x')), P(a: 2, b: (false, 'y'))]
comptime let KINDS: Array[E, 3] = [E.A, E.B(4), E.C(5, true)]
fn fact(n: i64) -> i64 { if n < 2 { 1 } else { n * fact(n - 1) } }
fn sum_to(n: i64) -> i64 {
    var s = 0
    for i in 0..n { s += i }
    s
}
fn at(i: usize) -> i64 { PRIMES[i] }
fn kind(e: E) -> i64 {
    match e {
        E.A => 0,
        E.B(n) => n,
        E.C(n, _) => n + 1,
    }
}
fn squares() -> Array[i64, 4] {
    var a = [0, 0, 0, 0]
    for i in 0..4usize { a[i] = (i * i).wrapping_to_i64() }
    a
}
fn big(n: usize) -> usize requires n > 2 { n }
fn fill[comptime N: usize](x: i64) -> Array[i64, N] { Array.filled(x) }
fn len_of[T, comptime N: usize](a: Array[T, N]) -> usize { N }
fn pick[comptime B: bool](x: i64, y: i64) -> i64 { if B { x } else { y } }
fn scale(comptime k: i64, x: i64) -> i64 { x * k }
fn named(comptime s: Str, comptime n: usize) -> usize { s.byte_len() + n }
fn down[comptime N: usize]() -> usize { if N == 0 { 0 } else { N + down[N - 1]() } }
impl[T, comptime N: usize] Buf[T, N] {
    fn len(self) -> usize { N }
    fn more(self, comptime by: i64) -> i64 { self.n + by }
}
"""


def early_programs():
    """Constants, `comptime { }`, tables, lengths and `comptime` parameters, right and wrong ones."""
    r = random.Random(15)

    def value(ty, early, depth=0):
        """An expression; `early` is whether it runs at compile time."""
        if r.random() < 0.015:
            ty = r.choice(['i64', 'usize', 'bool', 'Str'])
        v = lambda t: value(t, early, depth + 1)
        leaves = {'i64': ['ONE', '3', '7', '0', '-2'] + ([] if early else ['n', 'k']), 'usize': ['SIZE', '2usize', '1usize', 'SIZE'] + ([] if early else ['i']),
                  'bool': ['ON', 'true', 'false'] + ([] if early else ['b']), 'Str': ['NAME', '"t"'] + ([] if early else ['s'])}
        if early and r.random() < 0.02:
            return r.choice(['n', 'i', 's', 'nope'])
        if depth > 2 or r.random() < 0.3:
            return r.choice(leaves[ty])
        return r.choice({
            'i64': [lambda: f'{v("i64")} + {v("i64")}', lambda: f'({v("i64")} - {v("i64")}) * 2', lambda: f'{v("i64")} / {r.choice(["2", "3", "checked " + v("i64")])}', lambda: f'fact({r.choice(["5", "3", v("i64")])})', lambda: f'sum_to({v("i64")})',
                    lambda: f'PRIMES[{r.choice(["0", "2", "4", "1 + 1", "7", "checked " + v("usize")])}]', lambda: f'PAIRS[{r.choice(["0", "1", "2"])}].0', lambda: f'POINTS[{r.choice(["0", "1", "checked " + v("usize")])}].a', lambda: f'kind(KINDS[{r.choice(["0", "1", "2", "3"])}])',
                    lambda: f'(if {v("bool")} {{ {v("i64")} }} else {{ {v("i64")} }})', lambda: f'scale({value("i64", True, depth + 1)}, {v("i64")})', lambda: f'pick[{r.choice(["true", "false", "ON"])}]({v("i64")}, {v("i64")})', lambda: f'comptime {{ {value("i64", True, depth + 1)} }}', lambda: f'fill[{r.choice(["3", "SIZE", "2 + 1"])}]({v("i64")})[{r.choice(["0", "2", "9"])}]',
                    lambda: f'at({r.choice(["1", "3", "9"])})', lambda: 'squares()[3]'],
            'usize': [lambda: f'{v("usize")} + {v("usize")}', lambda: f'{v("usize")} * 2', lambda: f'{v("Str")}.byte_len()', lambda: f'len_of([{v("i64")}, 2, 3])', lambda: f'named({r.choice(["NAME", chr(34) + "xy" + chr(34), value("Str", True, depth + 1)])}, {value("usize", True, depth + 1)})',
                      lambda: f'down[{r.choice(["3", "SIZE", "0"])}]()', lambda: 'PRIMES.len()', lambda: f'big({r.choice(["3", "SIZE", "checked " + v("usize")])})'],
            'bool': [lambda: f'{v("i64")} < {v("i64")}', lambda: f'{v("usize")} == {v("usize")}', lambda: f'!{v("bool")}', lambda: f'{v("bool")} && {v("bool")}', lambda: f'POINTS[{r.choice(["0", "1", "5"])}].b.0', lambda: f'{v("Str")} == {v("Str")}'],
            'Str': [lambda: f'PAIRS[{r.choice(["0", "1", "checked " + v("usize")])}].1', lambda: f'(if {v("bool")} {{ {v("Str")} }} else {{ {v("Str")} }})'],
        }[ty])()

    KINDS = ['i64', 'i64', 'i64', 'usize', 'usize', 'bool', 'Str']

    def constant(i):
        ty = r.choice(KINDS)
        early = lambda t: value(t, True)
        return r.choice([
            lambda: f'comptime let C{i} = {early(ty)}', lambda: f'comptime let C{i}: {ty if r.random() < 0.95 else r.choice(KINDS)} = {early(ty)}',
            lambda: f'comptime let C{i}: Array[{ty}, {r.choice(["2", "2", "3", "ONE + 1", "SIZE - 2"])}] = [{early(ty)}, {early(ty)}]', lambda: f'comptime let C{i} = P(a: {early("i64")}, b: ({early("bool")}, \'z\'))',
            lambda: f'comptime let C{i} = E.B({early("i64")})', lambda: f'comptime let C{i} = ({early(ty)}, {early("i64")})', lambda: f'comptime {{ assert({early("bool")} || ON) }}',
            lambda: f'comptime {{\n    let q = {early("i64")}\n    assert(q {r.choice(["<", ">", "!="])} {early("i64")})\n}}', lambda: f'comptime {{ if {early("bool")} && !ON {{ compile_error("stop {i}") }} }}',
        ])()

    def function(i):
        ty = r.choice(KINDS)
        now, early = (lambda t: value(t, False)), (lambda t: value(t, True))
        head = 'n: i64, k: i64, i: usize, b: bool, s: Str'
        n_or = lambda t: 'N' if t == 'usize' and r.random() < 0.5 else now(t)
        return r.choice([
            lambda: f'fn f{i}({head}) -> {ty} {{ {now(ty)} }}', lambda: f'fn f{i}({head}) -> {ty} {{\n    let x = {now("i64")}\n    let y = comptime {{ {early("usize")} }}\n    {now(ty)}\n}}',
            lambda: f'fn f{i}(a: Array[i64, {r.choice(["SIZE", "2 + 1", "SIZE * 2", "ONE", "ONE - 3", "ON", "NAME", "NOPE", "3"])}]) -> i64 {{ a[0] }}',
            lambda: f'fn f{i}(a: Buf[i64, {r.choice(["3", "SIZE", "2 + 1", "true", "i64", "ONE"])}]) -> {r.choice(["i64", "i64", "bool"])} {{ a.n + a.more({early("i64")}) }}',
            lambda: f'fn f{i}(a: Flag[{r.choice(["true", "ON", "false", "3", "Str"])}]) -> i64 {{ a.n }}',
            lambda: f'fn f{i}[comptime N: usize]({head}) -> {ty} {{ {n_or(ty)} }}', lambda: f'fn f{i}[comptime N: usize](a: Array[i64, N], n: i64) -> i64 {{\n    var s = n\n    for i in 0..N {{ s += a[i] }}\n    {r.choice(["s", "s", "N", "a"])}\n}}',
            lambda: f'fn f{i}[T, comptime N: usize](a: Array[T, N], n: i64) -> {r.choice(["usize", "usize", "i64"])} {{ if N > {r.choice(["2", "8", "ONE"])} {{ N }} else {{ {r.choice(["a.len()", "n", "0usize"])} }} }}',
            lambda: f'fn f{i}(comptime c: {ty}, {head}) -> {r.choice([ty, ty, "i64"])} {{ {r.choice(["c", "c", now(ty)])} }}', lambda: f'fn f{i}[T](comptime c: i64, x: T) -> i64 {{ c {r.choice(["+", "*"])} {r.choice(["2", "ONE", "x"])} }}',
        ])()

    def use(i):
        now, early = (lambda t: value(t, False)), (lambda t: value(t, True))
        return r.choice([
            lambda: f'let u{i} = {now(r.choice(KINDS))}', lambda: f'let u{i} = f{r.randint(0, 3)}[{r.choice(["2", "SIZE", "ONE", "true"])}]({now("i64")}, 2, 1, true, "a")', lambda: f'let u{i} = f{r.randint(0, 3)}([1, 2, 3], {now("i64")})',
            lambda: f'let u{i} = f{r.randint(0, 3)}({early(r.choice(KINDS))}, 1, 2, 1, true, "a")', lambda: f'let u{i} = C{r.randint(0, 3)}', lambda: f'let u{i} = C{r.randint(0, 3)}[{r.choice(["0", "1", "2", "checked i"])}]', lambda: f'let u{i} = f{r.randint(0, 3)}({early("i64")}, {now("i64")})',
            lambda: f'let u{i}: Array[i64, {r.choice(["SIZE", "2", "1 + 1"])}] = fill({now("i64")})', lambda: f'if {now("bool")} {{ {r.choice(["compile_error(" + chr(34) + "no" + chr(34) + ")", "n += 1", "return"])} }}',
        ])()

    texts = {}
    for i in range(1800):
        parts = [constant(n) for n in range(r.randint(1, 4))] + [function(n) for n in range(r.randint(1, 4))]
        r.shuffle(parts)
        body = ''.join(f'    {use(n)}\n' for n in range(r.randint(0, 4)))
        parts.append(f'fn last(k: i64, i: usize, b: bool, s: Str) {{\n    var n = 1\n{body}}}')
        texts[f'bench/sema/modules/early{i:05}.ks'] = EARLY_FIXTURE + '\n'.join(parts) + '\n'
    return texts


def derive_programs():
    """Types with `@derive`, right and wrong ones, and what the methods of these and of tuples are used for."""
    r = random.Random(16)
    TRAITS = ['Eq', 'Ord', 'Hash', 'Show', 'Debug', 'Clone', 'Copy']

    def attribute(is_fit):
        if r.random() < 0.02:
            return r.choice(['@derive()\n', '@derive(Eq, Iter)\n', '@derive(Clone)\n', '@derive(Show, Show)\n'])
        traits = r.sample(TRAITS, r.randint(1, 6))
        if is_fit:
            traits = [t for t in traits if t != 'Copy' or r.random() < 0.3]
            traits += ['Eq'] if 'Ord' in traits and 'Eq' not in traits else []
        if not traits:
            return ''
        at = r.randint(1, len(traits))
        return f'@derive({", ".join(traits)})\n' if at == len(traits) or r.random() < 0.8 else f'@derive({", ".join(traits[:at])})\n@derive({", ".join(traits[at:])})\n'

    def field(known, params, is_fit, depth=0):
        """The type of a part; `known` are the types declared before it, each with the number of its parameters."""
        part = lambda: field(known, params, is_fit, depth + 1)
        plain = ['i64', 'i64', 'bool', 'char', 'u8', 'String', 'usize', 'u128'] + ([] if is_fit else ['f64', 'Str', 'f32', '()']) + params * 4
        x = r.random()
        if depth > 1 or x < 0.45:
            return r.choice(plain)
        if x < 0.7 and known:
            name, count = r.choice(known)
            return name + (f'[{", ".join(part() for _ in range(count))}]' if count else '')
        made = [lambda: f'({part()}, {part()})', lambda: f'({part()}, {part()}, {part()})', lambda: f'Option[{part()}]', lambda: f'List[{part()}]']
        wrong = [lambda: f'Array[{part()}, 3]', lambda: f'Box[{part()}]', lambda: f'Map[i64, {part()}]', lambda: f'Slice[{part()}]', lambda: '*i64', lambda: 'fn(i64) -> i64', lambda: 'Nope', lambda: 'Simd[f32, 4]', lambda: f'Result[{part()}, {part()}]']
        return r.choice(made if is_fit or r.random() < 0.7 else wrong)()

    def declared(i, known, is_fit):
        params = r.choice([[], [], [], ['T'], ['T', 'U']])
        head = f'[{", ".join(p + r.choice(["", "", ": Eq", ": Hash", ": Clone + Show", ": Ord"]) for p in params)}]' if params else ''
        part = lambda: field(known, params, is_fit)
        if r.random() < 0.5:
            fields = [part() for _ in range(r.randint(0 if r.random() < 0.1 else 1, 4))]
            text = f'type D{i}{head} {{ {", ".join(f"f{k}: {t}" for k, t in enumerate(fields))} }}'
        else:
            count = r.randint(1, 5)
            text = f'enum D{i}{head} {{ {", ".join(f"V{k}" + (f"({chr(44).join(part() for _ in range(r.randint(1, 3)))})" if r.random() < 0.5 else "") for k in range(count))} }}'
        known.append((f'D{i}', len(params)))
        return attribute(is_fit or r.random() < 0.7) + text

    def use(i, known, is_fit):
        plain = ['i64', 'String', 'bool'] if is_fit else ['i64', 'String', 'Str', 'f64']
        name, count = r.choice(known)
        ty = name + (f'[{", ".join(r.choice(plain) for _ in range(count))}]' if count else '')
        if r.random() < 0.3:
            ty = r.choice([f'({ty}, i64)', f'(bool, {ty}, char)', f'Option[{ty}]', f'({ty}, ({ty}, u8))', f'List[{ty}]'])
        return r.choice([
            lambda: f'fn u{i}(a: {ty}, b: {ty}) -> bool {{ a {r.choice(["==", "!=", "<", ">=", "=="])} b }}', lambda: f'fn u{i}(a: {ty}) -> u64 {{ a.hash() }}', lambda: f'fn u{i}(a: {ty}) -> {ty} {{ a.clone() }}',
            lambda: f'fn u{i}(a: {ty}, inout to: String) {{ a.{r.choice(["show", "debug"])}(&to) }}', lambda: f'fn u{i}(move a: {ty}) {{\n    var m = Map[{ty}, i64].new()\n    let _ = m.insert(move a, 1)\n}}',
            lambda: f'fn u{i}(a: {ty}) -> bool {{ same(a, a) }}', lambda: f'fn u{i}(a: {ty}) -> {r.choice([ty, ty, "bool"])} {{ a.{r.choice(["eq", "lt", "clone", "show"])}({r.choice(["", "a"])}) }}',
        ])()

    texts = {}
    for i in range(1800):
        is_fit = r.random() < 0.6
        known, parts = [], []
        for n in range(r.randint(1, 4)):
            parts.append(declared(n, known, is_fit))
        parts += [use(n, known, is_fit) for n in range(r.randint(0, 3))]
        if r.random() < 0.05:
            parts.append(r.choice(['@derive(Eq)\nfn g() { }', 'impl Eq for D0 { fn eq(self, rhs: D0) -> bool { true } }', '@derive(Eq)\ntype D0 { a: i64 }', '@derive(Copy)\ntrait Q { fn q(self) }']))
        parts.append('fn same[T: Eq](a: T, b: T) -> bool { a == b }')
        texts[f'bench/sema/modules/derive{i:05}.ks'] = '\n'.join(parts) + '\nfn main() { }\n'
    return texts


def format_programs():
    """F-strings with each kind of value and format, right and wrong ones, and what they are written to."""
    r = random.Random(17)

    # By what can be done with them: any format but a precision, a precision, and only `Show` and `Debug` where nothing is printed.
    INTS = ['n', 'm', 'u', 'w', 'big', '1', '-7', 'SIZE', 'n + 1', 'twice(n)', 'q.a', 'k', 'q.sum()', 'ts[checked next(&k)].0', 'pairs[checked k].0', 'xs[checked i]', 'f(n)', 's.byte_len()', 'long.3', 'lent.0', 'made().a']
    FLOATS = ['x', 'y', '1.5', 'x * 2.0', '-x']
    TEXTS = ['s', 't', 'b', 'c', 'l[checked i]', "'z'", 'true', 'p.s', 'p.t.1', 'own', 'n > 2', 'ts[checked next(&k)].1', 'f\\"{n}{c}\\".to_string()']
    TUPLES = ['ts[checked i]', 'ts[checked next(&k)]', 'p.t', 'pair', 'long', 'longs[checked next(&k)]', '(n, x)', '(s,)', '(1, (b, 2.5))', 'q.b', 'made().b', 'l2[checked next(&k)]']

    def right_piece(prints):
        x = r.random()
        fill = r.choice(['', '', '5', '08', '<4', '>6', '^12', '*^12', '->3'])
        if x < 0.3:
            return f'{{{r.choice(INTS)}{r.choice(["", ":" + fill + r.choice(["x", "X", "b", "?"])])}}}'
        if x < 0.45:
            return f'{{{r.choice(FLOATS)}{r.choice(["", ":" + fill + r.choice([".2", ".0", "?"])])}}}'
        if x < 0.65:
            return f'{{{r.choice(TEXTS)}{r.choice(["", ":" + (fill or "?")])}}}'
        if x < 0.8:
            return f'{{{r.choice(TUPLES)}{r.choice(["", ":?"] + ([] if prints else [":" + (fill or "9")]))}}}'
        return r.choice(['a', ' b ', 'ä€', '\\n', '\\t\\\\', '{{', '}}', ': ', '\\"'] + ([] if prints else ['{q}', '{q:?}', '{q:>9}', '{(q, 1)}', '{made()}']))

    def right_line(i):
        text = lambda prints: f'f"{"".join(right_piece(prints) for _ in range(r.randint(0, 5)))}"'
        return r.choice([
            lambda: f'{r.choice(["to", "own", "p2.s", "p2.at(k)", "l2[checked i]", "l2[checked k]", "l2[checked next(&k)]", "l2[1]", "pairs[checked next(&k)].1"])}.write_format({text(False)})',
            lambda: f'{r.choice(["io", "io", "real", "ios[checked next(&k)].io"])}.{r.choice(["println", "print", "eprint", "eprintln"])}({text(True)})', lambda: f'let u{i} = {text(False)}.to_string()',
            lambda: r.choice([f'{r.choice(["long", "longs[checked next(&k)]", "lent.0", "pair"])}.{r.choice(["show", "debug"])}({r.choice(["&to", "&own", "&l2[checked next(&k)]"])})', 'for (j, a) in l.iter().enumerate() { io.println(f"{j}{a}{(j, a)}") }',
                              'for a in ts { to.write_format(f"{a}{a.1:>4}") }', f'let c{i} = fn(z: i64) => f"{{z}}{{n}}".to_string()', 'io.println("{ n} {} {nope}")']),
        ])()

    def value(depth=0):
        part = lambda: value(depth + 1)
        plain = ['n', 'n', 'm', 'b', 'c', 's', 't', 'x', 'y', 'u', 'w', 'big', 'f', '1', '-7', '1.5', 'true', "'z'", 'SIZE']
        others = [
            'p', 'q', 'q.a', 'p.s', 'p.t', 'p.t.0', 'l', 'l[checked i]', 'ts[checked i]', 'ts[checked next(&k)]', 'ts[checked k]', 'ts[checked next(&k)].1', 'o', 'e', 'v', 'pair', 'lent.0', 'lent',
            'long', 'long.3', '()', 'n + 1', 'n > 2', 'n.wrapping_to_u8()', 'twice(n)', 'q.sum()', 's.len()', 's.byte_len()', 'q.at(1)', 'f(n)', 'nope', 'q.nope', 'if b { n } else { m }',
            'g', 'xs.iter().sum()', 'f\\"{n}\\".to_string()', 'f\\"{n}\\"', '[1, 2]', 'made()', 'made().t', 'move t', 't.clone()',
        ]
        if depth < 2 and r.random() < 0.12:
            return r.choice([lambda: f'({part()}, {part()})', lambda: f'({part()},)', lambda: f'({part()}, {part()}, {part()})'])()
        return r.choice(plain if r.random() < 0.6 else others)

    def form():
        if r.random() < 0.55:
            return ''
        fill = r.choice(['', '', '<', '>', '^', '*^', '->', '0<', "'>"])
        width = r.choice(['', '', '5', '08', '12', '1'])
        kind = r.choice(['', '', '?', '?', 'x', 'X', 'b', '.2', '.0', '.3'])
        return f':{fill if width else ""}{width}{kind}' if width or kind else ''

    def text(is_fstr):
        pieces = []
        for _ in range(r.randint(0, 5)):
            x = r.random()
            if x < 0.65:
                pieces.append(f'{{{value() if is_fstr else value().replace(chr(92) + chr(34), "")}{form()}}}')
            elif x < 0.72:
                pieces.append(r.choice(['{{', '}}', '{{n}}'] if is_fstr else ['{', '}', '{{', '{{n}}', '{ n}', '{}', '{n', '{n} {m}']))
            else:
                pieces.append(r.choice(['a', ' b ', 'ä€', '\\n', '\\t\\\\', ' ', "'", ': ', '\\"']))
        return ('f' if is_fstr else '') + f'"{"".join(pieces)}"'

    def line(i):
        fstr = lambda: text(r.random() < 0.93)
        to = r.choice(['to', 'to', 'to', 'own', 'p2.s', 'p2.at(k)', 'l2[checked i]', 'l2[checked k]', 'l2[checked next(&k)]', 'l2[1]', 'l[checked i]', 't', 'pairs[checked next(&k)].1', 'view[checked i]', 'made2()'])
        io = r.choice(['io'] * 9 + ['one', 'real', 'real', 'real', 'ios[checked next(&k)].io', 'ios[checked i].io'])
        return r.choice([
            lambda: f'{to}.write_format({fstr()})', lambda: f'{to}.write_format({fstr()})', lambda: f'{io}.{r.choice(["println", "println", "print", "eprint", "eprintln"])}({fstr()})',
            lambda: f'{io}.{r.choice(["println", "println", "print", "eprint", "eprintln"])}({fstr()})', lambda: f'let u{i} = f{text(True)[1:]}.to_string()', lambda: f'use_it({text(True)}.to_string().as_str())',
            lambda: r.choice([
                f'long.{r.choice(["show", "debug"])}({r.choice(["&to", "&own", "&l2[checked next(&k)]", "&t", "to", "&n", "&to, 1", ""])})', f'lent.{r.choice(["show", "debug"])}(&to)', f'pair.show(&to)', f'longs[checked next(&k)].show(&l2[checked next(&k)])',
                f'let u{i} = {text(True)}', f'let u{i} = {text(True)}.{r.choice(["len()", "to_string(1)", "as_str()"])}', f'to.write_format({r.choice(["", "s", "n", text(True) + ", 1"])})', f'n.write_format({text(True)})', f'n.println({text(True)})',
                f'for (j, a) in l.iter().enumerate() {{ io.println(f"{{j}}{{a}}{{(j, a)}}") }}', f'for a in ts {{ to.write_format(f"{{a}}{{a.1:>4}}") }}', f'let c{i} = fn(z: i64) => f"{{z}}{{n}}".to_string()',
            ]),
        ])()

    def generic(i):
        bound = r.choice(['', ': Show', ': Show', ': Debug', ': Show + Debug', ': Copy + Show'])
        what = r.choice(['x', 'x', 'x', '(x, 1)', 'xs[checked i]', 'x.clone()'])
        out = r.choice([f'to.write_format(f"a{{{what}{form()}}}{{{what}}}")', f'io.println(f"{{{what}{form()}}} b")', f'use_it(f"{{{what}{form()}}}".to_string().as_str())'])
        uses = ''.join(f'fn h{i}{k}(io: Io, inout to: String, {a}) {{ g{i}(io, &to, {b}, [{b}][..], 0) }}\n' for k, (a, b) in enumerate(r.sample([('a: i64', 'a'), ('a: Str', 'a'), ('a: Q', 'a'), ('a: (i64, bool)', 'a'), ('a: f64', 'a'), ('a: P2', 'a'), ('a: bool', 'a')], r.randint(0, 3))))
        return f'fn g{i}[T{bound}](io: Io, inout to: String, x: T, xs: Slice[T], i: usize) {{\n    {out}\n}}\n{uses}'

    texts = {}
    for i in range(1800):
        is_right = r.random() < 0.5
        parts = [generic(n) for n in range(0 if is_right and r.random() < 0.8 else r.choice([0, 0, 0, 1, 2]))]
        for n in range(r.randint(1, 4)):
            body = ''.join(f'    {right_line(k) if is_right else line(k)}\n' for k in range(r.randint(1, 2)))
            parts.append(f'fn a{n}(io: Io, real: BlockingIo, one: One, inout to: String, inout l2: List[String], inout p2: P, l: List[String], n: i64, m: usize, b: bool, c: char, s: Str, t: String, x: f64, y: f32, u: u8, w: i32, big: i128, p: P, q: Q, i: usize) {{\n{FORMAT_LOCALS}{body}}}\n')
        texts[f'bench/sema/modules/format{i:05}.ks'] = FORMAT_FIXTURE + ''.join(parts) + 'fn main() { }\n'
    return texts


FORMAT_FIXTURE = """comptime let SIZE: i64 = 3
@derive(Show, Debug, Copy)
type Q { a: i64, b: (i64, i64) }
impl Q {
    fn sum(self) -> i64 { self.a }
    fn at(self, i: i64) -> i64 { i }
}
@derive(Show)
type P2 { a: String }
type P { s: String, t: (i64, String), l: List[String] }
impl P { fn at(inout self, i: usize) -> inout String { self.l[checked i] } }
@derive(Debug, Eq)
enum E { A, B(i64) }
type One { a: i64 }
type Has { io: BlockingIo }
fn twice(n: i64) -> i64 { n * 2 }
fn next(inout n: usize) -> usize {
    n += 1
    n
}
fn made() -> Q { Q(a: 1, b: (2, 3)) }
fn made2() -> String { String.new() }
fn use_it(s: Str) { }
"""

FORMAT_LOCALS = """    var k = 0usize
    var own = String.new()
    let xs = [1, 2, 3]
    let ts = [(1, "a"), (2, "b"), (3, "c")]
    let pair = (n, b)
    let long = (1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13)
    let longs = [long, long]
    let lent = (n, xs[..])
    let o = Some(n)
    let e = E.B(n)
    let v = xs[..]
    let f = fn(z: i64) => z + n
    var pairs = [(1, String.new()), (2, String.new())]
    let view = l2.as_slice()
    let ios = [Has(io: real), Has(io: real)]
"""


def heads(mutants):
    build()
    os.chdir(parser.ROOT)
    failed = False
    for name, texts in inputs_of(mutants).items():
        pack = parser.pack_file('sema', texts)
        listed = parser.dump('sema-rust', pack, 'heads')
        rust = read_types(listed)
        ks = read_types(parser.dump('sema-ks', pack, 'heads', listed))
        count, different = Counter(), []
        if list(ks) != list(rust) or any(len(ks[at]) != len(rust[at]) for at in ks):
            different.append('KS stopped, or has other programs')
        else:
            for at, lines in rust.items():
                for a, b in zip(lines, ks[at]):
                    is_open = b.endswith('\topen')
                    count[a.split(' ')[0], is_open] += 1
                    if a != b and not is_open:
                        different.append(f'{at}: Rust {a}, KS {b}')
        print(f'{name}: {len(rust):,} programs; the same: {count["sig", False] - sum(": Rust sig" in d for d in different):,} of {count["sig", False] + count["sig", True]:,} signatures, '
              f'{count["fields", False] - sum(": Rust fields" in d for d in different):,} of {count["fields", False] + count["fields", True]:,} lists of fields, '
              f'{count["of", False] - sum(": Rust of" in d for d in different):,} of {count["of", False] + count["of", True]:,} methods of traits, '
              f'{count["drop", False] - sum(": Rust drop" in d for d in different):,} of {count["drop", False] + count["drop", True]:,} answers about drops; {len(different):,} different', flush=True)
        for d in different[:5]:
            print(f'  {d[:600]}')
        failed |= bool(different)
    sys.exit(1 if failed else 0)


def hir(mutants, what='hir'):
    build()
    os.chdir(parser.ROOT)
    failed = False
    for name, texts in inputs_of(mutants).items():
        pack = parser.pack_file('sema', texts)
        listed = parser.dump('sema-rust', pack, what)
        rust = read_types(listed)
        ks = read_types(parser.dump('sema-ks', pack, what, listed))
        count, different = Counter(), []
        if list(ks) != list(rust) or any(len(ks[at]) != len(rust[at]) for at in ks):
            different.append('KS stopped, or has other programs')
        else:
            for at, lines in rust.items():
                for a, b in zip(lines, ks[at]):
                    state = 'same' if a == b else 'open' if b.endswith('\topen') else 'different'
                    count[state, a.split(' ')[0]] += 1
                    if state == 'different':
                        first = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)))
                        start = max(first - 120, 0)
                        different.append(f'{at}: {a[:a.index(chr(9))]}\n    Rust ..{a[start:first + 160]}\n    KS   ..{b[start:first + 160]}')
        print(f'{name}: {len(rust):,} programs; ' + ', '.join(f'{count["same", kind]:,} {what} the same and {count["open", kind]:,} open' for kind, what in (('fn', 'bodies'), ('instance', 'instances'), ('std', 'bodies of std'))) + f'; {len(different):,} different', flush=True)
        for d in different[:5]:
            print(f'  {d}')
        failed |= bool(different)
    sys.exit(1 if failed else 0)


def access(mutants):
    hir(mutants, 'access')


def split_items(text):
    """The declarations of a file: each starts at the start of a line."""
    items = []
    for line in text.splitlines(True):
        if items and line[:1] in ' \t}\n)':
            items[-1] += line
        else:
            items.append(line)
    return items


def new_item(r):
    n = r.randrange(10**6)
    return r.choice([
        f'fn extra{n}(x: i64) -> i64 {{ x + {n} }}\n', f'type Extra{n} {{ a: i64, b: String }}\n', f'comptime let EXTRA{n}: i64 = {n}\n', f'// a comment {n}\n\n',
        f'fn wrong{n}() -> i64 {{ "a" }}\n', f'fn lost{n}() {{ nothing{n}() }}\n', f'trait Extra{n} {{ fn it(self) -> i64 }}\n',
        f'fn first{n}[T: Clone](xs: List[T]) -> T {{ xs[checked 0].clone() }}\nfn uses{n}() -> i64 {{ first{n}([1, 2].to_list()) }}\n'])


def length_programs():
    """Heads whose lengths functions compute, and bodies that depend on them."""
    r = random.Random(27)
    texts = {}
    for i in range(300):
        n = r.choice([2, 3, 3, 3])
        size = lambda: r.choice(['size()', 'size()', 'deep()', 'LONG', '1 + less()', 'twice(size()) - size()'])
        full = lambda: f'Array[i64, {size()}]'
        row = '[' + ', '.join('123'[:n]) + ']'
        items = [f'fn deep() -> usize {{ {n} }}', f'fn size() -> usize {{ {r.choice(["deep()", str(n), f"if deep() > 1 {{ {n} }} else {{ 1 }}"])} }}', f'fn less() -> usize {{ {n - 1} }}', 'fn twice(n: usize) -> usize { n * 2 }',
                 f'comptime let LONG: usize = {r.choice(["size()", "less() + 1", str(n)])}', f'type B {{ a: {full()}, n: i64 }}', f'enum E {{ N, A({full()}) }}', 'trait Give {\n    type Item\n    fn give(self) -> Item\n}',
                 f'impl Give for B {{\n    type Item = {full()}\n    fn give(self) -> {full()} {{ self.a }}\n}}', f'impl B {{\n    fn at(self, a: {full()}) -> i64 {{ a[{n - 1}] + self.a[0] }}\n}}']
        items += r.sample([
            f'fn last(a: {full()}) -> i64 {{ a[{n - 1}] }}', f'fn made() -> {full()} {{ {row} }}', f'fn field(b: B) -> i64 {{ b.a[{n - 1}] }}', f'fn payload(e: E) -> i64 {{ match e {{ E.A(a) => a[{n - 1}], E.N => 0 }} }}',
            f'fn given(b: B) -> i64 {{ b.give()[{n - 1}] }}', f'fn any[T: Copy](a: Array[T, {size()}]) -> T {{ a[{n - 1}] }}', f'fn uses(b: B) -> i64 {{ b.at({row}) + any({row}) }}\nfn any[T: Copy](a: Array[T, {size()}]) -> T {{ a[0] }}',
            f'fn inside() -> i64 {{\n    let a: {full()} = {row}\n    a[0]\n}}', f'fn listed(xs: List[{full()}]) -> i64 {{ xs[checked 0][{n - 1}] }}', f'fn calls() -> i64 {{ taken({row}) }}\nfn taken(a: {full()}) -> i64 {{ a[0] }}',
            f'fn value() -> i64 {{ nth[{size()} - 1]({row}) }}\nfn nth[comptime N: usize](a: Array[i64, {n}]) -> i64 {{ a[N] }}', 'fn apart(n: i64) -> i64 { n + 1 }',
        ], r.randint(3, 6))
        r.shuffle(items)
        texts[f'bench/sema/modules/length{i:03}.ks'] = '\n'.join(items) + '\nfn main() {}\n'
    return texts


def edited(r, text):
    """The text of a file after a change like one that a person makes."""
    def place(pattern):
        found = list(re.finditer(pattern, text, re.M))
        return r.choice(found) if found else None

    def behind(pattern, more):
        at = place(pattern)
        return text[:at.end()] + more + text[at.end():] if at else '\n' + text

    def instead(pattern, new):
        at = place(pattern)
        return text[:at.start()] + new + text[at.end():] if at else '\n' + text

    items, what = split_items(text), r.randrange(11)
    at = r.randrange(len(items))
    if what == 0:
        items.insert(at if at else len(items), new_item(r))
    elif what == 1:
        del items[at]
    elif what == 2:
        other = r.randrange(len(items))
        items[at], items[other] = (items[i].rstrip('\n') + '\n' for i in (other, at))
    if what < 3:
        return ''.join(items)
    if what == 3:
        return instead(r'(?<![\w.])\d+(?![\w.])', str(r.randrange(9)))
    if what == 4:
        return instead(r'\b(i64|usize|u32|bool|String|Str|f64)\b', r.choice(['i64', 'usize', 'u32', 'bool', 'String', 'f64']))
    if what == 5:
        return behind(r'^(pub )?type \w+(\[[^\n]*\])? \{\n', f'    more{r.randrange(99)}: {r.choice(["i64", "String", "List[i64]"])},\n')
    if what == 6:
        return instead(r'^    .*[^{}\n]\n', '')
    if what == 7:
        return behind(r'^ *(pub )?fn [^\n]*\{\n', f'        let _ = {r.choice(["1 + 2", "3usize", "[1, 2].to_list()", "(1, true)"])}\n')
    if what == 8:
        names = sorted(set(re.findall(r'\b(?:fn|type|comptime let) (\w+)', text)))
        return re.sub(rf'\b{(name := r.choice(names))}\b', name + 'x', text, count=r.randrange(2)) if names else text
    if what == 9:
        return behind(r'^impl[^\n]*\{\n', f'    pub fn more{r.randrange(9)}(self) -> i64 {{ {r.randrange(9)} }}\n\n')
    return instead(r'^@derive\([^\n]*\)\n', r.choice(['', '@derive(Clone)\n', '@derive(Copy, Eq, Show)\n']))


def rounds(count):
    """What KS finds with 6 threads has to be what it finds with 1, to the byte. The program that checks this starts the threads also for a few bodies."""
    build()
    os.chdir(parser.ROOT)
    folder = os.path.join(parser.OUT, 'sema-new')
    path = os.path.join(folder, 'check', 'rounds.ks')
    text = parser.read(path)
    for name in ('FEWEST', 'FEWEST_MORE', 'STEP'):
        text, n = re.subn(rf'(comptime let {name}: usize = )\d+', r'\g<1>1', text)
        assert n == 1
    with open(path, 'w', encoding='utf-8', newline='') as f:
        f.write(text)
    parser.build_ks('sema-rounds', os.path.join(folder, 'new.ks'), False)
    r = random.Random(1)
    root = os.path.relpath(os.path.join(folder, 'new.ks'), parser.ROOT).replace('\\', '/')
    small, wrong = {}, 0
    for programs in (type_programs, impl_programs, bound_programs, generic_programs, instance_programs, closure_programs, early_programs, derive_programs, format_programs, loan_programs,
                     method_programs, lane_programs, thread_programs, mark_programs, move_programs, loop_programs, call_programs, spawn_programs, region_programs, capture_programs):
        texts = programs()
        small |= {name: texts[name] for name in r.sample(sorted(texts), min(count, len(texts)))}
    large = {root: parser.read(root)} | parser.read_all([os.path.join(parser.OUT, 'generated', '50000', 'ks', 'main.ks')])
    for name, exe, texts in (('small', 'sema-rounds', small), ('large', 'sema-ks', large)):
        pack = parser.pack_file(f'threads-{name}', texts)
        with ThreadPoolExecutor(2) as pool:
            one, six = pool.map(lambda n: parser.run([parser.exe(exe), 'whole', pack], env=os.environ | {'KS_THREADS': str(n)}), (1, 6))
        one, six = (re.split(r'^== ', text, flags=re.M)[1:] for text in (one, six))
        different = [(a, b) for a, b in zip(one, six) if a != b]
        wrong += len(different) + (len(one) != len(texts)) + (len(six) != len(texts))
        print(f'{name}: {len(texts)} programs, {len(different)} different, {sum(map(len, one)):,} characters')
        for a, b in different[:8]:
            at = next(i for i, (x, y) in enumerate(zip(a + '\0', b + '\1')) if x != y)
            print(f'{a.splitlines()[0]}\n  one: {a[max(at - 200, 0):at + 200]!r}\n  six: {b[max(at - 200, 0):at + 200]!r}')
    sys.exit(1 if wrong else 0)


def race():
    build()
    os.chdir(parser.ROOT)
    sides = [('Rust', 'sema-rust', 1), ('KS, 1 thread', 'sema-ks', 1), ('KS, 6 threads', 'sema-ks', 6)]
    for path in (os.path.join(parser.OUT, 'generated', '50000', 'ks', 'main.ks'), os.path.join(parser.OUT, 'sema-new', 'new.ks')):
        path = os.path.relpath(path, parser.ROOT).replace('\\', '/')
        times = {name: [] for name, _, _ in sides}
        # In turns, so that all of them have the same machine.
        for _ in range(3):
            for name, exe, threads in sides:
                times[name] += map(float, parser.run([parser.exe(exe), 'time', path], env=os.environ | {'KS_THREADS': str(threads)}).split())
        median = {name: sorted(ts)[len(ts) // 2] for name, ts in times.items()}
        print(f'{path}: ' + ', '.join(f'{name} {ms:.1f} ms ({median["Rust"] / ms:.1f}x)' for name, ms in median.items()))


def edits(count):
    """Changes of `count` small programs, ten each, and of the files of `new.ks` itself. After each one, the check that goes on from the last one has to say what a new one says."""
    build()
    os.chdir(parser.ROOT)
    r = random.Random(1)
    groups = [f() for f in (type_programs, impl_programs, bound_programs, generic_programs, instance_programs, closure_programs, early_programs, derive_programs, format_programs,
                            loan_programs, method_programs, lane_programs, thread_programs, mark_programs, move_programs, length_programs)]
    small, large = [], []
    for i in range(count):
        texts = groups[i % len(groups)]
        name, text = f'bench/sema/modules/edit{i:03}.ks', texts[r.choice(sorted(texts))]
        small.append((name, text))
        for _ in range(10):
            new = edited(r, text)
            small.append((f'{name}|{name}', new))
            if r.random() < 0.35:
                small.append((f'{name}|{name}', text))
            else:
                text = new
    root = os.path.relpath(os.path.join(parser.OUT, 'sema-new', 'new.ks'), parser.ROOT).replace('\\', '/')
    files = sorted(p.replace('\\', '/') for p in glob.glob(os.path.dirname(root) + '/*/*.ks'))
    large.append((root, parser.read(root)))
    for _ in range(count):
        path = r.choice(files)
        text = parser.read(path)
        large += [(f'{root}|{path}', edited(r, text)), (f'{root}|{path}', text)]
    wrong = 0
    for name, inputs in (('small', small), ('large', large)):
        with open(path := os.path.join(parser.OUT, f'edits-{name}.pack'), 'w', encoding='utf-8', newline='') as f:
            f.write(''.join(f'{at}\0{text}\0' for at, text in inputs))
        out = parser.run([parser.exe('sema-ks'), 'edits', path])
        found = Counter(line.split(':')[0] for line in out.splitlines() if not line.startswith((' ', '==')))
        times = [[int(t) for t in re.findall(r'(\d+) us', line)] for line in out.splitlines() if line.startswith('same')]
        print(f'{name}: ' + ', '.join(f'{n} {what}' for what, n in found.items()) + '; median and longest: ' +
              ', '.join(f'{what} {sorted(ts)[len(ts) // 2]:,} and {max(ts):,} us' for what, ts in zip(('load', 'again', 'from the start'), zip(*times))))
        for line in [line for line in out.splitlines() if line.startswith(('different', '  '))][:15]:
            print(line[:700])
        wrong += found['different']
    sys.exit(1 if wrong else 0)


def inputs_of(mutants):
    inputs = parser.compare_inputs(mutants)
    # The generated program is one file there, whose `use` lines find nothing.
    inputs['generated modules'] = parser.read_all([os.path.join(parser.OUT, 'generated', '50000', 'ks', 'main.ks')])
    inputs['use'] = use_programs()
    inputs['heads'] = type_programs()
    inputs['sizes'] = size_programs()
    inputs['impls'] = impl_programs()
    inputs['signatures'] = signature_programs()
    inputs['bounds'] = bound_programs()
    inputs['bodies'] = hir_programs()
    inputs['calls'] = call_programs()
    inputs['places'] = place_programs()
    inputs['loops'] = loop_programs()
    inputs['moves'] = move_programs()
    inputs['loans'] = loan_programs()
    inputs['insides'] = inside_programs()
    inputs['spawns'] = spawn_programs()
    inputs['regions'] = region_programs()
    inputs['captures'] = capture_programs()
    inputs['threads'] = thread_programs()
    inputs['lanes'] = lane_programs()
    inputs['marks'] = mark_programs()
    inputs['matches'] = match_programs()
    inputs['methods'] = method_programs()
    inputs['generics'] = generic_programs()
    inputs['instances'] = instance_programs()
    inputs['closures'] = closure_programs()
    inputs['early'] = early_programs()
    inputs['lengths'] = length_programs()
    inputs['derives'] = derive_programs()
    inputs['formats'] = format_programs()
    return inputs


def compare(mutants):
    build()
    os.chdir(parser.ROOT)
    folder = os.path.join(parser.OUT, 'different')
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(folder)
    total, areas, done = Counter(), Counter(), Counter()
    for name, texts in inputs_of(mutants).items():
        pack = parser.pack_file('sema', texts)
        with ThreadPoolExecutor() as pool:
            ks, rust = (read_dump(p) for p in pool.map(lambda n: parser.dump(n, pack, 'dump'), ('sema-ks', 'sema-rust')))
        count = Counter()
        for at, text in texts.items():
            a, b = ks.get(at), rust.get(at)
            what, missing = ('one side has no answer', 0) if a is None or b is None else difference(a, b)
            if what is not None:
                count['different'] += 1
                if count['different'] <= 5:
                    print(f'{at}\n  {what[:600]}')
                    with open(os.path.join(folder, at.replace('/', '-').removesuffix('.ks') + '.ks'), 'w', encoding='utf-8', newline='') as f:
                        f.write(text)
                continue
            count['open' if any(x[0] == 'open' for x in a.areas) else 'same'] += 1
            count['modules'] += len(b.modules) > 1
            count['errors'] += len(b.errors)
            count['open errors'] += missing
            count['only in std'] += bool(b.errors) and all(e[0] == 'std' for e in b.errors)
            for state, kind, *_ in a.areas:
                areas[kind] += 1
                done[kind] += state != 'open'
        total += count
        print(f'{name}: {show(count)}', flush=True)
    print(f'all: {show(total)}')
    print('areas done: ' + ', '.join(f'{kind} {done[kind]:,} of {n:,}' for kind, n in areas.items()))
    sys.exit(1 if total['different'] else 0)


def show(c):
    return (f'{c["same"]:,} same, {c["open"]:,} open, {c["different"]:,} different; {c["errors"] - c["open errors"]:,} of {c["errors"]:,} errors found; '
            f'{c["modules"]:,} programs with several modules, {c["only in std"]:,} with errors only in std')


if __name__ == '__main__':
    commands = {'compare': compare, 'types': types, 'heads': heads, 'hir': hir, 'access': access, 'edits': lambda count: edits(min(count, 30)), 'race': lambda _: race(), 'threads': lambda count: rounds(min(count, 30))}
    if len(sys.argv) < 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    commands[sys.argv[1]](int(sys.argv[2]) if len(sys.argv) > 2 else 4000)
