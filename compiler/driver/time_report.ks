// `--time-report`: how long each part of a build took, and which functions are the largest.

use std.time.Duration

// How many of the largest functions it shows.
comptime let SHOWN: usize = 10

// What one thread of `objects.ks` did, or all of them.
pub type Work {
    pub text: Duration,
    pub passes: Duration,
    pub object: Duration,
    // The functions of the modules, with the number of their instructions.
    pub functions: List[(String, usize)],
}

impl Work {
    pub fn new() -> Work {
        Work(text: Duration.from_nanos(0), passes: Duration.from_nanos(0), object: Duration.from_nanos(0), functions: List.new())
    }

    pub fn add(inout self, other: Work) {
        self.text = sum(self.text, other.text)
        self.passes = sum(self.passes, other.passes)
        self.object = sum(self.object, other.object)
        for of in other.functions { self.functions.push((of.0.copy(), of.1)) }
        self.functions.sort_by(fn(a, b) => a.1 > b.1 || (a.1 == b.1 && a.0 < b.0))
        while self.functions.len() > SHOWN { let _ = self.functions.pop() }
    }

    // Counts the instructions in the text of a module: each has a line behind two spaces. `shown` has the names for people.
    pub fn count(inout self, text: Str, shown: Map[String, String]) {
        var name = String.new()
        var count = 0usize
        for line in text.split("\n") {
            if line.starts_with("define ") {
                let from = line.find("@").unwrap_or(0)
                let rest = line[checked from..]
                name = rest[checked ..rest.find("(").unwrap_or(rest.byte_len())].replaced("@", "").replaced("\"", "")
                count = 0
            } else if line == "}" { self.functions.push((match shown.get(name.copy()) { Some(of) => of.copy(), None => name.copy() }, count)) } else if line.starts_with("  ") && !line.starts_with("   ") { count += 1 }
        }
    }
}

pub fn sum(a: Duration, b: Duration) -> Duration {
    Duration.from_nanos(a.as_nanos().wrapping_add(b.as_nanos()))
}

// All of a build but its objects.
pub type Times {
    pub loading: Duration,
    pub checking: Duration,
    pub instances: Duration,
    pub proofs: Duration,
    pub linking: Duration,
    pub total: Duration,
    // From the start of the first object to the end of the last one, and on how many threads.
    pub objects: Duration,
    pub threads: usize,
    pub modules: usize,
    pub kept: usize,
}

pub fn text(path: Str, times: Times, work: Work) -> String {
    let total = times.total.as_secs_f64() * 1000.0
    var made = f"=== ksc time report ({path}) ===\n".to_string()
    let (phase, time, share) = ("Phase", "Time (ms)", "%")
    made.write_format(f"{phase:<28} {time:>10} {share:>7}\n")
    let rows = [
        ("module loading + parsing", times.loading), ("semantic check", times.checking), ("monomorphization", times.instances), ("MIR and proofs", times.proofs),
        ("LLVM IR generation", work.text), ("LLVM optimization pipeline", work.passes), ("object emission", work.object), ("linking (clang)", times.linking), ("total", times.total),
    ]
    for (name, of) in rows[..] {
        let time = of.as_secs_f64() * 1000.0
        let part = if total > 0.0 { time / total * 100.0 } else { 0.0 }
        made.write_format(f"{name:<28} {time:>10.1} {part:>6.1}%\n")
    }
    if times.modules > 1 {
        made.write_format(f"The three phases of LLVM are sums over {times.modules} modules on {times.threads} threads. All of it took {times.objects.as_secs_f64() * 1000.0:.1} ms.\n")
        made.write_format(f"The objects of {times.kept} modules are from an earlier build.\n")
    }
    made.write_format(f"\nTop {work.functions.len()} largest LLVM IR functions (pre-opt):\n")
    for (i, of) in work.functions.iter().enumerate() { made.write_format(f"  {i + 1:>2}. {of.1:>6} insts  {of.0}\n") }
    made
}
