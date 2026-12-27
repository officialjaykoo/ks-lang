"""The type checker of `compiler/` (KS) against `crates/ks_sema` (Rust).

    python bench/sema/run.py compare [MUTANTS]   the errors of both must be the same, but for what KS says is open
    python bench/sema/run.py types [MUTANTS]     all types and values in the HIR of Rust, put into `compiler/types.ks` and
                                                 written back: the same text, and one id for each text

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
    """`compiler/std_files.ks` has the files of std, which a KS program cannot list, in the order of Rust."""
    folder = os.path.join(parser.ROOT, 'crates', 'ks_sema', 'src', 'std')
    found = sorted(os.path.relpath(p, folder)[:-3].replace(os.sep, '/') for p in glob.glob(os.path.join(folder, '**', '*.ks'), recursive=True))
    listed = re.findall(r'"([\w/]+)"', parser.read(os.path.join(parser.ROOT, 'compiler', 'std_files.ks')).split('= [')[1].split(']')[0])
    if sorted(listed) != found:
        sys.exit(f'compiler/std_files.ks is not the list of std: {sorted(set(listed) ^ set(found))}')


def build():
    check_std_list()
    os.makedirs(parser.OUT, exist_ok=True)
    texts = [os.path.join(parser.HERE, 'lex', p) for p in ['inputs.ks', *parser.TEXTS]]
    folder = parser.gather('sema-new', os.path.join(parser.ROOT, 'compiler'), [os.path.join(HERE, 'new.ks'), os.path.join(HERE, 'type_text.ks'), *texts])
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
                program.errors.append((rest[0], int(rest[1]), rest[2]))
            else:
                state, what, file, start, end = rest
                program.areas.append((state == 'open', what, file, int(start), int(end)))
    return programs


def mistake(error):
    """The code and the text of an error, without its place."""
    return re.match(r'ParseError \{ code: "\w+", message: "(?:[^"\\]|\\.)*"', error[2])[0]


def difference(ks, rust):
    """What is different, or None, and how many errors of Rust are open."""
    if ks.modules != rust.modules:
        return f'modules: KS {ks.modules}, Rust {rust.modules}', 0
    size = {f: max(b for _, _, g, _, b in ks.areas if g == f) for _, _, f, _, _ in ks.areas}
    is_open = {}
    for e in rust.errors:
        file, at, text = e
        # The places of the fixes too: each has to be one in the file of the error.
        if any(int(end) > size.get(file, int(end)) for end in re.findall(r'span: Span \{ start: \d+, end: (\d+)', text)):
            return f'a place that is not in its file: {e}', 0
        is_open[e] = any(o and f == file and (a <= at < b or at == b == size[f]) for o, _, f, a, b in ks.areas)
    known = set(ks.errors)
    if len(known) != len(ks.errors):
        return 'KS has an error twice', 0
    missing = [e for e in rust.errors if e not in known]
    for e in missing:
        if not is_open[e]:
            return f'only in Rust: {e}', 0
    later = {mistake(e) for e in missing}
    # Not hidden, but the same one with another place or hint.
    at = {(e[0], e[1], mistake(e)): e for e in missing}
    for e in ks.errors:
        if e not in is_open and (e[0], e[1], mistake(e)) in at:
            return f'KS has {e}, Rust {at[e[0], e[1], mistake(e)]}', 0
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


def inputs_of(mutants):
    inputs = parser.compare_inputs(mutants)
    # The generated program is one file there, whose `use` lines find nothing.
    inputs['generated modules'] = parser.read_all([os.path.join(parser.OUT, 'generated', '50000', 'ks', 'main.ks')])
    inputs['use'] = use_programs()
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
            count['open' if any(x[0] for x in a.areas) else 'same'] += 1
            count['modules'] += len(b.modules) > 1
            count['errors'] += len(b.errors)
            count['open errors'] += missing
            count['only in std'] += bool(b.errors) and all(e[0] == 'std' for e in b.errors)
            for is_open, kind, *_ in a.areas:
                areas[kind] += 1
                done[kind] += not is_open
        total += count
        print(f'{name}: {show(count)}', flush=True)
    print(f'all: {show(total)}')
    print('areas done: ' + ', '.join(f'{kind} {done[kind]:,} of {n:,}' for kind, n in areas.items()))
    sys.exit(1 if total['different'] else 0)


def show(c):
    return (f'{c["same"]:,} same, {c["open"]:,} open, {c["different"]:,} different; {c["errors"] - c["open errors"]:,} of {c["errors"]:,} errors found; '
            f'{c["modules"]:,} programs with several modules, {c["only in std"]:,} with errors only in std')


if __name__ == '__main__':
    commands = {'compare': compare, 'types': types}
    if len(sys.argv) < 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    commands[sys.argv[1]](int(sys.argv[2]) if len(sys.argv) > 2 else 4000)
