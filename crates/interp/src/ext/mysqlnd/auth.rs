//! The start of a connection: the server's greeting and the authentication
//! methods `mysql_native_password`, `caching_sha2_password` and
//! `sha256_password`, as far as the last two need no public key encryption:
//! the password itself goes over TLS only, or a Unix socket.
//!
//! Follows `ext/mysqlnd/mysqlnd_auth.c` and `mysqlnd_wireprotocol.c` of php-src 8.6, The PHP Group and
//! Contributors (Andrey Hristov); BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::{charset::Cset, server_error, Answer, Client, Error, Options, Reader, BARE, CHANGE_USER, LOCAL_FILES};
use super::{CONNECT_ATTRS, CONNECT_WITH_DB, LONG_FLAG, LONG_PASSWORD, MULTI_RESULTS, PLUGIN_AUTH};
use super::{PROTOCOL_41, SECURE_CONNECTION, SSL, TRANSACTIONS};
use crate::ext::mysqlnd::packet::put_length;
use sha1::{Digest, Sha1};
use sha2::Sha256;

/// The character set of a collation number, as `mysqlnd_charsets` numbers them.
pub fn charset_of(collation: u8) -> &'static str {
    match collation {
        1 | 84 => "big5",
        5 | 8 | 15 | 31 | 47 | 48 | 49 | 94 => "latin1",
        9 | 21 | 27 | 77 => "latin2",
        11 | 65 => "ascii",
        12 | 91 => "ujis",
        13 | 88 => "sjis",
        19 | 85 => "euckr",
        24 | 86 => "gb2312",
        28 | 87 => "gbk",
        33 | 83 | 192..=215 | 223 => "utf8mb3",
        63 => "binary",
        _ => "utf8mb4",
    }
}

fn xor(mut left: Vec<u8>, right: &[u8]) -> Vec<u8> {
    for (byte, other) in left.iter_mut().zip(right) {
        *byte ^= other;
    }
    left
}

const OLD_PASSWORD: &str = "mysqlnd cannot connect to MySQL 4.1+ using the old insecure authentication. Please use \
    an administration tool to reset your password with the command SET PASSWORD = PASSWORD('your_existing_password'). \
    This will store a new, and more secure, hash value in mysql.user. If this user is used in other scripts executed \
    by PHP 5.2 or earlier you might need to remove the old-passwords flag from your my.cnf file";

fn known(plugin: &[u8]) -> bool {
    matches!(plugin, b"mysql_native_password" | b"mysql_clear_password" | b"caching_sha2_password" | b"sha256_password")
}

/// What proves knowledge of the password without sending it.
fn scramble(plugin: &[u8], password: &[u8], nonce: &[u8]) -> Option<Vec<u8>> {
    match plugin {
        // PAM wants the password itself, with its terminating NUL.
        b"mysql_clear_password" => Some([password, &[0]].concat()),
        _ if password.is_empty() => Some(Vec::new()),
        b"mysql_native_password" => {
            let once = Sha1::digest(password);
            let twice = Sha1::digest(once);
            let mixed = Sha1::new().chain_update(nonce).chain_update(twice).finalize();
            Some(xor(once.to_vec(), &mixed))
        }
        b"caching_sha2_password" => {
            let once = Sha256::digest(password);
            let twice = Sha256::digest(once);
            let mixed = Sha256::new().chain_update(twice).chain_update(nonce).finalize();
            Some(xor(once.to_vec(), &mixed))
        }
        _ => None,
    }
}

fn unknown_method(plugin: &[u8]) -> Error {
    let name = String::from_utf8_lossy(plugin);
    Error::client(2054, format!("The server requested authentication method unknown to the client [{name}]"))
}

/// What the client says of itself, with the length before it.
fn attributes(host: &[u8]) -> Vec<u8> {
    let mut pairs = Vec::new();
    let mut add = |text: &[u8]| {
        put_length(&mut pairs, text.len() as u64);
        pairs.extend_from_slice(text);
    };
    add(b"_client_name");
    add(b"mysqlnd");
    if !host.is_empty() {
        add(b"_server_host");
        add(host);
    }
    let mut all = Vec::new();
    put_length(&mut all, pairs.len() as u64);
    all.extend(pairs);
    all
}

pub fn handshake(client: &mut Client, options: &Options) -> Result<(), Error> {
    let greeting = client.read()?;
    if greeting.first() == Some(&0xFF) {
        return Err(server_error(&greeting));
    }
    let mut reader = Reader::new(&greeting);
    let parsed = (|| {
        reader.integer(1)?; // protocol version
        let version = reader.terminated()?.to_vec();
        let thread = reader.integer(4)? as u32;
        let mut nonce = reader.bytes(8)?.to_vec();
        reader.bytes(1)?;
        let mut capabilities = reader.integer(2)? as u32;
        let collation = reader.integer(1)? as u8;
        reader.integer(2)?; // status
        capabilities |= (reader.integer(2)? as u32) << 16;
        let length = reader.integer(1)? as usize;
        reader.bytes(10)?;
        let rest = reader.bytes(length.saturating_sub(8).max(13))?;
        nonce.extend_from_slice(rest.strip_suffix(&[0]).unwrap_or(rest));
        let plugin = reader.terminated().map_or_else(|| reader.rest(), |name| name).to_vec();
        Some((version, thread, nonce, capabilities, collation, plugin))
    })();
    let (version, thread, nonce, server, collation, mut plugin) = parsed.ok_or_else(|| {
        let id = std::process::id();
        Error::short(541, "GREET").with(format!("Error while reading greeting packet. PID={id}"))
    })?;
    client.thread_id = thread;
    client.server_version = version.strip_prefix(b"5.5.5-").unwrap_or(&version).to_vec();
    if server & PROTOCOL_41 == 0 {
        return Err(Error::client(2000, "Connecting to 3.22, 3.23 & 4.0 is not supported"));
    }
    let mut capabilities = LONG_PASSWORD
        | LONG_FLAG
        | LOCAL_FILES
        | PROTOCOL_41
        | TRANSACTIONS
        | SECURE_CONNECTION
        | MULTI_RESULTS
        | PLUGIN_AUTH
        | CONNECT_ATTRS
        | options.flags;
    if !options.database.is_empty() {
        capabilities |= CONNECT_WITH_DB;
    }
    if !known(&plugin) {
        plugin = b"mysql_native_password".to_vec();
    }
    client.collation = collation;
    client.charset_name = charset_of(collation);
    client.charset = Cset::from_name(client.charset_name);
    client.attributes = attributes(options.host);
    if let Some(secure) = options.tls {
        // mysqlnd_command::enable_ssl: a server without TLS is left, and so
        // is one the handshake fails with. Nothing goes on in the clear.
        if server & SSL == 0 {
            client.quit();
            return Err(Error::gone());
        }
        capabilities |= SSL;
        let mut request = capabilities.to_le_bytes().to_vec();
        request.extend_from_slice(&(3u32 << 30).to_le_bytes());
        request.push(collation);
        request.extend_from_slice(&[0; 23]);
        client.write(&request)?;
        if !client.channel.secure(options.timeout, secure) {
            client.broken = true;
            return Err(Error::client(2002, "Cannot connect to MySQL using SSL"));
        }
        client.channel.set_read_timeout(options.read_timeout);
        client.secure = true;
    }
    let proof = proof_of(client, &plugin, options.password, &nonce)?;

    let mut response = capabilities.to_le_bytes().to_vec();
    response.extend_from_slice(&(3u32 << 30).to_le_bytes());
    response.push(collation);
    response.extend_from_slice(&[0; 23]);
    response.extend_from_slice(options.user);
    response.push(0);
    response.push(proof.len() as u8);
    response.extend_from_slice(&proof);
    if capabilities & CONNECT_WITH_DB != 0 {
        response.extend_from_slice(options.database);
        response.push(0);
    }
    response.extend_from_slice(&plugin);
    response.push(0);
    response.extend_from_slice(&client.attributes);
    if !client.notices.is_empty() {
        (options.warn)(std::mem::take(&mut client.notices));
    }
    client.write(&response)?;
    finish(client, plugin, nonce, options.password, false)
}

/// `COM_CHANGE_USER`: starts over as another user on the same connection.
pub fn change_user(client: &mut Client, user: &[u8], password: &[u8], database: &[u8]) -> Result<(), Error> {
    let (nonce, plugin) = (client.nonce.clone(), client.plugin.clone());
    let proof = proof_of(client, &plugin, password, &nonce)?;
    let mut request = user.to_vec();
    request.push(0);
    request.push(proof.len() as u8);
    request.extend_from_slice(&proof);
    request.extend_from_slice(database);
    request.push(0);
    request.extend_from_slice(&[client.collation, 0]);
    request.extend_from_slice(&plugin);
    request.push(0);
    request.extend_from_slice(&client.attributes);
    client.command(CHANGE_USER, &request)?;
    finish(client, plugin, nonce, password, true)
}

/// The server asks for another method, or for the same with a new nonce.
struct Switch {
    plugin: Vec<u8>,
    nonce: Vec<u8>,
}

/// The method and nonce of a packet starting with 0xFE, if the name ends.
fn switch_of(packet: &[u8]) -> Option<Switch> {
    let mut reader = Reader::new(packet.get(1..)?);
    let plugin = reader.terminated()?.to_vec();
    let data = reader.rest();
    Some(Switch { plugin, nonce: data.strip_suffix(&[0]).unwrap_or(data).to_vec() })
}

/// Keeps the warnings of a failure the authentication goes on after.
fn note(client: &mut Client, error: Error) {
    client.notices.extend(error.notices);
}

/// Asks for the server's public key. It cannot be used here, so only a server
/// that fails to send it lets the authentication go on.
fn without_public_key(client: &mut Client, request: u8) -> Result<(), Error> {
    client.write(&[request])?;
    let packet = client.read()?;
    if packet.len() >= 2 {
        return Err(Error::client(2054, "Encryption with the public key of the server is not supported"));
    }
    note(client, Error::short(2119, "SHA256_PK_REQUEST_RESPONSE"));
    client.notices.push(format!("{BARE}Error while receiving public key. PID={}", std::process::id()));
    Ok(())
}

/// What is sent first to prove knowledge of the password.
fn proof_of(client: &mut Client, plugin: &[u8], password: &[u8], nonce: &[u8]) -> Result<Vec<u8>, Error> {
    if plugin == b"sha256_password" {
        if client.secure {
            return Ok([password, &[0]].concat());
        }
        without_public_key(client, 1)?;
        return Ok(Vec::new());
    }
    Ok(scramble(plugin, password, nonce).unwrap_or_default())
}

/// What `caching_sha2_password` says before the answer proper: that the
/// server knows the password, that it wants it in full, or another method.
fn cached_sha2(client: &mut Client, password: &[u8]) -> Result<Option<Switch>, Error> {
    let packet = client.read()?;
    let short = || Error::short(2206, "SHA256_PK_REQUEST_RESPONSE");
    match packet[..] {
        [] | [_] => note(client, short()),
        [0xFF, ..] => return Err(server_error(&packet)),
        [0xFE, ..] => match switch_of(&packet) {
            Some(switch) => return Ok(Some(switch)),
            None => note(client, short()),
        },
        [_, 3, ..] => {}
        [_, 4, ..] if client.over_unix || client.secure => client.write(&[password, &[0]].concat())?,
        [_, 4, ..] => {
            without_public_key(client, 2)?;
            client.write(&[])?;
        }
        [_, code, ..] => {
            let message = format!("Unexpected server response while doing caching_sha2 auth: {code}");
            return Err(Error::client(2054, message));
        }
    }
    Ok(None)
}

/// The server's answer to the proof: `None` when it is content.
fn answer(client: &mut Client, changing: bool) -> Result<Option<Switch>, Error> {
    // The two exchanges read their answers as different packets.
    let short = || match changing {
        true => Error::short(2052, "CHANGE_USER"),
        false => Error::short(820, "AUTH_RESPONSE"),
    };
    let old_password = |notices: Vec<String>| Error {
        notices,
        ..Error::client(2000, OLD_PASSWORD)
    };
    let packet = client.read()?;
    match packet[..] {
        // A lone marker asks for the method of the time before 4.1.
        [0xFE] if changing => Err(old_password(Vec::new())),
        [0xFE] => Err(old_password(short().notices)),
        [] | [_] => Err(short()),
        [0xFF, ..] => Err(server_error(&packet)),
        [0xFE, ..] => switch_of(&packet).map(Some).ok_or_else(|| old_password(short().notices)),
        [0, ..] => {
            match Answer::read(&packet) {
                Some(answer) if !changing && answer.length != 0 && answer.overruns() => {
                    return Err(Error::malformed().with("OK packet message length is past the packet size"));
                }
                Some(answer) => {
                    client.take(&answer);
                }
                // The answer to another user is not read further.
                None if changing => {}
                None => return Err(short()),
            }
            // The greeting's answer says nothing about rows.
            client.info = None;
            Ok(None)
        }
        _ => Err(Error::malformed()),
    }
}

/// Follows the server from the first proof until it is content.
fn finish(
    client: &mut Client,
    mut plugin: Vec<u8>,
    mut nonce: Vec<u8>,
    password: &[u8],
    changing: bool,
) -> Result<(), Error> {
    loop {
        let mut switch = None;
        if plugin == b"caching_sha2_password" && !password.is_empty() {
            switch = cached_sha2(client, password)?;
        }
        if switch.is_none() {
            switch = answer(client, changing)?;
        }
        let Some(next) = switch else {
            break;
        };
        Switch { plugin, nonce } = next;
        if !known(&plugin) {
            return Err(unknown_method(&plugin));
        }
        let proof = proof_of(client, &plugin, password, &nonce)?;
        client.write(&proof)?;
    }
    // Another user later starts with what worked.
    client.nonce = nonce;
    client.plugin = plugin;
    Ok(())
}
