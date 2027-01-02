"""Tests an archive of `scripts/release.py`, on a system that has nothing of Pado or LLVM.

    python scripts/release_test.py ARCHIVE
"""
import os
import shutil
import subprocess
import sys
import tempfile

WINDOWS = sys.platform == "win32"
EXE = ".exe" if WINDOWS else ""
PROGRAMS = {
    "hello": ("""fn main() {
    let io = BlockingIo.new()
    io.println(f"hello {40 + 2}")
}
""", "hello 42"),
    "threads": ("""fn main() {
    let io = BlockingIo.new()
    let total = par for i in 0..1000000 reduce(+: 0) { i * i % 7 }
    let big = 123456789012345678901234567890i128 / 987654321i128
    io.println(f"{total} {big}")
}
""", "1999998 124999998873437499901"),
    "net": ("""use std.net.SocketAddr
use std.net.TcpListener
use std.thread.thread_spawn

fn echo(io: Io, listener: TcpListener) -> Result[(), IoError] {
    let stream = io.tcp_accept(listener)?
    var buf = List[u8].filled(4, 0)
    let n = io.tcp_read(stream, buf.as_slice_mut())?
    io.tcp_write_all(stream, buf[checked ..n])
}

fn main() {
    let io = BlockingIo.new()
    let listener = io.tcp_listen(SocketAddr.v4(127, 0, 0, 1, 0), 16).unwrap()
    let addr = io.tcp_local_addr(listener).unwrap()
    let other = thread_spawn(fn[move io, move listener]() => echo(io, listener).unwrap())
    let stream = io.tcp_connect(addr).unwrap()
    io.tcp_write_all(stream, "ping".as_bytes()).unwrap()
    var buf = List[u8].filled(4, 0)
    let n = io.tcp_read(stream, buf.as_slice_mut()).unwrap()
    other.join()
    io.println(f"{n} {buf[checked 0]}")
}
""", "4 112"),
}


def main():
    # A space and a letter that is not ASCII, as in many names of users.
    folder = os.path.join(tempfile.mkdtemp(), "a b é")
    shutil.unpack_archive(sys.argv[1], folder)
    pado = os.path.join(folder, os.listdir(folder)[0], "pado" + EXE)
    env = {k: v for k, v in os.environ.items() if not k.startswith(("PADO_", "LD_"))}
    env["PATH"] = os.path.join(os.environ["SystemRoot"], "System32") if WINDOWS else "/usr/bin:/bin"

    def run(*words, code=0):
        r = subprocess.run(words, capture_output=True, text=True, encoding="utf-8", env=env, cwd=folder, timeout=300)
        print(">", *words[1:], "\n", (r.stdout + r.stderr).strip())
        assert r.returncode == code, r.returncode
        return (r.stdout or r.stderr).strip()

    run(pado, "version")
    for name, (text, output) in PROGRAMS.items():
        with open(os.path.join(folder, name + ".pa"), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        assert run(pado, "run", name + ".pa") == output
        for more in ([], ["-g"]):
            run(pado, "build", name + ".pa", *more)
            assert run(os.path.join(folder, name + EXE)) == output
    run(pado, "new", "project")
    if not WINDOWS:
        env["PATH"] = folder
        assert "no C compiler found" in run(pado, "build", "hello.pa", code=1)
    print("all right")


if __name__ == "__main__":
    main()
