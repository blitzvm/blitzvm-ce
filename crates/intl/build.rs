//! ICU's C functions carry its major version in their names
//! (`u_errorName_78`), which its headers add by macros. Here the version is
//! asked of pkg-config and added to the declarations of `src/icu.decl`.

use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icu.decl");
    let output = Command::new("pkg-config").args(["--modversion", "icu-uc"]).output();
    let output = output.expect("pkg-config is needed to find ICU");
    let version = String::from_utf8_lossy(&output.stdout).into_owned();
    let major = version.trim().split('.').next().filter(|major| !major.is_empty());
    let major = major.expect("the development files of ICU are needed");

    let declarations = std::fs::read_to_string("src/icu.decl").expect("src/icu.decl");
    let mut out = String::from("unsafe extern \"C\" {\n");
    for line in declarations.lines() {
        if let Some(rest) = line.strip_prefix("fn ") {
            let name = rest.split('(').next().unwrap_or_default();
            out.push_str(&format!("#[link_name = \"{name}_{major}\"]\npub fn {rest}\n"));
        }
    }
    out.push_str("}\n");
    let folder = std::env::var("OUT_DIR").expect("OUT_DIR");
    std::fs::write(format!("{folder}/icu.rs"), out).expect("writing icu.rs");

    shim(&folder);
    for library in ["icui18n", "icuuc"] {
        println!("cargo:rustc-link-lib=dylib:+verbatim=lib{library}.so.{major}");
    }
    println!("cargo:rustc-link-lib=dylib=stdc++");
}

/// Compiles the C++ that gives ICU's classes a C face, into a static library.
fn shim(folder: &str) {
    let library = format!("{folder}/libblitzicu.a");
    let _ = std::fs::remove_file(&library);
    for name in ["msgfmt", "calendar", "breakiterator"] {
        let source = format!("src/{name}.cpp");
        println!("cargo:rerun-if-changed={source}");
        let object = format!("{folder}/{name}.o");
        run("g++", &["-c", "-std=c++17", "-O2", "-fPIC", "-o", &object, &source]);
        run("ar", &["rcs", &library, &object]);
    }
    println!("cargo:rustc-link-search=native={folder}");
    println!("cargo:rustc-link-lib=static=blitzicu");
}

fn run(program: &str, arguments: &[&str]) {
    let status = Command::new(program).args(arguments).status();
    assert!(status.is_ok_and(|status| status.success()), "{program} is needed to build the ICU shim");
}
