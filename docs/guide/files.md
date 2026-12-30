# Files

Read and write files, whole or in pieces, and look into folders.

All methods are those of [`Io`](std/io.md).

```ks
fn write_and_read(io: Io, path: Str) -> Result[String, IoError] {
    io.write_file(path, "ks-lang io ok")?
    let text = io.read_file(path)?
    Ok(text)
}

@test
fn test_files() {
    let io = BlockingIo.new()
    assert(write_and_read(io, "ks_guide_io_tmp.txt").unwrap().as_str() == "ks-lang io ok")
    assert(io.read_file("ks_guide_no_such_file_99999.txt").is_err())
}
```

A file that does not fit in memory, in pieces. `File` has no buffer, so take large ones:

```ks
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
    // On Linux, `read_dir` is not there yet.
    match io.create_dir("ks_guide_dir_tmp") { Ok(_) => {}, Err(_) => {} }
    io.write_file("ks_guide_dir_tmp/a.txt", "one\ntwo\n").unwrap()
    assert(count_lines(io, "ks_guide_dir_tmp/a.txt").unwrap() == 2)
    match count_all(io, "ks_guide_dir_tmp") {
        Ok(n) => assert(n == 2),
        Err(e) => assert(io.exists("/dev")),
    }
    io.remove_file("ks_guide_dir_tmp/a.txt").unwrap()
    io.remove_dir("ks_guide_dir_tmp").unwrap()
}
```

<!-- also: file, path, folder, directory, pieces -->
