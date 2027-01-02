"""Which functions of the benches and examples get other optimized IR from another compiler.

    python scripts/ir_diff.py build PADO OUT [TREE]   builds all into OUT, with IR; TREE has bench/ and examples/
    python scripts/ir_diff.py diff OUT0 OUT1         lists the functions that differ, without value and metadata numbers
"""
import glob
import os
import re
import subprocess
import sys


def build(pado, out, tree):
    pado, out = os.path.abspath(pado), os.path.abspath(out)
    os.makedirs(out, exist_ok=True)
    failed = 0
    for f in sorted(glob.glob('bench/*/pado/*.pa', root_dir=tree) + glob.glob('examples/*/main.pa', root_dir=tree)):
        name = os.path.basename(f)[:-3]
        if name == 'parse':
            continue  # needs `examples/http/http.pa` next to it
        if name == 'main':
            name = 'examples_' + os.path.basename(os.path.dirname(f))
        r = subprocess.run([pado, 'build', f, '-o', f'{out}/{name}.exe', '--emit-llvm'], capture_output=True, text=True, encoding='utf-8', cwd=tree)
        if r.returncode:
            failed += 1
            print(f'{f} does not build:\n{r.stderr}')
    return failed


def functions(path):
    out = {}
    text = open(path, encoding='utf-8').read()
    for m in re.finditer(r'^define[^\n]*@("[^"]+"|[\w.$]+)\(.*?^}', text, re.S | re.M):
        ids = {}
        t = re.sub(r'![0-9]+', '!N', m[0])
        t = re.sub(r'#[0-9]+', '#N', t)
        t = re.sub(r'%[\w.]+|^[\w.]+:', lambda x: ids.setdefault(x[0].strip('%:'), f'v{len(ids)}'), t, flags=re.M)
        out[m[1]] = re.sub(r' +', ' ', re.sub(r'; preds.*', '', t))
    return out


def diff(old, new):
    for f in sorted(glob.glob(f'{old}/*.ll')):
        other = f'{new}/{os.path.basename(f)}'
        if not os.path.exists(other):
            print(f'{os.path.basename(f)}: only in {old}')
            continue
        a, b = functions(f), functions(other)
        names = [k for k in sorted(a.keys() | b.keys()) if a.get(k) != b.get(k)]
        print(f'{os.path.basename(f)}: {len(names)} differ', *names[:14])


if __name__ == '__main__':
    match sys.argv[1:]:
        case ['build', pado, out, *tree]:
            sys.exit(bool(build(pado, out, tree[0] if tree else '.')))
        case ['diff', old, new]:
            diff(old, new)
        case _:
            sys.exit(__doc__)
