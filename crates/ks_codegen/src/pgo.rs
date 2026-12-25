//! Profile-guided optimization, in two builds of the same program with the same output:
//!
//! 1. `--pgo=train` makes a program that counts. Each run of it that ends normally adds its counters to
//!    a folder next to the program, `<exe>.pgo`.
//! 2. `--pgo=use` optimizes with what is in the folder.
//!
//! LLVM adds the counters after its early inlining, and finds a function in the profile by its name and
//! a hash of its control flow. A function that is not the same any more is optimized without counts, so
//! an old profile costs speed and never changes what a program does. The copies of a small function in
//! the parts of a large program have one name, and each gets the sum of their counts.
//!
//! LLVM overwrites our own branch weights with measured ones, and keeps ours in code that never ran.

use std::ffi::{c_char, CStr, CString};
use std::path::{Path, PathBuf};

use inkwell::llvm_sys::core::LLVMDisposeMessage;
use inkwell::llvm_sys::prelude::LLVMModuleRef;
use inkwell::llvm_sys::target_machine::LLVMTargetMachineRef;
use inkwell::module::Module;
use inkwell::targets::TargetMachine;
use sha2::{Digest, Sha256};

use crate::key::Id;
use crate::{err, CodegenError};

unsafe extern "C" {
    fn ks_run_passes_with_profile(m: LLVMModuleRef, passes: *const c_char, tm: LLVMTargetMachineRef, path: *const c_char, train: bool, stale: *mut u32) -> *mut c_char;
    fn ks_merge_profiles(files: *const *const c_char, count: usize, out: *const c_char, bad: *mut *mut c_char) -> *mut c_char;
}

/// What a build does with a profile.
#[derive(Debug, Clone, Default)]
pub enum Pgo {
    #[default]
    Off,
    /// The program adds its counters to files with this name, a pattern of the profile runtime.
    Train(String),
    Use(Profile),
}

#[derive(Debug, Clone)]
pub struct Profile {
    path: String,
    /// A hash of the file.
    pub(crate) id: Id,
}

/// The folder with the profile of a program.
pub struct ProfileFolder(PathBuf);

const SOURCE: &str = "source";

/// `source` stands for the program and the options that change its code.
fn stamp(source: &[&str]) -> String {
    let mut hash = Sha256::new();
    for s in source {
        hash.update(s.len().to_le_bytes());
        hash.update(s);
    }
    hash.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl ProfileFolder {
    pub fn of(exe: &Path) -> Result<Self, CodegenError> {
        let mut name = std::path::absolute(exe).map_err(|e| err("finding the profile folder", e))?.into_os_string();
        name.push(".pgo");
        if name.to_str().is_none_or(|n| n.contains('%')) {
            // The profile runtime reads `%` as the start of a pattern.
            return Err(CodegenError(format!("the profile cannot be in `{}`: the path must be UTF-8 without `%`", name.display())));
        }
        Ok(Self(name.into()))
    }

    pub fn train(&self) -> Pgo {
        // Runs share up to 4 files, also at the same time, and add to what is in them.
        Pgo::Train(self.file("%4m.profraw"))
    }

    fn file(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }

    fn raw(&self) -> Vec<PathBuf> {
        let files = std::fs::read_dir(&self.0).into_iter().flatten().flatten().map(|f| f.path());
        let mut raw: Vec<PathBuf> = files.filter(|p| p.extension().is_some_and(|e| e == "profraw")).collect();
        raw.sort();
        raw
    }

    /// Removes the counts of an earlier program, before the new one can run.
    pub fn start(&self, source: &[&str]) -> Result<(), CodegenError> {
        let failed = |e| err(&format!("preparing `{}`", self.0.display()), e);
        std::fs::create_dir_all(&self.0).map_err(failed)?;
        for f in self.raw() {
            std::fs::remove_file(f).map_err(failed)?;
        }
        std::fs::write(self.0.join(SOURCE), stamp(source)).map_err(failed)
    }

    /// Merges the counts of all runs. Also returns warnings.
    pub fn read(&self, source: &[&str]) -> Result<(Pgo, Vec<String>), CodegenError> {
        let raw = self.raw();
        let folder = self.0.display();
        if raw.is_empty() {
            return Err(CodegenError(format!(
                "no profile in `{folder}`: build with `--pgo=train` and the same output, run the program on typical input, then build with `--pgo=use`. A run only counts if it ends normally"
            )));
        }
        let names: Vec<CString> = raw.iter().map(|p| c_string(&p.to_string_lossy())).collect::<Result<_, _>>()?;
        let pointers: Vec<*const c_char> = names.iter().map(|n| n.as_ptr()).collect();
        let path = self.file("merged.profdata");
        let out = c_string(&path)?;
        let mut bad = std::ptr::null_mut();
        // SAFETY: all strings live until the call returns, and `count` is how many there are.
        let (error, bad) = unsafe {
            let error = ks_merge_profiles(pointers.as_ptr(), pointers.len(), out.as_ptr(), &mut bad);
            (message(error), message(bad))
        };
        if let Some(e) = error {
            return Err(CodegenError(format!("cannot use the profile in `{folder}`: {e}{}", bad.map_or(String::new(), |b| format!(" ({b})")))));
        }
        let mut warnings: Vec<String> = bad.into_iter().map(|b| format!("a part of the profile cannot be read and is not used: {b}")).collect();
        if std::fs::read_to_string(self.0.join(SOURCE)).ok() != Some(stamp(source)) {
            warnings.push("the program or its build options changed after `--pgo=train`: functions that are not the same are optimized without a profile. Build with `--pgo=train` and run it again".into());
        }
        let bytes = std::fs::read(&path).map_err(|e| err("reading the profile", e))?;
        Ok((Pgo::Use(Profile { path, id: Sha256::digest(&bytes).into() }), warnings))
    }
}

fn c_string(s: &str) -> Result<CString, CodegenError> {
    CString::new(s).map_err(|e| err("passing a path to LLVM", e))
}

/// Takes a message of LLVM.
///
/// # Safety
/// `m` is null or a message that nobody has freed.
unsafe fn message(m: *mut c_char) -> Option<String> {
    if m.is_null() {
        return None;
    }
    // SAFETY: see above.
    unsafe {
        let out = CStr::from_ptr(m).to_string_lossy().into_owned();
        LLVMDisposeMessage(m);
        Some(out)
    }
}

/// Runs the passes with the profile. Returns how many functions were not the same as in the profile, or
/// `None` without a profile, when nothing ran.
pub(crate) fn run_passes(pgo: &Pgo, module: &Module<'_>, passes: &str, tm: &TargetMachine) -> Result<Option<usize>, CodegenError> {
    let (path, train) = match pgo {
        Pgo::Off => return Ok(None),
        Pgo::Train(path) => (path, true),
        Pgo::Use(p) => (&p.path, false),
    };
    // The second pipeline is of no use for counting.
    let passes = c_string(if train { "default<O3>" } else { passes })?;
    let path = c_string(path)?;
    let mut stale = 0;
    // SAFETY: the module and the target machine live longer than the call, as do the strings.
    let error = unsafe { message(ks_run_passes_with_profile(module.as_mut_ptr(), passes.as_ptr(), tm.as_mut_ptr(), path.as_ptr(), train, &mut stale)) };
    match error {
        Some(e) => Err(CodegenError(format!("running O3 pipeline with a profile: {e}"))),
        None => Ok(Some(stale as usize)),
    }
}
