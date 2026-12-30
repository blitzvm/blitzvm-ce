//! The blitz-core command line, modelled on php-cli; `usage` below lists what
//! it takes. `serve` is the web server and `-S address [-t root] [router]` is
//! `serve` as php-cli words it. With the feature `cgi`, which is for PHP's
//! tests, a first argument `--cgi` answers one request as php-cgi does.
//! Without it the program does nothing when a CGI program is asked of it.
//!
//! Follows `sapi/cli/php_cli.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

#[cfg(feature = "cgi")]
mod cgi;
mod ini_files;
mod options;

use blitz_interp::command_line::{PerLine, Reflected};
use blitz_interp::web::Sapi;
use blitz_interp::{Interp, Options};
use blitz_runtime::Value;
use options::Mode;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::process::ExitCode;

#[global_allocator]
static ALLOCATOR: blitz_memory::Counting = blitz_memory::Counting;

/// PHP code recurses deeply, and parsing, compiling and
/// built-ins that call back recurse on the native stack.
const MAIN_STACK: usize = 1024 * 1024 * 1024;

/// Whether a CGI program is asked for in a way this build cannot answer. A
/// command line program in that place may take options, and a script to run,
/// from whoever sends a request. No build answers to a name ending in
/// `-cgi`; `--cgi` needs the feature.
fn refused_as_cgi() -> bool {
    let mut args = std::env::args_os();
    let name = args.next().unwrap_or_default();
    name.as_encoded_bytes().ends_with(b"-cgi")
        || cfg!(not(feature = "cgi")) && args.next().is_some_and(|first| first == "--cgi")
}

fn main() -> ExitCode {
    if refused_as_cgi() {
        eprintln!("blitz-core: not run: this build cannot answer CGI requests");
        return ExitCode::from(1);
    }
    let mut args = std::env::args_os().skip(1).peekable();
    // `--cgi` counts only in front: what a web server takes from a request
    // comes after what its configuration says.
    #[cfg(feature = "cgi")]
    if args.next_if(|first| first == "--cgi").is_some() {
        let args = args.collect();
        return on_interpreter_thread(move || cgi::main(args));
    }
    if args.next_if(|first| first == "serve").is_some() {
        return serve(args.collect(), Vec::new());
    }
    let command = match options::parse(args) {
        Ok(command) => command,
        Err(options::Error::Conflict(message)) => {
            println!("{message}");
            return ExitCode::from(1);
        }
        Err(options::Error::Unknown(message)) => {
            eprintln!("{message}");
            usage();
            return ExitCode::from(1);
        }
    };
    if command.mode == Mode::Help {
        usage();
        return ExitCode::SUCCESS;
    }
    if let Some((address, root)) = &command.server {
        let Some((host, port)) = server_address(address) else {
            eprintln!("Invalid address: {address}");
            return ExitCode::from(1);
        };
        // What php.ini files say is not for a command line, which every user
        // of the machine can read. `-d` is on ours already.
        let (from_files, given) = command.ini.split_at(command.ini_files.settings.len());
        return serve(server_arguments(host, port, root.as_deref(), given, &command), from_files.to_vec());
    }
    // The process ends from this thread: in a child that the script forked,
    // it is the only one there is.
    on_interpreter_thread(move || std::process::exit(run(command).into()))
}

fn on_interpreter_thread(work: impl FnOnce() -> ExitCode + Send + 'static) -> ExitCode {
    let interpreter =
        std::thread::Builder::new().stack_size(MAIN_STACK).spawn(work).expect("the interpreter thread starts");
    // Signals are for the script, not for the thread that waits for it.
    blitz_interp::limits::leave_signals_to_others();
    interpreter.join().unwrap_or(ExitCode::from(139))
}

fn serve(args: Vec<OsString>, settings: Vec<(String, Vec<u8>)>) -> ExitCode {
    let server = std::thread::Builder::new()
        .stack_size(MAIN_STACK)
        .spawn(move || blitz_server::serve(args, settings))
        .expect("the server thread starts");
    server.join().unwrap_or(ExitCode::from(139))
}

/// The host and port of `-S host:port` or `-S [host]:port`, as
/// php_cli_server_parse_addr reads them.
fn server_address(address: &str) -> Option<(&str, u16)> {
    let (host, port) = match address.strip_prefix('[') {
        Some(rest) => {
            let (host, port) = rest.split_once(']')?;
            (host, port.strip_prefix(':')?)
        }
        None => address.split_once(':')?,
    };
    let port = if port.is_empty() { 0 } else { port.parse().ok()? };
    Some((host, port))
}

/// What `serve` is told for `-S`.
fn server_arguments(
    host: &str,
    port: u16,
    root: Option<&[u8]>,
    ini: &[(String, Vec<u8>)],
    command: &options::Command,
) -> Vec<OsString> {
    let port = port.to_string();
    let mut args: Vec<OsString> = ["--host", host, "--port", &port].map(OsString::from).into();
    for (name, value) in ini {
        args.push("-d".into());
        args.push(OsString::from_vec([name.as_bytes(), b"=", value].concat()));
    }
    args.extend(std::iter::repeat_n("-q".into(), command.quiet));
    args.push(OsString::from_vec(root.unwrap_or(b".").to_vec()));
    args.extend(command.script.clone().map(OsString::from_vec));
    args
}

/// `-v`. The name of the interface is what scripts look for, so PHP's own lines
/// come first, and the program's name and version after them.
fn print_version(interface: &str) {
    print!(
        "PHP 8.6.1 ({interface}) (NTS)\nCopyright © The PHP Group and Contributors\n\
         Zend Engine v4.6.1, Copyright © Zend by Perforce\n\
         BlitzVM Community Edition {}, compatible with PHP 8.6.1\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn run(command: options::Command) -> u8 {
    if command.mode == Mode::Version {
        print_version("cli");
        return 0;
    }
    // `-d memory_limit=-1` asks for no limit at all.
    if !command.ini.iter().any(|(key, value)| key == "memory_limit" && value == b"-1") {
        blitz_interp::limits::watch_memory();
    }
    if command.mode == Mode::Lint {
        return lint_all(&command);
    }
    if command.repeat <= 1 {
        return request(&command);
    }
    println!("Executing for the first time...");
    let mut status = request(&command);
    for _ in 1..command.repeat {
        println!("Finished execution, repeating...");
        status = request(&command);
    }
    status
}

/// Does once what the command line asks for.
fn request(command: &options::Command) -> u8 {
    let script = command.script.as_deref();
    if command.mode == Mode::Dump {
        return dump(script.unwrap_or_default());
    }
    // A script that cannot be opened is said before anything runs.
    if let Some(path) = script
        && matches!(command.mode, Mode::Highlight | Mode::Strip)
        && std::fs::File::open(blitz_interp::include::os_path(path)).is_err()
    {
        eprintln!("Could not open input file: {}", String::from_utf8_lossy(path));
        return 1;
    }
    let name = command.script.clone().unwrap_or_else(|| blitz_interp::include::STDIN_SCRIPT.to_vec());
    let mut args = vec![name];
    args.extend(command.args.iter().cloned());
    let interp = Interp::new(Options { ini: command.ini.clone(), args, sapi: Sapi::Cli });
    interp.set_ini_files(command.ini_files.loaded.clone(), command.ini_files.scanned.clone());
    let source = script.unwrap_or(b"php://stdin");
    let status = match command.mode {
        Mode::Interactive => interactive(&interp),
        Mode::Highlight => interp.run_command(|| call(&interp, "highlight_file", Some(source)).map(drop)),
        Mode::Strip => interp.run_command(|| {
            let stripped = call(&interp, "php_strip_whitespace", Some(source))?;
            interp.echo(&interp.to_string(&stripped)?)
        }),
        Mode::Lines => {
            let each = match (&command.each, script) {
                (Some(code), _) => PerLine::Code(code),
                (None, Some(path)) => PerLine::File(path),
                (None, None) => PerLine::Nothing,
            };
            interp.run_lines(command.begin.as_deref(), each, command.end.as_deref())
        }
        Mode::Function => interp.show_reflection(Reflected::Function, &command.name),
        Mode::Class => interp.show_reflection(Reflected::Class, &command.name),
        Mode::Extension => interp.show_reflection(Reflected::Extension, &command.name),
        Mode::ZendExtension => interp.show_reflection(Reflected::ZendExtension, &command.name),
        Mode::ExtensionInfo => interp.show_extension_info(&command.name),
        Mode::Modules => interp.show_modules(),
        Mode::Info => interp.run_command(|| call(&interp, "phpinfo", None).map(drop)),
        Mode::IniDiff => interp.show_ini_diff(),
        Mode::Ini => show_ini_files(&command.ini_files),
        _ => match (script, &command.code) {
            (Some(script), _) => interp.run_file(script),
            (None, Some(code)) => interp.run_code(code),
            (None, None) => interp.run_stdin(),
        },
    };
    status as u8
}

/// `--ini`.
fn show_ini_files(files: &ini_files::IniFiles) -> i32 {
    let text = |name: &[u8]| String::from_utf8_lossy(name).into_owned();
    let loaded = files.loaded.as_ref().map(|name| format!("\"{}\"", text(name)));
    let directories = std::env::var_os("PHP_INI_SCAN_DIR").filter(|path| !path.is_empty());
    let directories = directories.map(|path| format!("\"{}\"", path.to_string_lossy()));
    let scanned: Vec<String> = files.scanned.iter().map(|name| text(name)).collect();
    let scanned = (!scanned.is_empty()).then(|| scanned.join(",\n"));
    println!("Configuration File (php.ini) Path: \"\"");
    println!("Loaded Configuration File:         {}", loaded.as_deref().unwrap_or("(none)"));
    println!("Scan for additional .ini files in: {}", directories.as_deref().unwrap_or("(none)"));
    println!("Additional .ini files parsed:      {}", scanned.as_deref().unwrap_or("(none)"));
    0
}

/// Calls a built-in function, with a path or without arguments.
fn call(interp: &Interp, function: &str, path: Option<&[u8]>) -> blitz_interp::control::Result<Value> {
    let args = path.map(|path| Value::str(path.to_vec())).into_iter().collect();
    interp.call_value(&Value::str(function.as_bytes().to_vec()), args)
}

#[cfg(feature = "readline")]
fn interactive(interp: &Interp) -> i32 {
    interp.run_shell()
}

#[cfg(not(feature = "readline"))]
fn interactive(_interp: &Interp) -> i32 {
    println!("Interactive shell (-a) requires the readline extension.");
    1
}

/// `-l` checks each file named, up to a `--`.
fn lint_all(command: &options::Command) -> u8 {
    let Some(first) = &command.script else {
        let mut source = Vec::new();
        // What cannot be read is not part of the script.
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut source);
        return lint(blitz_interp::include::STDIN_SCRIPT, &source);
    };
    let more = command.args.iter().take_while(|arg| arg.as_slice() != b"--");
    let mut status = 0;
    for script in std::iter::once(first).chain(more) {
        let Ok(source) = std::fs::read(blitz_interp::include::os_path(script)) else {
            eprintln!("Could not open input file: {}", String::from_utf8_lossy(script));
            status = 1;
            continue;
        };
        status = status.max(lint(script, &source));
    }
    status
}

fn usage() {
    let program = std::env::args_os().next().unwrap_or_default();
    let program = std::path::Path::new(&program).file_name().map_or("blitz-core".into(), |name| name.to_string_lossy());
    println!(
        "Usage: {program} [options] [-f] <file> [--] [args...]
   {program} [options] -r <code> [--] [args...]
   {program} [options] [-B <begin_code>] -R <code> [-E <end_code>] [--] [args...]
   {program} [options] [-B <begin_code>] -F <file> [-E <end_code>] [--] [args...]
   {program} [options] -S <addr>:<port> [-t docroot] [router]
   {program} [options] -- [args...]
   {program} [options] -a

  -a               Run as interactive shell (requires readline extension)
  -c <path>|<file> Look for php.ini file in this directory
  -C               Do not chdir to the script's directory (no-op in CLI)
  -n               No configuration (ini) files will be used
  -d foo[=bar]     Define INI entry foo with value 'bar'
  -e               Generate extended information for debugger/profiler
  -f <file>        Parse and execute <file>.
  -h               This help
  -i               PHP information
  -l               Syntax check only (lint)
  -m               Show compiled in modules
  -q               Do not output HTTP headers (no-op in CLI)
  -r <code>        Run PHP <code> without using script tags <?..?>
  -B <begin_code>  Run PHP <begin_code> before processing input lines
  -R <code>        Run PHP <code> for every input line
  -F <file>        Parse and execute <file> for every input line
  -E <end_code>    Run PHP <end_code> after processing all input lines
  -H               Hide any passed arguments from external tools.
  -S <addr>:<port> Run with built-in web server.
  -t <docroot>     Specify document root <docroot> for built-in web server.
  -s               Output HTML syntax highlighted source.
  -v               Version number
  -w               Output source with stripped comments and whitespace.

  args...          Arguments passed to script. Use -- args when first argument
                   starts with - or script is read from stdin

  --ini            Show configuration file names
  --ini=diff       Show INI entries that differ from the built-in default

  --rf <name>      Show information about function <name>.
  --rc <name>      Show information about class <name>.
  --re <name>      Show information about extension <name>.
  --rz <name>      Show information about Zend extension <name>.
  --ri <name>      Show configuration for extension <name>.

  --repeat <count> Repeat script execution <count> times.
                   For internal purposes only.
"
    );
}

/// `--dump`: print the instructions the script compiles to.
fn dump(script: &[u8]) -> u8 {
    let path = blitz_interp::include::os_path(script);
    let Ok(source) = std::fs::read(path) else {
        eprintln!("Could not open input file: {}", String::from_utf8_lossy(script));
        return 1;
    };
    let program = match blitz_syntax::parse(&source) {
        Ok(program) => program,
        Err(error) => {
            println!("{}", String::from_utf8_lossy(&error.message));
            return 255;
        }
    };
    match blitz_compiler::compile_listing(&program) {
        Ok(unit) => {
            print!("{}", blitz_compiler::dump::dump(&unit));
            0
        }
        Err(missing) => {
            println!("Cannot yet compile {} on line {}", missing.what, missing.line);
            255
        }
    }
}

/// `-l`: only check the syntax.
fn lint(script: &[u8], source: &[u8]) -> u8 {
    let shown = String::from_utf8_lossy(script);
    let checked = blitz_syntax::parse(source).and_then(|program| {
        let checked = blitz_interp::compile::check(&program, script, false);
        for warning in &checked.warnings {
            let label = match warning.level {
                blitz_interp::compile::Level::Deprecated => "Deprecated",
                _ => "Warning",
            };
            let message = String::from_utf8_lossy(&warning.message);
            println!("\n{label}: {message} in {shown} on line {}", warning.line);
        }
        checked.error.map_or(Ok(()), Err)
    });
    match checked {
        Ok(()) => {
            println!("No syntax errors detected in {shown}");
            0
        }
        Err(error) => {
            let kind = match error.kind {
                blitz_syntax::ErrorKind::Parse => "Parse error",
                blitz_syntax::ErrorKind::Compile => "Fatal error",
            };
            let message = String::from_utf8_lossy(&error.message);
            println!("\n{kind}: {message} in {shown} on line {}", error.line);
            if kind == "Fatal error" {
                println!("Stack trace:\n#0 {{main}}");
            }
            println!("Errors parsing {shown}");
            255
        }
    }
}
