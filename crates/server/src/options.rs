//! `serve [--host H] [--port P] [--workers N] [-d k=v] <docroot> [router]`,
//! with `--classic` or `--worker <script>`.

use std::ffi::OsString;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;

const USAGE: &str = "Usage: blitz-core serve [--host H] [--port P] [--workers N] [-d key[=value]] \
<docroot> [router]\n       blitz-core serve [options] --classic <docroot>\n       \
blitz-core serve [options] --worker <script>";

#[derive(Clone, PartialEq, Eq)]
pub enum Mode {
    /// As `php -S`, with its router script.
    CliServer { router: Option<PathBuf> },
    /// A fresh interpreter for each request, `index.php` in front.
    Classic,
    /// A script that stays and takes the requests.
    Worker { script: PathBuf },
}

#[derive(Clone)]
pub struct Options {
    pub host: String,
    pub port: u16,
    pub workers: usize,
    /// How many times `-q` was given: less is logged.
    pub quiet: u8,
    pub ini: Vec<(String, Vec<u8>)>,
    pub mode: Mode,
    /// The document root as an absolute path.
    pub root: Vec<u8>,
}

fn folder(path: &OsString) -> Result<Vec<u8>, String> {
    let shown = path.to_string_lossy();
    let full = std::fs::canonicalize(path).map_err(|_| format!("Directory {shown} does not exist."))?;
    if !full.is_dir() {
        return Err(format!("{shown} is not a directory."));
    }
    Ok(full.into_os_string().into_vec())
}

fn file(path: &OsString) -> Result<PathBuf, String> {
    let shown = path.to_string_lossy();
    std::fs::canonicalize(path)
        .ok()
        .filter(|full| full.is_file())
        .ok_or_else(|| format!("Script {shown} not found."))
}

/// A router need not be there when the server starts: each request then
/// fails (`php_cli_server_dispatch_router`), and serves nothing in its place.
fn router_file(path: &OsString) -> Result<PathBuf, String> {
    match std::fs::canonicalize(path) {
        Ok(full) if full.is_file() => Ok(full),
        _ => std::path::absolute(path).map_err(|_| format!("Script {} not found.", path.to_string_lossy())),
    }
}

/// What `PHP_CLI_SERVER_WORKERS` asks `php -S` for.
pub fn workers_asked() -> Option<i64> {
    let value = std::env::var_os("PHP_CLI_SERVER_WORKERS")?;
    Some(blitz_interp::ini::parse_quantity(value.as_bytes()))
}

/// `-d name=value`.
fn setting(text: &[u8]) -> (String, Vec<u8>) {
    let (name, value) = match text.iter().position(|&b| b == b'=') {
        Some(at) => (&text[..at], text[at + 1..].to_vec()),
        None => (text, b"1".to_vec()),
    };
    (String::from_utf8_lossy(name).trim().to_string(), value)
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Options, String> {
    let mut args = args.into_iter();
    let (mut host, mut port, mut workers) = ("127.0.0.1".to_string(), 8000, 1);
    let mut ini = Vec::new();
    let (mut classic, mut script) = (false, None);
    let mut plain = Vec::new();
    let mut quiet: u8 = 0;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| USAGE.to_string());
        match arg.as_bytes() {
            b"--host" => host = value()?.to_string_lossy().into_owned(),
            b"--port" => port = value()?.to_string_lossy().parse().map_err(|_| "Invalid port".to_string())?,
            b"--workers" => {
                workers = value()?.to_string_lossy().parse().ok().filter(|&n| n > 0).ok_or("Invalid number of workers")?;
            }
            b"--classic" => classic = true,
            b"--worker" => script = Some(value()?),
            b"-n" => {}
            b"-q" => quiet = quiet.saturating_add(1),
            b"-d" => ini.push(setting(value()?.as_bytes())),
            [b'-', b'd', rest @ ..] => ini.push(setting(rest)),
            [b'-', _, ..] => return Err(format!("Unknown option: {}\n{USAGE}", arg.to_string_lossy())),
            _ => plain.push(arg),
        }
    }
    let (mode, root) = match (script, classic, plain.as_slice()) {
        (Some(script), false, []) => {
            let script = file(&script)?;
            let root = script.parent().map(|p| p.as_os_str().as_bytes().to_vec()).unwrap_or_default();
            (Mode::Worker { script }, root)
        }
        (None, true, [root]) => (Mode::Classic, folder(root)?),
        (None, false, [root]) => (Mode::CliServer { router: None }, folder(root)?),
        (None, false, [root, router]) => (Mode::CliServer { router: Some(router_file(router)?) }, folder(root)?),
        _ => return Err(USAGE.to_string()),
    };
    if matches!(mode, Mode::CliServer { .. }) && workers == 1 {
        workers = workers_asked().and_then(|n| usize::try_from(n).ok()).filter(|&n| n > 1).unwrap_or(1);
    }
    Ok(Options { host, port, workers, quiet, ini, mode, root })
}
