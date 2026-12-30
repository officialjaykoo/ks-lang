// Files and folders beyond `read_file` and `write_file`. The methods of `Io` open them, and `files_windows.ks` (`files_posix.ks` elsewhere) talks
// to the system. Nothing here has a buffer: each call is one of the system.

/// An open file, from `io.open_file` and the like. Closed when it is dropped.
pub type File {
    handle: usize,
    // Where `read` and `write` go on. All bits set: `write` adds to the end of the file.
    pos: u64,
}

impl File {
    /// Puts the next bytes in `buf` and returns how many. 0 at the end of the file, or if `buf` is empty.
    pub fn read(inout self, buf: SliceMut[u8]) -> Result[usize, IoError] {
        let n = __file_read(self.handle, buf.as_ptr(), buf.len(), self.pos)?
        self.pos = self.pos.wrapping_add(n.to_u64())
        Ok(n)
    }

    /// The same from byte `pos` of the file on. `read` goes on where it was.
    pub fn read_at(self, buf: SliceMut[u8], pos: u64) -> Result[usize, IoError] { __file_read(self.handle, buf.as_ptr(), buf.len(), pos) }

    /// Writes the start of `data` and returns how many bytes that was.
    pub fn write(inout self, data: Slice[u8]) -> Result[usize, IoError] {
        let n = __file_write(self.handle, data.as_ptr(), data.len(), self.pos)?
        if self.pos != !0u64 { self.pos = self.pos.wrapping_add(n.to_u64()) }
        Ok(n)
    }

    pub fn write_all(inout self, data: Slice[u8]) -> Result[(), IoError] {
        var at = 0usize
        while at < data.len() {
            let n = self.write(data[at..])?
            if n == 0usize { return Err(IoError.Failed) }
            at += n
        }
        Ok(())
    }

    /// The same as `write` at byte `pos` of the file. `write` goes on where it was.
    pub fn write_at(self, data: Slice[u8], pos: u64) -> Result[usize, IoError] { __file_write(self.handle, data.as_ptr(), data.len(), pos) }

    /// Asks the system about the file.
    pub fn stat(self) -> Result[FileStat, IoError] { __file_stat(self.handle) }
}

impl Drop for File {
    fn drop(inout self) { __file_close(self.handle) }
}

/// What the system knows about a file or folder.
pub type FileStat {
    pub size: u64,
    pub is_dir: bool,
    /// When its content changed last.
    pub modified: DateTime,
}

/// A file or folder in a folder, from `io.read_dir`.
pub type DirEntry {
    /// Without the folder.
    pub name: String,
    /// On Linux false for a link, whatever it leads to. `io.stat` follows it.
    pub is_dir: bool,
}

fn __make_dirs(path: Str) -> Result[(), IoError] {
    match __make_dir(path) {
        Ok(_) => Ok(()),
        Err(IoError.AlreadyExists) => if __stat(path)?.is_dir { Ok(()) } else { Err(IoError.AlreadyExists) },
        Err(IoError.NotFound) => match Path.parent(path) {
            None => Err(IoError.NotFound),
            Some(above) => {
                __make_dirs(above)?
                match __make_dir(path) {
                    // Another program may have been faster.
                    Err(IoError.AlreadyExists) => Ok(()),
                    done => done,
                }
            }
        },
        Err(e) => Err(e),
    }
}
