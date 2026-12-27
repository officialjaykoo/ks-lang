"""The type checker of `compiler/` (KS) against `crates/ks_sema` (Rust).

    python bench/sema/run.py compare [MUTANTS]   the errors of both must be the same, but for what KS says is open

Inputs and helpers are those of `bench/parser/run.py`: each .ks file as the root of a program, with the modules it
uses, and programs of one file. All output goes to `bench/parser/build`. What the two sides write is in
`rust/src/main.rs` and `new.ks`. Errors of the prover, which needs MIR, are in neither.

An *area* is a part of a file: a `use`, the head of a declaration, the body of a function; std is one too. An error
of Rust that KS does not have must be in an open area, and one that only KS has must repeat one with the same code and
text in an open area, since Rust says the same mistake once. All else is *different*, and the exit code is 1.
"""
import os
import re
import shutil
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), 'parser'))
import run as parser  # noqa: E402


def build():
    os.makedirs(parser.OUT, exist_ok=True)
    texts = [os.path.join(parser.HERE, 'lex', p) for p in ['inputs.ks', *parser.TEXTS]]
    folder = parser.gather('sema-new', os.path.join(parser.ROOT, 'compiler'), [os.path.join(HERE, 'new.ks'), *texts])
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
    for e in ks.errors:
        if e not in is_open and mistake(e) not in later:
            return f'only in KS: {e}', 0
    if [e for e in ks.errors if e in is_open] != [e for e in rust.errors if e in known]:
        return 'the errors are in another order', 0
    return None, len(missing)


def compare(mutants):
    build()
    os.chdir(parser.ROOT)
    folder = os.path.join(parser.OUT, 'different')
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(folder)
    total, areas, done = Counter(), Counter(), Counter()
    inputs = parser.compare_inputs(mutants)
    # The generated program is one file there, whose `use` lines find nothing.
    inputs['generated modules'] = parser.read_all([os.path.join(parser.OUT, 'generated', '50000', 'ks', 'main.ks')])
    for name, texts in inputs.items():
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
    if sys.argv[1:2] != ['compare']:
        sys.exit(__doc__)
    compare(int(sys.argv[2]) if len(sys.argv) > 2 else 4000)
