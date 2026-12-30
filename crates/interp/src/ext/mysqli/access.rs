//! What `mysqli_prop.c` says when a property is read or written: the values
//! exist only while the object behind them does.

use super::{stmt, result, LinkObject};
use blitz_runtime::Object;

/// The classes whose properties the extension answers for.
pub fn owns(class: &[u8]) -> bool {
    matches!(class, b"mysqli" | b"mysqli_driver" | b"mysqli_result" | b"mysqli_stmt" | b"mysqli_warning")
}

/// The properties of ext/mysqli are read by name: what lists the properties of
/// an object leaves them out, but for `report_mode`.
pub fn unlisted(class: &[u8], name: &[u8]) -> bool {
    owns(class) && name != b"report_mode"
}

/// Why a property of `class` cannot be read on this object, if it cannot.
pub fn refusal(object: &Object, class: &[u8], name: &[u8]) -> Option<String> {
    const NOT_YET: &str = "Property access is not allowed yet";
    let closed = |class: &str| Some(format!("{class} object is already closed"));
    let own = String::from_utf8_lossy(&object.class_name()).into_owned();
    match class {
        b"mysqli" => {
            if matches!(name, b"client_info" | b"client_version" | b"connect_errno" | b"connect_error") {
                return None;
            }
            let (is_closed, connected, released) = match object.internal::<LinkObject>() {
                Some(link) => {
                    let state = link.0.borrow();
                    (state.closed, state.client.is_some(), state.released)
                }
                // The constructor of `mysqli` never ran.
                None => (true, false, false),
            };
            match name {
                b"affected_rows" | b"error_list" => (!connected).then(|| NOT_YET.into()),
                _ if is_closed => closed(&own),
                b"errno" | b"error" => released.then(|| format!("{own} object is not fully initialized")),
                _ => (!connected).then(|| NOT_YET.into()),
            }
        }
        b"mysqli_result" => match result::is_open(object) {
            true => None,
            false if matches!(name, b"type" | b"lengths") => Some(NOT_YET.into()),
            false => closed(&own),
        },
        b"mysqli_stmt" => {
            let (is_closed, prepared) = stmt::condition(object);
            match name {
                b"id" | b"affected_rows" => (is_closed || !prepared).then(|| NOT_YET.into()),
                b"error_list" => is_closed.then(|| NOT_YET.into()),
                _ if is_closed => closed(&own),
                b"errno" | b"error" | b"sqlstate" => None,
                _ => (!prepared).then(|| NOT_YET.into()),
            }
        }
        _ => None,
    }
}
