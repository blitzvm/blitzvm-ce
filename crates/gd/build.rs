//! Links the system's libgd by the library's own name, so that its
//! development files are not needed.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-lib=dylib:+verbatim=libgd.so.3");
}
