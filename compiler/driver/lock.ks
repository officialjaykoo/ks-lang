// `ks.lock`: which commit each version of a package is, and the hash of its files. `ksc add` writes it, and builds only read it.
//
//     github.com/officialjaykoo/ks-json 1.2.0 631bc8eb8f9a1b899e6e95c88b2284be15656cde 9f86d081884c7d65...
//
// It has a line for each version that some package of the program asks for, also if a higher one is used: so a build can choose again and see that
// the file still fits.

use driver.package_versions
use driver.package_versions.Source

pub comptime let FILE: Str = "ks.lock"

@derive(Clone)
pub type Line {
    pub of: Source,
    // 40 digits.
    pub commit: String,
    // 64 digits, of SHA-256.
    pub hash: String,
}

pub fn is_hex(text: Str, count: usize) -> bool {
    text.byte_len() == count && text.bytes().all(fn(byte) => (byte >= 48 && byte <= 57) || (byte >= 97 && byte <= 102))
}

fn line(text: Str) -> Option[Line] {
    var parts = List[Str].new()
    for part in text.split(" ") { parts.push(move part) }
    if parts.len() != 4 || !package_versions.is_repo(parts[0]) || !is_hex(parts[2], 40) || !is_hex(parts[3], 64) { return None }
    let version = package_versions.version(parts[1])?
    Some(Line(of: Source(repo: parts[0].to_string(), version: version), commit: parts[2].to_string(), hash: parts[3].to_string()))
}

// If a line is wrong, its number.
pub fn read(text: Str) -> Result[List[Line], usize] {
    var made = List[Line].new()
    for (i, one) in text.split("\n").enumerate() {
        if one.trim().is_empty() { continue }
        match line(one.trim()) {
            Some(found) => {
                if find(made, found.of).is_some() { return Err(i + 1) }
                made.push(move found)
            }
            None => return Err(i + 1),
        }
    }
    Ok(made)
}

pub fn find(all: List[Line], of: Source) -> Option[Line] {
    for one in all { if one.of.key() == of.key() && one.of.version == of.version { return Some(one.clone()) } }
    None
}

// Sorted, so that it only depends on what is needed.
pub fn write(all: List[Line]) -> String {
    var lines = all.clone()
    lines.sort_by(fn(a, b) => if a.of.key() == b.of.key() { a.of.version.is_before(b.of.version) } else { a.of.key() < b.of.key() })
    var made = String.new()
    for one in lines { made.write_format(f"{one.of.key()} {one.of.version.text()} {one.commit} {one.hash}\n") }
    made
}
