//! The ftp extension: a client for FTP and FTPS servers.
//!
//! Behaviour and messages follow php-src ext/ftp/php_ftp.c (BSD-3-Clause, The
//! PHP Group and Contributors; see THIRD_PARTY_NOTICES.md).

mod channel;
mod client;
mod files;
mod transfer;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use client::{Client, Refusal};
use std::cell::{RefCell, RefMut};
use std::rc::Rc;
use std::time::Duration;
use transfer::Transfer;

pub const EXTENSION: Extension = Extension {
    name: "ftp",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("ftp.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("ftp_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// A longer time does not fit in microseconds.
const MOST_SECONDS: i64 = 18_446_744_073_709;

/// What an `FTP\Connection` holds.
struct Session {
    /// `None` once it has been closed.
    client: Option<Client>,
    /// The `ftp_nb_*` transfer under way.
    pending: Option<Transfer>,
}

type Connection = RefCell<Session>;

fn register(table: &mut Table) {
    table.add("ftp_connect", |interp, args| connect(interp, args, false));
    table.add("ftp_ssl_connect", |interp, args| connect(interp, args, true));
    table.add("ftp_login", login);
    table.add("ftp_close", close);
    table.alias("ftp_quit", "ftp_close");
    table.add("ftp_pwd", pwd);
    table.add("ftp_cdup", |interp, args| simple(interp, args, |c, _| c.command("CDUP", b"", &[250])));
    table.add("ftp_chdir", |interp, args| simple(interp, args, |c, a| c.command("CWD", &a.str(1), &[250])));
    table.add("ftp_rmdir", |interp, args| simple(interp, args, |c, a| c.command("RMD", &a.str(1), &[250])));
    table.add("ftp_delete", |interp, args| simple(interp, args, |c, a| c.command("DELE", &a.str(1), &[250])));
    table.add("ftp_exec", |interp, args| simple(interp, args, |c, a| c.command("SITE EXEC", &a.str(1), &[200])));
    table.add("ftp_site", |interp, args| {
        simple(interp, args, |c, a| c.command("SITE", &a.str(1), &[]) || (200..300).contains(&c.code))
    });
    table.add("ftp_rename", |interp, args| {
        simple(interp, args, |c, a| c.command("RNFR", &a.str(1), &[350]) && c.command("RNTO", &a.str(2), &[250]))
    });
    table.add("ftp_chmod", chmod);
    table.add("ftp_mkdir", mkdir);
    table.add("ftp_raw", raw);
    table.add("ftp_alloc", alloc);
    table.add("ftp_nlist", |interp, args| list(interp, args, "NLST"));
    table.add("ftp_rawlist", |interp, args| {
        let command = if args.bool(2) { "LIST -R" } else { "LIST" };
        list(interp, args, command)
    });
    table.add("ftp_mlsd", mlsd);
    table.add("ftp_systype", systype);
    table.add("ftp_pasv", pasv);
    table.add("ftp_size", size);
    table.add("ftp_mdtm", mdtm);
    table.add("ftp_set_option", set_option);
    table.add("ftp_get_option", get_option);
    files::register(table);
}

fn connect(interp: &Interp, args: &mut Args, tls: bool) -> Result<Value> {
    let host = args.str(0);
    let port = args.int_or(1, 21) as u16;
    let seconds = args.int_or(2, 90);
    if seconds <= 0 {
        return Err(interp.argument_value_error(args, 2, "must be greater than 0"));
    }
    if seconds >= MOST_SECONDS {
        return Err(interp.argument_value_error(args, 2, &format!("must be less than {MOST_SECONDS}")));
    }
    let host = String::from_utf8_lossy(&host);
    let port = if port == 0 { 21 } else { port };
    let mut client = match Client::connect(&host, port, Duration::from_secs(seconds as u64)) {
        Ok(client) => client,
        Err(Refusal::Resolve(error)) => {
            let function = &args.function.name;
            interp.warning(format!("{function}(): php_network_getaddresses: getaddrinfo for {host} failed: {error}"))?;
            return Ok(Value::Bool(false));
        }
        Err(Refusal::Silent) => return Ok(Value::Bool(false)),
    };
    client.wants_tls = tls;
    let object = interp.new_internal_object(b"FTP\\Connection")?;
    object.set_internal(Rc::new(RefCell::new(Session { client: Some(client), pending: None })));
    Ok(Value::Object(object))
}

fn connection(args: &Args) -> Rc<Connection> {
    args.object(0).as_ref().and_then(Object::internal::<Connection>).expect("a connection has its session")
}

/// The open session. `None` when it is busy with the operation that led here;
/// a non-blocking transfer cannot even be started then.
fn session<'a>(
    interp: &Interp,
    args: &Args,
    connection: &'a Connection,
    starting: bool,
) -> Result<Option<RefMut<'a, Session>>> {
    let Ok(session) = connection.try_borrow_mut() else {
        if starting {
            return Err(interp.error("Cannot start a transfer while another transfer is in progress"));
        }
        interp.warning(format!("{}(): FTP\\Connection is already in use", args.function.name))?;
        return Ok(None);
    };
    if session.client.is_none() {
        return Err(interp.value_error("FTP\\Connection is already closed"));
    }
    Ok(Some(session))
}

/// Runs `action` with the client; `false` when it cannot be had.
fn with_client(interp: &Interp, args: &mut Args, action: impl FnOnce(&Interp, &mut Args, &mut Client) -> Result<Value>) -> Result<Value> {
    let connection = connection(args);
    let Some(mut session) = session(interp, args, &connection, false)? else {
        return Ok(Value::Bool(false));
    };
    match &mut session.client {
        Some(client) => {
            let result = action(interp, args, client);
            give_warnings(interp, &args.function.name, client)?;
            result
        }
        None => Ok(Value::Bool(false)),
    }
}

fn give_warnings(interp: &Interp, function: &str, client: &mut Client) -> Result<()> {
    for warning in std::mem::take(&mut client.warnings) {
        interp.warning(format!("{function}(): {warning}"))?;
    }
    Ok(())
}

/// What the server said, as the warning of a failed function.
fn refused(interp: &Interp, function: &str, client: &mut Client) -> Result<Value> {
    give_warnings(interp, function, client)?;
    if !client.reply.is_empty() {
        interp.warning([format!("{function}(): ").as_bytes(), &client.reply].concat())?;
    }
    Ok(Value::Bool(false))
}

/// A function that is true or warns.
fn simple(interp: &Interp, args: &mut Args, action: fn(&mut Client, &Args) -> bool) -> Result<Value> {
    with_client(interp, args, |interp, args, client| match action(client, args) {
        true => Ok(Value::Bool(true)),
        false => refused(interp, &args.function.name, client),
    })
}

fn login(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| match client.login(&args.str(1), &args.str(2)) {
        Ok(true) => Ok(Value::Bool(true)),
        Ok(false) => refused(interp, &args.function.name, client),
        Err(warning) => {
            interp.warning(format!("{}(): {warning}", args.function.name))?;
            refused(interp, &args.function.name, client)
        }
    })
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let connection = connection(args);
    let Ok(mut session) = connection.try_borrow_mut() else {
        return Err(interp.error("Cannot close FTP\\Connection while a transfer is in progress"));
    };
    let success = session.client.take().is_none_or(|mut client| client.command("QUIT", b"", &[221]));
    if let Some(pending) = session.pending.take() {
        pending.finish(interp)?;
    }
    Ok(Value::Bool(success))
}

fn pwd(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| {
        if client.command("PWD", b"", &[257])
            && let Some(directory) = quoted(&client.reply)
        {
            return Ok(Value::str(directory));
        }
        refused(interp, &args.function.name, client)
    })
}

/// What a reply has between its first and its last quote.
fn quoted(reply: &[u8]) -> Option<&[u8]> {
    let open = reply.iter().position(|&b| b == b'"')?;
    let close = reply.iter().rposition(|&b| b == b'"')?;
    reply.get(open + 1..close)
}

fn mkdir(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| {
        let directory = args.str(1);
        if client.command("MKD", &directory, &[257]) {
            // A reply without a name stands for the one asked for.
            if !client.reply.contains(&b'"') {
                return Ok(Value::str(directory.to_vec()));
            }
            if let Some(made) = quoted(&client.reply) {
                return Ok(Value::str(made));
            }
        }
        refused(interp, &args.function.name, client)
    })
}

fn chmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| {
        let (mode, file) = (args.int(1), args.str(2));
        let command = [format!("CHMOD {mode:o} ").as_bytes(), &file].concat();
        match !file.is_empty() && client.command("SITE", &command, &[200]) {
            true => Ok(Value::Int(mode)),
            false => refused(interp, &args.function.name, client),
        }
    })
}

fn raw(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |_, args, client| {
        Ok(client.raw(&args.str(1)).map_or(Value::Null, |lines| Value::array(strings(lines))))
    })
}

fn strings(lines: Vec<Vec<u8>>) -> Array {
    let mut array = Array::new();
    for line in lines {
        array.push(Value::str(line));
    }
    array
}

fn alloc(interp: &Interp, args: &mut Args) -> Result<Value> {
    let response = (args.len() > 2).then(|| args.cell(2));
    with_client(interp, args, |_, args, client| {
        let size = args.int(1);
        if size <= 0 || !client.command("ALLO", size.to_string().as_bytes(), &[]) && client.code == 0 {
            return Ok(Value::Bool(false));
        }
        if let Some(response) = response {
            *response.borrow_mut() = Value::str(client.reply.clone());
        }
        Ok(Value::Bool((200..300).contains(&client.code)))
    })
}

/// The lines of a listing command.
fn lines(interp: &Interp, args: &Args, client: &mut Client, command: &str) -> Result<Option<Vec<Vec<u8>>>> {
    match client.list(command, &args.str(1)) {
        Ok(lines) => {
            client.drop_data();
            Ok(lines)
        }
        Err(warning) => {
            interp.warning(format!("{}(): {warning}", args.function.name))?;
            Ok(None)
        }
    }
}

fn list(interp: &Interp, args: &mut Args, command: &str) -> Result<Value> {
    with_client(interp, args, |interp, args, client| {
        Ok(lines(interp, args, client, command)?.map_or(Value::Bool(false), |found| Value::array(strings(found))))
    })
}

fn mlsd(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| {
        let Some(found) = lines(interp, args, client, "MLSD")? else {
            return Ok(Value::Bool(false));
        };
        let mut entries = Array::new();
        for line in found {
            match facts(&line) {
                Ok(entry) => {
                    entries.push(Value::array(entry));
                }
                Err(why) => {
                    interp.warning(format!("{}(): {why}", args.function.name))?;
                }
            }
        }
        Ok(Value::array(entries))
    })
}

/// `name=value;name=value; path`
fn facts(line: &[u8]) -> std::result::Result<Array, &'static str> {
    let space = line.iter().position(|&b| b == b' ').ok_or("Missing pathname in MLSD response")?;
    let mut entry = Array::new();
    entry.set_str("name", Value::str(&line[space + 1..]));
    let mut rest = &line[..space];
    while !rest.is_empty() {
        const MALFORMED: &str = "Malformed fact in MLSD response";
        let end = rest.iter().position(|&b| b == b';').ok_or(MALFORMED)?;
        let equals = rest[..end].iter().position(|&b| b == b'=').ok_or(MALFORMED)?;
        entry.set(Key::from_bytes(&rest[..equals]), Value::str(&rest[equals + 1..end]));
        rest = &rest[end + 1..];
    }
    Ok(entry)
}

fn systype(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| {
        if !client.command("SYST", b"", &[215]) {
            return refused(interp, &args.function.name, client);
        }
        let system = client.reply.trim_ascii_start().split(|&b| b == b' ').next().unwrap_or_default();
        Ok(Value::str(system))
    })
}

fn pasv(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |_, args, client| Ok(Value::Bool(client.set_passive(args.bool(1)))))
}

fn size(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |_, args, client| Ok(Value::Int(files::remote_size(client, &args.str(1)))))
}

fn mdtm(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |_, args, client| {
        let time = client.command("MDTM", &args.str(1), &[213]).then(|| timestamp(&client.reply)).flatten();
        Ok(Value::Int(time.unwrap_or(-1)))
    })
}

/// `YYYYMMDDhhmmss`, in universal time.
fn timestamp(reply: &[u8]) -> Option<i64> {
    let start = reply.iter().position(u8::is_ascii_digit)?;
    let digits = reply.get(start..start + 14)?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let number = |from: usize, to: usize| digits[from..to].iter().fold(0, |n, &d| n * 10 + i64::from(d - b'0'));
    let (year, month, day) = (number(0, 4), number(4, 6), number(6, 8));
    // Days since 1970, counting years from March so that leap days come last.
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(days * 86_400 + number(8, 10) * 3600 + number(10, 12) * 60 + number(12, 14))
}

const TIMEOUT_SEC: i64 = 0;
const AUTOSEEK: i64 = 1;
const USEPASVADDRESS: i64 = 2;
const OPTIONS: &str = "must be one of FTP_TIMEOUT_SEC, FTP_AUTOSEEK, or FTP_USEPASVADDRESS";

fn set_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| {
        let value = args.get(2);
        let wrong_type = |kind: &str, option: &str| {
            let given = value.type_name();
            interp.type_error(format!(
                "{}(): Argument #3 ($value) must be of type {kind} for the {option} option, {given} given",
                args.function.name
            ))
        };
        match (args.int(1), &value) {
            (TIMEOUT_SEC, Value::Int(seconds)) if *seconds <= 0 => {
                let why = "must be greater than 0 for the FTP_TIMEOUT_SEC option";
                return Err(interp.argument_value_error(args, 2, why));
            }
            (TIMEOUT_SEC, Value::Int(seconds)) if *seconds >= MOST_SECONDS => {
                let why = format!("must be less than {MOST_SECONDS} for the FTP_TIMEOUT_SEC option");
                return Err(interp.argument_value_error(args, 2, &why));
            }
            (TIMEOUT_SEC, Value::Int(seconds)) => client.set_timeout(Duration::from_secs(*seconds as u64)),
            (TIMEOUT_SEC, _) => return Err(wrong_type("int", "FTP_TIMEOUT_SEC")),
            (AUTOSEEK, Value::Bool(on)) => client.autoseek = *on,
            (AUTOSEEK, _) => return Err(wrong_type("bool", "FTP_AUTOSEEK")),
            (USEPASVADDRESS, Value::Bool(on)) => client.use_passive_address = *on,
            (USEPASVADDRESS, _) => return Err(wrong_type("bool", "FTP_USEPASVADDRESS")),
            _ => return Err(interp.argument_value_error(args, 1, OPTIONS)),
        }
        Ok(Value::Bool(true))
    })
}

fn get_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    with_client(interp, args, |interp, args, client| match args.int(1) {
        TIMEOUT_SEC => Ok(Value::Int(client.timeout.as_secs() as i64)),
        AUTOSEEK => Ok(Value::Bool(client.autoseek)),
        USEPASVADDRESS => Ok(Value::Bool(client.use_passive_address)),
        _ => Err(interp.argument_value_error(args, 1, OPTIONS)),
    })
}
