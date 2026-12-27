"""The lexer and parser of ksc in KS (`ks`) against the ones in Rust (`crates/ks_syntax`, through `rust`).

    python bench/parser/run.py compare [MUTANTS]   tokens, tree and errors of both must be the same text
    python bench/parser/run.py race [RUNS]         time, memory and allocations, in turns, on one thread
    python bench/parser/run.py lex-compare [MUTANTS], lex-race [RUNS]
                                                   the same for the lexer of `compiler/` (`new`), tokens and lex errors only
    python bench/parser/run.py part-compare, part-race [RUNS]
                                                   the same for its types, patterns, expressions and statements, cut from
                                                   the inputs of `compare`

Both build first. Inputs and results go to `bench/parser/build`, which git ignores. `compare` reads all
.ks files of the repository, the programs inside of the tests and docs, `broken/`, and MUTANTS programs
with random damage. The same arguments always give the same programs.
"""
import ctypes
import glob
import os
import random
import re
import shutil
import statistics
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from ctypes import wintypes

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, 'build')
KSC = os.path.join(ROOT, 'target', 'release', 'ksc.exe')
WARMUP = 3
PIN_MASK = 3
PIN_MASK_LEX = 1
SECONDS = 1.0


def exe(name):
    return os.path.join(OUT, name + '.exe')


def run(args, **more):
    r = subprocess.run(args, capture_output=True, encoding='utf-8', errors='replace', **more)
    if r.returncode != 0:
        sys.exit(f'{" ".join(args)} ended with {r.returncode}:\n{r.stdout[-3000:]}{r.stderr[-3000:]}')
    return r.stdout


def build_ks(name, main, counts):
    run([KSC, 'build', main, '-o', exe(name)])
    if counts:
        run([KSC, 'build', main, '--count-allocs', '-o', exe(name + '-count')])


def build_lexers(counts):
    """`lex/new.ks`, with the parser, and `lex/port.ks`, each next to a copy of its lexer: a program finds only modules in its own folder."""
    port = os.path.join(HERE, 'ks')
    parts = {'new': os.path.join(ROOT, 'compiler')}
    if counts:
        parts['port'] = port
    for name, sources in parts.items():
        folder = os.path.join(OUT, 'lex-' + name)
        shutil.rmtree(folder, ignore_errors=True)
        shutil.copytree(sources, folder)
        for p in [name + '.ks'] + ['tree_text.ks', 'expr_text.ks'] * (name == 'new'):
            shutil.copy(os.path.join(HERE, 'lex', p), folder)
        build_ks(name, os.path.join(folder, name + '.ks'), counts)


def build_rust(counts):
    variants = [('rust', []), ('rust-mimalloc', ['--features', 'mimalloc'])] if counts else [('rust', [])]
    if counts:
        variants.append(('rust-count', ['--features', 'count']))
    env = dict(os.environ, RUSTFLAGS='-C target-cpu=native')
    bench = os.path.join(ROOT, 'bench')
    for name, features in variants:
        run(['cargo', 'build', '--release', '-p', 'parser-rust', *features], cwd=bench, env=env)
        shutil.copy(os.path.join(bench, 'target', 'release', 'parser-rust.exe'), exe(name))


def build(counts, kind='parser'):
    os.makedirs(OUT, exist_ok=True)
    if kind != 'parser':
        build_lexers(counts)
    else:
        build_ks('ks', os.path.join(HERE, 'ks', 'main.ks'), counts)
    build_rust(counts)


def read(path):
    with open(path, encoding='utf-8', newline='') as f:
        return f.read()


def write_all(name, texts):
    """Writes each text to a file, and gives the paths."""
    folder = os.path.join(OUT, name)
    shutil.rmtree(folder, ignore_errors=True)
    os.makedirs(folder)
    paths = []
    for i, text in enumerate(texts):
        paths.append(os.path.join(folder, f'{i:05}.ks'))
        with open(paths[-1], 'w', encoding='utf-8', newline='') as f:
            f.write(text)
    return paths


def list_file(name, paths):
    path = os.path.join(OUT, name + '.txt')
    with open(path, 'w', encoding='utf-8', newline='') as f:
        f.write(''.join(p.replace('\\', '/') + '\n' for p in paths))
    return path


def files(*patterns):
    found = {p for pattern in patterns for p in glob.glob(os.path.join(ROOT, pattern), recursive=True)}
    skip = [os.path.join('bench', 'target'), os.path.join('parser', 'build')]
    return sorted(p for p in found if not any(s in p for s in skip))


def std_files():
    return files('crates/ks_sema/src/std/**/*.ks')


def bench_files():
    # Without the port, whose size would change the race.
    port = os.path.join('bench', 'parser')
    return [p for p in files('bench/**/*.ks', 'examples/**/*.ks') if port not in p]


def broken_files():
    return files('bench/parser/broken/*.ks')


def embedded():
    """The programs in the Rust tests and the docs, right and wrong ones."""
    texts = []
    for p in files('crates/**/*.rs'):
        s = read(p)
        texts += [m[2] for m in re.finditer(r'\br(#+)"(.*?)"\1', s, re.S)]
        texts += [m[1].replace('\\n', '\n').replace('\\"', '"').replace('\\\\', '\\') for m in re.finditer(r'"((?:[^"\\\n]|\\.)*\\n(?:[^"\\\n]|\\.)*)"', s)]
    for p in files('docs/**/*.md', 'crates/**/*.md', '*.md'):
        texts += [m[1] for m in re.finditer(r'```\w*\r?\n(.*?)```', read(p), re.S)]
    return sorted(set(texts))


PIECES = ['(', ')', '[', ']', '{', '}', '<', '>', ',', ':', ';', '.', '..', '=', '=>', '->', '+', '-', '*', '&', '&&', '||', '!',
          '?', '@', '"', "'", 'f"', '\\', '\n', '#', '$', '0x', '1.5', '7u8', '_', ' if ', ' else ', ' fn ', ' let ', ' var ', ' match ',
          ' for ', ' in ', ' while ', ' type ', ' impl ', ' enum ', ' trait ', ' pub ', ' use ', ' return ', ' move ', ' unsafe ', '::',
          ' mut ', '&mut ', '1_', 'é', '|x| ', 'x!(', ' as ', ' extern ', ' region ', ' defer ', ' comptime ', ' par ', ' vector ']


def damage(r, text, places):
    """`text` with a token removed, doubled, replaced, put in or moved at random `places`."""
    tokens = re.findall(r'\w+|\s+|"(?:[^"\\\n]|\\.)*"|.', text, re.S)
    for _ in range(places):
        if not tokens:
            break
        i = r.randrange(len(tokens))
        way = r.randrange(5)
        if way == 0:
            del tokens[i]
        elif way == 1:
            tokens.insert(i, tokens[i])
        elif way == 2:
            tokens[i] = r.choice(PIECES)
        elif way == 3:
            tokens.insert(i, r.choice(PIECES))
        else:
            j = r.randrange(len(tokens))
            tokens[i], tokens[j] = tokens[j], tokens[i]
    return ''.join(tokens)


def mutants(count):
    r = random.Random(7)
    whole = [read(p) for p in std_files() + bench_files() + files('crates/ksc/tests/**/*.ks')]
    small = [t for t in embedded() if len(t) < 6000]
    out = []
    for i in range(count):
        if i % 8 == 0:
            # Some lines of a large file, which may start and end anywhere.
            lines = r.choice(whole).splitlines(keepends=True)
            at = r.randrange(len(lines))
            text = ''.join(lines[at:at + r.randrange(5, 200)])
        else:
            text = r.choice(small)
        out.append(damage(r, text, r.randrange(1, 5)))
    return out


def race_errors():
    """Large files with about one error in 100 lines, and the small ones of `broken/`."""
    r = random.Random(11)
    texts = []
    for p in std_files() + bench_files():
        text = read(p)
        texts.append(damage(r, text, 1 + text.count('\n') // 100))
    return write_all('race-errors', texts) + broken_files()


def generated():
    folder = os.path.join(OUT, 'generated')
    if not os.path.exists(folder):
        run([sys.executable, os.path.join(ROOT, 'scripts', 'big_programs.py'), 'gen', folder, '50000'])
    parts = sorted(glob.glob(os.path.join(folder, '50000', 'ks', '*.ks')))
    return write_all('one', ['\n'.join(read(p) for p in parts)])


def dump(name, listed, command):
    path = os.path.join(OUT, name + '.dump')
    with open(path, 'wb') as f:
        r = subprocess.run([exe(name), command, listed], stdout=f, stderr=subprocess.PIPE)
    if r.returncode != 0:
        print(f'{name} ended with {r.returncode}: {r.stderr[-1000:]}')
    return path


def compare_inputs(mutant_count):
    return [
        ('all .ks files', files('**/*.ks')),
        ('programs in tests and docs', write_all('embedded', embedded())),
        ('generated program', generated()),
        ('race errors', race_errors()),
        ('broken', broken_files()),
        ('damaged programs', write_all('mutants', mutants(mutant_count))),
    ]


def compare(mutant_count, kind='parser'):
    build(False, kind)
    ks, command, error = ('new', 'dump-lex', b'LexError ') if kind == 'lex' else ('ks', 'dump', b'ParseError ')
    ok = True
    for name, paths in compare_inputs(mutant_count):
        listed = list_file('compare', paths)
        a, b = dump(ks, listed, command), dump('rust', listed, command)
        same = size = errors = 0
        at, differ, ended = '', set(), False
        with open(a, 'rb') as x, open(b, 'rb') as y:
            for l, m in zip(x, y):
                size += len(m)
                if m.startswith(b'== '):
                    at = m.decode().strip()
                errors += m.startswith(error)
                if l != m:
                    if at not in differ and len(differ) < 8:
                        c = max(0, len(os.path.commonprefix([l, m])) - 120)
                        print(f'{at}\n  KS   {l[c:c + 300]!r}\n  Rust {m[c:c + 300]!r}')
                    differ.add(at)
                    if l.startswith(b'== ') or m.startswith(b'== '):
                        ended = True
                        break
        same = not differ and not ended and os.path.getsize(a) == os.path.getsize(b)
        ok &= same
        print(f'{"same" if same else "DIFFERENT"}: {name}, {len(paths)} files, {size:,} bytes of text, {errors:,} errors')
    sys.exit(0 if ok else 1)


PART_PIECES = ['&', '&str', '&mut ', '&[', '::', '<i64>', '<A, B[C]>', '<A<B>>', '<', '>', '>>', '[', ']', '(', ')', ',', '.', '..', ':', '->', '*',
               '+', ' + Sendable', ' + Sync', 'fn', 'fn()', 'extern', 'extern "C" fn(', '"C"', 'let ', 'inout ', 'self', 'Self', 'Self.', 'select',
               'as', 'type', 'match', '_', 'x', 'X', '1', '-', '-1', '-9223372036854775808', '-9223372036854775809', '9223372036854775808',
               '340282366920938463463374607431768211455', '0x1F', '1usize', '1.5', "'a'", 'true', 'false', '"s"', 'f"s"', '\n', '=', 'x: ', 'None']
# And for expressions and statements.
CODE_PIECES = PIECES + PART_PIECES + [
    'checked ', 'checked', 'const x', 'let mut ', 'if let ', 'while let ', 'f(&mut x)', '&mut (', 'println!(', 'assert!(', 'vec![', 'as',
    ' else {', '\nelse {', '\n{', '// c\n{', ' {\n', '}\n', 'pub fn f() {', '\nfn f() {', '\ntype T {', 'fn[&a, move b](x: T, inout y) => ',
    'fn(x) -> T {', '|x| ', 'P { x: 1 }', 'P[A] { x: 1, y: (2) }', 'P(x: 1)', 'P[A](x: (1))', 'T[i]', 'TABLE[i].x', 'T[1].x', 'A[X].f()', 'm.V[i64].f()',
    'm.V[i].f()', 'x.f[T](a)', 'f[i](x)', 'f[i][j](x)', '(x)', '((x))', '(x, )', '()', '[1, 2]', 'x.0.1', 'x.1u8', 'n: ', 'n: &', 'n: move ', 'n: (',
    '..', '[..]', '[a..]', '[checked ..b]', '[checked a..b]', '/ checked ', '%= checked ', '@fast_math {', '@relaxed {', '@cold {', 'vector for ',
    '(width: 4) ', '(4) ', '(wide: 4) ', 'par for ', '(grain: 64) ', '(i, x) ', 'grain', ' reduce(+: 0) ', ' reduce(min: x) ', ' reduce(f: 0) ',
    'defer ', 'errdefer ', 'cancel_shield {', 'task_group g {', 'region r {', 'unsafe {', 'comptime {', 'return', 'break', 'continue', 'loop {',
    'requires ', 'let (a, b) = ', 'var (a, b): (A, B) = ', 'for (i, x) in xs {', '<<', '>>=', '%', '/', '==', '!=', '||', '|', '^']


def cut(paths):
    """The parts of these files that `cut` of `rust/src/main.rs` finds, each as its letter and its text."""
    r = subprocess.run([exe('rust'), 'cut', list_file('cut', paths)], stdout=subprocess.PIPE)
    if r.returncode != 0:
        sys.exit('cannot cut the files')
    return r.stdout.decode('utf-8').split('\0')[:-1]


def dump_parts(parts, names=('new', 'rust')):
    """What the parsers say about each part, as files with a line for each."""
    path = os.path.join(OUT, 'parts.txt')
    with open(path, 'w', encoding='utf-8', newline='') as f:
        f.write(''.join(p + '\0' for p in parts))
    with ThreadPoolExecutor() as pool:
        return list(pool.map(lambda name: dump(name, path, 'dump-parts'), names))


def brackets():
    """`x[a]` with all that decides if it is an index or has type arguments. Random damage finds little of this."""
    names = ['T', 'TAB', 'x', 'm.T', 'm.TAB', 'm.x', 'f().T', '_T']
    args = ['', 'a', '_', 'i64', 'B', 'a[]', 'a[b]', 'm.a', 'm.B', 'm.a[]', 'm.i64', 'i64[]', '1', '-1', 'N + 1', 'a + 1', 'true', '"s"', '(a)',
            '(a, b)', '*a', 'fn(a)', 'fn(a) + Sync', 'a, b', 'a,', '1,', 'A[1]', 'A[a]', 'a[1', 'a.b.c', 'A<b>', '&a', 'f(x)', '(a) + 1',
            'checked a', 'a..b']
    ends = ['', '.x', '.f(1)', '(1)', '(x: 1)', '[0]', ' { x: 1 }', '?', '.x[a](1)', '![1]']
    return [f'e{name}[{arg}]{end}' for name in names for arg in args for end in ends]


def lines(path):
    with open(path, 'rb') as f:
        yield from f


KINDS = {'t': 'types', 'p': 'patterns', 'e': 'expressions', 's': 'statements', 'r': '`requires`'}
SKIPPED = b'has an f-string\n'


def same_parts(title, parts):
    """Whether both parsers say the same about each part."""
    count = skipped = errors = 0
    differ = []
    new, rust = dump_parts(parts)
    for i, (a, b) in enumerate(zip(lines(new), lines(rust), strict=True)):
        count += 1
        errors += b.count(b'ParseError {')
        if a == SKIPPED:
            skipped += 1
        elif a != b:
            differ.append(i)
            if len(differ) <= 5:
                c = max(0, len(os.path.commonprefix([a, b])) - 150)
                print(f'{parts[i][:600]!r}\n  KS   {a[c:c + 400]}\n  Rust {b[c:c + 400]}')
    same = not differ and count == len(parts)
    kinds = ', '.join(f'{sum(p[0] == k for p in parts):,} {word}' for k, word in KINDS.items())
    print(f'{"same" if same else f"{len(differ)} DIFFERENT"}: {title}, {kinds}, {errors:,} errors, '
          f'{skipped:,} skipped for an f-string', flush=True)
    return same


def compare_parts():
    build(False, 'parts')
    r = random.Random(13)
    global PIECES
    ok, seen = same_parts('brackets', brackets()), set()
    for name, paths in compare_inputs(4000):
        right = [p for p in dict.fromkeys(p[0].lower() + p[1:] for p in cut(paths)) if p not in seen]
        seen.update(right)
        damaged = {}
        for p in right:
            is_code = p[0] not in 'tp'
            PIECES = CODE_PIECES if is_code else PART_PIECES
            for _ in range(0 if len(p) > 2000 else 1 if is_code else 8):
                damaged[p[0] + damage(r, p[1:], r.randrange(1, 4)).replace('\0', '')] = None
        ok &= same_parts(name, right)
        ok &= same_parts(name + ', damaged', list(damaged))
    sys.exit(0 if ok else 1)


def race_parts():
    """The right types, patterns, expressions and statements of std, the benchmarks and the 50k lines, as often as they are
    there, without f-strings. Of expressions and statements, those that are in no other one that is measured."""
    parts = [p for p in cut(std_files() + bench_files() + generated()) if p[0] in 'tpES' and p[1:2] != ')']
    said = lines(dump_parts(parts, ['new'])[0])
    parts = [p for p, a in zip(parts, said, strict=True) if a != SKIPPED and not a.startswith(b'ParseError') and b' and ParseError' not in a]
    return write_all('race-parts', ['\n'.join(p[1:] for p in parts if p[0] == kind) + '\n' for kind in 'tpES'])


class Memory(ctypes.Structure):
    _fields_ = [('cb', wintypes.DWORD), ('faults', wintypes.DWORD)] + [(n, ctypes.c_size_t) for n in (
        'peak', 'working', 'qpp', 'qp', 'qpn', 'qn', 'pagefile', 'peak_pagefile')]


def measure(name, listed, rounds, command='bench'):
    p = subprocess.Popen([exe(name), command, listed, str(rounds)], stdout=subprocess.PIPE, encoding='utf-8')
    out, _ = p.communicate()
    if p.returncode != 0:
        sys.exit(f'{name} ended with {p.returncode}')
    m = Memory(cb=ctypes.sizeof(Memory))
    handle = wintypes.HANDLE(int(p._handle))
    if not ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(m), m.cb):
        sys.exit('no memory info')
    values = {k: int(v) for k, v in re.findall(r'(\w+)=(\d+)', out)}
    values['peak'] = m.peak
    return values


def race(runs, kind='parser'):
    is_lex = kind == 'lex'
    build(True, kind)
    kernel = ctypes.windll.kernel32
    kernel.GetCurrentProcess.restype = wintypes.HANDLE
    inputs = [('types, patterns, expressions and statements', race_parts())] if kind == 'parts' else [
        ('std', std_files()), ('bench+examples', bench_files()), ('50k lines', generated()), ('errors', race_errors())]
    names, command, phases, same = ['ks', 'rust', 'rust-mimalloc'], 'bench', ('lex', 'parse', 'free'), ('tokens', 'items', 'errors')
    if is_lex:
        inputs = [inputs[0], inputs[2]]
        names, command, phases, same = ['new', 'port', 'rust', 'rust-mimalloc'], 'bench-lex', ('lex', 'ends', 'free'), ('tokens', 'errors', 'ends')
    if kind == 'parts':
        names, command, same = ['new', 'rust', 'rust-mimalloc'], 'bench-parts', ('count', 'bad')
        phases = tuple(p + free for p in ('types', 'patterns', 'exprs', 'stmts') for free in ('', '_free'))
    ks = names[0]
    # Programs started from here run on the same cores.
    if not kernel.SetProcessAffinityMask(wintypes.HANDLE(kernel.GetCurrentProcess()), ctypes.c_size_t(PIN_MASK if kind == 'parser' else PIN_MASK_LEX)):
        sys.exit('cannot pin')
    for title, paths in inputs:
        listed = list_file('race', paths)
        size = sum(os.path.getsize(p) for p in paths)
        lines = sum(read(p).count('\n') for p in paths)
        # The parsers do the same number of rounds. The lexers differ too much for that: about a second for each.
        rounds = {}
        for n in ['rust'] if kind == 'parser' else names:
            first = measure(n, listed, 3, command)
            rounds[n] = max(1, round(3 * SECONDS * 1e9 / sum(first[p + '_ns'] for p in phases)))
        rounds = {n: rounds.get(n, rounds['rust']) for n in names}
        shown = ', '.join(f'{n} {k}' for n, k in rounds.items()) if kind != 'parser' else rounds['rust']
        print(f'\n## {title}: {len(paths)} files, {lines:,} lines, {size:,} bytes, {shown} rounds in a run, {runs} runs')
        taken = {n: [] for n in names}
        for i in range(WARMUP + runs):
            k = i % len(names)
            for n in names[k:] + names[:k]:
                values = measure(n, listed, rounds[n], command)
                if i >= WARMUP:
                    taken[n].append(values)
        counts = {n: measure(n, listed, 1, command) for n in [ks + '-count'] + ['port-count'] * is_lex + ['rust-count']}
        for other in names[1:]:
            for key in same:
                assert taken[ks][0][key] // rounds[ks] == taken[other][0][key] // rounds[other], key
        print(f'| phase | program | min ms | median ms | sigma % | {ks} is x times as fast (median) | (min) |\n|---|---|---|---|---|---|---|')
        for phase in (*phases, 'all'):
            times = {n: [sum(v[p + '_ns'] for p in (phases if phase == 'all' else (phase,))) / rounds[n] / 1e6
                         for v in taken[n]] for n in names}
            for n in names:
                t = times[n]
                mid = statistics.median(t)
                ratio = f'{mid / statistics.median(times[ks]):.2f} | {min(t) / min(times[ks]):.2f}' if n != ks else ' | '
                print(f'| {phase} | {n} | {min(t):.3f} | {mid:.3f} | {statistics.stdev(t) / statistics.mean(t) * 100:.1f} | {ratio} |')
        for n in names:
            print(f'peak memory {n}: {statistics.median(v["peak"] for v in taken[n]) / 1e6:.1f} MB')
        for n, v in counts.items():
            if kind == 'parts':
                print(f'allocations {n}: {v["allocs"]:,}')
                continue
            print(f'allocations {n}: lexer {v["lex_allocs"]:,}' + ('' if is_lex else f', parser {v["parse_allocs"]:,}'))
        sys.stdout.flush()


if __name__ == '__main__':
    number = int(sys.argv[2]) if len(sys.argv) > 2 else None
    command = sys.argv[1] if len(sys.argv) > 1 else ''
    if command in ('compare', 'lex-compare'):
        compare(number or 4000, 'lex' if command == 'lex-compare' else 'parser')
    elif command in ('race', 'lex-race'):
        race(number or 10, 'lex' if command == 'lex-race' else 'parser')
    elif command == 'part-compare':
        compare_parts()
    elif command == 'part-race':
        race(number or 5, 'parts')
    else:
        sys.exit(__doc__)
