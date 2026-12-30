"""Builds the KS compiler with the one from before, runs the test suite with it, and compares the two by the programs that they make.

    python bench/code/run.py build               the KS compiler, built by the last good one: bench/code/build/ksc-ks.exe, or ksc-ks on Linux. The new
                                                 one takes its place when it has built itself, and then the old one is ksc-ks-before. `KSC_SEED=FILE`:
                                                 with another one. Without any it first makes one from old commits with the Rust compiler, see STEPS
                                                 (on ARM the Rust one makes no programs: there it links what `arm` made)
    python bench/code/run.py suite [NAME...]     runs these files of crates/ksc/tests with the KS compiler, two at a time; without a name it is all of
                                                 them. Tests that call the crates of the Rust compiler are left out, and their number is shown.
                                                 `ONLY=TEXT`: only tests with this in their names
    python bench/code/run.py itself              the KS compiler builds itself, and the result does it again: the same bytes?
    python bench/code/run.py programs [NAME...]  the same output, exit code and text of a stop as with ksc-ks-before? NAME is a file or a part of the
                                                 name of one of bench/mir/programs; without one it is all of these
    python bench/code/run.py speed NAME...       seconds of these benchmarks of bench/mir/run.py, made by ksc-ks-before and by ksc-ks, in turns on the
                                                 first fast core with one thread, and in each round the same output and exit code? `ROUNDS=10` for more
                                                 rounds, and `PAUSE=15` to cool in front of each. `THREADS=6` runs those that can on so many threads,
                                                 on all cores
    python3 bench/code/run.py arm                on Linux x86-64: the KS compiler makes itself for ARM, bench/code/build/ksc-ks-arm.o, without its libraries

`KSC_KS=FILE` and `KSC_BEFORE=FILE` are other compilers for `suite`, `programs` and `speed`.
"""
import concurrent.futures
import ctypes
import os
import platform
import re
import runpy
import shutil
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
BUILD = os.path.join(HERE, "build")
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
ON_ARM = platform.machine() == "aarch64"
FOR_ARM = os.path.join(BUILD, "ksc-ks-arm.o")
# From nothing to a compiler that can build this folder: the Rust compiler builds the first commit, which is the last one that it has to be able to
# build, and the compiler of each commit builds the next one. The last one takes std from a folder (`KSC_STD`). If `compiler/` or std uses something
# that the last one here does not know, add the commit that brought it.
STEPS = ("727c688fb1ad9cb7c9a3d145665ad7c372f19680", "c2f71cf6321c12ce9f20b77d143c22fff6478d3f")
BEFORE = os.environ.get("KSC_BEFORE", os.path.join(BUILD, "ksc-ks-before" + EXE))
STD = os.path.join(ROOT, "crates", "ks_sema", "src", "std")
KS = os.environ.get("KSC_KS", os.path.join(BUILD, "ksc-ks" + EXE))
SOURCE = os.path.join(ROOT, "compiler", "ksc.ks" if WINDOWS else "ksc_linux.ks")
TESTS = os.path.join(ROOT, "crates", "ksc", "tests")
PROGRAMS = os.path.join(ROOT, "bench", "mir", "programs")
if not WINDOWS:
    os.environ.setdefault("KS_CC", "clang-23")
ENV = dict(os.environ, NO_COLOR="1")
CONFIG = "llvm-config" if WINDOWS else "llvm-config-23"
# GCC knows `#embed` only since version 15.
CC, CXX = ("gcc", "g++") if WINDOWS else (os.environ["KS_CC"], os.environ["KS_CC"])


def ask(what):
    return subprocess.run([CONFIG, what], capture_output=True, text=True, check=True).stdout.split()


def llvm():
    folder = ask("--libdir")[0].replace("\\", "/")
    return ["-L", BUILD.replace("\\", "/"), "-l", "ks_files", "-l", "ks_passes", "-L", folder, "-l", "LLVM-23", "-l", "stdc++"]


def call(command, seconds=120, env=ENV):
    try:
        done = subprocess.run(command, capture_output=True, env=env, timeout=seconds)
        return done.returncode, done.stdout, done.stderr
    except subprocess.TimeoutExpired:
        return "timeout", b"", b""


def one(path):
    name = os.path.splitext(os.path.basename(path))[0]
    results = []
    for which, compiler in ("before", BEFORE), ("now", KS):
        exe = os.path.join(BUILD, f"{name}-{which}{EXE}")
        if os.path.exists(exe):
            os.remove(exe)
        code, out, err = call([compiler, "build", path, "-o", exe])
        if not os.path.exists(exe):
            text = (out + err).decode("utf-8", "replace")
            if which == "before":
                return name, "new", text
            return name, "wrong", f"exit {code}\n{text}"
        results.append(call([exe], 20))
        os.remove(exe)
    if results[0] == results[1]:
        return name, "same", ""
    shown = [f"{r[0]}\n{r[1][-600:].decode('utf-8', 'replace')}\n{r[2][-600:].decode('utf-8', 'replace')}" for r in results]
    return name, "different", f"--- before: {shown[0]}\n--- now: {shown[1]}"


def programs(names):
    all_names = sorted(os.listdir(PROGRAMS))
    paths = [os.path.abspath(n) for n in names if os.path.exists(n)]
    wanted = [n for n in names if not os.path.exists(n)]
    if wanted or not names:
        paths += [os.path.join(PROGRAMS, f) for f in all_names if f.endswith(".ks") and not f.startswith("wrong_") and (not wanted or any(w in f for w in wanted))]
    counts = {}
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for name, state, text in pool.map(one, paths):
            counts[state] = counts.get(state, 0) + 1
            if state != "same":
                print(f"== {name}: {state}\n{text.strip()[:1500]}")
    print(", ".join(f"{n} {s}" for s, n in sorted(counts.items())))
    return set(counts) <= {"same", "new"}


def speed(names):
    benches = runpy.run_path(os.path.join(ROOT, "bench", "mir", "run.py"))["BENCHES"]
    threads = os.environ.get("THREADS", "1")
    if threads != "1":
        # Those with `ParallelMode` in `bench/run.ps1`: some take the number of threads as the last argument.
        for name in ("struct-buffers", "spectral-norm", "spectral-norm-simd", "mandelbrot", "thread-contention", "arc-contention", "channel", "float-reduce"):
            path, args = benches[name]
            benches[name] = (path, (["6000000"] if name == "channel" else args[:-1]) + [threads])
    if not names or not set(names) <= set(benches):
        print("which benchmarks? " + " ".join(benches))
        return False
    folder = os.path.join(BUILD, "speed")
    os.makedirs(folder, exist_ok=True)

    def make(job):
        path, which = job
        exe = os.path.join(folder, f"{os.path.splitext(os.path.basename(path))[0]}-{which}{EXE}")
        if os.path.exists(exe):
            os.remove(exe)
        code, out, err = call([BEFORE if which == "before" else KS, "build", os.path.join(ROOT, path), "-o", exe], 600)
        return "" if os.path.exists(exe) else f"{path} {which}: exit {code} {(out + err).decode('utf-8', 'replace')[:600]}"

    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        wrong = [t for t in pool.map(make, [(p, w) for p in sorted({benches[n][0] for n in names}) for w in ("before", "now")]) if t]
    if wrong:
        print("\n".join(wrong))
        return False
    if threads == "1":
        if WINDOWS:
            kernel = ctypes.windll.kernel32
            kernel.GetCurrentProcess.restype = ctypes.c_void_p
            kernel.SetProcessAffinityMask(ctypes.c_void_p(kernel.GetCurrentProcess()), ctypes.c_size_t(3))
        else:
            os.sched_setaffinity(0, {0, 1})
    env = dict(ENV, KS_THREADS=threads)
    same = True
    for name in names:
        time.sleep(float(os.environ.get("PAUSE", "0")))
        path, args = benches[name]
        times, outputs = {"before": [], "now": []}, set()
        for i in range(int(os.environ.get("ROUNDS", "3")) + 1):
            for which in ("before", "now") if i % 2 else ("now", "before"):
                command = [os.path.join(folder, f"{os.path.splitext(os.path.basename(path))[0]}-{which}{EXE}"), *args]
                start = time.perf_counter()
                done = subprocess.run(command, capture_output=True, env=env, cwd=ROOT)
                seconds = time.perf_counter() - start
                outputs.add((done.returncode, done.stdout))
                # The first round only warms up.
                if i:
                    times[which].append(seconds)
        before, now = statistics.median(times["before"]), statistics.median(times["now"])
        noise = max(statistics.stdev(t) / statistics.mean(t) for t in times.values())
        print(f"{name}: {before / now:.3f} x the compiler before, best {min(times['before']) / min(times['now']):.3f}; now {now:.3f} s, before {before:.3f} s, sigma {noise:.1%}"
              + ("" if len(outputs) == 1 else ", ANOTHER OUTPUT"), flush=True)
        same = same and len(outputs) == 1
    return same


def make_passes(more=()):
    """The files in C++ that the compiler needs, as a library."""
    folder = os.path.join(ROOT, "crates", "ks_codegen", "cpp")
    sources = [os.path.join(folder, n) for n in ("pgo.cpp", "base_cases.cpp")] + [os.path.join(ROOT, "compiler", "driver", "lld.cpp")]
    library = os.path.join(BUILD, "libks_passes.a")
    if os.path.exists(library) and os.path.getmtime(library) > max(map(os.path.getmtime, sources)):
        return
    flags = ["-O2", "-std=c++17", *(["-DKS_DEEP_STACK"] if WINDOWS else ["-fPIC"]), *more, *ask("--cppflags")] + (["-fno-rtti"] if ask("--has-rtti") == ["NO"] else [])
    objects = [os.path.join(BUILD, os.path.basename(s) + ".o") for s in sources]
    for source, made in zip(sources, objects):
        subprocess.run([CXX, "-c", source, "-o", made, *flags], check=True)
    if os.path.exists(library):
        os.remove(library)
    subprocess.run(["ar", "rcs", library, *objects], check=True)


def make_files():
    """The files that `compiler/driver/own_files.ks` finds in the executable, as a library."""
    folders = [("std", "crates/ks_sema/src/std", ".ks"), ("errors", "docs/errors", ".md"), ("guide", "docs/guide", ".md")]
    whole = b""
    for name, folder, ending in folders:
        paths = [os.path.join(at, n) for at, _, names in os.walk(os.path.join(ROOT, folder)) for n in names if n.endswith(ending) and n != "README.md"]
        for path in sorted(paths):
            text = open(path, "rb").read()
            inside = os.path.relpath(path, os.path.join(ROOT, folder)).replace("\\", "/")
            whole += f"{name}/{inside} {len(text)}\n".encode() + text
    packed, library = os.path.join(BUILD, "files.txt"), os.path.join(BUILD, "libks_files.a")
    if os.path.exists(library) and os.path.exists(packed) and open(packed, "rb").read() == whole:
        return
    with open(packed, "wb") as f:
        f.write(whole)
    source = os.path.join(BUILD, "files.c")
    with open(source, "w") as f:
        f.write('static const char files[] = {\n#embed "files.txt"\n, 0};\nconst char *ks_files(void) { return files; }\n')
    subprocess.run([CC, "-c", source, "-o", source + ".o", *([] if WINDOWS else ["-fPIC", "-std=c23"])], check=True)
    if os.path.exists(library):
        os.remove(library)
    subprocess.run(["ar", "rcs", library, source + ".o"], check=True)


def make_first(result):
    """A KS compiler without having one: see STEPS."""
    print("there is no KS compiler yet: the Rust compiler makes one from an old commit, which takes some minutes", flush=True)
    git = ["git", "-c", f"safe.directory={ROOT}"]
    env = {k: v for k, v in os.environ.items() if k not in ("KSC_RUST", "KSC_KS", "KSC_SEED", "KSC_STD")}
    for commit in STEPS:
        tree = os.path.join(BUILD, "first")
        shutil.rmtree(tree, ignore_errors=True)
        os.makedirs(tree)
        if subprocess.run([*git, "cat-file", "-e", commit + "^{commit}"], cwd=ROOT, capture_output=True).returncode != 0:
            subprocess.run([*git, "fetch", "--depth", "1", "origin", commit], cwd=ROOT, check=True)
        subprocess.run([*git, "archive", "-o", tree + ".tar", commit], cwd=ROOT, check=True)
        shutil.unpack_archive(tree + ".tar", tree, "tar")
        os.remove(tree + ".tar")
        if commit == STEPS[0]:
            subprocess.run(["cargo", "build", "--release", "-p", "ksc"], cwd=tree, check=True)
        subprocess.run([sys.executable, os.path.join("bench", "code", "run.py"), "build"], cwd=tree, env=env, check=True)
        shutil.copy2(os.path.join(tree, "bench", "code", "build", "ksc-ks" + EXE), result)
        env["KSC_SEED"] = result
        shutil.rmtree(tree, ignore_errors=True)


def make(compiler, exe, **more):
    """`compiler/` built by `compiler`, with the std of this folder: it may be newer than the one inside of `compiler`."""
    start = time.perf_counter()
    code, out, err = call([compiler, "build", SOURCE, "-o", exe] + llvm(), 600, dict(ENV, KSC_STD=STD, **more))
    print(f"{os.path.basename(exe)}: exit {code}, {time.perf_counter() - start:.1f} s {'' if code == 0 else (out + err).decode('utf-8', 'replace')}")
    return code == 0


def build():
    os.makedirs(BUILD, exist_ok=True)
    make_passes()
    make_files()
    if ON_ARM and os.path.exists(FOR_ARM):
        code, out, err = call([CC, FOR_ARM, "-o", KS, "-lpthread", "-lm"] + llvm(), 600)
        print((out + err).decode("utf-8", "replace"), end="")
        return code == 0
    seed = os.environ.get("KSC_SEED", KS)
    if not os.path.exists(seed):
        make_first(KS)
        seed = KS
    # The code of the first is that of the old compiler, so only the second is what comes out from now on.
    first, second = (os.path.join(BUILD, f"ksc-ks-new{n}{EXE}") for n in (1, 2))
    try:
        if not make(seed, first) or not make(first, second):
            print("ksc-ks is still the old one")
            return False
        if os.path.exists(KS):
            if open(KS, "rb").read() == open(second, "rb").read():
                print("nothing is new")
                return True
            os.replace(KS, BEFORE)
        os.replace(second, KS)
        return True
    finally:
        for path in first, second:
            if os.path.exists(path):
                os.remove(path)


# Where the tests call the crates of the Rust compiler.
CRATES = re.compile(r"\bks_(syntax|sema|mir|codegen)::")


# What can have a `"` in it that starts no string, and whole strings.
QUOTED = re.compile(r"//[^\n]*|/\*.*?\*/|\br(#*)\".*?\"\1|\"(?:\\.|[^\"\\])*\"|'(?:\\[^\n']+|[^\\'\n])'", re.S)


def in_string(text):
    """Whether a string is open at the end: the KS programs in the tests have lines that look like Rust items."""
    return '"' in QUOTED.sub("", text)


def without_crates(text):
    """A test file without the functions that call the crates or a function that does, and how many tests that are. All others keep their lines."""
    parts, held = [], ""
    for part in re.split(r"(?<=\n)(?=(?:///|//!|#!?\[|(?:pub )?(?:fn|const|static|use|struct|enum|impl|type|mod|macro_rules!) ))", text):
        held += part
        if in_string(held):
            continue
        if any(line.strip() and not line.startswith(("//", "#[", "#!")) for line in held.split("\n")):
            parts.append(held)
            held = ""
    names = [(re.search(r"^(?:pub )?(?:fn|const|static|struct|enum|type) (\w+)", part, re.M) or [None, None])[1] for part in parts]
    left_out = {i for i, part in enumerate(parts) if CRATES.search(part)}
    while True:
        gone = [names[i] for i in left_out if names[i]]
        uses = re.compile(r"\b(" + "|".join(gone) + r")\b(?=\(|\)|,)") if gone else None
        more = {i for i, part in enumerate(parts) if i not in left_out and names[i] and uses and uses.search(part)}
        if not more:
            break
        left_out |= more
    tests = sum("#[test]" in parts[i] for i in left_out)
    return "".join("\n" * part.count("\n") if i in left_out else part for i, part in enumerate(parts)) + held, tests


def suite(names):
    """`rustc` alone builds the tests, so nothing of the Rust compiler of KS is built."""
    folder = os.path.join(BUILD, "suite")
    os.makedirs(os.path.join(folder, "tmp"), exist_ok=True)
    paths = {}
    for entry in sorted(os.listdir(TESTS)):
        path = os.path.join(TESTS, entry)
        if entry.endswith(".rs"):
            paths[entry[:-3]] = path
        elif os.path.exists(os.path.join(path, "main.rs")):
            paths[entry] = os.path.join(path, "main.rs")
    unknown = [n for n in names if n not in paths]
    if unknown:
        print("no such test file: " + " ".join(unknown))
        return False
    env = dict(ENV, CARGO_BIN_EXE_ksc=KS, CARGO_MANIFEST_DIR=os.path.dirname(TESTS), CARGO_TARGET_TMPDIR=os.path.join(folder, "tmp"), CARGO=shutil.which("cargo") or "cargo")
    env.setdefault("RUST_TEST_THREADS", "2")

    def run(name):
        path, exe, left_out = paths[name], os.path.join(folder, name + EXE), 0
        text = open(path, encoding="utf-8", newline="").read().replace("\r\n", "\n")
        if CRATES.search(text):
            text, left_out = without_crates(text)
            path = os.path.join(folder, name + ".rs")
            with open(path, "w", encoding="utf-8", newline="\n") as f:
                f.write(text)
        code, out, err = call(["rustc", "--test", "--edition=2024", "--cap-lints=allow", "-Cdebuginfo=0", "--crate-name", name, path, "-o", exe], 300, env)
        if code != 0:
            return name, False, (out + err).decode("utf-8", "replace")[:3000]
        # `smoke` is a command of the Rust compiler only.
        done = subprocess.run([exe, *filter(None, [os.environ.get("ONLY")]), "--skip", "smoke_builds_links_and_runs"], capture_output=True, env=env, cwd=os.path.dirname(TESTS))
        text = done.stdout.decode("utf-8", "replace")
        summary = "".join(re.findall(r"test result: (.*?); \d+ ignored", text)) + "".join(re.findall(r"(; finished in .*)", text))
        summary += f"; {left_out} left out" if left_out else ""
        failed = "" if done.returncode == 0 else "\n" + text.partition("failures:")[2][:6000] + done.stderr.decode("utf-8", "replace")[-1000:]
        return name, done.returncode == 0, summary + failed

    good = True
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        for name, ok, text in pool.map(run, names or paths):
            print(f"{name}: {text}", flush=True)
            good = good and ok
    return good


def for_arm():
    """Joins the objects to one instead of linking a program, so that nothing for ARM has to be here."""
    joins = os.path.join(BUILD, "join.sh")
    with open(joins, "w", newline="\n") as f:
        f.write(f'#!/bin/sh\nfor a; do shift; case "$a" in -l*) ;; *) set -- "$@" "$a" ;; esac; done\nexec {CC} -r -nostdlib -fuse-ld=lld "$@"\n')
    os.chmod(joins, 0o755)
    ENV["KS_CC"] = joins
    code, out, err = call([KS, "build", SOURCE, "--target-cpu=armv8-a", "-o", FOR_ARM], 600)
    print((out + err).decode("utf-8", "replace"), end="")
    return code == 0


def itself():
    made = [os.path.join(BUILD, f"ksc-ks{n}{EXE}") for n in (2, 3)]
    for compiler, exe in zip([KS] + made, made):
        if not make(compiler, exe, KSC_CACHE="0"):
            return False
    first, second = (open(p, "rb").read() for p in made)
    print("the same" if first == second else "DIFFERENT")
    return first == second


COMMANDS = {"build": build, "suite": suite, "itself": itself, "programs": programs, "speed": speed, "arm": for_arm}

if __name__ == "__main__":
    # What a compiler says can have characters that the code page of the terminal lacks.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if sys.argv[1:2] and sys.argv[1] in COMMANDS:
        run = COMMANDS[sys.argv[1]]
        sys.exit(0 if (run(sys.argv[2:]) if run in (suite, programs, speed) else run()) else 1)
    sys.exit(__doc__)
