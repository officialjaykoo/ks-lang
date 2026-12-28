use std::process::Command;

// MSYS2's static LLVM uses libffi (ExecutionEngine interpreter), but its
// `llvm-config --system-libs --link-static` omits `-lffi`. Add it here.
fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "windows" && env == "gnu" {
        println!("cargo:rustc-link-lib=ffi");
        // Again, after LLVM, for the unit tests of this crate.
        println!("cargo:rustc-link-arg=-lffi");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=cpp");

    // The `llvm-config` that llvm-sys chose.
    let config = std::env::var("DEP_LLVM_23_CONFIG_PATH").expect("llvm-sys tells where llvm-config is");
    let ask = |what: &str| {
        let out = Command::new(&config).arg(what).output().unwrap_or_else(|e| panic!("running {config} {what}: {e}"));
        assert!(out.status.success(), "{config} {what} failed");
        String::from_utf8(out.stdout).expect("llvm-config prints UTF-8").trim().to_string()
    };
    let mut shim = cc::Build::new();
    shim.cpp(true).std("c++17").file("cpp/pgo.cpp").file("cpp/base_cases.cpp").include(ask("--includedir")).warnings(false);
    shim.define("__STDC_CONSTANT_MACROS", None).define("__STDC_FORMAT_MACROS", None).define("__STDC_LIMIT_MACROS", None);
    if ask("--has-rtti") == "NO" {
        shim.flag("-fno-rtti");
    }
    shim.compile("ks_pgo");
}
