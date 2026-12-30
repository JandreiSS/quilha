//! The library of NVIDIA reads the registry of Windows, and `dlss_wgpu` does not
//! say so to the linker: only programs with a window happened to bring what it needs.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let is_windows = std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    if is_windows && std::env::var_os("CARGO_FEATURE_DLSS").is_some() {
        println!("cargo:rustc-link-lib=advapi32");
    }
}
