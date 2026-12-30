//! The curl extension on the system's libcurl (`blitz-curl`).
//!
//! Behaviour and messages follow php-src ext/curl (BSD-3-Clause, The PHP Group
//! and Contributors; see THIRD_PARTY_NOTICES.md).

mod calls;
mod handle;
mod info;
mod multi;
mod options;
mod post;
mod setopt;
mod share;

use crate::builtin::{declared, Args, Builtin, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::Value;
use indexmap::IndexMap;
use std::cell::Cell;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "curl",
    listed: true,
    functions: register,
    methods,
    prelude: include_str!("curl.php"),
    constants: include_str!("constants.tsv"),
    ini: &[("curl.cainfo", "")],
    owns: |name| name.starts_with("curl_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// What the extension keeps for the interpreter.
#[derive(Default)]
struct CurlState {
    handles: Cell<u64>,
}

/// A number no other easy handle of this interpreter has, by which its
/// callbacks name it.
fn next_id(interp: &Interp) -> u64 {
    let state = interp.state::<CurlState>();
    state.handles.set(state.handles.get() + 1);
    state.handles.get()
}

/// Whether an object is a handle that `(int)` numbers.
pub fn is_handle(object: &blitz_runtime::Object) -> bool {
    matches!(object.class_name().as_slice(), b"CurlHandle" | b"CurlMultiHandle")
}

/// What `phpinfo()` says of the library.
pub use info::feature_rows;

fn register(table: &mut Table) {
    handle::register(table);
    info::register(table);
    multi::register(table);
    setopt::register(table);
    share::register(table);
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let name = "CurlHandle::__clone";
    table.insert(name.to_string(), Rc::new(declared(name, clone)));
}

/// The clone still has the inside of the original: it gets a copy of its own.
fn clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(object) = args.this.clone()
        && let Some(source) = object.internal::<handle::Handle>()
    {
        match handle::copy(interp, args, &source)? {
            Some(copy) => object.set_internal(Rc::new(copy)),
            None => return Err(interp.throw_new("Exception", "Failed to clone CurlHandle")),
        }
    }
    Ok(Value::Null)
}
