"""Builds the Pado compiler with the one from before, runs the test suite with it, and compares the two by the programs that they make.

    python bench/code/run.py build               the Pado compiler, built by the last good one: bench/code/build/pado.exe, or pado on Linux. The new
                                                 one takes its place when it has built itself, and then the old one is pado-before. `PADO_SEED=FILE`:
                                                 with another one. Without any it downloads that of a release, see SEED and STEPS
    python bench/code/run.py suite [NAME...]     runs these files of tests/ with the Pado compiler, two at a time; without a name it is all of
                                                 them. `ONLY=TEXT`: only tests with this in their names
    python bench/code/run.py itself              the Pado compiler builds itself, and the result does it again: the same bytes?
    python bench/code/run.py programs [NAME...]  the same output, exit code and text of a stop as with pado-before? NAME is a file or a part of the
                                                 name of one of bench/mir/programs; without one it is all of these
    python bench/code/run.py speed NAME...       seconds of these benchmarks of bench/mir/run.py, made by pado-before and by pado, in turns on the
                                                 first fast core with one thread, and in each round the same output and exit code? `ROUNDS=10` for more
                                                 rounds, and `PAUSE=15` to cool in front of each. `THREADS=6` runs those that can on so many threads,
                                                 on all cores

`PADO_KS=FILE` and `PADO_BEFORE=FILE` are other compilers for `suite`, `programs` and `speed`.
"""
import concurrent.futures
import ctypes
import hashlib
import http.client
import io
import os
import platform
import re
import runpy
import shutil
import statistics
import subprocess
import sys
import tarfile
import time
import urllib.request
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
BUILD = os.path.join(HERE, "build")
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
ON_ARM = platform.machine() == "aarch64"
# The release that is the first compiler where no Pado compiler is yet, and the sha256 of its files. With STEPS it has to be able to build `compiler/`
# with the std of this folder. When these need something newer, name a newer release here, or add a step.
SEED = "0.0.2"
SEEDS = {
    "windows-x64.zip": "c3434e09a46faee9b07e11d6866a74ff492f2635a4df14a0300286c19201de32",
    "linux-x64.tar.gz": "1b635e12d5cf6339bc5cd6e980347d1343d693c42aa751ee10441f25999113c9",
    "linux-arm64.tar.gz": "39a87fd27a1e38aa45e9a2343f5e925828a49709b3f73ec2dc9550a989e45243",
}
# Commits between that release and this folder: each is built by the one before it, the first one by the release, and the last one builds this folder.
# A newer SEED makes them needless.
STEPS = (
    "3778f9a7086d0551ce920d1bba3373e74fa57a91",  # `Table` and `@derive(Id)`, for `compiler/base/ids.pa`
    "d4e90d556bf10684cef6930e594c778a1b3c6133",  # `Copy` value for `move` (79d5e07) and `select` as a name, for `std/net/net_windows.ks`
    "8f34e9f662fd22f2cc725720ffbe59664554a5f0",  # bridge commit accepting both KS and Pado names
)
RELEASES = "https://github.com/officialjaykoo/ks-lang/releases/download"
BEFORE = os.environ.get("PADO_BEFORE", os.path.join(BUILD, "pado-before" + EXE))
STD = os.path.join(ROOT, "std")
Pado = os.environ.get("PADO_KS", os.path.join(BUILD, "pado" + EXE))
SOURCE = os.path.join(ROOT, "compiler", "pado.pa" if WINDOWS else "pado_linux.pa")
TESTS = os.path.join(ROOT, "tests")
PROGRAMS = os.path.join(ROOT, "bench", "mir", "programs")
if not WINDOWS:
    os.environ.setdefault("PADO_CC", "clang-23")
ENV = dict(os.environ, NO_COLOR="1")
CONFIG = "llvm-config" if WINDOWS else "llvm-config-23"
# GCC knows `#embed` only since version 15.
CC, CXX = ("gcc", "g++") if WINDOWS else (os.environ["PADO_CC"], os.environ["PADO_CC"])


def ask(what):
    return subprocess.run([CONFIG, what], capture_output=True, text=True, check=True).stdout.split()


CLANG_LIBS = [
    "clangCodeGen", "clangFrontend", "clangDriver", "clangDependencyScanning", "clangOptions",
    "clangSerialization", "clangParse", "clangSema", "clangAnalysis",
    "clangAnalysisLifetimeSafety", "clangASTMatchers", "clangAST",
    "clangEdit", "clangLex", "clangAPINotes", "clangBasic", "clangSupport",
]


def has_clang():
    return os.path.exists(os.path.join(ask("--libdir")[0], "libclangCodeGen.a"))


def llvm():
    folder = ask("--libdir")[0].replace("\\", "/")
    clang = [w for n in CLANG_LIBS for w in ("-l", n)] if has_clang() else []
    extra = ["-l", "version"] if WINDOWS and has_clang() else []
    return ["-L", BUILD.replace("\\", "/"), "-l", "pado_files", "-l", "pado_passes", "-L", folder, *clang, "-l", "LLVM-23", *extra, "-l", "stdc++"]


def call(command, seconds=120, env=ENV):
    try:
        done = subprocess.run(command, capture_output=True, env=env, timeout=seconds)
        return done.returncode, done.stdout, done.stderr
    except subprocess.TimeoutExpired:
        return "timeout", b"", b""


def one(path):
    name = os.path.splitext(os.path.basename(path))[0]
    results = []
    for which, compiler in ("before", BEFORE), ("now", Pado):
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
        paths += [os.path.join(PROGRAMS, f) for f in all_names if f.endswith(".pa") and not f.startswith("wrong_") and (not wanted or any(w in f for w in wanted))]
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
        code, out, err = call([BEFORE if which == "before" else Pado, "build", os.path.join(ROOT, path), "-o", exe], 600)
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
    env = dict(ENV, PADO_THREADS=threads)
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
    sources = [os.path.join(ROOT, "compiler", n) for n in ("code/pgo.cpp", "code/base_cases.cpp", "driver/lld.cpp", "driver/clang_cc.cpp")]
    library = os.path.join(BUILD, "libpado_passes.a")
    if os.path.exists(library) and os.path.getmtime(library) > max(map(os.path.getmtime, sources)):
        return
    clang = ["-DPADO_CLANG"] if has_clang() and "-DPADO_CLANG" not in more else []
    flags = ["-O2", "-std=c++17", *(["-DPADO_DEEP_STACK"] if WINDOWS else ["-fPIC"]), *clang, *more, *ask("--cppflags")] + (["-fno-rtti"] if ask("--has-rtti") == ["NO"] else [])
    objects = [os.path.join(BUILD, os.path.basename(s) + ".o") for s in sources]
    for source, made in zip(sources, objects):
        subprocess.run([CXX, "-c", source, "-o", made, *flags], check=True)
    if os.path.exists(library):
        os.remove(library)
    subprocess.run(["ar", "rcs", library, *objects], check=True)


def make_files():
    """The files that `compiler/driver/own_files.pa` finds in the executable, as a library."""
    folders = [("std", "std", ".pa"), ("errors", "docs/errors", ".md"), ("guide", "docs/guide", ".md")]
    whole = b""
    for name, folder, ending in folders:
        paths = [os.path.join(at, n) for at, _, names in os.walk(os.path.join(ROOT, folder)) for n in names if n.endswith(ending) and n != "README.md"]
        for path in sorted(paths):
            text = open(path, "rb").read()
            inside = os.path.relpath(path, os.path.join(ROOT, folder)).replace("\\", "/")
            whole += f"{name}/{inside} {len(text)}\n".encode() + text
    packed, library = os.path.join(BUILD, "files.txt"), os.path.join(BUILD, "libpado_files.a")
    if os.path.exists(library) and os.path.exists(packed) and open(packed, "rb").read() == whole:
        return
    with open(packed, "wb") as f:
        f.write(whole)
    source = os.path.join(BUILD, "files.c")
    with open(source, "w") as f:
        f.write('static const char files[] = {\n#embed "files.txt"\n, 0};\nconst char *pado_files(void) { return files; }\n')
    subprocess.run([CC, "-c", source, "-o", source + ".o", *([] if WINDOWS else ["-fPIC", "-std=c23"])], check=True)
    if os.path.exists(library):
        os.remove(library)
    subprocess.run(["ar", "rcs", library, source + ".o"], check=True)


def released():
    """The compiler of the release SEED, downloaded once."""
    system = "windows-x64.zip" if WINDOWS else "linux-arm64.tar.gz" if ON_ARM else "linux-x64.tar.gz"
    name = f"ks-lang-{SEED}-{system}"
    folder = os.path.join(BUILD, "seed")
    ksc = os.path.join(folder, re.sub(r"\.(zip|tar\.gz)$", "", name), "ksc" + EXE)
    if os.path.exists(ksc):
        return ksc
    url = f"{RELEASES}/v{SEED}/{name}"
    print(f"there is no Pado compiler yet: downloading {url}", flush=True)
    try:
        with urllib.request.urlopen(url, timeout=60) as answer:
            data = answer.read()
    except (OSError, http.client.HTTPException) as e:
        sys.exit(f"cannot download it: {e}\nWith `PADO_SEED=FILE`, `build` takes a Pado compiler that is already here.")
    found = hashlib.sha256(data).hexdigest()
    if found != SEEDS[system]:
        sys.exit(f"this is not the file that was released, so it is not used:\n  its sha256 is {found}\n  and not       {SEEDS[system]}")
    # Under another name first, so that nothing is left half done.
    part = folder + ".part"
    shutil.rmtree(part, ignore_errors=True)
    shutil.rmtree(folder, ignore_errors=True)
    if WINDOWS:
        zipfile.ZipFile(io.BytesIO(data)).extractall(part)
    else:
        tarfile.open(fileobj=io.BytesIO(data)).extractall(part)
    os.replace(part, folder)
    return ksc


def stepped():
    """The compiler of the last one of STEPS, built once."""
    made = os.path.join(BUILD, "step", STEPS[-1][:12] + EXE) if STEPS else None
    if made is None or os.path.exists(made):
        return made or released()
    compiler = released()
    git = ["git", "-c", f"safe.directory={ROOT}"]
    tree = os.path.join(BUILD, "step", "tree")
    for commit in STEPS:
        print(f"building the commit {commit[:12]}, which can build this folder" if commit == STEPS[-1] else f"building the commit {commit[:12]}", flush=True)
        shutil.rmtree(tree, ignore_errors=True)
        os.makedirs(tree)
        if subprocess.run([*git, "cat-file", "-e", commit + "^{commit}"], cwd=ROOT, capture_output=True).returncode != 0:
            subprocess.run([*git, "fetch", "--depth", "1", "origin", commit], cwd=ROOT, check=True)
        subprocess.run([*git, "archive", "-o", tree + ".tar", commit], cwd=ROOT, check=True)
        shutil.unpack_archive(tree + ".tar", tree, "tar")
        os.remove(tree + ".tar")
        env = {k: v for k, v in os.environ.items() if k not in ("PADO_KS", "PADO_BEFORE", "PADO_STD")}
        subprocess.run([sys.executable, os.path.join("bench", "code", "run.py"), "build"], cwd=tree, env={**env, "PADO_SEED": compiler}, check=True)
        compiler = os.path.join(BUILD, "step", commit[:12] + EXE)
        built = os.path.join(tree, "bench", "code", "build", "pado" + EXE)
        if not os.path.exists(built):
            built = os.path.join(tree, "bench", "code", "build", "pado-pado" + EXE)
        shutil.copy2(built, compiler)
    shutil.rmtree(tree, ignore_errors=True)
    return compiler


def make(compiler, exe, **more):
    """`compiler/` built by `compiler`, with the std of this folder: it may be newer than the one inside of `compiler`."""
    start = time.perf_counter()
    # Without `PADO_CC`, a released one links on Windows with the `lld` inside of it, which does not know the size of the stack in `base_cases.cpp`.
    code, out, err = call([compiler, "build", SOURCE, "-o", exe] + llvm(), 600, {"PADO_CC": "clang", "KS_CC": "clang", **ENV, "PADO_STD": STD, **more})
    print(f"{os.path.basename(exe)}: exit {code}, {time.perf_counter() - start:.1f} s {'' if code == 0 else (out + err).decode('utf-8', 'replace')}")
    return code == 0


def build():
    os.makedirs(BUILD, exist_ok=True)
    make_passes()
    make_files()
    seed = os.environ.get("PADO_SEED", Pado)
    old_ks = os.path.join(BUILD, "pado-pado" + EXE)
    if not os.path.exists(seed):
        if "PADO_SEED" in os.environ:
            sys.exit(f"`PADO_SEED`: there is no file {seed}")
        seed = old_ks if os.path.exists(old_ks) else stepped()
    # The code of the first is that of the old compiler, so only the second is what comes out from now on.
    first, second = (os.path.join(BUILD, f"pado-new{n}{EXE}") for n in (1, 2))
    try:
        if not make(seed, first) or not make(first, second):
            print("pado is still the old one")
            return False
        if os.path.exists(Pado):
            if open(Pado, "rb").read() == open(second, "rb").read():
                print("nothing is new")
                return True
            os.replace(Pado, BEFORE)
        elif os.path.exists(old_ks) and not os.path.exists(BEFORE):
            shutil.copy2(old_ks, BEFORE)
        os.replace(second, Pado)
        return True
    finally:
        for path in first, second:
            if os.path.exists(path):
                os.remove(path)


def suite(names):
    """`rustc` alone builds the tests."""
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
    env = dict(ENV, CARGO_BIN_EXE_pado=Pado, CARGO_MANIFEST_DIR=os.path.dirname(TESTS), CARGO_TARGET_TMPDIR=os.path.join(folder, "tmp"), CARGO=shutil.which("cargo") or "cargo")
    env.setdefault("RUST_TEST_THREADS", "2")

    def run(name):
        path, exe = paths[name], os.path.join(folder, name + EXE)
        code, out, err = call(["rustc", "--test", "--edition=2024", "--cap-lints=allow", "-Cdebuginfo=0", "--crate-name", name, path, "-o", exe], 300, env)
        if code != 0:
            return name, False, (out + err).decode("utf-8", "replace")[:3000]
        done = subprocess.run([exe, *filter(None, [os.environ.get("ONLY")])], capture_output=True, env=env, cwd=os.path.dirname(TESTS))
        text = done.stdout.decode("utf-8", "replace")
        summary = "".join(re.findall(r"test result: (.*?); \d+ ignored", text)) + "".join(re.findall(r"(; finished in .*)", text))
        failed = "" if done.returncode == 0 else "\n" + text.partition("failures:")[2][:6000] + done.stderr.decode("utf-8", "replace")[-1000:]
        return name, done.returncode == 0, summary + failed

    good = True
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        for name, ok, text in pool.map(run, names or paths):
            print(f"{name}: {text}", flush=True)
            good = good and ok
    return good


def itself():
    made = [os.path.join(BUILD, f"pado{n}{EXE}") for n in (2, 3)]
    for compiler, exe in zip([Pado] + made, made):
        if not make(compiler, exe, PADO_CACHE="0"):
            return False
    first, second = (open(p, "rb").read() for p in made)
    print("the same" if first == second else "DIFFERENT")
    return first == second


COMMANDS = {"build": build, "suite": suite, "itself": itself, "programs": programs, "speed": speed}

if __name__ == "__main__":
    # What a compiler says can have characters that the code page of the terminal lacks.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if sys.argv[1:2] and sys.argv[1] in COMMANDS:
        run = COMMANDS[sys.argv[1]]
        sys.exit(0 if (run(sys.argv[2:]) if run in (suite, programs, speed) else run()) else 1)
    sys.exit(__doc__)
