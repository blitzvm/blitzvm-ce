//! Reading the command line, as php-cli does: `php_getopt` (main/getopt.c)
//! and `do_cli` (sapi/cli/php_cli.c).
//!
//! Ported from BSD-3-Clause code of The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md.

use crate::ini_files::{self, IniFiles};
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;

/// What is to be done with the script or code.
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Mode {
    #[default]
    Run,
    /// `-a`
    Interactive,
    /// `-l`
    Lint,
    Dump,
    /// `-s`
    Highlight,
    /// `-w`
    Strip,
    /// `-B`, `-R`, `-F` and `-E`: for every line of standard input.
    Lines,
    /// `--rf`, `--rc`, `--re`, `--rz`, `--ri`
    Function,
    Class,
    Extension,
    ZendExtension,
    ExtensionInfo,
    /// `--ini`, `--ini=diff`
    Ini,
    IniDiff,
    /// `-i`, `-v`, `-m`
    Info,
    Version,
    Modules,
    /// `-h`
    Help,
}

#[derive(Default)]
pub struct Command {
    pub mode: Mode,
    pub ini: Vec<(String, Vec<u8>)>,
    /// The settings files that were read.
    pub ini_files: IniFiles,
    /// The code of `-r`.
    pub code: Option<Vec<u8>>,
    /// Without one the script is read from standard input.
    pub script: Option<Vec<u8>>,
    pub args: Vec<Vec<u8>>,
    /// `-B`, `-R` and `-E`.
    pub begin: Option<Vec<u8>>,
    pub each: Option<Vec<u8>>,
    pub end: Option<Vec<u8>>,
    /// The name `--rf` and its kin ask about.
    pub name: Vec<u8>,
    /// `--repeat`
    pub repeat: u32,
    /// `-S address`: the web server, with `-t`'s document root and the script
    /// as its router.
    pub server: Option<(String, Option<Vec<u8>>)>,
    /// How many times `-q` was given, which `-S` answers by logging less.
    pub quiet: usize,
}

pub enum Error {
    /// The options do not go together; said on standard output.
    Conflict(String),
    /// An option there is none of, or without its value: the usage follows.
    Unknown(String),
}

const CONFLICT: &str = "Either execute direct code, process stdin or use a file.";

/// The letters, their long names and whether a value follows.
const OPTIONS: &[(u8, &str, bool)] = &[
    (b'a', "interactive", false),
    (b'B', "process-begin", true),
    (b'C', "no-chdir", false),
    (b'c', "php-ini", true),
    (b'd', "define", true),
    (b'E', "process-end", true),
    (b'e', "profile-info", false),
    (b'F', "process-file", true),
    (b'f', "file", true),
    (b'h', "help", false),
    (b'i', "info", false),
    (b'l', "syntax-check", false),
    (b'm', "modules", false),
    (b'n', "no-php-ini", false),
    (b'q', "no-header", false),
    (b'R', "process-code", true),
    (b'H', "hide-args", false),
    (b'r', "run", true),
    (b's', "syntax-highlight", false),
    (b's', "syntax-highlighting", false),
    (b'S', "server", true),
    (b't', "docroot", true),
    (b'w', "strip", false),
    (b'?', "usage", false),
    (b'v', "version", false),
    (1, "rf", true),
    (1, "rfunction", true),
    (2, "rc", true),
    (2, "rclass", true),
    (3, "re", true),
    (3, "rextension", true),
    (4, "rz", true),
    (4, "rzendextension", true),
    (5, "ri", true),
    (5, "rextinfo", true),
    // Its value is optional and only given with `=`.
    (6, "ini", false),
    (7, "repeat", true),
    // Not PHP's: what the script compiles to.
    (8, "dump", false),
];

/// The options up to the first argument that is none, the arguments from
/// there on and whether `--` ended the options.
pub(crate) fn split(
    args: Vec<Vec<u8>>,
    options: &[(u8, &str, bool)],
) -> Result<(Vec<(u8, Vec<u8>)>, Vec<Vec<u8>>, bool), Error> {
    let mut given = Vec::new();
    let mut at = 0;
    let mut dashes = false;
    while let Some(arg) = args.get(at) {
        if arg.len() < 2 || arg[0] != b'-' {
            break;
        }
        at += 1;
        if arg == b"--" {
            dashes = true;
            break;
        }
        let number = at;
        let unknown = |column: usize, what: String| Error::Unknown(format!("Error in argument {number}, char {column}: {what}"));
        let value_after = |at: &mut usize, letter: char| {
            let value = args.get(*at).cloned();
            *at += 1;
            value.ok_or_else(|| unknown(2, format!("no argument for option {letter}")))
        };
        if let Some(long) = arg.strip_prefix(b"--") {
            let equals = long.iter().position(|&b| b == b'=');
            let name = &long[..equals.unwrap_or(long.len())];
            let Some(&(letter, _, takes)) = options.iter().find(|option| option.1.as_bytes() == name) else {
                return Err(unknown(1, "no argument for option -".to_string()));
            };
            let value = match equals {
                Some(equals) => long[equals + 1..].to_vec(),
                None if takes => value_after(&mut at, '-')?,
                None => Vec::new(),
            };
            given.push((letter, value));
            continue;
        }
        // Several letters may share the dash.
        let mut column = 1;
        while column < arg.len() {
            let letter = arg[column];
            if letter == b':' {
                return Err(unknown(column + 1, ": in flags".to_string()));
            }
            let Some(&(_, _, takes)) = options.iter().find(|option| option.0 == letter && option.0 > b' ') else {
                return Err(unknown(column + 1, format!("option not found {}", char::from(letter))));
            };
            column += 1;
            if !takes {
                given.push((letter, Vec::new()));
                continue;
            }
            let rest = &arg[column..];
            let value = match rest {
                [] => value_after(&mut at, char::from(letter))?,
                [b'=', value @ ..] => value.to_vec(),
                value => value.to_vec(),
            };
            given.push((letter, value));
            break;
        }
    }
    let rest = args.into_iter().skip(at).collect();
    Ok((given, rest, dashes))
}

pub fn parse(args: impl Iterator<Item = OsString>) -> Result<Command, Error> {
    let (given, mut rest, dashes) = split(args.map(OsString::into_vec).collect(), OPTIONS)?;
    let mut command = Command { repeat: 1, ..Command::default() };
    let conflict = |message: &str| Err(Error::Conflict(message.to_string()));
    let mut address = None;
    let mut root = None;
    let mut no_ini = false;
    let mut ini_path = None;
    'options: for (option, value) in given {
        let mode = command.mode;
        let lines_or_run = command.code.is_none() && matches!(mode, Mode::Run | Mode::Lines);
        match option {
            b'h' | b'?' => {
                command.mode = Mode::Help;
                break 'options;
            }
            b'i' | b'v' | b'm' => {
                command.mode = match option {
                    b'i' => Mode::Info,
                    b'v' => Mode::Version,
                    _ => Mode::Modules,
                };
                break 'options;
            }
            // No php.ini is read unless `-c` or `PHP_INI_SCAN_DIR` names one.
            b'n' => no_ini = true,
            b'c' => ini_path = Some(value),
            b'd' => command.ini.push(ini_setting(&value)),
            // `-q` leaves out the headers of a CGI answer, and `-S` answers it
            // by logging less.
            b'q' => command.quiet += 1,
            // `-C` and `-H` change nothing here; `-e` asks for what debuggers
            // use.
            b'C' | b'H' | b'e' => {}
            b'a' => {
                if command.code.is_some() || mode != Mode::Run && mode != Mode::Interactive {
                    return conflict(CONFLICT);
                }
                command.mode = Mode::Interactive;
            }
            b'f' => {
                if command.code.is_some() || mode == Mode::Lines {
                    return conflict(CONFLICT);
                }
                if command.script.is_some() {
                    return conflict("You can use -f only once.");
                }
                command.script = Some(value);
            }
            b'F' | b'R' => {
                if !lines_or_run {
                    return conflict(CONFLICT);
                }
                if command.each.is_some() || command.script.is_some() && mode == Mode::Lines {
                    return conflict("You can use -R or -F only once.");
                }
                command.mode = Mode::Lines;
                match option {
                    b'F' => command.script = Some(value),
                    _ => command.each = Some(value),
                }
            }
            b'B' | b'E' => {
                if !lines_or_run {
                    return conflict(CONFLICT);
                }
                let (slot, letter) = match option {
                    b'B' => (&mut command.begin, "B"),
                    _ => (&mut command.end, "E"),
                };
                if slot.is_some() {
                    return conflict(&format!("You can use -{letter} only once."));
                }
                *slot = Some(value);
                command.mode = Mode::Lines;
            }
            b'r' => {
                if command.code.is_some() {
                    return conflict("You can use -r only once.");
                }
                if mode != Mode::Run {
                    return conflict(CONFLICT);
                }
                command.code = Some(value);
            }
            b'l' => {
                if mode == Mode::Run && command.code.is_none() {
                    command.mode = Mode::Lint;
                }
            }
            b's' | b'w' => {
                if command.code.is_some() || mode == Mode::Lines {
                    return conflict(match option {
                        b's' => "Source highlighting only works for files.",
                        _ => "Source stripping only works for files.",
                    });
                }
                command.mode = if option == b's' { Mode::Highlight } else { Mode::Strip };
            }
            b'S' => address = Some(value),
            b't' => root = Some(value),
            1..=5 => {
                command.mode = [Mode::Function, Mode::Class, Mode::Extension, Mode::ZendExtension, Mode::ExtensionInfo]
                    [usize::from(option - 1)];
                command.name = value;
            }
            6 => {
                command.mode = match value.as_slice() {
                    b"" => Mode::Ini,
                    b"diff" => Mode::IniDiff,
                    _ => return conflict("Unknown argument for --ini"),
                };
            }
            7 => command.repeat = std::str::from_utf8(&value).ok().and_then(|v| v.parse().ok()).unwrap_or(1),
            _ => command.mode = Mode::Dump,
        }
    }
    let takes_script = command.code.is_none() && command.mode != Mode::Lines && !dashes;
    if command.script.is_none() && takes_script && !rest.is_empty() {
        command.script = Some(rest.remove(0));
    }
    if command.mode == Mode::Dump && command.script.is_none() {
        return conflict("Usage: blitz-core --dump <file>");
    }
    command.args = rest;
    command.ini_files = ini_files::read(ini_path.as_deref(), no_ini);
    // What `-d` says comes after, and so counts.
    let settings = command.ini_files.settings.iter().map(|line| ini_setting(line));
    command.ini = settings.chain(std::mem::take(&mut command.ini)).collect();
    command.server = address.map(|address| (String::from_utf8_lossy(&address).into_owned(), root));
    Ok(command)
}

/// The inside of a double-quoted value: `\\`, `\"` and `\$` stand for the
/// character (`zend_ini_escape_string`).
fn unescaped(quoted: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(quoted.len());
    let mut bytes = quoted.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        match bytes.peek() {
            Some(&next @ (b'\\' | b'"' | b'$')) if byte == b'\\' => {
                out.push(next);
                bytes.next();
            }
            _ => out.push(byte),
        }
    }
    out
}

/// `-d name=value`; without a value the setting is turned on. Quotes around
/// the value are removed, as the ini parser would.
pub(crate) fn ini_setting(setting: &[u8]) -> (String, Vec<u8>) {
    let (name, value) = match setting.iter().position(|&b| b == b'=') {
        Some(at) => (&setting[..at], setting[at + 1..].trim_ascii_start().to_vec()),
        None => (setting, b"1".to_vec()),
    };
    let unquoted = match value.as_slice() {
        [b'"', middle @ .., b'"'] => unescaped(middle),
        [b'\'', middle @ .., b'\''] => middle.to_vec(),
        // An unquoted value ends where a comment starts.
        _ => value.split(|&b| b == b';').next().unwrap_or_default().trim_ascii_end().to_vec(),
    };
    (String::from_utf8_lossy(name).trim().to_string(), unquoted)
}
