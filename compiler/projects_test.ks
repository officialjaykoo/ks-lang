// Tests of `driver/toml.ks`, `driver/manifest.ks`, `driver/package_versions.ks` and `driver/lock.ks`. The commands are in `tests/projects.rs`, and
// `ksc add` in `add.rs` there.

use driver.lock
use driver.manifest
use driver.toml
use driver.package_versions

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
        ("[package]\nname = \"app\"\n[dependencies]\njson = \"github.com/a/json\"\n", "4: `github.com/a/json` needs a version, as `github.com/a/json@1.2.0`: `ksc add github.com/a/json` takes the newest one"),
        ("[package]\nname = \"app\"\n[dependencies]\njson = \"github.com/a/json@1.2\"\n", "4: `1.2` is no version: it has three numbers, as `1.2.0`"),
        ("[package]\nname = \"app\"\n[dependencies]\njson = \"github.com/-a/json@1.2.0\"\n", "4: `github.com/-a/json` is no repository: it is `github.com/OWNER/NAME`"),
        ("[package]\nname = \"app\"\n[dependencies]\nJson = \"../json\"\n", "4: `Json` cannot be the name of a package: use letters in lower case, digits and `_`, with a letter first"),
        ("[package]\nname = \"app\"\n[dependencies]\njson = \"\"\n", "4: `json` needs a repository, as `github.com/OWNER/NAME@1.2.0`, or a folder, as `../shapes`"),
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

@test
fn versions_have_an_order() {
    // That of semver.org.
    let all = ["0.9.10", "0.10.0", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2", "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "1.0.1-0", "1.2.0", "1.10.0", "2.0.0"]
    for i in 0..all.len() {
        for j in 0..all.len() {
            let (a, b) = (package_versions.version(all[checked i]).unwrap(), package_versions.version(all[checked j]).unwrap())
            assert(a.is_before(b) == (i < j))
            assert(a.text().as_str() == all[checked i])
        }
    }
    for text in ["1.0", "v1.0.0", "1.0.0-", "1.0.0-a..b", "1.0.0-01", "1.0.0+x", "1.0.0-a b", "1.0.0-a/b"][..] { assert(package_versions.version(text).is_none()) }
}

@test
fn repositories() {
    for text in ["github.com/a/b", "github.com/A-b/c_d.e-1"][..] { assert(package_versions.is_repo(text)) }
    for text in ["github.com/a", "github.com/a/", "github.com//b", "github.com/a/b/c", "github.com/a/..", "github.com/../b", "github.com/a/-b", "github.com/a/b.git", "github.com/a/b c", "gitlab.com/a/b", "https://github.com/a/b", ""][..] { assert(!package_versions.is_repo(text)) }
}

@test
fn takes_the_highest_that_is_needed() {
    var all = List[package_versions.Source].new()
    for text in ["github.com/a/json@1.2.0", "github.com/A/JSON@1.10.0", "github.com/a/json@1.9.0", "github.com/a/json@2.5.0", "github.com/a/other@1.20.0", "github.com/a/json@1.10.0-rc.1"][..] { all.push(package_versions.source(text).unwrap()) }
    let used = fn(text: Str) => {
        let best = package_versions.highest(all, package_versions.source(text).unwrap())
        best.version.text()
    }
    assert(used("github.com/a/json@1.2.0").as_str() == "1.10.0")
    assert(used("github.com/a/json@2.0.0").as_str() == "2.5.0")
    assert(used("github.com/a/other@1.20.0").as_str() == "1.20.0")
}

@test
fn the_lock_file() {
    let (commit, hash) = ("0123456789abcdef0123456789abcdef01234567", "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef")
    let line = fn(repo: Str, version: Str) => f"{repo} {version} {commit} {hash}\n".to_string()
    let (a, b, c) = (line("github.com/a/json", "1.2.0"), line("github.com/a/json", "1.10.0"), line("github.com/b/a", "0.1.0"))
    // Any order, and the ends of lines of Windows. It is written sorted.
    let found = lock.read(f"{c}{b}{a}".to_string().replaced("\n", "\r\n").as_str()).unwrap()
    assert(lock.write(found) == f"{a}{b}{c}".to_string())
    assert(lock.find(found, package_versions.source("github.com/A/Json@1.10.0").unwrap()).is_some())
    assert(lock.find(found, package_versions.source("github.com/a/json@1.3.0").unwrap()).is_none())
    // As after a merge that did not work, a line that is there twice, and a short hash.
    for text in [f"{a}<<<<<<< HEAD\n".to_string(), f"{a}{a}".to_string(), f"{a}github.com/b/a 0.1.0 {commit} abc\n".to_string()][..] {
        match lock.read(text.as_str()) {
            Ok(_) => assert(false),
            Err(number) => assert(number == 2),
        }
    }
}

@test
fn a_new_line_in_the_file() {
    let new = fn(text: Str, name: Str) => manifest.with_dependency(text, name, "github.com/a/json@1.3.0").unwrap()
    assert(new("[package]\nname = \"app\"", "json").as_str() == "[package]\nname = \"app\"\n\n[dependencies]\njson = \"github.com/a/json@1.3.0\"\n")
    let text = "[dependencies] # own\r\nb = \"../b\"\r\njson = 'github.com/a/json@1.2.0' # a comment\r\n\r\n[link]\r\ndirs = []\r\n"
    assert(new(text, "json").as_str() == text.replaced("1.2.0", "1.3.0").as_str())
    assert(new(text, "c").as_str() == text.replaced("comment\r\n", "comment\r\nc = \"github.com/a/json@1.3.0\"\r\n").as_str())
    assert(new("[dependencies]", "c").as_str() == "[dependencies]\nc = \"github.com/a/json@1.3.0\"")
}
