//! Embeds `docs/guide` in ksc for `ksc doc`. The list of files is made here, so a new piece needs no entry anywhere.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let guide = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../docs/guide");
    let mut code = String::new();
    for (name, dir) in [("TOPICS", guide.clone()), ("STD", guide.join("std"))] {
        println!("cargo:rerun-if-changed={}", dir.display());
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "md") && p.file_stem().is_some_and(|s| s != "README"))
            .collect();
        files.sort();
        writeln!(code, "const {name}: &[(&str, &str)] = &[").unwrap();
        for file in files {
            let stem = file.file_stem().unwrap().to_str().unwrap();
            writeln!(code, "    ({stem:?}, include_str!({:?})),", file.display().to_string()).unwrap();
        }
        code += "];\n";
    }
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("guide.rs"), code).unwrap();
}
