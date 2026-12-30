//! Finding the placeholders of a statement and rewriting it, for drivers whose
//! database does not understand what was written.
//
// A close port of `ext/pdo/pdo_sql_parser.re` and
// `ext/pdo_mysql/mysql_sql_parser.re` of php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: George Schlossnagle, Matteo Beccati and others.

/// A `?` or `:name` in the text.
pub struct Placeholder {
    pub start: usize,
    pub end: usize,
}

pub struct Parsed {
    pub placeholders: Vec<Placeholder>,
    pub named: bool,
}

/// The end of a quoted text starting at `start`, if it is closed.
fn quoted(sql: &[u8], start: usize, backslash: bool) -> Option<usize> {
    let quote = sql[start];
    let mut at = start + 1;
    while at < sql.len() {
        if sql[at] == b'\\' && backslash {
            at += 2;
        } else if sql[at] == quote {
            if sql.get(at + 1) != Some(&quote) {
                return Some(at + 1);
            }
            at += 2;
        } else {
            at += 1;
        }
    }
    None
}

/// The placeholders as a driver without a reading of its own takes the text
/// (`default_scanner`). The error says why the statement cannot be used.
#[cfg(feature = "pdo_dblib")]
pub fn placeholders(sql: &[u8]) -> Result<Parsed, &'static str> {
    let mut placeholders = Vec::new();
    let (mut named, mut positional) = (false, false);
    let mut at = 0;
    while at < sql.len() {
        let next = sql.get(at + 1).copied();
        at = match sql[at] {
            b'"' | b'\'' => quoted(sql, at, false).unwrap_or(at + 1),
            byte @ (b':' | b'?') if next == Some(byte) => at + sql[at..].iter().take_while(|&&b| b == byte).count(),
            b':' => {
                let length = sql[at + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
                let end = at + 1 + length;
                // Not after a letter or digit, as in a time.
                if length > 0 && !(at > 0 && sql[at - 1].is_ascii_alphanumeric()) {
                    named = true;
                    placeholders.push(Placeholder { start: at, end });
                }
                end
            }
            b'?' => {
                positional = true;
                placeholders.push(Placeholder { start: at, end: at + 1 });
                at + 1
            }
            b'/' if next == Some(b'*') => sql[at + 2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(at + 1, |n| at + 2 + n + 2),
            b'-' if next == Some(b'-') => sql[at..].iter().position(|&b| b == b'\n').map_or(sql.len(), |n| at + n),
            _ => at + 1,
        };
    }
    if named && positional {
        return Err("mixed named and positional parameters");
    }
    Ok(Parsed { placeholders, named })
}

/// The placeholders as MySQL's text is read. The error says why the statement
/// cannot be used.
pub fn mysql_placeholders(sql: &[u8]) -> Result<Parsed, &'static str> {
    let mut placeholders = Vec::new();
    let (mut named, mut positional) = (false, false);
    let line_end = |from: usize| sql[from..].iter().position(|&b| b == b'\n').map_or(sql.len(), |n| from + n);
    let run = |from: usize, byte: u8| sql[from..].iter().take_while(|&&b| b == byte).count();
    let mut at = 0;
    while at < sql.len() {
        let next = sql.get(at + 1).copied();
        at = match sql[at] {
            b'"' | b'\'' => quoted(sql, at, true).unwrap_or(at + 1),
            b'`' => quoted(sql, at, false).unwrap_or(at + 1),
            byte @ (b':' | b'?') if next == Some(byte) => at + run(at, byte),
            b':' => {
                let length =
                    sql[at + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
                let end = at + 1 + length;
                // Not after a letter or digit, as in a time.
                if length > 0 && !(at > 0 && sql[at - 1].is_ascii_alphanumeric()) {
                    named = true;
                    placeholders.push(Placeholder { start: at, end });
                }
                end
            }
            b'?' => {
                positional = true;
                placeholders.push(Placeholder { start: at, end: at + 1 });
                at + 1
            }
            b'/' if next == Some(b'*') => sql[at + 2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(at + 1, |n| at + 2 + n + 2),
            b'-' if next == Some(b'-') && sql.get(at + 2).is_some_and(|b| b" \t\x0b\x0c\r".contains(b)) => {
                line_end(at)
            }
            b'#' => line_end(at),
            _ => at + 1,
        };
    }
    if named && positional {
        return Err("mixed named and positional parameters");
    }
    Ok(Parsed { placeholders, named })
}

/// The placeholders as a driver without rules of its own has the text read:
/// quotes are doubled, never escaped.
//
// Follows `default_scanner` of `ext/pdo/pdo_sql_parser.re`.
#[cfg(feature = "pdo_odbc")]
pub fn generic_placeholders(sql: &[u8]) -> Result<Parsed, &'static str> {
    let mut placeholders = Vec::new();
    let (mut named, mut positional) = (false, false);
    let mut at = 0;
    while at < sql.len() {
        let next = sql.get(at + 1).copied();
        at = match sql[at] {
            b'"' | b'\'' => quoted(sql, at, false).unwrap_or(at + 1),
            byte @ (b':' | b'?') if next == Some(byte) => at + sql[at..].iter().take_while(|&&b| b == byte).count(),
            b':' => {
                let length = sql[at + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
                let end = at + 1 + length;
                if length > 0 {
                    named = true;
                    placeholders.push(Placeholder { start: at, end });
                }
                end
            }
            b'?' => {
                positional = true;
                placeholders.push(Placeholder { start: at, end: at + 1 });
                at + 1
            }
            b'/' if next == Some(b'*') => sql[at + 2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(at + 1, |n| at + 2 + n + 2),
            b'-' if next == Some(b'-') => sql[at..].iter().position(|&b| b == b'\n').map_or(sql.len(), |n| at + n),
            _ => at + 1,
        };
    }
    if named && positional {
        return Err("mixed named and positional parameters");
    }
    Ok(Parsed { placeholders, named })
}

/// The end of a `$tag$` starting at `at`, if one does.
fn dollar_tag(sql: &[u8], at: usize) -> Option<usize> {
    let letter = |b: u8| b.is_ascii_alphabetic() || b == b'_' || b >= 0x80;
    let mut end = at + 1;
    if sql.get(end).is_some_and(|&b| letter(b)) {
        end += sql[end..].iter().take_while(|&&b| letter(b) || b.is_ascii_digit()).count();
    }
    (sql.get(end) == Some(&b'$')).then_some(end + 1)
}

/// The placeholders as PostgreSQL's text is read. A `??`, which stands for the
/// operator `?`, is among them: `is_escaped_question` tells it apart.
//
// Follows `ext/pdo_pgsql/pgsql_sql_parser.re`.
pub fn pgsql_placeholders(sql: &[u8]) -> Result<(Parsed, bool), &'static str> {
    let mut placeholders = Vec::new();
    let mut quoted_escape = false;
    let (mut named, mut positional) = (false, false);
    let mut at = 0;
    while at < sql.len() {
        let next = sql.get(at + 1).copied();
        at = match sql[at] {
            b'e' | b'E' if next == Some(b'\'') => quoted(sql, at + 1, true).unwrap_or(at + 1),
            b'"' => quoted(sql, at, false).unwrap_or(at + 1),
            b'\'' => quoted(sql, at, false).unwrap_or(at + 1),
            b'$' => match dollar_tag(sql, at) {
                Some(end) => {
                    let tag = &sql[at..end];
                    let close = sql[end..].windows(tag.len()).position(|w| w == tag);
                    // A `??` in such a text is still taken for an escaped
                    // question mark.
                    let mut inside = end;
                    while close.is_some_and(|n| inside + 1 < end + n) {
                        if &sql[inside..inside + 2] == b"??" {
                            placeholders.push(Placeholder { start: inside, end: inside + 2 });
                            quoted_escape = true;
                            inside += 1;
                        }
                        inside += 1;
                    }
                    close.map_or(end, |n| end + n + tag.len())
                }
                None => at + 1,
            },
            b':' if next == Some(b':') => at + sql[at..].iter().take_while(|&&b| b == b':').count(),
            b':' => {
                let length = sql[at + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
                let end = at + 1 + length;
                if length > 0 {
                    named = true;
                    placeholders.push(Placeholder { start: at, end });
                }
                end
            }
            b'?' if next == Some(b'?') => {
                placeholders.push(Placeholder { start: at, end: at + 2 });
                at + 2
            }
            b'?' => {
                positional = true;
                placeholders.push(Placeholder { start: at, end: at + 1 });
                at + 1
            }
            b'/' if next == Some(b'*') => sql[at + 2..]
                .windows(2)
                .position(|w| w == b"*/")
                .map_or(at + 1, |n| at + 2 + n + 2),
            b'-' if next == Some(b'-') => {
                sql[at..].iter().position(|&b| b == b'\n' || b == b'\r').map_or(sql.len(), |n| at + n)
            }
            _ => at + 1,
        };
    }
    if named && positional {
        return Err("mixed named and positional parameters");
    }
    Ok((Parsed { placeholders, named }, quoted_escape))
}

pub fn is_escaped_question(sql: &[u8], placeholder: &Placeholder) -> bool {
    &sql[placeholder.start..placeholder.end] == b"??"
}

/// The text with each placeholder replaced by what belongs there.
pub fn replace(sql: &[u8], placeholders: &[Placeholder], values: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::with_capacity(sql.len());
    let mut from = 0;
    for (placeholder, value) in placeholders.iter().zip(values) {
        out.extend_from_slice(&sql[from..placeholder.start]);
        out.extend_from_slice(value);
        from = placeholder.end;
    }
    out.extend_from_slice(&sql[from..]);
    out
}
