//! The multi handles, which run several transfers at once.
//
// Follows `ext/curl/multi.c` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors:
// Sterling Hughes and the PHP Group.

use super::calls::Calls;
use super::handle::{easy, Handle};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Object, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const PIPELINING: i64 = 3;
const PUSHFUNCTION: i64 = 20014;
const NUMBERS: &[i64] = &[
    PIPELINING,
    6,
    30010,
    30009,
    7,
    8,
    13,
    16,
];

/// The inside of a `CurlMultiHandle`.
struct Group {
    multi: blitz_curl::Multi,
    members: RefCell<Vec<(Object, Rc<Handle>)>>,
    errno: Cell<i32>,
}

pub fn register(table: &mut Table) {
    table.add("curl_multi_init", curl_multi_init);
    table.add("curl_multi_add_handle", curl_multi_add_handle);
    table.add("curl_multi_remove_handle", curl_multi_remove_handle);
    table.add("curl_multi_get_handles", curl_multi_get_handles);
    table.add("curl_multi_exec", curl_multi_exec);
    table.add("curl_multi_select", curl_multi_select);
    table.add("curl_multi_getcontent", curl_multi_getcontent);
    table.add("curl_multi_info_read", curl_multi_info_read);
    table.add("curl_multi_close", curl_multi_close);
    table.add("curl_multi_errno", curl_multi_errno);
    table.add("curl_multi_strerror", curl_multi_strerror);
    table.add("curl_multi_setopt", curl_multi_setopt);
}

fn group(interp: &Interp, args: &Args) -> Result<Rc<Group>> {
    match args.object(0).and_then(|object| object.internal::<Group>()) {
        Some(group) => Ok(group),
        None => Err(interp.type_error(format!("{}(): Argument #1 must be of type CurlMultiHandle", args.function.name))),
    }
}

fn curl_multi_init(interp: &Interp, _: &mut Args) -> Result<Value> {
    let Some(multi) = blitz_curl::Multi::new() else {
        return Err(interp.error("curl_multi_init(): Could not initialize a new cURL multi handle"));
    };
    let class = interp.require_class(b"CurlMultiHandle")?;
    let object = interp.instantiate(&class)?;
    object.set_internal(Rc::new(Group { multi, members: Default::default(), errno: Cell::new(0) }));
    Ok(Value::Object(object))
}

fn curl_multi_add_handle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    let (object, handle) = easy(interp, args, 1)?;
    handle.verify(interp, "curl_multi_add_handle")?;
    handle.clean();
    let code = group.multi.add(handle.easy.clone());
    group.errno.set(code);
    if code == 0 {
        group.members.borrow_mut().push((object, handle));
    }
    Ok(Value::Int(i64::from(code)))
}

fn curl_multi_remove_handle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    let (_, handle) = easy(interp, args, 1)?;
    let code = group.multi.remove(&handle.easy);
    group.errno.set(code);
    if code == 0 {
        let removed = {
            let mut members = group.members.borrow_mut();
            members.iter().position(|(_, member)| Rc::ptr_eq(member, &handle)).map(|at| members.remove(at))
        };
        drop(removed);
    }
    Ok(Value::Int(i64::from(code)))
}

fn curl_multi_get_handles(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    let members = group.members.borrow();
    Ok(Value::array(Array::from_values(members.iter().map(|(object, _)| Value::Object(object.clone())))))
}

fn curl_multi_exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    let members = group.members.borrow().clone();
    for (_, handle) in &members {
        handle.verify(interp, "curl_multi_exec")?;
    }
    let cell = args.cell(1);
    let mut running = convert::to_int(&cell.borrow()) as i32;
    let calls = Calls::new(interp, members);
    let code = group.multi.perform(&calls, &mut running);
    let old = cell.replace(Value::Int(i64::from(running)));
    drop(old);
    group.errno.set(code);
    calls.finish()?;
    Ok(Value::Int(i64::from(code)))
}

fn curl_multi_select(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    let timeout = convert::to_float(&args.get(1));
    let timeout = if args.len() < 2 { 1.0 } else { timeout };
    const MOST: f64 = i32::MAX as f64 / 1000.0;
    if !(0.0..=MOST).contains(&timeout) {
        return Err(interp.value_error(format!("curl_multi_select(): Argument #2 ($timeout) must be between 0 and {MOST:.6}")));
    }
    Ok(Value::Int(match group.multi.wait((timeout * 1000.0) as i32) {
        Ok(ready) => i64::from(ready),
        Err(code) => {
            group.errno.set(code);
            -1
        }
    }))
}

fn curl_multi_getcontent(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = easy(interp, args, 0)?;
    Ok(handle.content().unwrap_or_default())
}

fn curl_multi_info_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    let Some((done, queued)) = group.multi.next_message() else { return Ok(Value::Bool(false)) };
    if args.len() > 1 {
        let old = args.cell(1).replace(Value::Int(i64::from(queued)));
        drop(old);
    }
    let mut result = Array::new();
    result.set_str("msg", i64::from(done.message));
    result.set_str("result", i64::from(done.result));
    if let Some(finished) = done.handle {
        let members = group.members.borrow();
        if let Some((object, handle)) = members.iter().find(|(_, m)| Rc::ptr_eq(&m.easy, &finished)) {
            // The result is what `curl_errno` and `curl_error` then tell.
            handle.errno.set(done.result);
            result.set_str("handle", Value::Object(object.clone()));
        }
    }
    Ok(Value::array(result))
}

fn curl_multi_close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    group.multi.clear();
    let members = group.members.take();
    drop(members);
    Ok(Value::Null)
}

fn curl_multi_errno(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(group(interp, args)?.errno.get())))
}

fn curl_multi_strerror(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(blitz_curl::multi_message(args.int(0) as i32).map_or(Value::Null, |text| Value::str(&text[..])))
}

fn curl_multi_setopt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let group = group(interp, args)?;
    let option = args.int(1);
    let value = args.get(2);
    let code = if NUMBERS.contains(&option) {
        let number = convert::to_int(&value);
        if option == PIPELINING && number & 1 != 0 {
            interp.warning("curl_multi_setopt(): CURLPIPE_HTTP1 is no longer supported")?;
        }
        group.multi.set_long(option as i32, number)
    } else if option == PUSHFUNCTION {
        // libcurl refuses every pushed stream without a function of its own.
        if let Err(reason) = interp.resolve_callable(&value)? {
            let reason = crate::builtin::callback_reason(&value, &reason);
            return Err(interp.type_error(format!(
                "curl_multi_setopt(): Argument #3 ($value) must be a valid callback for option CURLMOPT_PUSHFUNCTION, {reason}"
            )));
        }
        0
    } else {
        // CURLM_UNKNOWN_OPTION
        group.errno.set(6);
        return Err(interp.value_error("curl_multi_setopt(): Argument #2 ($option) is not a valid cURL multi option"));
    };
    group.errno.set(code);
    Ok(Value::Bool(code == 0))
}
