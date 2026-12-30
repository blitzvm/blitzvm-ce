//! The zlib extension on the system's zlib (`blitz-zlib`): the one-shot and
//! incremental functions, gzip files and `compress.zlib://`, the `zlib.*`
//! stream filters and compression of output.
//!
//! Behaviour follows php-src ext/zlib (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod codec;
mod context;
mod filter;
mod gz;
mod output;

use crate::builtin::Table;
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;

pub use filter::filter;
pub use gz::open;
pub use output::start_handler;

pub const EXTENSION: Extension = Extension {
    name: "zlib",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("zlib.php"),
    constants: include_str!("constants.tsv"),
    ini: &[("zlib.output_compression", "0"), ("zlib.output_compression_level", "-1"), ("zlib.output_handler", "")],
    owns: |name| ["gz", "ob_gz", "deflate_", "inflate_", "zlib_", "readgz"].iter().any(|prefix| name.starts_with(prefix)),
    start,
    alter,
};

fn register(table: &mut Table) {
    codec::register(table);
    context::register(table);
    gz::register(table);
    output::register(table);
}

fn start(interp: &Interp) -> Result<()> {
    output::start_compression(interp)?;
    if interp.ini.get("output_handler").is_some_and(|name| name == b"ob_gzhandler") {
        start_handler(interp, "ob_gzhandler", 0, crate::output::HANDLER_STDFLAGS)?;
    }
    Ok(())
}

fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    output::alter(interp, name, value)
}
