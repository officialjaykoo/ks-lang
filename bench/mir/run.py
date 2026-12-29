"""The MIR of `compiler/` (KS) against `crates/ks_mir` (Rust).

    python bench/mir/run.py compare     lowers all right programs in KS, puts the functions into the MIR of Rust, and runs the Rust prover
                                        on both: each access, division and `requires` has to be proven, checked or missing on both sides
                                        Then the prover of KS on each function against that of Rust on the same one, with only what the jobs of
                                        ks-mir.md that are done have (`LEVEL` in main.rs). *Missing* is what KS should prove, *early* and *extra* what Rust proves only
                                        with more or not at all, and *later* waits for a job. `mir-later.txt` has those
    python bench/mir/run.py programs    makes the programs of `programs/` with the functions of KS and with those of Rust, by way of the
                                        Rust code generation, and compares what they print
    python bench/mir/run.py alter       damages each proof of the programs `prove_*.ks` in many ways, and counts what the check of proofs finds
    python bench/mir/run.py time        milliseconds on one thread to lower those functions of `new.ks` with all of `compiler/` that KS can
                                        lower, and how often KS asks for memory. Then what is not in that: the questions about the program before, the functions
                                        that drop, and the summaries

Inputs and helpers are those of `bench/sema/run.py`, and all output goes to `bench/parser/build`. `new.ks`, `mir_text.ks` and
`rust/src/main.rs` say what the sides write. What KS cannot lower yet is *open*, with a reason. A function that KS has and Rust does not is
one that nothing uses. The summaries of functions are compared with what the passes of Rust know; `mir-summaries.txt` has what differs. `same_unit.ks` compares each function that shares its code with the one that KS makes for it alone.
"""
import os
import re
import subprocess
import sys
from collections import Counter
from concurrent.futures import ThreadPoolExecutor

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
    more = [os.path.join(HERE, p) for p in ('new.ks', 'alter.ks', 'mir_text.ks', 'same_unit.ks')] + [os.path.join(parser.HERE, 'lex', 'inputs.ks'), os.path.join(HERE, '..', 'sema', 'type_text.ks')]
    folder = parser.gather('mir-new', os.path.join(parser.ROOT, 'compiler'), more)
    bench = os.path.join(parser.ROOT, 'bench')
    with ThreadPoolExecutor() as pool:
        ks = pool.submit(parser.build_ks, 'mir-ks', os.path.join(folder, 'new.ks'), counts)
        parser.run(['cargo', 'build', '--release', '-p', 'mir-rust'], cwd=bench)
        ks.result()
    os.chdir(parser.ROOT)


def rust(*args):
    exe = os.path.join(parser.ROOT, 'bench', 'target', 'release', 'mir-rust.exe')
    done = subprocess.run([exe, *args], capture_output=True, encoding='utf-8')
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
    with open(os.path.join(parser.OUT, 'mir.txt'), 'w', encoding='utf-8') as log, open(os.path.join(parser.OUT, 'mir-summaries.txt'), 'w', encoding='utf-8') as differ, open(os.path.join(parser.OUT, 'mir-later.txt'), 'w', encoding='utf-8') as proofs:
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


def programs():
    build()
    # Those with `wrong_` have errors.
    texts = {path: text for path, text in parser.read_all(parser.files('bench/mir/programs/*.ks')).items() if '/wrong_' not in path}
    pack = parser.pack_file('mir', texts)
    text = parser.dump('mir-ks', pack, 'lower')
    folder = os.path.join(parser.OUT, 'mir-programs')
    os.makedirs(folder, exist_ok=True)
    made = dict(line.split('\t', 1) for line in rust('build', pack, text, folder).splitlines())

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
        ks, of_rust = output(os.path.join(folder, name + '.exe')), output(plain)
        return None if ks == of_rust else f'KS {ks}\n  RUST {of_rust}'

    with ThreadPoolExecutor(4) as pool:
        found = dict(zip(texts, pool.map(one, texts)))
    for path, wrong in found.items():
        print(f'{os.path.basename(path)}: {made[path] if wrong is None else wrong}')
    wrong = sum(w is not None for w in found.values())
    print(f'{len(found) - wrong} of {len(found)} programs do the same')
    sys.exit(1 if wrong else 0)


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


def alter():
    build()
    pack = parser.pack_file('mir', parser.read_all(parser.files('bench/mir/programs/prove_*.ks')))
    lines = open(parser.dump('mir-ks', pack, 'alter'), encoding='utf-8').read().splitlines()
    for kind, made, caught, follows in (line.split('\t') for line in lines if not line.startswith('not caught')):
        print(f'{kind}: {int(caught):,} of {int(made):,} found, {int(follows):,} are true all the same')
    with open(os.path.join(parser.OUT, 'mir-alter.txt'), 'w', encoding='utf-8') as out:
        out.write('\n'.join(line for line in lines if line.startswith('not caught')))


def show(c):
    return (f'{c["programs"]:,} programs, {c["fn"]:,} functions the same way, {c["open"]:,} open, {c["none"]:,} unknown; {c["goals"]:,} accesses and the like, '
            f'{c["goal"]:,} with another answer; {c["order"]:,} in another order, {c["wrong"]:,} wrong; {c["answers"]:,} answers in summaries, {c["less"]:,} say less than Rust knows and {c["more"]:,} more')


if __name__ == '__main__':
    commands = {'compare': compare, 'programs': programs, 'alter': alter, 'time': time}
    if len(sys.argv) != 2 or sys.argv[1] not in commands:
        sys.exit(__doc__)
    commands[sys.argv[1]]()
