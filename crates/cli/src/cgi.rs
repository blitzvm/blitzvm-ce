//! `--cgi`, the program as PHP's CGI program, php-cgi, for PHP's tests of
//! web requests: what of its arguments counts when a web server starts it,
//! and the checks made before a request runs.
//! Follows `main` in `sapi/cgi/cgi_main.c`.
//!
//! Ported from BSD-3-Clause code of The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md.

use crate::ini_files;
use crate::options::{self, Error};
use std::ffi::OsString;
use std::io::Write;
use std::os::unix::ffi::OsStringExt;
use std::process::ExitCode;

/// The letters php-cgi takes, their long names and whether a value follows.
/// Its `-b`, which makes it a FastCGI server, is not there.
const OPTIONS: &[(u8, &str, bool)] = &[
    (b'a', "interactive", false),
    (b'C', "no-chdir", false),
    (b'c', "php-ini", true),
    (b'd', "define", true),
    (b'e', "profile-info", false),
    (b'f', "file", true),
    (b'h', "help", false),
    (b'i', "info", false),
    (b'l', "syntax-check", false),
    (b'm', "modules", false),
    (b'n', "no-php-ini", false),
    (b'q', "no-header", false),
    (b's', "syntax-highlight", false),
    (b's', "syntax-highlighting", false),
    (b'w', "strip", false),
    (b'?', "usage", false),
    (b'v', "version", false),
    (b'T', "timing", true),
];

const SECURITY_ALERT: &str = "<b>Security Alert!</b> The PHP CGI cannot be accessed directly.\n\n\
<p>This PHP CGI binary was compiled with force-cgi-redirect enabled.  This\n\
means that a page will only be served up if the REDIRECT_STATUS CGI variable is\n\
set, e.g. via an Apache Action directive.</p>\n\
<p>For more information as to <i>why</i> this behaviour exists, see the <a href=\"https://www.php.net/security.cgi-bin\">\
manual page for CGI security</a>.</p>\n\
<p>For more information about changing this behaviour or re-enabling this webserver,\n\
consult the installation file that came with this distribution, or visit \n\
<a href=\"https://www.php.net/install.windows\">the manual page</a>.</p>\n";

fn variable(name: &[u8]) -> Option<Vec<u8>> {
    std::env::var_os(OsString::from_vec(name.to_vec())).map(OsString::into_vec)
}

/// A web server makes arguments of a query string that has no "=" (RFC 3875,
/// 4.4), so one that starts like an option was written by a visitor, and then
/// no argument is read as an option.
fn query_names_options() -> bool {
    let Some(query) = variable(b"QUERY_STRING").filter(|query| !query.contains(&b'=')) else {
        return false;
    };
    let decoded = blitz_interp::web::url_decode(&query, false);
    // Blanks in front are passed over; a NUL byte ends the string.
    decoded.into_iter().find(|&byte| byte > b' ' || byte == 0) == Some(b'-')
}

/// Whether a web server started the program. Its arguments then name no
/// script, and only the options that set the interpreter up count.
fn started_by_web_server() -> bool {
    ["SERVER_SOFTWARE", "SERVER_NAME", "GATEWAY_INTERFACE", "REQUEST_METHOD"]
        .iter()
        .any(|name| std::env::var_os(name).is_some())
}

/// Answers one request. `args` are those after `--cgi`.
pub fn main(args: Vec<OsString>) -> ExitCode {
    let args: Vec<Vec<u8>> = args.into_iter().map(OsString::into_vec).collect();
    let web = started_by_web_server();
    let (given, rest) = if query_names_options() {
        (Vec::new(), args)
    } else {
        match options::split(args, OPTIONS) {
            Ok((given, rest, _)) => (given, rest),
            Err(Error::Unknown(message) | Error::Conflict(message)) => {
                eprintln!("{message}");
                usage();
                return ExitCode::from(1);
            }
        }
    };

    let mut settings = Vec::new();
    let mut ini_path = None;
    let mut no_ini = false;
    let mut file = None;
    let mut quiet = false;
    let mut version = false;
    let mut help = false;
    for (option, value) in given {
        match option {
            b'c' => ini_path = Some(value),
            b'n' => no_ini = true,
            b'd' => settings.push(options::ini_setting(&value)),
            b'h' | b'?' => help = true,
            // The rest is for who runs the program by hand.
            b'f' if !web => file = Some(value),
            b'q' if !web => quiet = true,
            b'v' if !web => version = true,
            _ => {}
        }
    }
    let files = ini_files::read(ini_path.as_deref(), no_ini);
    let from_files = files.settings.iter().map(|line| options::ini_setting(line));
    let ini: Vec<(String, Vec<u8>)> = from_files.chain(settings).collect();

    if web && refused(&ini) {
        // PHP returns FAILURE, which is -1.
        return ExitCode::from(255);
    }
    if help {
        usage();
        return ExitCode::SUCCESS;
    }
    if version {
        crate::print_version("cgi-fcgi");
        return ExitCode::SUCCESS;
    }

    let named = if web { None } else { file.or_else(|| rest.into_iter().next()) };
    let script = named.or_else(|| variable(b"SCRIPT_FILENAME")).or_else(|| variable(b"PATH_TRANSLATED"));
    blitz_server::cgi(ini, script.unwrap_or_default(), quiet)
}

/// `cgi.force_redirect`, on unless turned off: the program answers only a
/// request that the web server has passed on to it, which it says in
/// `REDIRECT_STATUS`, or in the variable `cgi.redirect_status_env` names.
/// Otherwise the answer is written here and the result is true.
fn refused(ini: &[(String, Vec<u8>)]) -> bool {
    let setting = |name: &str| ini.iter().rev().find(|(key, _)| key == name).map(|(_, value)| value.as_slice());
    if !setting("cgi.force_redirect").is_none_or(blitz_interp::ini::parse_bool) {
        return false;
    }
    if variable(setting("cgi.redirect_status_env").unwrap_or(b"REDIRECT_STATUS")).is_some() {
        return false;
    }
    let mut out = std::io::stdout().lock();
    // A visitor who has gone away reads nothing.
    let head = "Status: 400 Bad Request\r\nContent-type: text/html; charset=UTF-8\r\n\r\n";
    let _ = write!(out, "{head}{SECURITY_ALERT}");
    let _ = out.flush();
    true
}

fn usage() {
    println!(
        "Usage: php-cgi [-q] [-h] [-s] [-v] [-f <file>]
       php-cgi <file> [args...]

  -C               Do not chdir to the script's directory
  -c <path>|<file> Look for php.ini file in this directory
  -n               No php.ini file will be used
  -d foo[=bar]     Define INI entry foo with value 'bar'
  -f <file>        Parse <file>
  -h               This help
  -q               Quiet-mode. Suppress HTTP Header output.
  -v               Version number
"
    );
}
