// The inputs that a `run.py` gives to a program.

// Those that `list` names, a path on each line, or that a `.pack` has: a path and a text, with a 0 byte behind each.
pub fn read_files(io: Io, list: Str) -> Result[List[(String, String)], IoError] {
    let names = io.read_file(list)?
    var files = List[(String, String)].new()
    if list.ends_with(".pack") {
        var path = ""
        var is_path = true
        for piece in names.split("\0") {
            if is_path { path = piece } else { files.push((path.to_string(), piece.to_string())) }
            is_path = !is_path
        }
        return Ok(files)
    }
    for path in names.lines() {
        files.push((path.to_string(), io.read_file(path)?))
    }
    Ok(files)
}
