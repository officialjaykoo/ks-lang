// Checks every body of std, for each system: see `check/std_bodies.ks`.

use base.names.Names
use check.decls.IN_STD
use check.heads.Sources
use check.hidden
use check.program
use finish.middle.Middle
use mir.program.Program
use parse.files
use parse.loader
use parse.std_files

// The number of functions of std without arguments that fit, and of errors in the others or in their proofs.
fn check_all(io: Io, system: Str) -> (usize, usize) {
    var all = Names.new()
    let std = std_files.load(io, "std", system, &all)
    var modules = List[loader.Module].with_capacity(1)
    // The index of a `Table`.
    let text = "@derive(Id) pub type Row { n: u32 }\nfn main() {}\n"
    modules.push(loader.Module(name: "m".to_string(), package: 0, path: "m.ks".to_string(), file: files.parse_file(text.to_string(), &all), uses: List.new()))
    let s = Sources(std: std, program: loader.Program(modules: modules, packages: List.new(), errors: List.new()))
    var found = program.check_std(s, all)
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
