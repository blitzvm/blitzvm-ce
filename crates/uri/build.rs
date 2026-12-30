//! Compiles uriparser, the parts of lexbor its URL parser needs, and the shim
//! between them and Rust.

use std::path::{Path, PathBuf};

/// The sources ext/uri's `config.m4` lists for uriparser.
const URIPARSER: &[&str] = &[
    "Common", "Compare", "Copy", "Escape", "File", "Ip4", "Ip4Base", "Memory", "Normalize", "NormalizeBase", "Parse",
    "ParseBase", "Query", "Recompose", "Resolve", "SetFragment", "SetHostAuto", "SetHostCommon", "SetHostIp4",
    "SetHostIp6", "SetHostIpFuture", "SetHostRegName", "SetPath", "SetPort", "SetQuery", "SetScheme", "SetUserInfo",
    "Shorten", "Version",
];

/// The folders of lexbor that are compiled.
const LEXBOR: &[&str] = &["core", "encoding", "punycode", "unicode", "url", "ports/posix/lexbor/core"];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=shim");
    println!("cargo:rerun-if-changed=vendor");

    let mut build = cc::Build::new();
    build
        .warnings(false)
        .define("URI_STATIC_BUILD", None)
        .define("URI_ENABLE_ANSI", "1")
        .define("URI_NO_UNICODE", "1")
        .include("vendor/uriparser/include")
        .include("vendor/lexbor")
        .file("shim/rfc3986.c")
        .file("shim/whatwg.c");
    build.files(URIPARSER.iter().map(|name| format!("vendor/uriparser/src/Uri{name}.c")));
    for folder in LEXBOR {
        build.files(c_files(&Path::new("vendor/lexbor/lexbor").join(folder)));
    }
    build.compile("blitz_uri");
}

fn c_files(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).expect("a folder of vendor/lexbor is missing");
    let mut files: Vec<PathBuf> = entries.map(|entry| entry.expect("a readable folder").path()).collect();
    files.retain(|path| path.extension().is_some_and(|extension| extension == "c"));
    files.sort();
    files
}
