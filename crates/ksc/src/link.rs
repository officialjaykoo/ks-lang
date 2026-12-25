use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Default)]
pub(crate) struct LinkOpts {
    pub(crate) lib_dirs: Vec<String>,
    pub(crate) libs: Vec<String>,
    pub(crate) keep_debug_info: bool,
    /// The program counts, so it needs the profile runtime of the C compiler.
    pub(crate) counts: bool,
}

fn driver() -> String {
    env::var("KS_CC").unwrap_or_else(|_| "clang".to_string())
}

/// An error if the C compiler has no profile runtime. A normal build does not need it.
pub(crate) fn find_profile_runtime() -> Result<(), String> {
    let cc = driver();
    let asked = Command::new(&cc).args(["-###", "-fprofile-generate", "-x", "c", "-"]).output();
    let asked = asked.map_err(|e| format!("running linker driver `{cc}`: {e}"))?;
    // It prints the command that would link, with each argument in quotes.
    let command = String::from_utf8_lossy(&asked.stderr);
    let library = command.split('"').find(|a| a.contains("clang_rt.profile"));
    if library.is_some_and(|l| Path::new(&l.replace("\\\\", "\\")).exists()) {
        return Ok(());
    }
    let name = library.unwrap_or("libclang_rt.profile");
    Err(format!(
        "`--pgo=train` needs the profile runtime of clang, and `{cc}` has none (`{name}`). Install the package `mingw-w64-x86_64-compiler-rt` (MSYS2) or `libclang-rt-23-dev` (Debian, Ubuntu), in the version of clang"
    ))
}

/// Links objects into an executable with the C compiler driver, which
/// supplies the platform C runtime (MinGW-w64 on Windows).
pub(crate) fn link(objects: &[PathBuf], exe: &Path, link_opts: &LinkOpts) -> Result<(), String> {
    let cc = driver();
    let mut cmd = Command::new(&cc);
    if link_opts.counts {
        cmd.arg("-fprofile-generate");
    }
    if link_opts.keep_debug_info {
        cmd.arg("-g");
    }
    // The names of many objects can be longer than a command line.
    let list = (objects.len() > 1).then(|| exe.with_extension("objects"));
    match &list {
        None => {
            cmd.args(objects);
        }
        Some(list) => {
            let quoted = |o: &PathBuf| format!("\"{}\"\n", o.display().to_string().replace('\\', "\\\\").replace('"', "\\\""));
            std::fs::write(list, objects.iter().map(quoted).collect::<String>())
                .map_err(|e| format!("writing {}: {e}", list.display()))?;
            cmd.arg(format!("@{}", list.display()));
        }
    }
    for dir in &link_opts.lib_dirs {
        cmd.arg(format!("-L{dir}"));
    }
    for lib in &link_opts.libs {
        cmd.arg(format!("-l{lib}"));
    }
    #[cfg(windows)]
    {
        cmd.args(["-lsynchronization", "-lws2_32"]);
    }
    #[cfg(not(windows))]
    {
        // `-lm` for `fma` and others that LLVM calls. Both stand behind the object that needs them.
        cmd.args(["-lpthread", "-lm"]);
    }
    cmd.arg("-o").arg(exe);
    let status = cmd.status();
    if let Some(list) = list {
        let _ = std::fs::remove_file(list);
    }
    let status = status.map_err(|e| format!("running linker driver `{cc}`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("linker driver `{cc}` failed with {status}"))
    }
}