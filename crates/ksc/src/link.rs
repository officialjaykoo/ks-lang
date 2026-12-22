use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Default)]
pub(crate) struct LinkOpts {
    pub(crate) lib_dirs: Vec<String>,
    pub(crate) libs: Vec<String>,
    pub(crate) uses_par_pool: bool,
    pub(crate) keep_debug_info: bool,
}

fn ensure_pool_runtime_obj(cc: &str) -> Result<PathBuf, String> {
    let dir = env::temp_dir().join("ks_pool_rt_cache");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating pool cache dir: {e}"))?;
    // Hash the source length + contents (simple FNV-1a) so edits automatically invalidate the cache.
    let mut h: u64 = 14695981039346656037;
    for b in ks_codegen::KS_POOL_C_SOURCE.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    let obj_path = dir.join(format!("ks_pool_{h:016x}.o"));
    if obj_path.exists() {
        return Ok(obj_path);
    }
    let pid = std::process::id();
    let c_path = dir.join(format!("ks_pool_{h:016x}_{pid}.c"));
    let tmp_obj = dir.join(format!("ks_pool_{h:016x}_{pid}.o"));
    std::fs::write(&c_path, ks_codegen::KS_POOL_C_SOURCE)
        .map_err(|e| format!("writing pool runtime C source: {e}"))?;
    let status = Command::new(cc)
        .args([
            "-std=c11",
            "-O3",
            "-c",
            c_path.to_str().unwrap(),
            "-o",
            tmp_obj.to_str().unwrap(),
        ])
        .status()
        .map_err(|e| format!("compiling pool runtime with `{cc}`: {e}"))?;
    let _ = std::fs::remove_file(&c_path);
    if !status.success() {
        let _ = std::fs::remove_file(&tmp_obj);
        return Err(format!("compiling pool runtime with `{cc}` failed with {status}"));
    }
    let _ = std::fs::rename(&tmp_obj, &obj_path);
    if obj_path.exists() {
        Ok(obj_path)
    } else {
        Ok(tmp_obj)
    }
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
    if link_opts.uses_par_pool {
        let pool_obj = ensure_pool_runtime_obj(&cc)?;
        cmd.arg(pool_obj);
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
        cmd.arg("-lpthread");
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