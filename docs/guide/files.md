# Files

Read and write files, whole or in pieces, and look into folders.

All methods are those of [`Io`](std/io.md).

```pado
fn write_and_read(io: Io, path: Str) -> Result[String, IoError] {
    io.write_file(path, "pado-lang io ok")?
    let text = io.read_file(path)?
    Ok(text)
}

@test
fn test_files() {
    let io = BlockingIo.new()
    assert(write_and_read(io, "pado_guide_io_tmp.txt").unwrap().as_str() == "pado-lang io ok")
    assert(io.read_file("pado_guide_no_such_file_99999.txt").is_err())
}
```

A file that does not fit in memory, in pieces. `File` has no buffer, so take large ones:

```pado
use std.io.Path

fn count_lines(io: Io, path: Str) -> Result[usize, IoError] {
    var file = io.open_file(path)?
    var buf = List[u8].filled(65536, 0)
    var lines = 0usize
    loop {
        let n = file.read(buf.as_slice_mut())?
        if n == 0 { return Ok(lines) }
        for b in buf[checked ..n] { if b == 10 { lines += 1 } }
    }
}

fn count_all(io: Io, dir: Str) -> Result[usize, IoError] {
    var lines = 0usize
    for entry in io.read_dir(dir)?.iter() {
        let path = Path.joined(dir, entry.name.as_str())
        lines += if entry.is_dir { count_all(io, path.as_str())? } else { count_lines(io, path.as_str())? }
    }
    Ok(lines)
}

@test
fn test_folder() {
    let io = BlockingIo.new()
    io.create_dir("pado_guide_dir_tmp").unwrap()
    io.write_file("pado_guide_dir_tmp/a.txt", "one\ntwo\n").unwrap()
    assert(count_lines(io, "pado_guide_dir_tmp/a.txt").unwrap() == 2)
    assert(count_all(io, "pado_guide_dir_tmp").unwrap() == 2)
    io.remove_file("pado_guide_dir_tmp/a.txt").unwrap()
    io.remove_dir("pado_guide_dir_tmp").unwrap()
}
```

<!-- also: file, path, folder, directory, pieces -->
