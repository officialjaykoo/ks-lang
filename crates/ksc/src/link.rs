use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Default)]
pub(crate) struct LinkOpts {
    pub(crate) lib_dirs: Vec<String>,
    pub(crate) libs: Vec<String>,
    pub(crate) keep_debug_info: bool,
}

/// Links objects into an executable with the C compiler driver, which
/// supplies the platform C runtime (MinGW-w64 on Windows).
pub(crate) fn link(objects: &[PathBuf], exe: &Path, link_opts: &LinkOpts) -> Result<(), String> {
    let cc = env::var("KS_CC").unwrap_or_else(|_| "clang".to_string());
    let mut cmd = Command::new(&cc);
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