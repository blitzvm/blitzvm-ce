//! The functions that move files: `ftp_get`, `ftp_put` and their kin.
//! Follows php-src ext/ftp/php_ftp.c.

use super::channel::TIMED_OUT;
use super::client::Client;
use super::transfer::{self, Step, Transfer};
use super::{connection, refused, session, Session};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{check_path, open_with_context, stream};
use crate::interp::Interp;
use blitz_runtime::{Resource, Value};
use std::rc::Rc;

const ASCII: i64 = 1;
const BINARY: i64 = 2;
const AUTORESUME: i64 = -1;
const FAILED: i64 = 0;
const FINISHED: i64 = 1;
const MOREDATA: i64 = 2;

pub fn register(table: &mut Table) {
    table.add("ftp_get", |interp, args| download(interp, args, Local::Named, false));
    table.add("ftp_fget", |interp, args| download(interp, args, Local::Given, false));
    table.add("ftp_nb_get", |interp, args| download(interp, args, Local::Named, true));
    table.add("ftp_nb_fget", |interp, args| download(interp, args, Local::Given, true));
    table.add("ftp_put", |interp, args| upload(interp, args, Local::Named, false));
    table.add("ftp_fput", |interp, args| upload(interp, args, Local::Given, false));
    table.add("ftp_nb_put", |interp, args| upload(interp, args, Local::Named, true));
    table.add("ftp_nb_fput", |interp, args| upload(interp, args, Local::Given, true));
    table.add("ftp_append", append);
    table.add("ftp_nb_continue", nb_continue);
}

/// Whether the local side is a file name or a stream of the script's.
#[derive(Clone, Copy, PartialEq)]
enum Local {
    Named,
    Given,
}

pub fn remote_size(client: &mut Client, file: &[u8]) -> i64 {
    if !client.command("TYPE", b"I", &[200]) || !client.command("SIZE", file, &[213]) {
        return -1;
    }
    let digits = client.reply.trim_ascii_start();
    let end = digits.iter().position(|b| !b.is_ascii_digit()).unwrap_or(digits.len());
    std::str::from_utf8(&digits[..end]).ok().and_then(|text| text.parse().ok()).unwrap_or(0)
}

/// The `$mode` argument: whether it is ASCII.
fn ascii(interp: &Interp, args: &Args, at: usize) -> Result<bool> {
    match args.int_or(at, BINARY) {
        ASCII => Ok(true),
        BINARY => Ok(false),
        _ => Err(interp.argument_value_error(args, 3, "must be either FTP_ASCII or FTP_BINARY")),
    }
}

fn open(interp: &Interp, args: &Args, path: &[u8], mode: &str) -> Result<Option<Rc<Resource>>> {
    let function = &args.function.name;
    let Some(local) = open_with_context(interp, function, path, mode.as_bytes(), false, &Value::Null)? else {
        return Ok(None);
    };
    match stream::resource(interp, local) {
        Value::Resource(resource) => Ok(Some(resource)),
        _ => Ok(None),
    }
}

fn seek(interp: &Interp, args: &Args, local: &Rc<Resource>, offset: i64, whence: i64) -> Result<i64> {
    stream::with_stream(interp, &args.function.name, "stream", Some(local.clone()), |local| {
        local.seek(interp, offset, whence);
        local.position as i64
    })
}

fn outcome(nb: bool, success: bool) -> Value {
    match nb {
        true => Value::Int(if success { FINISHED } else { FAILED }),
        false => Value::Bool(success),
    }
}

/// `ftp_get`, `ftp_fget` and the non-blocking two.
fn download(interp: &Interp, args: &mut Args, kind: Local, nb: bool) -> Result<Value> {
    let connection = connection(args);
    let Some(mut session) = session(interp, args, &connection, nb)? else {
        return Ok(outcome(nb, false));
    };
    let Session { client: Some(client), pending } = &mut *session else {
        return Ok(outcome(nb, false));
    };
    // (ftp, local name, remote) or (ftp, stream, remote).
    let remote = args.str(2);
    let ascii = ascii(interp, args, 3)?;
    let mut offset = args.int_or(4, 0);
    if !client.autoseek && offset == AUTORESUME {
        offset = 0;
    }
    let resume = client.autoseek && offset != 0;
    let name = args.str(1);
    let local = match kind {
        Local::Given => args.resource(1),
        Local::Named => {
            check_path(interp, &args.function.name, 2, "local_filename", &name)?;
            let mut local = None;
            if resume {
                local = open(interp, args, &name, "rb+")?;
            }
            if local.is_none() {
                local = open(interp, args, &name, "wb")?;
            }
            if local.is_none() {
                let name = String::from_utf8_lossy(&name);
                interp.warning(format!("{}(): Error opening {name}", args.function.name))?;
                return Ok(Value::Bool(false));
            }
            local
        }
    };
    let Some(local) = local else {
        return Err(interp.type_error(format!(
            "{}(): Argument #2 ($stream) must be of type resource, {} given",
            args.function.name,
            args.get(1).type_name()
        )));
    };
    if resume {
        offset = match offset {
            AUTORESUME => seek(interp, args, &local, 0, 2)?,
            _ => {
                seek(interp, args, &local, offset, 0)?;
                offset
            }
        };
    }
    finish_pending(interp, client, pending)?;
    let started = client.transfer(ascii, "RETR", &remote, offset, &[150, 125]);
    let data = match started {
        Ok(data) => data,
        Err(warning) => {
            interp.warning(format!("{}(): {warning}", args.function.name))?;
            None
        }
    };
    let owns = kind == Local::Named;
    let success = match data {
        Some(data) => {
            let mut transfer = Transfer::new(data, local.clone(), false, ascii);
            transfer.owns_local = owns;
            if nb {
                return step(interp, args, client, pending, transfer);
            }
            let moved = transfer.run(interp, &args.function.name)?;
            transfer.data.close();
            moved && client.completed()
        }
        None => false,
    };
    client.drop_data();
    if owns {
        transfer::close(interp, &local)?;
        if !success {
            // A file that is not whole is not left behind.
            let _ = std::fs::remove_file(crate::ext::standard::file::os_path(&name));
        }
    }
    if success {
        return Ok(outcome(nb, true));
    }
    refused(interp, &args.function.name, client)?;
    Ok(outcome(nb, false))
}

/// One step of a non-blocking transfer, which is kept while there is more.
fn step(
    interp: &Interp,
    args: &Args,
    client: &mut Client,
    pending: &mut Option<Transfer>,
    mut transfer: Transfer,
) -> Result<Value> {
    if !transfer.sending && !transfer.data.readable(client.timeout) {
        interp.warning(format!("{}(): {TIMED_OUT}", args.function.name))?;
        *pending = Some(transfer);
        return Ok(Value::Int(MOREDATA));
    }
    let success = match transfer.step(interp, &args.function.name)? {
        Step::More => {
            *pending = Some(transfer);
            return Ok(Value::Int(MOREDATA));
        }
        Step::Done => {
            transfer.finish(interp)?;
            client.completed()
        }
        Step::Failed => {
            transfer.finish(interp)?;
            false
        }
    };
    if !success {
        refused(interp, &args.function.name, client)?;
    }
    Ok(outcome(true, success))
}

/// A new transfer ends the one that was under way.
fn finish_pending(interp: &Interp, client: &mut Client, pending: &mut Option<Transfer>) -> Result<()> {
    if let Some(transfer) = pending.take() {
        transfer.finish(interp)?;
        client.completed();
    }
    Ok(())
}

fn nb_continue(interp: &Interp, args: &mut Args) -> Result<Value> {
    let connection = connection(args);
    let Some(mut session) = session(interp, args, &connection, false)? else {
        return Ok(Value::Int(FAILED));
    };
    let Session { client: Some(client), pending } = &mut *session else {
        return Ok(Value::Int(FAILED));
    };
    let Some(transfer) = pending.take() else {
        interp.warning(format!("{}(): No non-blocking transfer to continue", args.function.name))?;
        return Ok(Value::Int(FAILED));
    };
    step(interp, args, client, pending, transfer)
}

/// `ftp_put`, `ftp_fput` and the non-blocking two.
fn upload(interp: &Interp, args: &mut Args, kind: Local, nb: bool) -> Result<Value> {
    // (ftp, remote, local name) or (ftp, remote, stream).
    send(interp, args, kind, nb, "STOR")
}

fn append(interp: &Interp, args: &mut Args) -> Result<Value> {
    send(interp, args, Local::Named, false, "APPE")
}

fn send(interp: &Interp, args: &mut Args, kind: Local, nb: bool, command: &str) -> Result<Value> {
    let connection = connection(args);
    let Some(mut session) = session(interp, args, &connection, nb)? else {
        return Ok(outcome(nb, false));
    };
    let Session { client: Some(client), pending } = &mut *session else {
        return Ok(outcome(nb, false));
    };
    let remote = args.str(1);
    let ascii = ascii(interp, args, 3)?;
    let mut offset = args.int_or(4, 0);
    let local = match kind {
        Local::Given => args.resource(2),
        Local::Named => {
            let name = args.str(2);
            check_path(interp, &args.function.name, 3, "local_filename", &name)?;
            let Some(local) = open(interp, args, &name, "rb")? else {
                return Ok(Value::Bool(false));
            };
            Some(local)
        }
    };
    let Some(local) = local else {
        return Err(interp.type_error(format!(
            "{}(): Argument #3 ($stream) must be of type resource, {} given",
            args.function.name,
            args.get(2).type_name()
        )));
    };
    if !client.autoseek && offset == AUTORESUME {
        offset = 0;
    }
    if client.autoseek && offset != 0 {
        if offset == AUTORESUME {
            offset = remote_size(client, &remote).max(0);
        }
        if offset != 0 {
            seek(interp, args, &local, offset, 0)?;
        }
    }
    finish_pending(interp, client, pending)?;
    let data = match client.transfer(ascii, command, &remote, offset, &[150, 125]) {
        Ok(data) => data,
        Err(warning) => {
            interp.warning(format!("{}(): {warning}", args.function.name))?;
            None
        }
    };
    let owns = kind == Local::Named;
    let success = match data {
        Some(data) => {
            let mut transfer = Transfer::new(data, local.clone(), true, ascii);
            transfer.owns_local = owns;
            if nb {
                return step(interp, args, client, pending, transfer);
            }
            let moved = transfer.run(interp, &args.function.name)?;
            transfer.data.close();
            moved && client.stored()
        }
        None => false,
    };
    client.drop_data();
    if owns {
        transfer::close(interp, &local)?;
    }
    if success {
        return Ok(outcome(nb, true));
    }
    refused(interp, &args.function.name, client)?;
    Ok(outcome(nb, false))
}
