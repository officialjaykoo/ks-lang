// The compiler: `ksc build FILE -o EXE`.

use base.errors.Report
use base.names.Names
use check.heads.Sources
use check.hidden
use check.program
use code.llvm
use code.target
use code.whole.Options
use code.whole.Whole
use driver.objects
use driver.objects.Wanted
use driver.system_windows
use finish.middle.Middle
use mir.program.Program
use parse.loader
use parse.std_files

type Command {
    file: String,
    exe: String,
    libs: List[String],
    dirs: List[String],
    // Where to write the text before and after LLVM, or nothing.
    raw: String,
    ir: String,
}

fn read_command(args: List[String]) -> Option[Command] {
    var made = Command(file: String.new(), exe: String.new(), libs: List.new(), dirs: List.new(), raw: String.new(), ir: String.new())
    if args.len() < 3 || args[1].as_str() != "build" { return None }
    made.file = args[2].copy()
    var i = 3usize
    while i < args.len() {
        let arg = args[i].as_str()
        let next = if i + 1 < args.len() { args[i + 1].copy() } else { return None }
        if arg == "-o" { made.exe = next } else if arg == "-l" { made.libs.push(move next) } else if arg == "-L" { made.dirs.push(move next) } else if arg == "--raw" { made.raw = next } else if arg == "--emit-llvm" { made.ir = next } else { return None }
        i += 2
    }
    if made.exe.is_empty() { None } else { Some(made) }
}

fn std_folder(io: Io, me: Str) -> String {
    match system_windows.variable("KS_STD") {
        Some(folder) => return folder,
        None => {}
    }
    var end = 0usize
    for (i, byte) in me.as_bytes().iter().enumerate() { if byte == 47 || byte == 92 { end = i + 1 } }
    f"{me[checked ..end]}std".to_string()
}

fn show(io: Io, path: Str, src: Str, of: Report) {
    var (line, start) = (1usize, 0usize)
    for (i, byte) in src.as_bytes().iter().enumerate() {
        if i >= of.span.start.to_usize() { break }
        if byte == 10 {
            line += 1
            start = i + 1
        }
    }
    io.eprintln(f"{path}:{line}:{of.span.start.to_usize() - start + 1}: {of.code}: {of.message}".to_string().as_str())
    match of.hint {
        Some(hint) => io.eprintln(f"  help: {hint}".to_string().as_str()),
        None => {}
    }
}

fn main() {
    let io = BlockingIo.new()
    let args = io.args()
    match read_command(args) {
        Some(command) => system_windows.exit(build(io, args[checked 0].as_str(), command)),
        None => {
            io.eprintln("usage: ksc build FILE -o EXE [-l LIB] [-L FOLDER]")
            system_windows.exit(2)
        }
    }
}

fn fail(io: Io, why: Str) -> i32 {
    io.eprintln(why)
    1
}

fn build(io: BlockingIo, me: Str, command: Command) -> i32 {
    let src = match io.read_file(command.file.as_str()) {
        Ok(text) => text,
        Err(_) => return fail(io, f"cannot read `{command.file}`".to_string().as_str()),
    }
    var all = Names.new()
    let std = std_files.load(io, std_folder(io, me).as_str(), true, &all)
    let s = Sources(std: std, program: loader.load(io, command.file.as_str(), move src, &all))
    if !s.program.errors.is_empty() {
        for of in s.program.errors { show(io, of.path.as_str(), io.read_file(of.path.as_str()).unwrap_or("".to_string()).as_str(), of.report) }
        return 1
    }
    var checked_program = program.check_program(s, all)
    hidden.add(&checked_program.heads, &checked_program.bodies, s)
    var p = Program.of(move checked_program, s)
    var middle = Middle.new()
    // The pass `ks-base-cases` does them: `finish/base_cases.ks` made binary-trees 5% slower, and a tree of four 9%.
    middle.peels = false
    let reports = middle.run(&p, s, all)
    if !reports.is_empty() {
        for of in reports {
            let at = if of.0 < s.program.modules.len() { of.0 } else { 0 }
            show(io, s.program.modules[checked at].path.as_str(), s.program.modules[checked at].file.src.as_str(), of.1)
        }
        return 1
    }
    let (cpu, features) = llvm.host()
    let has_avx2 = target.has(features.as_str(), "avx2")
    // For tests: another size of a module, for each program.
    let module_size = system_windows.variable("KSC_SPLIT").unwrap_or("0".to_string()).try_parse_usize().unwrap_or(0).wrapping_to_u32()
    let whole = Whole.of(move p, move middle, move s, move all, Options(cpu: cpu, features: features, has_avx2: has_avx2, module_size: module_size))
    let made = match objects.make(io, whole, Wanted(exe: command.exe.copy(), raw: command.raw.copy(), ir: command.ir.copy())) {
        Ok(made) => made,
        Err(why) => return fail(io, why.as_str()),
    }
    if !made.open.is_empty() {
        for of in made.open { io.eprintln(f"no code yet for {of}".to_string().as_str()) }
        return 3
    }
    var parts = List[String].new()
    // The names of many objects can be longer than a command line.
    let list = f"{command.exe}.objects".to_string()
    if made.paths.len() > 1 {
        var lines = String.new()
        for path in made.paths {
            let name = path.replaced("\\", "/")
            lines.write_format(f"\"{name}\"\n")
        }
        io.write_file(list.as_str(), lines.as_str()).unwrap()
        parts.push(f"@{list}".to_string())
    } else { for path in made.paths { parts.push(path.copy()) } }
    for dir in command.dirs { parts.push(f"-L{dir}".to_string()) }
    for lib in command.libs { parts.push(f"-l{lib}".to_string()) }
    for word in ["-lsynchronization", "-lws2_32", "-Wl,--no-insert-timestamp", "-o"][..] { parts.push(word.to_string()) }
    parts.push(command.exe.copy())
    let linker = system_windows.variable("KS_CC").unwrap_or("clang".to_string())
    let code = system_windows.run(linker.as_str(), parts)
    objects.remove(made)
    system_windows.remove(list.as_str())
    match code {
        Some(code) => if code != 0 { fail(io, "the linker failed") } else { 0 },
        None => fail(io, f"cannot run `{linker}`".to_string().as_str()),
    }
}
