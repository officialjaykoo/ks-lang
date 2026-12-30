"""Runs programs that check at runtime what the prover proved (KSC_CHECK_PROOFS).

    python scripts/check_proofs.py bench KSC             every bench and example, on small inputs (`tests` runs the
                                                         http example, which is a server)
    python scripts/check_proofs.py gen KSC N [SEED]      N generated programs of 12 functions each
    python scripts/check_proofs.py alias KSC             every bench and example, with and without what LLVM is told
                                                         about pointers (KSC_NO_ALIAS_FACTS): same output
    python scripts/check_proofs.py loans KSC N [SEED]    N generated programs of 40 functions about views: what
                                                         compiles runs with the malloc in memory_oracle.c
    python scripts/check_proofs.py values KSC N [SEED]   N generated programs about values and what they own, built
                                                         in three ways: the output that value_programs.py knows, one
                                                         drop for each value, and the malloc in memory_oracle.c.
                                                         What fails is made smaller, with KS_SHRINK (400) tries
    python scripts/check_proofs.py tests KSC [NAME..]    the test binaries in target/debug/deps

Prints every fact and every bounds check that was proven and turned out to be false. Each is a
hole in the prover. `tests` copies KSC over target/debug/ksc.exe, which the test binaries run, so
build them first with `cargo test -p ksc --no-run`. Tests that look at the IR fail in this mode;
only the false proofs count.
"""
import collections
import concurrent.futures
import glob
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile

import loan_programs
import value_programs

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def run(cmd, log=None, timeout=300, threads=None, facts=True, settings={}, **more):
    env = dict(os.environ, **settings)
    if not facts:
        env['KSC_NO_ALIAS_FACTS'] = '1'
    if threads:
        env['KS_THREADS'] = threads
    if log:
        env['KSC_CHECK_PROOFS'] = log
    env['NO_COLOR'] = '1'
    return subprocess.run(cmd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=env, timeout=timeout, **more)


def report(log):
    """What is in `log`, once each."""
    if not os.path.exists(log):
        return []
    return sorted(set(open(log, encoding='utf-8', errors='replace').read().splitlines()))


# --- benches and examples

BENCH_ARGS = {
    'nbody': ['1000'], 'nbody-simd': ['1000'], 'spectral-norm': ['100'], 'spectral-norm-simd': ['100'], 'fannkuch-redux': ['7'],
    'fannkuch-simd': ['7'],
    'k-nucleotide': ['bench/k-nucleotide/input_25k.fasta'], 'fasta-revcomp': ['1000'], 'fasta-revcomp-simd': ['1000'],
    'json': ['bench/json/input_1k.json', '1'], 'mandelbrot': ['200'], 'matmul': ['256'], 'par-sort': ['100000'], 'par-sort-data': ['100000', 'nearly-sorted'],
    'binary-trees': ['10'], 'graph-bfs': ['50000', '4'], 'graph-bfs-dir': ['50000', '4'], 'aliasing-kernel': ['5'], 'aliasing-kernel-prefetch': ['5'], 'thread-contention': ['200000'],
    'arc-contention': ['500000'], 'channel': ['200000'], 'struct-buffers': ['512', '100'],
    'float-reduce': ['4096', '20'], 'particles': ['4096', '10'],
}


def ppm(path, w, h):
    with open(path, 'wb') as f:
        f.write(b'P6\n%d %d\n255\n' % (w, h) + random.Random(w * 31 + h).randbytes(3 * w * h))


def bench_runs(d):
    """Each program with the arguments of its runs. Those that make a picture write `d`/out.ppm."""
    runs = [(f, [args]) for f in sorted(glob.glob('bench/*/ks/*.ks', root_dir=ROOT))
            if (args := BENCH_ARGS.get(os.path.basename(f)[:-3]))]
    images = []
    for w, h in [(1, 1), (1, 9), (9, 1), (2, 2), (3, 3), (4, 5), (5, 4), (7, 8), (16, 5), (33, 17), (64, 48)]:
        p = f'{d}/{w}x{h}.ppm'
        ppm(p, w, h)
        images += [[op, p, f'{d}/out.ppm'] for op in ('blur', 'sobel', 'contrast', 'sepia', 'grayscale')]
    return runs + [('examples/imgproc/main.ks', images), ('examples/json/main.ks', [['bench/json/input_1k.json'], ['bench/json/input_500k.json']])]


def alias(ksc):
    """Compares what programs do with and without the alias facts."""
    holes = 0
    with tempfile.TemporaryDirectory() as d:
        for f, all_args in bench_runs(d):
            seen = []
            for facts in (True, False):
                exe = f'{d}/program{facts}.exe'
                built = run([ksc, 'build', f, '-o', exe], facts=facts, cwd=ROOT)
                if built.returncode:
                    sys.exit(f'{f} does not build:\n{built.stderr}')
                outputs = []
                for args in all_args:
                    r = run([exe] + args, cwd=ROOT)
                    picture = open(f'{d}/out.ppm', 'rb').read() if f'{d}/out.ppm' in args else None
                    # Times differ from run to run.
                    outputs.append((r.returncode, re.sub(r'\d+(\.\d+)?(e-?\d+)? ?(ns|us|ms|s)\b', 'TIME', r.stdout), picture))
                seen.append(outputs)
            different = [a for a, x, y in zip(all_args, *seen) if x != y]
            holes += bool(different)
            print(f'{f}: {len(all_args)} runs, {len(different)} different', *map(str, different[:3]), sep='\n  ', flush=True)
    return holes


def bench(ksc):
    holes = 0
    with tempfile.TemporaryDirectory() as d:
        for f, all_args in bench_runs(d):
            log, exe = f'{d}/false.txt', f'{d}/program.exe'
            built = run([ksc, 'build', f, '-o', exe], log, cwd=ROOT)
            if built.returncode:
                sys.exit(f'{f} does not build:\n{built.stderr}')
            codes = [run([exe] + args, cwd=ROOT).returncode for args in all_args]
            found = report(log)
            holes += len(found)
            print(f'{f}: {len(codes)} runs, {sum(c != 0 for c in codes)} failed, {len(found)} false', *found, sep='\n  ', flush=True)
            if found:
                os.remove(log)
    return holes


# --- the test suite

def tests(ksc, names):
    shutil.copy(ksc, f'{ROOT}/target/debug/ksc.exe')
    holes = 0
    names = names or [os.path.basename(f)[:-3] for f in sorted(glob.glob('crates/ksc/tests/*.rs', root_dir=ROOT))]
    with tempfile.TemporaryDirectory() as d:
        for name in names:
            exes = glob.glob(f'{ROOT}/target/debug/deps/{name}-*.exe')
            if not exes:
                sys.exit(f'{name} is not built')
            log = f'{d}/{name}.txt'
            out = run([max(exes, key=os.path.getmtime)], log, timeout=1800, cwd=f'{ROOT}/crates/ksc').stdout
            found = report(log)
            holes += len(found)
            failed = re.findall(r'^test (\S+) \.\.\. FAILED', out, re.M)
            print(f'{name}: {len(found)} false; failed: {" ".join(failed) or "none"}', *found, sep='\n  ', flush=True)
    return holes


# --- generated programs

class Gen:
    """One function with random numbers, lists, loops and conditions.

    Each access is a statement on its own line. What the prover cannot prove gets a condition
    around it (`fix`), so that the program has no other checks left and runs to its end.
    """

    def __init__(self, seed, name):
        self.r = random.Random(seed)
        self.name = name
        self.count = 0
        self.guarded = {}
        self.tuple = False

    def fresh(self, kind):
        self.count += 1
        return f'{kind}{self.count}'

    def const(self):
        return f'{self.r.choice([0, 1, 1, 1, 2, 2, 3, 4, 5, 8])}usize'

    def len(self, env):
        return f'{self.r.choice(env["lists"])}.len()'

    def num(self, env, depth=0):
        r = self.r
        k = r.random()
        if k < 0.42 or depth > 2:
            return r.choice(env['nums'])
        if k < 0.52:
            return self.const()
        if k < 0.64:
            return self.len(env)
        a = self.num(env, depth + 1)
        if k < 0.76:
            return f'({a} + {r.choice([self.const(), self.num(env, depth + 1)])})'
        if k < 0.88:
            return f'({a} - {r.choice([self.const(), self.num(env, depth + 1)])})'
        if k < 0.93:
            return f'({a} * {r.choice([self.const(), self.num(env, depth + 1)])})'
        if k < 0.96:
            return f'({a} {r.choice(["/", "%"])} {r.choice([1, 2, 3, 4])}usize)'
        if k < 0.98:
            return f'(if {self.cond(env, 1)} {{ {a} }} else {{ {self.num(env, depth + 1)} }})'
        return f'{r.choice(env["ints"])}.wrapping_to_usize()'

    def int(self, env):
        r = self.r
        k = r.random()
        if k < 0.35:
            return r.choice(env['ints'])
        if k < 0.6:
            return f'{r.choice(env["nums"])}.wrapping_to_i64()'
        if k < 0.7:
            return str(r.choice([0, 1, 2, 5]))
        return f'({r.choice(env["ints"])} {r.choice(["+", "-", "-", "*"])} {r.choice(["1", "2", r.choice(env["ints"])])})'

    def cond(self, env, depth=0):
        r = self.r
        k = r.random()
        if depth < 2 and k < 0.24:
            return f'({self.cond(env, depth + 1)} {r.choice(["&&", "&&", "||"])} {self.cond(env, depth + 1)})'
        if k < 0.3 and env['flags']:
            return r.choice(env['flags'])
        if k < 0.34:
            return f'!({self.cond(env, depth + 1)})'
        if k < 0.46:
            return f'{self.int(env)} {r.choice(["<", "<=", ">=", ">"])} {self.int(env)}'
        if k < 0.75:
            return f'{self.num(env, 2)} {r.choice(["<", "<", "<=", "==", "!="])} {self.len(env)}'
        op = r.choice(['<', '<', '<=', '<=', '>', '>=', '==', '!='])
        return f'{self.num(env, 1)} {op} {self.num(env, 1)}'

    def about(self, env, v=None):
        """A condition that says something about an index of a list, and which."""
        r = self.r
        v = v or r.choice(env['nums'])
        xs = r.choice(env['lists'])
        k = self.const()
        n = r.choice(env['nums'])
        flip = r.choice([f'!({v} >= {xs}.len())', f'{xs}.len() > {v}', f'{v} < {xs}.len()'])
        text = r.choice([flip, flip, f'{v} + {k} < {xs}.len()', f'{v} < {xs}.len() - {k}', f'{v} <= {xs}.len() && {v} > 0usize',
                         f'{n} <= {xs}.len() && {v} < {n}', f'{v} + {n} <= {xs}.len()', f'{v} + {n} <= {xs}.len() && {n} > {k}',
                         f'{xs}.len() - {v} > {k}', f'{v} >= {k} && {v} - {k} < {xs}.len()', f'{v} * {n} + {n} <= {xs}.len() && {n} >= {k}',
                         f'{v}.wrapping_to_i64() < {xs}.len().wrapping_to_i64()', f'{xs}.len() != 0usize && {v} == {xs}.len() - 1usize'])
        return text, (v, xs, n)

    def index(self, env):
        r = self.r
        k = r.random()
        v = r.choice(env['nums'][-4:])
        if k < 0.35:
            return v
        if k < 0.55:
            return f'{v} {r.choice("+-")} {self.const()}'
        if k < 0.65:
            return f'{r.choice(env["nums"])} * {r.choice(env["nums"])} + {v}'
        return self.num(env, 1)

    def access(self, env, pad):
        id = self.count = self.count + 1
        r = self.r
        xs = r.choice(env['lists'])
        i = self.index(env)
        if env['hints'] and r.random() < 0.75:
            v, xs, n = r.choice(env['hints'][-3:])
            i = r.choice([v, v, v, f'{v} + {self.const()}', f'{v} - {self.const()}', f'{v} + {n} - {self.const()}', f'{v} * {n}', f'{v} + {n}',
                          f'{v} * {n} + {r.choice(env["nums"])}', f'{v} / 2usize', f'{xs}.len() - {v}', f'{xs}.len() - {self.const()}', f'{n} - {v}'])
        if r.random() < 0.1:
            j = r.choice([i, self.const(), self.num(env, 1)])
            return ('call', id, pad, f's = s + at({xs}, {i}, {j})', f'({i}) < {xs}.len() && ({j}) <= ({i})', None)
        if r.random() < 0.2 and not env['par']:
            # A range, and accesses in it.
            j = self.num(env, 1)
            part = self.fresh('p')
            inner = dict(env, lists=env['lists'] + [part], fixed=True, nums=list(env['nums']))
            body = self.block(inner, pad + '    ', 3)
            text = f'let {part} = {xs}[{i}..{j}]'
            fallback = f'({i}) <= ({j}) && ({j}) <= {xs}.len()'
            return ('range', id, pad, text, fallback, body)
        write = not env['fixed'] and xs in env['own'] and r.random() < 0.3
        text = f'{xs}[{i}] = 1' if write else f's = s + {xs}[{i}]'
        return ('index', id, pad, text, f'({i}) < {xs}.len()', None)

    def text_range(self, env, pad):
        """Ranges of a `Str` or a `String`, which may change between the condition and the range."""
        r = self.r
        st = 'tx' if env['par'] else r.choice(['tx', 'sg', 'sg'])
        size, k = f'{st}.byte_len()', self.const()
        v, n = r.choice(env['nums']), r.choice(env['nums'])
        i, j = r.choice([('', v), (v, ''), (n, v), (v, size), ('', f'{size} - {k}'), (k, ''), (v, f'{v} + {k}'), (self.num(env, 1), self.num(env, 1))])
        test = r.choice([f'{v} <= {size}', f'{n} <= {v} && {v} <= {size}', f'{size} >= {k}', f'!{st}.is_empty()', f'{v} < {st}.as_bytes().len()',
                         f'{size} > {k} && {v} < {size} - {k}', f'{n} <= {v}'])
        inner = pad + '    '
        out = [f'{pad}if {test} {{']
        if st == 'sg' and r.random() < 0.4:
            out.append(inner + r.choice(["sg.push('a')", 'sg.push_str(tx)', 'sg.clear()', f'sg.truncate({self.num(env, 1)})', 'sg = tx.to_string()', 'cut(&sg)', 'sg.uppercase()']))
        self.count += 2
        id, part = self.count, self.fresh('p')
        body = [('index', id - 1, inner + '    ', f's = s + {part}[..{k}].byte_len().wrapping_to_i64()', f'({k}) <= {part}.byte_len()', None)]
        if r.random() < 0.5:
            body = [f'{inner}    if {part}.byte_len() >= {k} {{'] + body + [f'{inner}    }}']
        guard = f'({i or "0usize"}) <= ({j or size}) && ({j or size}) <= {size}'
        return out + [('range', id, inner, f'let {part} = {st}[{i}..{j}]', guard, body), f'{pad}}}']

    def block(self, env, pad, size):
        out = []
        env = dict(env, nums=list(env['nums']), ints=list(env['ints']), flags=list(env['flags']), vars=list(env['vars']))
        for _ in range(self.r.randint(1, size)):
            out += self.stmt(env, pad, size - 1)
        return out

    def stmt(self, env, pad, size):
        r = self.r
        k = r.random()
        inner = pad + '    '
        if r.random() < 0.12 and size > 0:
            text, hint = self.about(env)
            env2 = dict(env, hints=env['hints'] + [hint])
            flag = self.fresh('f')
            if r.random() < 0.25:
                return [f'{pad}let {flag} = {text}', f'{pad}if {flag} {{'] + self.block(env2, inner, size) + [f'{pad}}}']
            return [f'{pad}if {text} {{'] + self.block(env2, inner, size) + [f'{pad}}}']
        if r.random() < 0.05 and size > 1 and not env['loop'] and not env['par']:
            # Rows of a grid.
            y, x, w, h = self.fresh('y'), self.fresh('x'), r.choice(env['nums']), r.choice(env['nums'])
            row = self.fresh('r')
            guard = r.choice([f'{w} != 0usize && {h} <= ys.len() / {w}', f'{w} > 0usize && {h} <= ys.len() / {w}', f'{w} <= 64usize && {h} <= 64usize && {w} * {h} <= ys.len()'])
            low = r.choice(['0usize', '0usize', '1usize'])
            env2 = dict(env, nums=env['nums'] + [row, y, x], loop=True, hints=env['hints'] + [(f'{row} + {x}', 'ys', w), (f'{y} * {w} + {x}', 'ys', w), (row, 'ys', w)])
            return [f'{pad}if {guard} {{', f'{inner}for {y} in {low}..{h} {{', f'{inner}    let {row} = {y} * {w}', f'{inner}    for {x} in {low}..{w} {{',
                    f'{inner}        if fuel == 0usize {{ break }}', f'{inner}        fuel -= 1usize'] + self.block(env2, inner + '        ', 2) \
                + [f'{inner}    }}', f'{inner}}}', f'{pad}}}']
        if r.random() < 0.05 and size > 1 and not env['par']:
            # A closure.
            g, q = self.fresh('g'), self.fresh('q')
            nums = [n for n in env['nums'] if n not in env['vars']]
            env2 = dict(env, nums=nums + [q], vars=[], own=[], lists=['ys'], flags=[], hints=[], fixed=True, par=True)
            text, hint = self.about(env2, q)
            env2['hints'] = [hint]
            return [f'{pad}let {g} = fn({q}: usize) -> i64 {{', f'{inner}var s = 0', f'{inner}if {text} {{'] + self.block(env2, inner + '    ', 2) \
                + [f'{inner}}}', f'{inner}s', f'{pad}}}', f'{pad}s = s + {g}({self.num(env, 1)})']
        if r.random() < 0.05 and size > 1 and env['own'] and not env['fixed'] and not env['par']:
            return self.capture(env, pad)
        if r.random() < 0.1:
            return self.divide(env, pad)
        if r.random() < 0.1:
            return self.text_range(env, pad)
        if k < 0.3 or size <= 0:
            return [self.access(env, pad)]
        if k < 0.4:
            v = self.fresh('n')
            out = [f'{pad}{r.choice(["let", "var"])} {v} = {self.num(env)}']
            env['nums'].append(v)
            if out[0].strip().startswith('var'):
                env['vars'].append(v)
            return out
        if k < 0.44:
            v = self.fresh('t')
            out = [f'{pad}let {v} = {self.int(env)}']
            env['ints'].append(v)
            return out
        if k < 0.48:
            v = self.fresh('f')
            out = [f'{pad}let {v} = {self.cond(env)}']
            env['flags'].append(v)
            return out
        if k < 0.57 and env['vars'] and not env['par']:
            v = r.choice(env['vars'])
            return [f'{pad}{v} {r.choice(["=", "+=", "+=", "-=", "-="])} {r.choice([self.const(), self.num(env, 1)])}']
        if k < 0.63 and env['own'] and not env['fixed']:
            xs = r.choice(env['own'])
            if self.tuple and r.random() < 0.3:
                return [pad + r.choice(['swap(&p.0, &p.1)', 'p = (List[i64].filled(b % 6usize, 1), ys.clone())', 'p.1 = p.0.clone()', 'shrink(&p.1)', 'halve(&p)'])]
            what = r.choice([f'{xs}.push(1)', f'{xs}.push(1)', f'let _ = {xs}.pop()', f'{xs}.clear()', f'{xs}.truncate({self.num(env, 1)})'])
            return [pad + what]
        if k < 0.67 and not env['loop'] and not env['par']:
            return [f'{pad}if {self.cond(env)} {{ return s }}']
        if k < 0.69 and env['loop'] and not env['par']:
            return [f'{pad}if {self.cond(env)} {{ {r.choice(["break", "continue"])} }}']
        if k < 0.81:
            out = [f'{pad}if {self.cond(env)} {{'] + self.block(env, inner, size)
            if r.random() < 0.4:
                out += [f'{pad}}} else {{'] + self.block(env, inner, size)
            return out + [f'{pad}}}']
        if k < 0.9 and not env['par']:
            v = self.fresh('i')
            xs = r.choice(env['lists'])
            env2 = dict(env, nums=env['nums'] + [v], loop=True, hints=env['hints'] + [(v, xs, v)])
            to = r.choice([f'{xs}.len()', f'{xs}.len()', f'{xs}.len() - {self.const()}', self.num(env, 1)])
            rng = f'{r.choice(["0usize", "0usize", self.num(env, 1)])}..{to}'
            return [f'{pad}for {v} in {rng} {{', f'{inner}if fuel == 0usize {{ break }}', f'{inner}fuel -= 1usize'] + self.block(env2, inner, size) + [f'{pad}}}']
        if k < 0.97 and not env['par']:
            v = self.fresh('w')
            xs = r.choice(env['lists'])
            env2 = dict(env, nums=env['nums'] + [v], vars=env['vars'] + [v], loop=True, hints=env['hints'] + [(v, xs, v)])
            cond = r.choice([f'{v} < {xs}.len()', f'{v} + {self.const()} <= {xs}.len()', f'{v} < {self.len(env)}', f'{v} < {self.num(env, 1)}', f'{v} > 0usize', self.cond(env2)])
            step = r.choice([f'{v} += 1usize', f'{v} += 1usize', f'{v} -= 1usize', f'{v} += {self.const()}', f'{v} += {self.num(env, 1)}'])
            body = self.block(env2, inner, size)
            body.insert(r.randint(0, len(body)), inner + step)
            start = r.choice(['0usize', self.num(env, 1)])
            return [f'{pad}var {v} = {start}', f'{pad}while fuel > 0usize && {cond} {{', f'{inner}fuel -= 1usize'] + body + [f'{pad}}}']
        if not env['par'] and not env['loop']:
            v = self.fresh('i')
            xs = r.choice(env['lists'])
            env2 = dict(env, nums=env['nums'] + [v], vars=[], own=[], fixed=True, par=True, hints=env['hints'] + [(v, xs, v)])
            low = r.choice(['0usize', '0usize', self.num(env, 2)])
            to = r.choice([f'{xs}.len()', self.num(env, 1)])
            return [f'{pad}if {to} < 64usize {{', f'{inner}let {v}s = par for {v} in {low}..{to} reduce(+: 0) {{', f'{inner}    var s = 0'] \
                + self.block(env2, inner + '    ', size) + [f'{inner}    s', f'{inner}}}', f'{inner}s = s + {v}s', f'{pad}}}']
        return [self.access(env, pad)]

    def divide(self, env, pad):
        """Divisions by a number of any type, and an index from it."""
        r = self.r
        ty = r.choice(['usize', 'i64', 'i64', 'u64', 'i32', 'u32', 'i16', 'u16', 'i8', 'u8'])
        d, e = self.fresh('d'), self.fresh('d')

        def value():
            x, of = r.choice([(r.choice(env['nums']), 'usize'), (r.choice(env['ints']), 'i64'), (self.num(env, 1), 'usize'), (self.int(env), 'i64')])
            return f'({x}){"" if ty == of else f".wrapping_to_{ty}()"}'

        def n(k):
            return f'{k}{ty}'

        op = r.choice(['+', '-', '*', '/', '%', '>>', '&'])
        by = r.choice([1, 2, 3, 7]) if op in '/%>>' or r.random() < 0.7 else None
        out = [f'{pad}var {d} = {value()}', f'{pad}let {e} = {d} {op} {n(by) if by else value()}']
        x = r.choice([d, d, e])
        k = r.random()
        if k < 0.25:
            out.append(f'{pad}if {d} == {n(0)} {{ {d} = {n(r.choice([1, 2, 5]))} }}')
        elif k < 0.35:
            out.append(f'{pad}while {d} > {n(r.choice([3, 100]))} {{ {d} = {d} / {n(2)} }}')
        elif k < 0.45:
            out.append(f'{pad}{d} -= {n(1)}')
        of = [ty] + [t for t in ('i64', 'u64', 'i32', 'u32', 'i8', 'u8') if t != ty]
        if r.random() < 0.4:
            to, y = r.choice(of[1:]), self.fresh('d')
            out.append(f'{pad}let {y} = {x}.wrapping_to_{to}()')
            x, ty = y, to
        test = r.choice([f'{x} != {n(0)}', f'{x} != {n(0)}', f'!({x} == {n(0)})', f'{n(0)} < {x}', f'{x} > {n(3)}', f'{x} >= {n(0)}', f'{x} < {n(5)}', f'{d} != {e}'])
        inner = pad + '    '
        self.count += 2
        whole = f'({value()} {r.choice("/%")} {x})' + ('' if ty == 'i64' else '.wrapping_to_i64()')
        i = x + ('' if ty == 'usize' else '.wrapping_to_usize()')
        xs = r.choice(env['lists'])
        low = '' if ty[0] == 'u' else f'{x} >= {n(0)} && '
        return out + [f'{pad}if {test} {{', ('divide', self.count, inner, f's = s + {whole}', f'{x} != {n(0)}', None), f'{pad}}}',
                      ('index', self.count - 1, pad, f's = s + {xs}[{i}]', f'{low}{i} < {xs}.len()', None)]

    def capture(self, env, pad, stale=False):
        """A closure over a list and a struct that change after a call. It is made again after the
        change; with `stale` the old one is called, which is an error."""
        r = self.r
        inner = pad + '    '
        xs, n = r.choice(env['own']), r.choice([1, 2, 3, 4])
        sf = self.fresh('sf')
        changes = {xs: [f'{xs}.clear()', f'let _ = {xs}.pop()', f'{xs}.truncate({n - 1}usize)', f'shrink(&{xs})', f'{xs}.push(1)',
                        f'{xs} = List[i64].filled(b % 6usize, 1)'],
                   sf: [f'bump(&{sf})', f'refill(&{sf})', f'{sf}.n += 1usize', f'{sf}.xs.clear()', f'{sf} = SF(xs: List[i64].new(), n: 3usize)']}
        of = r.choice([xs, sf])
        lst = xs if of == xs else f'{sf}.xs'
        guard = f'{lst}.len() >= {n}usize' if of == xs else f'{lst}.len() >= {n}usize && {sf}.n <= {lst}.len()'
        limit = f'{n}usize' if of == xs else r.choice([f'{n}usize', f'{sf}.n'])

        def closure(pad):
            g, q = self.fresh('g'), self.fresh('q')
            self.count += 1
            return g, [f'{pad}let {g} = fn({q}: usize) -> i64 {{', f'{pad}    var s = 0', f'{pad}    if {q} < {limit} {{',
                       ('index', self.count, pad + '        ', f's = s + {lst}[{q}]', f'{q} < {lst}.len()', None), f'{pad}    }}', f'{pad}    s', f'{pad}}}',
                       f'{pad}s = s + {g}({n - 1}usize)']

        out = [f'{pad}var {sf} = SF(xs: List[i64].filled(a % 7usize, 1), n: b % 7usize)', f'{pad}if {guard} {{']
        g, made = closure(inner)
        out += made + [f'{inner}{r.choice(changes[of])}']
        if stale:
            return out + [f'{inner}s = s + {g}({n - 1}usize)', f'{pad}}}']
        again = r.choice([guard, guard, 'true'])
        return out + [f'{inner}if {again} {{'] + closure(inner + '    ')[1] + [f'{inner}}}', f'{pad}}}']

    def make_stale(self):
        """Only a closure that is called after a change of what it captured."""
        self.body = self.capture(dict(own=['xs']), '    ', stale=True)

    def make(self):
        env = dict(nums=['a', 'b', 'c'], ints=['k'], flags=[], hints=[], vars=['c'], lists=['xs', 'ys', 'ys'], own=['xs'], fixed=False, loop=False, par=False)
        # The lists of some functions are parts of a tuple.
        self.tuple = self.r.random() < 0.3
        if self.tuple:
            env.update(lists=['p.0', 'p.1', 'ys'], own=['p.0', 'p.1'])
        self.body = []
        for _ in range(self.r.randint(4, 8)):
            self.body += self.stmt(env, '    ', 4)

    def lines(self, body, out):
        """The program, one line for each entry, with the access that is in the line."""
        for s in body:
            if isinstance(s, str):
                out.append((s, None))
                continue
            _, id, pad, text, guard, inner = s
            how = self.guarded.get(id, 0)
            if how == 2:
                continue
            open_, close = (f'if {guard} {{', '}') if how else ('{', '}')
            out.append((f'{pad}{open_}', None))
            out.append((f'{pad}    {text}', id))
            if inner is not None:
                self.lines(inner, out)
            out.append((f'{pad}{close}', None))
        return out

    def text(self):
        head = f'fn {self.name}(inout xs: List[i64], ys: List[i64], tx: Str, a: usize, b: usize, c0: usize, k: i64) -> i64 {{'
        return [(head, None), ('    var c = c0', None), ('    var s = 0', None), ('    var fuel = 60usize', None), ('    var sg = tx.to_string()', None)] \
            + ([('    var p = (xs.clone(), ys.clone())', None)] if self.tuple else []) \
            + self.lines(self.body, []) + [('    s + sg.byte_len().wrapping_to_i64()', None), ('}', None)]


AT = '''fn at(xs: List[i64], i: usize, j: usize) -> i64 requires i < xs.len() && j <= i { xs[i] + xs[j] + xs[i - j] }
type SF { xs: List[i64], n: usize }
fn shrink(inout xs: List[i64]) { xs.truncate(xs.len() / 2usize) }
fn cut(inout s: String) { s.truncate(s.byte_len() / 2usize) }
fn halve(inout p: (List[i64], List[i64])) { p.0.truncate(p.0.len() / 2usize) }
fn bump(inout s: SF) { s.n += 5usize }
fn refill(inout s: SF) { s.xs = List[i64].filled(1usize, 1) }
'''
MAIN = '''fn next(inout seed: u64) -> usize {
    seed = seed * 6364136223846793005u64 + 1442695040888963407u64
    (seed >> 33u64).to_usize()
}
fn pick(inout seed: u64) -> usize {
    let e = [0usize, 1usize, 2usize, 3usize, 4usize, 5usize, 6usize, 7usize, 8usize, 9usize, 12usize, 4294967296usize,
        9223372036854775807usize, 9223372036854775808usize, 18446744073709551613usize, 18446744073709551615usize]
    let r = next(&seed)
    if r % 4usize != 0usize { e[(r / 4usize) % 10usize] } else { e[(r / 4usize) % 16usize] }
}
'''


def main_of(names, rounds):
    calls = '\n'.join(f'''    for r in 0..{rounds} {{
        var xs = List[i64].filled(next(&seed) % 10usize, 1)
        let ys = List[i64].filled(next(&seed) % 10usize, 1)
        let tx = "abcdefghij"[checked ..next(&seed) % 10usize]
        let a = pick(&seed)
        let b = pick(&seed)
        let c = pick(&seed)
        let k = pick(&seed).wrapping_to_i64()
        t = t + {n}(&xs, ys, tx, a, b, c, k)
    }}''' for n in names)
    return f'{MAIN}fn main() {{\n    var seed = 88172645463325252u64\n    var t = 0\n{calls}\n    BlockingIo.new().println(f"{{t}}")\n}}\n'


def generate(job):
    """Makes and runs one program. Returns what it found and how many accesses were proven."""
    ksc, seed, d, keep = job
    path = f'{d}/g{seed}'
    stale = Gen(f'{seed}/stale', 'g')
    stale.make_stale()
    open(path + '-stale.ks', 'w', newline='\n').write('\n'.join(l for l, _ in stale.text()) + '\n' + AT + 'fn main() {}\n')
    if 'E0041' not in run([ksc, 'check', path + '-stale.ks'], timeout=20).stderr:
        return seed, [], f'{path}-stale.ks calls a closure after a change of what it captured, and that is no E0041', 0, 0, 0, 0
    os.remove(path + '-stale.ks')
    good = []
    dropped = 0
    for i in range(12):
        g = Gen(f'{seed}/{i}', f'g{i}')
        g.make()
        for _ in range(60):
            lines = g.text()
            open(path + '.ks', 'w', newline='\n').write('\n'.join(l for l, _ in lines) + '\n' + AT + 'fn main() {}\n')
            try:
                c = run([ksc, 'check', '--unproven', path + '.ks'], timeout=20)
            except subprocess.TimeoutExpired:
                slow = f'{path}-{i}-slow.ks'
                shutil.copy(path + '.ks', slow)
                return seed, [], f'the check of {slow} takes too long', 0, 0, 0, 0
            unproven = re.search(r'E004[68][\s\S]*?\.ks:(\d+):', c.stderr)
            if c.returncode and not (unproven and lines[int(unproven[1]) - 1][1]):
                dropped += 1
                if keep:
                    print(f'{seed}/{i} is not valid:', c.stderr[:500])
                break
            bad = {lines[int(n) - 1][1] for n in re.findall(r'\.ks:(\d+):\d+: \w+: cannot prove', c.stdout)} - {None}
            if unproven:
                bad = {lines[int(unproven[1]) - 1][1]}
            if not bad:
                good.append(g)
                break
            for id in bad:
                g.guarded[id] = g.guarded.get(id, 0) + 1
        else:
            dropped += 1
    proven = sum(1 for g in good for _, id in g.text() if id and not g.guarded.get(id))
    guarded = sum(1 for g in good for _, id in g.text() if id and g.guarded.get(id))
    source = ''.join('\n'.join(l for l, _ in g.text()) + '\n' for g in good) + AT + main_of([g.name for g in good], 1500)
    open(path + '.ks', 'w', newline='\n').write(source)
    log = path + '.txt'
    built = run([ksc, 'build', path + '.ks', '-o', path + '.exe'], log)
    problem = None
    if built.returncode:
        problem = 'does not build: ' + built.stderr[:1500]
    else:
        try:
            code = run([path + '.exe'], timeout=60, threads='1').returncode
            if code and not report(log):
                problem = f'stopped with {code}, but no proof was false'
        except subprocess.TimeoutExpired:
            problem = 'ran for too long'
    found = report(log)
    for ext in ('.exe', '.o') + (() if found or problem else ('.ks',)):
        if os.path.exists(path + ext):
            os.remove(path + ext)
    return seed, found, problem, len(good), dropped, proven, guarded


def gen(ksc, count, first):
    d = tempfile.mkdtemp(prefix='ks-proofs-')
    totals = [0] * 4
    holes = 0
    with concurrent.futures.ThreadPoolExecutor(max(1, (os.cpu_count() or 2) - 2)) as pool:
        for seed, found, problem, *numbers in pool.map(generate, [(ksc, first + i, d, count == 1) for i in range(count)]):
            totals = [a + b for a, b in zip(totals, numbers)]
            holes += len(found) + bool(problem)
            if found or problem:
                print(f'{d}/g{seed}.ks', *found, *([problem] if problem else []), sep='\n  ', flush=True)
    print(f'{count} programs, {totals[0]} functions ({totals[1]} left out), {totals[2]} accesses that are proven, {totals[3]} behind a condition; {holes} problems')
    if not holes:
        shutil.rmtree(d)
    return holes


# --- generated programs about views

def oracle(d):
    """Builds the malloc in memory_oracle.c, and value_oracle.c. Returns what `ksc build` needs to use them."""
    names = ['memory_oracle', 'value_oracle']
    for name in names:
        subprocess.run(['clang', '-O2', '-fno-builtin', '-c', f'{ROOT}/scripts/{name}.c', '-o', f'{d}/{name}.o'], check=True)
    subprocess.run(['llvm-ar', 'rcs', f'{d}/libksmem.a', *(f'{d}/{name}.o' for name in names)], check=True)
    return ['-L', d, '-l', 'ksmem']


def loan_errors(ksc, path, functions):
    """Checks the functions until those that are left compile. Returns these, the error of each of
    the others as (code, message, line in the function), and what is wrong outside of them."""
    rejected = {}
    functions = dict(functions)
    while True:
        text, starts = loan_programs.program(functions, 12)
        open(path, 'w', newline='\n').write(text)
        out = run([ksc, 'check', '--error-format=json', path], timeout=60)
        errors = [e for e in map(json.loads, (out.stdout + out.stderr).splitlines()) if e['severity'] == 'error']
        if not errors:
            return functions, rejected, f'ksc stopped with {out.returncode}: {out.stderr}' if out.returncode else None
        for e in errors:
            line = e['span']['line_start']
            start, name = max(s for s in starts if s[0] <= line) if line >= starts[0][0] else (0, None)
            if name is None:
                return {}, rejected, f'{line}: {e["message"]}'
            if functions.pop(name, None):
                rejected[name] = (e['code'], e['message'], line - start)


def loan_program(job):
    """Makes one program and runs what compiles with the memory oracle, with and without alias facts.
    Every third one also checks its proofs."""
    ksc, seed, d, flags = job
    path = f'{d}/v{seed}'
    # Every third function has a use of a view that a change has probably ended.
    made = {f'p{i}': loan_programs.Gen(f'{seed}/{i}', f'p{i}', i % 3 == 0).make() for i in range(40)}
    good, rejected, problem = loan_errors(ksc, path + '.ks', made)
    problems = [problem] if problem else []
    if good and not problem:
        outputs = []
        builds = [('facts', True, None), ('none', False, None)] + ([('checks', True, path + '.txt')] if seed % 3 == 0 else [])
        for name, facts, log in builds:
            exe = f'{path}-{name}.exe'
            built = run([ksc, 'build', path + '.ks', '-o', exe] + flags, log, facts=facts)
            if built.returncode:
                problems.append('does not build: ' + built.stderr[:1000])
                break
            r = run([exe], timeout=120, threads='2')
            outputs.append((r.returncode, r.stdout))
            if r.returncode:
                problems.append(f'{name}: stopped with {r.returncode}: {(r.stdout + r.stderr)[-400:]}')
            os.remove(exe)
        problems += report(path + '.txt')
        if len({o for _, o in outputs}) > 1:
            problems.append('the output depends on the alias facts')
    if not problems:
        os.remove(path + '.ks')
    return seed, problems, len(good), [(n, made[n], *e) for n, e in rejected.items()]


def loans(ksc, count, first):
    d = tempfile.mkdtemp(prefix='ks-loans-')
    flags = oracle(d)
    # Memory that a region keeps for the next round never faults.
    os.environ['KSC_NO_REGION_REUSE'] = '1'
    holes = good = 0
    codes = collections.Counter()
    with concurrent.futures.ThreadPoolExecutor(max(1, (os.cpu_count() or 2) - 2)) as pool:
        for seed, problems, n, rejected in pool.map(loan_program, [(ksc, first + i, d, flags) for i in range(count)]):
            good += n
            codes.update(r[2] for r in rejected)
            holes += len(problems)
            if problems:
                print(f'{d}/v{seed}.ks', *problems, sep='\n  ', flush=True)
    print(f'{count} programs: {good} functions run, rejected: {dict(codes.most_common())}; {holes} problems')
    if not holes:
        shutil.rmtree(d)
    return holes


# --- generated programs about values

# How each program is built: the options, and what is in the environment of the compiler.
VALUE_BUILDS = {'whole': ([], {'KSC_SPLIT': '0'}), 'parts': (['-g'], {'KSC_SPLIT': '300'}), 'apart': ([], {'KSC_SPLIT': '0', 'KSC_NO_IN_PLACE': '1'})}


def value_run(ksc, path, flags, build, expected):
    """What is wrong with one build: a short name of it and all of the text, or `None`. And the order of the drops."""
    options, settings = VALUE_BUILDS[build]
    exe = f'{path}-{build}.exe'
    try:
        built = run([ksc, 'build', path + '.ks', '-o', exe] + options + flags, settings=dict(settings, KSC_CACHE='0'), timeout=120)
        if built.returncode:
            code = re.search(r'E\d{4}', built.stderr)
            text = re.sub(r'\x1b\[[\d;]*m', '', built.stderr)
            errors = re.findall(r'Error: (.*)[\s\S]*?\.ks:(\d+):', text)
            return (f'rejected {code[0]}', '; '.join(f'{line}: {e}' for e, line in errors[:4])) if code else ('compiler', text[:1500]), None
        r = run([exe], timeout=20)
    except subprocess.TimeoutExpired as e:
        return ('slow', f'{e.cmd[0]} ran for too long'), None
    finally:
        if os.path.exists(exe):
            os.remove(exe)
    out, _, order = r.stdout.partition('order ')
    if r.returncode:
        return (f'stopped {r.returncode}', (r.stdout + r.stderr)[-400:]), None
    if out.split() != expected.split():
        pairs = list(zip(out.splitlines(), expected.splitlines()))
        return ('output', '; '.join(f'{i}: {a}, not {b}' for i, (a, b) in enumerate(pairs) if a != b)), None
    return None, order


def value_program(job):
    """Makes one program, builds it in each way, and makes it small if something is wrong."""
    ksc, seed, d, flags = job
    path = f'{d}/w{seed}'
    p, expected = value_programs.program(seed)
    text = p.text()
    open(path + '.ks', 'w', newline='\n', encoding='utf-8').write(text)
    wrong, orders = {}, {}
    for build in VALUE_BUILDS:
        wrong[build], orders[build] = value_run(ksc, path, flags, build, expected)
        if wrong[build] and wrong[build][0].startswith('rejected'):
            break
    problems = {b: w for b, w in wrong.items() if w}
    if not problems and len(set(orders.values())) > 1:
        problems = {'parts': ('order', f'the order of the drops depends on the build: {orders}')}
    if not problems:
        os.remove(path + '.ks')
        return seed, text.count('\n'), {}
    build, (kind, _) = next(iter(problems.items()))
    is_wrong = kind == 'output' or kind.startswith('stopped')

    def fails(q):
        try:
            open(path + '-small.ks', 'w', newline='\n', encoding='utf-8').write(q.text())
            now, order = value_run(ksc, path + '-small', flags, build, q.expected())
            if kind == 'order':
                return not now and value_run(ksc, path + '-small', flags, 'whole', q.expected())[1] != order
        except (LookupError, value_programs.TooLong, TypeError):
            return False
        return bool(now) and (now[0] == kind or is_wrong and (now[0] == 'output' or now[0].startswith('stopped')))
    small = value_programs.shrink(p, fails, SHRINK_TRIES)
    open(path + '-small.ks', 'w', newline='\n', encoding='utf-8').write(small.text() + f'// expected: {" ".join(small.expected().split())}\n')
    return seed, text.count('\n'), problems


SHRINK_TRIES = int(os.environ.get('KS_SHRINK', '400'))


def values(ksc, count, first):
    d = tempfile.mkdtemp(prefix='ks-values-')
    flags = oracle(d)
    lines = 0
    kinds = collections.Counter()
    with concurrent.futures.ThreadPoolExecutor(max(1, (os.cpu_count() or 2) - 2)) as pool:
        for seed, n, problems in pool.map(value_program, [(ksc, first + i, d, flags) for i in range(count)]):
            lines += n
            if problems:
                kinds[next(iter(problems.values()))[0]] += 1
                print(f'{d}/w{seed}-small.ks', *(f'{b}: {kind}: {text}' for b, (kind, text) in problems.items()), sep='\n  ', flush=True)
    print(f'{count} programs, {lines} lines; {sum(kinds.values())} with a problem: {dict(kinds.most_common())}')
    if not kinds:
        shutil.rmtree(d)
    return len(kinds)


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    what, ksc, *rest = sys.argv[1:]
    ksc = os.path.abspath(ksc)
    if what == 'bench':
        holes = bench(ksc)
    elif what == 'alias':
        holes = alias(ksc)
    elif what == 'loans':
        holes = loans(ksc, int(rest[0]), int(rest[1]) if len(rest) > 1 else 0)
    elif what == 'values':
        holes = values(ksc, int(rest[0]), int(rest[1]) if len(rest) > 1 else 0)
    elif what == 'tests':
        holes = tests(ksc, rest)
    else:
        holes = gen(ksc, int(rest[0]), int(rest[1]) if len(rest) > 1 else 0)
    sys.exit(bool(holes))
