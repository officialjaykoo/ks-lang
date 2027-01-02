//! The standard streams: the order of what is written, and the ways to read.

use super::*;

/// A program that writes in every way, then ends as `end` says.
fn writes(end: &str) -> String {
    let long = "x".repeat(5000);
    format!(
        r##"fn main() {{
    let io = BlockingIo.new()
    io.println("1")
    io.write_bytes("2\n".as_bytes())
    io.print("3\n")
    io.eprintln("e1")
    io.write_bytes("{long}\n".as_bytes())
    io.println("{long}")
    io.write_bytes("4".as_bytes())
    io.println(f" {{5}}")
    io.write_bytes("".as_bytes())
    io.eprint("e2\n")
    io.write_bytes("6\n".as_bytes())
    {end}
}}
"##
    )
}

fn written() -> String {
    let long = "x".repeat(5000);
    format!("1\n2\n3\n{long}\n{long}\n4 5\n6\n")
}

#[test]
fn output_keeps_the_order_of_the_program() {
    let got = build_and_stop("order", &[], &writes(""), &["a"]);
    assert_eq!(got, [(true, written(), "e1\ne2\n".to_string())]);
    // A stop writes out what is kept back, and then says why.
    let end = "let xs = List[i64].new()\n    io.println(f\"{xs[checked io.args().len()]}\")";
    let (ok, out, err) = build_and_stop("order_stop", &[], &writes(end), &["a"]).remove(0);
    assert!(!ok);
    assert_eq!(out, written());
    assert!(err.starts_with("e1\ne2\nt.pa:") && err.contains("stopped: index 2 is out of bounds"), "{err}");
}

/// A file gets the same bytes, and those of both streams in the order they go out, if both are one.
#[test]
fn output_to_a_file_keeps_its_order_and_flush_puts_it_before_stderr() {
    let dir = std::env::temp_dir().join(format!("pado_order_file_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = writes("io.flush()\n    io.eprintln(\"e3\")\n    io.write_bytes(\"7\\n\".as_bytes())");
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "-o", "t.exe"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let file = std::fs::File::create(dir.join("out.txt")).unwrap();
    let both = file.try_clone().unwrap();
    assert!(Command::new(dir.join("t.exe")).stdout(file).stderr(both).status().unwrap().success());
    let got = std::fs::read_to_string(dir.join("out.txt")).unwrap().replace("\r\n", "\n");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(got.ends_with("6\ne3\n7\n"), "{got}");
    assert_eq!(got.replace("e1\n", "").replace("e2\n", "").replace("e3\n7\n", ""), written());
}

#[test]
fn lines_and_the_rest_of_the_input_mix() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    var text = String.from_str("old")
    var raw = Bytes.new()
    io.println(f"{io.read_line_into(&text).unwrap()} {text}")
    io.println(f"{io.read_line_bytes_into(&raw).unwrap()} {raw.len()}")
    match io.read_line_into(&text) {
        Err(IoError.InvalidUtf8) => io.println(f"not UTF-8 {text.byte_len()}"),
        _ => io.println("wrong"),
    }
    let line = io.read_line().unwrap().unwrap()
    io.println(f"{line.byte_len()}")
    let rest = io.read_all_bytes().unwrap()
    io.println(f"{rest.len()}")
    io.write_bytes(rest.as_slice()[checked rest.len() - 9usize..])
    io.println(f"{io.read_line_into(&text).unwrap()} {text.byte_len()} {io.read_line().unwrap().is_none()} {io.read_all().unwrap().byte_len()}")
}
"##;
    let mut input = b"one\r\n\xff\x00\r\n\xc3\n".to_vec();
    // This line and what follows are longer than the buffer.
    input.extend(vec![b'a'; 70_000]);
    input.push(b'\n');
    input.extend(vec![b'b'; 200_000]);
    // Control-Z ended the input of a Windows program once.
    input.extend(b"\r\nx\x1a\r\nend");
    let out = build_and_run("mix_input", src, &[(&input, "1")]);
    assert_eq!(out[0], "true one\ntrue 2\nnot UTF-8 0\n70000\n200009\n\nx\x1a\nendfalse 0 true 0\n");
}

#[test]
fn all_of_the_input_as_text() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    match io.read_all() {
        Ok(s) => io.println(f"{s.byte_len()} {s.count_chars()}"),
        Err(IoError.InvalidUtf8) => io.println("not UTF-8"),
        Err(_) => io.println("failed"),
    }
}
"##;
    let big = "é\n".repeat(100_000);
    let runs: &[(&[u8], &str)] = &[(b"", "1"), (b"a\r\n", "1"), (big.as_bytes(), "1"), (b"ab\xe9", "1")];
    assert_eq!(build_and_run("read_all", src, runs), ["0 0\n", "3 3\n", "300000 200000\n", "not UTF-8\n"]);
}

/// A line is read as soon as it is there: the other side may wait for the answer.
#[test]
fn a_line_is_read_before_the_input_ends() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let src = "fn main() {\n    let io = BlockingIo.new()\n    var line = String.new()\n    \
        while io.read_line_into(&line).unwrap() {\n        io.println(f\"got {line}\")\n        io.flush()\n    }\n}\n";
    let dir = std::env::temp_dir().join(format!("pado_dialog_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("t.pa"), src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(&dir).args(["build", "t.pa", "-o", "t.exe"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut child = Command::new(dir.join("t.exe")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut to, from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let (send, answers) = std::sync::mpsc::channel();
    std::thread::spawn(move || BufReader::new(from).lines().for_each(|l| send.send(l.unwrap()).unwrap()));
    for word in ["a", "bc"] {
        writeln!(to, "{word}").unwrap();
        let answer = answers.recv_timeout(std::time::Duration::from_secs(20));
        if answer.is_err() {
            let _ = child.kill();
        }
        assert_eq!(answer.unwrap(), format!("got {word}"));
    }
    drop(to);
    assert!(child.wait().unwrap().success());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each thread gets whole lines, and each line goes to one thread.
#[test]
fn threads_share_the_input() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    let sum = par for(grain: 1) t in 0usize..4usize reduce(+: 0) {
        let io = io
        var line = String.new()
        var part = 0
        while io.read_line_into(&line).unwrap() {
            part += i64.try_parse(line.as_bytes()).unwrap()
        }
        part
    }
    io.println(f"{sum}")
}
"##;
    let input: String = (0..50_000).map(|i| format!("{i}\n")).collect();
    let out = build_and_run("threads_input", src, &[(input.as_bytes(), "4"), (input.as_bytes(), "1")]);
    assert_eq!(out, ["1249975000\n", "1249975000\n"]);
}

#[test]
fn numbers_are_read_from_bytes() {
    let src = r##"fn main() {
    let io = BlockingIo.new()
    let input = io.read_all_bytes().unwrap()
    let words = "|-|+|0|-0|+7| 42 |4 2|12x|--1|000000000000000000000000000012|9223372036854775807|9223372036854775808|-9223372036854775808|-9223372036854775809|18446744073709551615|18446744073709551616|100000000000000000000"
    for w in words.split("|") {
        io.println(f"{i64.try_parse(w.as_bytes()):?} {w.try_parse_usize():?}".to_string().as_str())
    }
    let all = input.as_slice()
    var at = 0usize
    for i in 0..7 {
        let v = i64.try_next(all, &at)
        io.println(f"{v:?} {at}".to_string().as_str())
        if v.is_none() { at += 23usize }
    }
    at = 0usize
    io.println(f"{usize.try_next(all, &at):?} {usize.try_next(all, &at):?} {at}".to_string().as_str())
    // A digit behind the end is not read.
    at = 2usize
    io.println(f"{i64.try_next(all[checked ..1], &at):?} {usize.try_next(all[checked ..1], &at):?} {at}".to_string().as_str())
}
"##;
    let out = build_and_run("numbers", src, &[(b"  1 -2\r\n+3\t12345678901234567890123 4 ", "1")]);
    let want = "None None\nNone None\nNone None\nSome(0) Some(0)\nSome(0) None\nSome(7) Some(7)\nSome(42) Some(42)\nNone None\n\
        None None\nNone None\nSome(12) Some(12)\nSome(9223372036854775807) Some(9223372036854775807)\n\
        None Some(9223372036854775808)\nSome(-9223372036854775808) None\nNone None\nNone Some(18446744073709551615)\n\
        None None\nNone None\n\
        Some(1) 3\nSome(-2) 6\nSome(3) 10\nNone 11\nSome(4) 36\nNone 37\nNone 60\nSome(1) None 4\nNone None 2\n";
    assert_eq!(out[0], want);
}
