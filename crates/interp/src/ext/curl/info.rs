//! `curl_getinfo` and `curl_version`.
//
// Follows `ext/curl/interface.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).

use super::handle::Handle;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};

pub fn register(table: &mut Table) {
    table.add("curl_getinfo", curl_getinfo);
    table.add("curl_version", curl_version);
}

const HEADER_OUT: i64 = 2;
const CERTINFO: i64 = 4194338;
const PRIVATE: i64 = 1048597;

/// The keys of the array of everything, up to `request_header` and after it.
const ALL: [(&str, i64); 39] = [
    ("url", 1048577),
    ("content_type", 1048594),
    ("http_code", 2097154),
    ("header_size", 2097163),
    ("request_size", 2097164),
    ("filetime", 2097166),
    ("ssl_verify_result", 2097165),
    ("redirect_count", 2097172),
    ("total_time", 3145731),
    ("namelookup_time", 3145732),
    ("connect_time", 3145733),
    ("pretransfer_time", 3145734),
    ("size_upload", 3145735),
    ("size_download", 3145736),
    ("speed_download", 3145737),
    ("speed_upload", 3145738),
    ("download_content_length", 3145743),
    ("upload_content_length", 3145744),
    ("starttransfer_time", 3145745),
    ("redirect_time", 3145747),
    ("redirect_url", 1048607),
    ("primary_ip", 1048608),
    ("certinfo", 4194338),
    ("primary_port", 2097192),
    ("local_ip", 1048617),
    ("local_port", 2097194),
    ("http_version", 2097198),
    ("protocol", 2097200),
    ("ssl_verifyresult", 2097199),
    ("scheme", 1048625),
    ("appconnect_time_us", 6291512),
    ("queue_time_us", 6291521),
    ("connect_time_us", 6291508),
    ("namelookup_time_us", 6291507),
    ("pretransfer_time_us", 6291509),
    ("redirect_time_us", 6291511),
    ("starttransfer_time_us", 6291510),
    ("posttransfer_time_us", 6291523),
    ("total_time_us", 6291506),
];
const LAST: [(&str, i64); 7] = [
    ("effective_method", 1048634),
    ("capath", 1048638),
    ("cainfo", 1048637),
    ("used_proxy", 2097218),
    ("httpauth_used", 2097221),
    ("proxyauth_used", 2097222),
    ("conn_id", 6291520),
];

/// The names of `curl_version()`'s features and their bits.
const FEATURES: &[(&str, i32)] = &[
    ("AsynchDNS", 128),
    ("CharConv", 4096),
    ("Debug", 64),
    ("GSS-Negotiate", 32),
    ("IDN", 1024),
    ("IPv6", 1),
    ("krb4", 2),
    ("Largefile", 512),
    ("libz", 8),
    ("NTLM", 16),
    ("NTLMWB", 32768),
    ("SPNEGO", 256),
    ("SSL", 4),
    ("SSPI", 2048),
    ("TLS-SRP", 16384),
    ("HTTP2", 65536),
    ("GSSAPI", 131072),
    ("KERBEROS5", 262144),
    ("UNIX_SOCKETS", 524288),
    ("PSL", 1048576),
    ("HTTPS_PROXY", 2097152),
    ("MULTI_SSL", 4194304),
    ("BROTLI", 8388608),
    ("ALTSVC", 16777216),
    ("HTTP3", 33554432),
    ("UNICODE", 134217728),
    ("ZSTD", 67108864),
    ("HSTS", 268435456),
    ("GSASL", 536870912),
];

fn text(value: Option<Vec<u8>>) -> Value {
    value.map_or(Value::str(b""), |text| Value::str(&text[..]))
}

/// One piece of information, `None` when libcurl has none such.
fn info(handle: &Handle, option: i64) -> Option<Value> {
    let option = i32::try_from(option).ok()?;
    let easy = &handle.easy;
    match option & 0xf00000 {
        0x100000 => easy.info_text(option).ok().flatten().map(|text| Value::str(&text[..])),
        0x200000 | 0x600000 => easy.info_long(option).map(Value::Int),
        0x300000 => easy.info_double(option).map(Value::Float),
        0x400000 => easy.info_list(option).map(|lines| Value::array(Array::from_values(lines.into_iter().map(|l| Value::str(&l[..]))))),
        _ => None,
    }
}

/// A list of each certificate's fields.
fn certificates(interp: &Interp, handle: &Handle) -> Result<Option<Value>> {
    let Some(chain) = handle.easy.certificates() else { return Ok(None) };
    let mut all = Array::new();
    for lines in chain {
        let mut certificate = Array::new();
        for line in lines {
            match line.iter().take(63).position(|&b| b == b':') {
                Some(colon) => certificate.set(Key::from_bytes(&line[..colon]), Value::str(&line[colon + 1..])),
                None => interp.warning("curl_getinfo(): Could not extract hash key from certificate info")?,
            }
        }
        all.push(Value::array(certificate));
    }
    Ok(Some(Value::array(all)))
}

fn put(interp: &Interp, handle: &Handle, result: &mut Array, key: &str, option: i64) -> Result<()> {
    let value = if option == CERTINFO {
        certificates(interp, handle)?
    } else {
        match i32::try_from(option).unwrap_or(0) {
            // A string there is none of is "", but for the content type.
            text_option if text_option & 0xf00000 == 0x100000 => match handle.easy.info_text(text_option) {
                Ok(None) if key == "content_type" => Some(Value::Null),
                Ok(value) => Some(text(value)),
                Err(_) => None,
            },
            _ => info(handle, option),
        }
    };
    if let Some(value) = value {
        result.set_str(key, value);
    }
    Ok(())
}

fn curl_getinfo(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = super::handle::easy(interp, args, 0)?;
    if matches!(args.get(1), Value::Null) {
        let mut result = Array::new();
        for (key, option) in ALL {
            put(interp, &handle, &mut result, key, option)?;
        }
        if let Some(sent) = &*handle.sent.borrow() {
            result.set_str("request_header", Value::str(&sent[..]));
        }
        for (key, option) in LAST {
            put(interp, &handle, &mut result, key, option)?;
        }
        return Ok(Value::array(result));
    }
    let value = match args.int(1) {
        HEADER_OUT => handle.sent.borrow().as_ref().map(|sent| Value::str(&sent[..])),
        CERTINFO => certificates(interp, &handle)?,
        PRIVATE => handle.options.borrow().private.clone(),
        option => info(&handle, option),
    };
    Ok(value.unwrap_or(Value::Bool(false)))
}

/// The features of the library, as `phpinfo()` lists them.
pub fn feature_rows() -> Vec<(String, &'static str)> {
    let version = blitz_curl::version();
    let said = |bit| if version.features & bit != 0 { "Yes" } else { "No" };
    let mut rows = vec![("cURL support".to_string(), "enabled")];
    rows.extend(FEATURES.iter().map(|&(name, bit)| (name.to_string(), said(bit))));
    rows
}

fn curl_version(_: &Interp, _: &mut Args) -> Result<Value> {
    let version = blitz_curl::version();
    let mut result = Array::new();
    result.set_str("version_number", i64::from(version.version_number));
    result.set_str("age", i64::from(version.age));
    result.set_str("features", i64::from(version.features));
    let mut features = Array::new();
    for &(name, bit) in FEATURES {
        features.set_str(name, version.features & bit != 0);
    }
    result.set_str("feature_list", Value::array(features));
    result.set_str("ssl_version_number", version.ssl_version_number);
    result.set_str("version", Value::str(&version.version[..]));
    result.set_str("host", Value::str(&version.host[..]));
    result.set_str("ssl_version", text(version.ssl_version));
    result.set_str("libz_version", text(version.libz_version));
    let protocols = version.protocols.iter().map(|name| Value::str(&name[..]));
    result.set_str("protocols", Value::array(Array::from_values(protocols)));
    result.set_str("ares", text(version.ares));
    result.set_str("ares_num", i64::from(version.ares_number));
    result.set_str("libidn", text(version.libidn));
    result.set_str("iconv_ver_num", i64::from(version.iconv_version_number));
    result.set_str("libssh_version", text(version.libssh_version));
    result.set_str("brotli_ver_num", i64::from(version.brotli_version_number));
    result.set_str("brotli_version", text(version.brotli_version));
    Ok(Value::array(result))
}
