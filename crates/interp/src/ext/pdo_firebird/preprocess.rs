//! Firebird knows only `?` placeholders: the named ones of a statement are
//! rewritten and their positions kept.
//
// A port of `php_firebird_preprocess` in `ext/pdo_firebird/firebird_driver.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Ard Biesheuvel.

/// The statement for the server, and each name (with its `:` or `?`) with its
/// position.
pub struct Preprocessed {
    pub sql: Vec<u8>,
    pub names: Vec<(Vec<u8>, usize)>,
}

#[derive(PartialEq)]
enum Token {
    None,
    White,
    Comment,
    BrokenComment,
    String,
    ParamMark,
    Ident,
    Other,
}

fn is_ident(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$' | b'{' | b'}')
}

fn is_white(b: u8) -> bool {
    matches!(b, b'\t' | b'\n' | b'\r' | b' ')
}

/// The token starting at `*at`, which is moved past it.
fn token(sql: &[u8], at: &mut usize) -> Token {
    let Some(&c) = sql.get(*at) else {
        return Token::Other;
    };
    let mut p = *at + 1;
    let skip = |p: &mut usize, wanted: &dyn Fn(u8) -> bool| {
        while sql.get(*p).is_some_and(|&b| wanted(b)) {
            *p += 1;
        }
    };
    let found = match c {
        b':' | b'?' => Token::ParamMark,
        b'\'' | b'"' => match sql[p..].iter().position(|&b| b == c) {
            Some(end) => {
                p += end + 1;
                Token::String
            }
            None => {
                p = sql.len();
                Token::None
            }
        },
        b'/' if sql.get(p) == Some(&b'*') => {
            p += 1;
            match sql[p..].windows(2).position(|w| w == b"*/") {
                Some(end) => {
                    p += end + 2;
                    Token::Comment
                }
                None => {
                    p = sql.len();
                    Token::BrokenComment
                }
            }
        }
        b'-' if sql.get(p) == Some(&b'-') => {
            p += 1;
            while let Some(&b) = sql.get(p) {
                if b == b'\r' {
                    p += 1;
                    if sql.get(p) == Some(&b'\n') {
                        p += 1;
                    }
                    break;
                } else if b == b'\n' {
                    break;
                }
                p += 1;
            }
            Token::Comment
        }
        b'/' | b'-' => Token::Other,
        _ if c.is_ascii_digit() => {
            skip(&mut p, &|b| b.is_ascii_digit());
            Token::Other
        }
        _ if is_ident(c) => {
            skip(&mut p, &is_ident);
            Token::Ident
        }
        _ if is_white(c) => {
            skip(&mut p, &is_white);
            Token::White
        }
        _ => {
            skip(&mut p, &|b| {
                !(is_ident(b) || is_white(b) || matches!(b, b'/' | b'-' | b':' | b'?' | b'\'' | b'"'))
            });
            Token::Other
        }
    };
    *at = p;
    found
}

/// The first token from `*at` that is not white space or a comment, and where
/// it starts.
fn meaningful(sql: &[u8], at: &mut usize) -> (Token, usize) {
    let mut start = *at;
    let mut found = token(sql, at);
    while *at < sql.len() && matches!(found, Token::Comment | Token::White) {
        start = *at;
        found = token(sql, at);
    }
    (found, start)
}

/// The longest name the server takes, with room for the versions to come.
const LONGEST: usize = 252;

/// None if the statement cannot be read.
pub fn preprocess(sql: &[u8]) -> Option<Preprocessed> {
    let mut p = 0;
    let (found, start) = meaningful(sql, &mut p);
    if p >= sql.len() || found != Token::Ident || p - start > LONGEST {
        return None;
    }
    let first = &sql[start..p];
    let is = |word: &str| first.eq_ignore_ascii_case(word.as_bytes());
    let mut exec_block = false;
    if is("EXECUTE") {
        // EXECUTE PROCEDURE and EXECUTE BLOCK have named parameters.
        let (found, second) = meaningful(sql, &mut p);
        if p >= sql.len() || found != Token::Ident || p - second > LONGEST {
            return None;
        }
        exec_block = sql[second..p].eq_ignore_ascii_case(b"BLOCK");
    } else if !["INSERT", "UPDATE", "DELETE", "MERGE", "SELECT", "WITH"].iter().any(|word| is(word)) {
        return Some(Preprocessed { sql: sql.to_vec(), names: Vec::new() });
    }

    let mut out = sql[start..p].to_vec();
    let mut names = Vec::new();
    let mut count = 0;
    while p < sql.len() {
        let start = p;
        match token(sql, &mut p) {
            Token::ParamMark => {
                let mut ahead = p;
                if token(sql, &mut ahead) == Token::Ident {
                    p = ahead;
                    if p - start > LONGEST + 1 {
                        return None;
                    }
                    names.push((sql[start..p].to_vec(), count));
                    out.push(b'?');
                } else {
                    if sql[start] != b'?' {
                        return None;
                    }
                    out.extend_from_slice(&sql[start..p]);
                }
                count += 1;
            }
            found @ (Token::Ident | Token::White | Token::Comment | Token::String | Token::Other) => {
                // In EXECUTE BLOCK the parameters end at the keyword AS.
                if exec_block && found == Token::Ident {
                    if p - start > LONGEST {
                        return None;
                    }
                    if sql[start..p].eq_ignore_ascii_case(b"AS") {
                        out.extend_from_slice(&sql[start..]);
                        break;
                    }
                }
                out.extend_from_slice(&sql[start..p]);
            }
            Token::BrokenComment | Token::None => return None,
        }
    }
    Some(Preprocessed { sql: out, names })
}
