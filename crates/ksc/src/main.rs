//! `ksc`, the KS-Lang compiler driver.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use ariadne::{Color, Label, Report, ReportKind, Source};

const USAGE: &str = "\
usage:
  ksc build <file.ks> [-o <exe>] [--emit-llvm]  compile a .ks file to a native executable
  ksc version                                   print ksc and LLVM versions
  ksc smoke -o <exe> [--emit-llvm]              build the toolchain smoke program
  ksc help                                      show this text

environment:
  KS_CC   C compiler driver used to link (default: clang)";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build(&args[1..]),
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

fn emit_diagnostic(path: &str, src: &str, message: &str, span: ks_syntax::Span) {
    let range = span.start..span.end.max(span.start + 1).min(src.len().max(1));
    let _ = Report::build(ReportKind::Error, (path, range.clone()))
        .with_message(message)
        .with_label(
            Label::new((path, range))
                .with_message(message)
                .with_color(Color::Red),
        )
        .finish()
        .eprint((path, Source::from(src)));
}

fn build(args: &[String]) -> Result<(), String> {
    let mut input: Option<PathBuf> = None;
    let mut out: Option<PathBuf> = None;
    let mut emit_llvm = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "-o" => out = Some(it.next().ok_or("`-o` needs a path")?.into()),
            "--emit-llvm" => emit_llvm = true,
            s if s.starts_with('-') => return Err(format!("unknown flag `{s}`")),
            path => {
                if input.is_some() {
                    return Err(format!("unexpected extra input `{path}`"));
                }
                input = Some(PathBuf::from(path));
            }
        }
    }

    let input = input.ok_or("missing input `.ks` file")?;
    let exe = out.unwrap_or_else(|| {
        if cfg!(windows) {
            input.with_extension("exe")
        } else {
            input.with_extension("")
        }
    });
    let obj = exe.with_extension("o");

    let src = std::fs::read_to_string(&input)
        .map_err(|e| format!("reading {}: {e}", input.display()))?;
    let path_str = input.to_string_lossy();

    let ast = match ks_syntax::parse(&src) {
        Ok(m) => m,
        Err(e) => {
            emit_diagnostic(&path_str, &src, &e.message, e.span);
            return Err(String::new());
        }
    };

    let hir = match ks_sema::check_module(&ast) {
        Ok(h) => h,
        Err(e) => {
            emit_diagnostic(&path_str, &src, &e.message, e.span);
            return Err(String::new());
        }
    };

    let mod_name = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("ks_module");
    let output = ks_codegen::emit_module(&hir, mod_name, &obj).map_err(|e| e.to_string())?;
    if emit_llvm {
        let ll = exe.with_extension("ll");
        std::fs::write(&ll, output.ir).map_err(|e| format!("writing {}: {e}", ll.display()))?;
    }
    link(&obj, &exe)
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
    link(&obj, &exe)
}

/// Links one object into an executable with the C compiler driver, which
/// supplies the platform C runtime (MinGW-w64 on Windows).
fn link(obj: &Path, exe: &Path) -> Result<(), String> {
    let cc = env::var("KS_CC").unwrap_or_else(|_| "clang".to_string());
    let status = Command::new(&cc)
        .arg(obj)
        .arg("-o")
        .arg(exe)
        .status()
        .map_err(|e| format!("running linker driver `{cc}`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("linker driver `{cc}` failed with {status}"))
    }
}
