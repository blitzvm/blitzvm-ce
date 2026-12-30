//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! Tests that are a web request: the request goes to the interpreter in
//! environment variables and standard input, as CGI has it, and the headers of
//! the answer are taken off its output.

use std::io::Write;

use flate2::Compression;
use flate2::write::{GzEncoder, ZlibEncoder};

use crate::phpt_file::PhptFile;
use crate::test_env::TestEnv;

/// Sections that make a test a request when they are not empty.
const REQUEST_SECTIONS: &[&str] =
    &["GET", "POST", "POST_RAW", "GZIP_POST", "DEFLATE_POST", "PUT", "COOKIE", "EXPECTHEADERS"];

pub fn is_request(test: &PhptFile) -> bool {
    test.has("CGI") || REQUEST_SECTIONS.iter().any(|name| test.has_content(name))
}

/// POST_RAW and PUT: a "Content-Type:" line names the type, the rest is the
/// body.
fn raw_body(section: &[u8]) -> (Option<String>, Vec<u8>) {
    let mut content_type = None;
    let mut lines = Vec::new();
    for line in section.trim_ascii().split(|&b| b == b'\n') {
        let named = line.len() >= 13 && line[..13].eq_ignore_ascii_case(b"Content-Type:");
        if content_type.is_none() && named {
            content_type = Some(String::from_utf8_lossy(line[13..].trim_ascii()).into_owned());
        } else {
            lines.push(line);
        }
    }
    (content_type, lines.join(&b'\n'))
}

fn compressed(body: &[u8], gzip: bool) -> std::io::Result<Vec<u8>> {
    if gzip {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(body)?;
        encoder.finish()
    } else {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(body)?;
        encoder.finish()
    }
}

/// Sets the variables that describe the request and returns its body, if the
/// test has one. What the test's ENV section set stays.
pub fn describe(test: &PhptFile, env: &mut TestEnv) -> Result<Option<Vec<u8>>, String> {
    env.set("REDIRECT_STATUS", "1");
    env.set_if_empty("QUERY_STRING", test.bytes("GET").trim_ascii());
    env.set_bytes("HTTP_COOKIE", test.bytes("COOKIE").trim_ascii());

    let (method, content_type, body) = if test.has_content("POST_RAW") {
        let (content_type, body) = raw_body(test.bytes("POST_RAW"));
        // A method named in the ENV section stays.
        let named = test.text("ENV").lines().any(|line| line.trim().starts_with("REQUEST_METHOD="));
        (if named { "" } else { "POST" }, content_type, body)
    } else if test.has_content("PUT") {
        let (content_type, body) = raw_body(test.bytes("PUT"));
        ("PUT", content_type, body)
    } else {
        let form = Some("application/x-www-form-urlencoded".to_string());
        let gzip = test.has_content("GZIP_POST");
        if test.has_content("POST") {
            ("POST", form, test.bytes("POST").trim_ascii().to_vec())
        } else if gzip || test.has_content("DEFLATE_POST") {
            let section = if gzip { "GZIP_POST" } else { "DEFLATE_POST" };
            let body = compressed(test.bytes(section).trim_ascii(), gzip).map_err(|e| e.to_string())?;
            env.set("HTTP_CONTENT_ENCODING", if gzip { "gzip" } else { "deflate" });
            ("POST", form, body)
        } else {
            env.set("REQUEST_METHOD", "GET");
            return Ok(None);
        }
    };
    if body.is_empty() {
        return Err("empty request body".to_string());
    }
    if !method.is_empty() {
        env.set("REQUEST_METHOD", method);
    }
    if let Some(content_type) = content_type {
        env.set_if_empty("CONTENT_TYPE", content_type.as_bytes());
    }
    env.set("CONTENT_LENGTH", &body.len().to_string());
    Ok(Some(body))
}

/// The headers and the body of a CGI answer.
pub fn split(output: &[u8]) -> (Vec<(String, String)>, &[u8]) {
    let blank = (0..output.len()).find_map(|at| {
        let rest = &output[at..];
        [b"\r\n\r\n".as_slice(), b"\n\n", b"\n\r\n"].iter().find(|end| rest.starts_with(end)).map(|end| (at, end.len()))
    });
    let Some((at, length)) = blank else {
        return (Vec::new(), output);
    };
    let headers = String::from_utf8_lossy(&output[..at])
        .lines()
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
        .collect();
    (headers, &output[at + length..])
}

/// What EXPECTHEADERS wants and does not get, as (wanted, got) lines.
pub fn header_mismatch(test: &PhptFile, headers: &[(String, String)]) -> Option<(String, String)> {
    let section = test.text("EXPECTHEADERS");
    let (mut wanted, mut got, mut failed) = (String::new(), String::new(), false);
    // A header named twice is the one named last, as in run-tests.php.
    let lines = section.lines().filter_map(|line| line.split_once(':'));
    let expected: std::collections::BTreeMap<&str, &str> = lines.map(|(name, value)| (name.trim(), value.trim())).collect();
    for (name, value) in expected {
        wanted.push_str(&format!("{name}: {value}\n"));
        let held = headers.iter().rev().find(|(held, _)| held == name).map(|(_, value)| value.as_str());
        if let Some(held) = held {
            got.push_str(&format!("{name}: {held}\n"));
        }
        failed |= held != Some(value);
    }
    failed.then_some((wanted, got))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_type_from_the_raw_body_and_the_headers_from_the_answer() {
        let (content_type, body) = raw_body(b"Content-Type: a/b\nx\ny\n");
        assert_eq!(content_type.as_deref(), Some("a/b"));
        assert_eq!(body, b"x\ny");
        let (headers, rest) = split(b"Status: 404 Not Found\r\nX: 1\r\n\r\nbody\n\nmore");
        assert_eq!(headers[0], ("Status".to_string(), "404 Not Found".to_string()));
        assert_eq!(rest, b"body\n\nmore");
    }
}
