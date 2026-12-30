// Tests of `driver/toml.ks` and `driver/manifest.ks`. The commands are in `crates/ksc/tests/projects.rs`.

use driver.manifest
use driver.toml

// What is wrong, as `line: text`, or nothing.
fn wrong_in(text: Str) -> String {
    match manifest.read(text, "0.2.0") {
        Ok(_) => String.new(),
        Err(of) => f"{of.line}: {of.text}".to_string(),
    }
}

@test
fn reads_what_it_knows() {
    let text = "# a comment\r\n[ package ] # another\r\nname = \"app\"\r\nksc = '0.2.0'\r\n\r\n[dependencies]\n[link]\ndirs = [ # over lines\n  \"a#b\",\n  'c\\d',\n]\n"
    let found = manifest.read(text, "0.2.0").unwrap()
    assert(found.name.as_str() == "app" && found.dirs.len() == 2)
    assert(found.dirs[checked 0].as_str() == "a#b" && found.dirs[checked 1].as_str() == "c\\d")
}

@test
fn reads_strings() {
    let tables = toml.read("a = \"\\\"x\\\\ \\t\"\nb = []\nc = \"é\"").unwrap()
    let entries = tables[checked 0].entries.clone()
    assert(entries[checked 0].values[checked 0].as_str() == "\"x\\ \t")
    assert(entries[checked 1].is_list && entries[checked 1].values.is_empty())
    assert(entries[checked 2].values[checked 0].as_str() == "é")
}

@test
fn says_what_is_wrong_and_where() {
    for of in [
        ("[package]\nname = \"app\n", "2: this string has no end in its line"),
        ("[package]\nname = app\n", "2: expected a string in quotes"),
        ("[package]\nname = \"app\" x\n", "2: expected the end of the line"),
        ("[package]\nname = \"a\"\nname = \"b\"\n", "3: `name` is there twice"),
        ("[package]\nname = \"a\"\n[package]\n", "3: the table `[package]` is there twice"),
        ("[package.x]\n", "1: expected `]` behind the name of the table"),
        ("[package]\nname\n", "2: expected `=` behind `name`"),
        ("[link]\ndirs = [\"a\" \"b\"]\n", "2: expected `,` or `]`"),
        ("[link]\ndirs = [\n\"a\",", "3: expected a string in quotes"),
        ("name = \"app\"\n", "1: unknown key `name` in front of the first table"),
        ("[package]\nname = \"app\"\nversion = \"1.0.0\"\n", "3: unknown key `version` in `[package]`"),
        ("[package]\nname = \"app\"\n[tools]\n", "3: unknown table `[tools]`"),
        ("[package]\nname = [\"app\"]\n", "2: `name` is one string"),
        ("[package]\nname = \"app\"\n[link]\ndirs = \"lib\"\n", "4: `dirs` is a list of strings"),
        ("[link]\n\n[package]\n", "3: `[package]` needs a `name`"),
        ("[package]\nname = \"app\"\nksc = \"0.10.0\"\n", "3: this package needs ksc 0.10.0 or later, and this is ksc 0.2.0"),
        ("[package]\nname = \"app\"\nksc = \"1\"\n", "3: `1` is no version: it has three numbers, as `0.1.0`"),
        ("[package]\nname = \"app\"\n[dependencies]\njson = \"github.com/a/json@1.0.0\"\n", "4: this version of ksc cannot fetch packages yet: a dependency is a folder, as `../shapes`"),
        ("[package]\nname = \"app\"\n[dependencies]\nJson = \"../json\"\n", "4: `Json` cannot be the name of a package: use letters in lower case, digits and `_`, with a letter first"),
        ("[package]\nname = \"app\"\n[dependencies]\njson = \"\"\n", "4: `json` needs a folder, as `../shapes`"),
    ][..] {
        let found = wrong_in(of.0)
        if found.as_str() != of.1 { BlockingIo.new().println(f"{of.0}\n{found}\nand not\n{of.1}") }
        assert(found.as_str() == of.1)
    }
}

@test
fn names_and_versions() {
    for name in ["a", "ks_json2"][..] { assert(manifest.is_name(name)) }
    for name in ["", "std", "mod", "A", "a-b", "2d", "_a", "é", "a.b", "a/b", "fn", "type"][..] { assert(!manifest.is_name(name)) }
    assert(manifest.version("1.20.3").unwrap() == (1, 20, 3))
    for text in ["", "1", "1.2", "1.2.3.4", "1.2.x", "+1.2.3", "01.2.3", "1..3", "99999999999999999999999.0.0"][..] { assert(manifest.version(text).is_none()) }
}
