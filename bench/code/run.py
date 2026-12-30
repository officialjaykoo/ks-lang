"""Compares the compiler in KS with the one in Rust by what the programs do that they make.

    python bench/code/run.py build               the KS compiler, built by the Rust one: bench/code/build/ksc-ks.exe, or ksc-ks on Linux
                                                 (on ARM the Rust one makes no programs: there it links what `arm` made)
    python3 bench/code/run.py arm                on Linux x86-64: the KS compiler makes itself for ARM, bench/code/build/ksc-ks-arm.o, without its libraries
    python3 bench/code/run.py mac                the same for macOS on Apple silicon, as a library: ksc-ks-mac.a
    python bench/code/run.py programs [NAME...]  the same output, exit code and text of a stop? NAME is a file or a part of the name of one of
                                                 bench/mir/programs; without one it is all of these
    python bench/code/run.py speed [NAME...]     seconds of the benchmarks of bench/mir/run.py, made by both, in turns on the first fast core with one
                                                 thread, and in each round the same output and exit code? `ROUNDS=10` for more rounds, and `PAUSE=15` to cool in front of each.
                                                 `THREADS=6` runs those that can on so many threads, on all cores
    python bench/code/run.py itself              the KS compiler builds itself, and the result does it again: the same bytes?
"""
import concurrent.futures
import ctypes
import os
import platform
import runpy
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
BUILD = os.path.join(HERE, "build")
WINDOWS = os.name == "nt"
EXE = ".exe" if WINDOWS else ""
MAC = sys.platform == "darwin"
ON_ARM = platform.machine() in ("aarch64", "arm64")
FOR_ARM = os.path.join(BUILD, "ksc-ks-arm.o")
FOR_MAC = os.path.join(BUILD, "ksc-ks-mac.a")
RUST = os.environ.get("KSC_RUST", os.path.join(ROOT, "target", "release", "ksc" + EXE))
KS = os.environ.get("KSC_KS", os.path.join(BUILD, "ksc-ks" + EXE))
SOURCE = os.path.join(ROOT, "compiler", "ksc.ks" if WINDOWS else "ksc_macos.ks" if MAC else "ksc_linux.ks")
PROGRAMS = os.path.join(ROOT, "bench", "mir", "programs")
# Where Homebrew puts LLVM.
LLVM = os.environ.get("LLVM_SYS_231_PREFIX", "/opt/homebrew/opt/llvm")
if not WINDOWS:
    os.environ.setdefault("KS_CC", LLVM + "/bin/clang" if MAC else "clang-23")
ENV = dict(os.environ, NO_COLOR="1")
CONFIG = "llvm-config" if WINDOWS else LLVM + "/bin/llvm-config" if MAC else "llvm-config-23"
# GCC knows `#embed` only since version 15.
CC, CXX = ("gcc", "g++") if WINDOWS else (os.environ["KS_CC"], os.environ["KS_CC"])


def ask(what):
    return subprocess.run([CONFIG, what], capture_output=True, text=True, check=True).stdout.split()


def llvm():
    folder = "C:/msys64/mingw64/lib" if WINDOWS else ask("--libdir")[0]
    return ["-L", BUILD.replace("\\", "/"), "-l", "ks_files", "-l", "ks_passes", "-L", folder, "-l", "LLVM" if MAC else "LLVM-23", "-l", "c++" if MAC else "stdc++"]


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
        exe = os.path.join(BUILD, f"{name}-{which}{EXE}")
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
        paths += [os.path.join(PROGRAMS, f) for f in all_names if f.endswith(".ks") and not f.startswith("wrong_") and (not wanted or any(w in f for w in wanted))]
    counts = {}
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for name, state, text in pool.map(one, paths):
            counts[state] = counts.get(state, 0) + 1
            if state != "same":
                print(f"== {name}: {state}\n{text.strip()[:1500]}")
    print(", ".join(f"{n} {s}" for s, n in sorted(counts.items())))
    return set(counts) <= {"same", "rust"}


def speed(names):
    benches = runpy.run_path(os.path.join(ROOT, "bench", "mir", "run.py"))["BENCHES"]
    threads = os.environ.get("THREADS", "1")
    if threads != "1":
        # Those with `ParallelMode` in `bench/run.ps1`: some take the number of threads as the last argument.
        for name in ("struct-buffers", "spectral-norm", "spectral-norm-simd", "mandelbrot", "thread-contention", "arc-contention", "channel", "float-reduce"):
            path, args = benches[name]
            benches[name] = (path, (["6000000"] if name == "channel" else args[:-1]) + [threads])
        alone = ("nbody", "k-nucleotide", "fasta", "json", "particles", "matmul-packed", "graph-bfs-dir", "fib", "hanoi", "tree-")
        names = names or [n for n in benches if not n.startswith(alone)]
    names = names or list(benches)
    folder = os.path.join(BUILD, "speed")
    os.makedirs(folder, exist_ok=True)

    def make(job):
        path, which = job
        exe = os.path.join(folder, f"{os.path.splitext(os.path.basename(path))[0]}-{which}{EXE}")
        if os.path.exists(exe):
            os.remove(exe)
        code, out, err = call([RUST if which == "rust" else KS, "build", os.path.join(ROOT, path), "-o", exe], 600)
        return "" if os.path.exists(exe) else f"{path} {which}: exit {code} {(out + err).decode('utf-8', 'replace')[:600]}"

    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        wrong = [t for t in pool.map(make, [(p, w) for p in sorted({benches[n][0] for n in names}) for w in ("rust", "ks")]) if t]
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
        times, outputs = {"rust": [], "ks": []}, set()
        for i in range(int(os.environ.get("ROUNDS", "3")) + 1):
            for which in ("rust", "ks") if i % 2 else ("ks", "rust"):
                command = [os.path.join(folder, f"{os.path.splitext(os.path.basename(path))[0]}-{which}{EXE}"), *args]
                start = time.perf_counter()
                done = subprocess.run(command, capture_output=True, env=env, cwd=ROOT)
                seconds = time.perf_counter() - start
                outputs.add((done.returncode, done.stdout))
                # The first round only warms up.
                if i:
                    times[which].append(seconds)
        rust, ks = statistics.median(times["rust"]), statistics.median(times["ks"])
        noise = max(statistics.stdev(t) / statistics.mean(t) for t in times.values())
        print(f"{name}: {rust / ks:.3f} x Rust, best {min(times['rust']) / min(times['ks']):.3f}; KS {ks:.3f} s, Rust {rust:.3f} s, sigma {noise:.1%}"
              + ("" if len(outputs) == 1 else ", ANOTHER OUTPUT"), flush=True)
        same = same and len(outputs) == 1
    return same


def make_passes():
    """The two files in C++ that the compiler needs, as a library."""
    folder = os.path.join(ROOT, "crates", "ks_codegen", "cpp")
    sources = [os.path.join(folder, n) for n in ("pgo.cpp", "base_cases.cpp")]
    library = os.path.join(BUILD, "libks_passes.a")
    if os.path.exists(library) and os.path.getmtime(library) > max(map(os.path.getmtime, sources)):
        return
    flags = ["-O2", "-std=c++17", *(["-DKS_DEEP_STACK"] if WINDOWS else ["-fPIC"]), *ask("--cppflags")] + (["-fno-rtti"] if ask("--has-rtti") == ["NO"] else [])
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


def build():
    os.makedirs(BUILD, exist_ok=True)
    make_passes()
    make_files()
    first = [CC, FOR_MAC, "-o", KS, "-mmacosx-version-min=14.4"] if MAC else [CC, FOR_ARM, "-o", KS, "-lpthread", "-lm"] if ON_ARM else [RUST, "build", SOURCE, "-o", KS]
    code, out, err = call(first + llvm(), 600)
    print((out + err).decode("utf-8", "replace"), end="")
    return code == 0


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


def for_mac():
    """Collects the objects. Nothing here can join them, and the linker of the Mac takes them from a library too."""
    joins = os.path.join(BUILD, "collect.sh")
    with open(joins, "w", newline="\n") as f:
        f.write('#!/bin/sh\nfor a; do shift; case "$a" in @*|*.o) set -- "$@" "$a" ;; esac; done\n'
                f'rm -f {FOR_MAC}\nexec {ask("--bindir")[0]}/llvm-ar rcs {FOR_MAC} "$@"\n')
    os.chmod(joins, 0o755)
    ENV["KS_CC"] = joins
    code, out, err = call([KS, "build", SOURCE.replace("_linux", "_macos"), "--target-cpu=apple-m1", "-o", FOR_MAC], 600)
    print((out + err).decode("utf-8", "replace"), end="")
    return code == 0


def itself():
    ENV["KSC_CACHE"] = "0"
    made = [os.path.join(BUILD, f"ksc-ks{n}{EXE}") for n in (2, 3)]
    if MAC:
        # The signature that the linker makes has the name of the file.
        made = [os.path.join(BUILD, n, "ksc-ks") for n in ("second", "third")]
        for path in made:
            os.makedirs(os.path.dirname(path), exist_ok=True)
    for compiler, exe in zip([KS] + made, made):
        start = time.perf_counter()
        code, out, err = call([compiler, "build", SOURCE, "-o", exe] + llvm(), 600)
        print(f"{os.path.basename(exe)}: exit {code}, {time.perf_counter() - start:.1f} s {(out + err).decode('utf-8', 'replace')[:1500]}")
        if code != 0:
            return False
    first, second = (open(p, "rb").read() for p in made)
    print("the same" if first == second else "DIFFERENT")
    return first == second


if __name__ == "__main__":
    if sys.argv[1:2] == ["itself"]:
        sys.exit(0 if itself() else 1)
    if sys.argv[1:2] == ["build"]:
        sys.exit(0 if build() else 1)
    if sys.argv[1:2] == ["arm"]:
        sys.exit(0 if for_arm() else 1)
    if sys.argv[1:2] == ["mac"]:
        sys.exit(0 if for_mac() else 1)
    if sys.argv[1:2] == ["programs"]:
        sys.exit(0 if programs(sys.argv[2:]) else 1)
    if sys.argv[1:2] == ["speed"]:
        sys.exit(0 if speed(sys.argv[2:]) else 1)
    sys.exit(__doc__)
