// Profile-guided optimization, in two builds of the same program with the same output:
//
// 1. `--pgo=train` makes a program that counts. Each run of it that ends normally adds its counters to a folder next to it, `<exe>.pgo`.
// 2. `--pgo=use` optimizes with what is in the folder.
//
// LLVM finds a function in the profile by its name and a hash of its control flow. One that is not the same any more is optimized without counts,
// so an old profile costs speed and never changes what a program does.

use base.sha256
use code.llvm
use driver.link_program
use driver.system.System

// The file that says for which program the counts are.
comptime let SOURCE: Str = "source"

pub type Profile {
    // The folder, or nothing for a build without a profile.
    folder: String,
    // A hash of the program and of the options that change its code.
    source: String,
    pub trains: bool,
    // The file that the program will write its counters to, or the merged ones. And a hash of what LLVM gets from it.
    pub path: String,
    pub id: String,
    pub warnings: List[String],
}

fn is_raw(name: Str) -> bool {
    name.ends_with(".profraw")
}

impl Profile {
    pub fn off() -> Profile {
        Profile(folder: String.new(), source: String.new(), trains: false, path: String.new(), id: String.new(), warnings: List.new())
    }

    pub fn is_on(self) -> bool {
        !self.folder.is_empty()
    }

    fn raw_files[S: System + Sync](self, os: S) -> List[String] {
        var made = List[String].new()
        for file in os.files_in(self.folder.as_str()).into_iter() { if is_raw(file.name.as_str()) { made.push(os.inside(self.folder.as_str(), file.name.as_str())) } }
        made.sort()
        made
    }

    pub fn of[S: System + Sync](os: S, io: BlockingIo, exe: Str, trains: bool, source: String) -> Result[Profile, String] {
        let folder = f"{os.full_path(exe)}.pgo".to_string()
        // The profile runtime reads `%` as the start of a pattern.
        if folder.contains("%") { return Err(f"the profile cannot be in `{folder}`: the path must be UTF-8 without `%`".to_string()) }
        var made = Profile(folder: folder, source: source.clone(), trains: trains, path: String.new(), id: String.new(), warnings: List.new())
        if trains {
            find_runtime(os, io)?
            // Runs share up to 4 files, also at the same time, and add to what is in them.
            made.path = os.inside(made.folder.as_str(), "%4m.profraw")
            made.id = f"train {made.path}".to_string()
            return Ok(made)
        }
        made.merge(os, io)?
        Ok(made)
    }

    // Merges the counts of all runs.
    fn merge[S: System + Sync](inout self, os: S, io: BlockingIo) -> Result[(), String] {
        let raw = self.raw_files(os)
        if raw.is_empty() {
            return Err(f"no profile in `{self.folder}`: build with `--pgo=train` and the same output, run the program on typical input, then build with `--pgo=use`. A run only counts if it ends normally".to_string())
        }
        self.path = os.inside(self.folder.as_str(), "merged.profdata")
        let (error, bad) = llvm.merge_profiles(raw, self.path.as_str())
        if !error.is_empty() {
            let more = if bad.is_empty() { String.new() } else { f" ({bad})".to_string() }
            return Err(f"cannot use the profile in `{self.folder}`: {error}{more}".to_string())
        }
        if !bad.is_empty() { self.warnings.push(f"a part of the profile cannot be read and is not used: {bad}".to_string()) }
        let known = io.read_file(os.inside(self.folder.as_str(), SOURCE).as_str()).unwrap_or(String.new())
        if known != self.source {
            self.warnings.push("the program or its build options changed after `--pgo=train`: functions that are not the same are optimized without a profile. Build with `--pgo=train` and run it again".to_string())
        }
        match io.read_file_bytes(self.path.as_str()) {
            Ok(bytes) => { self.id = f"use {sha256.hex(bytes.as_slice())}".to_string() }
            Err(_) => return Err(f"cannot read the profile `{self.path}`".to_string()),
        }
        Ok(())
    }

    // Removes the counts of an earlier program, before the new one can run.
    pub fn start[S: System + Sync](self, os: S, io: BlockingIo) -> Result[(), String] {
        os.make_folder(self.folder.as_str())
        for path in self.raw_files(os).into_iter() { os.remove(path.as_str()) }
        if !self.raw_files(os).is_empty() || io.write_file(os.inside(self.folder.as_str(), SOURCE).as_str(), self.source.as_str()).is_err() {
            return Err(f"preparing `{self.folder}` failed".to_string())
        }
        Ok(())
    }
}

// An error if the C compiler has no profile runtime. A normal build does not need it.
fn find_runtime[S: System + Sync](os: S, io: BlockingIo) -> Result[(), String] {
    let cc = link_program.driver(os)
    var args = List[String].new()
    for word in ["-###", "-fprofile-generate", "-x", "c", "-"][..] { args.push(word.to_string()) }
    let path = os.inside(os.temporary_folder().as_str(), f"ksc_cc_{os.process()}.txt".to_string().as_str())
    let code = os.run_into(cc.as_str(), args, path.as_str())
    let said = io.read_file(path.as_str()).unwrap_or(String.new())
    os.remove(path.as_str())
    if code.is_none() { return Err(f"`--pgo=train` needs clang: cannot run `{cc}`".to_string()) }
    // It prints the command that would link, with each argument in quotes.
    var name = "libclang_rt.profile".to_string()
    for word in said.split("\"") {
        if !word.contains("clang_rt.profile") { continue }
        name = word.replaced("\\\\", "\\")
        if io.read_file_bytes(name.as_str()).is_ok() { return Ok(()) }
        break
    }
    Err(f"`--pgo=train` needs the profile runtime of clang, and `{cc}` has none (`{name}`). Install the package `mingw-w64-x86_64-compiler-rt` (MSYS2) or `libclang-rt-23-dev` (Debian, Ubuntu), in the version of clang".to_string())
}
