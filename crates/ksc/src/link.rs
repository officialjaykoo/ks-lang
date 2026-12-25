use std::env;
use std::path::Path;
use std::process::Command;

#[derive(Default)]
pub(crate) struct LinkOpts {
    pub(crate) lib_dirs: Vec<String>,
    pub(crate) libs: Vec<String>,
    pub(crate) keep_debug_info: bool,
}

/// Links one object into an executable with the C compiler driver, which
/// supplies the platform C runtime (MinGW-w64 on Windows).
pub(crate) fn link(obj: &Path, exe: &Path, link_opts: &LinkOpts) -> Result<(), String> {
    let cc = env::var("KS_CC").unwrap_or_else(|_| "clang".to_string());
    let mut cmd = Command::new(&cc);
    if link_opts.keep_debug_info {
        cmd.arg("-g");
    }
    cmd.arg(obj);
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
    let status = cmd
        .status()
        .map_err(|e| format!("running linker driver `{cc}`: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("linker driver `{cc}` failed with {status}"))
    }
}