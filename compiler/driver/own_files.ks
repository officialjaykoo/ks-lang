// The files that are in the executable: std, the pages of `ksc explain`, and those of `ksc doc`. `bench/code/run.py` puts them in the library
// that is linked to the compiler, one behind the other, each with a line in front of it: its name and its length.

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

    pub fn text(self, file: OwnFile) -> Str {
        self.text.as_str()[checked file.from..file.to]
    }

    pub fn find(self, name: Str) -> Option[String] {
        for file in self.files { if file.name.as_str() == name { return Some(self.text(file).to_string()) } }
        None
    }
}
