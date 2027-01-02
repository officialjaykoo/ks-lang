"""Tasks: Pado against Rayon (scaling, fork-join) and Tokio (the rest), each pair with the same work and
the same output. Every round runs each case once with each program, and the one that goes first
alternates. With one thread both run on one P-core. The result is x-times Rust: rust time / pado time (for
HTTP: pado req/s / rust req/s), each the median over the rounds.

    python bench/tasks/run.py [--rounds 11] [--threads 6] [--skip-build] [case ...]

HTTP: the server runs on logical CPUs 0-3 with 4 threads, the load generator on 4-7 (an i3-1315U: two
P-cores with two threads each, then four E-cores).
"""

import argparse, json, os, statistics, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
HERE = os.path.join(ROOT, "bench", "tasks")
BUILD = os.path.join(HERE, "build")
RUST = os.path.join(ROOT, "bench", "target", "release")
EXE = ".exe" if os.name == "nt" else ""
PADO_PROGRAMS = ["scaling", "fork-join", "mixed", "channels", "many-tasks", "arc"]
# name, program, arguments, threads (None: --threads)
CASES = [
    ("scaling-1t", "scaling", ["5000000"], 1),
    ("scaling-2t", "scaling", ["5000000"], 2),
    ("scaling-4t", "scaling", ["10000000"], 4),
    ("scaling", "scaling", ["10000000"], None),
    ("fork-join-1t", "fork-join", ["32"], 1),
    ("fork-join", "fork-join", ["34"], None),
    ("mixed", "mixed", ["2000", "50"], None),
    ("channel-many", "channels", ["many", "4000000"], None),
    ("channel-pairs", "channels", ["pairs", "4000000"], None),
    ("tasks-start", "many-tasks", ["start", "3000000"], None),
    ("tasks-sleep", "many-tasks", ["sleep", "500000"], None),
    # Tokio's timers on Windows go with the tick of the system (up to 16 ms), those of Pado do not.
    ("tasks-nap", "many-tasks", ["nap", "2000"], None),
    ("arc-shared", "arc", ["shared", "40000000"], None),
    ("arc-own-1t", "arc", ["own", "200000000"], 1),
    ("arc-own", "arc", ["own", "400000000"], None),
]
HTTP = [("http-1c", 1, 1), ("http-64c", 64, 1), ("http-512c", 512, 1), ("http-64c-pipeline16", 64, 16)]


def build():
    os.makedirs(BUILD, exist_ok=True)
    env = dict(os.environ, RUSTFLAGS="-C target-cpu=native")
    subprocess.run([sys.executable, os.path.join(ROOT, "bench", "code", "run.py"), "build"], check=True)
    subprocess.run(["cargo", "build", "--release", "--quiet", "-p", "tasks-rust", "-p", "http-loadgen"],
                   cwd=os.path.join(ROOT, "bench"), env=env, check=True)
    pado = os.path.join(ROOT, "bench", "code", "build", "pado" + EXE)
    sources = {n: os.path.join(HERE, "pado", n.replace("-", "_") + ".pa") for n in PADO_PROGRAMS}
    sources["http"] = os.path.join(ROOT, "examples", "http", "main.pa")
    for name, source in sources.items():
        subprocess.run([pado, "build", source, "-o", os.path.join(BUILD, name + EXE)], check=True)


def environment(threads):
    return dict(os.environ, PADO_THREADS=str(threads), RAYON_NUM_THREADS=str(threads))


def timed(exe, args, threads):
    begin = time.perf_counter()
    program = subprocess.Popen([exe, *args], env=environment(threads), stdout=subprocess.PIPE)
    if threads == 1:
        # Both have more threads than the one that they compute on, so they get one CPU.
        pin(program, 0x4)
    out = program.communicate()[0]
    if program.returncode:
        raise RuntimeError(f"{exe} failed")
    return (time.perf_counter() - begin) * 1000, out.split()


def pin(process, mask):
    if os.name != "nt":
        os.sched_setaffinity(process.pid, {i for i in range(64) if mask >> i & 1})
    else:
        import ctypes
        set_mask = ctypes.WinDLL("kernel32").SetProcessAffinityMask
        set_mask.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
        if not set_mask(int(process._handle), mask):
            raise OSError("SetProcessAffinityMask failed")


def http(exe, connections, pipeline):
    # No number of workers: the Pado server uses tasks.
    server = subprocess.Popen([exe, "0"], env=environment(4), stdout=subprocess.PIPE, text=True)
    try:
        pin(server, 0x0F)
        port = server.stdout.readline().rsplit(":", 1)[1].strip()
        load = subprocess.Popen([os.path.join(RUST, "http-loadgen" + EXE), port, "/plaintext", str(connections),
                                 str(pipeline), "500", "2000"], stdout=subprocess.PIPE, text=True)
        pin(load, 0xF0)
        out = load.communicate()[0]
        if load.returncode or server.poll() is not None:
            raise RuntimeError(f"HTTP run failed with {exe}")
        return json.loads(out)
    finally:
        server.kill()
        server.wait()


def spread(values):
    return statistics.pstdev(values) / statistics.mean(values) * 100


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--rounds", type=int, default=11)
    p.add_argument("--threads", type=int, default=6)
    p.add_argument("--skip-build", action="store_true")
    p.add_argument("cases", nargs="*")
    a = p.parse_args()
    if not a.skip_build:
        build()
    wanted = lambda name: not a.cases or name in a.cases
    print(f"{'case':22}{'Pado':>12}{'Rust':>12}{'x-times Rust':>14}   sd% Pado/Rust")
    results = {}
    cases = [c for c in CASES if wanted(c[0])]
    for r in range(a.rounds):
        for name, program, args, threads in cases:
            exes = [("pado", os.path.join(BUILD, program + EXE)), ("rust", os.path.join(RUST, program + EXE))]
            outputs = []
            for lang, exe in exes if r % 2 == 0 else exes[::-1]:
                ms, out = timed(exe, args, threads or a.threads)
                results.setdefault((name, lang), []).append(ms)
                outputs.append(out)
            if outputs[0] != outputs[1]:
                raise SystemExit(f"{name}: different output: {outputs}")
    for name, *_ in cases:
        pado, rust = results[name, "pado"], results[name, "rust"]
        k, u = statistics.median(pado), statistics.median(rust)
        print(f"{name:22}{k:9.1f} ms{u:9.1f} ms{u / k:14.2f}   {spread(pado):.1f}/{spread(rust):.1f}", flush=True)
    cases = [c for c in HTTP if wanted(c[0])]
    for r in range(a.rounds):
        for name, connections, pipeline in cases:
            exes = [("pado", os.path.join(BUILD, "http" + EXE)), ("rust", os.path.join(RUST, "http" + EXE))]
            for lang, exe in exes if r % 2 == 0 else exes[::-1]:
                results.setdefault((name, lang), []).append(http(exe, connections, pipeline))
    for name, *_ in cases:
        pado, rust = results[name, "pado"], results[name, "rust"]
        rate = lambda rows: [x["req_s"] for x in rows]
        k, u = statistics.median(rate(pado)), statistics.median(rate(rust))
        late = lambda rows: statistics.median(x["p99_us"] for x in rows)
        print(f"{name:22}{k:10.0f}/s{u:10.0f}/s{k / u:14.2f}   {spread(rate(pado)):.1f}/{spread(rate(rust)):.1f}"
              f"   p99 {late(pado):.0f}/{late(rust):.0f} us")


if __name__ == "__main__":
    main()
