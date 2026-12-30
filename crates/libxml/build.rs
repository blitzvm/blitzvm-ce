fn main() {
    println!("cargo:rerun-if-changed=src/xslt_error.c");
    #[cfg(feature = "xslt")]
    cc::Build::new().file("src/xslt_error.c").compile("blitz_xslt_error");
}
