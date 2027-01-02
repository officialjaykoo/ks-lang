// The files that are in the executable: std, the pages of `ksc explain`, and those of `ksc doc`. `bench/code/run.py` puts them in the library
// that is linked to the compiler, one behind the other, each with a line in front of it: its name and its length.
//
// `KSC_STD` is a folder with another std to take: so a compiler can build one with a newer std.

use driver.system.System
use std.ffi.cstr_to_string

extern "C" fn ks_files() -> *u8

pub type OwnFile {
    pub name: String,
    from: usize,
    to: usize,
}

pub type OwnFiles {
    text: String,
    pub files: List[OwnFile],
}

impl OwnFiles {
    pub fn load() -> OwnFiles {
        // SAFETY: it ends with a 0 and never changes.
        let text = unsafe { cstr_to_string(ks_files()) }
        var files = List[OwnFile].new()
        var at = 0usize
        while at < text.byte_len() {
            var (name, len) = (String.new(), 0usize)
            let start = at
            while at < text.byte_len() && text.as_bytes()[checked at] != 10 {
                let byte = text.as_bytes()[checked at]
                if byte == 32 { name = text.as_str()[checked start..at].to_string() } else if !name.is_empty() { len = len * 10 + (byte - 48).to_usize() }
                at += 1
            }
            files.push(OwnFile(name: name, from: at + 1, to: at + 1 + len))
            at += len + 1
        }
        OwnFiles(text: text, files: files)
    }

    // The same, with the std of the folder `KSC_STD` if there is one.
    pub fn with_std[S: System](os: S, io: BlockingIo) -> Result[OwnFiles, String] {
        var own = OwnFiles.load()
        let pado_folder = os.variable("PADO_STD").unwrap_or(String.new())
        let folder = if !pado_folder.is_empty() { pado_folder } else { os.variable("KSC_STD").unwrap_or(String.new()) }
        if folder.is_empty() { return Ok(own) }
        own.files.retain(fn(file) => !file.name.starts_with("std/"))
        let before = own.files.len()
        own.add_folder(os, io, folder.as_str(), "std/")?
        for name in os.folders_in(folder.as_str()).into_iter() { own.add_folder(os, io, os.inside(folder.as_str(), name.as_str()).as_str(), f"std/{name}/".to_string().as_str())? }
        if own.files.len() == before { return Err(f"`KSC_STD` is {folder}, and there are no files of std".to_string()) }
        Ok(own)
    }

    fn add_folder[S: System](inout self, os: S, io: BlockingIo, folder: Str, name: Str) -> Result[(), String] {
        for file in os.files_in(folder).into_iter() {
            if !file.name.ends_with(".ks") && !file.name.ends_with(".pa") { continue }
            let path = os.inside(folder, file.name.as_str())
            let from = self.text.byte_len()
            match io.read_file(path.as_str()) {
                Ok(text) => self.text.push_str(text.as_str()),
                Err(_) => return Err(f"cannot read {path}, which `KSC_STD` has".to_string()),
            }
            self.files.push(OwnFile(name: f"{name}{file.name}".to_string(), from: from, to: self.text.byte_len()))
        }
        Ok(())
    }

    // The paths of std.
    pub fn std(self) -> List[String] {
        var paths = List[String].new()
        for file in self.files { match file.name.strip_prefix("std/") {
            Some(path) => paths.push(path.to_string()),
            None => {}
        } }
        paths
    }

    pub fn text(self, file: OwnFile) -> Str {
        self.text.as_str()[checked file.from..file.to]
    }

    pub fn find(self, name: Str) -> Option[String] {
        for file in self.files { if file.name.as_str() == name { return Some(self.text(file).to_string()) } }
        None
    }
}
