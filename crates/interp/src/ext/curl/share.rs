//! The share handles, through which handles use the same cookies, names and
//! sessions.
//
// Follows `ext/curl/share.c` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Value};
use std::cell::Cell;
use std::rc::Rc;

/// The inside of a share handle.
pub struct Share {
    pub share: Rc<blitz_curl::Share>,
    errno: Cell<i32>,
}

pub fn register(table: &mut Table) {
    table.add("curl_share_init", curl_share_init);
    table.add("curl_share_init_persistent", curl_share_init_persistent);
    table.add("curl_share_close", curl_share_close);
    table.add("curl_share_setopt", curl_share_setopt);
    table.add("curl_share_errno", curl_share_errno);
    table.add("curl_share_strerror", curl_share_strerror);
}

fn handle(interp: &Interp, args: &Args) -> Result<Rc<Share>> {
    match args.object(0).and_then(|object| object.internal::<Share>()) {
        Some(share) => Ok(share),
        None => Err(interp.type_error(format!("{}(): Argument #1 must be of type CurlShareHandle", args.function.name))),
    }
}

fn make(interp: &Interp, class: &[u8], share: blitz_curl::Share) -> Result<blitz_runtime::Object> {
    let class = interp.require_class(class)?;
    let object = interp.instantiate(&class)?;
    object.set_internal(Rc::new(Share { share: Rc::new(share), errno: Cell::new(0) }));
    Ok(object)
}

fn new_share(interp: &Interp) -> Result<blitz_curl::Share> {
    blitz_curl::Share::new().ok_or_else(|| interp.error("Could not construct a cURL share handle"))
}

fn curl_share_init(interp: &Interp, _: &mut Args) -> Result<Value> {
    let share = new_share(interp)?;
    Ok(Value::Object(make(interp, b"CurlShareHandle", share)?))
}

/// PHP keeps such a share for later requests; each request here makes its own.
fn curl_share_init_persistent(interp: &Interp, args: &mut Args) -> Result<Value> {
    const COOKIE: i64 = 2;
    const ALLOWED: [i64; 4] = [3, 4, 5, 6];
    let wanted = args.array(0);
    let refused = |message: &str| {
        interp.value_error(format!("curl_share_init_persistent(): Argument #1 ($share_options) {message}"))
    };
    if wanted.is_empty() {
        return Err(refused("must not be empty"));
    }
    let mut options = Vec::new();
    for (_, slot) in wanted.iter() {
        let value = slot.get();
        let number = match &value {
            Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Null => convert::to_int(&value),
            Value::String(text) if blitz_runtime::numeric::parse(text).is_some() => convert::to_int(&value),
            _ => {
                return Err(interp.type_error(format!(
                    "curl_share_init_persistent(): Argument #1 ($share_options) must contain only int values, {} given",
                    value.type_name()
                )))
            }
        };
        if number == COOKIE {
            return Err(refused("must not contain CURL_LOCK_DATA_COOKIE because sharing cookies across PHP requests is unsafe"));
        }
        if !ALLOWED.contains(&number) {
            return Err(refused("must contain only CURL_LOCK_DATA_* constants"));
        }
        options.push(number);
    }
    let share = new_share(interp)?;
    let mut kept = Array::new();
    for option in ALLOWED.into_iter().filter(|o| options.contains(o)) {
        let code = share.set(1, option);
        if code != 0 {
            let message = blitz_curl::share_message(code).unwrap_or_default();
            return Err(interp.throw_new(
                "Exception",
                format!("Could not construct persistent cURL share handle: {}", String::from_utf8_lossy(&message)),
            ));
        }
        kept.push(Value::Int(option));
    }
    let object = make(interp, b"CurlSharePersistentHandle", share)?;
    // The property is `readonly`; it is set here as the constructor would.
    object.props.borrow_mut().set_str("options", Value::array(kept));
    Ok(Value::Object(object))
}

fn curl_share_close(interp: &Interp, args: &mut Args) -> Result<Value> {
    handle(interp, args)?;
    Ok(Value::Null)
}

fn curl_share_setopt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let share = handle(interp, args)?;
    let option = args.int(1);
    // CURLSHOPT_SHARE and CURLSHOPT_UNSHARE
    if ![1, 2].contains(&option) {
        share.errno.set(1);
        return Err(interp.value_error("curl_share_setopt(): Argument #2 ($option) is not a valid cURL share option"));
    }
    let code = share.share.set(option as i32, convert::to_int(&args.get(2)));
    share.errno.set(code);
    Ok(Value::Bool(code == 0))
}

fn curl_share_errno(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(handle(interp, args)?.errno.get())))
}

fn curl_share_strerror(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(blitz_curl::share_message(args.int(0) as i32).map_or(Value::Null, |text| Value::str(&text[..])))
}
