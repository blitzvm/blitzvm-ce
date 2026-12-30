//! The moment of the build, for `PHP_BUILD_DATE`.

use std::process::Command;

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=SOURCE_DATE_EPOCH");
    // The layout of C's `__DATE__` and `__TIME__`, which `main.c` joins.
    let mut date = Command::new("date");
    date.env("LC_ALL", "C").arg("+%b %e %Y %H:%M:%S");
    if let Ok(epoch) = std::env::var("SOURCE_DATE_EPOCH") {
        date.arg("-u").arg("-d").arg(format!("@{epoch}"));
    }
    let built = date.output().ok().filter(|output| output.status.success());
    let built = built.and_then(|output| String::from_utf8(output.stdout).ok());
    let built = built.as_deref().map_or("Jan  1 1970 00:00:00", str::trim_end);
    println!("cargo::rustc-env=PHP_BUILD_DATE={built}");
}
