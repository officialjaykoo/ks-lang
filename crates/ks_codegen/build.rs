// MSYS2's static LLVM uses libffi (ExecutionEngine interpreter), but its
// `llvm-config --system-libs --link-static` omits `-lffi`. Add it here.
fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if os == "windows" && env == "gnu" {
        println!("cargo:rustc-link-lib=ffi");
    }
    println!("cargo:rerun-if-changed=build.rs");
}
