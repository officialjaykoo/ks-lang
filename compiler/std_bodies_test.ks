// Checks every body of std, for each system: see `check/body/std_bodies.ks`.

use base.names.Names
use check.decl.decls.IN_STD
use check.decl.heads.Sources
use check.body.hidden
use check.check_program
use finish.compile_pipeline.Middle
use mir.lower_program.Program
use parse.loader
use parse.std_files

// The number of functions of std without arguments that fit, and of errors in the others or in their proofs.
fn check_all(io: Io, system: Str) -> (usize, usize) {
    var all = Names.new()
    let std = std_files.load(io, "std", system, &all)
    // A format that is written and read, and the index of a `Table`.
    var text = io.read_file("tests/data/words.ks").unwrap()
    text.push_str("@derive(Id) pub type Row { n: u32 }\nfn main() {}\n")
    let made = loader.load(io, "tests/data/words.ks", move text, &all)
    let s = Sources(std: std, program: made)
    var found = check_program.check_std(s, all)
    let left = found.heads.left_std.clone()
    for of in left {
        let row = found.heads.decls.rows[checked of]
        io.eprintln(f"{system}: std/{s.std[checked row.file.index()].name}.ks: no arguments fit `{all.name(row.name)}`")
    }
    var reports = found.reports.clone()
    if reports.is_empty() {
        hidden.add(&found.heads, &found.bodies, s)
        var p = Program.of(move found, s)
        var middle = Middle.new()
        middle.peels = false
        reports = middle.run(&p, s, all)
    }
    for (module, report) in reports {
        let at = report.span.start.to_usize()
        if module < IN_STD {
            io.eprintln(f"{system}: {report.message}")
            continue
        }
        let of = module - IN_STD
        var line = 1usize
        for byte in s.std[checked of].file.src.as_bytes()[checked ..at] { if byte == 10 { line += 1 } }
        io.eprintln(f"{system}: std/{s.std[checked of].name}.ks:{line}: {report.message}")
    }
    (left.len(), reports.len())
}

@test
fn std_for_windows() { assert(check_all(BlockingIo.new(), "windows") == (0, 0)) }

@test
fn std_for_linux() { assert(check_all(BlockingIo.new(), "linux_x86") == (0, 0)) }

@test
fn std_for_linux_on_arm() { assert(check_all(BlockingIo.new(), "linux_arm") == (0, 0)) }
