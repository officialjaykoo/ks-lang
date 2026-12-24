# Files

Read and write whole files.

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

<!-- also: file, path -->
