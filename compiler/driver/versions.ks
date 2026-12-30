// Versions of packages, and where a package comes from.
//
//     let of = versions.source("github.com/officialjaykoo/ks-json@1.2.0")?

@derive(Clone, Eq)
pub type Version {
    pub numbers: (usize, usize, usize),
    // What stands behind a `-`, as `beta.1`, or nothing.
    pub pre: String,
}

// A package in a repository, at least of this version.
@derive(Clone, Eq)
pub type Source {
    // As `github.com/owner/name`, how it was written. `key` is what two of them are compared by.
    pub repo: String,
    pub version: Version,
}

comptime let HOST: Str = "github.com/"

fn is_number(text: Str) -> bool {
    !text.is_empty() && text.bytes().all(fn(byte) => byte >= 48 && byte <= 57) && (text.byte_len() == 1 || !text.starts_with("0"))
}

fn is_letter(byte: u8) -> bool { (byte >= 48 && byte <= 57) || (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122) || byte == 45 }

// Three numbers, and a pre-release if there is one: `1.2.0`, `1.2.0-beta.1`.
pub fn version(text: Str) -> Option[Version] {
    let (front, pre) = text.split_once("-").unwrap_or((text, ""))
    if front.byte_len() < text.byte_len() && pre.is_empty() { return None }
    var numbers = List[usize].with_capacity(3)
    for part in front.split(".") {
        if !is_number(part) { return None }
        numbers.push(part.try_parse_usize()?)
    }
    if numbers.len() != 3 { return None }
    if !pre.is_empty() {
        for part in pre.split(".") {
            let is_right = !part.is_empty() && part.bytes().all(is_letter)
            // A number with a 0 in front would be another text for the same version.
            if !is_right || (part.bytes().all(fn(byte) => byte >= 48 && byte <= 57) && !is_number(part)) { return None }
        }
    }
    Some(Version(numbers: (numbers[0], numbers[1], numbers[2]), pre: pre.to_string()))
}

// Whether one part of a pre-release comes before another. Numbers come before words.
fn is_part_before(a: Str, b: Str) -> bool {
    let (one, two) = (is_number(a), is_number(b))
    if one != two { return one }
    if one && a.byte_len() != b.byte_len() { return a.byte_len() < b.byte_len() }
    a < b
}

impl Version {
    pub fn text(self) -> String {
        let (a, b, c) = self.numbers
        let dash = if self.pre.is_empty() { "" } else { "-" }
        f"{a}.{b}.{c}{dash}{self.pre}".to_string()
    }

    // The order of semver.org: a pre-release comes before its version.
    pub fn is_before(self, other: Version) -> bool {
        if self.numbers != other.numbers { return self.numbers < other.numbers }
        if self.pre.is_empty() || other.pre.is_empty() { return !self.pre.is_empty() && other.pre.is_empty() }
        var parts = List[Str].new()
        for part in other.pre.as_str().split(".") { parts.push(move part) }
        var count = 0usize
        for part in self.pre.as_str().split(".") {
            if count == parts.len() { return false }
            let next = parts[checked count]
            if part != next { return is_part_before(part, next) }
            count += 1
        }
        count < parts.len()
    }
}

impl Source {
    // GitHub does not tell `A/B` from `a/b`.
    pub fn key(self) -> String { self.repo.lowercased() }

    // Whether one version can stand for both: the first number is the same.
    pub fn is_same_line(self, other: Source) -> bool { self.key() == other.key() && self.version.numbers.0 == other.version.numbers.0 }

    pub fn text(self) -> String { f"{self.repo} {self.version.text()}".to_string() }
}

fn is_part_of_repo(text: Str) -> bool {
    !text.is_empty() && !text.starts_with("-") && !text.starts_with(".") && text.bytes().all(fn(byte) => is_letter(byte) || byte == 46 || byte == 95)
}

// Whether git can get this name: only letters, digits, `.`, `-` and `_`, so nothing in it is an option or another folder.
pub fn is_repo(text: Str) -> bool {
    let rest = match text.strip_prefix(HOST) {
        Some(rest) => rest,
        None => return false,
    }
    match rest.split_once("/") {
        Some((owner, name)) => is_part_of_repo(owner) && is_part_of_repo(name) && !name.ends_with(".git") && !name.ends_with("."),
        None => false,
    }
}

// Whether it means a repository, right or wrong, and no folder.
pub fn is_source(text: Str) -> bool { text.starts_with(HOST) }

// What stands behind a name in `[dependencies]`.
pub fn source(text: Str) -> Result[Source, String] {
    let (repo, of) = text.split_once("@").unwrap_or((text, ""))
    if !is_repo(repo) { return Err(f"`{repo}` is no repository: it is `github.com/OWNER/NAME`".to_string()) }
    if of.is_empty() { return Err(f"`{repo}` needs a version, as `{repo}@1.2.0`: `ksc add {repo}` takes the newest one".to_string()) }
    match version(of) {
        Some(found) => Ok(Source(repo: repo.to_string(), version: found)),
        None => Err(f"`{of}` is no version: it has three numbers, as `1.2.0`".to_string()),
    }
}

// Of all that is needed, the versions that are used: for each repository and first number the highest that something asks for, and never a newer one.
pub fn highest(all: List[Source], of: Source) -> Source {
    var best = of.clone()
    for other in all { if other.is_same_line(of) && best.version.is_before(other.version) { best = other.clone() } }
    best
}
