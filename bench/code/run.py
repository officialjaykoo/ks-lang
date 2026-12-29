"""Compares the compiler in KS with the one in Rust by what the programs do that they make.

    python bench/code/run.py build               the KS compiler, built by the Rust one: bench/code/build/ksc-ks.exe
    python bench/code/run.py programs [NAME...]  the same output, exit code and text of a stop? NAME is a file or a part of the name of one of
                                                 bench/mir/programs; without one it is all of these
"""
import concurrent.futures
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
BUILD = os.path.join(HERE, "build")
RUST = os.path.join(ROOT, "target", "release", "ksc.exe")
KS = os.environ.get("KSC_KS", os.path.join(BUILD, "ksc-ks.exe"))
PROGRAMS = os.path.join(ROOT, "bench", "mir", "programs")
ENV = dict(os.environ, KS_STD=os.path.join(ROOT, "crates", "ks_sema", "src", "std").replace("\\", "/"), NO_COLOR="1")
LLVM = ["-L", "C:/msys64/mingw64/lib", "-l", "LLVM-23"]


def call(command, seconds=120):
    try:
        done = subprocess.run(command, capture_output=True, env=ENV, timeout=seconds)
        return done.returncode, done.stdout, done.stderr
    except subprocess.TimeoutExpired:
        return "timeout", b"", b""


def one(path):
    name = os.path.splitext(os.path.basename(path))[0]
    results = []
    for which, compiler in ("rust", RUST), ("ks", KS):
        exe = os.path.join(BUILD, f"{name}-{which}.exe")
        if os.path.exists(exe):
            os.remove(exe)
        code, out, err = call([compiler, "build", path, "-o", exe])
        if not os.path.exists(exe):
            text = (out + err).decode("utf-8", "replace")
            if which == "rust":
                return name, "rust", text
            return name, "open" if "no code yet" in text else "wrong", f"exit {code}\n{text}"
        results.append(call([exe], 20))
        os.remove(exe)
    if results[0] == results[1]:
        return name, "same", ""
    shown = [f"{r[0]}\n{r[1][-600:].decode('utf-8', 'replace')}\n{r[2][-600:].decode('utf-8', 'replace')}" for r in results]
    return name, "different", f"--- Rust: {shown[0]}\n--- KS: {shown[1]}"


def programs(names):
    all_names = sorted(os.listdir(PROGRAMS))
    paths = [os.path.abspath(n) for n in names if os.path.exists(n)]
    wanted = [n for n in names if not os.path.exists(n)]
    if wanted or not names:
        paths += [os.path.join(PROGRAMS, f) for f in all_names if f.endswith(".ks") and (not wanted or any(w in f for w in wanted))]
    counts = {}
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for name, state, text in pool.map(one, paths):
            counts[state] = counts.get(state, 0) + 1
            if state != "same":
                print(f"== {name}: {state}\n{text.strip()[:1500]}")
    print(", ".join(f"{n} {s}" for s, n in sorted(counts.items())))
    return set(counts) <= {"same", "rust"}


def build():
    os.makedirs(BUILD, exist_ok=True)
    code, out, err = call([RUST, "build", os.path.join(ROOT, "compiler", "ksc.ks"), "-o", KS] + LLVM, 600)
    print((out + err).decode("utf-8", "replace"), end="")
    return code == 0


if __name__ == "__main__":
    if sys.argv[1:2] == ["build"]:
        sys.exit(0 if build() else 1)
    if sys.argv[1:2] == ["programs"]:
        sys.exit(0 if programs(sys.argv[2:]) else 1)
    sys.exit(__doc__)
