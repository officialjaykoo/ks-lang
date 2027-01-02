//! `@derive(Encode, Decode)`, `@name` and `std.data`, with the small format of `tests/data/words.pa`.

use std::process::Command;

fn pado(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_pado")).current_dir(env!("CARGO_MANIFEST_DIR")).args(args).output().expect("run pado");
    (out.status.success(), String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr))
}

/// Each prints what is not as it should be.
#[test]
fn values_go_to_a_format_and_back() {
    let (is_right, text) = pado(&["run", "tests/data/main.pa"]);
    assert!(is_right && text.trim() == "done", "{text}");
}

/// Whatever is wrong in the text, what was read before it is dropped once.
#[test]
fn a_wrong_text_leaves_nothing() {
    let (is_right, text) = pado(&["run", "tests/data/leaks.pa", "--count-allocs"]);
    assert!(is_right && text.contains("134 wrong, 0 left"), "{text}");
}

#[test]
fn wrong_derives_and_names() {
    let dir = std::env::temp_dir().join(format!("pado_derive_data_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut bad = String::new();
    for (i, (src, code, wanted)) in [
        ("@derive(Decode)\ntype A { at: Str }", "E0028", "`@derive(Decode)` needs `Decode` for each part, and `Str` does not have it"),
        ("type P { x: i64 }\n@derive(Encode)\nenum A { X, Y(List[P]) }", "E0028", "and `List[P]` does not have it"),
        ("type P { x: i64 }\n@derive(Encode)\ntype A[T] { x: P, y: T }", "E0028", "and `P` does not have it"),
        ("type A { @name(\"x\") a: i64 }", "E0028", "`@name` of the field `a` does nothing"),
        ("@derive(Encode)\ntype A { @name(\"\") a: i64 }", "E0028", "the name outside of the field `a` is empty"),
        ("@derive(Encode)\ntype A { @name(\"a\\\"b\") a: i64 }", "E0028", "the name outside of the field `a`"),
        ("@derive(Encode)\ntype A { @name(\"b\") a: i64, pub b: i64 }", "E0028", "another field has the name that `@name` gives to `a`"),
        ("@derive(Encode)\ntype A { @name(\"x\") a: i64, @name(\"x\") b: i64 }", "E0028", "another field has the name that `@name` gives to `b`"),
        ("@derive(Encode)\ntype A { @name(\"x\") @name(\"y\") a: i64 }", "E0002", "duplicate attribute `@name`"),
        ("type A { @nme(\"x\") a: i64 }", "E0002", "unknown field attribute `@nme`"),
        ("type A { @name(x) a: i64 }", "E0002", "`@name` needs one text"),
        ("enum A { @name(\"x\") X }", "E0028", "`@name` of the variant `X` does nothing"),
        ("@derive(Encode)\nenum A { @name(\"\") X }", "E0028", "the name outside of the variant `X` is empty"),
        ("@derive(Encode)\nenum A { @name(\"Y\") X, Y }", "E0028", "another variant has the name that `@name` gives to `X`"),
        ("@derive(Encode)\nenum A { @name(\"x\") X, @name(\"x\") Y }", "E0028", "another variant has the name that `@name` gives to `Y`"),
    ]
    .iter()
    .enumerate()
    {
        let file = dir.join(format!("t{i}.pa"));
        std::fs::write(&file, format!("{src}\nfn main() {{}}\n")).unwrap();
        let (is_right, text) = pado(&["check", file.to_str().unwrap(), "--error-format=json"]);
        if is_right || !text.contains(code) || !text.contains(&wanted.replace('"', "\\\"")) {
            bad += &format!("{src}\nwants {code} {wanted}:\n{text}\n");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(bad.is_empty(), "{bad}");
}
