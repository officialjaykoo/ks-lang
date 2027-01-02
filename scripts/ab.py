"""A/B of two builds of the same program, or of `pado check`, on one core.

    python scripts/ab.py bench OLD NEW [NAME[=ROUNDS]..]   the benches that `ir_diff.py build` left in OLD and NEW
    python scripts/ab.py run ROUNDS OLD_EXE NEW_EXE ARG..  any program
    python scripts/ab.py check OLD_PADO OLD_TREE NEW_PADO NEW_TREE [ROUNDS]

The order changes each round. A ratio above 1 means that the new one is faster. `check` prints the
shortest time without and with `--emit-mir`, which also runs the prover and the verifier. Make an old
tree with `git archive REV bench examples | tar x -C DIR`.
"""
import ctypes
import os
import subprocess
import sys
import time
from ctypes import wintypes

CORE = 0x4
HIGH_PRIORITY = 0x80
BENCHES = {
    'fannkuch-redux': (['10'], 16), 'fasta-revcomp': (['5000000'], 16), 'float-reduce': (['131072', '4000', '1'], 16),
    'graph-bfs': (['200000', '16'], 14), 'matmul': (['1024', '1'], 12), 'par-sort': (['10000000'], 12),
    'particles': (['1000000', '60'], 14), 'spectral-norm': (['3000', '1'], 12),
}
CHECKED = ['bench/graph-bfs/pado/graph_bfs.pa', 'examples/imgproc/main.pa', 'examples/json/main.pa', 'bench/json/pado/json.pa',
           'bench/par-sort/pado/par_sort.pa', 'bench/struct-buffers/pado/struct_buffers.pa', 'bench/nbody/pado/nbody.pa',
           'bench/fasta-revcomp/pado/fasta_revcomp.pa']

kernel32 = ctypes.WinDLL('kernel32')
kernel32.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
kernel32.SetProcessAffinityMask.argtypes = [wintypes.HANDLE, ctypes.c_size_t]


def timed(cmd, cwd=None):
    """Wall and user time in seconds."""
    start = time.perf_counter()
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, creationflags=HIGH_PRIORITY, cwd=cwd)
    kernel32.SetProcessAffinityMask(int(p._handle), CORE)
    p.wait()
    wall = time.perf_counter() - start
    if p.returncode:
        sys.exit(f'{cmd} failed with {p.returncode}')
    t = [wintypes.FILETIME() for _ in range(4)]
    kernel32.GetProcessTimes(int(p._handle), *[ctypes.byref(x) for x in t])
    return wall, ((t[3].dwHighDateTime << 32) + t[3].dwLowDateTime) / 1e7


def compare(name, old, new, rounds):
    outputs = [subprocess.run(c, capture_output=True) for c in (old, new)]
    if any(o.returncode for o in outputs) or outputs[0].stdout != outputs[1].stdout:
        print(f'{name}: DIFFERENT OUTPUT')
    times = ([], [])
    for r in range(rounds):
        for v in (0, 1) if r % 2 else (1, 0):
            times[v].append(timed((old, new)[v]))
    for i, what in enumerate(('wall', 'user')):
        o, n = [sorted(t[i] for t in ts) for ts in times]
        at = {'min': 0, 'q1': rounds // 4, 'med': rounds // 2}
        print(f'{name} {what}: ' + ' | '.join(f'{k} {o[j]:.3f} {n[j]:.3f} ratio {o[j] / n[j] if n[j] else 1:.4f}' for k, j in at.items()), flush=True)


def check(old, old_tree, new, new_tree, rounds):
    sides = [(os.path.abspath(old), old_tree), (os.path.abspath(new), new_tree)]
    for f in CHECKED:
        out = []
        for flags in ([], ['--emit-mir']):
            best = [9.0, 9.0]
            for r in range(rounds):
                for v in (0, 1) if r % 2 else (1, 0):
                    pado, tree = sides[v]
                    best[v] = min(best[v], timed([pado, 'check', f] + flags, tree)[0])
            out.append(f'{" ".join(["check"] + flags)} old {best[0] * 1e3:.1f} new {best[1] * 1e3:.1f} ms')
        print(f'{f}: ' + ' | '.join(out), flush=True)


if __name__ == '__main__':
    os.environ['PADO_THREADS'] = '1'
    match sys.argv[1:]:
        case ['bench', old, new, *names]:
            for spec in names or BENCHES:
                name, _, rounds = spec.partition('=')
                args, default = BENCHES[name]
                compare(name, *[[f'{d}/{name}.exe'] + args for d in (old, new)], int(rounds or default))
        case ['run', rounds, old, new, *args]:
            compare(os.path.basename(new), [old] + args, [new] + args, int(rounds))
        case ['check', old, old_tree, new, new_tree, *rounds]:
            check(old, old_tree, new, new_tree, int(rounds[0]) if rounds else 50)
        case _:
            sys.exit(__doc__)
