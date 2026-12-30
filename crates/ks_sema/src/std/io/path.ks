// Paths are plain text, which `Io` takes as it is. These functions join and split it, and never ask the system.

/// Functions for paths. On Windows both `\` and `/` separate, and `C:` and `\\server\share` can stand in front.
pub type Path {
    _tag: u8,
}

/// Where the part of a path begins that has names: behind `/`, `C:\` or `\\server\share\`.
fn __path_start(p: Slice[u8]) -> usize {
    var at = __path_prefix(p)
    while at < p.len() && __path_separates(p[at]) { at += 1usize }
    at
}

/// The start and the end of its last name.
fn __path_name(p: Slice[u8]) -> (usize, usize) {
    let start = __path_start(p)
    var end = p.len()
    while end > start && end <= p.len() && __path_separates(p[end - 1usize]) { end -= 1usize }
    var from = end
    while from > start && from <= p.len() && !__path_separates(p[from - 1usize]) { from -= 1usize }
    (from, end)
}

/// A part of a path. Its ends are next to ASCII or at an end, so it is text too.
fn __path_part(path: Str, from: usize, to: usize) -> Str { __str_from_raw(__ptr_offset[u8](__str_raw_ptr(path), from), to - from) }

impl Path {
    /// `name` in the folder `dir`. If one is empty, the other one, and if `name` is a whole path itself, `name`.
    pub fn joined(dir: Str, name: Str) -> String {
        let (a, b) = (dir.as_bytes(), name.as_bytes())
        if a.len() == 0usize || Path.is_absolute(name) || (b.len() > 0usize && __path_separates(b[0usize])) { return name.to_string() }
        var made = String.with_capacity(a.len() + 1usize + b.len())
        made.push_str(dir)
        if b.len() > 0usize {
            // `C:` alone is the current folder of that drive.
            if !__path_separates(a[a.len() - 1usize]) && !(a.len() == 2usize && __path_prefix(a) == 2usize) { made.push(__path_separator()) }
            made.push_str(name)
        }
        made
    }

    /// The last name in `path`, or an empty text if there is none.
    pub fn file_name(path: Str) -> Str {
        let (from, end) = __path_name(path.as_bytes())
        __path_part(path, from, end)
    }

    /// The folder that the last name is in, or `None` if `path` says nothing about it.
    pub fn parent(path: Str) -> Option[Str] {
        let p = path.as_bytes()
        let start = __path_start(p)
        var end = __path_name(p).0
        if end >= p.len() || end == 0usize { return None }
        while end > start && end <= p.len() && __path_separates(p[end - 1usize]) { end -= 1usize }
        Some(__path_part(path, 0usize, end))
    }

    /// Where the `.` of the extension is in the last name, or its end. A `.` at its start belongs to the name.
    fn dot(name: Str) -> usize {
        let p = name.as_bytes()
        var at = p.len()
        while at > 1usize && at <= p.len() {
            at -= 1usize
            if p[at] == 46u8 { return if name == ".." { p.len() } else { at } }
        }
        p.len()
    }

    /// `gz` for `a/b.tar.gz`, or an empty text.
    pub fn extension(path: Str) -> Str {
        let name = Path.file_name(path)
        let at = Path.dot(name)
        if at < name.byte_len() { __path_part(name, at + 1usize, name.byte_len()) } else { __path_part(name, at, at) }
    }

    /// The last name without its extension: `b.tar` for `a/b.tar.gz`.
    pub fn stem(path: Str) -> Str {
        let name = Path.file_name(path)
        __path_part(name, 0usize, Path.dot(name))
    }

    /// Whether it does not depend on the current folder.
    pub fn is_absolute(path: Str) -> bool { __path_is_absolute(path.as_bytes()) }
}
