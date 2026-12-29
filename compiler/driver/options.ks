// The command line.

use code.whole.Overflow

@derive(Copy, Eq)
pub enum Command { Build, Run, Test, Check }

pub type Options {
    pub command: Command,
    pub file: String,
    pub exe: String,
    pub libs: List[String],
    pub dirs: List[String],
    // Writes the text of LLVM after its passes, and with a name the one in front of them.
    pub emits_llvm: bool,
    pub raw: String,
    pub is_json: bool,
    // The checks that are left, only those of the program or also those of std.
    pub lists_unproven: bool,
    pub lists_std: bool,
    pub counts: bool,
    pub overflow: Overflow,
    // The CPU, or nothing for this one.
    pub cpu: String,
    // For the program that `run` starts.
    pub args: List[String],
}

pub comptime let USAGE: Str = "usage:
  ksc build <file.ks> [-o <exe>] [-L <dir>] [-l <lib>] [--target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4>] [--emit-llvm] [--count-allocs] [--check-overflow[=all]] [--error-format=human|json]  compile a .ks file to a native executable
  ksc run <file.ks> [the same] [-- args...]                           compile and run a .ks file
  ksc test <file.ks> [-L <dir>] [-l <lib>] [--target-cpu=<...>] [--check-overflow=<all|off>] [--error-format=human|json]  compile and run all @test functions
  ksc check <file.ks> [-L <dir>] [--unproven[=all]] [--error-format=human|json]  parse and check a .ks file (optionally list the accesses that need a runtime check)
  ksc version                                                         print ksc and LLVM versions
  ksc help                                                            show this text

environment:
  KS_CC   C compiler driver used to link (default: clang)
  KS_STD  folder of the standard library (default: `std` next to ksc)
"

// What only the compiler in Rust can do yet.
comptime let NOT_YET: Array[Str, 7] = ["-g", "-g1", "--time-report", "--why-slow", "--pgo", "--emit-mir", "--no-sort-dispatch"]

// The value of a flag that is written `--flag value` or `--flag=value`.
fn value_of(args: List[String], inout at: usize, flag: Str) -> Option[String] {
    let arg = args[checked at].as_str()
    if arg == flag {
        at += 1
        if at < args.len() { return Some(args[at].copy()) }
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
    if at < args.len() { Some(args[at].copy()) } else { None }
}

// The options behind the command, or what is wrong.
pub fn read(command: Command, args: List[String]) -> Result[Options, String] {
    var made = Options(
        command: command, file: String.new(), exe: String.new(), libs: List.new(), dirs: List.new(), emits_llvm: false, raw: String.new(), is_json: false, lists_unproven: false, lists_std: false,
        counts: command == Command.Test, overflow: if command == Command.Test { Overflow.Stop } else { Overflow.Wrap }, cpu: String.new(), args: List.new(),
    )
    let builds = command != Command.Check
    var i = 2usize
    while i < args.len() {
        let arg = args[i].as_str()
        if command == Command.Run && (arg == "--" || (!made.file.is_empty() && !arg.starts_with("-"))) {
            for k in (if arg == "--" { i + 1 } else { i })..args.len() { made.args.push(args[checked k].copy()) }
            break
        }
        if has_name(arg, "--error-format") {
            let value = match value_of(args, &i, "--error-format") {
                Some(text) => text,
                None => return Err("`--error-format` needs `human` or `json`".to_string()),
            }
            if value.as_str() != "human" && value.as_str() != "json" { return Err(f"unknown --error-format `{value}` (expected `human` or `json`)".to_string()) }
            made.is_json = value.as_str() == "json"
        } else if arg.starts_with("-L") {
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
        } else if command == Command.Build && arg == "--emit-llvm" { made.emits_llvm = true } else if command == Command.Build && has_name(arg, "--raw") {
            made.raw = value_of(args, &i, "--raw").unwrap_or(String.new())
        } else if arg == "--mir" && builds {} else if arg == "--count-allocs" && builds && command != Command.Test { made.counts = true } else if builds && has_name(arg, "--check-overflow") {
            made.overflow = if arg == "--check-overflow" { Overflow.Stop } else if arg == "--check-overflow=all" { Overflow.StopInStd } else if arg == "--check-overflow=off" { Overflow.Wrap } else {
                return Err(f"unknown flag `{arg}`: `--check-overflow`, `--check-overflow=all` or `--check-overflow=off`".to_string())
            }
        } else if builds && has_name(arg, "--target-cpu") {
            match value_of(args, &i, "--target-cpu") {
                Some(text) => { made.cpu = text }
                None => return Err("`--target-cpu` needs a value".to_string()),
            }
        } else if command == Command.Check && arg == "--unproven" { made.lists_unproven = true } else if command == Command.Check && arg == "--unproven=all" {
            made.lists_unproven = true
            made.lists_std = true
        } else if arg.starts_with("-") {
            if NOT_YET[..].iter().any(fn(flag) => has_name(arg, flag)) || arg.starts_with("--why-slow") { return Err(f"`{arg}` is only in the compiler written in Rust yet".to_string()) }
            return Err(f"unknown flag `{arg}`".to_string())
        } else if made.file.is_empty() { made.file = arg.to_string() } else { return Err(f"unexpected extra input `{arg}`".to_string()) }
        i += 1
    }
    if made.file.is_empty() { return Err("missing input `.ks` file".to_string()) }
    Ok(made)
}
