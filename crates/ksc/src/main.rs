//! ksc, the KS-Lang compiler driver.

mod diag;
mod doc;
mod driver;
mod fix;
mod link;

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use doc::doc_cmd;
use driver::{build, check_cmd, run_cmd, test_cmd};
use fix::fix_cmd;
use link::{link, LinkOpts};

/// The compiler makes many small allocations, which the Windows heap is slow at.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// GCC ignores the `#pragma` that lets Windows start mimalloc 3, and until then it gets each page of
/// memory from the system and gives it back.
#[cfg(all(windows, target_env = "gnu"))]
fn start_allocator() {
    unsafe extern "C" {
        fn _mi_auto_process_init();
    }
    // SAFETY: this is the main thread, and there is no other yet.
    unsafe { _mi_auto_process_init() }
}

#[cfg(not(all(windows, target_env = "gnu")))]
fn start_allocator() {}

const USAGE: &str = "\
usage:
  ksc build <file.ks> [-o <exe>] [-L <dir>] [-l <lib>] [-g|-g1] [--target-cpu=<native|x86-64|x86-64-v2|x86-64-v3|x86-64-v4>] [--emit-llvm] [--count-allocs] [--time-report] [--check-overflow[=all]] [--why-slow[=all,verbose]] [--why-slow-json <path>] [--pgo=train|use] [--error-format=human|json]  compile a .ks file to a native executable
                                                                      with a profile: build with `--pgo=train`, run the program on typical input, build with `--pgo=use`
  ksc run <file.ks> [-L <dir>] [-l <lib>] [-g|-g1] [--target-cpu=<...>] [--count-allocs] [--time-report] [--check-overflow[=all]] [--why-slow[=all,verbose]] [--why-slow-json <path>] [--error-format=human|json] [-- args...]                                                    compile and run a .ks file
  ksc test <file.ks> [-L <dir>] [-l <lib>] [-g|-g1] [--target-cpu=<...>] [--time-report] [--check-overflow=<all|off>] [--error-format=human|json]                                                                                                                                      compile and run all @test functions
  ksc check <file.ks> [-L <dir>] [--emit-mir] [--unproven[=all]] [--error-format=human|json]                                                                   parse and type-check a .ks file (optionally dump verified MIR, or list the accesses that need a runtime check)
  ksc fix <file.ks> [--dry-run] [--maybe-incorrect] [--error-format=human|json]                                                                                apply machine-applicable diagnostic fixes
  ksc explain <code>                                                  explain a compiler error code (e.g. E0011)
  ksc doc [<name>...]                                                 look up a topic, a type, `Type.method`, a function or a method; without a name, list them. `ksc doc start` is what to read first
  ksc version                                                         print ksc and LLVM versions
  ksc smoke -o <exe> [--emit-llvm]                                    build the toolchain smoke program
  ksc help                                                            show this text

environment:
  KS_CC   C compiler driver used to link (default: clang)";

fn main() -> ExitCode {
    start_allocator();
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build(&args[1..]),
        Some("run") => run_cmd(&args[1..]),
        Some("test") => test_cmd(&args[1..]),
        Some("check") => check_cmd(&args[1..]),
        Some("fix") => fix_cmd(&args[1..]),
        Some("explain") => explain_cmd(&args[1..]),
        Some("doc") => doc_cmd(&args[1..]),
        Some("version" | "--version" | "-V") => {
            print_version();
            Ok(())
        }
        Some("smoke") => smoke(&args[1..]),
        Some("help" | "--help" | "-h") | None => {
            println!("{USAGE}");
            Ok(())
        }
        Some(other) => Err(format!("unknown command `{other}`\n\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            if !msg.is_empty() {
                eprintln!("error: {msg}");
            }
            ExitCode::FAILURE
        }
    }
}

fn print_version() {
    let (major, minor, patch) = ks_codegen::llvm_version();
    println!(
        "ksc {} (LLVM {major}.{minor}.{patch}, host {})",
        env!("CARGO_PKG_VERSION"),
        ks_codegen::host_triple()
    );
}

fn explain_cmd(args: &[String]) -> Result<(), String> {
    let Some(code) = args.first() else {
        return Err("missing error code (try `ksc explain E0011` or `ksc explain --list`)".into());
    };
    if code == "--list" {
        let markdown = args.iter().any(|a| a == "--markdown");
        if markdown {
            println!("# KS-Lang Error Code Index\n");
            println!("Run `ksc explain <code>` from the CLI to view any page, or `ksc explain --list` to list all codes.\n");
            println!("| Code | Title |");
            println!("| --- | --- |");
            for info in ks_syntax::ERROR_CATALOG {
                println!("| [{}]({}.md) | {} |", info.code, info.code, info.title);
            }
        } else {
            for info in ks_syntax::ERROR_CATALOG {
                println!("{}: {}", info.code, info.title);
            }
        }
        return Ok(());
    }
    let Some(info) = ks_syntax::lookup_error(code) else {
        return Err(format!(
            "unknown error code `{code}` (run `ksc explain --list` to see all codes)"
        ));
    };
    println!("{}", info.explanation.trim_end());
    Ok(())
}

fn smoke(args: &[String]) -> Result<(), String> {
    let mut out: Option<PathBuf> = None;
    let mut emit_llvm = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" => out = Some(it.next().ok_or("`-o` needs a path")?.into()),
            "--emit-llvm" => emit_llvm = true,
            other => return Err(format!("unexpected argument `{other}`")),
        }
    }
    let exe = out.ok_or("missing `-o <exe>`")?;
    let obj = exe.with_extension("o");

    let output = ks_codegen::emit_smoke(&obj).map_err(|e| e.to_string())?;
    if emit_llvm {
        let ll = exe.with_extension("ll");
        std::fs::write(&ll, output.ir).map_err(|e| format!("writing {}: {e}", ll.display()))?;
    }
    link(&[obj], &exe, &LinkOpts::default())
}