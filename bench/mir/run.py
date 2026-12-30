"""Checks the MIR and the proofs of `compiler/` against themselves. The Rust compiler only builds the helper.

    python bench/mir/run.py prove       proves the programs of `programs/`, and checks what each function in `prove_*.ks` says with its name: in
                                        `yes_` all is proven, in `no_` nothing, in `half_` half. Also that no MIR is wrong, and that functions that
                                        share their code are like those that do not
    python bench/mir/run.py edits       changes programs one step after the other, and compares all that comes out with what a check from the start gives: the
                                        cases of `edit_cases.py`, other small programs, and `new.ks` with all of `compiler/`
    python bench/mir/run.py threads     what 6 threads give against what 1 gives, to the byte: units, summaries, proofs and errors, also after edits: run `edits`
                                        first, which writes them. A second program starts the threads also for a few functions
    python bench/mir/run.py alter       damages each proof of the programs `prove_*.ks` in many ways, and counts what the check of proofs finds

Inputs and helpers are those of `bench/sema/run.py`, and all output goes to `bench/parser/build`. `new.ks` and `mir_text.ks` say what the KS
side writes. `BENCHES` is the list of benchmarks for `bench/code/run.py speed`.
"""
import glob
import os
import random
import re
import subprocess
import sys
from collections import Counter
from statistics import median

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), 'parser'))
import run as parser  # noqa: E402


def sema():
    """`bench/sema/run.py`, which has the same name as this file."""
    import importlib.util
    spec = importlib.util.spec_from_file_location('sema_run', os.path.join(HERE, '..', 'sema', 'run.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def build():
    os.makedirs(parser.OUT, exist_ok=True)
    more = [os.path.join(HERE, p) for p in ('new.ks', 'alter.ks', 'mir_text.ks')] + [os.path.join(parser.HERE, 'lex', 'inputs.ks'), os.path.join(HERE, '..', 'sema', 'type_text.ks')]
    folder = parser.gather('mir-new', os.path.join(parser.ROOT, 'compiler'), more)
    parser.build_ks('mir-ks', os.path.join(folder, 'new.ks'), False)
    os.chdir(parser.ROOT)


def prove():
    build()
    pack = parser.pack_file('mir', parser.read_all(parser.files('bench/mir/programs/*.ks')))
    count, bad, path = Counter(), [], ''
    with open(parser.dump('mir-ks', pack, 'lower'), encoding='utf-8') as lines:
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
    'aliasing-kernel': ('bench/aliasing-kernel/ks/aliasing-kernel.ks', ['125']),
    'struct-buffers': ('bench/struct-buffers/ks/struct-buffers.ks', ['16384', '900', '1']),
    'matmul': ('bench/matmul/ks/matmul.ks', ['2048']),
    'spectral-norm': ('bench/spectral-norm/ks/spectral-norm.ks', ['5500', '1']),
    'graph-bfs': ('bench/graph-bfs/ks/graph-bfs.ks', ['1500000', '10']),
    'json': ('bench/json/ks/json.ks', ['bench/json/input_500k.json', '10']),
    'binary-trees': ('bench/binary-trees/ks/binary-trees.ks', ['20']),
    'nbody': ('bench/nbody/ks/nbody.ks', ['50000000']),
    'nbody-simd': ('bench/nbody/ks/nbody-simd.ks', ['50000000']),
    'spectral-norm-simd': ('bench/spectral-norm/ks/spectral-norm-simd.ks', ['5500', '1']),
    'fannkuch-redux': ('bench/fannkuch-redux/ks/fannkuch-redux.ks', ['11']),
    'fannkuch-simd': ('bench/fannkuch-redux/ks/fannkuch-simd.ks', ['11']),
    'k-nucleotide': ('bench/k-nucleotide/ks/k-nucleotide.ks', ['bench/k-nucleotide/input_25m.fasta']),
    'fasta-revcomp': ('bench/fasta-revcomp/ks/fasta-revcomp.ks', ['25000000']),
    'fasta-revcomp-simd': ('bench/fasta-revcomp/ks/fasta-revcomp-simd.ks', ['25000000']),
    'mandelbrot': ('bench/mandelbrot/ks/mandelbrot.ks', ['16000', '1']),
    'matmul-packed': ('bench/matmul/ks/matmul-packed.ks', ['2048']),
    'par-sort': ('bench/par-sort/ks/par-sort.ks', ['60000000']),
    'par-sort-sorted': ('bench/par-sort/ks/par-sort-data.ks', ['120000000', 'sorted']),
    'par-sort-nearly-sorted': ('bench/par-sort/ks/par-sort-data.ks', ['60000000', 'nearly-sorted']),
    'par-sort-duplicates': ('bench/par-sort/ks/par-sort-data.ks', ['120000000', 'duplicates']),
    'graph-bfs-dir': ('bench/graph-bfs/ks/graph-bfs-dir.ks', ['1500000', '10']),
    'aliasing-kernel-prefetch': ('bench/aliasing-kernel/ks/aliasing-kernel-prefetch.ks', ['125']),
    'thread-contention': ('bench/thread-contention/ks/thread-contention.ks', ['15000000', '1']),
    'arc-contention': ('bench/arc-contention/ks/arc-contention.ks', ['150000000', '1']),
    'channel': ('bench/channel/ks/channel.ks', ['60000000', '1']),
    'float-reduce': ('bench/float-reduce/ks/float-reduce.ks', ['131072', '16000', '1']),
    'particles': ('bench/particles/ks/particles.ks', ['2000000', '250']),
    # Recursions of other shapes.
    'fib': ('bench/mir/speed/trees.ks', ['fib', '42', '1']),
    'hanoi': ('bench/mir/speed/trees.ks', ['hanoi', '28', '1']),
    'tree-build': ('bench/mir/speed/trees.ks', ['build', '1000000', '40']),
    'tree-sum': ('bench/mir/speed/trees.ks', ['sum', '1000000', '60']),
    'tree-depth': ('bench/mir/speed/trees.ks', ['depth', '1000000', '60']),
    'tree-collect': ('bench/mir/speed/trees.ks', ['collect', '1000000', '60']),
    'tree-four': ('bench/mir/speed/trees.ks', ['four', '10', '30']),
    'tree-term': ('bench/mir/speed/trees.ks', ['term', '20', '60']),
}


def edits(count=30):
    from edit_cases import texts
    build()
    s = sema()
    r = random.Random(1)
    small, large, calls, numbers = [], [], [], []
    for name, made in texts():
        at = f'bench/mir/programs/edit_{name}.ks'
        small += [(at, made[0])] + [(f'{at}|{at}', text) for text in made[1:] + made[-2::-1]]
    for path, text in r.sample(sorted(parser.read_all(parser.files('bench/mir/programs/*.ks')).items()), count):
        small.append((path, text))
        for _ in range(5):
            new = s.edited(r, text)
            small += [(f'{path}|{path}', new), (f'{path}|{path}', text)] if r.random() < 0.6 else [(f'{path}|{path}', new)]
            text = text if small[-1][1] == text else new
    root = 'bench/parser/build/mir-new/new.ks'
    files = sorted(p.replace('\\', '/') for p in glob.glob('bench/parser/build/mir-new/*/*.ks'))
    large.append((root, parser.read(root)))
    calls.append((root, parser.read(root)))
    numbers.append((root, parser.read(root)))
    for _ in range(12):
        path = r.choice(files)
        text = parser.read(path)
        large += [(f'{root}|{path}', s.edited(r, text)), (f'{root}|{path}', text)]
        # What a person does most: one line more in a body.
        places = [at.end() for at in re.finditer(r'^    (?:pub )?fn [^\n]*\{\n', text, re.M)]
        if places:
            at = r.choice(places)
            for to, more in ((calls, 'List[i64].filled(2, 1).len()'), (numbers, '3usize + 4')):
                to += [(f'{root}|{path}', text[:at] + f'        let more = {more}\n        assert(more < 9)\n' + text[at:]), (f'{root}|{path}', text)]
    wrong = 0
    for name, inputs in (('small', small), ('large', large), ('a line with a new call', calls), ('a line with numbers', numbers)):
        with open(path := os.path.join(parser.OUT, f'mir-edits-{name.replace(" ", "-")}.pack'), 'w', encoding='utf-8', newline='') as f:
            f.write(''.join(f'{at}\0{text}\0' for at, text in inputs))
        done = subprocess.run([parser.exe('mir-ks'), 'edits', path], capture_output=True, encoding='utf-8')
        out = done.stdout
        with open(os.path.join(parser.OUT, f'mir-edits-{name.replace(" ", "-")}.txt'), 'w', encoding='utf-8') as f:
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
    pack = parser.pack_file('mir', parser.read_all(parser.files('bench/mir/programs/prove_*.ks')))
    lines = open(parser.dump('mir-ks', pack, 'alter'), encoding='utf-8').read().splitlines()
    for kind, made, caught, follows in (line.split('\t') for line in lines if not line.startswith('not caught')):
        print(f'{kind}: {int(caught):,} of {int(made):,} found, {int(follows):,} are true all the same')
    with open(os.path.join(parser.OUT, 'mir-alter.txt'), 'w', encoding='utf-8') as out:
        out.write('\n'.join(line for line in lines if line.startswith('not caught')))


def threads(count=30):
    build()
    folder = os.path.join(parser.OUT, 'mir-new')
    path = os.path.join(folder, 'finish', 'middle.ks')
    text = parser.read(path)
    for name in ('FEWEST', 'STEP'):
        text, n = re.subn(rf'(comptime let {name}: usize = )[\d_]+', r'\g<1>1', text)
        assert n == 1
    root = os.path.relpath(os.path.join(folder, 'new.ks'), parser.ROOT).replace('\\', '/')
    large = parser.pack_file('mir-threads-large', {root: parser.read(root)})
    with open(path, 'w', encoding='utf-8', newline='') as f:
        f.write(text)
    parser.build_ks('mir-rounds', os.path.join(folder, 'new.ks'), False)
    r = random.Random(1)
    own = parser.read_all(parser.files('bench/mir/programs/*.ks'))
    wrong_ones = sorted(p for p in own if '/wrong' in p)
    names = r.sample(sorted(own.keys() - set(wrong_ones)), count) + r.sample(wrong_ones, min(count, len(wrong_ones)))
    small = parser.pack_file('mir-threads-small', {name: own[name] for name in names})
    edited = [os.path.join(parser.OUT, f'mir-edits-{name}.pack') for name in ('small', 'a-line-with-a-new-call')]
    wrong = 0
    for exe, command, pack in (('mir-rounds', 'peel', small), ('mir-rounds', 'errors', small), ('mir-rounds', 'edits', edited[0]), ('mir-ks', 'peel', large), ('mir-ks', 'edits', edited[1])):
        out = []
        for n in (1, 6):
            done = subprocess.run([parser.exe(exe), command, pack], capture_output=True, encoding='utf-8', env=os.environ | {'KS_THREADS': str(n)})
            if done.returncode:
                sys.exit(f'{exe} {command} with {n} threads ended with {done.returncode}: {done.stdout[-300:]} {done.stderr[-500:]}')
            out.append(re.sub(r'[\d.]+ ms', '', done.stdout).splitlines())
        one, six = out
        different = [(a, b) for a, b in zip(one, six) if a != b]
        bad = len(different) + abs(len(one) - len(six)) + sum(line.startswith('different') for line in six)
        wrong += bad
        print(f'{exe} {command} {os.path.basename(pack)}: {len(one):,} lines, {bad:,} different', flush=True)
        for a, b in different[:4]:
            print(f'  1: {a[:300]}\n  6: {b[:300]}')
    sys.exit(1 if wrong else 0)


if __name__ == '__main__':
    commands = {'prove': prove, 'edits': edits, 'threads': threads, 'alter': alter}
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    commands[sys.argv[1]]()
