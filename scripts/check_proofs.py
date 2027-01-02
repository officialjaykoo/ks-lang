"""Generated programs that show a mistake of the compiler when they run.

    python scripts/check_proofs.py loans PADO N [SEED]    N programs of 40 functions about views: what
                                                         compiles runs with the malloc in memory_oracle.c
    python scripts/check_proofs.py values PADO N [SEED]   N programs about values and what they own, built
                                                         in three ways: the output that value_programs.py knows, one
                                                         drop for each value, and the malloc in memory_oracle.c.
                                                         What fails is made smaller, with PADO_SHRINK (400) tries
"""
import collections
import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile

import loan_programs
import value_programs

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def run(cmd, timeout=300, settings={}):
    env = dict(os.environ, **settings, NO_COLOR='1')
    return subprocess.run(cmd, capture_output=True, text=True, encoding='utf-8', errors='replace', env=env, timeout=timeout)


# --- generated programs about views

def oracle(d):
    """Builds the malloc in memory_oracle.c, and value_oracle.c. Returns what `pado build` needs to use them."""
    names = ['memory_oracle', 'value_oracle']
    for name in names:
        subprocess.run(['clang', '-O2', '-fno-builtin', '-c', f'{ROOT}/scripts/{name}.c', '-o', f'{d}/{name}.o'], check=True)
    subprocess.run(['llvm-ar', 'rcs', f'{d}/libksmem.a', *(f'{d}/{name}.o' for name in names)], check=True)
    return ['-L', d, '-l', 'ksmem']


def loan_errors(pado, path, functions):
    """Checks the functions until those that are left compile. Returns these, the error of each of
    the others as (code, message, line in the function), and what is wrong outside of them."""
    rejected = {}
    functions = dict(functions)
    while True:
        text, starts = loan_programs.program(functions, 12)
        open(path, 'w', newline='\n').write(text)
        out = run([pado, 'check', '--error-format=json', path], timeout=60)
        errors = [e for e in map(json.loads, (out.stdout + out.stderr).splitlines()) if e['severity'] == 'error']
        if not errors:
            return functions, rejected, f'pado stopped with {out.returncode}: {out.stderr}' if out.returncode else None
        for e in errors:
            line = e['span']['line_start']
            start, name = max(s for s in starts if s[0] <= line) if line >= starts[0][0] else (0, None)
            if name is None:
                return {}, rejected, f'{line}: {e["message"]}'
            if functions.pop(name, None):
                rejected[name] = (e['code'], e['message'], line - start)


def loan_program(job):
    """Makes one program and runs what compiles with the memory oracle."""
    pado, seed, d, flags = job
    path = f'{d}/v{seed}'
    # Every third function has a use of a view that a change has probably ended.
    made = {f'p{i}': loan_programs.Gen(f'{seed}/{i}', f'p{i}', i % 3 == 0).make() for i in range(40)}
    good, rejected, problem = loan_errors(pado, path + '.pa', made)
    problems = [problem] if problem else []
    if good and not problem:
        exe = f'{path}.exe'
        built = run([pado, 'build', path + '.pa', '-o', exe] + flags)
        if built.returncode:
            problems.append('does not build: ' + built.stderr[:1000])
        else:
            r = run([exe], timeout=120, settings={'PADO_THREADS': '2'})
            if r.returncode:
                problems.append(f'stopped with {r.returncode}: {(r.stdout + r.stderr)[-400:]}')
            os.remove(exe)
    if not problems:
        os.remove(path + '.pa')
    return seed, problems, len(good), [(n, made[n], *e) for n, e in rejected.items()]


def loans(pado, count, first):
    d = tempfile.mkdtemp(prefix='pado-loans-')
    flags = oracle(d)
    holes = good = 0
    codes = collections.Counter()
    with concurrent.futures.ThreadPoolExecutor(max(1, (os.cpu_count() or 2) - 2)) as pool:
        for seed, problems, n, rejected in pool.map(loan_program, [(pado, first + i, d, flags) for i in range(count)]):
            good += n
            codes.update(r[2] for r in rejected)
            holes += len(problems)
            if problems:
                print(f'{d}/v{seed}.pa', *problems, sep='\n  ', flush=True)
    print(f'{count} programs: {good} functions run, rejected: {dict(codes.most_common())}; {holes} problems')
    if not holes:
        shutil.rmtree(d)
    return holes


# --- generated programs about values

# How each program is built: the options, and what is in the environment of the compiler.
VALUE_BUILDS = {'whole': ([], {'PADO_SPLIT': '0'}), 'parts': (['-g'], {'PADO_SPLIT': '300'}), 'apart': ([], {'PADO_SPLIT': '0', 'PADO_NO_IN_PLACE': '1'})}


def value_run(pado, path, flags, build, expected):
    """What is wrong with one build: a short name of it and all of the text, or `None`. And the order of the drops."""
    options, settings = VALUE_BUILDS[build]
    exe = f'{path}-{build}.exe'
    try:
        built = run([pado, 'build', path + '.pa', '-o', exe] + options + flags, settings=dict(settings, PADO_CACHE='0'), timeout=120)
        if built.returncode:
            code = re.search(r'E\d{4}', built.stderr)
            text = re.sub(r'\x1b\[[\d;]*m', '', built.stderr)
            errors = re.findall(r'Error: (.*)[\s\S]*?\.pa:(\d+):', text)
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
    pado, seed, d, flags = job
    path = f'{d}/w{seed}'
    p, expected = value_programs.program(seed)
    text = p.text()
    open(path + '.pa', 'w', newline='\n', encoding='utf-8').write(text)
    wrong, orders = {}, {}
    for build in VALUE_BUILDS:
        wrong[build], orders[build] = value_run(pado, path, flags, build, expected)
        if wrong[build] and wrong[build][0].startswith('rejected'):
            break
    problems = {b: w for b, w in wrong.items() if w}
    if not problems and len(set(orders.values())) > 1:
        problems = {'parts': ('order', f'the order of the drops depends on the build: {orders}')}
    if not problems:
        os.remove(path + '.pa')
        return seed, text.count('\n'), {}
    build, (kind, _) = next(iter(problems.items()))
    is_wrong = kind == 'output' or kind.startswith('stopped')

    def fails(q):
        try:
            open(path + '_small.pa', 'w', newline='\n', encoding='utf-8').write(q.text())
            now, order = value_run(pado, path + '_small', flags, build, q.expected())
            if kind == 'order':
                return not now and value_run(pado, path + '_small', flags, 'whole', q.expected())[1] != order
        except (LookupError, value_programs.TooLong, TypeError):
            return False
        return bool(now) and (now[0] == kind or is_wrong and (now[0] == 'output' or now[0].startswith('stopped')))
    small = value_programs.shrink(p, fails, SHRINK_TRIES)
    open(path + '_small.pa', 'w', newline='\n', encoding='utf-8').write(small.text() + f'// expected: {" ".join(small.expected().split())}\n')
    return seed, text.count('\n'), problems


SHRINK_TRIES = int(os.environ.get('PADO_SHRINK', '400'))


def values(pado, count, first):
    d = tempfile.mkdtemp(prefix='pado-values-')
    flags = oracle(d)
    lines = 0
    kinds = collections.Counter()
    with concurrent.futures.ThreadPoolExecutor(max(1, (os.cpu_count() or 2) - 2)) as pool:
        for seed, n, problems in pool.map(value_program, [(pado, first + i, d, flags) for i in range(count)]):
            lines += n
            if problems:
                kinds[next(iter(problems.values()))[0]] += 1
                print(f'{d}/w{seed}_small.pa', *(f'{b}: {kind}: {text}' for b, (kind, text) in problems.items()), sep='\n  ', flush=True)
    print(f'{count} programs, {lines} lines; {sum(kinds.values())} with a problem: {dict(kinds.most_common())}')
    if not kinds:
        shutil.rmtree(d)
    return len(kinds)


if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    if len(sys.argv) < 4 or sys.argv[1] not in ('loans', 'values'):
        sys.exit(__doc__)
    what, pado, *rest = sys.argv[1:]
    make = loans if what == 'loans' else values
    holes = make(os.path.abspath(pado), int(rest[0]), int(rest[1]) if len(rest) > 1 else 0)
    sys.exit(bool(holes))
