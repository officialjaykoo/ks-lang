import json, os, subprocess, sys, tempfile
ksc, out = os.path.abspath(sys.argv[1]), sys.argv[2]
root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
folder = os.path.join(root, "bench", "mir", "programs")
names = [n for n in sorted(os.listdir(folder)) if n.endswith(".ks") and not n.startswith("wrong_")][::9]
made = {}
with tempfile.TemporaryDirectory() as t:
    for n in names:
        exe = os.path.join(t, n[:-3])
        b = subprocess.run([ksc, "build", os.path.join(folder, n), "-o", exe], capture_output=True, text=True)
        if b.returncode:
            made[n] = ["build", b.stdout[-800:], b.stderr[-800:]]
            continue
        try:
            r = subprocess.run([exe], capture_output=True, timeout=60)
            made[n] = ["signal" if r.returncode < 0 else r.returncode, r.stdout.decode("latin1"), r.stderr.decode("latin1")]
        except subprocess.TimeoutExpired:
            made[n] = ["timeout", "", ""]
json.dump(made, open(out, "w"))
print(len(made), "programs,", sum(v[0] == "build" for v in made.values()), "not built")
if len(sys.argv) > 3:
    want, bad = json.load(open(sys.argv[3])), 0
    for n in names:
        if made[n] != want[n]:
            bad += 1
            print("==", n, "\n--- found", str(made[n])[:900], "\n--- expected", str(want[n])[:900])
    print(len(names) - bad, "same,", bad, "different")
    sys.exit(bad != 0)
