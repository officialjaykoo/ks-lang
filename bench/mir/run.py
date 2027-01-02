"""Checks the MIR and the proofs of `compiler/` against themselves.

    python bench/mir/run.py prove       proves the programs of `programs/`, and checks what each function in `prove_*.pa` says with its name: in
                                        `yes_` all is proven, in `no_` nothing, in `half_` half. Also that no MIR is wrong, and that functions that
                                        share their code are like those that do not
    python bench/mir/run.py edits       changes programs one step after the other, and compares all that comes out with what a check from the start gives: the
                                        cases of `edit_cases.py`, other small programs, and `new.pa` with all of `compiler/`
    python bench/mir/run.py threads     what 6 threads give against what 1 gives, to the byte: units, summaries, proofs and errors, also after edits: run `edits`
                                        first, which writes them. A second program starts the threads also for a few functions
    python bench/mir/run.py alter       damages each proof of the programs `prove_*.pa` in many ways, and counts what the check of proofs finds

All output goes to `bench/mir/build`. `new.pa` and `mir_text.pa` say what the Pado
side writes. `BENCHES` is the list of benchmarks for `bench/code/run.py speed`.
"""
import glob
import os
import random
import re
import shutil
import subprocess
import sys
from collections import Counter
from statistics import median

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
OUT = os.path.join(HERE, 'build')
EXE = '.exe' if os.name == 'nt' else ''


def exe(name):
    return os.path.join(OUT, name + EXE)


def run(args):
    r = subprocess.run(args, capture_output=True, encoding='utf-8', errors='replace')
    if r.returncode != 0:
        sys.exit(f'{" ".join(args)} ended with {r.returncode}:\n{r.stdout[-3000:]}{r.stderr[-3000:]}')
    return r.stdout


def build_pado(name, main):
    run([os.path.join(ROOT, 'bench', 'code', 'build', 'pado' + EXE), 'build', main, '-o', exe(name)])


def read(path):
    with open(path, encoding='utf-8', newline='') as f:
        return f.read()


def read_all(pattern):
    return {os.path.relpath(p, ROOT).replace('\\', '/'): read(p) for p in sorted(glob.glob(os.path.join(ROOT, pattern)))}


def pack_file(name, texts):
    """All texts, by name, in one file: Windows takes long to open thousands of new ones."""
    path = os.path.join(OUT, name + '.pack')
    with open(path, 'w', encoding='utf-8', newline='') as f:
        for at, text in texts.items():
            f.write(at + '\0' + text.replace('\0', '') + '\0')
    return path


def dump(name, pack, command):
    """What the program says about the files in `pack`, in a file."""
    path = os.path.join(OUT, f'{name}.dump')
    with open(path, 'w', encoding='utf-8', newline='') as f:
        done = subprocess.run([exe(name), command, pack], stdout=f)
    if done.returncode != 0:
        sys.exit(f'{name} {command} ended with {done.returncode}')
    return path


def build():
    """`new.pa` with a copy of `compiler/`: a program finds only modules in its own folder."""
    os.makedirs(OUT, exist_ok=True)
    folder = os.path.join(OUT, 'mir-new')
    shutil.rmtree(folder, ignore_errors=True)
    shutil.copytree(os.path.join(ROOT, 'compiler'), folder)
    for name in ('new.pa', 'alter.pa', 'mir_text.pa', 'inputs.pa', 'type_text.pa'):
        shutil.copy(os.path.join(HERE, name), folder)
    build_pado('mir-pado', os.path.join(folder, 'new.pa'))
    os.chdir(ROOT)


def prove():
    build()
    pack = pack_file('mir', read_all('bench/mir/programs/*.pa'))
    count, bad, path = Counter(), [], ''
    with open(dump('mir-pado', pack, 'lower'), encoding='utf-8') as lines:
        for line in lines:
            word, _, rest = line.rstrip('\n').partition(' ')
            if word == '==':
                path = rest
                count['programs'] += 1
            elif word in ('wrong', 'open', 'unchecked'):
                bad.append(f'{path}: {line.rstrip()}')
            elif word == 'goals':
                name, *goals = rest.split('\t')
                done = sum(goal.endswith(' 1') for goal in goals)
                count['goals'] += len(goals)
                count['proven'] += done
                want = next((n for of, n in (('::yes_', len(goals)), ('::no_', 0), ('::half_', len(goals) / 2)) if of in name), None)
                if os.path.basename(path).startswith('prove_') and want is not None:
                    count['names'] += 1
                    if done != want:
                        bad.append(f'{path}: {name}: {done} of {len(goals)} proven')
    print(f'{count["programs"]} programs, {count["proven"]:,} of {count["goals"]:,} proven; {count["names"]} functions say how many')
    print('\n'.join(bad) or 'all as they say')
    sys.exit(1 if bad or not count['names'] else 0)


# The file, and what it gets: the sizes of docs/BENCH.md.
BENCHES = {
    'aliasing-kernel': ('bench/aliasing-kernel/pado/aliasing_kernel.pa', ['125']),
    'struct-buffers': ('bench/struct-buffers/pado/struct_buffers.pa', ['16384', '900', '1']),
    'matmul': ('bench/matmul/pado/matmul.pa', ['2048']),
    'spectral-norm': ('bench/spectral-norm/pado/spectral_norm.pa', ['5500', '1']),
    'graph-bfs': ('bench/graph-bfs/pado/graph_bfs.pa', ['1500000', '10']),
    'json': ('bench/json/pado/json.pa', ['bench/json/input_500k.json', '10']),
    'binary-trees': ('bench/binary-trees/pado/binary_trees.pa', ['20']),
    'nbody': ('bench/nbody/pado/nbody.pa', ['50000000']),
    'nbody-simd': ('bench/nbody/pado/nbody_simd.pa', ['50000000']),
    'spectral-norm-simd': ('bench/spectral-norm/pado/spectral_norm_simd.pa', ['5500', '1']),
    'fannkuch-redux': ('bench/fannkuch-redux/pado/fannkuch_redux.pa', ['11']),
    'fannkuch-simd': ('bench/fannkuch-redux/pado/fannkuch_simd.pa', ['11']),
    'k-nucleotide': ('bench/k-nucleotide/pado/k_nucleotide.pa', ['bench/k-nucleotide/input_25m.fasta']),
    'fasta-revcomp': ('bench/fasta-revcomp/pado/fasta_revcomp.pa', ['25000000']),
    'fasta-revcomp-simd': ('bench/fasta-revcomp/pado/fasta_revcomp_simd.pa', ['25000000']),
    'mandelbrot': ('bench/mandelbrot/pado/mandelbrot.pa', ['16000', '1']),
    'matmul-packed': ('bench/matmul/pado/matmul_packed.pa', ['2048']),
    'par-sort': ('bench/par-sort/pado/par_sort.pa', ['60000000']),
    'par-sort-sorted': ('bench/par-sort/pado/par_sort_data.pa', ['120000000', 'sorted']),
    'par-sort-nearly-sorted': ('bench/par-sort/pado/par_sort_data.pa', ['60000000', 'nearly-sorted']),
    'par-sort-duplicates': ('bench/par-sort/pado/par_sort_data.pa', ['120000000', 'duplicates']),
    'graph-bfs-dir': ('bench/graph-bfs/pado/graph_bfs_dir.pa', ['1500000', '10']),
    'aliasing-kernel-prefetch': ('bench/aliasing-kernel/pado/aliasing_kernel_prefetch.pa', ['125']),
    'thread-contention': ('bench/thread-contention/pado/thread_contention.pa', ['15000000', '1']),
    'arc-contention': ('bench/arc-contention/pado/arc_contention.pa', ['150000000', '1']),
    'channel': ('bench/channel/pado/channel.pa', ['60000000', '1']),
    'float-reduce': ('bench/float-reduce/pado/float_reduce.pa', ['131072', '16000', '1']),
    'particles': ('bench/particles/pado/particles.pa', ['2000000', '250']),
    # Recursions of other shapes.
    'fib': ('bench/mir/speed/trees.pa', ['fib', '42', '1']),
    'hanoi': ('bench/mir/speed/trees.pa', ['hanoi', '28', '1']),
    'tree-build': ('bench/mir/speed/trees.pa', ['build', '1000000', '40']),
    'tree-sum': ('bench/mir/speed/trees.pa', ['sum', '1000000', '60']),
    'tree-depth': ('bench/mir/speed/trees.pa', ['depth', '1000000', '60']),
    'tree-collect': ('bench/mir/speed/trees.pa', ['collect', '1000000', '60']),
    'tree-four': ('bench/mir/speed/trees.pa', ['four', '10', '30']),
    'tree-term': ('bench/mir/speed/trees.pa', ['term', '20', '60']),
}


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


def edits(count=30):
    from edit_cases import texts
    build()
    r = random.Random(1)
    small, large, calls, numbers = [], [], [], []
    for name, made in texts():
        at = f'bench/mir/programs/edit_{name}.pa'
        small += [(at, made[0])] + [(f'{at}|{at}', text) for text in made[1:] + made[-2::-1]]
    for path, text in r.sample(sorted(read_all('bench/mir/programs/*.pa').items()), count):
        small.append((path, text))
        for _ in range(5):
            new = edited(r, text)
            small += [(f'{path}|{path}', new), (f'{path}|{path}', text)] if r.random() < 0.6 else [(f'{path}|{path}', new)]
            text = text if small[-1][1] == text else new
    root = 'bench/mir/build/mir-new/new.pa'
    files = sorted(p.replace('\\', '/') for p in glob.glob('bench/mir/build/mir-new/*/*.pa'))
    large.append((root, read(root)))
    calls.append((root, read(root)))
    numbers.append((root, read(root)))
    for _ in range(12):
        path = r.choice(files)
        text = read(path)
        large += [(f'{root}|{path}', edited(r, text)), (f'{root}|{path}', text)]
        # What a person does most: one line more in a body.
        places = [at.end() for at in re.finditer(r'^    (?:pub )?fn [^\n]*\{\n', text, re.M)]
        if places:
            at = r.choice(places)
            for to, more in ((calls, 'List[i64].filled(2, 1).len()'), (numbers, '3usize + 4')):
                to += [(f'{root}|{path}', text[:at] + f'        let more = {more}\n        assert(more < 9)\n' + text[at:]), (f'{root}|{path}', text)]
    wrong = 0
    for name, inputs in (('small', small), ('large', large), ('a line with a new call', calls), ('a line with numbers', numbers)):
        with open(path := os.path.join(OUT, f'mir-edits-{name.replace(" ", "-")}.pack'), 'w', encoding='utf-8', newline='') as f:
            f.write(''.join(f'{at}\0{text}\0' for at, text in inputs))
        done = subprocess.run([exe('mir-pado'), 'edits', path], capture_output=True, encoding='utf-8')
        out = done.stdout
        with open(os.path.join(OUT, f'mir-edits-{name.replace(" ", "-")}.txt'), 'w', encoding='utf-8') as f:
            f.write(out)
        rows = [line for line in out.splitlines() if line.startswith(('same', 'different'))]
        found = Counter(line.split(':')[0] for line in out.splitlines() if line.startswith(('same', 'different', 'a wrong')))
        numbers = [tuple(map(int, re.search(r'(\d+) of (\d+) lowered, (\d+) proven', line).groups())) for line in rows]
        times = [[float(t) for t in re.findall(r'([\d.]+) ms', line)] for line in rows]
        again, new = [sum(t[:3]) for t in times], [sum(t[3:]) for t in times]
        print(f'{name}: ' + ', '.join(f'{n} {what}' for what, n in found.items()) + f'; median and most: {median(n[0] for n in numbers):,.0f} and {max(n[0] for n in numbers):,} lowered, {median(n[2] for n in numbers):,.0f} and '
              f'{max(n[2] for n in numbers):,} proven, of {max(n[1] for n in numbers):,}; {median(again):.2f} and {max(again):.2f} ms, from the start {median(new):.2f} ms')
        print('  medians of check, program, rest, and these from the start: ' + ', '.join(f'{median(t[i] for t in times):.2f}' for i in range(5)) + ' ms')
        if done.returncode:
            print(f'  ended with {done.returncode}: {done.stderr[-500:]}')
        for line in [line for line in out.splitlines() if line.startswith(('different', '  '))][:12]:
            print(line[:600])
        wrong += found['different'] + (done.returncode != 0)
    sys.exit(1 if wrong else 0)


def alter():
    build()
    pack = pack_file('mir', read_all('bench/mir/programs/prove_*.pa'))
    lines = open(dump('mir-pado', pack, 'alter'), encoding='utf-8').read().splitlines()
    for kind, made, caught, follows in (line.split('\t') for line in lines if not line.startswith(('not caught', 'never runs'))):
        print(f'{kind}: {int(caught):,} of {int(made):,} found, {int(follows):,} are true all the same')
    with open(os.path.join(OUT, 'mir-alter.txt'), 'w', encoding='utf-8') as out:
        out.write('\n'.join(line for line in lines if line.startswith(('not caught', 'never runs'))))


def threads(count=30):
    build()
    folder = os.path.join(OUT, 'mir-new')
    path = os.path.join(folder, 'finish', 'middle.pa')
    text = read(path)
    for name in ('FEWEST', 'STEP'):
        text, n = re.subn(rf'(comptime let {name}: usize = )[\d_]+', r'\g<1>1', text)
        assert n == 1
    root = os.path.relpath(os.path.join(folder, 'new.pa'), ROOT).replace('\\', '/')
    large = pack_file('mir-threads-large', {root: read(root)})
    with open(path, 'w', encoding='utf-8', newline='') as f:
        f.write(text)
    build_pado('mir-rounds', os.path.join(folder, 'new.pa'))
    r = random.Random(1)
    own = read_all('bench/mir/programs/*.pa')
    wrong_ones = sorted(p for p in own if '/wrong' in p)
    names = r.sample(sorted(own.keys() - set(wrong_ones)), count) + r.sample(wrong_ones, min(count, len(wrong_ones)))
    small = pack_file('mir-threads-small', {name: own[name] for name in names})
    packs = [os.path.join(OUT, f'mir-edits-{name}.pack') for name in ('small', 'a-line-with-a-new-call')]
    wrong = 0
    for name, command, pack in (('mir-rounds', 'peel', small), ('mir-rounds', 'errors', small), ('mir-rounds', 'edits', packs[0]), ('mir-pado', 'peel', large), ('mir-pado', 'edits', packs[1])):
        out = []
        for n in (1, 6):
            done = subprocess.run([exe(name), command, pack], capture_output=True, encoding='utf-8', env=os.environ | {'PADO_THREADS': str(n)})
            if done.returncode:
                sys.exit(f'{name} {command} with {n} threads ended with {done.returncode}: {done.stdout[-300:]} {done.stderr[-500:]}')
            out.append(re.sub(r'[\d.]+ ms', '', done.stdout).splitlines())
        one, six = out
        different = [(a, b) for a, b in zip(one, six) if a != b]
        bad = len(different) + abs(len(one) - len(six)) + sum(line.startswith('different') for line in six)
        wrong += bad
        print(f'{name} {command} {os.path.basename(pack)}: {len(one):,} lines, {bad:,} different', flush=True)
        for a, b in different[:4]:
            print(f'  1: {a[:300]}\n  6: {b[:300]}')
    sys.exit(1 if wrong else 0)


if __name__ == '__main__':
    commands = {'prove': prove, 'edits': edits, 'threads': threads, 'alter': alter}
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    commands[sys.argv[1]]()
