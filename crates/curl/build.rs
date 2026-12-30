//! Links the system's libcurl: by pkg-config where its development files are
//! installed, else by the library's own name.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let found = Command::new("pkg-config").args(["--libs-only-L", "libcurl"]).output();
    match found {
        Ok(output) if output.status.success() => {
            for folder in String::from_utf8_lossy(&output.stdout).split_whitespace() {
                println!("cargo:rustc-link-search=native={}", folder.trim_start_matches("-L"));
            }
            println!("cargo:rustc-link-lib=dylib=curl");
        }
        _ => println!("cargo:rustc-link-lib=dylib:+verbatim=libcurl.so.4"),
    }
}
