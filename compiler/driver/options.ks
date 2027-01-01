// The command line.

use code.debug
use code.whole.Overflow
use driver.manifest.CPackage
use driver.why_slow.Mode
use parse.loader.Extra
use parse.loader.Package

@derive(Copy, Eq)
pub enum Command { Build, Run, Test, Check, Fix }

@derive(Copy, Eq)
pub enum Pgo { Off, Train, Use }

@derive(Copy, Eq)
pub enum LibKind { None, Shared, Static }

pub type Options {
    pub command: Command,
    // Empty if the command line has none: `project.enter` finds it then.
    pub file: String,
    // Of a project: the modules to look at even if no `use` names them, and whether to run the tests of all modules, not only of the first.
    pub others: List[Extra],
    // That of the file and all that it needs, or none if it has no dependencies.
    pub packages: List[Package],
    // C sources declared in `[c]` of the root package and its dependencies.
    pub c_packages: List[CPackage],
    pub tests_all: bool,
    pub exe: String,
    pub libs: List[String],
    pub dirs: List[String],
    // Writes the text of LLVM after its passes, and with a name the one in front of them.
    pub emits_llvm: bool,
    pub raw: String,
    pub is_json: bool,
    // Of `fix`: only shows what it would change, and takes fixes that may be wrong too.
    pub is_dry: bool,
    pub takes_unsure: bool,
    // The checks that are left.
    pub lists_unproven: bool,
    // Also those of std.
    pub lists_std: bool,
    // Of `check`: says where a faster way is certain.
    pub shows_hints: bool,
    // Of `check`: writes the MIR.
    pub emits_mir: bool,
    // Without the sorts that use AVX2.
    pub sorts_plainly: bool,
    pub counts: bool,
    // `debug.LINES` or `debug.ALL`, or 0.
    pub debug: u32,
    pub pgo: Pgo,
    pub reports_time: bool,
    pub why_slow: Mode,
    // Where to write what `why_slow` finds as JSON, or nothing.
    pub why_slow_file: String,
    pub overflow: Overflow,
    // Check memory errors (`--check-memory`: ASan on Linux, guard-page allocator on Windows).
    pub check_memory: bool,
    // The CPU, or nothing for this one.
    pub cpu: String,
    // Library output mode for `ksc build --lib` / `--lib=static`.
    pub lib: LibKind,
    // For the program that `run` starts.
    pub args: List[String],
}

pub comptime let USAGE: Str = "usage: ksc <command> [options]

commands:
  new      create a new package folder (binary or library)
  add      add a dependency to ks.toml and update ks.lock
  build    compile a .ks file or package to an executable or library
  run      compile and run a .ks file or package
  test     compile and run @test functions and @reference checks
  check    parse, type-check, and verify proofs without linking
  fix      apply machine-applicable diagnostic fixes
  fmt      format .ks source files in canonical style
  lsp      run the KS Language Server (LSP 3.17 over stdio)
  bind     generate KS bindings from a C header file
  explain  explain a compiler error code (e.g. E0011)
  doc      look up language topics, std types, functions, and methods
  version  print ksc and LLVM versions
  help     show this list, or `ksc help <command>` for details

environment:
  KS_CC    C compiler driver used to link (default: clang)
"

pub fn help_for(cmd: Str) -> Option[Str] {
    if cmd == "build" {
        return Some("ksc build [file.ks] [options]

Compile a .ks file or the nearest ks.toml package to a native executable or C library.

flags:
  -o <path>                 output path (executable, .dll/.so, or .a)
  --lib[=shared|static]     build a shared or static library and write a C header next to it
  -L <dir>                  add a library search directory
  -l <lib>                  link against a native library
  -g                        emit full debug info and call paths on stop/crash
  -g1                       emit line tables and call paths on stop/crash
  --target-cpu=<cpu>        target CPU (native, x86-64, x86-64-v2..v4, armv8-a)
  --emit-llvm               write optimized LLVM IR (.ll) next to output
  --count-allocs            enable std allocation counters
  --time-report             print per-phase compile timings
  --check-overflow[=all|off]  trap on integer overflow (default: off)
  --check-memory            enable memory error checks (ASan on Linux, guard pages on Windows)
  --why-slow[=all,verbose]  report missed vectorization/inlining/bounds checks
  --why-slow-json <path>    write --why-slow report as JSON
  --pgo=train|use           build for PGO profile collection or use collected profile
  --error-format=human|json diagnostic output format
  -h, --help                show this help

example:
  ksc build src/main.ks -o app -g1
")
    }
    if cmd == "run" {
        return Some("ksc run [file.ks] [options] [-- args...]

Compile and immediately run a .ks file or the nearest ks.toml package.

flags:
  -L <dir>                  add a library search directory
  -l <lib>                  link against a native library
  -g                        emit full debug info and call paths on stop/crash
  -g1                       emit line tables and call paths on stop/crash
  --target-cpu=<cpu>        target CPU (native, x86-64, x86-64-v2..v4, armv8-a)
  --count-allocs            enable std allocation counters
  --time-report             print per-phase compile timings
  --check-overflow[=all|off]  trap on integer overflow (default: off)
  --check-memory            enable memory error checks (ASan on Linux, guard pages on Windows)
  --why-slow[=all,verbose]  report missed vectorization/inlining/bounds checks
  --why-slow-json <path>    write --why-slow report as JSON
  --error-format=human|json diagnostic output format
  -h, --help                show this help

example:
  ksc run hello.ks -- arg1 arg2
")
    }
    if cmd == "test" {
        return Some("ksc test [file.ks] [options]

Compile and run all @test functions and @reference equivalence checks.

flags:
  -L <dir>                  add a library search directory
  -l <lib>                  link against a native library
  -g                        emit full debug info and call paths on stop/crash
  -g1                       emit line tables and call paths on stop/crash
  --target-cpu=<cpu>        target CPU (native, x86-64, x86-64-v2..v4, armv8-a)
  --time-report             print per-phase compile timings
  --check-overflow=<all|off>  control integer overflow checks (default: user code)
  --check-memory            enable memory error checks (ASan on Linux, guard pages on Windows)
  --error-format=human|json diagnostic output format
  -h, --help                show this help

example:
  ksc test src/lib.ks -g1
")
    }
    if cmd == "check" {
        return Some("ksc check [file.ks] [options]

Parse, type-check, and verify proofs without generating machine code.

flags:
  -L <dir>                  add a library search directory
  --hints[=off]             toggle performance and style hints (default: on)
  --emit-mir                print verified MIR to stdout
  --unproven[=all]          list array/slice accesses that keep runtime checks
  --error-format=human|json diagnostic output format
  -h, --help                show this help

example:
  ksc check src/main.ks --unproven
")
    }
    if cmd == "fix" {
        return Some("ksc fix [file.ks] [options]

Apply machine-applicable diagnostic fixes to .ks source files.

flags:
  --dry-run                 show proposed edits without modifying files
  --maybe-incorrect         also apply fixes marked as potentially changing semantics
  --error-format=human|json diagnostic output format
  -h, --help                show this help

example:
  ksc fix src/main.ks --dry-run
")
    }
    if cmd == "fmt" {
        return Some("ksc fmt [path...] [options]

Format .ks source files in place using the fixed canonical KS style.
With no paths, formats the package of the nearest ks.toml.

flags:
  --check                   check formatting without writing (exit 1 if changes needed)
  --stdin                   read from stdin and write formatted code to stdout
  -h, --help                show this help

example:
  ksc fmt src/
  ksc fmt --check
")
    }
    if cmd == "lsp" {
        return Some("ksc lsp

Run the KS Language Server (LSP 3.17) over stdin and stdout using JSON-RPC 2.0.
Provides diagnostics, code actions, formatting, hover, go-to-definition,
references, rename, document/workspace symbols, completion, and signature help.

flags:
  -h, --help                show this help

example:
  ksc lsp
")
    }
    if cmd == "bind" {
        return Some("ksc bind <file.h> [options]

Generate KS FFI bindings from a C header using the embedded Clang inspector.

flags:
  -o <out.ks>               output .ks file path (default: <header>.ks)
  -I <dir>                  add a C header include search directory
  -D <name[=val]>           define a C preprocessor macro
  -h, --help                show this help

example:
  ksc bind include/mylib.h -I include -o src/mylib.ks
")
    }
    if cmd == "new" {
        return Some("ksc new <name> [options]

Create a new KS package folder with ks.toml and starter source.

flags:
  --lib                     create a library package (src/lib.ks) instead of a binary
  -h, --help                show this help

example:
  ksc new mylib --lib
")
    }
    if cmd == "add" {
        return Some("ksc add [github.com/<owner>/<name>[@<version>]]

Add a git dependency to ks.toml and update ks.lock (or sync ks.lock if omitted).

flags:
  -h, --help                show this help

example:
  ksc add github.com/officialjaykoo/ks-json
")
    }
    if cmd == "explain" {
        return Some("ksc explain <code|--list>

Explain a compiler diagnostic error code with examples.

flags:
  --list                    list all compiler error codes
  -h, --help                show this help

example:
  ksc explain E0011
")
    }
    if cmd == "doc" {
        return Some("ksc doc [<name>...]

Look up a guide topic, std type, Type.method, function, or method.

flags:
  -h, --help                show this help

example:
  ksc doc start
")
    }
    if cmd == "version" {
        return Some("ksc version

Print the ksc compiler version, LLVM version, and host target triple.

example:
  ksc version
")
    }
    if cmd == "help" {
        return Some("ksc help [command]

Show the command list, or detailed help for one command.

example:
  ksc help build
")
    }
    None
}

fn edit_distance(a: Str, b: Str) -> usize {
    let ab = a.as_bytes()
    let bb = b.as_bytes()
    let m = ab.len()
    let n = bb.len()
    var prev = List[usize].with_capacity(n + 1)
    var cur = List[usize].filled(n + 1, 0)
    for j in 0..n + 1 { prev.push(j) }
    for i in 1..m + 1 {
        cur[checked 0] = i
        for j in 1..n + 1 {
            let cost = if ab[checked i - 1] == bb[checked j - 1] { 0usize } else { 1usize }
            let del = prev[checked j] + 1
            let ins = cur[checked j - 1] + 1
            let sub = prev[checked j - 1] + cost
            let best = if del < ins { del } else { ins }
            cur[checked j] = if sub < best { sub } else { best }
        }
        for j in 0..n + 1 { prev[checked j] = cur[checked j] }
    }
    prev[checked n]
}

pub fn unknown_flag_msg(arg: Str, valid: Slice[Str]) -> String {
    let base = match arg.split_once("=") {
        Some((lhs, _)) => lhs,
        None => arg,
    }
    var best = ""
    var best_d = 9999usize
    for cand in valid {
        let d = edit_distance(base, cand)
        if d < best_d {
            best_d = d
            best = cand
        }
    }
    let limit = if base.byte_len() <= 3 { 1usize } else { 3usize }
    if !best.is_empty() && best_d <= limit {
        f"unknown flag `{arg}`; did you mean `{best}`?".to_string()
    } else {
        f"unknown flag `{arg}`".to_string()
    }
}

fn unknown_flag_owned(arg: Str, valid: List[String]) -> String {
    let base = match arg.split_once("=") {
        Some((lhs, _)) => lhs,
        None => arg,
    }
    var best = String.new()
    var best_d = 9999usize
    for cand in valid {
        let d = edit_distance(base, cand.as_str())
        if d < best_d {
            best_d = d
            best = cand.clone()
        }
    }
    let limit = if base.byte_len() <= 3 { 1usize } else { 3usize }
    if !best.is_empty() && best_d <= limit {
        f"unknown flag `{arg}`; did you mean `{best}`?".to_string()
    } else {
        f"unknown flag `{arg}`".to_string()
    }
}

fn flags_for_command(command: Command) -> List[String] {
    var f = List[String].new()
    f.push("--error-format".to_string())
    f.push("--help".to_string())
    f.push("-h".to_string())
    match command {
        Command.Build => {
            for x in ["-o", "--lib", "-L", "-l", "-g", "-g1", "--target-cpu", "--emit-llvm", "--count-allocs", "--time-report", "--check-overflow", "--check-memory", "--why-slow", "--why-slow-json", "--pgo", "--raw", "--no-sort-dispatch"][..] { f.push(x.to_string()) }
        }
        Command.Run => {
            for x in ["-L", "-l", "-g", "-g1", "--target-cpu", "--count-allocs", "--time-report", "--check-overflow", "--check-memory", "--why-slow", "--why-slow-json", "--no-sort-dispatch"][..] { f.push(x.to_string()) }
        }
        Command.Test => {
            for x in ["-L", "-l", "-g", "-g1", "--target-cpu", "--time-report", "--check-overflow", "--check-memory"][..] { f.push(x.to_string()) }
        }
        Command.Check => {
            for x in ["-L", "--hints", "--emit-mir", "--unproven"][..] { f.push(x.to_string()) }
        }
        Command.Fix => {
            for x in ["--dry-run", "--maybe-incorrect"][..] { f.push(x.to_string()) }
        }
    }
    f
}

// The value of a flag that is written `--flag value` or `--flag=value`.
fn value_of(args: List[String], inout at: usize, flag: Str) -> Option[String] {
    let arg = args[checked at].as_str()
    if arg == flag {
        at += 1
        if at < args.len() { return Some(args[at].clone()) }
        return None
    }
    match arg.strip_prefix(flag) {
        Some(rest) => match rest.strip_prefix("=") {
            Some(value) => Some(value.to_string()),
            None => None,
        },
        None => None,
    }
}

fn has_name(arg: Str, flag: Str) -> bool {
    if arg == flag { return true }
    match arg.strip_prefix(flag) {
        Some(rest) => rest.starts_with("="),
        None => false,
    }
}

// The short ones may stand right in front of their value.
fn short_value(args: List[String], inout at: usize, flag: Str) -> Option[String] {
    let arg = args[checked at].as_str()
    if arg != flag { return Some(arg[checked flag.byte_len()..].to_string()) }
    at += 1
    if at < args.len() { Some(args[at].clone()) } else { None }
}

// The options behind the command, or what is wrong.
pub fn read(command: Command, args: List[String]) -> Result[Options, String] {
    var made = Options(
        command: command, file: String.new(), others: List.new(), packages: List.new(), c_packages: List.new(), tests_all: false, exe: String.new(), libs: List.new(), dirs: List.new(), emits_llvm: false, raw: String.new(), is_json: false, is_dry: false, takes_unsure: false, lists_unproven: false, lists_std: false, emits_mir: false, sorts_plainly: false,
        debug: 0, pgo: Pgo.Off, reports_time: false, shows_hints: command == Command.Check, why_slow: Mode(is_on: false, has_std: false, is_verbose: false), why_slow_file: String.new(), counts: command == Command.Test, overflow: if command == Command.Test { Overflow.Stop } else { Overflow.Wrap }, check_memory: false, cpu: String.new(), lib: LibKind.None, args: List.new(),
    )
    let builds = command != Command.Check && command != Command.Fix
    var i = 2usize
    while i < args.len() {
        let arg = args[i].as_str()
        if command == Command.Run && (arg == "--" || (!made.file.is_empty() && !arg.starts_with("-"))) {
            for k in (if arg == "--" { i + 1 } else { i })..args.len() { made.args.push(args[checked k].clone()) }
            break
        }
        if has_name(arg, "--error-format") {
            let value = match value_of(args, &i, "--error-format") {
                Some(text) => text,
                None => return Err("`--error-format` needs `human` or `json`".to_string()),
            }
            if value.as_str() != "human" && value.as_str() != "json" { return Err(f"unknown --error-format `{value}` (expected `human` or `json`)".to_string()) }
            made.is_json = value.as_str() == "json"
        } else if command == Command.Fix && arg == "--dry-run" { made.is_dry = true } else if command == Command.Fix && arg == "--maybe-incorrect" { made.takes_unsure = true } else if command != Command.Fix && arg.starts_with("-L") {
            match short_value(args, &i, "-L") {
                Some(text) => made.dirs.push(move text),
                None => return Err("`-L` needs a directory".to_string()),
            }
        } else if builds && arg.starts_with("-l") {
            match short_value(args, &i, "-l") {
                Some(text) => made.libs.push(move text),
                None => return Err("`-l` needs a library name".to_string()),
            }
        } else if command == Command.Build && arg == "-o" {
            match short_value(args, &i, "-o") {
                Some(text) => { made.exe = text }
                None => return Err("`-o` needs a path".to_string()),
            }
        } else if command == Command.Build && has_name(arg, "--lib") {
            if arg == "--lib" || arg == "--lib=shared" { made.lib = LibKind.Shared } else if arg == "--lib=static" { made.lib = LibKind.Static } else {
                return Err(f"unknown flag `{arg}`: expected `--lib`, `--lib=shared`, or `--lib=static`".to_string())
            }
        } else if command == Command.Build && arg == "--emit-llvm" { made.emits_llvm = true } else if command == Command.Build && has_name(arg, "--raw") {
            made.raw = value_of(args, &i, "--raw").unwrap_or(String.new())
        } else if command == Command.Build && arg.starts_with("--pgo") {
            if arg != "--pgo=train" && arg != "--pgo=use" { return Err(f"unknown flag `{arg}`: build with `--pgo=train`, run the program on typical input, then build with `--pgo=use`".to_string()) }
            made.pgo = if arg == "--pgo=train" { Pgo.Train } else { Pgo.Use }
        } else if builds && command != Command.Test && arg == "--why-slow-json" {
            match short_value(args, &i, "--why-slow-json") {
                Some(text) => { made.why_slow_file = text }
                None => return Err("`--why-slow-json` needs a path".to_string()),
            }
        } else if builds && command != Command.Test && has_name(arg, "--why-slow") {
            made.why_slow = Mode(is_on: true, has_std: false, is_verbose: false)
            for (n, all) in arg.split("=").enumerate() {
                if n == 0 { continue }
                for part in all.split(",") {
                    let word = part.trim()
                    if word == "all" { made.why_slow.has_std = true } else if word == "verbose" { made.why_slow.is_verbose = true } else if !word.is_empty() {
                        return Err(f"unknown --why-slow option `{word}` (expected `all` and/or `verbose`)".to_string())
                    }
                }
            }
        } else if builds && arg == "--time-report" { made.reports_time = true } else if builds && arg == "-g" { made.debug = debug.ALL } else if builds && arg == "-g1" { made.debug = debug.LINES } else if arg == "--mir" && builds {} else if arg == "--count-allocs" && builds && command != Command.Test { made.counts = true } else if builds && arg == "--check-memory" { made.check_memory = true } else if builds && has_name(arg, "--check-overflow") {
            made.overflow = if arg == "--check-overflow" { Overflow.Stop } else if arg == "--check-overflow=all" { Overflow.StopInStd } else if arg == "--check-overflow=off" { Overflow.Wrap } else {
                return Err(f"unknown flag `{arg}`: `--check-overflow`, `--check-overflow=all` or `--check-overflow=off`".to_string())
            }
        } else if builds && has_name(arg, "--target-cpu") {
            match value_of(args, &i, "--target-cpu") {
                Some(text) => { made.cpu = text }
                None => return Err("`--target-cpu` needs a value".to_string()),
            }
        } else if command == Command.Check && (arg == "--unproven" || arg == "--unproven=all") {
            made.lists_unproven = true
            made.lists_std = arg == "--unproven=all"
        } else if command == Command.Check && arg == "--emit-mir" { made.emits_mir = true } else if command == Command.Check && (arg == "--hints" || arg == "--hints=off") { made.shows_hints = arg == "--hints" } else if builds && command != Command.Test && arg == "--no-sort-dispatch" { made.sorts_plainly = true } else if arg.starts_with("-") {
            let valid = flags_for_command(command)
            return Err(unknown_flag_owned(arg, valid))
        } else if made.file.is_empty() { made.file = arg.to_string() } else { return Err(f"unexpected extra input `{arg}`".to_string()) }
        i += 1
    }
    Ok(made)
}
