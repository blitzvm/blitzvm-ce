//! Names of archives and of the files inside them.
//! Follows php-src 8.6 ext/phar/phar.c, phar_path_check.re and phar_internal.h (BSD-3-Clause, The PHP Group and Contributors).

/// Whether the name is one for this wrapper.
pub fn is_phar(path: &[u8]) -> bool {
    path.len() >= 7 && path[..7].eq_ignore_ascii_case(b"phar://")
}

/// `.phar` and what is in it belong to the archive itself.
pub fn is_magic(path: &[u8]) -> bool {
    let path = path.strip_prefix(b"/").unwrap_or(path);
    path.strip_prefix(b".phar").is_some_and(|rest| rest.first().is_none_or(|&b| b == b'/' || b == b'\\'))
}

/// An alias cannot look like a path.
pub fn is_valid_alias(alias: &[u8]) -> bool {
    !alias.iter().any(|b| b"/\\:;\n\r".contains(b))
}

/// Checks a name inside an archive, and gives it without the leading slash
/// and without a query. The error says what is wrong.
pub fn check_path(path: &[u8]) -> Result<&[u8], &'static str> {
    match path {
        b"." => return Err("current directory reference"),
        b".." => return Err("upper directory reference"),
        _ => {}
    }
    let ends_part = |at: usize| path.get(at).is_none_or(|&b| b == b'/' || b == 0);
    for (at, &byte) in path.iter().enumerate() {
        let rest = &path[at..];
        if rest.starts_with(b"//") {
            return Err("double slash");
        }
        if rest.starts_with(b"/..") && ends_part(at + 3) {
            return Err("upper directory reference");
        }
        if rest.starts_with(b"/.") && ends_part(at + 2) {
            return Err("current directory reference");
        }
        match byte {
            b'\\' => return Err("back-slash"),
            b'*' => return Err("star"),
            b'?' => {
                let path = &path[..at];
                return Ok(path.strip_prefix(b"/").unwrap_or(path));
            }
            0..0x1a => return Err("illegal character"),
            _ => {}
        }
    }
    if std::str::from_utf8(path).is_err() {
        return Err("illegal character");
    }
    Ok(path.strip_prefix(b"/").unwrap_or(path))
}

/// Takes "." and ".." out of a name inside an archive; the result starts with
/// a slash unless there was nothing to take out.
pub fn fix_path(path: &[u8]) -> Vec<u8> {
    let trimmed = path.strip_prefix(b"/").unwrap_or(path);
    let start = trimmed.iter().position(|&b| b != b'/').unwrap_or(trimmed.len());
    let rest = &trimmed[start..];
    if !rest.contains(&b'/') {
        return match rest {
            // Nothing but slashes is the root, as phar_fix_filepath makes it.
            b"" | b"." | b".." => b"/".to_vec(),
            _ => path.to_vec(),
        };
    }
    let mut parts: Vec<&[u8]> = Vec::new();
    for part in rest.split(|&b| b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    let mut out = vec![b'/'];
    out.extend_from_slice(&parts.join(&b'/'));
    out
}

/// Whether the extension, the first `length` bytes of `rest`, is one an
/// archive of this kind may have: an executable one (1) has `.phar` in it, a
/// data one (0) has not, and 2 takes either.
pub fn extension_allowed(rest: &[u8], length: usize, executable: u8) -> bool {
    if length >= 50 {
        return false;
    }
    let phar = rest.windows(5).position(|w| w == b".phar");
    let marked = phar.is_some_and(|at| {
        (at == 0 || rest[at - 1] != b'/') && matches!(rest.get(at + 5), None | Some(b'/' | b'.'))
    });
    let bare = matches!(rest.get(1), None | Some(b'.' | b'/'));
    match executable {
        1 => marked && phar.is_some_and(|at| at + 5 <= length),
        0 => !marked && !bare,
        _ => !bare,
    }
}
