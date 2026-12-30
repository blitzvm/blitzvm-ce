//! The quoting rules of ODBC connection strings.
//
// A port of `main/php_odbc_utils.c` of php-src 8.6 and of the way
// `ext/odbc` and `ext/pdo_odbc` add the credentials to a connection string,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Calvin Buckley and others.

/// Whether the text is in braces, with every closing brace inside doubled.
pub fn is_quoted(text: &[u8]) -> bool {
    if text.first() != Some(&b'{') {
        return false;
    }
    let mut at = 0;
    while at < text.len() {
        if text[at] == b'}' {
            if text.get(at + 1) != Some(&b'}') {
                return at + 1 == text.len();
            }
            at += 1;
        }
        at += 1;
    }
    false
}

pub fn should_quote(text: &[u8]) -> bool {
    text.iter().any(|b| b"[]{}(),;?*=!@ ".contains(b))
}

pub fn quote(text: &[u8]) -> Vec<u8> {
    let mut out = vec![b'{'];
    for &b in text {
        out.push(b);
        if b == b'}' {
            out.push(b'}');
        }
    }
    out.push(b'}');
    out
}

/// The connection string with `UID` and `PWD` added, each unless the string
/// names it already or none is given.
pub fn with_credentials(string: &[u8], user: Option<&[u8]>, password: Option<&[u8]>) -> Vec<u8> {
    let names = |key: &[u8]| string.windows(key.len()).any(|w| w.eq_ignore_ascii_case(key));
    let user = user.filter(|_| !names(b"uid="));
    let password = password.filter(|_| !names(b"pwd="));
    if user.is_none() && password.is_none() {
        return string.to_vec();
    }
    let mut out = string.strip_suffix(b";").unwrap_or(string).to_vec();
    for (key, value) in [(&b";UID="[..], user), (&b";PWD="[..], password)] {
        if let Some(value) = value {
            out.extend_from_slice(key);
            match !is_quoted(value) && should_quote(value) {
                true => out.extend_from_slice(&quote(value)),
                false => out.extend_from_slice(value),
            }
        }
    }
    out.push(b';');
    out
}
