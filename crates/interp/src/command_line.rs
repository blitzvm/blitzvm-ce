//! What the command line can ask for besides running a script: the ways of
//! php-cli's `do_cli` (sapi/cli/php_cli.c).
//!
//! Ported from BSD-3-Clause code of The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md.

use crate::control::{Result, Unwind};
use crate::include::{os_path, real_path, STDIN_SCRIPT};
use crate::interp::Interp;
use blitz_runtime::Value;

/// The code of `-R` or the file of `-F`.
pub enum PerLine<'a> {
    Code(&'a [u8]),
    File(&'a [u8]),
    Nothing,
}

/// What `--rf`, `--rc`, `--re` and `--rz` show.
#[derive(Clone, Copy)]
pub enum Reflected {
    Function,
    Class,
    Extension,
    ZendExtension,
}

impl Interp {
    /// Starts a request, runs `body` and ends the request. Returns the exit
    /// status.
    pub fn run_command(&self, body: impl FnOnce() -> Result<()>) -> i32 {
        let ran = self.start_command().and_then(|()| body());
        self.finish(ran);
        self.exit_status.get()
    }

    fn start_command(&self) -> Result<()> {
        self.start()?;
        let name = self.args.first().cloned().unwrap_or_else(|| STDIN_SCRIPT.to_vec());
        self.init_globals(&name);
        crate::ext::session::start_request(self)?;
        crate::ext::optional::start_request(self)
    }

    /// Runs code without an opening tag as `zend_eval_string` does: an
    /// uncaught exception or `exit` ends this code only.
    pub fn eval_command(&self, code: &[u8], name: &[u8]) -> Result<()> {
        let ran = self.compile_main(&[b"<?php ", code].concat(), name).and_then(|unit| self.run_script(&unit));
        self.end_of_eval(ran)
    }

    fn end_of_eval(&self, ran: Result<()>) -> Result<()> {
        match ran {
            Err(Unwind::Throw(exception)) => self.uncaught(exception),
            Err(Unwind::Exit) | Ok(()) => {}
            other => return other,
        }
        Ok(())
    }

    /// `-B`, `-R` or `-F`, and `-E`: code for every line of standard input,
    /// with the line in `$argn` and its number in `$argi`.
    pub fn run_lines(&self, begin: Option<&[u8]>, each: PerLine<'_>, end: Option<&[u8]>) -> i32 {
        self.run_command(|| {
            if let Some(code) = begin {
                self.eval_command(code, b"Command line begin code")?;
            }
            // The script's STDIN, so that what it reads there is no line of
            // its own.
            let input = self.constants.borrow().get(b"STDIN".as_slice()).cloned();
            let mut number = 0;
            while self.exit_status.get() == 0 {
                let Some(input) = &input else { break };
                let read = self.call_value(&Value::str(b"fgets".to_vec()), vec![input.clone()])?;
                let Value::String(line) = read else { break };
                let mut text = line.to_vec();
                while text.last().is_some_and(|&b| b == b'\n' || b == b'\r') {
                    text.pop();
                }
                // PHP leaves an empty line as one NUL byte.
                if text.is_empty() {
                    text.push(0);
                }
                number += 1;
                self.set_global("argn", Value::str(text));
                self.set_global("argi", Value::Int(number));
                match each {
                    PerLine::Code(code) => self.eval_command(code, b"Command line run code")?,
                    PerLine::File(path) => self.run_line_file(path)?,
                    PerLine::Nothing => {}
                }
            }
            if let Some(code) = end {
                self.eval_command(code, b"Command line end code")?;
            }
            Ok(())
        })
    }

    fn run_line_file(&self, path: &[u8]) -> Result<()> {
        let full = real_path(path).unwrap_or_else(|| path.to_vec());
        let Ok(source) = std::fs::read(os_path(&full)) else {
            eprintln!("Could not open input file: {}", String::from_utf8_lossy(path));
            self.exit_status.set(1);
            return Ok(());
        };
        let ran = self.compile_main(&source, &full).and_then(|unit| self.run_script(&unit));
        self.end_of_eval(ran)
    }

    /// `--rf` and its kin: the reflection of a function, class or extension
    /// as a string.
    pub fn show_reflection(&self, what: Reflected, name: &[u8]) -> i32 {
        let mut quoted = Vec::with_capacity(name.len() + 2);
        quoted.push(b'\'');
        for &byte in name {
            if matches!(byte, b'\'' | b'\\') {
                quoted.push(b'\\');
            }
            quoted.push(byte);
        }
        quoted.push(b'\'');
        let method = name.windows(2).any(|pair| pair == b"::");
        let made: &[u8] = match what {
            Reflected::Function if method => b"ReflectionMethod::createFromMethodName(",
            Reflected::Function => b"new ReflectionFunction(",
            Reflected::Class => b"new ReflectionClass(",
            Reflected::Extension => b"new ReflectionExtension(",
            Reflected::ZendExtension => b"new ReflectionZendExtension(",
        };
        let code = [
            b"try { echo ".as_slice(),
            made,
            &quoted,
            b"), \"\\n\"; } catch (Exception $e) { echo 'Exception: ', $e->getMessage(), \"\\n\"; exit(1); }",
        ]
        .concat();
        self.run_command(|| {
            let unit = self.compile_main(&[b"<?php ".as_slice(), &code].concat(), STDIN_SCRIPT)?;
            self.run_script(&unit)
        })
    }

    /// `--ri`
    pub fn show_extension_info(&self, name: &[u8]) -> i32 {
        self.run_command(|| match crate::ext::standard::info::module_info(self, name)? {
            Some(text) => self.echo(&text),
            None => {
                self.exit_status.set(1);
                self.echo(&[b"Extension '", name, b"' not present.\n"].concat())
            }
        })
    }

    /// `-m`
    pub fn show_modules(&self) -> i32 {
        self.run_command(|| {
            let mut text = String::from("[PHP Modules]\n");
            for name in crate::ext::standard::info::module_names() {
                text.push_str(name);
                text.push('\n');
            }
            text.push_str("\n[Zend Modules]\n\n");
            self.echo(text.as_bytes())
        })
    }

    /// `--ini=diff`: the settings that are not as PHP is built.
    pub fn show_ini_diff(&self) -> i32 {
        self.run_command(|| {
            let mut settings = self.ini.all();
            settings.sort_by_key(|(name, _)| name.to_ascii_lowercase());
            let mut text = b"Non-default INI settings:\n".to_vec();
            for (name, value) in settings {
                // What php-cli itself sets differs from what is built in.
                let built_in: &[u8] = match name.as_str() {
                    "html_errors" => b"1",
                    "implicit_flush" => b"0",
                    "max_execution_time" => b"30",
                    _ => crate::ini::Ini::builtin(&name).unwrap_or_default().as_bytes(),
                };
                if value != built_in {
                    text.extend_from_slice(&[name.as_bytes(), b": \"", built_in, b"\" -> \"", &value, b"\"\n"].concat());
                }
            }
            self.echo(&text)
        })
    }
}
