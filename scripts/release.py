"""Makes the archive of a release for the system it runs on, in `target/release-files`. Nothing is published.

    python bench/code/run.py build      # first: the Pado compiler, which makes the one in the archive
    python scripts/release.py

LLVM is inside of `pado`, only the parts that it uses, and on Windows the linker `lld` too. There `lib` has what programs are linked
with: the C library of mingw-w64 and compiler-rt, and no file of GCC, whose license would ask for its source.
"""
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.dont_write_bytecode = True
sys.path.insert(0, os.path.join(ROOT, "bench", "code"))
import run  # noqa: E402

VERSION = re.search(r'VERSION: Str = "(.*)"', open(os.path.join(ROOT, "compiler", "driver", "commands.pa"), encoding="utf-8").read())[1]
NAME = f"pado-lang-{VERSION}-" + ("windows-x64" if run.WINDOWS else "linux-arm64" if run.ON_ARM else "linux-x64")
OUT = os.path.join(ROOT, "target", "release-files")
FOLDER = os.path.join(OUT, NAME)
# Every CPU that the system runs on, not the one of this machine.
CPU = "armv8-a" if run.ON_ARM else "x86-64"
PARTS = ["passes", "irreader", "profiledata", "option", "frontendopenmp", "frontenddriver", "coverage", "abi", "symbolize", "x86", "aarch64"]
if run.WINDOWS:
    PARTS += ["lto", "dtlto", "libdriver", "windowsdriver", "debuginfopdb"]
MINGW = os.environ.get("PADO_MINGW", "C:/msys64/mingw64")
# What Clang links each program with, and the libraries of Windows that programs name most.
RUNTIME = ["crt2.o", *(f"lib{n}.a" for n in (
    "mingw32", "mingwex", "msvcrt", "moldname", "kernel32", "advapi32", "shell32", "user32", "synchronization", "ws2_32", "gdi32", "ole32", "oleaut32", "uuid",
    "comdlg32", "comctl32", "winmm", "bcrypt", "crypt32", "ntdll", "iphlpapi", "psapi", "shlwapi", "version", "opengl32", "dwmapi", "winhttp", "secur32"))]


def ask(*what):
    return subprocess.run([run.CONFIG, "--link-static", *what], capture_output=True, text=True, check=True).stdout.split()


# What stands in front of the license texts.
ABOUT = """Pado is under the MIT license: `LICENSE`, one folder up.

Inside of `pado` are parts of these, linked with it:
- LLVM{lld}, https://llvm.org: Apache License 2.0 with LLVM exceptions.
- zlib, https://zlib.net, and Zstandard, https://github.com/facebook/zstd, under its BSD license.
- libstdc++ and libgcc of GCC, https://gcc.gnu.org: GPL 3 with the GCC Runtime Library Exception 3.1, which allows it to link them to a
  program under any license. `pado` was compiled with GCC and LLVM alone.
"""
ABOUT_WINDOWS = """- The C runtime, headers, and winpthreads of mingw-w64, https://www.mingw-w64.org.

`lib` has unchanged files of mingw-w64 and of compiler-rt, a part of LLVM. `pado` links them to the programs that it makes.
`include` has Clang's builtin headers and the mingw-w64 headers needed by `windows.h`, `winsock2.h`, and the C standard library.
"""


def write_stubs():
    """lld asks for every CPU that LLVM was built with. It gets those that `pado` makes programs for."""
    path = os.path.join(run.BUILD, "stubs.h")
    with open(path, "w") as f:
        for cpu in ask("--targets-built"):
            if cpu not in ("X86", "AArch64"):
                f.writelines(f'extern "C" void LLVMInitialize{cpu}{part}() {{}}\n' for part in ("TargetInfo", "Target", "TargetMC", "AsmPrinter", "AsmParser"))
    return path.replace("\\", "/")


def make_pado():
    dev = run.Pado
    run.BUILD = os.path.join(run.BUILD, "release")
    os.makedirs(run.BUILD, exist_ok=True)
    run.make_passes([f'-DPADO_LLD="{write_stubs()}"'] if run.WINDOWS else [])
    run.make_files()
    clang = run.CLANG_LIBS if run.has_clang() else []
    libs = ["pado_files", "pado_passes", *(["lldMinGW", "lldCOFF", "lldCommon"] if run.WINDOWS else []), *clang]
    libs += [n[2:] for n in ask("--libs", *PARTS)]
    # The archives themselves, so that the program does not ask for these as shared libraries. Glibc has `dlopen` in `libdl` before 2.34.
    libs += [":libstdc++.a", ":libzstd.a", ":libz.a"]
    libs += ["psapi", "shell32", "ole32", "uuid", "advapi32", "ws2_32", "ntdll", "version", ":libwinpthread.a"] if run.WINDOWS else ["m", "dl", ":libgcc_eh.a"]
    exe = os.path.join(FOLDER, "pado" + run.EXE)
    folders = [run.BUILD, ask("--libdir")[0]]
    command = [dev, "build", run.SOURCE, f"--target-cpu={CPU}", "-o", exe, *(w for d in folders for w in ("-L", d.replace("\\", "/"))), *(w for n in libs for w in ("-l", n))]
    subprocess.run(command, check=True, env=run.ENV)
    subprocess.run(["strip", exe], check=True)
    return exe


def copy_licenses():
    to = os.path.join(FOLDER, "licenses")
    os.makedirs(to)
    if run.WINDOWS:
        at = os.path.join(MINGW, "share", "licenses")
        files = {"LLVM.txt": "llvm/LICENSE", "lld.txt": "lld/LICENSE", "clang.txt": "clang/LICENSE", "compiler-rt.txt": "compiler-rt/LICENSE", "mingw-w64.txt": "crt/COPYING.MinGW-w64.txt",
                 "mingw-w64-runtime.txt": "crt/COPYING.MinGW-w64-runtime.txt", "winpthreads.txt": "winpthreads/COPYING", "GCC-runtime-exception.txt": "libstdc++/COPYING.RUNTIME",
                 "GPL-3.txt": "libstdc++/COPYING3", "zlib.txt": "zlib/LICENSE", "zstd.txt": "zstd/LICENSE"}
    else:
        at = "/usr/share"
        gcc = sorted(n for n in os.listdir("/usr/share/doc") if re.fullmatch(r"libstdc\+\+-\d+-dev", n))[-1]
        files = {"LLVM.txt": "doc/llvm-23-dev/copyright", "GCC-runtime.txt": f"doc/{gcc}/copyright", "GPL-3.txt": "common-licenses/GPL-3", "Apache-2.0.txt": "common-licenses/Apache-2.0",
                 "zlib.txt": "doc/zlib1g-dev/copyright", "zstd.txt": "doc/libzstd-dev/copyright"}
    for name, path in files.items():
        shutil.copyfile(os.path.join(at, path), os.path.join(to, name))
    with open(os.path.join(to, "README.txt"), "w", encoding="utf-8") as f:
        f.write(ABOUT.format(lld=", Clang, and its linker lld" if run.WINDOWS else (", and Clang" if run.has_clang() else "")) + (ABOUT_WINDOWS if run.WINDOWS else ""))
    shutil.copyfile(os.path.join(ROOT, "LICENSE"), os.path.join(FOLDER, "LICENSE"))


def copy_clang_headers(clang_resource_dir):
    """Packs Clang's own builtin headers (stddef.h, stdarg.h, intrinsics, etc.) for both Windows and Linux."""
    clang_inc_src = os.path.join(clang_resource_dir, "include")
    clang_inc_dst = os.path.join(FOLDER, "include", "clang")
    os.makedirs(clang_inc_dst, exist_ok=True)
    for name in os.listdir(clang_inc_src):
        src = os.path.join(clang_inc_src, name)
        if os.path.isfile(src):
            shutil.copyfile(src, os.path.join(clang_inc_dst, name))


def copy_windows_headers(clang_resource_dir):
    """Packs Clang's builtin headers and the mingw-w64 headers needed by windows.h, winsock2.h, and C standard headers."""
    copy_clang_headers(clang_resource_dir)

    # Compute the exact transitive closure of mingw-w64 headers needed by windows.h, winsock2.h, and C standard headers.
    seed_headers = [
        "assert.h", "ctype.h", "errno.h", "fenv.h", "float.h", "inttypes.h", "iso646.h",
        "limits.h", "locale.h", "math.h", "setjmp.h", "signal.h", "stdalign.h", "stdarg.h",
        "stdatomic.h", "stdbool.h", "stddef.h", "stdint.h", "stdio.h", "stdlib.h", "stdnoreturn.h",
        "string.h", "tgmath.h", "time.h", "uchar.h", "wchar.h", "wctype.h",
        "sys/types.h", "sys/stat.h", "fcntl.h", "io.h", "direct.h", "process.h",
        "malloc.h", "memory.h", "share.h", "unistd.h", "pthread.h",
        "winsock2.h", "ws2tcpip.h", "windows.h",
    ]
    probes = [
        "\n".join(f"#include <{h}>" for h in seed_headers) + "\n",
        # Also probe windows.h standalone (without winsock2.h first) so winsock.h's transitive headers are included.
        "#include <windows.h>\n",
    ]
    mingw_inc = os.path.normcase(os.path.abspath(os.path.join(MINGW, "include")))
    mingw_dst = os.path.join(FOLDER, "include", "mingw")
    os.makedirs(mingw_dst, exist_ok=True)
    for probe in probes:
        res = subprocess.run(
            ["clang", "-x", "c", "-fsyntax-only", "-M", "-"],
            input=probe, capture_output=True, text=True, check=True,
        )
        # Parse Make dependency output (strip target `-.o:` and line-continuation `\`).
        body = res.stdout.split(":", 1)[1].replace("\\\n", " ")
        for tok in body.split():
            norm = os.path.normcase(os.path.abspath(tok))
            if norm.startswith(mingw_inc + os.sep) and os.path.isfile(tok):
                rel = os.path.relpath(tok, os.path.join(MINGW, "include"))
                dst = os.path.join(mingw_dst, rel)
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                shutil.copyfile(tok, dst)


def main():
    shutil.rmtree(FOLDER, ignore_errors=True)
    os.makedirs(FOLDER)
    exe = make_pado()
    if run.WINDOWS:
        os.makedirs(os.path.join(FOLDER, "lib"))
        for name in RUNTIME:
            shutil.copyfile(os.path.join(MINGW, "lib", name), os.path.join(FOLDER, "lib", name))
        clang = subprocess.run(["clang", "--print-resource-dir"], capture_output=True, text=True, check=True).stdout.strip()
        shutil.copyfile(os.path.join(clang, "lib", "windows", "libclang_rt.builtins-x86_64.a"), os.path.join(FOLDER, "lib", "libclang_rt.builtins-x86_64.a"))
        copy_windows_headers(clang)
    elif run.has_clang():
        clang_bin = os.environ.get("PADO_CC", "clang-23")
        clang = subprocess.run([clang_bin, "--print-resource-dir"], capture_output=True, text=True, check=True).stdout.strip()
        copy_clang_headers(clang)
    copy_licenses()
    made = shutil.make_archive(os.path.join(OUT, NAME), "zip" if run.WINDOWS else "gztar", OUT, NAME)
    print(f"{made}: {os.path.getsize(made) / 1e6:.1f} MB; pado alone has {os.path.getsize(exe) / 1e6:.1f} MB")


if __name__ == "__main__":
    main()
