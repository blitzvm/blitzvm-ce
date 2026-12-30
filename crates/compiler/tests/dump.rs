//! The instructions of a few small files, so that a change of them is visible
//! as a test failure. `BLITZ_WRITE_DUMPS=1` writes the expected texts anew.

use std::path::Path;

#[test]
fn dumps_are_as_expected() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/dump");
    for entry in std::fs::read_dir(&folder).expect("the folder of dumps") {
        let path = entry.expect("a folder entry").path();
        if path.extension().is_none_or(|e| e != "php") {
            continue;
        }
        let source = std::fs::read(&path).expect("the script");
        let program = blitz_syntax::parse(&source).expect("the script parses");
        let unit = blitz_compiler::compile_listing(&program).expect("the script compiles");
        let dump = blitz_compiler::dump::dump(&unit);
        let expected = path.with_extension("dump");
        if std::env::var_os("BLITZ_WRITE_DUMPS").is_some() {
            std::fs::write(&expected, &dump).expect("the dump is written");
        }
        let written = std::fs::read_to_string(&expected).unwrap_or_default();
        assert_eq!(dump, written, "{}", path.display());
    }
}
