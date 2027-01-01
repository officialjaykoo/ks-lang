// What the commands do. Each gives the last line of what went wrong, without `error: `, which is empty if all was said.

use base.errors.Code
use base.errors.Report
use base.errors.Span
use base.names.Names
use base.sha256
use check.decl.heads.Sources
use check.decl.casing
use check.body.hidden
use check.diag.hints
use check.diag.hints.Hint
use check.check_program
use code.debug
use code.llvm
use code.mir_text
use code.modules
use code.target
use code.target.SystemKind
use code.whole.Overflow
use code.whole.Target
use code.whole.Whole
use driver.c_build
use driver.c_header
use driver.link_program
use driver.mem_check_rt
use driver.objects
use driver.objects.Wanted
use driver.options.Command
use driver.options.LibKind
use driver.options.Options
use driver.options.Pgo
use driver.own_files.OwnFiles
use driver.profile.Profile
use driver.show
use driver.show.Shown
use driver.system.System
use driver.time_report
use driver.trace_rt
use driver.time_report.Times
use driver.why_slow
use finish.compile_pipeline.Middle
use mir.lower_program.Program
use parse.loader
use parse.std_files
use parse.tree.NONE
use check.decl.decls.IN_STD
use prove.unproven.What
use std.time.Duration

pub comptime let VERSION: Str = "0.0.3"

// A program without an error, as far as `check` looks.
type Checked {
    p: Program,
    middle: Middle,
    s: Sources,
    all: Names,
    times: Times,
    hints: List[Hint],
}

fn say(io: BlockingIo, errors: List[Shown], is_json: bool) {
    io.eprint(show.all(errors, is_json).as_str())
}

// An error about the whole program.
fn placeless(path: Str, code: Code, message: Str, move hint: Option[String]) -> List[Shown] {
    var made = List[Shown].new()
    made.push(Shown(path: path.to_string(), src: None, is_std: false, report: Report.new(code, message, move hint, Span(start: 0, end: 0))))
    made
}

// The system and the kind of CPU that the program is for. `target_of` gives the error if there are no programs for them.
fn made_for[S: System + Sync](os: S, o: Options) -> SystemKind {
    for of in target.CPUS[..] { if of.0 == o.cpu.as_str() { return os.kind().on(of.3).unwrap_or(os.kind()) } }
    os.kind()
}

fn shown[S: System + Sync](os: S, o: Options, s: Sources, module: usize, report: Report) -> Shown {
    if module >= IN_STD {
        let file = module - IN_STD
        return Shown(path: f"std/{s.std[checked file].name}.ks".to_string(), src: Some(s.std[checked file].file.src.clone()), is_std: true, report: report.clone())
    }
    Shown(path: s.program.modules[checked module].path.clone(), src: Some(s.program.modules[checked module].file.src.clone()), is_std: false, report: report.clone())
}

// Checks a program, where `changed` has other texts for some of its files. Without errors it gives the program.
fn check_with[S: System + Sync](os: S, io: BlockingIo, o: Options, changed: Map[String, String], inout errors: List[Shown]) -> Option[Checked] {
    let start = io.now()
    let own = match OwnFiles.with_std(os, io) {
        Ok(own) => own,
        Err(why) => {
            errors = placeless(o.file.as_str(), Code.E0020, why.as_str(), None)
            return None
        }
    }
    var all = Names.new()
    let std = std_files.parsed(own.std(), made_for(os, o).platform().system, &all, fn(name: Str) -> String => own.find(f"std/{name}".to_string().as_str()).unwrap())
    for file in std { for report in file.file.errors { errors.push(Shown(path: f"std/{file.name}.ks".to_string(), src: Some(file.file.src.clone()), is_std: true, report: report.clone())) } }
    if !errors.is_empty() { return None }
    var before = loader.Program(modules: List.new(), packages: List.new(), errors: List.new())
    let s = Sources(std: std, program: loader.load_with(io, o.file.as_str(), o.packages, o.others, changed, &before, &all).0)
    if !s.program.errors.is_empty() {
        for of in s.program.errors {
            var text = String.new()
            for module in s.program.modules { if module.path == of.path { text = module.file.src.clone() } }
            errors.push(Shown(path: of.path.clone(), src: Some(text), is_std: false, report: of.report.clone()))
        }
        return None
    }
    let loaded = io.now()
    var checked_program = check_program.check_program(s, all)
    var found = if o.shows_hints && checked_program.reports.is_empty() { hints.find(checked_program.heads, checked_program.bodies, s, all) } else { List[Hint].new() }
    let checked_at = io.now()
    // All that comes looks at every type of the program, and such a type leads to ever larger ones.
    if checked_program.heads.has_endless() {
        for of in checked_program.reports { errors.push(shown(os, o, s, of.0, of.1)) }
        return None
    }
    hidden.add(&checked_program.heads, &checked_program.bodies, s)
    var p = Program.of(move checked_program, s)
    p.check_proofs = checks_proofs(os)
    let instances = io.now()
    var middle = Middle.new()
    // The pass `ks-base-cases` does them: `finish/base_cases.ks` made binary-trees 5% slower, and a tree of four 9%.
    middle.peels = false
    middle.keeps_meant = o.lists_unproven
    middle.keeps_std = o.lists_std
    let reports = middle.run(&p, s, all)
    let wrong_names = casing.reports(s, all)
    if !reports.is_empty() || !wrong_names.is_empty() {
        for of in reports { errors.push(shown(os, o, s, of.0, of.1)) }
        for of in wrong_names { errors.push(shown(os, o, s, of.0, of.1)) }
        return None
    }
    if o.shows_hints {
        match casing.file_hint(s, all) {
            Some(hint) => found.insert(0, move hint),
            None => {}
        }
    }
    let none = Duration.from_nanos(0)
    let times = Times(loading: loaded.since(start), checking: checked_at.since(loaded), instances: instances.since(checked_at), proofs: io.now().since(instances), linking: none, total: none, objects: none, threads: 1, modules: 1, kept: 0)
    Some(Checked(p: p, middle: middle, s: s, all: all, times: times, hints: found))
}

fn read_and_check[S: System + Sync](os: S, io: BlockingIo, o: Options, changed: Map[String, String], inout errors: List[Shown]) -> Option[Checked] {
    if changed.contains_key(o.file) { return check_with(os, io, o, changed, &errors) }
    match io.read_file(o.file.as_str()) {
        Ok(text) => {
            var with_root = changed.clone()
            let _ = with_root.insert(o.file.clone(), move text)
            check_with(os, io, o, with_root, &errors)
        }
        Err(of) => {
            let why = match of {
                IoError.NotFound => "there is no such file",
                IoError.InvalidUtf8 => "it is not UTF-8",
                _ => "the system does not allow it",
            }
            errors = placeless(o.file.as_str(), Code.E0020, f"reading {o.file}: {why}".to_string().as_str(), None)
            None
        }
    }
}

pub fn errors_of[S: System + Sync](os: S, io: BlockingIo, o: Options, changed: Map[String, String]) -> List[Shown] {
    var errors = List[Shown].new()
    let _ = read_and_check(os, io, o, changed, &errors)
    errors
}

fn checks_proofs[S: System + Sync](os: S) -> bool {
    match os.variable("KSC_CHECK_PROOFS") {
        Some(v) => v.as_str() == "1",
        None => false,
    }
}

fn check_all[S: System + Sync](os: S, io: BlockingIo, o: Options) -> Result[Checked, String] {
    var errors = List[Shown].new()
    match read_and_check(os, io, o, Map.new(), &errors) {
        Some(found) => Ok(found),
        None => {
            say(io, errors, o.is_json)
            Err(String.new())
        }
    }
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

type Listed {
    path: String,
    line: usize,
    column: usize,
    text: String,
}

// The accesses that need a check when the program runs. Those with `checked` in the program are only counted.
fn list_unproven[S: System + Sync](os: S, io: BlockingIo, o: Options, of: Checked) {
    var (lines, known, meant) = (List[Listed].new(), Set[String].new(), Set[String].new())
    for one in of.middle.missing {
        let is_std = one.module >= IN_STD
        let src = if is_std { of.s.std[checked one.module - IN_STD].file.src.as_str() } else { of.s.program.modules[checked one.module].file.src.as_str() }
        let path = if is_std { f"std/{of.s.std[checked one.module - IN_STD].name}.ks".to_string() } else { of.s.program.modules[checked one.module].path.replaced("\\", "/") }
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
        if one.is_meant { let _ = meant.insert(move text) } else if known.insert(text.clone()) { lines.push(Listed(path: path, line: line, column: column, text: text)) }
    }
    lines.sort_by(fn(a, b) => if a.path != b.path { a.path < b.path } else if a.line != b.line { a.line < b.line } else if a.column != b.column { a.column < b.column } else { a.text < b.text })
    var all = String.new()
    for line in lines { all.write_format(f"{line.text}\n") }
    if !o.is_json {
        all.write_format(f"runtime checks left: {lines.len()}")
        if meant.len() > 0 { all.write_format(f", and {meant.len()} with `checked`") }
        all.push('\n')
    }
    io.print(all.as_str())
}

pub fn check[S: System + Sync](os: S, io: BlockingIo, o: Options) -> Result[(), String] {
    let found = check_all(os, io, o)?
    io.eprint(show.hints(found.hints, found.s.program, o.is_json).as_str())
    if o.lists_unproven { list_unproven(os, io, o, found) }
    if !o.emits_mir { return Ok(()) }
    let (cpu, features) = target_of(os, o)?
    let can = made_for(os, o).platform().cpu.abilities(cpu.as_str(), features.as_str())
    let whole = Whole.of(move found.p, move found.middle, move found.s, move found.all, Target(system: made_for(os, o), cpu: cpu, features: features, can: can, is_host: true, module_size: modules.WHOLE, overflow: o.overflow, counts: false, copies: false, sorts_plainly: false, is_named: true, debug: 0, tests: false, tests_all: false, check_proofs: checks_proofs(os), is_lib: false, is_shared: false, check_memory: false))
    io.print(mir_text.text(whole).as_str())
    Ok(())
}

// The CPU and its features, as LLVM names them.
fn target_of[S: System + Sync](os: S, o: Options) -> Result[(String, String), String] {
    if o.cpu.is_empty() || o.cpu.as_str() == "native" {
        return Ok(llvm.host())
    }
    for of in target.CPUS[..] {
        if of.0 != o.cpu.as_str() { continue }
        if os.kind().on(of.3).is_none() { return Err(f"`--target-cpu={o.cpu}`: there are no programs for this system on ARM yet".to_string()) }
        return Ok((of.1.to_string(), of.2.to_string()))
    }
    Err(f"unknown --target-cpu `{o.cpu}` (expected `native`, `x86-64`, `x86-64-v2`, `x86-64-v3`, `x86-64-v4`, or `armv8-a`)".to_string())
}

// Two functions that `ksc test` compares, and with how many inputs.
type Compared {
    fast: String,
    plain: String,
    cases: usize,
}

// What stands for the program and the options that change its code, for `--pgo`.
fn source_of(o: Options, s: Sources, target: Target) -> String {
    var text = f"{o.debug} {target.cpu} {target.features} {o.counts} {o.sorts_plainly} {o.overflow == Overflow.Stop} {o.overflow == Overflow.StopInStd} {target.check_proofs}".to_string()
    for module in s.program.modules { text.write_format(f"\n{module.file.src.byte_len()} {module.file.src}") }
    sha256.hex(text.as_bytes())
}

// Makes the program `exe`, but the linker puts it at `linked`, with the objects next to it.
fn compile[S: System + Sync](os: S, io: BlockingIo, o: Options, exe: Str, linked: Str) -> Result[List[Compared], String] {
    let (cpu, features) = target_of(os, o)?
    let can = made_for(os, o).platform().cpu.abilities(cpu.as_str(), features.as_str())
    let start = io.now()
    let found = check_all(os, io, o)?
    var times = found.times
    // For tests: another size of a module, for each program, or one module with 0.
    // The remarks are of one module, and need its lines.
    let looks = o.why_slow.is_on || !o.why_slow_file.is_empty()
    let level = if (looks || o.check_memory) && o.debug == 0 { debug.LINES } else { o.debug }
    let module_size = if looks { modules.WHOLE } else { match os.variable("KSC_SPLIT") {
        Some(size) => match size.try_parse_usize() {
            Some(0) => modules.WHOLE,
            Some(number) => number.wrapping_to_u32(),
            None => 0,
        },
        None => 0,
    } }
    let tests = o.command == Command.Test
    let is_lib = o.lib != LibKind.None
    let whole = Whole.of(move found.p, move found.middle, move found.s, move found.all, Target(system: made_for(os, o), cpu: cpu, features: features, can: can, is_host: o.cpu.is_empty() || o.cpu.as_str() == "native", module_size: module_size, overflow: o.overflow, counts: o.counts, copies: os.variable("KSC_NO_IN_PLACE").is_some(), sorts_plainly: o.sorts_plainly, is_named: o.emits_llvm || level != 0, debug: level, tests: tests, tests_all: o.tests_all, check_proofs: checks_proofs(os), is_lib: is_lib, is_shared: o.lib == LibKind.Shared, check_memory: o.check_memory))
    if !tests && !is_lib && whole.main == NONE && o.libs.is_empty() {
        let hint = "a program starts at `fn main()`; `ksc check`, `ksc test`, and `ksc build --lib` need none".to_string()
        say(io, placeless(o.file.as_str(), Code.E0004, f"undefined function `main` in {o.file}".to_string().as_str(), Some(hint)), o.is_json)
        return Err(String.new())
    }
    let header_path = if is_lib { f"{link_program.without_ending(exe)}.h".to_string() } else { String.new() }
    let header_text = if is_lib { c_header.generate(whole, header_path.as_str())? } else { String.new() }
    let ir = if o.emits_llvm { f"{link_program.without_ending(exe)}.ll".to_string() } else { String.new() }
    let profile = if o.pgo == Pgo.Off { Profile.off() } else { Profile.of(os, io, exe, o.pgo == Pgo.Train, source_of(o, whole.s, whole.options))? }
    for warning in profile.warnings { io.eprintln(f"warning: {warning}") }
    let (is_warned, trains) = (!profile.warnings.is_empty(), profile.trains)
    let c_built = c_build.build(os, io, whole, o)?
    let before = io.now()
    var files = List[String].new()
    if looks { for module in whole.s.program.modules { files.push(why_slow.base_name(module.path.as_str()).to_string()) } }
    let wanted = Wanted(exe: linked.to_string(), raw: o.raw.clone(), ir: ir, profile: profile, reports_time: o.reports_time, looks_at: files, extra_ir: c_built.inline_ir)
    let made = objects.make(os, io, whole, wanted)?
    times.objects = io.now().since(before)
    if made.stale > 0 && !is_warned { io.eprintln(f"warning: {made.stale} functions do not match the profile and are optimized without it. Build with `--pgo=train` and run it again") }
    if !made.open.is_empty() {
        objects.remove(os, made)
        var text = "no code yet for".to_string()
        for of in made.open { text.write_format(f"\n  {of}") }
        return Err(text)
    }
    if trains { wanted.profile.start(os, io)? }
    let to_link = io.now()
    var link_paths = made.paths.clone()
    for c_obj in c_built.objects { link_paths.push(c_obj.clone()) }
    if level != 0 && !is_lib {
        link_paths.push(trace_rt.object(os, io, whole.options.system)?)
    }
    if o.check_memory && whole.options.system == SystemKind.Windows {
        link_paths.push(mem_check_rt.object(os, io, whole.options.system)?)
    }
    let result = link_program.link(os, io, whole, link_paths, o, linked)
    objects.remove(os, made)
    result?
    if is_lib && io.write_file(header_path.as_str(), header_text.as_str()).is_err() {
        return Err(f"cannot write `{header_path}`".to_string())
    }
    if o.reports_time {
        times.linking = io.now().since(to_link)
        times.total = io.now().since(start)
        times.threads = made.threads
        times.modules = made.paths.len()
        times.kept = made.kept
        io.eprint(time_report.text(o.file.as_str(), times, made.work).as_str())
    }
    match made.remarks {
        Some(remarks) => {
            let found = why_slow.find(whole, remarks, o.why_slow)
            if o.why_slow.is_on { io.eprint(why_slow.text(o.file.as_str(), found).as_str()) }
            if !o.why_slow_file.is_empty() && io.write_file(o.why_slow_file.as_str(), why_slow.json(found).as_str()).is_err() { return Err(f"cannot write `{o.why_slow_file}`".to_string()) }
        }
        None => {}
    }
    var compared = List[Compared].with_capacity(whole.checks.len())
    for of in whole.checks { compared.push(Compared(fast: of.fast_name.clone(), plain: of.plain_name.clone(), cases: of.cases.len())) }
    Ok(compared)
}

pub fn build[S: System + Sync](os: S, io: BlockingIo, o: Options) -> Result[(), String] {
    let exe = if o.exe.is_empty() {
        let stem = link_program.without_ending(o.file.as_str())
        if o.lib == LibKind.Static {
            f"{stem}.a".to_string()
        } else if o.lib == LibKind.Shared {
            if !os.ending().is_empty() { f"{stem}.dll".to_string() } else { f"{stem}.so".to_string() }
        } else {
            f"{stem}{os.ending()}".to_string()
        }
    } else { o.exe.clone() }
    if os.can_link(exe.as_str()) {
        let _ = compile(os, io, o, exe.as_str(), exe.as_str())?
        return Ok(())
    }
    let folder = own_folder(os, "ksc_link")
    let linked = os.program_in(folder.as_str(), "program")
    let made = compile(os, io, o, exe.as_str(), linked.as_str())
    let is_there = made.is_err() || os.rename(linked.as_str(), exe.as_str())
    remove_folder(os, folder.as_str())
    let _ = made?
    if is_there { Ok(()) } else { Err(f"cannot write `{exe}`".to_string()) }
}

// A folder of its own for a program that is only run once.
fn own_folder[S: System + Sync](os: S, name: Str) -> String {
    let own = f"{name}_{os.process()}".to_string()
    let made = os.inside(os.temporary_folder().as_str(), own.as_str())
    os.make_folder(made.as_str())
    made
}

fn remove_folder[S: System + Sync](os: S, folder: Str) {
    for file in os.files_in(folder).into_iter() { os.remove(os.inside(folder, file.name.as_str()).as_str()) }
    os.remove_folder(folder)
}

fn run_in[S: System + Sync](os: S, io: BlockingIo, o: Options, folder: Str) -> Result[(), String] {
    let exe = os.program_in(folder, "prog")
    let _ = compile(os, io, o, exe.as_str(), exe.as_str())?
    match os.run(exe.as_str(), o.args) {
        Some(code) => if code == 0 { Ok(()) } else { Err(f"program exited with {os.exit_text(code)}".to_string()) },
        None => Err(f"cannot run {exe}".to_string()),
    }
}

pub fn run[S: System + Sync](os: S, io: BlockingIo, o: Options) -> Result[(), String] {
    let folder = own_folder(os, "ksc_run")
    let result = run_in(os, io, o, folder.as_str())
    remove_folder(os, folder.as_str())
    result
}

// What one of the two functions gives for a case, or the inputs: the text behind `head` in what the program prints.
fn output_of[S: System + Sync](os: S, io: BlockingIo, exe: Str, number: usize, case: usize, side: usize, head: Str) -> Option[String] {
    var args = List[String].new()
    args.push("--__ks-ref-case".to_string())
    for of in [number, case, side][..] { args.push(f"{of}".to_string()) }
    let path = f"{exe}.txt".to_string()
    if os.run_into(exe, args, path.as_str()).unwrap_or(-1) != 0 { return None }
    let all = io.read_file(path.as_str()).ok()?
    for line in all.lines() {
        match line.strip_prefix(head) {
            Some(rest) => return Some(rest.to_string()),
            None => {}
        }
    }
    Some("<ok>".to_string())
}

// Says at which inputs one of the two functions stopped the program.
fn say_stopped[S: System + Sync](os: S, io: BlockingIo, exe: Str, number: usize, of: Compared) {
    for case in 0..of.cases {
        if output_of(os, io, exe, number, case, 0, "").is_some() { continue }
        let inputs = output_of(os, io, exe, number, case, 3, "INPUTS:").unwrap_or(f"case #{case}".to_string())
        let fast = output_of(os, io, exe, number, case, 1, "VALUE:").unwrap_or("<aborted>".to_string())
        let plain = output_of(os, io, exe, number, case, 2, "VALUE:").unwrap_or("<aborted>".to_string())
        return io.print(f"FAIL @reference: {of.fast} vs {of.plain}\n  inputs: {inputs}\n  {of.fast}: {fast}\n  {of.plain}: {plain}\n")
    }
    io.print(f"FAIL @reference: {of.fast} vs {of.plain} (<aborted>)\n")
}

fn test_in[S: System + Sync](os: S, io: BlockingIo, o: Options, folder: Str) -> Result[(), String] {
    let exe = os.program_in(folder, "tests")
    let compared = compile(os, io, o, exe.as_str(), exe.as_str())?
    let code = match os.run(exe.as_str(), List.new()) {
        Some(code) => code,
        None => return Err(f"cannot run {exe}".to_string()),
    }
    var is_right = true
    var args = List[String].with_capacity(2)
    for (i, of) in compared.iter().enumerate() {
        args.clear()
        args.push("--__ks-ref-all".to_string())
        args.push(f"{i}".to_string())
        let found = os.run(exe.as_str(), args).unwrap_or(1)
        if found == 0 { continue }
        is_right = false
        // With another result the program has said it.
        if found != 2 { say_stopped(os, io, exe.as_str(), i, of) }
    }
    if code != 0 { return Err(f"test suite failed with {os.exit_text(code)}".to_string()) }
    if is_right { Ok(()) } else { Err("@reference equivalence check failed".to_string()) }
}

pub fn test[S: System + Sync](os: S, io: BlockingIo, o: Options) -> Result[(), String] {
    let folder = own_folder(os, "ksc_test")
    let result = test_in(os, io, o, folder.as_str())
    remove_folder(os, folder.as_str())
    result
}
