"""The lexer and parser of ksc in KS (`ks`) against the ones in Rust (`crates/ks_syntax`, through `rust`).

    python bench/parser/run.py compare [MUTANTS]   tokens, tree and errors of both must be the same text
    python bench/parser/run.py race [RUNS]         time, memory and allocations, in turns, on one thread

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
from ctypes import wintypes

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, 'build')
KSC = os.path.join(ROOT, 'target', 'release', 'ksc.exe')
WARMUP = 3
PIN_MASK = 3
SECONDS = 1.0


def exe(name):
    return os.path.join(OUT, name + '.exe')


def run(args, **more):
    r = subprocess.run(args, capture_output=True, encoding='utf-8', errors='replace', **more)
    if r.returncode != 0:
        sys.exit(f'{" ".join(args)} ended with {r.returncode}:\n{r.stdout[-3000:]}{r.stderr[-3000:]}')
    return r.stdout


def build(counts):
    os.makedirs(OUT, exist_ok=True)
    main = os.path.join(HERE, 'ks', 'main.ks')
    run([KSC, 'build', main, '-o', exe('ks')])
    variants = [('rust', []), ('rust-mimalloc', ['--features', 'mimalloc'])] if counts else [('rust', [])]
    if counts:
        run([KSC, 'build', main, '--count-allocs', '-o', exe('ks-count')])
        variants.append(('rust-count', ['--features', 'count']))
    env = dict(os.environ, RUSTFLAGS='-C target-cpu=native')
    bench = os.path.join(ROOT, 'bench')
    for name, features in variants:
        run(['cargo', 'build', '--release', '-p', 'parser-rust', *features], cwd=bench, env=env)
        shutil.copy(os.path.join(bench, 'target', 'release', 'parser-rust.exe'), exe(name))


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


def dump(name, listed):
    path = os.path.join(OUT, name + '.dump')
    with open(path, 'wb') as f:
        r = subprocess.run([exe(name), 'dump', listed], stdout=f, stderr=subprocess.PIPE)
    if r.returncode != 0:
        print(f'{name} ended with {r.returncode}: {r.stderr[-1000:]}')
    return path


def compare(mutant_count):
    build(False)
    ok = True
    for name, paths in [
        ('all .ks files', files('**/*.ks')),
        ('programs in tests and docs', write_all('embedded', embedded())),
        ('generated program', generated()),
        ('race errors', race_errors()),
        ('broken', broken_files()),
        ('damaged programs', write_all('mutants', mutants(mutant_count))),
    ]:
        listed = list_file('compare', paths)
        a, b = dump('ks', listed), dump('rust', listed)
        same = size = errors = 0
        at, differ, ended = '', set(), False
        with open(a, 'rb') as x, open(b, 'rb') as y:
            for l, m in zip(x, y):
                size += len(m)
                if m.startswith(b'== '):
                    at = m.decode().strip()
                errors += m.startswith(b'ParseError ')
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


class Memory(ctypes.Structure):
    _fields_ = [('cb', wintypes.DWORD), ('faults', wintypes.DWORD)] + [(n, ctypes.c_size_t) for n in (
        'peak', 'working', 'qpp', 'qp', 'qpn', 'qn', 'pagefile', 'peak_pagefile')]


def measure(name, listed, rounds):
    p = subprocess.Popen([exe(name), 'bench', listed, str(rounds)], stdout=subprocess.PIPE, encoding='utf-8')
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


def race(runs):
    build(True)
    kernel = ctypes.windll.kernel32
    kernel.GetCurrentProcess.restype = wintypes.HANDLE
    inputs = [('std', std_files()), ('bench+examples', bench_files()), ('50k lines', generated()), ('errors', race_errors())]
    # Programs started from here run on the same cores.
    if not kernel.SetProcessAffinityMask(wintypes.HANDLE(kernel.GetCurrentProcess()), ctypes.c_size_t(PIN_MASK)):
        sys.exit('cannot pin')
    names = ['ks', 'rust', 'rust-mimalloc']
    for title, paths in inputs:
        listed = list_file('race', paths)
        size = sum(os.path.getsize(p) for p in paths)
        lines = sum(read(p).count('\n') for p in paths)
        first = measure('rust', listed, 3)
        rounds = max(1, round(3 * SECONDS * 1e9 / (first['lex_ns'] + first['parse_ns'] + first['free_ns'])))
        print(f'\n## {title}: {len(paths)} files, {lines:,} lines, {size:,} bytes, {rounds} rounds in a run, {runs} runs')
        taken = {n: [] for n in names}
        for i in range(WARMUP + runs):
            for n in names[i % 3:] + names[:i % 3]:
                values = measure(n, listed, rounds)
                if i >= WARMUP:
                    taken[n].append(values)
        counts = {n: measure(n, listed, 1) for n in ('ks-count', 'rust-count')}
        for other in ('rust', 'rust-mimalloc'):
            for key in ('tokens', 'items', 'errors'):
                assert taken['ks'][0][key] == taken[other][0][key], key
        print('| phase | program | min ms | median ms | sigma % | KS is x times as fast (median) | (min) |\n|---|---|---|---|---|---|---|')
        for phase in ('lex', 'parse', 'free', 'all'):
            times = {n: [sum(v[p + '_ns'] for p in (('lex', 'parse', 'free') if phase == 'all' else (phase,))) / rounds / 1e6
                         for v in taken[n]] for n in names}
            for n in names:
                t = times[n]
                mid = statistics.median(t)
                ratio = f'{mid / statistics.median(times["ks"]):.2f} | {min(t) / min(times["ks"]):.2f}' if n != 'ks' else ' | '
                print(f'| {phase} | {n} | {min(t):.3f} | {mid:.3f} | {statistics.stdev(t) / statistics.mean(t) * 100:.1f} | {ratio} |')
        for n in names:
            print(f'peak memory {n}: {statistics.median(v["peak"] for v in taken[n]) / 1e6:.1f} MB')
        for n, v in counts.items():
            print(f'allocations {n}: lexer {v["lex_allocs"]:,}, parser {v["parse_allocs"]:,}')
        sys.stdout.flush()


if __name__ == '__main__':
    number = int(sys.argv[2]) if len(sys.argv) > 2 else None
    if sys.argv[1:2] == ['compare']:
        compare(number or 4000)
    elif sys.argv[1:2] == ['race']:
        race(number or 10)
    else:
        sys.exit(__doc__)
