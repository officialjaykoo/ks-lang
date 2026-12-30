import os, subprocess, tempfile
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ksc = os.path.join(root, "bench", "code", "build", "ksc-ks")
bad = 0
def sh(*c, **k):
    r = subprocess.run(c, capture_output=True, text=True, timeout=120, **k)
    return r.returncode, r.stdout, r.stderr
def check(name, ok, *more):
    global bad
    bad += not ok
    print("ok  " if ok else "BAD ", name, "" if ok else more, flush=True)
P = {}
P["deep"] = ('''use std.thread.thread_spawn
fn deep(n: i64, a: i64) -> i64 { if n == 0 { a } else { deep(n - 1, a + n).wrapping_mul(3) - (n & a) & 0xFFFFFFFF } }
fn main() {
    let io = BlockingIo.new()
    let one = deep(60000, 1)
    let t = thread_spawn(fn() { deep(60000, 1) })
    let two = t.join()
    let three = par for i in 0..64 reduce(+: 0) { deep(60000, 1 + i - i) }
    io.println(f"{one == two} {three == one * 64}")
}
''', "true true\n")
P["files"] = ('''fn main() {
    let io = BlockingIo.new()
    let _ = io.write_file("x.txt", "one\\ntwo\\n")
    io.println(io.read_file("x.txt").unwrap().as_str())
    let gone = io.read_file("none.txt").is_err()
    io.println(f"{gone} {io.args().len()}")
    io.eprintln("to errors")
}
''', "one\ntwo\n\ntrue 1\n")
P["stop"] = ('''fn main() {
    let list = List[i64].filled(3, 1)
    let n = BlockingIo.new().args().len() + 4
    BlockingIo.new().println("before")
    BlockingIo.new().println(f"{list[checked n]}")
}
''', "before\n")
with tempfile.TemporaryDirectory() as t:
    for name, (src, want) in P.items():
        path = os.path.join(t, name + ".ks")
        open(path, "w").write(src)
        for more in [], ["-g"], ["--target-cpu=armv8-a"]:
            exe = os.path.join(t, name)
            b = sh(ksc, "build", path, "-o", exe, *more)
            if b[0]:
                check(name + " build", False, b)
                break
            r = sh(exe, cwd=t)
            check(f"{name} {more}", r[1] == want and (r[0] == 0) == (name != "stop"), r)
            if name == "stop": print("    ", r[0], r[2].strip())
        if b[0] == 0:
            check(name + " signature", sh("codesign", "-v", exe)[0] == 0)
    exe = os.path.join(t, "stop")
    sh(ksc, "build", os.path.join(t, "stop.ks"), "-o", exe, "-g")
    d = sh("dwarfdump", "--debug-line", exe + ".dSYM")
    check("dSYM has lines", "stop.ks" in d[1], d[0], d[1][:300], d[2][:300])
    v = sh("otool", "-l", exe)[1]
    check("minimum version", "minos 14.4" in v, v[:200])
    check("no x86", "no programs for this system" in sh(ksc, "build", os.path.join(t, "stop.ks"), "--target-cpu=x86-64")[2])
    r = sh(ksc, "run", os.path.join(t, "stop.ks")); print("     run says", r)
    r = sh(ksc, "test", os.path.join(root, "tmp_mac", "tests.ks")); print("     test says", r)
    check("doc", sh(ksc, "doc", "loops")[0] == 0)
    e = dict(os.environ, KS_CC="clang")
    b = sh(ksc, "build", os.path.join(t, "files.ks"), "-o", os.path.join(t, "apple"), env=e)
    check("with Apple's clang", b[0] == 0 and sh(os.path.join(t, "apple"), cwd=t)[0] == 0, b); print("    ", b)
    check("cache", os.path.isdir(os.path.expanduser("~/Library/Caches")), "")
    print("     cache:", sh("find", os.path.expanduser("~/Library/Caches"), "-maxdepth", "3", "-name", "*ksc*"))
raise SystemExit(bad != 0)
