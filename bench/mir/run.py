"""The MIR of `compiler/` (KS) against `crates/ks_mir` (Rust).

    python bench/mir/run.py compare     lowers all right programs in KS, puts the functions into the MIR of Rust, and runs the Rust prover
                                        on both: each access, division and `requires` has to be proven, checked or missing on both sides
                                        Then the prover of KS on each function against that of Rust on the same one, with only what the jobs of
                                        ks-mir.md that are done have (`LEVEL` in main.rs). *Missing* is what KS should prove, *early* and *extra* what Rust proves only
                                        with more or not at all, and *later* waits for a job. `mir-later.txt` has those
    python bench/mir/run.py programs    makes the programs of `programs/` with the functions of KS and with those of Rust, by way of the
                                        Rust code generation, and compares what they print. Those of KS are made with and without the facts of `alias.ks`
    python bench/mir/run.py errors      the errors that need MIR (E0046, E0048, E0058 to E0060), and the text for each check that is left
    python bench/mir/run.py bench NAME… seconds of the programs in `BENCHES` with the functions of KS and with those of Rust, on one thread
    python bench/mir/run.py speed       the same for all programs of `bench/run.ps1`, pinned, with pauses, 10 rounds each
    python bench/mir/run.py base NAME…  the same, and what the base cases of recursions are worth, in MIR and as a pass of LLVM
    python bench/mir/run.py edits       changes programs one step after the other, and compares all that comes out with what a check from the start gives: the
                                        cases of `edit_cases.py`, other small programs, and `new.ks` with all of `compiler/`
    python bench/mir/run.py threads     what 6 threads give against what 1 gives, to the byte: units, summaries, proofs and errors, also after edits. A second program
                                        starts the threads also for a few functions
    python bench/mir/run.py alter       damages each proof of the programs `prove_*.ks` in many ways, and counts what the check of proofs finds
    python bench/mir/run.py race        milliseconds for all between the check of a program and code generation, with 1 and 6 threads, each side in turns. KS also
                                        checks its proofs and finds the errors, which is in its time. Rust is `lower_and_verify`
    python bench/mir/run.py time        milliseconds on one thread to lower those functions of `new.ks` with all of `compiler/` that KS can
                                        lower, and how often KS asks for memory. Then what is not in that: the questions about the program before, the functions
                                        that drop, and the summaries

Inputs and helpers are those of `bench/sema/run.py`, and all output goes to `bench/parser/build`. `new.ks`, `mir_text.ks` and
`rust/src/main.rs` say what the sides write. What KS cannot lower yet is *open*, with a reason. A function that KS has and Rust does not is
one that nothing uses. The summaries of functions are compared with what the passes of Rust know; `mir-summaries.txt` has what differs. `compiler/mir/same_unit.ks` compares each function that shares its code with the one that KS makes for it alone.
"""
import glob
import hashlib
import os
import random
import re
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from statistics import mean, median, stdev
from time import perf_counter, sleep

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


def build(counts=False):
    os.makedirs(parser.OUT, exist_ok=True)
    more = [os.path.join(HERE, p) for p in ('new.ks', 'alter.ks', 'mir_text.ks')] + [os.path.join(parser.HERE, 'lex', 'inputs.ks'), os.path.join(HERE, '..', 'sema', 'type_text.ks')]
    folder = parser.gather('mir-new', os.path.join(parser.ROOT, 'compiler'), more)
    bench = os.path.join(parser.ROOT, 'bench')
    with ThreadPoolExecutor() as pool:
        ks = pool.submit(parser.build_ks, 'mir-ks', os.path.join(folder, 'new.ks'), counts)
        parser.run(['cargo', 'build', '--release', '-p', 'mir-rust'], cwd=bench)
        ks.result()
    os.chdir(parser.ROOT)


def rust(*args, env=None):
    exe = os.path.join(parser.ROOT, 'bench', 'target', 'release', 'mir-rust.exe')
    done = subprocess.run([exe, *args], capture_output=True, encoding='utf-8', env={**os.environ, **(env or {})})
    if done.returncode != 0:
        sys.exit(f'mir-rust {args[0]} ended with {done.returncode}: {done.stderr[-2000:]}')
    return done.stdout


def inputs_of():
    """The files of the repository, and a part of the generated programs of the jobs of sema about code."""
    s = sema()
    inputs = parser.compare_inputs(0)
    inputs['generated modules'] = parser.read_all([os.path.join(parser.OUT, 'generated', '50000', 'ks', 'main.ks')])
    for name, make in {'bodies': s.hir_programs, 'calls': s.call_programs, 'places': s.place_programs, 'loops': s.loop_programs, 'matches': s.match_programs}.items():
        inputs[name] = dict(list(make().items())[::4])
    inputs['own'] = parser.read_all(parser.files('bench/mir/programs/*.ks'))
    return inputs


def compare():
    build()
    failures, reasons, total, shared = 0, Counter(), Counter(), [0] * 4
    with open(os.path.join(parser.OUT, 'mir.txt'), 'w', encoding='utf-8') as log, open(os.path.join(parser.OUT, 'mir-summaries.txt'), 'w', encoding='utf-8') as differ, open(os.path.join(parser.OUT, 'mir-later.txt'), 'w', encoding='utf-8') as proofs, open(os.path.join(parser.OUT, 'mir-alias.txt'), 'w', encoding='utf-8') as memory, open(os.path.join(parser.OUT, 'mir-finished.txt'), 'w', encoding='utf-8') as finished:
        for name, texts in inputs_of().items():
            pack = parser.pack_file('mir', texts)
            text = parser.dump('mir-ks', pack, 'lower')
            with open(text, encoding='utf-8') as lines:
                for line in lines:
                    if line.startswith('shared '):
                        shared = [a + int(b) for a, b in zip(shared, line.split()[1:])]
            count, path = Counter(), ''
            # The functions of std are the same in each program.
            seen = set()
            for line in rust('compare', pack, text).splitlines():
                kind, _, rest = line.partition('\t')
                if line.startswith('== '):
                    path = line[3:]
                    count['programs'] += 1
                    continue
                of, _, what = rest.partition('\t')
                if of.startswith('std::') and (kind, rest) in seen:
                    continue
                seen.add((kind, rest))
                count[kind] += 1
                if kind == 'fn':
                    count['goals'] += int(what)
                elif kind == 'facts':
                    count['answers'] += int(what)
                elif kind == 'prover':
                    done, all_of = what.split()
                    # In these programs, what the prover has to find is in functions with `yes_`, and what it must not find in ones with `no_`. In ones with `half_` it finds half of them. `later_` is for a later job, and `hard_` is right, but Rust does not prove it either.
                    if path.startswith('bench/mir/programs/prove_') and ('::yes_' in of and done != all_of or '::no_' in of and done != '0' or '::half_' in of and 2 * int(done) != int(all_of)):
                        failures += 1
                        print(f'{path}\tprover\t{of}: {done} of {all_of} proven', file=log)
                    count['proven'] += int(done)
                    count['to prove'] += int(all_of)
                elif kind.startswith('later-'):
                    print(f'{path}\t{line}', file=proofs)
                elif kind == 'told':
                    pass
                elif kind == 'finished':
                    copies, kept = what.split()
                    count['copied'] += int(copies)
                    count['kept'] += int(kept)
                elif kind == 'points':
                    count['waits at'] += int(what)
                elif kind in ('left', 'copies', 'regions'):
                    print(f'{path}\t{line}', file=finished)
                elif kind in ('alias', 'untold'):
                    print(f'{path}\t{line}', file=memory)
                elif kind in ('less', 'more'):
                    print(f'{path}\t{line}', file=differ)
                elif kind == 'open':
                    reasons[what] += 1
                else:
                    failures += 1
                    print(f'{path}\t{line}', file=log)
            total += count
            late = ', '.join(f'{count[k]:,} in job {k[6:]}' for k in sorted(count) if k.startswith('later-'))
            print(f'{name}, prover: {count["proven"]:,} of {count["to prove"]:,} proven, later: {late or "none"}; ' + ', '.join(f'{count[k]:,} {k}' for k in ('missing', 'early', 'extra')) + f', {sum(n for k, n in count.items() if k.startswith("alone")):,} alone')
            print(f'{name}: {show(count)}', flush=True)
    print(f'all: {show(total)}')
    late = ', '.join(f'{total[k]:,} in job {k[6:]}' for k in sorted(total) if k.startswith('later-'))
    print(f'all, prover: {total["proven"]:,} of {total["to prove"]:,} proven, later: {late}; ' + ', '.join(f'{total[k]:,} {k}' for k in ('missing', 'early', 'extra')))
    print('open: ' + ', '.join(f'{n:,} {why}' for why, n in reasons.most_common()))
    print(f'{shared[0]:,} of {shared[1]:,} functions share the code of another instance: {shared[2]:,} instructions, and {shared[3]:,} without that')
    if failures:
        sys.exit(f'{failures:,} lines in {log.name}')


def is_same_place(ks, of_rust):
    """Where a value ends at the end of a block, KS names the block and Rust the function around it."""
    if ks == of_rust:
        return True
    (a, b) = (line.split('\t') for line in (ks, of_rust))
    if a[1:] != b[1:] or not a[1].startswith(('the end of ', 'a `Mutex` or `RwLock` may still')):
        return False
    (_, m, start, end, code), (_, n, first, last, other) = a[0].split(), b[0].split()
    return (m, code) == (n, other) and int(first) <= int(start) and int(end) <= int(last)


def errors():
    """Those that need MIR, with places, order and hints, and what is said about checks that are left."""
    build()
    inputs = inputs_of()

    def both(name):
        pack = parser.pack_file(f'mir-errors-{name.replace(" ", "-")}', inputs[name])
        with ThreadPoolExecutor(2) as pool:
            ks = pool.submit(subprocess.run, [parser.exe('mir-ks'), 'errors', pack], capture_output=True, encoding='utf-8')
            of_rust = rust('errors', pack)
            done = ks.result()
        if done.returncode:
            sys.exit(f'{name}: {done.stdout[-300:]} {done.stderr[-500:]}')
        return [{path: rest.splitlines() for path, _, rest in (part.partition('\n') for part in text.split('== ')[1:])} for text in (done.stdout, of_rust)]

    total = Counter()
    with ThreadPoolExecutor(3) as pool, open(os.path.join(parser.OUT, 'mir-errors.txt'), 'w', encoding='utf-8') as log:
        for name, (a, b) in zip(inputs, pool.map(both, inputs)):
            count = Counter(programs=len(b))
            for path in b.keys() | a.keys():
                x, y = a.get(path, ['no program']), b.get(path, ['no program'])
                # Instances of a function can come in another order.
                x, y = ([sorted({line for line in of if line.startswith('access')}), [line for line in of if not line.startswith('access')]] for of in (x, y))
                count['accesses'] += len(y[0])
                count['errors'] += len(y[1])
                if len(x[1]) == len(y[1]) and all(map(is_same_place, x[1], y[1])):
                    y[1] = x[1]
                count['differ'] += x != y
                for i in (0, 1):
                    if x[i] != y[i]:
                        print(f'{path}\n' + '\n'.join([f'  KS   {line}' for line in x[i] if i or line not in y[i]] + [f'  RUST {line}' for line in y[i] if i or line not in x[i]]), file=log)
            total += count
            print(f'{name}: {count["programs"]:,} programs, {count["accesses"]:,} unproven accesses and {count["errors"]:,} errors; {count["differ"]:,} programs differ', flush=True)
    print(f'all: {total["programs"]:,} programs, {total["accesses"]:,} unproven accesses and {total["errors"]:,} errors; {total["differ"]:,} programs differ')
    sys.exit(1 if total['differ'] else 0)


def programs():
    build()
    # Those with `wrong_` have errors.
    texts = {path: text for path, text in parser.read_all(parser.files('bench/mir/programs/*.ks')).items() if '/wrong_' not in path}
    pack = parser.pack_file('mir', texts)
    text = parser.dump('mir-ks', pack, 'peel')
    folder = os.path.join(parser.OUT, 'mir-programs')
    # Once more without what LLVM hears about memory: a program that then does something else relies on a wrong fact.
    untold = os.path.join(parser.OUT, 'mir-programs-untold')
    os.makedirs(folder, exist_ok=True)
    os.makedirs(untold, exist_ok=True)
    with ThreadPoolExecutor(2) as pool:
        other = pool.submit(rust, 'build', pack, text, untold, env={'KSC_NO_ALIAS_FACTS': '1'})
        made = dict(line.split('\t', 1) for line in rust('build', pack, text, folder).splitlines())
        other.result()

    def output(exe):
        done = subprocess.run([exe], capture_output=True, encoding='utf-8', timeout=60)
        # A stop says where: the path is that of the compiler that was started.
        return done.returncode, done.stdout, done.stderr

    def one(path):
        name = path.replace('/', '-').replace('.', '-')
        plain = os.path.join(folder, name + '-rust.exe')
        parser.run([parser.KSC, 'build', path, '-o', plain])
        if made[path].startswith('wrong'):
            return made[path]
        ks, without, of_rust = output(os.path.join(folder, name + '.exe')), output(os.path.join(untold, name + '.exe')), output(plain)
        return None if ks == of_rust == without else f'KS {ks}\n  WITHOUT FACTS {without}\n  RUST {of_rust}'

    with ThreadPoolExecutor(4) as pool:
        found = dict(zip(texts, pool.map(one, texts)))
    for path, wrong in found.items():
        print(f'{os.path.basename(path)}: {made[path] if wrong is None else wrong}')
    wrong = sum(w is not None for w in found.values())
    print(f'{len(found) - wrong} of {len(found)} programs do the same')
    sys.exit(1 if wrong else 0)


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


# Functions of KS and those of Rust. `base` also shows what the base cases of recursions are worth: of KS without the pass of LLVM, of that
# pass alone, and none.
WAYS = {'KS': 'peel', 'Rust': None}
BASE_WAYS = {**WAYS, 'KS without the pass': 'peel', 'KS with only the pass': 'lower', 'KS with neither': 'lower'}


def make_benches(names, ways):
    """The folder with the programs of each way."""
    build()
    pack = parser.pack_file('mir-bench', parser.read_all(sorted({BENCHES[n][0] for n in names})))
    texts = {}
    for mode in {mode for mode in ways.values() if mode}:
        texts[mode] = os.path.join(parser.OUT, f'mir-bench-{mode}.dump')
        os.replace(parser.dump('mir-ks', pack, mode), texts[mode])

    def make(way):
        folder = os.path.join(parser.OUT, 'mir-bench-' + way.lower().replace(' ', '-'))
        os.makedirs(folder, exist_ok=True)
        env = {'KSC_NO_BASE_CASES': '1'} if way.endswith(('without the pass', 'neither')) else None
        for line in (rust('build', pack, texts[ways[way]], folder, env=env) if ways[way] else rust('plain', pack, folder)).splitlines():
            if 'wrong' in line or 'open' in line:
                sys.exit(line)
        return folder

    with ThreadPoolExecutor(3) as pool:
        return dict(zip(ways, pool.map(make, ways)))


def exe_of(path):
    return path.replace('/', '-').replace('.', '-') + '.exe'


def bench(names, rounds=7, ways=WAYS):
    folders = make_benches(names, ways)
    env = {**os.environ, 'KS_THREADS': '1'}
    for name in names:
        path, args = BENCHES[name]
        exe = exe_of(path)
        times, outputs = {way: [] for way in ways}, set()
        for i in range(rounds + 1):
            for way in list(ways) if i % 2 else reversed(list(ways)):
                start = perf_counter()
                done = subprocess.run([os.path.join(folders[way], exe), *args], capture_output=True, env=env, check=True)
                # The first round only warms up.
                if i:
                    times[way].append(perf_counter() - start)
                outputs.add(done.stdout)
        of_rust = median(times['Rust'])
        spread = {way: stdev(t) / mean(t) for way, t in times.items()}
        print(f'{name}: ' + '; '.join(f'{way} {median(t):.3f} s (best {min(t):.3f}, sigma {spread[way]:.1%})' + ('' if way == 'Rust' else f' {of_rust / median(t):.3f} x Rust') for way, t in times.items())
              + (', noisy' if max(spread.values()) > 0.05 else '') + ('' if len(outputs) == 1 else ', ANOTHER OUTPUT'), flush=True)


def time():
    build(True)
    path = 'bench/parser/build/mir-new/new.ks'
    pack = parser.pack_file('mir-time', parser.read_all([path]))
    text = parser.dump('mir-ks', pack, 'lower')
    ks = subprocess.run([parser.exe('mir-ks'), 'time', path], capture_output=True, encoding='utf-8', check=True).stdout.splitlines()
    counts = subprocess.run([parser.exe('mir-ks-count'), 'time', path], capture_output=True, encoding='utf-8', check=True).stdout.splitlines()
    of_rust = rust('time', path, text).splitlines()
    a, b = (min(float(line.split('\t')[0]) for line in lines[:7]) for lines in (ks, of_rust))
    print(f'KS {a:.2f} ms ({ks[7]}), Rust {b:.2f} ms ({of_rust[7]}): {b / a:.2f} x Rust')
    print(ks[8])
    print(ks[9])
    # The prover: only functions of which both decide the same goals.
    units = [line.split('\t')[0][5:] for line in open(text, encoding='utf-8') if line.startswith('does ')]
    of_ks = {name: line.split('\t') for name, line in zip(units, ks[10:], strict=True)}
    of_rust = {name: float(ms) for name, ms in (line.rsplit('\t', 1) for line in of_rust[8:])}
    later = {line.split('\t')[1] for line in rust('compare', pack, text).splitlines() if line.split('\t')[0].startswith(('later', 'missing', 'early', 'extra', 'alone'))}
    of_ks = {name: (float(ms), int(goals), float(check)) for name, (ms, goals, check) in of_ks.items() if name in of_rust}
    both = [name for name in of_ks if name not in later]
    a, b = sum(of_ks[n][0] for n in both), sum(of_rust[n] for n in both)
    print(f'prover: KS {a:.2f} ms, Rust {b:.2f} ms: {b / a:.2f} x Rust, for {len(both):,} functions with {sum(of_ks[n][1] for n in both):,} goals')
    c = sum(of_ks[n][2] for n in both)
    print(f'with the check of proofs: KS {a + c:.2f} ms, {b / (a + c):.2f} x Rust without its own; the check is {c / a:.0%} of the rest')
    rest = [n for n in of_ks if n in later]
    print(f'left out: {len(rest)} functions with goals of later jobs, KS {sum(of_ks[n][0] for n in rest):.2f} ms, Rust without these jobs {sum(of_rust[n] for n in rest):.2f} ms; {len(units) - len(of_ks)} that Rust does not have')
    print('longest: ' + ', '.join(f'{n} {of_ks[n][0]:.2f} and {of_rust[n]:.2f}' for n in sorted(both, key=lambda n: -of_ks[n][0])[:12]))
    print('requests for memory in each round: ' + ', '.join(line.split('\t')[1] for line in counts[:7]))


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


SHAPES = ('fib', 'hanoi', 'tree-build', 'tree-sum', 'tree-depth', 'tree-collect', 'tree-four', 'tree-term')


def speed(warm=3, rounds=10, more=(('spectral-norm', 30), ('json', 30)), pause=15):
    """All benchmarks as in `bench/run.ps1`: on the first fast core, in turns, with a pause to cool in front of each."""
    import ctypes
    names = [n for n in BENCHES if n not in SHAPES]
    counts = {n: dict(more).get(n, rounds) for n in names}
    folders = make_benches(names, WAYS)
    print(f'{len(names)} benchmarks, {sum((warm + n) * 2 for n in counts.values())} runs, {sum(counts.values()) * 2} of them measured', flush=True)
    kernel = ctypes.windll.kernel32
    kernel.GetCurrentProcess.restype = ctypes.c_void_p
    assert kernel.SetProcessAffinityMask(ctypes.c_void_p(kernel.GetCurrentProcess()), ctypes.c_size_t(3))
    env = {**os.environ, 'KS_THREADS': '1'}
    for name in names:
        sleep(pause)
        path, args = BENCHES[name]
        times, outputs = {way: [] for way in WAYS}, {}
        for i in range(warm + counts[name]):
            for way in list(WAYS) if i % 2 else reversed(list(WAYS)):
                command = [os.path.join(folders[way], exe_of(path)), *args]
                if i == 0:
                    outputs[way] = hashlib.sha256(subprocess.run(command, capture_output=True, env=env, check=True).stdout).hexdigest()
                    continue
                start = perf_counter()
                subprocess.run(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, env=env, check=True)
                if i >= warm:
                    times[way].append(perf_counter() - start)
        ks, of_rust = times['KS'], times['Rust']
        spread = [stdev(t) / mean(t) for t in (ks, of_rust)]
        print(f'{name}: {median(of_rust) / median(ks):.3f} x Rust, best {min(of_rust) / min(ks):.3f}; KS {median(ks):.3f} s, Rust {median(of_rust):.3f} s, sigma {spread[0]:.1%} and {spread[1]:.1%}, {len(ks)} rounds'
              + (', noisy' if max(spread) > 0.05 else '') + ('' if len(set(outputs.values())) == 1 else ', ANOTHER OUTPUT'), flush=True)


PARTS = ('drop functions', 'types', 'lowering', 'summaries', 'proofs and copies', 'errors and waits')


def race(turns=3):
    build(True)
    for path in ('bench/parser/build/generated/50000/ks/main.ks', 'bench/parser/build/mir-new/new.ks'):
        times = {(side, n): [] for n in (1, 6) for side in ('Rust', 'KS')}
        # In turns, so that all of them have the same machine.
        for _ in range(turns):
            for side, n in times:
                out = rust('stage', path, str(n)) if side == 'Rust' else subprocess.run([parser.exe('mir-ks'), 'stage', path], capture_output=True, encoding='utf-8', check=True, env=os.environ | {'KS_THREADS': str(n)}).stdout
                times[side, n] += [list(map(float, line.split())) for line in out.splitlines()]
        middles = {key: [median(column) for column in zip(*rows)] for key, rows in times.items()}
        print(path)
        for n in (1, 6):
            a, b = middles['KS', n], middles['Rust', n]
            noise = {side: stdev(row[-1] for row in times[side, n]) / mean(row[-1] for row in times[side, n]) for side in ('KS', 'Rust')}
            print(f'  {n} threads: KS {a[-1]:.1f} ms (sigma {noise["KS"]:.0%}), Rust {b[-1]:.1f} ms (sigma {noise["Rust"]:.0%}), {b[-1] / a[-1]:.2f} x Rust; {b[0]:.1f} ms without its verifier, {b[0] / a[-1]:.2f} x Rust')
        for i, what in enumerate(PARTS):
            one, six = middles['KS', 1][2 * i], middles['KS', 6][2 * i]
            print(f'  {what}: {one:.1f} and {six:.1f} ms, {one / max(six, 1e-9):.2f} times as fast')
        for n in (1, 6):
            out = subprocess.run([parser.exe('mir-ks-count'), 'stage', path], capture_output=True, encoding='utf-8', check=True, env=os.environ | {'KS_THREADS': str(n)}).stdout.splitlines()[-1].split()
            print(f'  requests for memory with {n} threads: ' + ', '.join(f'{what} {int(out[2 * i + 1]):,}' for i, what in enumerate(PARTS)))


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


def show(c):
    return (f'{c["programs"]:,} programs, {c["fn"]:,} functions the same way, {c["open"]:,} open, {c["none"]:,} unknown; {c["goals"]:,} accesses and the like, '
            f'{c["goal"]:,} with another answer; {c["order"]:,} in another order, {c["wrong"]:,} wrong; {c["answers"]:,} answers in summaries, {c["less"]:,} say less than Rust knows and {c["more"]:,} more; '
            f'{c["told"]:,} facts about memory in both, {c["untold"]:,} only in Rust and {c["alias"]:,} only in KS; '
            f'{c["copied"]:,} loops have a copy and {c["kept"]:,} regions stay, {c["copies"]:,} and {c["regions"]:,} functions with others in Rust, {c["left"]:,} accesses with another check; {c["points"]:,} functions wait in {c["waits at"]:,} places')


if __name__ == '__main__':
    commands = {'compare': compare, 'programs': programs, 'errors': errors, 'alter': alter, 'edits': edits, 'threads': threads, 'race': race, 'speed': speed, 'time': time}
    if len(sys.argv) > 2 and sys.argv[1] in ('bench', 'base') and all(n in BENCHES for n in sys.argv[2:]):
        bench(sys.argv[2:], ways=BASE_WAYS if sys.argv[1] == 'base' else WAYS)
        sys.exit()
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    commands[sys.argv[1]]()
