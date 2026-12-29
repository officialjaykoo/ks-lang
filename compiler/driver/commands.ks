// What the commands do. Each gives the last line of what went wrong, without `error: `, which is empty if all was said.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.names
use base.names.Names
use check.heads.Sources
use check.hidden
use check.program
use code.llvm
use code.target
use code.whole.Overflow
use code.whole.Target
use code.whole.Whole
use driver.links
use driver.objects
use driver.objects.Wanted
use driver.options.Command
use driver.options.Options
use driver.show
use driver.show.Shown
use driver.system_windows
use finish.middle.Middle
use finish.waits.IN_STD
use mir.program.Program
use parse.loader
use parse.std_files
use parse.tree.NONE
use prove.unproven.What

pub comptime let VERSION: Str = "0.0.1"

// A program without an error, as far as `check` looks.
type Checked {
    p: Program,
    middle: Middle,
    s: Sources,
    all: Names,
}

fn std_folder() -> String {
    match system_windows.variable("KS_STD") {
        Some(folder) => return folder,
        None => {}
    }
    f"{system_windows.folder_of(system_windows.own_path().as_str())}std".to_string()
}

fn say(io: BlockingIo, errors: List[Shown], is_json: bool) {
    io.eprint(show.all(errors, is_json).as_str())
}

// An error about the whole program.
fn placeless(path: Str, code: Code, message: Str, move hint: Option[String]) -> List[Shown] {
    var made = List[Shown].new()
    made.push(Shown(path: path.to_string(), src: None, report: Report.new(code, message, move hint, Span(start: 0, end: 0))))
    made
}

fn shown(s: Sources, module: usize, report: Report) -> Shown {
    if module >= IN_STD {
        let file = module - IN_STD
        return Shown(path: f"std/{std_files.name(file, true)}.ks".to_string(), src: Some(s.file(file).src.copy()), report: report.copy())
    }
    Shown(path: s.program.modules[checked module].path.copy(), src: Some(s.program.modules[checked module].file.src.copy()), report: report.copy())
}

fn check_all(io: BlockingIo, o: Options) -> Result[Checked, String] {
    let src = match io.read_file(o.file.as_str()) {
        Ok(text) => text,
        Err(of) => {
            let why = match of {
                IoError.NotFound => "there is no such file",
                IoError.InvalidUtf8 => "it is not UTF-8",
                _ => "the system does not allow it",
            }
            say(io, placeless(o.file.as_str(), Code.E0020, f"reading {o.file}: {why}".to_string().as_str(), None), o.is_json)
            return Err(String.new())
        }
    }
    var all = Names.new()
    let std = std_files.load(io, std_folder().as_str(), true, &all)
    let s = Sources(std: std, program: loader.load(io, o.file.as_str(), move src, &all))
    if !s.program.errors.is_empty() {
        var errors = List[Shown].new()
        for of in s.program.errors {
            var text = String.new()
            for module in s.program.modules { if module.path == of.path { text = module.file.src.copy() } }
            errors.push(Shown(path: of.path.copy(), src: Some(text), report: of.report.copy()))
        }
        say(io, errors, o.is_json)
        return Err(String.new())
    }
    var checked_program = program.check_program(s, all)
    hidden.add(&checked_program.heads, &checked_program.bodies, s)
    var p = Program.of(move checked_program, s)
    var middle = Middle.new()
    // The pass `ks-base-cases` does them: `finish/base_cases.ks` made binary-trees 5% slower, and a tree of four 9%.
    middle.peels = false
    middle.keeps_meant = o.lists_unproven
    let reports = middle.run(&p, s, all)
    if !reports.is_empty() {
        var errors = List[Shown].new()
        for of in reports { errors.push(shown(s, of.0, of.1)) }
        say(io, errors, o.is_json)
        return Err(String.new())
    }
    Ok(Checked(p: p, middle: middle, s: s, all: all))
}

fn kind_name(of: What) -> Str {
    match of {
        What.Call => "call",
        What.Requires => "requires",
        What.Index => "index",
        What.Slice => "slice",
        What.Simd => "simd",
        What.Divide => "divide",
    }
}

// The accesses that need a check when the program runs. Those with `checked` in the program are only counted.
fn list_unproven(io: BlockingIo, o: Options, of: Checked) {
    var (lines, meant) = (List[(usize, u32, String)].new(), List[(usize, u32, String)].new())
    for one in of.middle.missing {
        let src = of.s.program.modules[checked one.module].file.src.as_str()
        let path = of.s.program.modules[checked one.module].path.replaced("\\", "/")
        let (line, column) = show.line_and_column(src, one.span.start)
        var text = String.new()
        if o.is_json {
            text.push_str("{\"file\":")
            show.quote(path.as_str(), &text)
            text.write_format(f",\"line\":{line},\"col\":{column},\"kind\":\"{kind_name(one.what)}\",\"missing\":")
            show.quote(one.missing.as_str(), &text)
            text.push_str(",\"note\":")
            if one.note.is_empty() { text.push_str("null") } else { show.quote(one.note.as_str(), &text) }
            text.push('}')
        } else {
            text.write_format(f"{path}:{line}:{column}: {kind_name(one.what)}: cannot prove `{one.missing}`")
            if !one.note.is_empty() { text.write_format(f"  ({one.note})") }
        }
        // Instances of a generic function have the same ones.
        let list = if one.is_meant { 1 } else { 0 }
        let is_new = if list == 1 { !meant.iter().any(fn(other) => other.2 == text) } else { !lines.iter().any(fn(other) => other.2 == text) }
        if !is_new { continue }
        if list == 1 { meant.push((one.module, one.span.start, text)) } else { lines.push((one.module, one.span.start, text)) }
    }
    lines.sort_by_key(fn(line) => (line.0, line.1))
    var all = String.new()
    for line in lines { all.write_format(f"{line.2}\n") }
    if !o.is_json {
        all.write_format(f"runtime checks left: {lines.len()}")
        if !meant.is_empty() { all.write_format(f", and {meant.len()} with `checked`") }
        all.push('\n')
    }
    io.print(all.as_str())
}

pub fn check(io: BlockingIo, o: Options) -> Result[(), String] {
    let found = check_all(io, o)?
    if o.lists_unproven { list_unproven(io, o, found) }
    Ok(())
}

fn target_of(o: Options) -> Result[(String, String, bool), String] {
    if o.cpu.is_empty() || o.cpu.as_str() == "native" {
        let (cpu, features) = llvm.host()
        let has_avx2 = target.has(features.as_str(), "avx2")
        return Ok((cpu, features, has_avx2))
    }
    if !target.CPUS[..].iter().any(fn(name) => name == o.cpu.as_str()) {
        return Err(f"unknown --target-cpu `{o.cpu}` (expected `native`, `x86-64`, `x86-64-v2`, `x86-64-v3`, or `x86-64-v4`)".to_string())
    }
    Ok((o.cpu.copy(), String.new(), o.cpu.as_str() == "x86-64-v3" || o.cpu.as_str() == "x86-64-v4"))
}

// Makes the program.
fn compile(io: BlockingIo, o: Options, exe: Str) -> Result[(), String] {
    let (cpu, features, has_avx2) = target_of(o)?
    let found = check_all(io, o)?
    // For tests: another size of a module, for each program.
    let module_size = system_windows.variable("KSC_SPLIT").unwrap_or("0".to_string()).try_parse_usize().unwrap_or(0).wrapping_to_u32()
    let tests = o.command == Command.Test
    let whole = Whole.of(move found.p, move found.middle, move found.s, move found.all, Target(cpu: cpu, features: features, has_avx2: has_avx2, module_size: module_size, overflow: o.overflow, counts: o.counts))
    if !tests && whole.main == NONE && o.libs.is_empty() {
        let hint = "a program starts at `fn main()`; `ksc check` and `ksc test` need none".to_string()
        say(io, placeless(o.file.as_str(), Code.E0004, f"undefined function `main` in {o.file}".to_string().as_str(), Some(hint)), o.is_json)
        return Err(String.new())
    }
    let ir = if o.emits_llvm { f"{links.without_ending(exe)}.ll".to_string() } else { String.new() }
    let made = objects.make(io, whole, Wanted(exe: exe.to_string(), raw: o.raw.copy(), ir: ir))?
    if !made.open.is_empty() {
        objects.remove(made)
        var text = "no code yet for".to_string()
        for of in made.open { text.write_format(f"\n  {of}") }
        return Err(text)
    }
    let linked = links.link(io, whole, made.paths, o.dirs, o.libs, exe)
    objects.remove(made)
    linked
}

pub fn build(io: BlockingIo, o: Options) -> Result[(), String] {
    let exe = if o.exe.is_empty() { f"{links.without_ending(o.file.as_str())}.exe".to_string() } else { o.exe.copy() }
    compile(io, o, exe.as_str())
}

// A folder of its own for a program that is only run once.
fn own_folder(name: Str) -> String {
    let user = system_windows.variable("TEMP").unwrap_or(".".to_string())
    let made = f"{user}\\{name}_{system_windows.process()}".to_string()
    system_windows.make_folder(made.as_str())
    made
}

fn remove_folder(folder: Str) {
    for file in system_windows.files_in(folder).into_iter() { system_windows.remove(f"{folder}\\{file.name}".to_string().as_str()) }
    system_windows.remove_folder(folder)
}

fn exit_text(code: i32) -> String {
    if code < 0 { f"exit code: 0x{code.wrapping_to_u32():08x}".to_string() } else { f"exit code: {code}".to_string() }
}

fn run_in(io: BlockingIo, o: Options, folder: Str) -> Result[(), String] {
    let exe = f"{folder}\\prog.exe".to_string()
    compile(io, o, exe.as_str())?
    match system_windows.run(exe.as_str(), o.args) {
        Some(code) => if code == 0 { Ok(()) } else { Err(f"program exited with {exit_text(code)}".to_string()) },
        None => Err(f"cannot run {exe}".to_string()),
    }
}

pub fn run(io: BlockingIo, o: Options) -> Result[(), String] {
    let folder = own_folder("ksc_run")
    let result = run_in(io, o, folder.as_str())
    remove_folder(folder.as_str())
    result
}

pub fn test(io: BlockingIo, o: Options) -> Result[(), String] {
    Err("no tests yet".to_string())
}
